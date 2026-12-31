//! Asks macOS what VoiceOver can read in the windows, and presses with it. VoiceOver itself stays off.

use std::time::Duration;

use notedown_app_core::menu_model::{OPEN_LIBRARY_ID, SETTINGS_ID};
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAlert, NSBackingStoreType, NSView, NSWindow, NSWindowDidBecomeKeyNotification,
    NSWindowDidResignKeyNotification, NSWindowOcclusionState, NSWindowStyleMask,
};
use objc2_foundation::{NSNotificationCenter, NSString};

use super::{
    MOMENT, check, close, close_library, in_use, is_open, library_to_dock, menu, on_main, rest,
    soon, wait,
};
use crate::shell::mac::{self, Mac};
use crate::shell::spoken::{elements, find, focused};
use crate::shell::state::{LIBRARY_TITLE, SETTINGS_TITLE};

/// What ten openings may keep, in MB, as in the run without VoiceOver.
const KEPT: f64 = 0.6;
const COVER: &str = "Cover of the scripted run";

pub fn run() {
    menu(SETTINGS_ID);
    soon("the settings open", |mac| is_open(mac, SETTINGS_TITLE));
    wait(MOMENT);
    hears(SETTINGS_TITLE, "AXButton", "General");
    presses(SETTINGS_TITLE, "OCR", "Pause OCR");

    menu(OPEN_LIBRARY_ID);
    soon("the library opens", |mac| is_open(mac, LIBRARY_TITLE));
    wait(MOMENT);
    hears(LIBRARY_TITLE, "AXTextField", "Search");
    presses(LIBRARY_TITLE, "All notes,", "All notes");
    focus_follows();

    below_another();
    a_dialog();
    library_to_dock();
    presses(LIBRARY_TITLE, "New,", "New notes");
    let is_still = rest("VoiceOver, library in the Dock") == 0
        || rest("VoiceOver, library in the Dock, once more") == 0;
    check("no draws for VoiceOver when nothing changes", is_still);

    close(SETTINGS_TITLE);
    close_library();
    many_openings();
}

fn view(mac: &Mac, title: &str) -> Option<Retained<NSView>> {
    mac::window(title, mac.mtm())?.contentView()
}

fn has(mac: &Mac, title: &str, name: &str) -> bool {
    view(mac, title).is_some_and(|view| find(&view, name).is_some())
}

/// The first answer is an empty window. It makes egui say what is in it.
fn hears(title: &'static str, role: &'static str, name: &'static str) {
    soon(&format!("macOS finds {name} in {title}"), move |mac| {
        let found = view(mac, title).and_then(|view| find(&view, name));
        found.is_some_and(|found| found.role == role)
    });
    on_main(move |mac| {
        let all = view(mac, title).map(|view| elements(&view));
        let all = all.unwrap_or_default();
        println!("{title}: {} elements for VoiceOver", all.len());
        for one in all.iter().filter(|one| !one.name.is_empty()).take(12) {
            println!("    {} {:?}", one.role, one.name);
        }
    });
}

/// Presses what begins with `name`, and waits for what comes then.
fn presses(title: &'static str, name: &'static str, then: &'static str) {
    let found = move |mac: &Mac| {
        let view = view(mac, title)?;
        let all = elements(&view);
        all.into_iter().find(|one| one.name.starts_with(name))
    };
    soon(&format!("{name} is there"), move |mac| found(mac).is_some());
    let is_new = !on_main(move |mac| has(mac, title, then));
    let is_pressed = on_main(move |mac| found(mac).is_some_and(|found| found.press()));
    check(
        &format!("macOS presses {name} in {title}"),
        is_new && is_pressed,
    );
    soon(&format!("and finds {then}"), move |mac| {
        has(mac, title, then)
    });
}

/// The app is not in front, so macOS gives none of its windows the keyboard. This says that it did, as macOS
/// would.
fn focus_follows() {
    let says = |has_it: bool| {
        on_main(move |mac| {
            // SAFETY: the names are of AppKit and never change.
            let name = unsafe {
                match has_it {
                    true => NSWindowDidBecomeKeyNotification,
                    false => NSWindowDidResignKeyNotification,
                }
            };
            let window = mac::window(LIBRARY_TITLE, mac.mtm());
            let window: Option<&AnyObject> = window.as_deref().map(|window| window.as_ref());
            let center = NSNotificationCenter::defaultCenter();
            // SAFETY: the message is about a window, as the name says.
            unsafe { center.postNotificationName_object(name, window) };
        });
    };
    says(true);
    on_main(|mac| {
        if let Some(search) = view(mac, LIBRARY_TITLE).and_then(|view| find(&view, "Search")) {
            search.focus();
        }
    });
    soon("the keyboard goes where VoiceOver is", |mac| {
        let has_focus = view(mac, LIBRARY_TITLE).and_then(|view| focused(&view));
        has_focus.is_some_and(|one| one.name == "Search")
    });
    says(false);
}

/// Covers the settings, and presses there. The library cannot cover them: for macOS one can look through it.
fn below_another() {
    let covers = |is_on: bool| {
        on_main(move |mac| {
            let Some(settings) = mac::window(SETTINGS_TITLE, mac.mtm()) else {
                return;
            };
            if let Some(cover) = mac::window(COVER, mac.mtm()) {
                return cover.close();
            }
            if !is_on {
                return;
            }
            // SAFETY: the initializer of NSWindow. Rust owns the window, so closing it does not free it.
            let cover = unsafe {
                let cover = NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mac.mtm()),
                    settings.frame(),
                    NSWindowStyleMask::Borderless,
                    NSBackingStoreType::Buffered,
                    false,
                );
                cover.setReleasedWhenClosed(false);
                cover
            };
            cover.setTitle(&NSString::from_str(COVER));
            cover.orderFrontRegardless();
        });
    };
    covers(true);
    soon("nobody sees the settings", |mac| {
        mac::window(SETTINGS_TITLE, mac.mtm()).is_some_and(|window| {
            let state = window.occlusionState();
            !state.contains(NSWindowOcclusionState::Visible)
        })
    });
    presses(SETTINGS_TITLE, "Agents", "Copy MCP config");
    covers(false);
}

/// With a dialog of macOS on it the window still answers.
fn a_dialog() {
    on_main(|mac| {
        if let Some(window) = mac::window(LIBRARY_TITLE, mac.mtm()) {
            let alert = NSAlert::new(mac.mtm());
            alert.setMessageText(&NSString::from_str("A dialog of the scripted run."));
            alert.beginSheetModalForWindow_completionHandler(&window, None);
        }
    });
    wait(MOMENT);
    soon("a dialog is open, and VoiceOver can read it", |mac| {
        let sheet = mac::window(LIBRARY_TITLE, mac.mtm()).and_then(|one| one.attachedSheet());
        let view = sheet.and_then(|sheet| sheet.contentView());
        view.is_some_and(|view| find(&view, "OK").is_some())
    });
    soon("and the window below it", |mac| {
        has(mac, LIBRARY_TITLE, "Search")
    });
    on_main(|mac| {
        if let Some(window) = mac::window(LIBRARY_TITLE, mac.mtm())
            && let Some(sheet) = window.attachedSheet()
        {
            window.endSheet(&sheet);
        }
    });
    soon("the dialog goes", |mac| {
        mac::window(LIBRARY_TITLE, mac.mtm()).is_some_and(|one| one.attachedSheet().is_none())
    });
}

fn many_openings() {
    let open = || {
        menu(OPEN_LIBRARY_ID);
        soon("the library answers", |mac| {
            has(mac, LIBRARY_TITLE, "Search")
        });
        close_library();
        wait(Duration::from_millis(200));
    };
    open();
    open();
    wait(Duration::from_secs(3));
    let before = in_use();
    (0..10).for_each(|_| open());
    wait(Duration::from_secs(3));
    let after = in_use();
    println!("10 openings with VoiceOver: {before:.1} MB in use, then {after:.1} MB");
    check("they keep no memory", after < before + KEPT);
}
