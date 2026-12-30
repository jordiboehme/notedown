//! The menus of the rows, of the empty part of the list and of the folders in the tree, and what their
//! entries do. The buttons and the keys come here too.
//!
//! A menu keeps what it was opened for. The list can be another one by the time an entry is chosen.

use egui::{Context, Id, Key, Modifiers, Popup, Pos2, Ui};
use notedown_app_model::actions::{Action as Do, Item, Menu, MenuItem};
use notedown_app_model::library::Library;
use notedown_app_model::place::At;
use notedown_app_model::rows::{RowId, RowKind};

use super::{Action, Frame, Part};
use crate::widgets::{self, MenuStep};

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

struct Open {
    of: Of,
    at: Pos2,
    items: Vec<MenuItem>,
    item: Option<Item>,
    is_new: bool,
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

/// Whether a key asks for the menu: Ctrl and Return as on a Mac, or Shift and F10.
pub(super) fn menu_key(ctx: &Context) -> bool {
    ctx.input_mut(|input| {
        input.consume_key(Modifiers::CTRL, Key::Enter)
            || input.consume_key(Modifiers::SHIFT, Key::F10)
    })
}

impl Frame<'_> {
    fn menu_id(&self) -> Id {
        self.root.with("menu")
    }

    fn open_menu(&mut self, of: Of, at: Pos2, items: Vec<MenuItem>, mut item: Option<Item>) {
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
            is_new: true,
        });
        self.acted = true;
    }

    /// Closes this menu or any other one, for something that goes on without it.
    pub(super) fn close_menu(&mut self, ctx: &Context) {
        if Popup::is_any_open(ctx) {
            Popup::close_all(ctx);
            self.window.menu.0 = None;
        }
    }

    /// The menu of the picked row, or of the list without one.
    pub(super) fn open_row_menu(&mut self, at: Pos2) {
        let rows = self.library.rows();
        let id = rows.picked().and_then(|row| rows.id(row));
        let Some(Menu { items, item }) = self.library.row_menu() else {
            return self.open_list_menu(at);
        };
        let of = match id {
            Some(RowId::Bin(key)) => Of::Bin(key),
            _ => Of::Row,
        };
        self.open_menu(of, at, items, item);
    }

    pub(super) fn open_list_menu(&mut self, at: Pos2) {
        let items = self.library.list_menu();
        self.open_menu(Of::List, at, items, None);
    }

    pub(super) fn open_tree_menu(&mut self, path: &str, at: Pos2) {
        let Menu { items, item } = self.library.tree_menu(path);
        self.open_menu(Of::Tree, at, items, item);
    }

    /// Draws the open menu. Call it after all that it lies on.
    pub(super) fn menu(&mut self, ui: &Ui) {
        let id = self.menu_id();
        let Some(open) = &mut self.window.menu.0 else {
            return;
        };
        let is_new = std::mem::take(&mut open.is_new);
        let texts: Vec<_> = open.items.iter().map(|item| item.text).collect();
        let items = open.items.iter().enumerate();
        let off: Vec<_> = items.filter(|(_, item)| !item.enabled).collect();
        let off: Vec<_> = off.into_iter().map(|(at, _)| at).collect();
        let name = match open.of {
            Of::Row | Of::Bin(_) => "Row",
            Of::List => "List",
            Of::Tree => "Folder",
        };
        let (ctx, layer) = (ui.ctx(), ui.layer_id());
        let step = widgets::context_menu(ctx, layer, id, open.at, name, &texts, &off, is_new);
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
            self.window.wants = Some(match open.of {
                Of::Tree => Part::Tree,
                _ => Part::List,
            });
        }
        if let MenuStep::Chosen(entry) = step {
            let action = open.items[entry].action;
            self.act_on(ctx, action, &open.of, open.item.as_ref());
        }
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
            // These are only for a row.
            (
                Do::Open
                | Do::SaveMarkdown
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
            self.open_row_menu(at);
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
