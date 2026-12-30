//! Where the window is: what the list shows, which row is picked and which note is open next to it.

use crate::command::Run;
use crate::paths::{Part, is_in, joined, moved, note_title, parent_of, parts};

/// What the sidebar selects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum At {
    #[default]
    New,
    All,
    Bin,
    /// A folder by its path.
    Folder(String),
}

/// A part of the text of a note, by the ids of the page and of the block on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub page: String,
    pub block: String,
}

/// Which opening of a note this is. A note that is opened again has another one and is read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opening(Run);

/// The open note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenNote {
    /// It changes when the note is renamed or moved.
    pub path: String,
    /// Known once the note was found in the lists or read. It stays with the note.
    pub key: Option<String>,
    /// The hit of a search that it was opened at.
    pub block: Option<Block>,
    pub opening: Opening,
    /// It was opened from its folder, so the path is the one of the server.
    pub(crate) from_folder: bool,
}

/// A file or a folder is at another path, or gone without `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub from: String,
    pub to: Option<String>,
}

impl Change {
    /// Where something is after it that was at `path`. `None` when it is gone.
    pub(crate) fn after(&self, path: String) -> Option<String> {
        if !is_in(&path, &self.from) {
            return Some(path);
        }
        moved(&path, &self.from, self.to.as_deref()?)
    }
}

/// The path above the list or the note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathView {
    pub parts: Vec<Part>,
    /// The whole path for the tooltip.
    pub full: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Naming {
    Rename(String),
    NewFolder,
}

/// The place, the picked row, the open note and the name that is typed.
#[derive(Clone, Debug, Default)]
pub struct Place {
    at: At,
    picked: Option<String>,
    note: Option<OpenNote>,
    naming: Option<Naming>,
    /// The account changed, and the shown folder is still the one of the old account.
    of_other_account: bool,
}

/// What stands for a folder whose name must not show.
pub(crate) const LIBRARY: &str = "Library";

impl Place {
    pub fn at(&self) -> &At {
        &self.at
    }

    /// Shows a place with nothing picked. The note stays open.
    pub fn show(&mut self, at: At) {
        self.at = at;
        self.picked = None;
        self.naming = None;
        self.of_other_account = false;
    }

    /// The account changed. The place stays until it is known whether the new one has it, but its
    /// name says something about the old one and does not show.
    pub(crate) fn leave_account(&mut self) {
        self.picked = None;
        self.naming = None;
        self.of_other_account = matches!(self.at, At::Folder(_));
    }

    /// The new account has the folder, too.
    pub(crate) fn is_known(&mut self) {
        self.of_other_account = false;
    }

    pub fn is_of_other_account(&self) -> bool {
        self.of_other_account
    }

    /// The path of the picked row.
    pub fn picked(&self) -> Option<&str> {
        self.picked.as_deref()
    }

    /// Picks another row. A name that is typed in the row of before ends.
    pub fn pick(&mut self, path: &str) {
        if self.picked.as_deref() != Some(path) {
            self.picked = Some(path.to_owned());
            self.naming = None;
        }
    }

    /// The picked row is at another path, or gone.
    pub(crate) fn picked_is_at(&mut self, path: Option<&str>) {
        if self.picked.as_deref() == path {
            return;
        }
        if matches!(self.naming, Some(Naming::Rename(_))) {
            self.naming = None;
        }
        self.picked = path.map(str::to_owned);
    }

    pub fn note(&self) -> Option<&OpenNote> {
        self.note.as_ref()
    }

    pub(crate) fn note_mut(&mut self) -> Option<&mut OpenNote> {
        self.note.as_mut()
    }

    /// Opens a note, also when it is open already.
    pub fn open_note(&mut self, path: &str, block: Option<Block>) {
        self.note = Some(OpenNote {
            path: path.to_owned(),
            key: None,
            block,
            opening: Opening(Run::next()),
            from_folder: false,
        });
    }

    pub fn close_note(&mut self) {
        self.note = None;
    }

    /// The path of the row whose new name is typed.
    pub fn renaming(&self) -> Option<&str> {
        match &self.naming {
            Some(Naming::Rename(path)) => Some(path),
            _ => None,
        }
    }

    /// Whether the name of a new folder is typed.
    pub fn is_naming(&self) -> bool {
        self.naming == Some(Naming::NewFolder)
    }

    pub fn begin_rename(&mut self, path: &str) {
        self.naming = Some(Naming::Rename(path.to_owned()));
    }

    pub fn begin_new_folder(&mut self) {
        self.naming = Some(Naming::NewFolder);
    }

    pub fn end_name(&mut self) {
        self.naming = None;
    }

    /// Follows a change that was made here. A deleted note closes, and in place of a deleted folder
    /// the one above it shows.
    pub fn follow(&mut self, change: &Change) {
        let from = change.from.as_str();
        let after = |path: &str| change.to.as_deref().and_then(|to| moved(path, from, to));
        if let At::Folder(folder) = &self.at
            && is_in(folder, from)
        {
            let to = after(folder).or_else(|| parent_of(from).map(str::to_owned));
            self.show(to.map_or(At::New, At::Folder));
        }
        if let Some(path) = self.picked.take_if(|path| is_in(path, from)) {
            self.naming = None;
            self.picked = after(&path).filter(|path| self.can_hold(path));
        }
        if let Some(note) = &mut self.note
            && is_in(&note.path, from)
        {
            match after(&note.path) {
                Some(path) => note.path = path,
                None => self.note = None,
            }
        }
    }

    /// Whether the list can have a row for this path. New and All notes have notes of all folders.
    fn can_hold(&self, path: &str) -> bool {
        match &self.at {
            At::Folder(folder) => parent_of(path) == Some(folder),
            _ => true,
        }
    }

    /// The path of the open note, else the place.
    pub fn path(&self) -> PathView {
        let text = |label: &str| Part {
            label: label.to_owned(),
            path: None,
        };
        let parts = match (&self.note, &self.at) {
            (Some(note), _) => {
                let mut parts = parts(parent_of(&note.path).unwrap_or(""));
                parts.push(text(&note_title(&note.path)));
                parts
            }
            (None, At::Folder(_)) if self.of_other_account => vec![text(LIBRARY)],
            (None, At::Folder(path)) => parts(path),
            (None, At::New) => vec![text("New")],
            (None, At::All) => vec![text("All notes")],
            (None, At::Bin) => vec![text("Recycle bin")],
        };
        PathView {
            full: joined(&parts),
            parts,
        }
    }
}
