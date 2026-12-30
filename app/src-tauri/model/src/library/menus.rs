//! Which buttons are on, and the menus.

use super::Library;
use crate::actions::{Action, MenuItem, menu, of_row};
use crate::notes_lists::List;
use crate::paths::takes_files;
use crate::place::At;
use crate::rows::RowKind;
use crate::sort::ListKind;

impl Library {
    /// The actions whose buttons are on. New Folder and Add Files are for the shown folder, the rest
    /// for the picked row. A note of the lists has no entry here: look it up by its path when the
    /// action runs.
    ///
    /// None while a search is on: the picked row and the folder are behind the results.
    pub fn can(&self) -> Vec<Action> {
        let mut can = Vec::new();
        if self.search.is_on() {
            return can;
        }
        if let At::Folder(path) = self.place.at()
            && self.is_ready()
            && takes_files(path)
        {
            can.extend([Action::NewFolder, Action::AddFiles]);
        }
        if let Some(row) = self.rows.picked().filter(|_| self.shows_rows()) {
            can.extend(self.can_with_row(row));
        }
        can
    }

    fn can_with_row(&self, row: usize) -> Vec<Action> {
        let ready = self.is_ready();
        if self.kind() == ListKind::Bin {
            return if ready {
                vec![Action::Restore]
            } else {
                Vec::new()
            };
        }
        let kind = self.rows.kind(row);
        let is_writable = self.rows.entry(row).is_none_or(|entry| entry.writable);
        let mut can = Vec::new();
        if matches!(kind, Some(RowKind::Note | RowKind::Folder)) {
            can.push(Action::Open);
        }
        // The other actions go by the path and could take the wrong one of two notes.
        if self.is_shared(row) {
            return can;
        }
        if ready && is_writable {
            can.extend([Action::Rename, Action::Delete]);
        }
        if ready && kind != Some(RowKind::Folder) {
            can.push(Action::Download);
        }
        can
    }

    fn is_shared(&self, row: usize) -> bool {
        let path = self
            .rows
            .path(row)
            .filter(|_| self.kind() == ListKind::Notes);
        path.is_some_and(|path| self.lists.is_shared(path))
    }

    /// The menu of the picked row. A right click picks it first. The results of a search have none yet.
    pub fn row_menu(&self) -> Vec<MenuItem> {
        let row = self.rows.picked().filter(|_| self.shows_rows());
        let Some(row) = row.filter(|_| !self.search.is_on()) else {
            return Vec::new();
        };
        let can = self.can_with_row(row);
        if self.kind() == ListKind::Bin {
            return menu(&[Action::Restore], |action| can.contains(&action));
        }
        let (Some(kind), Some(path)) = (self.rows.kind(row), self.rows.path(row)) else {
            return Vec::new();
        };
        menu(of_row(kind), |action| match action {
            // This is for the folder of the row, not for the shown one.
            Action::NewFolder | Action::AddFiles => self.is_ready() && takes_files(path),
            Action::SaveMarkdown => self.has_text(path) && !self.is_shared(row),
            action => can.contains(&action),
        })
    }

    /// Whether the note has something to save. Yes until the lists are read: the save looks again.
    fn has_text(&self, path: &str) -> bool {
        self.lists.notes().is_none_or(|read| {
            let mut notes = read.notes().iter().map(|note| note.summary());
            notes.any(|note| note.path == path && note.pages_with_text > 0)
        })
    }

    /// The menu of the empty part of the list.
    pub fn list_menu(&self) -> Vec<MenuItem> {
        match self.place.at() {
            At::Folder(_) if !self.search.is_on() => {
                let can = self.can();
                menu(&[Action::NewFolder, Action::AddFiles], |action| {
                    can.contains(&action)
                })
            }
            _ => Vec::new(),
        }
    }

    /// The menu of a folder in the tree.
    pub fn tree_menu(&self, path: &str) -> Vec<MenuItem> {
        let row = self.tree.rows().iter().find(|row| row.path == path);
        let is_writable = row.is_some_and(|row| row.writable);
        let ready = self.is_ready();
        menu(of_row(RowKind::Folder), |action| match action {
            Action::Open => true,
            Action::NewFolder | Action::AddFiles => ready && takes_files(path),
            _ => ready && is_writable,
        })
    }

    /// The menu of New in the sidebar. It does not wait for the list.
    pub fn new_menu(&self) -> Vec<MenuItem> {
        let some = self.lists.count(List::New).is_none_or(|count| count > 0);
        menu(&[Action::MarkAllSeen], |_| some)
    }
}
