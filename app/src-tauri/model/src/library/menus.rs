//! Which buttons are on, and the menus.

use notedown_app_core::save_markdown::NO_TEXT;

use super::Library;
use crate::actions::{Action, Menu, MenuItem, TWO_NOTES, menu, of_row};
use crate::notes_lists::List;
use crate::paths::{is_root, takes_files};
use crate::place::At;
use crate::rows::{RowId, RowKind};

impl Library {
    /// The actions whose buttons are on. New Folder and Add Files are for the shown folder, the rest
    /// for the picked row, see [`Library::item_for`]. A note of the lists and a result of a search have
    /// no entry here: look it up by its path when the action runs.
    ///
    /// While a search is on, the picked row is the one of the results, and the folder behind them takes
    /// nothing.
    pub fn can(&self) -> Vec<Action> {
        let mut can = Vec::new();
        if self.shown_folder().is_some_and(takes_files) {
            can.extend([Action::NewFolder, Action::AddFiles]);
        }
        if let Some(row) = self.rows().picked().filter(|_| self.shows_rows()) {
            can.extend(self.can_with_row(row));
        }
        can
    }

    fn can_with_row(&self, row: usize) -> Vec<Action> {
        let ready = self.is_ready();
        let rows = self.rows();
        if self.is_bin() {
            let runs = |key: &String| self.bin.is_emptying || self.bin.restoring.contains(key);
            let can = match rows.id(row) {
                Some(RowId::Bin(key)) => ready && !runs(&key),
                _ => false,
            };
            return can.then_some(Action::Restore).into_iter().collect();
        }
        let kind = rows.kind(row);
        let is_writable = rows.entry(row).is_none_or(|entry| entry.writable);
        let mut can = Vec::new();
        if matches!(kind, Some(RowKind::Note | RowKind::Folder)) {
            can.push(Action::Open);
        }
        // The other actions go by the path and could take the wrong one of two notes.
        if self.is_shared(row) {
            return can;
        }
        can.push(Action::Info);
        if ready && is_writable {
            can.extend([Action::Rename, Action::Delete]);
        }
        if ready && kind != Some(RowKind::Folder) {
            can.push(Action::Download);
        }
        if ready && self.search.is_on() {
            can.push(Action::ShowInFolder);
        }
        can
    }

    /// Whether the lists have two notes at the path of this row. A path of the server is of one.
    fn is_shared(&self, row: usize) -> bool {
        let rows = self.rows();
        let path = rows.path(row).filter(|_| !rows.is_from_server(row));
        path.is_some_and(|path| self.lists.is_shared(path))
    }

    /// The menu of the picked row. A right click picks it first. `None` without one.
    pub fn row_menu(&self) -> Option<Menu> {
        let rows = self.rows();
        let row = rows.picked().filter(|_| self.shows_rows())?;
        let can = self.can_with_row(row);
        if self.is_bin() {
            let items = menu(&[Action::Restore], |action| can.contains(&action));
            return Some(Menu { items, item: None });
        }
        let item = self.item_of(row)?;
        let (kind, path) = (item.kind, item.path.as_str());
        let mut actions = of_row(kind).to_vec();
        if self.search.is_on() {
            // "Delete" stays the last one, below its line.
            let delete = actions.iter().position(|one| *one == Action::Delete);
            actions.insert(delete.unwrap_or(actions.len()), Action::ShowInFolder);
        }
        let mut items = menu(&actions, |action| match action {
            // This is for the folder of the row, not for the shown one.
            Action::NewFolder | Action::AddFiles => self.is_ready() && takes_files(path),
            // They say why they are off.
            Action::SaveMarkdown | Action::SavePdf => true,
            action => can.contains(&action),
        });
        for item in items.iter_mut().filter(|item| item.enabled) {
            item.why_off = match item.action {
                Action::SaveMarkdown | Action::SavePdf if self.is_shared(row) => Some(TWO_NOTES),
                Action::SaveMarkdown if !self.has_text(path) => Some(NO_TEXT),
                Action::SaveMarkdown => self.why_no_save(),
                Action::SavePdf => self.why_no_pdf_of(path),
                _ => None,
            };
            item.enabled = item.why_off.is_none();
        }
        let item = Some(item);
        Some(Menu { items, item })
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

    /// The menu of a folder in the tree. One of the device only takes files.
    pub fn tree_menu(&self, path: &str) -> Menu {
        let row = self.tree.rows().iter().find(|row| row.path == path);
        let is_writable = row.is_some_and(|row| row.writable);
        let ready = self.is_ready();
        let actions = if is_root(path) {
            &[Action::NewFolder, Action::AddFiles]
        } else {
            of_row(RowKind::Folder)
        };
        let items = menu(actions, |action| match action {
            Action::Open | Action::Info => true,
            Action::NewFolder | Action::AddFiles => ready && takes_files(path),
            _ => ready && is_writable,
        });
        Menu {
            items,
            item: Some(self.tree_item(path)),
        }
    }

    /// The menu of New in the sidebar. It does not wait for the list.
    pub fn new_menu(&self) -> Vec<MenuItem> {
        let some = self.lists.count(List::New).is_none_or(|count| count > 0);
        menu(&[Action::MarkAllSeen], |_| some)
    }
}
