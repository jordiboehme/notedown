//! The context menu of a page image in the review and in the large view (spec 4): Copy Image
//! puts the page as PNG on the clipboard, Save Image... saves it into a file the user picks,
//! and Share... shows the macOS share menu for it. The window names only the note's path and
//! the page's index; Rust reads the PNG it rendered for the review.

use std::path::{Path, PathBuf};

use base64::Engine as _;

use crate::notes::Notes;
use crate::save_markdown::{SaveTarget, SaveTurn, safe_title, write_atomically};

/// The ids of the menu items.
pub const COPY_ID: &str = "ctx-copy-image";
pub const SAVE_ID: &str = "ctx-save-image";
pub const SHARE_ID: &str = "ctx-share-image";

/// The texts of the menu items.
pub const COPY_TEXT: &str = "Copy Image";
pub const SAVE_TEXT: &str = "Save Image...";
pub const SHARE_TEXT: &str = "Share...";

/// What a failed copy says.
pub const NOT_COPIED: &str = "The page could not be copied.";
/// What a failed share says.
pub const NOT_SHARED: &str = "The page could not be shared.";
/// What Save Image... says while another save panel is open.
pub const SAVE_OPEN: &str = "Finish the save that is open first.";

/// What a menu item does with the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageAction {
    Copy,
    Save,
    Share,
}

/// The action of the menu item `id`, if it is one of the page's.
pub fn action_of(id: &str) -> Option<PageAction> {
    match id {
        COPY_ID => Some(PageAction::Copy),
        SAVE_ID => Some(PageAction::Save),
        SHARE_ID => Some(PageAction::Share),
        _ => None,
    }
}

/// The file name of page `index` (0-based) of the note titled `title`: "Plan page 3.png".
pub fn image_name(title: &str, index: usize) -> String {
    format!("{} page {}.png", safe_title(title), index + 1)
}

/// The title of the note at `path` as Save Markdown names it: the notes index's title, else
/// the file name without `.note`.
pub fn note_title(notes: &Notes, path: &str) -> String {
    notes
        .at_path(path)
        .map(|note| note.title)
        .unwrap_or_else(|| crate::review::title_of(path))
}

/// The PNG of a `data:image/png;base64,...` URL, as the review gets its pages.
pub fn png_of(url: &str) -> Result<Vec<u8>, String> {
    let not_read = || crate::review::NO_IMAGE.to_owned();
    let data = url
        .strip_prefix("data:image/png;base64,")
        .ok_or_else(not_read)?;
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| not_read())
}

/// The folder of the shares under the app cache.
fn shares(root: &Path) -> PathBuf {
    root.join("share")
}

/// Writes the PNG for a share into a new folder of its own under `root` (an older share may
/// still read its file), named `name`. Answers the file.
pub fn write_share(root: &Path, name: &str, png: &[u8]) -> Result<PathBuf, String> {
    let not_written = |e: std::io::Error| format!("{NOT_SHARED} {e}");
    let base = shares(root);
    std::fs::create_dir_all(&base).map_err(not_written)?;
    let mut n = 1u64;
    let dir = loop {
        let dir = base.join(n.to_string());
        match std::fs::create_dir(&dir) {
            Ok(()) => break dir,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(not_written(e)),
        }
    };
    let file = dir.join(name);
    write_atomically(&file, png)?;
    Ok(file)
}

/// Removes the files of earlier shares (at the start of the app, when none runs).
pub fn clear_shares(root: &Path) {
    let base = shares(root);
    if let Err(e) = std::fs::remove_dir_all(&base)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("notedown: the old shares were not removed: {e}");
    }
}

/// Save Image... with its steps given: `png` reads the page, `ask` is the save dialog
/// (`None` for Cancel) and `remember` keeps the folder of the saved file. A page that cannot
/// be read shows no dialog.
pub fn save_with(
    png: impl FnOnce() -> Result<Vec<u8>, String>,
    ask: impl FnOnce() -> Option<PathBuf>,
    remember: impl FnOnce(&Path),
) -> Result<Option<PathBuf>, String> {
    let png = png()?;
    let Some(target) = ask() else {
        return Ok(None);
    };
    write_atomically(&target, &png)?;
    if let Some(dir) = target.parent() {
        remember(dir);
    }
    Ok(Some(target))
}

/// The error of a page that could not be read, as a copy or a share says it (`what`): a gone
/// note and a quitting app say so as they are.
pub fn failed_as(error: String, what: &str) -> String {
    if error == crate::notes::NOTE_GONE || error == crate::review::QUITTING {
        error
    } else {
        what.to_owned()
    }
}

/// The turn of a save, refused with [`SAVE_OPEN`] while another save panel is open.
pub fn save_turn(target: &SaveTarget) -> Result<SaveTurn<'_>, String> {
    target.turn().ok_or_else(|| SAVE_OPEN.to_owned())
}

#[cfg(target_os = "macos")]
pub use mac::{copy, share};

/// Only macOS has a clipboard and a share menu here.
#[cfg(not(target_os = "macos"))]
pub fn copy(_png: &[u8]) -> bool {
    false
}

/// The AppKit side: the clipboard and the share menu. Main thread only.
#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::path::Path;

    use objc2::AllocAnyThread;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{
        NSImage, NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeTIFF, NSSharingServicePicker,
        NSView,
    };
    use objc2_foundation::{NSArray, NSData, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSURL};

    thread_local! {
        /// The share menu that shows: kept until the next one, so it lives while it is open.
        static PICKER: RefCell<Option<Retained<NSSharingServicePicker>>> = const { RefCell::new(None) };
    }

    /// Puts `png` on the general clipboard as PNG, and as TIFF for apps that read no PNG.
    pub fn copy(png: &[u8]) -> bool {
        autoreleasepool(|_| copy_in_pool(png))
    }

    fn copy_in_pool(png: &[u8]) -> bool {
        let data = NSData::with_bytes(png);
        let tiff =
            NSImage::initWithData(NSImage::alloc(), &data).and_then(|i| i.TIFFRepresentation());
        // SAFETY: the type constants are AppKit's own statics.
        let (png_type, tiff_type) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
        let board = NSPasteboard::generalPasteboard();
        let types = match &tiff {
            Some(_) => NSArray::from_slice(&[png_type, tiff_type]),
            None => NSArray::from_slice(&[png_type]),
        };
        // SAFETY: the array holds pasteboard types; no owner is given.
        unsafe { board.declareTypes_owner(&types, None) };
        let copied = board.setData_forType(Some(&data), png_type);
        if let Some(tiff) = &tiff {
            board.setData_forType(Some(tiff), tiff_type);
        }
        copied
    }

    /// Shows the share menu for `file` at `at` (CSS pixels from the top left) of `view`, the
    /// library window's WKWebView. False when there is no view.
    ///
    /// # Safety
    ///
    /// Call it on the main thread. `view` is null or points to an NSView that lives for the
    /// whole call.
    pub unsafe fn share(view: *mut c_void, file: &Path, at: (f64, f64)) -> bool {
        if view.is_null() {
            return false;
        }
        // SAFETY: `view` is not null, so by the contract of this function it points to an NSView
        // that lives for the whole call, and this is the main thread.
        let view: &NSView = unsafe { &*view.cast::<NSView>() };
        autoreleasepool(|_| share_in_pool(view, file, at));
        true
    }

    fn share_in_pool(view: &NSView, file: &Path, at: (f64, f64)) {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
        let item: Retained<AnyObject> = url.into();
        let items = NSArray::from_retained_slice(&[item]);
        // SAFETY: the items are file URLs, which the picker takes.
        let picker = unsafe {
            NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items)
        };
        let height = view.bounds().size.height;
        let y = if view.isFlipped() {
            at.1
        } else {
            height - at.1
        };
        let rect = NSRect::new(NSPoint::new(at.0, y), NSSize::new(1.0, 1.0));
        picker.showRelativeToRect_ofView_preferredEdge(rect, view, NSRectEdge::MinY);
        PICKER.with(|kept| *kept.borrow_mut() = Some(picker));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_page_that_cannot_be_read_says_what_failed() {
        assert_eq!(
            failed_as(crate::review::NO_IMAGE.to_owned(), NOT_COPIED),
            NOT_COPIED
        );
        assert_eq!(
            failed_as(crate::review::TOO_LONG.to_owned(), NOT_SHARED),
            NOT_SHARED
        );
        // A gone note and a quitting app say so as they are.
        for kept in [crate::notes::NOTE_GONE, crate::review::QUITTING] {
            assert_eq!(failed_as(kept.to_owned(), NOT_COPIED), kept);
        }
    }

    #[test]
    fn a_second_save_panel_says_so() {
        let target = SaveTarget::default();
        let first = save_turn(&target).expect("the first save");
        assert_eq!(save_turn(&target).err(), Some(SAVE_OPEN.to_owned()));
        drop(first);
        assert!(save_turn(&target).is_ok());
    }

    #[test]
    fn each_item_has_its_action() {
        assert_eq!(action_of("ctx-copy-image"), Some(PageAction::Copy));
        assert_eq!(action_of("ctx-save-image"), Some(PageAction::Save));
        assert_eq!(action_of("ctx-share-image"), Some(PageAction::Share));
        assert_eq!(action_of("ctx-save-markdown"), None);
    }

    #[test]
    fn the_image_is_named_after_the_note_and_the_page() {
        assert_eq!(image_name("Plan", 0), "Plan page 1.png");
        assert_eq!(image_name("Meeting 2026", 11), "Meeting 2026 page 12.png");
        // The same safe characters as Save Markdown.
        assert_eq!(image_name("a/b:c", 1), "a-b-c page 2.png");
        assert_eq!(image_name("", 0), "Note page 1.png");
        assert_eq!(image_name(".plan", 0), "plan page 1.png");
    }

    #[test]
    fn the_title_is_the_index_s_else_the_file_name() {
        let data = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let dir = data.path().join("pipeline").join("someone").join("notes");
        std::fs::create_dir_all(&dir).unwrap();
        let note = serde_json::json!({
            "key": "A",
            "path": "NOTE/Note/plan-2026.note",
            "title": "Plan",
            "pages": [{"pageId": "P1", "seq": 4, "blocks": [{"id": "b1", "text": "Hi"}]}],
        });
        std::fs::write(dir.join("A.json"), note.to_string()).unwrap();
        let root = data.path().to_path_buf();
        let notes = Notes::new(
            Arc::new(move || (root.clone(), Some("someone".to_owned()))),
            config.path().to_path_buf(),
            Arc::new(|_| {}),
        );
        notes.all();
        assert_eq!(note_title(&notes, "NOTE/Note/plan-2026.note"), "Plan");
        assert_eq!(note_title(&notes, "NOTE/Note/Unread.note"), "Unread");
    }

    #[test]
    fn the_png_comes_out_of_its_data_url() {
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        let url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png)
        );
        assert_eq!(png_of(&url), Ok(png));
        assert!(png_of("data:image/jpeg;base64,AAAA").is_err());
        assert!(png_of("data:image/png;base64,***").is_err());
    }

    #[test]
    fn each_share_has_a_folder_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let first = write_share(root.path(), "Plan page 1.png", b"one").unwrap();
        let second = write_share(root.path(), "Plan page 1.png", b"two").unwrap();
        assert_ne!(first, second);
        assert_eq!(first.file_name().unwrap(), "Plan page 1.png");
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
        assert!(first.starts_with(root.path().join("share")));
        clear_shares(root.path());
        assert!(!root.path().join("share").exists());
        // Nothing to clear is no error.
        clear_shares(root.path());
    }

    #[test]
    fn a_save_writes_the_png_and_remembers_its_folder() {
        let out = tempfile::tempdir().unwrap();
        let target = out.path().join("Plan page 1.png");
        let mut remembered = None;
        let saved = save_with(
            || Ok(b"png".to_vec()),
            || Some(target.clone()),
            |dir| remembered = Some(dir.to_path_buf()),
        );
        assert_eq!(saved, Ok(Some(target.clone())));
        assert_eq!(std::fs::read(&target).unwrap(), b"png");
        assert_eq!(remembered.as_deref(), Some(out.path()));
    }

    #[test]
    fn a_cancelled_save_writes_nothing_and_a_missing_page_asks_nothing() {
        let saved = save_with(
            || Ok(b"png".to_vec()),
            || None,
            |_| panic!("nothing to remember"),
        );
        assert_eq!(saved, Ok(None));
        let failed = save_with(
            || Err("The page could not be shown.".to_owned()),
            || panic!("no dialog"),
            |_| panic!("nothing to remember"),
        );
        assert_eq!(failed, Err("The page could not be shown.".to_owned()));
    }
}
