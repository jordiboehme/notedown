//! Does with AppKit what the state says. All of it runs on the main thread.

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, ViewportCommand, ViewportId};
use notedown_app_core::menu_model::pause_items;
use notedown_app_core::page_image::{NOT_COPIED, NOT_SHARED};
use notedown_app_core::supervisor::Clock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy, NSEvent,
    NSEventMask, NSRunningApplication, NSScreen, NSView, NSWindow, NSWindowAnimationBehavior,
    NSWindowCollectionBehavior, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use tray_icon::menu::{ContextMenu, Menu, MenuEvent};
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent, dpi};
use winit::window::Window as WinitWindow;

use super::app_menu::{AppMenu, entries_of};
use super::dialogs::{self, When};
use super::inbox::{Edit, Inbox, Message, Window};
use super::listen::{AppleEvents, listen};
use super::panel_place::{Area, Screen};
#[cfg(not(feature = "fake"))]
use super::real::{copy_image, share};
#[cfg(feature = "fake")]
use super::script::{copy_image, share};
use super::single::Guard;
use super::state::{
    Effect, LIBRARY_TITLE, SETTINGS_TITLE, SMALL_TITLE, State, World, library_id, lock, settings_id,
};
use super::tray::{Tray, area};
use super::turns::{Macos, Turns};
use super::voice_over;
use crate::worker::or_end;

/// How long an open message or menu may take to close at the end of the app.
const CLOSES: Duration = Duration::from_secs(1);
/// After a window closed, its last frame and its threads need a moment.
const BEFORE_CLEANING: Duration = Duration::from_millis(500);

pub struct Mac {
    ctx: Context,
    state: Arc<Mutex<State>>,
    turns: Turns,
    inbox: Inbox,
    clock: Clock,
    mtm: MainThreadMarker,
    /// `None` when macOS gave no icon. A second start still shows the small window.
    pub tray: Option<Tray>,
    menu: AppMenu,
    /// The small window, for macOS and for eframe.
    small: Retained<NSWindow>,
    root: Arc<WinitWindow>,
    /// The app that was in front before the small window.
    before: RefCell<Option<Retained<NSRunningApplication>>>,
    /// Hears of clicks in other apps while the small window is open.
    clicks: RefCell<Option<Retained<AnyObject>>>,
    /// Keys from the Edit menu, for the next frame of their window.
    keys: RefCell<Vec<(ViewportId, Event)>>,
    /// The next frame of the small window needs one more after it.
    again: Cell<bool>,
    /// Keeps other starts away.
    guard: RefCell<Option<Guard>>,
    _events: Retained<AppleEvents>,
}

thread_local! {
    static MAC: OnceCell<Mac> = const { OnceCell::new() };
}

pub fn with<T>(act: impl FnOnce(&Mac) -> T) -> Option<T> {
    MAC.with(|mac| mac.get().map(act))
}

/// The inbox of an app: whoever sends first makes the main thread read.
pub fn inbox() -> Inbox {
    Inbox::new(|| DispatchQueue::main().exec_async(pump))
}

/// What has to be there before the state is.
pub struct Before {
    pub mtm: MainThreadMarker,
    pub tray: Option<Tray>,
    pub menu: AppMenu,
}

impl Before {
    /// The icon and the menu. The error is for the user.
    pub fn new(mtm: MainThreadMarker) -> Result<Self, String> {
        let tray = Tray::new(mtm, || {
            with(|mac| mac.tray.iter().for_each(|tray| tray.draw(mac.mtm)));
        });
        Ok(Self {
            mtm,
            tray: tray
                .inspect_err(|why| eprintln!("notedown: no menu bar icon: {why}"))
                .ok(),
            menu: AppMenu::new().map_err(|why| why.to_string())?,
        })
    }
}

/// Starts to work: from now on what comes into `inbox` is done.
pub fn start(
    before: Before,
    ctx: Context,
    root: Arc<WinitWindow>,
    state: Arc<Mutex<State>>,
    inbox: Inbox,
    clock: Clock,
    guard: Guard,
) -> Result<(), String> {
    let Before { mtm, tray, menu } = before;
    let small = window(SMALL_TITLE, mtm).ok_or("macOS made no window.")?;
    small.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    small.setAnimationBehavior(NSWindowAnimationBehavior::None);
    // eframe shows it after its first frame, whatever it is told. Nobody sees that.
    small.setAlphaValue(0.0);
    let shell = voice_over::Shell {
        window: |id| with(|mac| window(title_of(id)?, mac.mtm)).flatten(),
        wake: || {
            with(|mac| mac.root.request_redraw());
        },
    };
    voice_over::follow(&ctx, shell);
    let mac = Mac {
        _events: AppleEvents::take(mtm, inbox.clone(), || dialogs::soon(When::Always, end)),
        ctx,
        state: state.clone(),
        turns: Turns::new(state.clone(), inbox.clone()),
        inbox: inbox.clone(),
        clock: clock.clone(),
        mtm,
        tray,
        menu,
        small,
        root,
        before: RefCell::default(),
        clicks: RefCell::default(),
        keys: RefCell::default(),
        again: Cell::default(),
        guard: RefCell::new(Some(guard)),
    };
    let first = lock(&state).map(|mut state| state.start(clock()));
    for effect in first.into_iter().flatten() {
        mac.does(effect);
    }
    MAC.with(|own| own.set(mac).map_err(|_| "It runs already."))?;

    listen(&inbox);
    let to = inbox.clone();
    TrayIconEvent::set_event_handler(Some(move |event| on_icon(&event, &to)));
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        inbox.send(Message::Menu(event.id().as_ref().to_owned()));
    })));
    // For what came before.
    DispatchQueue::main().exec_async(pump);
    Ok(())
}

/// Handles it at once: after a press of the right button the menu opens and holds everything else.
pub fn on_icon(event: &TrayIconEvent, inbox: &Inbox) {
    let TrayIconEvent::Click {
        button,
        button_state,
        ..
    } = event
    else {
        return;
    };
    inbox.put(match (button, button_state) {
        (MouseButton::Left, MouseButtonState::Down) => Message::IconDown(Instant::now()),
        (MouseButton::Left, MouseButtonState::Up) => Message::IconUp,
        (MouseButton::Right, MouseButtonState::Down) => Message::IconMenu,
        _ => return,
    });
    pump();
}

/// Reads what came, and does what follows from it.
pub fn pump() {
    or_end(|| with(|mac| mac.turns.turn(mac)));
}

impl Macos for Mac {
    fn world(&self) -> World {
        let screens = NSScreen::screens(self.mtm);
        let mouse = NSEvent::mouseLocation();
        World {
            now: Instant::now(),
            now_ms: (self.clock)(),
            screens: screens
                .iter()
                .map(|screen| Screen {
                    frame: area(screen.frame()),
                    visible: area(screen.visibleFrame()),
                })
                .collect(),
            icon: self.tray.as_ref().and_then(|tray| tray.area(self.mtm)),
            mouse: (mouse.x, mouse.y),
        }
    }

    fn does(&self, effect: Effect) {
        let app = NSApplication::sharedApplication(self.mtm);
        match effect {
            Effect::ShowPanel(at) => self.show_small(at, &app),
            Effect::MovePanel(at) => self.move_small(at),
            Effect::RevealPanel => {
                self.small.setAlphaValue(1.0);
                // It follows the round corners, which are painted now.
                self.small.invalidateShadow();
                #[cfg(feature = "fake")]
                super::script::window_is_seen();
            }
            Effect::HidePanel { back } => self.hide_small(back),
            Effect::Dock(is_on) => {
                app.setActivationPolicy(match is_on {
                    true => NSApplicationActivationPolicy::Regular,
                    false => NSApplicationActivationPolicy::Accessory,
                });
            }
            Effect::Windows => self.frame_of_hidden(),
            Effect::Front(which) => {
                if let Some(window) = window(title(which), self.mtm) {
                    // AppKit runs the animation of a window on a thread of its own, and that thread stays for
                    // ever when the window is closed before it ends.
                    window.setAnimationBehavior(NSWindowAnimationBehavior::None);
                    if window.isMiniaturized() {
                        window.deminiaturize(None);
                    }
                    to_front(&app);
                    window.makeKeyAndOrderFront(None);
                    #[cfg(feature = "fake")]
                    super::script::window_is_seen();
                }
            }
            Effect::CloseFront => {
                // Not a dialog, which has its own way to cancel.
                if let Some(window) = app.keyWindow().filter(|one| viewport_of(one).is_some()) {
                    window.performClose(None);
                }
            }
            Effect::Icon(has_dot) => {
                if let Some(tray) = &self.tray {
                    tray.set_dot(has_dot, self.mtm);
                }
            }
            Effect::IconMenu(entries) => {
                if let Some(tray) = &self.tray {
                    tray.set_menu(&entries);
                }
            }
            Effect::SaveItem(can_save) => self.menu.can_save(can_save),
            Effect::PauseMenu(at) => {
                if let Some(view) = self.small.contentView() {
                    dialogs::open_soon(move |_| pause_menu(&view, at));
                }
            }
            Effect::Ask(dialog) => {
                let window = window(title(dialog.what.window()), self.mtm);
                dialogs::ask(dialog, window.as_deref(), &self.inbox, self.mtm);
            }
            Effect::CopyImage(png) => {
                if !copy_image(png.bytes()) {
                    self.inbox.send(Message::Failed(NOT_COPIED.to_owned()));
                }
            }
            Effect::Share(file, at) => {
                let view = window(LIBRARY_TITLE, self.mtm).and_then(|one| one.contentView());
                let inbox = self.inbox.clone();
                dialogs::open_soon(move |_| {
                    let at = (f64::from(at.x), f64::from(at.y));
                    if !view.is_some_and(|view| share(&view, &file, at)) {
                        inbox.send(Message::Failed(NOT_SHARED.to_owned()));
                    }
                });
            }
            Effect::Alert { title, text } => {
                dialogs::open_soon(move |mtm| dialogs::tell(title, &text, mtm));
            }
            Effect::Edit(edit) => self.edit(edit, &app),
            Effect::HideAll => {
                self.quits();
                dialogs::close_all(self.mtm);
                self.hide_small(false);
                for window in [LIBRARY_TITLE, SETTINGS_TITLE]
                    .iter()
                    .filter_map(|title| window(title, self.mtm))
                {
                    end_dialog(&window);
                    window.orderOut(None);
                }
            }
            Effect::GivePlace => self.has_ended(),
            Effect::GiveBackMemory => {
                after(BEFORE_CLEANING, || {
                    std::thread::spawn(give_back_memory);
                });
            }
            Effect::End => dialogs::soon(When::Always, end),
            Effect::EndAfter { title, text } => {
                // Somebody who opens the app again while the message is there gets a new one.
                self.has_ended();
                dialogs::soon(When::Always, move |mtm| {
                    dialogs::tell(title, &text, mtm);
                    end(mtm);
                });
            }
        }
    }

    fn turn_soon(&self) {
        DispatchQueue::main().exec_async(pump);
    }

    fn ring_at(&self, at: Instant) {
        after(at.saturating_duration_since(Instant::now()), move || {
            or_end(|| with(|mac| mac.turns.rings(at, mac)));
        });
    }
}

impl Mac {
    /// A start that comes now waits for the end of this app, and does not hand over to it.
    pub fn quits(&self) {
        if let Some(guard) = &mut *self.guard.borrow_mut() {
            guard.quits();
        }
    }

    /// All has stopped, so another one may start.
    pub fn has_ended(&self) {
        drop(self.guard.take());
    }

    // The small window.

    fn show_small(&self, at: Area, app: &NSApplication) {
        let own = NSRunningApplication::currentApplication();
        let front = NSWorkspace::sharedWorkspace().frontmostApplication();
        *self.before.borrow_mut() = front.filter(|one| *one != own);
        self.small.setAlphaValue(0.0);
        self.move_small(at);
        to_front(app);
        self.small.makeKeyAndOrderFront(None);
        // When macOS does not give us the focus, nobody would say that it is lost.
        let inbox = self.inbox.clone();
        let clicked = RcBlock::new(move |_: NonNull<NSEvent>| {
            inbox.send(Message::ClickedElsewhere(Instant::now()));
        });
        let buttons = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown;
        self.stop_clicks();
        *self.clicks.borrow_mut() =
            NSEvent::addGlobalMonitorForEventsMatchingMask_handler(buttons, &clicked);
        self.frame_of_hidden();
    }

    fn move_small(&self, at: Area) {
        let place = NSRect::new(NSPoint::new(at.x, at.y), NSSize::new(at.width, at.height));
        self.small.setFrame_display(place, false);
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }

    fn hide_small(&self, back: bool) {
        self.stop_clicks();
        self.small.orderOut(None);
        let before = self.before.borrow_mut().take();
        if let Some(before) = before.filter(|_| back) {
            before.activateWithOptions(NSApplicationActivationOptions::empty());
        }
    }

    fn stop_clicks(&self) {
        if let Some(clicks) = self.clicks.borrow_mut().take() {
            // SAFETY: it is what AppKit gave for this monitor, and it is given back once.
            unsafe { NSEvent::removeMonitor(&clicks) };
        }
    }

    // Frames.

    /// Draws a frame of the small window although nobody sees it. The other windows come, go and give back
    /// their pictures only with one.
    fn frame_of_hidden(&self) {
        let paint = ViewportCommand::RequestPaintWhileHidden;
        self.ctx.send_viewport_cmd_to(ViewportId::ROOT, paint);
        // The command is read in one frame and counts for the next.
        self.again.set(true);
        // egui would wait 100 ms for a hidden window.
        self.root.request_redraw();
    }

    /// Call it for each frame of the small window, before it is drawn.
    pub fn begins_frame(&self) {
        if self.again.take() {
            self.root.request_redraw();
        }
        voice_over::begins_frame(&self.ctx);
    }

    // The Edit menu.

    fn edit(&self, edit: Edit, app: &NSApplication) {
        let Some(id) = app.keyWindow().and_then(|window| viewport_of(&window)) else {
            // A dialog of macOS: its fields know the usual words.
            // SAFETY: all of them take the sender only, which may be missing.
            unsafe { app.sendAction_to_from(native(edit), None, None) };
            return;
        };
        let command = |command| self.ctx.send_viewport_cmd_to(id, command);
        let key = |key, shift| {
            let modifiers = Modifiers {
                shift,
                ..Modifiers::MAC_CMD | Modifiers::COMMAND
            };
            self.keys.borrow_mut().push((id, pressed(key, modifiers)));
        };
        match edit {
            Edit::Cut => command(ViewportCommand::RequestCut),
            Edit::Copy => command(ViewportCommand::RequestCopy),
            Edit::Paste => command(ViewportCommand::RequestPaste),
            Edit::Undo => key(Key::Z, false),
            Edit::Redo => key(Key::Z, true),
            Edit::SelectAll => key(Key::A, false),
        }
        self.ctx.request_repaint_of(id);
    }

    /// Adds the keys of the Edit menu to what the window gets.
    pub fn add_keys(&self, input: &mut RawInput) {
        let id = input.viewport_id;
        let keys = &mut *self.keys.borrow_mut();
        let own = keys.extract_if(.., |(of, _)| *of == id);
        input.events.extend(own.map(|(_, key)| key));
    }

    #[cfg(feature = "fake")]
    pub fn mtm(&self) -> MainThreadMarker {
        self.mtm
    }

    #[cfg(feature = "fake")]
    pub fn state(&self) -> Option<std::sync::MutexGuard<'_, State>> {
        lock(&self.state)
    }

    #[cfg(feature = "fake")]
    pub fn inbox(&self) -> &Inbox {
        &self.inbox
    }

    #[cfg(feature = "fake")]
    pub fn small(&self) -> &NSWindow {
        &self.small
    }
}

fn pressed(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn native(edit: Edit) -> Sel {
    match edit {
        Edit::Undo => sel!(undo:),
        Edit::Redo => sel!(redo:),
        Edit::Cut => sel!(cut:),
        Edit::Copy => sel!(copy:),
        Edit::Paste => sel!(paste:),
        Edit::SelectAll => sel!(selectAll:),
    }
}

fn title(window: Window) -> &'static str {
    match window {
        Window::Library => LIBRARY_TITLE,
        Window::Settings => SETTINGS_TITLE,
    }
}

/// The title of one of the windows that open and close.
fn title_of(id: ViewportId) -> Option<&'static str> {
    match id {
        id if id == library_id() => Some(LIBRARY_TITLE),
        id if id == settings_id() => Some(SETTINGS_TITLE),
        _ => None,
    }
}

pub fn window(title: &str, mtm: MainThreadMarker) -> Option<Retained<NSWindow>> {
    let windows = NSApplication::sharedApplication(mtm).windows();
    windows.iter().find(|one| one.title().to_string() == title)
}

/// Which of our windows it is, `None` for a dialog.
fn viewport_of(window: &NSWindow) -> Option<ViewportId> {
    match window.title().to_string().as_str() {
        SMALL_TITLE => Some(ViewportId::ROOT),
        LIBRARY_TITLE => Some(library_id()),
        SETTINGS_TITLE => Some(settings_id()),
        _ => None,
    }
}

pub fn to_front(app: &NSApplication) {
    #[cfg(feature = "fake")]
    if super::script::is_quiet() {
        return;
    }
    #[allow(deprecated, reason = "the new one asks macOS, which can say no")]
    app.activateIgnoringOtherApps(true);
}

fn pointer(view: &NSView) -> *mut c_void {
    std::ptr::from_ref(view).cast_mut().cast()
}

fn pause_menu(view: &NSView, at: Pos2) {
    let menu = Menu::new();
    let filled = entries_of(&pause_items()).and_then(|items| {
        let items: Vec<_> = items.iter().map(|item| &**item).collect();
        menu.append_items(&items)
    });
    if filled.is_ok() && view.window().is_some() {
        let at = dpi::LogicalPosition::new(at.x, at.y);
        // SAFETY: the pointer is to a view that lives for the whole call, on the main thread.
        unsafe { menu.show_context_menu_for_nsview(pointer(view), Some(at.into())) };
    }
}

fn end_dialog(window: &NSWindow) {
    if let Some(dialog) = window.attachedSheet() {
        window.endSheet(&dialog);
    }
}

/// The end of the app. An open message or menu goes first: AppKit does not end inside of its loop.
fn end(mtm: MainThreadMarker) {
    with(Mac::quits);
    for title in [LIBRARY_TITLE, SETTINGS_TITLE] {
        window(title, mtm).iter().for_each(|one| end_dialog(one));
    }
    if dialogs::close_all(mtm) {
        dialogs::soon(When::Free, terminate);
        // When its loop does not end after all.
        after(CLOSES, end_without_appkit);
    } else {
        terminate(mtm);
    }
}

/// eframe hears of it and stops what still runs.
fn terminate(mtm: MainThreadMarker) {
    NSApplication::sharedApplication(mtm).terminate(None);
    // Something in macOS said no.
    end_without_appkit();
}

fn end_without_appkit() {
    with(|mac| {
        if let Some(mut state) = lock(&mac.state) {
            state.end_now();
        }
        mac.has_ended();
    });
    std::process::exit(0);
}

fn after(wait: Duration, work: impl FnOnce() + Send + 'static) {
    // Only a time that is hundreds of years away is an error.
    if let Ok(at) = DispatchTime::try_from(wait) {
        let _ = DispatchQueue::main().after(at, work);
    }
}

/// Gives the free pages of the memory of the app back to macOS.
fn give_back_memory() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
    }
    // SAFETY: the function is in malloc/malloc.h since macOS 10.7. No zone means all of them, and a goal
    // of 0 as much as there is. It locks each zone, so any thread may call it.
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}
