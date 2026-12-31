//! What VoiceOver reads in the library and in the settings, and what it does there.
//!
//! eframe 0.38.1 tells macOS only about the root window, which is the small one. It throws away what egui says
//! about the controls of the others. So each other window gets the same adapter of accesskit from here. When a
//! new eframe does it (<https://github.com/emilk/egui/pull/8810>), this file can go: two adapters on one view
//! end the app.
//!
//! macOS asks the view of a window, and nothing is made before it does. The first answer is an empty window.
//! Then egui describes the controls in each frame, for all windows, until the app ends.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use accesskit_macos::{QueuedEvents, SubclassingAdapter};
use dispatch2::{DispatchQueue, DispatchTime};
use egui::accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use egui::{Context, Event, FullOutput, Plugin, RawInput, ViewportCommand, ViewportId};
use objc2::msg_send;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::{NSView, NSWindow, NSWindowOcclusionState};

/// How long news of a window that nobody sees can wait. eframe draws such a window as often as this at most.
const SOON: Duration = Duration::from_millis(100);

/// What it needs of the app. All of it is called on the main thread.
#[derive(Clone, Copy)]
pub struct Shell {
    /// The window of macOS for one of egui.
    pub window: fn(ViewportId) -> Option<Retained<NSWindow>>,
    /// Makes eframe begin a frame of the small window, also when nobody sees it.
    pub wake: fn(),
}

/// A window that VoiceOver can read.
struct Read {
    id: ViewportId,
    window: Weak<NSWindow>,
    adapter: SubclassingAdapter,
    has_asked: Rc<Cell<bool>>,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Read>> = const { RefCell::new(Vec::new()) };
    /// What VoiceOver did, for the next frame of the window.
    static DONE: RefCell<Vec<(ViewportId, ActionRequest)>> = const { RefCell::new(Vec::new()) };
    /// Windows that nobody sees, and that get a frame with the next one of the small window.
    static UNSEEN: RefCell<Vec<ViewportId>> = const { RefCell::new(Vec::new()) };
    /// Windows that have news, and that are looked at soon.
    static NEWS: RefCell<Vec<ViewportId>> = const { RefCell::new(Vec::new()) };
    /// egui hears of a frame from here, so it is no news.
    static IS_OURS: Cell<bool> = const { Cell::new(false) };
}

/// From now on each window that egui opens beside the small one can be read. Make them hidden: macOS wants the
/// adapter before a window is seen, so they are shown from here.
pub fn follow(ctx: &Context, shell: Shell) {
    let is_asked = Arc::new(AtomicBool::new(false));
    ctx.add_plugin(Windows {
        shell,
        is_asked: is_asked.clone(),
        drawn: ViewportId::ROOT,
        known: Vec::new(),
    });
    // Any thread can have news for a window. egui is locked meanwhile.
    ctx.set_repaint_observer(move |asked| {
        let id = asked.viewport_id;
        if is_asked.load(Ordering::Relaxed) && asked.delay.is_zero() && !IS_OURS.get() {
            DispatchQueue::main().exec_async(move || has_news(id, shell));
        }
    });
}

/// The keyboard went to this window, or left it.
pub fn focus(window: &NSWindow, has_it: bool) {
    let events = WINDOWS.with_borrow_mut(|all| {
        let is_it = |one: &&mut Read| one.window.load().is_some_and(|its| *its == *window);
        let one = all.iter_mut().find(is_it)?;
        one.adapter.update_view_focus_state(has_it)
    });
    raise(events);
}

/// Call it for each frame of the small window, also when eframe draws nothing of it. eframe reads there what
/// the other windows are told.
pub fn begins_frame(ctx: &Context) {
    for id in UNSEEN.take() {
        IS_OURS.set(true);
        ctx.send_viewport_cmd_to(id, ViewportCommand::RequestPaintWhileHidden);
        IS_OURS.set(false);
        // After this frame.
        DispatchQueue::main().exec_async(move || window_of(id).iter().for_each(|one| draw(one)));
    }
}

fn window_of(id: ViewportId) -> Option<Retained<NSWindow>> {
    WINDOWS.with_borrow(|all| all.iter().find(|one| one.id == id)?.window.load())
}

/// Draws a frame of the window now. For winit this is macOS that wants one. The way through egui does not work:
/// eframe drops a wish for a window that nobody sees, and egui does not wish for the same frame again.
fn draw(window: &NSWindow) {
    if let Some(view) = window.contentView() {
        view.drawRect(view.bounds());
    }
}

/// Draws a frame of the window soon, also when nobody sees it.
fn needs_frame(id: ViewportId, shell: Shell) {
    let Some(window) = window_of(id) else {
        return;
    };
    if is_seen(&window) {
        return draw(&window);
    }
    UNSEEN.with_borrow_mut(|unseen| {
        if !unseen.contains(&id) {
            unseen.push(id);
        }
    });
    (shell.wake)();
}

fn is_seen(window: &NSWindow) -> bool {
    let state = window.occlusionState();
    state.contains(NSWindowOcclusionState::Visible)
}

/// egui wants a frame of this window. When nobody sees it, eframe draws none, and VoiceOver would read what was
/// there before.
fn has_news(id: ViewportId, shell: Shell) {
    let is_asked =
        WINDOWS.with_borrow(|all| all.iter().any(|one| one.id == id && one.has_asked.get()));
    if !is_asked || NEWS.with_borrow(|news| news.contains(&id)) {
        return;
    }
    NEWS.with_borrow_mut(|news| news.push(id));
    let look = move || {
        NEWS.with_borrow_mut(|news| news.retain(|one| *one != id));
        // eframe draws a window that somebody sees.
        if window_of(id).is_some_and(|window| !is_seen(&window)) {
            needs_frame(id, shell);
        }
    };
    if let Ok(at) = DispatchTime::try_from(SOON) {
        let _ = DispatchQueue::main().after(at, look);
    }
}

/// Tells macOS what changed. It may ask back at once, so nothing may be borrowed here.
fn raise(events: Option<QueuedEvents>) {
    if let Some(events) = events {
        events.raise();
    }
}

/// egui describes a window of which it draws a frame. This takes it, and brings what VoiceOver does.
struct Windows {
    shell: Shell,
    /// Somebody has asked about a window.
    is_asked: Arc<AtomicBool>,
    /// The window of this frame.
    drawn: ViewportId,
    /// The windows that had a frame, without the small one.
    known: Vec<ViewportId>,
}

impl Plugin for Windows {
    fn debug_name(&self) -> &'static str {
        "voice over"
    }

    fn input_hook(&mut self, _: &Context, input: &mut RawInput) {
        self.drawn = input.viewport_id;
        DONE.with_borrow_mut(|done| {
            let own = done.extract_if(.., |(id, _)| *id == self.drawn);
            let own = own.map(|(_, request)| Event::AccessKitActionRequest(request));
            input.events.extend(own);
        });
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        if self.drawn == ViewportId::ROOT {
            // Only a frame of the small window takes others away.
            return self.compare(output);
        }
        if !self.known.contains(&self.drawn) {
            self.known.push(self.drawn);
            self.show(ctx);
        }
        // egui throws this frame away and draws it once more.
        let most = ctx.options(|options| options.max_passes.get());
        let said = &mut output.platform_output;
        let is_last = !said.requested_discard() || said.num_completed_passes >= most;
        let Some(update) = said.accesskit_update.take().filter(|_| is_last) else {
            return;
        };
        raise(WINDOWS.with_borrow_mut(|all| {
            let one = all.iter_mut().find(|one| one.id == self.drawn)?;
            one.adapter.update_if_active(|| update)
        }));
    }
}

impl Windows {
    fn compare(&mut self, output: &FullOutput) {
        let is_there = |id: &ViewportId| output.viewport_output.contains_key(id);
        if !self.known.iter().all(is_there) {
            self.known.retain(is_there);
            // eframe closes the window after this.
            let gone = WINDOWS.with_borrow_mut(|all| {
                let gone = all.extract_if(.., |one| !is_there(&one.id));
                gone.collect::<Vec<_>>()
            });
            drop(gone);
            DONE.with_borrow_mut(|done| done.retain(|(id, _)| is_there(id)));
        }
    }

    /// Makes the window of the first frame readable, and shows it. Not later: eframe draws a hidden window
    /// again and again, and lets nothing else run meanwhile.
    fn show(&self, ctx: &Context) {
        let (id, shell) = (self.drawn, self.shell);
        let Some(window) = (shell.window)(id) else {
            return;
        };
        match window.contentView() {
            Some(view) if can_have(&view) => {
                let has_asked = Rc::new(Cell::new(false));
                let first = First {
                    ctx: ctx.clone(),
                    does: Does { id, shell },
                    is_asked: self.is_asked.clone(),
                    has_asked: has_asked.clone(),
                };
                let to = std::ptr::from_ref(&*view).cast_mut().cast();
                // SAFETY: the view lives, and the adapter keeps it. This is the main thread.
                let adapter = unsafe { SubclassingAdapter::new(to, first, Does { id, shell }) };
                let read = Read {
                    id,
                    window: Weak::from_retained(&window),
                    adapter,
                    has_asked,
                };
                WINDOWS.with_borrow_mut(|all| all.push(read));
            }
            _ => eprintln!("notedown: VoiceOver cannot read a window"),
        }
        window.makeKeyAndOrderFront(None);
    }
}

/// The adapter ends the app when somebody observes the view already: then it has a class that hides itself.
fn can_have(view: &NSView) -> bool {
    let object: &AnyObject = view;
    // SAFETY: each object has this method.
    let says: &AnyClass = unsafe { msg_send![view, class] };
    std::ptr::eq(says, object.class())
}

/// Somebody asks what is in the window for the first time.
struct First {
    ctx: Context,
    does: Does,
    is_asked: Arc<AtomicBool>,
    has_asked: Rc<Cell<bool>>,
}

impl ActivationHandler for First {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.has_asked.set(true);
        self.is_asked.store(true, Ordering::Relaxed);
        self.ctx.enable_accesskit();
        self.does.soon();
        // egui knows it only after a frame.
        None
    }
}

#[derive(Clone, Copy)]
struct Does {
    id: ViewportId,
    shell: Shell,
}

impl Does {
    /// Not now: macOS waits for an answer.
    fn soon(self) {
        DispatchQueue::main().exec_async(move || needs_frame(self.id, self.shell));
    }
}

impl ActionHandler for Does {
    fn do_action(&mut self, request: ActionRequest) {
        DONE.with_borrow_mut(|done| done.push((self.id, request)));
        self.soon();
    }
}
