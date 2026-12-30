//! The folders in the sidebar.

use std::collections::BTreeSet;

use notedown_app_core::library::{EntryKind, Key};

use crate::command::Run;
use crate::listings::{FolderRead, Listings};
use crate::paths::{self, ROOTS, is_in, is_in_tree, is_root, parent_of};
use crate::sort::{ListKind, order_folder};
use crate::text::{NAME, one_line};

/// One folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRow {
    pub path: String,
    /// In one line.
    pub name: String,
    /// 0 for a folder of the device.
    pub depth: usize,
    pub open: bool,
    /// It is open and some folders below it are still to come.
    pub loading: bool,
    /// It has no folders, so there is nothing to open.
    pub empty: bool,
    /// Why its folders could not be listed. It shows below the row.
    pub error: Option<String>,
    /// The list shows this folder.
    pub selected: bool,
    /// It can be renamed, moved and deleted. A folder of the device never can.
    pub writable: bool,
}

/// Says whether the rows of a [`Tree`] are still the same. No two builds have the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Built(Run);

/// Which folders are open, and the rows that follow from it.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    /// A folder is open only when all folders above it are.
    open: BTreeSet<String>,
    rows: Vec<TreeRow>,
    built: Option<Built>,
    missing: Vec<Key>,
    more: Vec<Key>,
    scroll_to: Option<String>,
}

impl Tree {
    /// The tree with the folders that were open before. What cannot be open is left out.
    pub fn with_open(open: impl IntoIterator<Item = String>) -> Self {
        let mut tree = Self::default();
        let open: BTreeSet<String> = open.into_iter().collect();
        // Sorted, a folder comes after the ones above it.
        for path in open {
            tree.open(path);
        }
        tree
    }

    fn open(&mut self, path: String) {
        let above = is_root(&path) || parent_of(&path).is_some_and(|up| self.open.contains(up));
        if above && is_in_tree(&path) {
            self.open.insert(path);
        }
    }

    /// `None` before the first build.
    pub fn built(&self) -> Option<Built> {
        self.built
    }

    pub fn opened(&self) -> impl Iterator<Item = &str> {
        self.open.iter().map(String::as_str)
    }

    /// Another account: only the folders of the device are the same.
    pub fn leave_account(&mut self) {
        self.open.retain(|path| is_root(path));
    }

    /// Opens a folder, or closes it with all below it.
    pub fn toggle(&mut self, path: &str) {
        if self.open.contains(path) {
            self.close(path);
        } else {
            self.open(path.to_owned());
        }
    }

    fn close(&mut self, path: &str) {
        self.open.retain(|open| !is_in(open, path));
        let below = |to: &String| to != path && is_in(to, path);
        self.scroll_to.take_if(|to| below(to));
    }

    /// Opens the folders above `path`, not `path` itself.
    pub fn open_above(&mut self, path: &str) {
        if !is_in_tree(path) {
            return;
        }
        let mut above = paths::parts(path);
        above.pop();
        for path in above.into_iter().filter_map(|part| part.path) {
            self.open(path);
        }
    }

    /// Scrolls to this folder once, as soon as it has a row.
    pub fn show_once(&mut self, path: &str) {
        self.scroll_to = is_in_tree(path).then(|| path.to_owned());
    }

    /// The row to scroll to.
    pub fn take_scroll(&mut self) -> Option<usize> {
        let to = self.scroll_to.as_ref()?;
        let row = self.rows.iter().position(|row| row.path == *to)?;
        self.scroll_to = None;
        Some(row)
    }

    /// A folder was renamed or moved, or deleted without `to`.
    pub fn follow(&mut self, from: &str, to: Option<&str>) {
        let open = std::mem::take(&mut self.open);
        let follow = |path: String| match (is_in(&path, from), to) {
            (false, _) => Some(path),
            (true, Some(to)) => paths::moved(&path, from, to),
            (true, None) => None,
        };
        self.open = Self::with_open(open.into_iter().filter_map(follow)).open;
    }

    /// Makes the rows anew, with the folder `selected` marked.
    pub fn build(&mut self, listings: &Listings, selected: Option<&str>) {
        self.built = Some(Built(Run::next()));
        self.close_gone(listings);
        self.rows.clear();
        self.missing.clear();
        self.more.clear();
        for (path, name) in ROOTS {
            self.add(listings, selected, path, name, 0, false);
        }
    }

    /// Closes the folders that are not in the listing of their parent any more.
    fn close_gone(&mut self, listings: &Listings) {
        let is_gone = |path: &String| {
            let parent = Key::new(parent_of(path).unwrap_or(""), true);
            let read = listings
                .folder(&parent)
                .filter(|read| read.folder().complete);
            !is_root(path) && read.is_some_and(|read| !folders(read).any(|at| at == path))
        };
        let gone: Vec<_> = self
            .open
            .iter()
            .filter(|path| is_gone(path))
            .cloned()
            .collect();
        for path in gone {
            self.close(&path);
        }
    }

    fn add(
        &mut self,
        listings: &Listings,
        selected: Option<&str>,
        path: &str,
        name: &str,
        depth: usize,
        writable: bool,
    ) {
        let open = self.open.contains(path);
        let key = Key::new(path, true);
        let read = listings.folder(&key).filter(|_| open);
        let error = listings.error(&key).filter(|_| open);
        let complete = read.is_some_and(|read| read.folder().complete);
        self.rows.push(TreeRow {
            path: path.to_owned(),
            name: one_line(name, NAME),
            depth,
            open,
            loading: open && !complete && error.is_none(),
            empty: complete && read.is_some_and(|read| folders(read).next().is_none()),
            error: error.map(str::to_owned),
            selected: selected == Some(path),
            writable,
        });
        if !open {
            return;
        }
        if listings.is_missing(&key) {
            self.missing.push(key);
        } else if listings.has_more(&key) && error.is_none() {
            self.more.push(key);
        }
        let Some(read) = read else {
            return;
        };
        // Only what is directly below: with a wrong path from outside this would go in a circle.
        for index in order_folder(read, ListKind::Folder.first_sort()) {
            let Some(entry) = read.entry(index) else {
                continue;
            };
            if is_folder_of(read, entry.kind, &entry.path) {
                let (path, name) = (&entry.path, &entry.name);
                self.add(listings, selected, path, name, depth + 1, entry.writable);
            }
        }
    }

    pub fn rows(&self) -> &[TreeRow] {
        &self.rows
    }

    /// The open folders without a listing.
    pub fn missing(&self) -> &[Key] {
        &self.missing
    }

    /// The open folders with a next page. The tree loads them all.
    pub fn more(&self) -> &[Key] {
        &self.more
    }
}

/// The paths of the folders directly below.
fn folders(read: &FolderRead) -> impl Iterator<Item = &str> {
    let entries = read.folder().entries.iter();
    entries
        .filter(|entry| is_folder_of(read, entry.kind, &entry.path))
        .map(|entry| entry.path.as_str())
}

fn is_folder_of(read: &FolderRead, kind: EntryKind, path: &str) -> bool {
    kind == EntryKind::Folder && parent_of(path) == Some(read.folder().path.as_str())
}
