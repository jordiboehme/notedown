//! What macOS can tell VoiceOver about the library and the settings. The other tests read the words of egui, so
//! they do not see when macOS hears nothing of them.
//!
//! macOS wants all of it on the first thread of the program, so this one has no test harness. eframe is made
//! up: two windows that are never shown, and that get a frame under the same rules.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::time::Duration;

use egui::accesskit::Live;
use egui::{
    Context, FullOutput, RawInput, TextEdit, Ui, ViewportBuilder, ViewportCommand, ViewportId,
    ViewportInfo,
};
use notedown_gui::shell::voice_over::{self, Shell};
use objc2::rc::{Retained, Weak, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSView, NSWindow, NSWindowOcclusionState, NSWindowStyleMask,
};
use objc2_foundation::{
    NSDate, NSDefaultRunLoopMode, NSDictionary, NSPoint, NSRect, NSRunLoop, NSSize, NSString,
    ns_string,
};
use spoken::{Element, elements, find, focused};

#[path = "../src/shell/spoken.rs"]
mod spoken;

// What macOS is told. The program has these two functions of AppKit itself, so accesskit calls them here.

thread_local! {
    static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static TOLD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
extern "C" fn NSAccessibilityPostNotification(_: &AnyObject, name: &NSString) {
    TOLD.with_borrow_mut(|told| told.push(name.to_string()));
}

#[unsafe(no_mangle)]
extern "C" fn NSAccessibilityPostNotificationWithUserInfo(
    _: &AnyObject,
    _: &NSString,
    about: Option<&NSDictionary>,
) {
    let key = ns_string!("AXAnnouncementKey");
    // SAFETY: a dictionary has this method. The text of an announcement is a string.
    let text: Option<Retained<NSString>> =
        unsafe { msg_send![about.expect("it says what"), objectForKey: key] };
    SAID.with_borrow_mut(|said| said.push(text.expect("it has a text").to_string()));
}

// The made-up eframe.

const TITLES: [&str; 2] = ["Library", "Settings"];

fn id(which: usize) -> ViewportId {
    ViewportId::from_hash_of(TITLES[which])
}

struct Own {
    window: Retained<OwnWindow>,
    /// The command to draw although nobody sees it.
    may_draw: bool,
}

#[derive(Default)]
struct Rig {
    ctx: Context,
    is_open: [bool; 2],
    windows: [Option<Own>; 2],
    /// Somebody watches the views of new windows.
    is_watched: bool,
    text: String,
    presses: [usize; 2],
    /// The first try of a frame says something else, and is thrown away.
    tries_twice: bool,
    frames: [usize; 2],
    has_nodes: bool,
    wakes: bool,
}

thread_local! {
    static RIG: RefCell<Rig> = RefCell::default();
    static IS_SEEN: Cell<bool> = const { Cell::new(false) };
    /// The windows that were shown: whether they could be read then, and how many frames they had.
    static SHOWN: RefCell<Vec<(bool, usize)>> = const { RefCell::new(Vec::new()) };
}

fn rig<T>(act: impl FnOnce(&mut Rig) -> T) -> T {
    RIG.with_borrow_mut(act)
}

define_class!(
    /// A window that never comes on the screen.
    // SAFETY: NSWindow can have subclasses, and this one has no Drop.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "NotedownTestWindow"]
    struct OwnWindow;

    impl OwnWindow {
        // SAFETY: the signature is that of NSWindow.
        #[unsafe(method(makeKeyAndOrderFront:))]
        fn show(&self, _: Option<&AnyObject>) {
            let view = self.contentView().expect("it has a view");
            let object: &AnyObject = &view;
            let class = object.class().name().to_string_lossy().into_owned();
            let frames = rig(|rig| rig.frames.iter().sum());
            SHOWN.with_borrow_mut(|shown| shown.push((class.starts_with("AccessKit"), frames)));
        }

        // SAFETY: as above.
        #[unsafe(method(occlusionState))]
        fn occlusion(&self) -> NSWindowOcclusionState {
            match IS_SEEN.get() {
                true => NSWindowOcclusionState::Visible,
                false => NSWindowOcclusionState::empty(),
            }
        }
    }
);

define_class!(
    /// winit draws a frame when macOS wants one of its view.
    // SAFETY: NSView can have subclasses, and this one has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "NotedownTestView"]
    #[ivars = usize]
    struct OwnView;

    impl OwnView {
        // SAFETY: the signature is that of NSView.
        #[unsafe(method(drawRect:))]
        fn draw(&self, _: NSRect) {
            frame(*self.ivars());
        }
    }
);

fn new_window(which: usize) -> Retained<OwnWindow> {
    let mtm = MainThreadMarker::new().expect("this is the main thread");
    let place = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 300.0));
    // SAFETY: these are the initializers of NSWindow and NSView. Rust owns the window, so closing it must not
    // free it.
    let (window, view): (Retained<OwnWindow>, Retained<OwnView>) = unsafe {
        let window = OwnWindow::alloc(mtm).set_ivars(());
        let view = OwnView::alloc(mtm).set_ivars(which);
        let window: Retained<OwnWindow> = msg_send![
            super(window),
            initWithContentRect: place,
            styleMask: NSWindowStyleMask::Titled,
            backing: NSBackingStoreType::Buffered,
            defer: true,
        ];
        window.setReleasedWhenClosed(false);
        (window, msg_send![super(view), initWithFrame: place])
    };
    window.setContentView(Some(&view));
    window
}

/// Watches the view, as AppKit does with the one that has the keyboard.
fn watch(window: &NSWindow, is_on: bool) {
    let view = window.contentView().expect("it has a view");
    let (path, none) = (ns_string!("toolTip"), std::ptr::null_mut::<c_void>());
    // SAFETY: the window watches its own view, and stops before both go. Nobody changes the value.
    unsafe {
        if is_on {
            let () = msg_send![&*view, addObserver: window, forKeyPath: path, options: 0_usize, context: none];
        } else {
            let () = msg_send![&*view, removeObserver: window, forKeyPath: path];
        }
    }
}

/// A frame of the small window.
fn small_frame() {
    let ctx = rig(|rig| rig.ctx.clone());
    voice_over::begins_frame(&ctx);
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        for which in 0..2 {
            if rig(|rig| rig.is_open[which]) {
                let builder = ViewportBuilder::default().with_visible(false);
                ui.show_viewport_deferred(id(which), builder, |_, _| {});
            }
        }
    });
    output.textures_delta.clear();
    for which in 0..2 {
        let is_there = output.viewport_output.get(&id(which));
        let has = rig(|rig| rig.windows[which].is_some());
        if let (Some(_), false) = (is_there, has) {
            let window = new_window(which);
            if rig(|rig| rig.is_watched) {
                watch(&window, true);
            }
            // eframe draws the first one whatever macOS says.
            let may_draw = true;
            rig(|rig| rig.windows[which] = Some(Own { window, may_draw }));
        }
        let paint = ViewportCommand::RequestPaintWhileHidden;
        let own = rig(|rig| match is_there {
            Some(there) => {
                let own = rig.windows[which].as_mut().unwrap();
                own.may_draw |= there.commands.contains(&paint);
                None
            }
            None => rig.windows[which].take(),
        });
        if let Some(own) = own {
            if rig(|rig| rig.is_watched) {
                watch(&own.window, false);
            }
            own.window.close();
        }
    }
}

/// A frame of one of the others.
fn frame(which: usize) {
    let draws = rig(|rig| {
        let own = rig.windows[which].as_mut()?;
        (std::mem::take(&mut own.may_draw) || IS_SEEN.get()).then(|| rig.ctx.clone())
    });
    let Some(ctx) = draws else {
        return;
    };
    let input = RawInput {
        viewport_id: id(which),
        viewports: [ViewportId::ROOT, id(which)]
            .map(|id| (id, ViewportInfo::default()))
            .into_iter()
            .collect(),
        ..RawInput::default()
    };
    rig(|rig| rig.frames[which] += 1);
    let mut output: FullOutput = ctx.run_ui(input, |ui| draw(ui, which));
    output.textures_delta.clear();
}

fn draw(ui: &mut Ui, which: usize) {
    let save = ui.button(format!("Save {}", TITLES[which]));
    if save.clicked() {
        rig(|rig| rig.presses[which] += 1);
    }
    let mut name = "Garden".to_owned();
    ui.add(TextEdit::singleline(&mut name));
    let ctx = ui.ctx().clone();
    let mut text = rig(|rig| rig.text.clone());
    if rig(|rig| std::mem::take(&mut rig.tries_twice)) {
        ctx.request_discard("a test");
        text = "Not this".to_owned();
    }
    if which == 0 && !text.is_empty() {
        let label = ui.label(text);
        ctx.accesskit_node_builder(label.id, |node| node.set_live(Live::Polite));
    }
    let has_nodes = ctx.accesskit_node_builder(save.id, |_| ()).is_some();
    rig(|rig| rig.has_nodes |= has_nodes);
}

// What a test does.

/// For all of them. They take a few seconds.
const LONGEST: Duration = Duration::from_secs(60);

/// Lets the main thread do what waits, and what follows from it.
fn turn() {
    turns(10);
}

/// News of a window that nobody sees come within a tenth of a second.
fn wait_for_news() {
    turns(60);
}

fn turns(count: usize) {
    for _ in 0..count {
        autoreleasepool(|_| {
            let until = NSDate::dateWithTimeIntervalSinceNow(0.005);
            // SAFETY: the mode is a constant of Foundation.
            unsafe {
                NSRunLoop::currentRunLoop().runMode_beforeDate(NSDefaultRunLoopMode, &until);
            }
            if rig(|rig| std::mem::take(&mut rig.wakes)) {
                small_frame();
            }
        });
    }
}

fn open(which: usize) {
    rig(|rig| rig.is_open[which] = true);
    small_frame();
    frame(which);
    turn();
}

fn close(which: usize) {
    rig(|rig| rig.is_open[which] = false);
    small_frame();
    turn();
}

fn window(which: usize) -> Retained<OwnWindow> {
    rig(|rig| {
        rig.windows[which]
            .as_ref()
            .expect("it is open")
            .window
            .clone()
    })
}

fn view(which: usize) -> Retained<NSView> {
    window(which).contentView().expect("it has a view")
}

fn get(which: usize, name: &str) -> Element {
    find(&view(which), name).unwrap_or_else(|| panic!("nothing is named {name}"))
}

fn names(which: usize) -> BTreeSet<String> {
    let all = elements(&view(which));
    let names = all.into_iter().map(|one| one.name);
    names.filter(|name| !name.is_empty()).collect()
}

/// Asks once, and gives what there is after the frame that follows.
fn ask(which: usize) -> BTreeSet<String> {
    elements(&view(which));
    turn();
    names(which)
}

fn frames(which: usize) -> usize {
    rig(|rig| rig.frames[which])
}

fn says(text: &str) {
    rig(|rig| rig.text = text.to_owned());
}

fn said() -> Vec<String> {
    SAID.take()
}

// The tests. Each begins with no window and with an egui that nobody has asked.

fn a_window_can_be_read_before_its_first_frame_shows_it() {
    open(0);
    assert_eq!(SHOWN.take(), [(true, 1)]);
}

fn nothing_is_made_before_somebody_asks() {
    IS_SEEN.set(true);
    open(0);
    let ctx = rig(|rig| rig.ctx.clone());
    ctx.request_repaint_of(id(0));
    wait_for_news();
    assert_eq!(frames(0), 1, "only the first one");
    assert!(!rig(|rig| rig.has_nodes));
}

fn nobody_asks_and_nobody_sees() {
    open(0);
    rig(|rig| rig.ctx.clone()).request_repaint_of(id(0));
    wait_for_news();
    assert_eq!(frames(0), 1, "only the first one");
}

fn macos_gets_roles_and_names() {
    for is_seen in [true, false] {
        IS_SEEN.set(is_seen);
        open(0);
        // The first answer is an empty window.
        assert!(names(0).is_empty());
        turn();
        assert_eq!(get(0, "Save Library").role, "AXButton");
        assert_eq!(get(0, "Garden").role, "AXTextField");
        close(0);
    }
}

fn each_window_has_its_own() {
    open(0);
    open(1);
    assert!(ask(0).contains("Save Library"));
    assert!(ask(1).contains("Save Settings"));
    assert!(!names(0).contains("Save Settings") && !names(1).contains("Save Library"));
    assert!(get(1, "Save Settings").press());
    turn();
    assert_eq!(rig(|rig| rig.presses), [0, 1]);
}

fn a_press_is_one_click() {
    for is_seen in [true, false] {
        IS_SEEN.set(is_seen);
        open(0);
        ask(0);
        assert!(get(0, "Save Library").press());
        turn();
        assert_eq!(rig(|rig| std::mem::take(&mut rig.presses)), [1, 0]);
        close(0);
    }
}

fn a_press_does_not_wait_for_the_next_window() {
    open(0);
    ask(0);
    let button = get(0, "Save Library");
    assert!(button.press());
    close(0);
    open(0);
    ask(0);
    assert_eq!(rig(|rig| rig.presses), [0, 0]);
    assert!(!button.press(), "it is gone");
}

fn a_live_text_is_said_once() {
    open(0);
    says("Reading");
    ask(0);
    said();
    says("Done");
    let ctx = rig(|rig| rig.ctx.clone());
    for _ in 0..3 {
        ctx.request_repaint_of(id(0));
        wait_for_news();
    }
    assert_eq!(said(), ["Done"]);
    // egui draws a frame again when its first try had the wrong sizes.
    for (text, expected) in [("Ready", &["Ready"][..]), ("Ready", &[])] {
        rig(|rig| rig.tries_twice = true);
        says(text);
        ctx.request_repaint_of(id(0));
        wait_for_news();
        assert!(!rig(|rig| rig.tries_twice), "it was drawn");
        assert_eq!(said(), expected);
    }
}

fn news_of_a_window_that_nobody_sees() {
    open(0);
    ask(0);
    let ctx = rig(|rig| rig.ctx.clone());
    for text in ["One", "Two"] {
        says(text);
        let ctx = ctx.clone();
        // As the threads of the library do.
        std::thread::spawn(move || ctx.request_repaint_of(id(0)))
            .join()
            .unwrap();
        wait_for_news();
        assert!(names(0).contains(text), "{text}");
    }
    let before = frames(0);
    wait_for_news();
    assert_eq!(frames(0), before, "nothing draws without news");
}

fn a_window_that_nobody_has_asked_about_is_left_alone() {
    open(0);
    open(1);
    ask(0);
    rig(|rig| rig.ctx.clone()).request_repaint_of(id(1));
    wait_for_news();
    assert_eq!(frames(1), 1, "only the first one");
}

fn many_news_are_few_frames() {
    open(0);
    ask(0);
    wait_for_news();
    let before = frames(0);
    for _ in 0..8 {
        rig(|rig| rig.ctx.clone()).request_repaint_of(id(0));
        turns(2);
        std::thread::sleep(Duration::from_millis(15));
    }
    wait_for_news();
    let drawn = frames(0) - before;
    assert!((1..=3).contains(&drawn), "{drawn}");
}

fn the_focus_goes_with_voiceover() {
    open(0);
    ask(0);
    let focused = || focused(&view(0)).map(|one| one.name);
    get(0, "Garden").focus();
    turn();
    assert_eq!(focused(), None, "another window has the keyboard");
    TOLD.take();
    voice_over::focus(&window(0), true);
    assert_eq!(focused().as_deref(), Some("Garden"));
    let changed = |told: &Vec<String>| told.iter().any(|one| one == "AXFocusedUIElementChanged");
    assert!(changed(&TOLD.take()));
    get(0, "Save Library").focus();
    turn();
    assert_eq!(focused().as_deref(), Some("Save Library"));
    assert!(changed(&TOLD.take()));
    voice_over::focus(&window(0), false);
    assert_eq!(focused(), None);
}

fn the_keyboard_can_come_before_the_question() {
    open(0);
    voice_over::focus(&window(0), true);
    ask(0);
    get(0, "Garden").focus();
    turn();
    assert_eq!(
        focused(&view(0)).map(|one| one.name).as_deref(),
        Some("Garden")
    );
}

fn nothing_stays_of_closed_windows() {
    for _ in 0..20 {
        let gone = autoreleasepool(|_| {
            open(0);
            assert!(ask(0).contains("Save Library"));
            get(0, "Save Library").press();
            let gone = (
                Weak::from_retained(&window(0)),
                Weak::from_retained(&view(0)),
            );
            close(0);
            gone
        });
        assert!(gone.0.load().is_none(), "the window is there");
        assert!(gone.1.load().is_none(), "its view is there");
    }
}

/// It cannot be read then, but the app goes on.
fn a_view_that_somebody_watches_is_left_alone() {
    rig(|rig| rig.is_watched = true);
    open(0);
    assert_eq!(SHOWN.take().len(), 1, "it is shown all the same");
    assert!(ask(0).is_empty());
}

fn main() {
    macro_rules! tests {
        ($($name:ident),* $(,)?) => { [$((stringify!($name), $name as fn())),*] };
    }
    let all = tests![
        a_window_can_be_read_before_its_first_frame_shows_it,
        nothing_is_made_before_somebody_asks,
        nobody_asks_and_nobody_sees,
        macos_gets_roles_and_names,
        each_window_has_its_own,
        a_press_is_one_click,
        a_press_does_not_wait_for_the_next_window,
        a_live_text_is_said_once,
        news_of_a_window_that_nobody_sees,
        a_window_that_nobody_has_asked_about_is_left_alone,
        many_news_are_few_frames,
        the_focus_goes_with_voiceover,
        the_keyboard_can_come_before_the_question,
        nothing_stays_of_closed_windows,
        a_view_that_somebody_watches_is_left_alone,
    ];
    // The words that `cargo test` takes: a part of a name, and options that mean nothing here.
    let mut wanted = Vec::new();
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        match word.as_str() {
            "--test-threads" => drop(words.next()),
            option if option.starts_with('-') => {}
            _ => wanted.push(word),
        }
    }
    std::thread::spawn(|| {
        std::thread::sleep(LONGEST);
        println!("a test hangs");
        std::process::exit(1);
    });
    let (mut passed, mut failed) = (0, 0);
    for (name, test) in all {
        if !wanted.is_empty() && !wanted.iter().any(|one| name.contains(one.as_str())) {
            continue;
        }
        let shell = Shell {
            window: |wanted| {
                let which = (0..2).find(|which| id(*which) == wanted)?;
                rig(|rig| Some(rig.windows[which].as_ref()?.window.clone().into_super()))
            },
            wake: || rig(|rig| rig.wakes = true),
        };
        let ctx = rig(|rig| rig.ctx.clone());
        // As eframe does: windows of their own.
        ctx.set_embed_viewports(false);
        voice_over::follow(&ctx, shell);
        let is_well = std::panic::catch_unwind(test).is_ok();
        close(0);
        close(1);
        println!("test {name} ... {}", if is_well { "ok" } else { "FAILED" });
        (passed, failed) = (
            passed + usize::from(is_well),
            failed + usize::from(!is_well),
        );
        RIG.take();
        IS_SEEN.set(false);
        SHOWN.take();
        SAID.take();
        TOLD.take();
    }
    println!("{passed} passed, {failed} failed");
    std::process::exit(i32::from(failed > 0 || passed == 0));
}
