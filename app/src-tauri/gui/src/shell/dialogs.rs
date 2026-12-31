//! The dialogs of macOS. They hang on the library or on the settings, and nothing waits for them.

use std::cell::{Cell, RefCell};
use std::path::Path;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAlert, NSApplication, NSEvent, NSEventModifierFlags, NSEventTrackingRunLoopMode, NSEventType,
    NSMenu, NSModalPanelRunLoopMode, NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel,
    NSWindow,
};
use objc2_foundation::{NSArray, NSDefaultRunLoopMode, NSPoint, NSRunLoop, NSString, NSURL};

use super::inbox::{Inbox, Message};
use super::mac::to_front;
use super::state::{Dialog, DialogKind};
use crate::worker::or_end;

/// Shows the dialog. Its answer comes with its number, also when there is no window to hang it on.
pub fn ask(dialog: Dialog, window: Option<&NSWindow>, inbox: &Inbox, mtm: MainThreadMarker) {
    let number = dialog.number;
    let Some(window) = window else {
        return inbox.send(Message::Picked(number, Vec::new()));
    };
    let inbox = inbox.clone();
    match dialog.what {
        DialogKind::Save {
            name, folder, kind, ..
        } => {
            let panel = NSSavePanel::savePanel(mtm);
            panel.setNameFieldStringValue(&NSString::from_str(&name));
            begins_at(&panel, &folder);
            // With the ending in the hand of macOS, its question before it replaces a file is about the
            // name that is written.
            #[allow(
                deprecated,
                reason = "the new way needs one more library for one ending"
            )]
            panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[NSString::from_str(
                kind,
            )])));
            panel.setCanCreateDirectories(true);
            let own = panel.clone();
            let done = RcBlock::new(move |response: NSModalResponse| {
                let url = own.URL().filter(|_| response == NSModalResponseOK);
                inbox.send(Message::Picked(number, path(url).into_iter().collect()));
            });
            panel.beginSheetModalForWindow_completionHandler(window, &done);
        }
        DialogKind::Open => {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(true);
            panel.setCanChooseDirectories(true);
            panel.setAllowsMultipleSelection(true);
            open(&panel, window, number, inbox);
        }
        DialogKind::File { says, kind } => {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(true);
            panel.setCanChooseDirectories(false);
            panel.setMessage(Some(&NSString::from_str(says)));
            // A backup of a Supernote has a name without a type of its own in macOS.
            #[allow(
                deprecated,
                reason = "the new way needs one more library for one ending"
            )]
            panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[NSString::from_str(
                kind,
            )])));
            open(&panel, window, number, inbox);
        }
        DialogKind::Folder { from, says } => {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(false);
            panel.setCanChooseDirectories(true);
            panel.setCanCreateDirectories(true);
            // A dialog that hangs on a window does not show its title.
            panel.setMessage(says.map(NSString::from_str).as_deref());
            begins_at(&panel, &from);
            open(&panel, window, number, inbox);
        }
    }
}

fn begins_at(panel: &NSSavePanel, folder: &Path) {
    if !folder.as_os_str().is_empty() {
        let folder = NSString::from_str(&folder.to_string_lossy());
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath_isDirectory(&folder, true)));
    }
}

fn open(panel: &Retained<NSOpenPanel>, window: &NSWindow, number: u64, inbox: Inbox) {
    let own = panel.clone();
    let done = RcBlock::new(move |response: NSModalResponse| {
        let urls = match response == NSModalResponseOK {
            true => own.URLs().to_vec(),
            false => Vec::new(),
        };
        let paths = urls.into_iter().filter_map(|url| path(Some(url)));
        inbox.send(Message::Picked(number, paths.collect()));
    });
    panel.beginSheetModalForWindow_completionHandler(window, &done);
}

fn path(url: Option<Retained<NSURL>>) -> Option<std::path::PathBuf> {
    url?.to_file_path()
}

/// Says it in a message of macOS, and waits for OK.
pub fn tell(title: &str, text: &str, mtm: MainThreadMarker) {
    to_front(&NSApplication::sharedApplication(mtm));
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(text));
    alert.runModal();
    // Not everybody who ends it is its button.
    alert.window().orderOut(None);
}

thread_local! {
    static OPEN_MENU: RefCell<Option<Retained<NSMenu>>> = const { RefCell::new(None) };
    static HAS_CLOSED: Cell<bool> = const { Cell::new(false) };
}

/// The menu that is open now, of all that the app has.
pub fn menu_is(open: Option<Retained<NSMenu>>) {
    OPEN_MENU.set(open);
}

#[cfg(feature = "fake")]
pub fn has_menu() -> bool {
    OPEN_MENU.with_borrow(Option::is_some)
}

/// The app quits: closes the message or the menu that is open, and no other one opens any more. True when
/// there was one. Its loop is over as soon as macOS goes on, so what waits for that is [`When::Free`].
pub fn close_all(mtm: MainThreadMarker) -> bool {
    HAS_CLOSED.set(true);
    let app = NSApplication::sharedApplication(mtm);
    let menu = OPEN_MENU.take();
    if let Some(menu) = &menu {
        menu.cancelTrackingWithoutAnimation();
    }
    let has_message = app.modalWindow().is_some();
    if has_message {
        app.stopModal();
        // The loop of the message looks only after an event.
        let nothing = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined,
            NSPoint::ZERO,
            NSEventModifierFlags::empty(),
            0.0,
            0,
            None,
            0,
            0,
            0,
        );
        if let Some(nothing) = nothing {
            app.postEvent_atStart(&nothing, true);
        }
    }
    menu.is_some() || has_message
}

/// Opens a message or a menu as soon as no other one is open, unless the app quits.
pub fn open_soon(open: impl FnOnce(MainThreadMarker) + 'static) {
    soon(When::Free, move |mtm| {
        if !HAS_CLOSED.get() {
            open(mtm);
        }
    });
}

/// When the main thread does something. An open menu and an open message have a loop of their own.
#[derive(Clone, Copy)]
pub enum When {
    /// Not before such a loop is over.
    Free,
    /// Also inside of one.
    Always,
}

/// Runs `work` on the main thread after what runs now. Not in a block of the main queue: when `work` runs a
/// loop of its own, all other blocks would wait for its end.
pub fn soon(when: When, work: impl FnOnce(MainThreadMarker) + 'static) {
    let work = move || {
        if let Some(mtm) = MainThreadMarker::new() {
            work(mtm);
        }
    };
    order(&NSRunLoop::mainRunLoop(), when, work);
}

fn order(on: &NSRunLoop, when: When, work: impl FnOnce() + 'static) {
    let work = Cell::new(Some(work));
    let block = RcBlock::new(move || {
        if let Some(work) = work.take() {
            or_end(work);
        }
    });
    // SAFETY: the names are of AppKit and Foundation and never change.
    let (free, message, menu) = unsafe {
        (
            NSDefaultRunLoopMode,
            NSModalPanelRunLoopMode,
            NSEventTrackingRunLoopMode,
        )
    };
    let modes = match when {
        When::Free => NSArray::from_slice(&[free]),
        When::Always => NSArray::from_slice(&[free, message, menu]),
    };
    // SAFETY: the callers give the loop of their own thread, so the block stays on it.
    unsafe { on.performInModes_block(&modes, &block) };
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use objc2_foundation::NSDate;

    use super::*;

    /// With the loop of the test, in the modes that AppKit uses for a message and for a menu.
    #[test]
    fn the_end_comes_through_an_open_message_and_an_open_menu() {
        // SAFETY: the names are of AppKit and Foundation and never change.
        let (free, message, menu) = unsafe {
            (
                NSDefaultRunLoopMode,
                NSModalPanelRunLoopMode,
                NSEventTrackingRunLoopMode,
            )
        };
        let own = NSRunLoop::currentRunLoop();
        for (when, mode, comes) in [
            (When::Always, message, true),
            (When::Always, menu, true),
            (When::Always, free, true),
            (When::Free, message, false),
            (When::Free, menu, false),
            (When::Free, free, true),
        ] {
            let count = Rc::new(Cell::new(0));
            let to = count.clone();
            order(&own, when, move || to.set(to.get() + 1));
            own.runMode_beforeDate(mode, &NSDate::now());
            assert_eq!(count.get() == 1, comes, "{mode}");
            own.runMode_beforeDate(free, &NSDate::now());
            own.runMode_beforeDate(mode, &NSDate::now());
            assert_eq!(count.get(), 1, "{mode}");
        }
    }
}
