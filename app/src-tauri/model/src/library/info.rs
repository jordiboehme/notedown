//! "Info" in the library: what it is about, and what the window knows of it.

use notedown_app_core::info::{Info as Found, created_ms, is_of_path};
use notedown_app_core::library::{Entry, Key};
use notedown_app_core::notes::NoteSummary;

use super::Library;
use crate::actions::Item;
use crate::command::{Command, InfoAsk, Run};
use crate::info::{Info, Known};
use crate::paths::{folder_label, name_of, note_title, parent_of};
use crate::place::Change;
use crate::rows::RowKind;
use crate::text::{NAME, one_line};

/// Its name in one line. The one of a note is without its ending.
fn title_of(kind: RowKind, path: &str) -> String {
    match kind {
        RowKind::Note => note_title(path),
        _ => one_line(name_of(path), NAME),
    }
}

impl Library {
    /// The open panel.
    pub fn info(&self) -> Option<&Info> {
        self.info.as_ref()
    }

    /// Opens the panel for what a menu is about.
    pub fn show_info(&mut self, item: &Item, now_ms: u64) -> Vec<Command> {
        let mut info = Info {
            run: Run::next(),
            path: item.path.clone(),
            kind: item.kind,
            opening: None,
            title: title_of(item.kind, &item.path),
            created: Known::No,
            changed: Known::No,
            size: Known::No,
            pages: Known::No,
            contents: None,
            folder: folder_label(&item.path),
            opened_ms: now_ms,
        };
        let entry = self.listed_entry(&item.path);
        let changed = entry.and_then(|entry| u64::try_from(entry.mtime_ms).ok());
        info.changed = Known::of(changed.filter(|ms| *ms > 0));
        if item.kind == RowKind::Folder {
            info.contents = self.items_in(&item.path);
            self.info = Some(info);
            return Vec::new();
        }
        info.size = Known::of(entry.and_then(|entry| entry.size));
        let needs_entry = entry.is_none();
        if needs_entry {
            info.changed = Known::Waits;
            info.size = Known::Waits;
        }
        let stored = if item.kind == RowKind::Note {
            self.facts_of_note(&item.path, &mut info)
        } else {
            None
        };
        let run = info.run;
        self.info = Some(info);
        let ask = InfoAsk {
            run,
            path: item.path.clone(),
            entry: needs_entry,
            stored,
        };
        let is_needed = needs_entry || ask.stored.is_some();
        is_needed
            .then_some(Command::ReadInfo(ask))
            .into_iter()
            .collect()
    }

    /// The same for the open note.
    pub fn show_note_info(&mut self, now_ms: u64) -> Vec<Command> {
        let Some(item) = self.open_item() else {
            return Vec::new();
        };
        let commands = self.show_info(&item, now_ms);
        let opening = self.place.note().map(|note| note.opening);
        if let Some(info) = &mut self.info {
            info.opening = opening;
        }
        self.info_follows_note();
        commands
    }

    /// A file or a folder was renamed, moved or deleted here. The panel goes along with it.
    pub(super) fn info_follows(&mut self, change: &Change) {
        let Some(info) = &mut self.info else {
            return;
        };
        let before = info.path.clone();
        if !change.takes_along(&mut info.path) {
            self.info = None;
        } else if info.path != before {
            info.title = title_of(info.kind, &info.path);
            info.folder = folder_label(&info.path);
        }
    }

    /// The panel of the open note has the name and the folder that stand in its head.
    pub(super) fn info_follows_note(&mut self) {
        let title = self.note_title();
        let (Some(info), Some(note), Some(title)) = (&mut self.info, self.place.note(), title)
        else {
            return;
        };
        if info.opening == Some(note.opening) {
            info.path.clone_from(&note.path);
            info.folder = folder_label(&note.path);
            info.title = title;
        }
    }

    pub fn end_info(&mut self) {
        self.info = None;
    }

    /// The answer to [`Command::ReadInfo`]. One for another panel does nothing.
    pub fn info_read(&mut self, ask: InfoAsk, found: Found) -> Vec<Command> {
        if let Some(info) = self.info.as_mut().filter(|info| info.run == ask.run) {
            info.found(found);
        }
        Vec::new()
    }

    /// Fills in what the lists and the open note know. Gives where the store has the note when it has
    /// to be asked too.
    fn facts_of_note(&self, path: &str, info: &mut Info) -> Option<String> {
        let open = self.place.note().filter(|note| note.path == path);
        let read = open.and(self.note.as_ref()).and_then(|note| note.text());
        let known = open.and_then(|note| note.key.as_deref());
        let known = read.and_then(|read| read.key()).or(known);
        let listed = self.listed_note(path, known);
        let pages = listed.map(|note| note.pages);
        // The open note counts the pages of the file that the server has.
        info.pages = Known::of(read.map(|read| read.pages().len()).or(pages));
        let key = listed.map(|note| note.key.as_str()).or(known);
        if let Some(id) = key.filter(|key| !is_of_path(key)) {
            info.created = Known::of(created_ms(id, info.opened_ms));
            if matches!(info.pages, Known::Is(_)) {
                return None;
            }
        }
        let stored = self.lists.stored_path(path)?.to_owned();
        if key.is_none_or(is_of_path) {
            info.created = Known::Waits;
        }
        if matches!(info.pages, Known::No) {
            info.pages = Known::Waits;
        }
        Some(stored)
    }

    /// For the open note its key counts: for a while the lists can have two notes at one path.
    fn listed_note(&self, path: &str, key: Option<&str>) -> Option<&NoteSummary> {
        let notes = self.lists.notes().into_iter();
        let mut notes = notes.flat_map(|read| read.notes()).map(|row| row.summary());
        let mut by_path = notes.clone();
        let by_key = notes.find(|note| key == Some(note.key.as_str()));
        by_key.or_else(|| by_path.find(|note| note.path == path))
    }

    /// It as a folder that is shown lists it: the list or the tree.
    fn listed_entry(&self, path: &str) -> Option<&Entry> {
        let folder = parent_of(path)?;
        let read = |folders_only| self.listings.folder(&Key::new(folder, folders_only));
        let mut lists = [false, true].into_iter().filter_map(read);
        lists.find_map(|read| {
            let mut entries = read.folder().entries.iter();
            entries.find(|entry| entry.path == path)
        })
    }

    /// How many items the folder has. `None` until all of them are listed.
    fn items_in(&self, path: &str) -> Option<usize> {
        let folder = self.listings.folder(&Key::new(path, false))?.folder();
        folder.complete.then_some(folder.entries.len())
    }
}
