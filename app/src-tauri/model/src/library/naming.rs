//! Names that are typed in the window, and what something is done with.
//!
//! A field ends when the user says so: with Return or Escape, or by going on with something else.
//! Then its name waits until `Work::tell` takes it. What the core says ends a field only when the
//! thing with the name is gone. A server that is silent for a moment, or a new binding for the same
//! account, does not.

use notedown_app_core::library::Key;

use super::Library;
use crate::actions::{Action, FolderAt, Item};
use crate::command::Command;
use crate::file_command::{CHANGED, GONE};
use crate::names::{End, NameField};
use crate::notes_lists::NotesLists;
use crate::paths::{is_in, name_of, parent_of, takes_files};
use crate::place::{At, Change};
use crate::rows::{RowId, RowKind};
use crate::text::silent;

/// Says of a file that is not there any more, or that is another one now.
const NO_FILE: &str = "This file is not there anymore.";
const NO_FOLDER: &str = "This folder is not there anymore.";

/// A name that was typed.
#[derive(Clone, PartialEq, Eq)]
pub enum Named {
    Rename { item: Item, name: String },
    NewFolder { parent: FolderAt, name: String },
}

/// Where a name is typed.
#[derive(Clone, PartialEq, Eq)]
pub enum NameAt {
    /// Above the first row of the list.
    NewFolder,
    /// In the row with this path, on a card in the place of its title.
    Row(String),
    /// In the row of the tree with this path.
    TreeRow(String),
}

impl std::fmt::Debug for NameAt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NewFolder => "NewFolder",
            Self::Row(_) => "Row(..)",
            Self::TreeRow(_) => "TreeRow(..)",
        })
    }
}

/// What gets the name: it is taken when the field opens, and the core says where it is since.
#[derive(Clone)]
enum For {
    NewFolder(FolderAt),
    Row(Item),
    TreeRow(Item),
}

impl For {
    fn at(&self) -> NameAt {
        match self {
            Self::NewFolder(_) => NameAt::NewFolder,
            Self::Row(item) => NameAt::Row(item.path.clone()),
            Self::TreeRow(item) => NameAt::TreeRow(item.path.clone()),
        }
    }
}

#[derive(Clone)]
pub(super) struct Naming {
    of: For,
    field: NameField,
}

silent!(Named, Naming);

/// Where the thing with the name is now.
enum Now {
    /// It is there, or nobody can say.
    There,
    At(String, u64),
    Gone,
}

impl Library {
    /// The picked row, for an action that is on. `None` for all others, so a key does nothing that no
    /// button could do.
    pub fn item_for(&self, action: Action) -> Option<Item> {
        let is_on = self.can().contains(&action);
        self.picked_item().filter(|_| is_on)
    }

    fn picked_item(&self) -> Option<Item> {
        self.item_of(self.rows().picked()?)
    }

    pub(super) fn item_of(&self, row: usize) -> Option<Item> {
        let rows = self.rows();
        let entry = rows.entry(row);
        Some(Item {
            id: entry.map(|entry| entry.id),
            path: rows.path(row)?.to_owned(),
            kind: rows.kind(row)?,
            writable: entry.is_none_or(|entry| entry.writable),
            generation: rows.generation().unwrap_or(self.generation),
        })
    }

    /// A folder of the tree as it is listed now.
    pub(super) fn tree_item(&self, path: &str) -> Item {
        let parent = Key::new(parent_of(path).unwrap_or_default(), true);
        let listed = self.listings.folder(&parent).and_then(|read| {
            let folder = read.folder();
            let mut entries = folder.entries.iter();
            let entry = entries.find(|entry| entry.path == path)?;
            Some((entry, folder.generation))
        });
        Item {
            id: listed.map(|(entry, _)| entry.id),
            path: path.to_owned(),
            kind: RowKind::Folder,
            writable: listed.is_none_or(|(entry, _)| entry.writable),
            generation: listed.map_or(self.generation, |(_, generation)| generation),
        }
    }

    // Dragging.

    /// What a press on this row can drag: a row of a folder that can be changed. For
    /// [`crate::drag::Drag::press`].
    pub fn drag_item(&self, id: &RowId) -> Option<Item> {
        self.shown_folder()?;
        let row = self.rows.index_of(id)?;
        self.rows.entry(row).filter(|entry| entry.writable)?;
        self.item_of(row)
    }

    /// The folder that takes what is dropped on this row, or on the list around the rows. The narrow
    /// list counts too. Without a row it is the one for "Add Files...": take it when the dialog opens.
    pub fn folder_at(&self, id: Option<&RowId>) -> Option<FolderAt> {
        let shown = self.shown_folder()?;
        let row = id.and_then(|id| self.rows.index_of(id));
        let is_folder = |row: &usize| self.rows.kind(*row) == Some(RowKind::Folder);
        let folder = row.filter(is_folder).and_then(|row| self.rows.path(row));
        Some(self.folder(folder.unwrap_or(shown)))
    }

    /// The folder at `path` of the tree, for what is dropped there.
    pub fn folder(&self, path: &str) -> FolderAt {
        FolderAt {
            path: path.to_owned(),
            generation: self.generation,
        }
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

    // A name begins.

    /// Types a new name for the picked row.
    pub fn begin_rename(&mut self) -> Vec<Command> {
        if let Some(item) = self.item_for(Action::Rename) {
            let field = NameField::rename(name_of(&item.path));
            self.begin_name(For::Row(item), field);
        }
        Vec::new()
    }

    /// The same from the menu of a row, whose item this is.
    pub fn begin_rename_of(&mut self, item: &Item) -> Vec<Command> {
        if !self.is_in_time(item) {
            return Vec::new();
        }
        match self.row_of(item) {
            Some(row) => {
                self.pick_row(row);
                self.begin_rename()
            }
            None => {
                self.is_not_there(item);
                Vec::new()
            }
        }
    }

    /// Types a new name for a folder of the tree, in its row there. `item` is the one of its menu.
    pub fn begin_rename_in_tree(&mut self, item: &Item) -> Vec<Command> {
        if self.is_still_in_tree(item) {
            let menu = self.tree_menu(&item.path);
            let mut on = menu.items.iter().filter(|one| one.enabled);
            if on.any(|one| one.action == Action::Rename) {
                let field = NameField::rename(name_of(&item.path));
                self.begin_name(For::TreeRow(self.tree_item(&item.path)), field);
            }
        }
        Vec::new()
    }

    /// Types the name of a new folder in the shown one.
    pub fn begin_new_folder(&mut self) -> Vec<Command> {
        if let Some(path) = self.shown_folder().filter(|path| takes_files(path)) {
            let parent = self.folder(path);
            self.begin_name(For::NewFolder(parent), NameField::new_folder());
        }
        Vec::new()
    }

    /// Types the name of a new folder in this one, whose menu was open. That folder is shown first.
    pub fn begin_new_folder_in(&mut self, item: &Item) -> Vec<Command> {
        let path = item.path.as_str();
        if !self.is_ready() || !takes_files(path) || !self.is_still_in_tree(item) {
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

    /// Whether the item is of this account. Says it when not.
    fn is_in_time(&mut self, item: &Item) -> bool {
        let is_it = item.generation >= self.since;
        if !is_it {
            self.notice = Some(CHANGED.to_owned());
        }
        is_it
    }

    /// Whether the folder of a menu is the one at its path now, as far as the listings know. Says it
    /// when not.
    fn is_still_in_tree(&mut self, item: &Item) -> bool {
        if !self.is_in_time(item) {
            return false;
        }
        let now = self.tree_item(&item.path).id;
        let is_other = item.id.is_some() && now.is_some() && now != item.id;
        if is_other {
            self.is_not_there(item);
        }
        !is_other
    }

    fn is_not_there(&mut self, item: &Item) {
        let is_folder = item.kind == RowKind::Folder;
        let text = if is_folder { NO_FOLDER } else { NO_FILE };
        self.notice = Some(text.to_owned());
    }

    /// The same place again changes nothing: its text stays.
    fn begin_name(&mut self, of: For, field: NameField) {
        let open = self.naming.as_ref().map(|naming| naming.of.at());
        if open != Some(of.at()) {
            self.leave_name();
            self.naming = Some(Naming { of, field });
        }
    }

    // A name is typed.

    /// The field of the name that is typed, and where it stands.
    pub fn name_field(&mut self) -> Option<(NameAt, &mut NameField)> {
        let naming = self.naming.as_mut()?;
        Some((naming.of.at(), &mut naming.field))
    }

    pub(super) fn is_naming_folder(&self) -> bool {
        let naming = self.naming.as_ref();
        naming.is_some_and(|naming| matches!(naming.of, For::NewFolder(_)))
    }

    /// Whether the name that is typed is the one of this row.
    pub(super) fn is_named_in(&self, row: usize) -> bool {
        match self.naming.as_ref().map(|naming| &naming.of) {
            Some(For::Row(item)) => self.row_of(item) == Some(row),
            _ => false,
        }
    }

    fn row_of(&self, item: &Item) -> Option<usize> {
        match item.id {
            Some(id) => self.rows().index_of(&RowId::Entry(id)),
            None => self.rows().index_of_path(&item.path),
        }
    }

    // A name ends.

    /// The field ends, and `Work::tell` takes the name. Return takes the focus away too, and that
    /// second end does nothing. All that the user does with the list, the sidebar or the search ends it
    /// as well, so this can come before or after.
    pub fn end_name(&mut self, how: End) {
        let Some(naming) = self.naming.take() else {
            return;
        };
        let Some(name) = naming.field.end(how) else {
            return;
        };
        self.named.push(match naming.of {
            For::NewFolder(parent) => {
                let picked = self.rows.picked();
                self.made_beside = Some(picked.and_then(|row| self.rows.id(row)));
                Named::NewFolder { parent, name }
            }
            For::Row(item) | For::TreeRow(item) => Named::Rename { item, name },
        });
    }

    /// The user goes on with something else.
    pub(super) fn leave_name(&mut self) {
        self.end_name(End::Left);
    }

    /// The rows below a folder of the tree go away.
    pub(super) fn leave_name_below(&mut self, folder: &str) {
        if let Some(Naming { of, .. }) = &self.naming
            && let For::TreeRow(item) = of
            && item.path != folder
            && is_in(&item.path, folder)
        {
            self.leave_name();
        }
    }

    /// The names that were typed since the last call. `Work::tell` takes them.
    #[must_use = "they are lost"]
    pub fn take_named(&mut self) -> Vec<Named> {
        std::mem::take(&mut self.named)
    }

    /// Another account: names are private.
    pub(super) fn forget_names(&mut self) {
        self.naming = None;
        self.named.clear();
    }

    /// Another binding for the same account: everything is still what it was.
    pub(super) fn keep_names(&mut self) {
        let generation = self.generation;
        if let Some(naming) = &mut self.naming {
            match &mut naming.of {
                For::NewFolder(folder) => folder.generation = generation,
                For::Row(item) | For::TreeRow(item) => item.generation = generation,
            }
        }
        for named in &mut self.named {
            match named {
                Named::Rename { item, .. } => item.generation = generation,
                Named::NewFolder { parent, .. } => parent.generation = generation,
            }
        }
    }

    /// Something was renamed, moved or deleted here.
    pub(super) fn names_follow(&mut self, change: &Change) {
        let follow = |path: &mut String| match change.after(std::mem::take(path)) {
            Some(now) => {
                *path = now;
                true
            }
            None => false,
        };
        let is_there = self
            .naming
            .as_mut()
            .is_none_or(|naming| match &mut naming.of {
                For::NewFolder(folder) => follow(&mut folder.path),
                For::Row(item) | For::TreeRow(item) => follow(&mut item.path),
            });
        let before = self.named.len();
        self.named.retain_mut(|named| match named {
            Named::Rename { item, .. } => follow(&mut item.path),
            Named::NewFolder { parent, .. } => follow(&mut parent.path),
        });
        if self.named.len() < before {
            self.notice = Some(GONE.to_owned());
        }
        if !is_there {
            self.name_is_gone();
        }
    }

    /// A name ends when what it is for is gone. Until then the field knows where that is.
    pub(super) fn settle_name(&mut self) {
        let Some(naming) = &self.naming else {
            return;
        };
        let now = match &naming.of {
            For::NewFolder(folder) => {
                let key = Key::new(&folder.path, false);
                let is_shown = *self.place.at() == At::Folder(folder.path.clone());
                if is_shown && !self.listings.is_gone(&key) {
                    Now::There
                } else {
                    Now::Gone
                }
            }
            For::Row(item) => self.row_now(item),
            For::TreeRow(item) => self.tree_row_now(item),
        };
        match now {
            Now::There => {}
            Now::At(path, generation) => {
                if let Some(naming) = &mut self.naming
                    && let For::Row(item) | For::TreeRow(item) = &mut naming.of
                {
                    item.path = path;
                    // After a new binding the rows can still be those of before.
                    item.generation = item.generation.max(generation);
                }
            }
            Now::Gone => self.name_is_gone(),
        }
    }

    fn row_now(&self, item: &Item) -> Now {
        let rows = self.rows();
        if let Some(row) = self.row_of(item) {
            let path = rows.path(row).unwrap_or(&item.path).to_owned();
            return Now::At(path, rows.generation().unwrap_or(self.generation));
        }
        let is_sure = if self.search.is_on() {
            !self.search.is_busy()
        } else {
            let is_kept = item.id.is_none() && has_note(&self.lists, &item.path);
            self.shows_rows() && self.is_complete() && !is_kept
        };
        if is_sure { Now::Gone } else { Now::There }
    }

    fn tree_row_now(&self, item: &Item) -> Now {
        let parent = parent_of(&item.path).unwrap_or_default();
        let Some(read) = self.listings.folder(&Key::new(parent, true)) else {
            return Now::There;
        };
        let folder = read.folder();
        let found = folder.entries.iter().find(|entry| match item.id {
            Some(id) => entry.id == id,
            None => entry.path == item.path,
        });
        match found {
            Some(entry) => Now::At(entry.path.clone(), folder.generation),
            // Without a next page there is no more to come.
            None if self.is_ready() && !self.listings.has_more(&Key::new(parent, true)) => {
                Now::Gone
            }
            None => Now::There,
        }
    }

    /// What was typed for it is lost, so that is said.
    fn name_is_gone(&mut self) {
        let Some(naming) = self.naming.take() else {
            return;
        };
        if naming.field.end(End::Left).is_none() {
            return;
        }
        match naming.of {
            For::NewFolder(_) => self.notice = Some(NO_FOLDER.to_owned()),
            For::Row(item) | For::TreeRow(item) => self.is_not_there(&item),
        }
    }

    // A new folder.

    /// A folder was made here. It is picked as soon as its row is there, unless the user went on since
    /// the name was typed.
    pub(crate) fn made_folder(&mut self, path: &str) -> Vec<Command> {
        let picked = self.rows.picked().and_then(|row| self.rows.id(row));
        let is_here = self.shown_folder().is_some() && self.shown_folder() == parent_of(path);
        if !is_here || self.made_beside.as_ref() != Some(&picked) {
            return Vec::new();
        }
        self.made = Some(path.to_owned());
        // It can be on any page.
        self.loads_all = true;
        self.settle(None)
    }

    pub(super) fn find_made(&mut self) {
        // The user is at something else by now.
        if self.naming.is_some() {
            self.made = None;
        }
        let row = self
            .made
            .as_ref()
            .and_then(|path| self.rows.index_of_path(path));
        if let Some(row) = row {
            self.made = None;
            self.rows.pick(Some(row), true);
            self.place_picks(row);
            // The next one can follow it.
            self.made_beside = Some(self.rows.id(row));
        }
    }
}

/// A note can leave the list of new ones while its name is typed.
fn has_note(lists: &NotesLists, path: &str) -> bool {
    let notes = lists.notes();
    notes.is_some_and(|read| read.notes().iter().any(|note| note.summary().path == path))
}
