//! The menus of macOS: the one at the top while a window is open, and the entries of the menu bar icon.

use notedown_app_core::menu_model::{CHECK_UPDATES_ID, QUIT_ID, SETTINGS_ID, TrayEntry};
use notedown_app_core::save_markdown::MENU_TEXT;
use tray_icon::menu::accelerator::{Accelerator, Code, Modifiers};
use tray_icon::menu::{Error, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};

use super::state::{ABOUT_ID, CLOSE_ID, SAVE_MARKDOWN_ID};

pub struct AppMenu {
    /// macOS shows it as long as it is here.
    _menu: Menu,
    save: MenuItem,
}

impl AppMenu {
    /// Makes the menu and gives it to macOS.
    pub fn new() -> Result<Self, Error> {
        let (menu, save, window) = build()?;
        menu.init_for_nsapp();
        window.set_as_windows_menu_for_nsapp();
        Ok(Self { _menu: menu, save })
    }

    pub fn can_save(&self, can_save: bool) {
        self.save.set_enabled(can_save);
    }
}

fn build() -> Result<(Menu, MenuItem, Submenu), Error> {
    let cmd = Modifiers::META;
    let shift_cmd = Modifiers::SHIFT | cmd;
    let key = |mods, code| Some(Accelerator::new(mods, code));
    let item = |id: &str, text: &str, key| MenuItem::with_id(id, text, true, key);
    let line = PredefinedMenuItem::separator;

    let app = Submenu::with_items(
        "Notedown",
        true,
        &[
            &item(ABOUT_ID, "About Notedown", None),
            &line(),
            &item(SETTINGS_ID, "Settings...", key(cmd, Code::Comma)),
            &item(CHECK_UPDATES_ID, "Check for Updates...", None),
            &line(),
            &PredefinedMenuItem::services(None),
            &line(),
            &PredefinedMenuItem::hide(Some("Hide Notedown")),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &line(),
            // Our own: the one of macOS ends the app without a question.
            &item(QUIT_ID, "Quit Notedown", key(cmd, Code::KeyQ)),
        ],
    )?;
    let save = MenuItem::with_id(
        SAVE_MARKDOWN_ID,
        MENU_TEXT,
        false,
        key(shift_cmd, Code::KeyS),
    );
    let close = item(CLOSE_ID, "Close Window", key(cmd, Code::KeyW));
    let file = Submenu::with_items("File", true, &[&save, &line(), &close])?;
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[
            &item("undo", "Undo", key(cmd, Code::KeyZ)),
            &item("redo", "Redo", key(shift_cmd, Code::KeyZ)),
            &line(),
            &item("cut", "Cut", key(cmd, Code::KeyX)),
            &item("copy", "Copy", key(cmd, Code::KeyC)),
            &item("paste", "Paste", key(cmd, Code::KeyV)),
            &item("select-all", "Select All", key(cmd, Code::KeyA)),
        ],
    )?;
    let full = PredefinedMenuItem::fullscreen(Some("Enter Full Screen"));
    let view = Submenu::with_items("View", true, &[&full])?;
    let window = Submenu::with_items(
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(None),
            &PredefinedMenuItem::maximize(Some("Zoom")),
            &line(),
            // The key stands in the File menu.
            &item(CLOSE_ID, "Close Window", None),
        ],
    )?;
    let menu = Menu::with_items(&[&app, &file, &edit, &view, &window])?;
    Ok((menu, save, window))
}

/// The items for `entries`.
pub fn entries_of(entries: &[TrayEntry]) -> Result<Vec<Box<dyn IsMenuItem>>, Error> {
    let item = |entry: &TrayEntry| -> Result<Box<dyn IsMenuItem>, Error> {
        Ok(match entry {
            TrayEntry::Item { id, text, enabled } => {
                Box::new(MenuItem::with_id(id.as_str(), text, *enabled, None))
            }
            TrayEntry::Submenu { text, items } => {
                let items = entries_of(items)?;
                let items: Vec<_> = items.iter().map(|item| &**item).collect();
                Box::new(Submenu::with_items(text, true, &items)?)
            }
            TrayEntry::Separator => Box::new(PredefinedMenuItem::separator()),
        })
    };
    entries.iter().map(item).collect()
}
