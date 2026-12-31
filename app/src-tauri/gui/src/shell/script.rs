//! Runs through the app by itself and measures it. Only in a build with made-up notes.
//!
//! It makes no mouse and no key events: a click on the icon goes in where tray-icon would send it, and all
//! else where the menus do. It takes the focus once for the small window and once for the library.
//!
//! The first run in a folder ends with Quit while a message of macOS is open. The second one asks as VoiceOver
//! does, and ends with a log out while a menu is open.
//!
//! It needs a display that is on and not locked. Without one macOS never says that a window is hidden, and a
//! fault with hidden windows stays unseen.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dispatch2::DispatchQueue;
use notedown_app_core::menu_model::{OPEN_LIBRARY_ID, SETTINGS_ID};
use notedown_app_core::notify::{LibraryAt, Target};
use notedown_app_model::panel::Action;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSScreen, NSView, NSWindow};
use objc2_foundation::ns_string;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

use super::dialogs;
use super::inbox::Message;
use super::listen::{Sent, send_to_self};
use super::mac::{self, Mac};
use super::start::Places;
use super::state::{LIBRARY_TITLE, SETTINGS_TITLE};
use super::tray::area;
use crate::fake::FakeCore;

mod voice;

/// The longest run. After it the program ends, whatever it does.
const LIMIT: Duration = Duration::from_secs(90);
const REST: Duration = Duration::from_secs(5);
/// In percent of one core.
const MOST_CPU: f64 = 1.0;
/// What 20 openings may keep, in MB. A thread that stays with each window makes it 0.9.
const KEPT: f64 = 0.6;
/// An opening takes about 50 ms, also on a busy Mac.
const SLOWEST: Duration = Duration::from_millis(250);
const MB: f64 = 1_000_000.0;
const MOMENT: Duration = Duration::from_millis(400);

static FRAMES: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static SEEN: Mutex<Option<Instant>> = Mutex::new(None);
/// The app does not come to the front.
static IS_QUIET: AtomicBool = AtomicBool::new(false);
static HAS_FAILED: AtomicBool = AtomicBool::new(false);

/// What draws.
#[derive(Clone, Copy)]
pub enum Drawn {
    Small,
    Library,
    Settings,
    /// eframe woke up and drew nothing.
    Nothing,
}

pub fn count(what: Drawn) {
    FRAMES[what as usize].fetch_add(1, Ordering::SeqCst);
}

/// Somebody can see a window now.
pub fn window_is_seen() {
    *SEEN.lock().unwrap() = Some(Instant::now());
}

/// The clipboard belongs to the user, so nothing is copied.
pub fn copy_image(_: &[u8]) -> bool {
    println!("a page would be copied now");
    true
}

/// The share menu could send something, so it does not open.
pub fn share(_: &NSView, _: &Path, _: (f64, f64)) -> bool {
    println!("a page would be shared now");
    true
}

pub fn is_quiet() -> bool {
    IS_QUIET.load(Ordering::SeqCst)
}

/// Why this run says nothing.
fn why_void(is_asleep: bool, is_locked: Option<bool>) -> Option<&'static str> {
    match (is_asleep, is_locked) {
        (true, _) => Some("the display is off"),
        (_, None) => Some("nobody is logged in at the display"),
        (_, Some(true)) => Some("the Mac is locked"),
        (false, Some(false)) => None,
    }
}

fn is_asleep() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayIsAsleep(display: u32) -> u32;
    }
    // SAFETY: both are in CGDirectDisplay.h, take only numbers and may be called on any thread.
    unsafe { CGDisplayIsAsleep(CGMainDisplayID()) != 0 }
}

/// `None` without a session at the display.
fn is_locked() -> Option<bool> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSessionCopyCurrentDictionary() -> *mut AnyObject;
    }
    // SAFETY: the call is in CGSession.h. It gives a new CFDictionary or null, and the caller releases it. A
    // CFDictionary is an NSDictionary too.
    let session = unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary()) }?;
    let key = ns_string!("CGSSessionScreenIsLocked");
    // SAFETY: `session` is an NSDictionary. The value is a boolean number, and is there only while the Mac
    // is locked.
    let is_locked: Option<Retained<AnyObject>> = unsafe { msg_send![&session, objectForKey: key] };
    Some(is_locked.is_some_and(|is| unsafe { msg_send![&is, boolValue] }))
}

/// Ends the run when nobody could see its windows. It is no failure of the app, and no success.
fn ends_when_void() {
    if let Some(why) = why_void(is_asleep(), is_locked()) {
        println!("VOID: {why}, so this run says nothing. Start it again with the display on.");
        std::process::exit(5);
    }
}

pub fn start(places: Places, core: Arc<FakeCore>) {
    ends_when_void();
    // The run before wrote it at its end.
    let is_first = !places.config.join("windows.json").exists();
    let socket = places.socket;
    std::thread::spawn(|| {
        let from = Instant::now();
        while from.elapsed() < LIMIT {
            wait(Duration::from_secs(1));
            // It can go off in between.
            ends_when_void();
        }
        println!("FAIL: the script took too long");
        std::process::exit(3);
    });
    std::thread::spawn(move || {
        if is_first {
            run(&socket, &core);
        } else {
            run_again();
        }
    });
}

fn on_main<T: Send + 'static>(act: impl FnOnce(&Mac) -> T + Send + 'static) -> T {
    let (tell, told) = std::sync::mpsc::channel();
    DispatchQueue::main().exec_async(move || {
        let _ = tell.send(mac::with(act));
    });
    told.recv().unwrap().unwrap()
}

fn send(message: Message) {
    on_main(move |mac| mac.inbox().send(message));
}

fn menu(id: &str) {
    send(Message::Menu(id.to_owned()));
}

fn check(what: &str, is_right: bool) {
    println!("{}: {what}", if is_right { "ok" } else { "FAIL" });
    if !is_right {
        HAS_FAILED.store(true, Ordering::SeqCst);
    }
}

fn wait(duration: Duration) {
    std::thread::sleep(duration);
}

/// Waits until it is so, two seconds at most.
fn soon(what: &str, is_so: impl Fn(&Mac) -> bool + Send + Copy + 'static) {
    let until = Instant::now() + Duration::from_secs(2);
    let mut is_right = on_main(is_so);
    while !is_right && Instant::now() < until {
        wait(Duration::from_millis(20));
        is_right = on_main(is_so);
    }
    check(what, is_right);
}

fn click_icon() {
    on_main(|mac| {
        let Some(icon) = mac.tray.as_ref().map(|tray| tray.icon()) else {
            return;
        };
        let Some(rect) = icon.rect() else {
            return;
        };
        for button_state in [MouseButtonState::Down, MouseButtonState::Up] {
            let event = TrayIconEvent::Click {
                id: icon.id().clone(),
                position: rect.position,
                rect,
                button: MouseButton::Left,
                button_state,
            };
            mac::on_icon(&event, mac.inbox());
        }
    });
}

/// The time from `act` until its window is seen.
fn time(what: &str, act: impl FnOnce()) {
    *SEEN.lock().unwrap() = None;
    let from = Instant::now();
    act();
    while from.elapsed() < Duration::from_secs(3) {
        if let Some(seen) = *SEEN.lock().unwrap() {
            let ms = seen.duration_since(from).as_millis();
            return println!("{what}: {ms} ms until it is seen");
        }
        wait(Duration::from_millis(1));
    }
    check(what, false);
}

fn cpu() -> Duration {
    // SAFETY: zeros are a valid `rusage`, and the call fills the one that it gets.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    };
    let time = |t: libc::timeval| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
    time(usage.ru_utime) + time(usage.ru_stime)
}

/// What the Activity Monitor calls the memory of the app, in MB.
fn memory() -> f64 {
    // SAFETY: zeros are a valid `rusage_info_v2`, and the call writes no more than this version has.
    let bytes = unsafe {
        let mut info: libc::rusage_info_v2 = std::mem::zeroed();
        let to = std::ptr::from_mut(&mut info).cast();
        libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V2, to);
        info.ri_phys_footprint
    };
    bytes as f64 / MB
}

/// What the app has not given back to its allocator, in MB. It says more about a leak than the memory of the
/// app, which goes up and down by 10 MB with what the allocator and the graphics card keep for later.
fn in_use() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct Statistics {
        blocks: std::ffi::c_uint,
        in_use: usize,
        most: usize,
        allocated: usize,
    }
    unsafe extern "C" {
        fn malloc_zone_statistics(zone: *mut std::ffi::c_void, to: *mut Statistics);
    }
    let mut now = Statistics::default();
    // SAFETY: the struct is the `malloc_statistics_t` of malloc/malloc.h, and no zone means all of them.
    unsafe { malloc_zone_statistics(std::ptr::null_mut(), &mut now) };
    now.in_use as f64 / MB
}

/// Gives how often something was drawn.
fn rest(what: &str) -> u32 {
    let draws = || FRAMES.each_ref().map(|n| n.load(Ordering::SeqCst));
    let (before, cpu_before) = (draws(), cpu());
    wait(REST);
    let (after, used) = (draws(), cpu() - cpu_before);
    let [small, library, settings, turns] = [0, 1, 2, 3].map(|n| after[n] - before[n]);
    let part = used.as_secs_f64() / REST.as_secs_f64() * 100.0;
    println!(
        "rest, {what}: {small} + {library} + {settings} draws and {turns} turns in 5 s, {part:.2} % CPU, {:.0} MB",
        memory()
    );
    check("no CPU at rest", part < MOST_CPU);
    small + library + settings
}

fn has_dock_icon(mac: &Mac) -> bool {
    let app = NSApplication::sharedApplication(mac.mtm());
    app.activationPolicy() == NSApplicationActivationPolicy::Regular
}

/// For macOS a window in the Dock is not visible, but it is there.
fn is_open(mac: &Mac, title: &str) -> bool {
    mac::window(title, mac.mtm())
        .is_some_and(|window| window.isVisible() || window.isMiniaturized())
}

fn close(title: &'static str) {
    on_main(move |mac| {
        // The same as a click on its red button.
        if let Some(window) = mac::window(title, mac.mtm()) {
            window.performClose(None);
        }
    });
}

fn is_seen(window: &NSWindow) -> bool {
    window.isVisible() && window.alphaValue() > 0.9
}

fn run(socket: &Path, core: &FakeCore) {
    wait(Duration::from_secs(2));
    check("no Dock icon at the start", !on_main(has_dock_icon));
    println!("memory after the start: {:.0} MB", memory());
    check("no draws", rest("nothing open") == 0);

    time("small window", click_icon);
    wait(MOMENT);
    let (place, screens, icon) = on_main(|mac| {
        let screens = NSScreen::screens(mac.mtm());
        let screens: Vec<_> = screens.iter().map(|one| area(one.visibleFrame())).collect();
        let icon = mac.tray.as_ref().and_then(|tray| tray.area(mac.mtm()));
        (area(mac.small().frame()), screens, icon)
    });
    println!("small window {place:?}, icon {icon:?}");
    let is_inside = screens.iter().any(|screen| {
        place.x >= screen.x
            && place.right() <= screen.right()
            && place.y >= screen.y
            && place.top() <= screen.top()
    });
    check("the small window is whole on a screen", is_inside);
    check("nothing is in the Dock for it", !on_main(has_dock_icon));
    check("no draws", rest("small window open") == 0);
    click_icon();
    soon("the second click closes it", |mac| !mac.small().isVisible());

    wait(MOMENT);
    let told = UnixStream::connect(socket).and_then(|mut to| to.write_all(b"/\0\0"));
    check("a second start is heard", told.is_ok());
    soon("and shows the small window", |mac| is_seen(mac.small()));
    IS_QUIET.store(true, Ordering::SeqCst);
    click_icon();
    soon("which closes again", |mac| !mac.small().isVisible());
    time("small window, second time", click_icon);
    click_icon();

    IS_QUIET.store(false, Ordering::SeqCst);
    time("library", || menu(OPEN_LIBRARY_ID));
    IS_QUIET.store(true, Ordering::SeqCst);
    check("it is in the Dock", on_main(has_dock_icon));
    let path = "INBOX/Garden plan.note".to_owned();
    send(Message::Notice(Target::Library(LibraryAt::Note { path })));
    wait(Duration::from_secs(2));
    file_job("with the library open");
    println!(
        "memory with the library and a note open: {:.0} MB",
        memory()
    );
    menu(SETTINGS_ID);
    soon("the settings open", |mac| is_open(mac, SETTINGS_TITLE));
    wait(MOMENT);
    close(SETTINGS_TITLE);
    soon("and close", |mac| !is_open(mac, SETTINGS_TITLE));
    check("the Dock icon stays", on_main(has_dock_icon));
    library_to_dock();
    // egui cannot take back a frame that was ordered for later while somebody could see the window.
    let is_still = rest("library in the Dock") == 0 || rest("library in the Dock, once more") == 0;
    check("no draws", is_still);
    // The animation of macOS is in it.
    time("library out of the Dock", || menu(OPEN_LIBRARY_ID));
    library_to_dock();
    close_library();
    soon("the Dock icon goes with the last window", |mac| {
        !has_dock_icon(mac)
    });
    wait(Duration::from_secs(10));
    file_job("without a window");
    let after_one = in_use();
    println!(
        "memory 10 s after closing: {:.0} MB, {after_one:.1} MB in use",
        memory()
    );

    let mut slowest = Duration::ZERO;
    for n in 0..20 {
        if n % 5 == 0 {
            println!("memory: {:.0} MB", memory());
        }
        *SEEN.lock().unwrap() = None;
        let from = Instant::now();
        menu(OPEN_LIBRARY_ID);
        while SEEN.lock().unwrap().is_none() && from.elapsed() < Duration::from_secs(3) {
            wait(Duration::from_millis(5));
        }
        slowest = slowest.max(from.elapsed());
        wait(Duration::from_millis(200));
        close_library();
        wait(Duration::from_millis(200));
    }
    wait(Duration::from_secs(10));
    let after_all = in_use();
    println!(
        "memory after 20 more openings: {:.0} MB, {after_all:.1} MB in use, slowest opening {} ms",
        memory(),
        slowest.as_millis()
    );
    check("20 openings keep no memory", after_all < after_one + KEPT);
    check("each opening is fast", slowest < SLOWEST);

    send_event(Sent::Reopen);
    soon("a click in the Dock shows the small window", |mac| {
        is_seen(mac.small())
    });
    click_icon();
    soon("closed again", |mac| !mac.small().isVisible());
    core.works.store(true, Ordering::SeqCst);
    send_event(Sent::Quit);
    soon("while a backup runs, quit asks", |mac| is_seen(mac.small()));
    click_icon();
    soon("a click is no answer", |mac| !mac.small().isVisible());
    core.works.store(false, Ordering::SeqCst);
    send(Message::Failed("A message of the scripted run.".to_owned()));
    soon("a message of macOS is open", has_message);
    says_result();
    ends("Quit with an open message", Sent::Quit);
}

fn run_again() {
    IS_QUIET.store(true, Ordering::SeqCst);
    wait(Duration::from_secs(2));
    file_job("before any window was open");
    check("no draws", rest("nothing open") == 0);
    voice::run();
    click_icon();
    soon("the small window opens", |mac| is_seen(mac.small()));
    send(Message::Panel(Action::PauseMenu, egui::Pos2::ZERO));
    soon("a menu is open", |_| dialogs::has_menu());
    says_result();
    ends("a log out with an open menu", Sent::ShutDown);
}

/// Nothing else happens in the app meanwhile, so the answer has to wake it.
fn file_job(when: &str) {
    let is_busy = |mac: &Mac| mac.state().is_some_and(|state| state.has_work());
    let starts = on_main(move |mac| {
        if let Some(mut state) = mac.state() {
            state.changes_a_file();
        }
        is_busy(mac)
    });
    check("a change of a file starts", starts);
    soon(&format!("and ends, {when}"), move |mac| !is_busy(mac));
}

fn has_message(mac: &Mac) -> bool {
    let app = NSApplication::sharedApplication(mac.mtm());
    app.modalWindow().is_some()
}

/// The app has to be gone soon.
fn ends(how: &str, event: Sent) {
    println!("{how}");
    let from = Instant::now();
    send_event(event);
    while from.elapsed() < Duration::from_secs(5) {
        wait(Duration::from_millis(50));
        println!("still there after {} ms", from.elapsed().as_millis());
    }
    println!("FAIL: the app did not end");
    std::process::exit(4);
}

fn says_result() {
    ends_when_void();
    let is_well = !HAS_FAILED.load(Ordering::SeqCst);
    println!(
        "{}",
        if is_well {
            "ALL WELL"
        } else {
            "SOMETHING FAILED"
        }
    );
}

fn send_event(event: Sent) {
    on_main(move |_| send_to_self(event));
}

fn library_to_dock() {
    on_main(|mac| {
        if let Some(window) = mac::window(LIBRARY_TITLE, mac.mtm()) {
            window.miniaturize(None);
        }
    });
    wait(Duration::from_secs(1));
}

fn close_library() {
    close(LIBRARY_TITLE);
    let until = Instant::now() + Duration::from_secs(2);
    while on_main(|mac| is_open(mac, LIBRARY_TITLE)) && Instant::now() < until {
        wait(Duration::from_millis(10));
    }
    check(
        "the library closes",
        !on_main(|mac| is_open(mac, LIBRARY_TITLE)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_display_that_is_on_and_not_locked_counts() {
        assert_eq!(why_void(false, Some(false)), None);
        assert_eq!(why_void(true, Some(false)), Some("the display is off"));
        assert_eq!(why_void(true, Some(true)), Some("the display is off"));
        assert_eq!(why_void(false, Some(true)), Some("the Mac is locked"));
        let nobody = "nobody is logged in at the display";
        assert_eq!(why_void(false, None), Some(nobody));
    }
}
