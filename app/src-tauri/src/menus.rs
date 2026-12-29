//! The native context menus of the windows. The window names a target; Rust decides the items,
//! builds the menu and does the work of the item the user picks.

use std::sync::{Mutex, PoisonError};

use tauri::menu::{Menu, MenuItem};
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};

use crate::menu_model::{
    MARK_ALL_SEEN_ID, MenuTarget, SAVE_MARKDOWN_ID, context_items, has_new, has_text,
};
use crate::notes::Notes;
use crate::windows::WindowKind;

/// The target of the menu that is open. The picked item is read against it.
#[derive(Default)]
pub struct MenuTargetState(pub Mutex<Option<MenuTarget>>);

/// Builds the native menu of `target` and pops it up at the pointer of `window`. The target is
/// kept until the next menu, for [`on_context`].
pub fn popup<R: Runtime>(window: &WebviewWindow<R>, target: MenuTarget) -> Result<(), String> {
    let app = window.app_handle();
    let notes = app.state::<Notes>();
    let can = match &target {
        MenuTarget::Note { path } => has_text(&notes, path),
        MenuTarget::NewNotes => has_new(&notes),
        MenuTarget::Page { .. } => true,
    };
    let items = context_items(&target, can);
    if items.is_empty() {
        return Ok(());
    }
    let menu = Menu::new(app).map_err(|e| e.to_string())?;
    for entry in &items {
        let item = MenuItem::with_id(app, entry.id, entry.text, entry.enabled, None::<&str>)
            .map_err(|e| e.to_string())?;
        menu.append(&item).map_err(|e| e.to_string())?;
    }
    let state = app.state::<MenuTargetState>();
    *state.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(target);
    window.popup_menu(&menu).map_err(|e| e.to_string())
}

/// What a failed context menu item sends to the library window (the error text), which shows it
/// as its notice.
pub const MENU_ERROR_EVENT: &str = "library-menu-error";

/// Does the work of the context item `id`. Blocking: run it off the main thread.
pub fn run_context(notes: &Notes, id: &str) -> Result<(), String> {
    match id {
        MARK_ALL_SEEN_ID => notes.seen_all().map(|_| ()),
        other => Err(format!("Unknown menu item {other}.")),
    }
}

/// The user picked the context item `id`. The work runs off the main thread, which is the one
/// that delivers menu events. A failure goes to the library window as its notice.
pub fn on_context(app: &AppHandle, id: &str) {
    if let Some(action) = crate::page_image::action_of(id) {
        // The page the menu was opened on.
        let target = app
            .state::<MenuTargetState>()
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(MenuTarget::Page { path, index, x, y }) = target {
            crate::page_image::on_menu(app, action, path, index, (x, y));
        }
        return;
    }
    if id == SAVE_MARKDOWN_ID {
        // The note the menu was opened on; its save shows its own failure.
        let target = app
            .state::<MenuTargetState>()
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(MenuTarget::Note { path }) = target {
            crate::save_markdown::save_in_background(
                app,
                path,
                crate::save_markdown::SaveFrom::List,
            );
        }
        return;
    }
    let id = id.to_owned();
    let notes = app.state::<Notes>().inner().clone();
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = run_context(&notes, &id) {
            eprintln!("notedown: the menu item {id} failed: {e}");
            let _ = app.emit_to(WindowKind::Library.label(), MENU_ERROR_EVENT, e);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_model::tests::notes_with_one_new_note;

    #[test]
    fn the_mark_all_seen_item_runs_seen_all_and_an_unknown_item_fails() {
        let (notes, _data, _config) = notes_with_one_new_note(false);
        assert_eq!(run_context(&notes, "ctx-mark-all-seen"), Ok(()));
        assert!(notes.new_notes().is_empty(), "the item marked the note");
        let unknown = run_context(&notes, "ctx-nothing").unwrap_err();
        assert!(unknown.contains("ctx-nothing"), "{unknown}");
    }

    #[test]
    fn a_failing_item_hands_its_error_back() {
        let (notes, _data, _config) = notes_with_one_new_note(true);
        assert_eq!(
            run_context(&notes, "ctx-mark-all-seen"),
            Err(crate::notes::SEEN_NOT_READ.to_owned())
        );
    }
}
