//! The menus of the rows, of the empty part of the list and of the folders in the tree, and what their
//! entries do. The buttons and the keys come here too.
//!
//! A menu keeps what it was opened for. The list can be another one by the time an entry is chosen.

use egui::{Context, Id, Key, Modifiers, Pos2, Ui};
use notedown_app_model::actions::{Action as Do, Item, Menu, MenuItem};
use notedown_app_model::library::Library;
use notedown_app_model::place::At;
use notedown_app_model::rows::{RowId, RowKind};

use super::{Action, Frame, Part};
use crate::widgets::{ContextMenu, MenuEntry, MenuStep, OpenedBy};

/// What a menu is about.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Of {
    /// The picked row.
    Row,
    /// The item of the recycle bin with this key.
    Bin(String),
    /// The empty part of the list.
    List,
    /// A folder of the tree.
    Tree,
}

impl Of {
    /// Where the focus goes after the menu.
    fn part(&self) -> Part {
        match self {
            Self::Tree => Part::Tree,
            _ => Part::List,
        }
    }
}

struct Open {
    of: Of,
    at: Pos2,
    items: Vec<MenuItem>,
    item: Option<Item>,
    /// In the frame that opens it.
    opened: Option<OpenedBy>,
}

#[derive(Default)]
pub(super) struct MenuUi(Option<Open>);

/// Without what it is about.
impl std::fmt::Debug for MenuUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MenuUi({})", self.0.is_some())
    }
}

impl MenuUi {
    /// While a menu is open the keys are for it.
    pub(super) fn is_open(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn leave_account(&mut self) {
        self.0 = None;
    }
}

/// The keys that do the same as an entry, where the menu was opened. They are for the picked row of the
/// list or the marked folder of the tree. [`Frame::file_keys`] and the tree know them.
fn keys_for(action: Do, of: &Of) -> Option<&'static str> {
    match (action, of) {
        (Do::Open, Of::Row | Of::Tree) => Some("Return"),
        (Do::Rename, Of::Row | Of::Tree) => Some("F2"),
        (Do::Delete, Of::Row) => Some("Cmd+Backspace"),
        _ => None,
    }
}

/// Whether a key asks for the menu: Ctrl and Return as on a Mac, or Shift and F10.
pub(crate) fn menu_key(ctx: &Context) -> bool {
    ctx.input_mut(|input| {
        input.consume_key(Modifiers::CTRL, Key::Enter)
            || input.consume_key(Modifiers::SHIFT, Key::F10)
    })
}

impl Frame<'_> {
    fn menu_id(&self) -> Id {
        self.root.with("menu")
    }

    fn open_menu(&mut self, of: Of, at: Pos2, by: OpenedBy, menu: Menu) {
        let Menu { items, mut item } = menu;
        if items.is_empty() || self.window.drop.drag.is_on() {
            return;
        }
        if let Some(item) = &mut item {
            self.commands.files.extend(self.work.look_up(item));
        }
        self.window.menu.0 = Some(Open {
            of,
            at,
            items,
            item,
            opened: Some(by),
        });
        self.acted = true;
    }

    /// The menu of the picked row, or of the list without one.
    pub(super) fn open_row_menu(&mut self, at: Pos2, by: OpenedBy) {
        let rows = self.library.rows();
        let id = rows.picked().and_then(|row| rows.id(row));
        let Some(menu) = self.library.row_menu() else {
            return self.open_list_menu(at, by);
        };
        let of = match id {
            Some(RowId::Bin(key)) => Of::Bin(key),
            _ => Of::Row,
        };
        self.open_menu(of, at, by, menu);
    }

    pub(super) fn open_list_menu(&mut self, at: Pos2, by: OpenedBy) {
        let items = self.library.list_menu();
        self.open_menu(Of::List, at, by, Menu { items, item: None });
    }

    pub(super) fn open_tree_menu(&mut self, path: &str, at: Pos2, by: OpenedBy) {
        let menu = self.library.tree_menu(path);
        self.open_menu(Of::Tree, at, by, menu);
    }

    /// Draws the open menu. Call it after all that it lies on.
    pub(super) fn menu(&mut self, ui: &Ui) {
        let id = self.menu_id();
        let Some(open) = &mut self.window.menu.0 else {
            return;
        };
        let opened = open.opened.take();
        let entries = open.items.iter().map(|item| MenuEntry {
            text: item.text,
            keys: keys_for(item.action, &open.of).filter(|_| item.enabled),
            is_on: item.enabled,
            why_off: item.why_off,
            is_apart: item.action == Do::Delete,
        });
        let entries: Vec<_> = entries.collect();
        let name = match open.of {
            Of::Row | Of::Bin(_) => "Row",
            Of::List => "List",
            Of::Tree => "Folder",
        };
        let ctx = ui.ctx();
        let menu = ContextMenu {
            id,
            layer: ui.layer_id(),
            at: open.at,
            name,
            entries: &entries,
        };
        let step = menu.show(ctx, opened);
        if step == MenuStep::Stays {
            return;
        }
        let Some(open) = self.window.menu.0.take() else {
            return;
        };
        self.acted = true;
        // A click beside the menu can have given the focus to something else.
        let is_beside = step == MenuStep::Closed && ctx.input(|input| input.pointer.any_click());
        if !is_beside || ctx.memory(|memory| memory.focused().is_none()) {
            self.window.wants = Some(open.of.part());
        }
        if let MenuStep::Chosen(entry) = step {
            let action = open.items[entry].action;
            match open.item.as_ref().filter(|_| action == Do::Info) {
                Some(item) => self.info_of(item, open.at, ui.max_rect(), open.of.part()),
                None => self.act_on(ctx, action, &open.of, open.item.as_ref()),
            }
        }
    }

    /// "Save as PDF..." of a row and of the open note.
    pub(crate) fn ask_pdf(&mut self, item: Item) {
        let place = self.work.ask_pdf(item, &mut self.commands.files);
        self.commands.app.extend(place.map(Action::SavePdf));
        // The entries say that the dialog is open.
        self.acted = true;
    }

    /// Does `action` with what a menu was opened for. The next entry of a menu gets its line here.
    fn act_on(&mut self, ctx: &Context, action: Do, of: &Of, item: Option<&Item>) {
        match (action, item) {
            (Do::Restore, _) => {
                if let Of::Bin(key) = of {
                    self.commands.files.extend(self.work.restore(key));
                }
            }
            (Do::MarkAllSeen, _) => self.act(Library::mark_all_seen),
            (Do::NewFolder, None) => self.new_folder(ctx),
            (Do::AddFiles, None) => self.add_files(),
            (Do::NewFolder, Some(item)) => {
                self.act(|library| library.begin_new_folder_in(item));
                self.window.list.go_to_top();
            }
            (Do::AddFiles, Some(item)) => {
                let folder = notedown_app_model::actions::FolderAt {
                    path: item.path.clone(),
                    generation: item.generation,
                };
                self.commands.app.push(Action::AddFiles(folder));
            }
            (Do::Open, Some(item)) => self.open(item, of),
            (Do::SaveMarkdown, Some(item)) => {
                self.commands.app.push(Action::SaveMarkdown(item.clone()));
            }
            (Do::SavePdf, Some(item)) => self.ask_pdf(item.clone()),
            (Do::Rename, Some(item)) if *of == Of::Tree => {
                self.act(|library| library.begin_rename_in_tree(item));
            }
            (Do::Rename, Some(item)) => self.act(|library| library.begin_rename_of(item)),
            (Do::Download, Some(item)) => {
                self.commands.files.extend(self.work.download(item));
            }
            (Do::Delete, Some(item)) => self.commands.files.extend(self.work.delete(item)),
            (Do::ShowInFolder, Some(item)) => {
                self.act(|library| library.show_in_folder(&item.path));
            }
            // It needs the place of the menu, so [`Frame::menu`] did it.
            (Do::Info, _) => {}
            // These are only for a row.
            (
                Do::Open
                | Do::SaveMarkdown
                | Do::SavePdf
                | Do::Rename
                | Do::Download
                | Do::Delete
                | Do::ShowInFolder,
                None,
            ) => {}
        }
        self.acted = true;
    }

    fn open(&mut self, item: &Item, of: &Of) {
        if item.kind == RowKind::Folder {
            return self.act(|library| library.show(At::Folder(item.path.clone())));
        }
        let rows = self.library.rows();
        let picked = rows.picked().and_then(|row| rows.path(row));
        if *of == Of::Row && picked == Some(item.path.as_str()) {
            // As with Return, so that the place of a found word is shown too.
            self.act(Library::enter);
        } else {
            self.act(|library| library.open_note(&item.path, None));
        }
    }

    /// Types the name of a new folder in the shown one.
    pub(super) fn new_folder(&mut self, ctx: &Context) {
        self.act(Library::begin_new_folder);
        self.window.list.go_to_top();
        ctx.request_repaint();
    }

    /// Asks the app for files that go into the shown folder.
    pub(super) fn add_files(&mut self) {
        let folder = self.library.folder_at(None);
        let action = folder.map(Action::AddFiles);
        self.commands.app.extend(action);
    }

    /// The keys of the list for files: F2 types a new name, Cmd and Backspace delete, and
    /// [`menu_key`] opens the menu at `at`.
    pub(super) fn file_keys(&mut self, ui: &Ui, at: Pos2) {
        let ctx = ui.ctx();
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F2)) {
            self.act(Library::begin_rename);
        }
        if deletes(ctx)
            && let Some(item) = self.library.item_for(Do::Delete)
        {
            self.commands.files.extend(self.work.delete(&item));
            self.acted = true;
        }
        if menu_key(ctx) {
            self.open_row_menu(at, OpenedBy::Keys);
        }
    }
}

/// Cmd and Backspace. A held key deletes one thing.
fn deletes(ctx: &Context) -> bool {
    let is_new = ctx.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: Key::Backspace,
                    pressed: true,
                    repeat: false,
                    ..
                }
            )
        })
    });
    ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Backspace)) && is_new
}
