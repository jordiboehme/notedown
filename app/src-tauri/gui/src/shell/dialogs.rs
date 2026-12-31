//! The dialogs of macOS. They hang on the library, and nothing waits for them.

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSApplication, NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel, NSWindow,
};
use objc2_foundation::{NSArray, NSRunLoop, NSString, NSURL};

use super::inbox::{Inbox, Message};
use super::state::{Dialog, DialogKind};

/// Shows the dialog. Its answer comes with its number, also when there is no window to hang it on.
pub fn ask(dialog: Dialog, window: Option<&NSWindow>, inbox: &Inbox, mtm: MainThreadMarker) {
    let number = dialog.number;
    let Some(window) = window else {
        return inbox.send(Message::Picked(number, Vec::new()));
    };
    let inbox = inbox.clone();
    match dialog.what {
        DialogKind::Save { name, folder, kind } => {
            let panel = NSSavePanel::savePanel(mtm);
            panel.setNameFieldStringValue(&NSString::from_str(&name));
            if !folder.as_os_str().is_empty() {
                let folder = NSString::from_str(&folder.to_string_lossy());
                panel.setDirectoryURL(Some(&NSURL::fileURLWithPath_isDirectory(&folder, true)));
            }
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
    }
}

fn path(url: Option<objc2::rc::Retained<NSURL>>) -> Option<std::path::PathBuf> {
    url?.to_file_path()
}

/// Says it in a message of macOS, and waits for OK.
pub fn tell(title: &str, text: &str, mtm: MainThreadMarker) {
    #[allow(deprecated, reason = "the new one asks macOS, which can say no")]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(text));
    alert.runModal();
}

/// Runs `work` on the main thread after what runs now. For what runs a loop of its own, as a menu does:
/// inside a block of the main queue all other blocks would wait for its end.
pub fn soon(work: impl FnOnce(MainThreadMarker) + 'static) {
    let work = std::cell::Cell::new(Some(work));
    let block = RcBlock::new(move || {
        if let (Some(work), Some(mtm)) = (work.take(), MainThreadMarker::new()) {
            work(mtm);
        }
    });
    // SAFETY: the block stays on this thread, which is the main one: its loop runs it.
    unsafe { NSRunLoop::mainRunLoop().performBlock(&block) };
}
