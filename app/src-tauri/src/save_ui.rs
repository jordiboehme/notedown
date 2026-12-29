//! The saves that need the app, a window or a menu: Save Markdown with its File menu item, the
//! page's context menu (copy, save and share), and the export of the handwriting model. What
//! needs none of them is in `save_markdown.rs`, `page_image.rs` and `hand.rs`.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError, mpsc};

use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem};
use tauri::{AppHandle, Emitter, Manager, Runtime, Wry};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::hand::HandJobs;
use crate::menus::MENU_ERROR_EVENT;
use crate::notes::Notes;
#[cfg(target_os = "macos")]
use crate::page_image::share;
use crate::page_image::{
    self, NOT_COPIED, NOT_SHARED, PageAction, copy, failed_as, image_name, note_title, png_of,
    save_turn, write_share,
};
use crate::review::Review;
use crate::save_markdown::{
    self, ERROR_TITLE, MENU_TEXT, SaveFrom, SaveState, SaveTarget, file_name, markdown_of,
    start_folder,
};
use crate::state::ConfigState;
use crate::windows::WindowKind;

/// The id of the File menu item.
pub const MENU_ID: &str = "save-markdown";

/// The file name that Export proposes.
const EXPORT_NAME: &str = "my-hand.fchw";

/// The File menu item, kept from when the menu was built, so it can be enabled and disabled.
#[derive(Default)]
pub struct SaveMenuItem(pub Mutex<Option<MenuItem<Wry>>>);

/// Saves the Markdown of the note at `path` into a file the user picks in the save dialog.
/// `Ok(None)` when the user cancels, or while another save's panel is open. Blocking (the
/// dialog waits for the user): never on the main thread.
pub fn save(app: &AppHandle, path: &str, from: SaveFrom) -> Result<Option<PathBuf>, String> {
    let target = app.state::<SaveTarget>();
    let Some(_turn) = target.turn() else {
        return Ok(None);
    };
    let library = shown_library(app);
    let notes = app.state::<Notes>().inner().clone();
    // A page the review shows with text may be newer than the index's last scan.
    notes.refresh();
    let config_state = app.state::<ConfigState>().inner().clone();
    let config = config_state.current();
    let spawn = app.state::<crate::setup::Sidecar>().0.clone();
    let downloads = downloads(app);
    save_markdown::save_with(
        &notes,
        path,
        from,
        |note| {
            let dialog = app.dialog().file();
            let dialog = match &library {
                Some(window) => dialog.set_parent(window),
                None => dialog,
            };
            dialog
                .set_file_name(file_name(&note.title))
                .set_directory(start_folder(
                    config.last_markdown_save_dir.as_deref(),
                    &downloads,
                ))
                .add_filter("Markdown", &["md"])
                .blocking_save_file()
                .and_then(|file| file.into_path().ok())
        },
        |note| markdown_of(&spawn, &config, &note.key),
        |dir| {
            if let Err(why) = config_state.set_last_markdown_save_dir(dir.to_path_buf()) {
                eprintln!("notedown: the folder of the save was not kept: {why}");
            }
        },
    )
}

/// The library window while it shows: a save panel is a sheet on it then.
pub fn shown_library(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    app.get_webview_window(WindowKind::Library.label())
        .filter(|w| w.is_visible().unwrap_or(false))
}

/// The Downloads folder, where a save starts without an earlier one.
pub fn downloads(app: &AppHandle) -> PathBuf {
    app.path()
        .download_dir()
        .or_else(|_| app.path().home_dir().map(|home| home.join("Downloads")))
        .unwrap_or_default()
}

/// Shows a failed save in a dialog. It does not wait for the user.
pub fn show_error(app: &AppHandle, error: &str) {
    eprintln!("notedown: Save Markdown failed: {error}");
    app.dialog()
        .message(error)
        .title(ERROR_TITLE)
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}

/// Saves the note at `path` on a thread of its own (menu events come on the main thread) and
/// shows a failure.
pub fn save_in_background(app: &AppHandle, path: String, from: SaveFrom) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = save(&app, &path, from) {
            show_error(&app, &error);
        }
    });
}

/// The File menu item was picked: saves the note the review shows, only while the library is
/// in front.
pub fn on_menu(app: &AppHandle) {
    let path = lock_state(app).target().map(str::to_owned);
    if let Some(path) = path {
        save_in_background(app, path, SaveFrom::Review);
    }
}

fn lock_state(app: &AppHandle) -> std::sync::MutexGuard<'_, SaveState> {
    app.state::<SaveTarget>()
        .inner()
        .state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Changes the [`SaveState`] and lets the File menu item follow.
fn change_state(app: &AppHandle, change: impl FnOnce(&mut SaveState)) {
    let enabled = {
        let mut state = lock_state(app);
        change(&mut state);
        state.target().is_some()
    };
    if let Some(item) = app
        .state::<SaveMenuItem>()
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        && let Err(why) = item.set_enabled(enabled)
    {
        eprintln!("notedown: the Save Markdown menu item did not change: {why}");
    }
}

/// The review shows the note at `path` (`None`: no note), which can be saved when `can_save`.
pub fn review_shown(app: &AppHandle, path: Option<String>, can_save: bool) {
    change_state(app, |state| {
        state.path = path;
        state.can_save = can_save;
    });
}

/// The library window came to the front or left it (hidden, or another window in front).
pub fn library_focused(app: &AppHandle, front: bool) {
    change_state(app, |state| state.library_front = front);
}

/// Puts "Save Markdown..." (Cmd+Shift+S, disabled) at the top of the File submenu of `menu`,
/// and gives it a File submenu when it has none. Answers the item.
pub fn add_to_file_menu<R: Runtime>(
    app: &AppHandle<R>,
    menu: &Menu<R>,
) -> tauri::Result<MenuItem<R>> {
    let item = MenuItem::with_id(app, MENU_ID, MENU_TEXT, false, Some("CmdOrCtrl+Shift+S"))?;
    let file = menu.items()?.into_iter().find_map(|kind| match kind {
        MenuItemKind::Submenu(sub) if sub.text().is_ok_and(|t| t == "File") => Some(sub),
        _ => None,
    });
    match file {
        Some(file) => {
            file.prepend(&PredefinedMenuItem::separator(app)?)?;
            file.prepend(&item)?;
        }
        None => {
            let file = tauri::menu::Submenu::with_items(app, "File", true, &[&item])?;
            menu.insert(&file, 1)?;
        }
    }
    Ok(item)
}

/// The PNG of page `index` of the note at `path`, as the review rendered it. Blocking.
fn page_png(app: &AppHandle, path: &str, index: usize) -> Result<Vec<u8>, String> {
    let review = app.state::<Review>().inner().clone();
    png_of(review.page_image(path, index)?.as_str())
}

/// Saves page `index` of the note at `path` into a file the user picks. Blocking (the
/// dialog waits for the user): never on the main thread. `Ok(None)` for Cancel; refused while
/// another save's panel is open.
fn save_page(app: &AppHandle, path: &str, index: usize) -> Result<Option<PathBuf>, String> {
    let target = app.state::<SaveTarget>();
    let _turn = save_turn(&target)?;
    let library = shown_library(app);
    let config_state = app.state::<ConfigState>().inner().clone();
    let config = config_state.current();
    let name = image_name(&note_title(&app.state::<Notes>(), path), index);
    let downloads = downloads(app);
    page_image::save_with(
        || page_png(app, path, index),
        || {
            let dialog = app.dialog().file();
            let dialog = match &library {
                Some(window) => dialog.set_parent(window),
                None => dialog,
            };
            dialog
                .set_file_name(&name)
                .set_directory(start_folder(
                    config.last_image_save_dir.as_deref(),
                    &downloads,
                ))
                .add_filter("PNG Image", &["png"])
                .blocking_save_file()
                .and_then(|file| file.into_path().ok())
        },
        |dir| {
            if let Err(why) = config_state.set_last_image_save_dir(dir.to_path_buf()) {
                eprintln!("notedown: the folder of the save was not kept: {why}");
            }
        },
    )
}

/// Runs `work` on the main thread and waits for its answer. Blocking: never on the main
/// thread.
fn on_main<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(work());
    })
    .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())
}

/// Does `action` with page `index` of the note at `path`, right-clicked at `x`, `y` of the
/// library window's web view. Blocking.
fn run(
    app: &AppHandle,
    action: PageAction,
    path: &str,
    index: usize,
    at: (f64, f64),
) -> Result<(), String> {
    match action {
        PageAction::Copy => {
            let png = page_png(app, path, index).map_err(|e| failed_as(e, NOT_COPIED))?;
            on_main(app, move || copy(&png))?
                .then_some(())
                .ok_or_else(|| NOT_COPIED.to_owned())
        }
        PageAction::Save => save_page(app, path, index).map(|_| ()),
        PageAction::Share => {
            let png = page_png(app, path, index).map_err(|e| failed_as(e, NOT_SHARED))?;
            let name = image_name(&note_title(&app.state::<Notes>(), path), index);
            let root = app.path().app_cache_dir().map_err(|e| e.to_string())?;
            let file = write_share(&root, &name, &png)?;
            let window = app
                .get_webview_window(WindowKind::Library.label())
                .ok_or_else(|| NOT_SHARED.to_owned())?;
            show_share(app, &window, file, at)
        }
    }
}

/// The user picked the page item `action` of the menu opened on page `index` of the note at
/// `path`, at `x`, `y`. The work runs off the main thread, which is the one that delivers menu
/// events; a failure goes to the library window as its notice.
pub fn on_page_menu(
    app: &AppHandle,
    action: PageAction,
    path: String,
    index: usize,
    at: (f64, f64),
) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = run(&app, action, &path, index, at) {
            eprintln!("notedown: the page menu item failed: {e}");
            let _ = app.emit_to(WindowKind::Library.label(), MENU_ERROR_EVENT, e);
        }
    });
}

/// Shows the share menu for `file` at `at` of the library window's web view, on the main
/// thread; a view that is missing then says so through the notice.
#[cfg(target_os = "macos")]
fn show_share(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    file: PathBuf,
    at: (f64, f64),
) -> Result<(), String> {
    let shown = app.clone();
    window
        .with_webview(move |webview| {
            // SAFETY: Tauri runs this closure on the main thread, and `inner` is the WKWebView of
            // the window (an NSView), which Tauri keeps alive while the closure runs.
            let shared = unsafe { share(webview.inner(), &file, at) };
            if !shared {
                let _ = shown.emit_to(WindowKind::Library.label(), MENU_ERROR_EVENT, NOT_SHARED);
            }
        })
        .map_err(|e| format!("{NOT_SHARED} {e}"))
}

#[cfg(not(target_os = "macos"))]
fn show_share(
    _app: &AppHandle,
    _window: &tauri::WebviewWindow,
    _file: PathBuf,
    _at: (f64, f64),
) -> Result<(), String> {
    Err(NOT_SHARED.to_owned())
}

/// Export...: the save dialog over the settings window, then [`HandJobs::export`]. `None` when
/// the person cancels, or while another save's panel is open. Blocking (the dialog waits for
/// the person): never on the main thread.
pub fn export(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    let target = app.state::<SaveTarget>();
    let Some(_turn) = target.turn() else {
        return Ok(None);
    };
    app.state::<HandJobs>().export(|| {
        let dialog = app.dialog().file();
        let dialog = match app.get_webview_window(WindowKind::Settings.label()) {
            Some(window) => dialog.set_parent(&window),
            None => dialog,
        };
        dialog
            .set_file_name(EXPORT_NAME)
            .set_directory(downloads(app))
            .add_filter("Handwriting Model", &["fchw"])
            .blocking_save_file()
            .and_then(|file| file.into_path().ok())
    })
}
