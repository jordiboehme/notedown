//! Names that are typed in the window, and what something is done with.

use notedown_app_core::library::Key;

use super::Library;
use crate::actions::{Action, Item};
use crate::command::Command;
use crate::names::{End, NameField};
use crate::paths::{parent_of, takes_files};
use crate::place::At;
use crate::rows::{RowId, RowKind};
use crate::text::silent;

pub use crate::place::NameAt;

/// A name that was typed. Give it to `Work::name`.
#[derive(Clone, PartialEq, Eq)]
pub enum Named {
    Rename { item: Item, name: String },
    NewFolder { parent: String, name: String },
}

silent!(Named);

impl Library {
    /// The picked row, for an action that is on. `None` for all others, so a key does nothing that no
    /// button could do.
    pub fn item_for(&self, action: Action) -> Option<Item> {
        let is_on = self.can().contains(&action);
        self.picked_item().filter(|_| is_on)
    }

    fn picked_item(&self) -> Option<Item> {
        let rows = self.rows();
        let row = rows.picked()?;
        let entry = rows.entry(row);
        Some(Item {
            id: entry.map(|entry| entry.id),
            path: rows.path(row)?.to_owned(),
            kind: rows.kind(row)?,
            writable: entry.is_none_or(|entry| entry.writable),
        })
    }

    /// A folder of the tree, for an action that is on in its menu.
    pub fn tree_item_for(&self, path: &str, action: Action) -> Option<Item> {
        let menu = self.tree_menu(path);
        let is_on = menu
            .iter()
            .any(|item| item.action == action && item.enabled);
        is_on.then(|| self.tree_item(path))
    }

    fn tree_item(&self, path: &str) -> Item {
        let parent = Key::new(parent_of(path).unwrap_or_default(), true);
        let listed = self.listings.folder(&parent).and_then(|read| {
            let mut entries = read.folder().entries.iter();
            entries.find(|entry| entry.path == path)
        });
        Item {
            id: listed.map(|entry| entry.id),
            path: path.to_owned(),
            kind: RowKind::Folder,
            writable: true,
        }
    }

    // Dragging.

    /// What a press on this row can drag: a row of a folder that can be changed. For
    /// [`crate::drag::Drag::press`].
    pub fn drag_item(&self, id: &RowId) -> Option<Item> {
        self.shown_folder()?;
        let row = self.rows.index_of(id)?;
        let entry = self.rows.entry(row).filter(|entry| entry.writable)?;
        Some(Item {
            id: Some(entry.id),
            path: entry.path.clone(),
            kind: self.rows.kind(row)?,
            writable: true,
        })
    }

    /// The folder that takes what is dropped on this row, or on the list around the rows. The narrow
    /// list counts too.
    pub fn folder_at(&self, id: Option<&RowId>) -> Option<String> {
        let shown = self.shown_folder()?;
        let row = id.and_then(|id| self.rows.index_of(id));
        let is_folder = |row: &usize| self.rows.kind(*row) == Some(RowKind::Folder);
        let folder = row.filter(is_folder).and_then(|row| self.rows.path(row));
        Some(folder.unwrap_or(shown).to_owned())
    }

    /// The folder whose rows are on the screen, while something can be done with it.
    pub(super) fn shown_folder(&self) -> Option<&str> {
        match self.place.at() {
            At::Folder(path)
                if self.is_ready() && !self.search.is_on() && !self.place.is_of_other_account() =>
            {
                Some(path)
            }
            _ => None,
        }
    }

    /// Opens a folder of the tree that a drag rests on.
    pub fn open_in_tree(&mut self, path: &str) -> Vec<Command> {
        if self.tree.opened().any(|open| open == path) {
            return Vec::new();
        }
        self.toggle(path)
    }

    // Names.

    /// Types a new name for the picked row.
    pub fn begin_rename(&mut self) -> Vec<Command> {
        if let Some(item) = self.item_for(Action::Rename) {
            self.place.begin_rename(&item.path);
        }
        Vec::new()
    }

    /// Types a new name for a folder of the tree, in its row there.
    pub fn begin_rename_in_tree(&mut self, path: &str) -> Vec<Command> {
        if self.tree_item_for(path, Action::Rename).is_some() {
            self.place.begin_rename_in_tree(path);
        }
        Vec::new()
    }

    /// Types the name of a new folder in the shown one.
    pub fn begin_new_folder(&mut self) -> Vec<Command> {
        if self.can().contains(&Action::NewFolder) {
            self.place.begin_new_folder();
        }
        Vec::new()
    }

    /// Types the name of a new folder in the one at `path`, whose menu was open. That folder is shown
    /// first.
    pub fn begin_new_folder_in(&mut self, path: &str) -> Vec<Command> {
        if !self.is_ready() || !takes_files(path) {
            return Vec::new();
        }
        let is_shown = self.shown_folder() == Some(path);
        let mut commands = if is_shown {
            Vec::new()
        } else {
            self.show(At::Folder(path.to_owned()))
        };
        commands.extend(self.begin_new_folder());
        commands
    }

    /// The field of the name that is typed, and where it stands.
    pub fn name_field(&mut self) -> Option<(NameAt, &mut NameField)> {
        self.place.name_field()
    }

    /// The field ends. `None` when there is nothing to do: the name is the same, or it was given up.
    /// Return takes the focus away too, and that second end does nothing.
    pub fn end_name(&mut self, how: End) -> Option<Named> {
        let (at, mut field) = self.place.end_name()?;
        let name = field.end(how)??;
        Some(match at {
            NameAt::NewFolder => {
                let At::Folder(parent) = self.place.at() else {
                    return None;
                };
                let parent = parent.clone();
                Named::NewFolder { parent, name }
            }
            NameAt::Row(path) => {
                let item = self.picked_item().filter(|item| item.path == path)?;
                Named::Rename { item, name }
            }
            NameAt::TreeRow(path) => {
                let item = self.tree_item(&path);
                Named::Rename { item, name }
            }
        })
    }

    /// A name ends with the row that it is typed in.
    pub(super) fn settle_name(&mut self) {
        let Some((at, _)) = self.place.name_field() else {
            return;
        };
        let is_there = match at {
            NameAt::NewFolder => self.shown_folder().is_some(),
            NameAt::Row(path) => {
                let rows = self.rows();
                let picked = rows.picked().and_then(|row| rows.path(row));
                self.shows_rows() && picked == Some(&*path)
            }
            NameAt::TreeRow(path) => {
                self.is_ready() && self.tree.rows().iter().any(|row| row.path == path)
            }
        };
        if !is_there {
            self.place.end_name();
        }
    }

    // A new folder.

    /// A folder was made here. It is picked as soon as its row is there, unless the user went on.
    pub(crate) fn made_folder(&mut self, path: &str) -> Vec<Command> {
        if self.shown_folder().is_none() || self.shown_folder() != parent_of(path) {
            return Vec::new();
        }
        self.made = Some(path.to_owned());
        // It can be on any page.
        self.loads_all = true;
        self.settle(None)
    }

    pub(super) fn find_made(&mut self) {
        // Picking another row would end the name that is typed.
        if self.place.name_field().is_some() {
            self.made = None;
        }
        let row = self
            .made
            .as_ref()
            .and_then(|path| self.rows.index_of_path(path));
        if let Some(row) = row
            && let Some(path) = self.made.take()
        {
            self.rows.pick(Some(row), true);
            self.place.pick(&path);
        }
    }
}
