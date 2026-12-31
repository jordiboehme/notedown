//! What can be done with a row, a folder or a list, for the buttons and the menus.

use std::sync::{Arc, OnceLock};

use notedown_app_core::library::{EntryKind, Which};
use notedown_app_core::review::pdf;
use notedown_app_core::save_markdown;

use crate::place::Change;
use crate::rows::RowKind;
use crate::text::silent;

const NO_FILE: &str = "This file is not there anymore.";
/// Why a row of a list with two notes at its path saves nothing: it goes by the path, and that could be the
/// other one.
pub const TWO_NOTES: &str = "Notedown does not know yet which note this is.";
pub(crate) const NO_FOLDER: &str = "This folder is not there anymore.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewFolder,
    AddFiles,
    Open,
    SaveMarkdown,
    SavePdf,
    Rename,
    Download,
    Delete,
    MarkAllSeen,
    Restore,
    ShowInFolder,
    Info,
}

impl Action {
    pub fn text(self) -> &'static str {
        match self {
            Self::NewFolder => "New Folder",
            Self::AddFiles => "Add Files...",
            Self::Open => "Open",
            Self::SaveMarkdown => save_markdown::MENU_TEXT,
            Self::SavePdf => pdf::MENU_TEXT,
            Self::Rename => "Rename",
            Self::Download => "Download",
            Self::Delete => "Delete",
            Self::MarkAllSeen => "Mark All as Seen",
            Self::Restore => "Restore",
            Self::ShowInFolder => "Show in Folder",
            Self::Info => "Info",
        }
    }
}

/// A file or a folder that something is done with, as the window showed it. Take it when a menu or a
/// field opens and keep it: what is at its path can be another file later.
#[derive(Clone, PartialEq, Eq)]
pub struct Item {
    /// The id of the server. The lists of notes do not have it, then the path counts.
    pub id: Option<u64>,
    pub path: String,
    pub kind: RowKind,
    /// It can be renamed, moved and deleted.
    pub writable: bool,
    /// The binding of the library that it was shown in. Nothing is done with it in another one.
    pub generation: u64,
    /// The look for the id that the list did not have, see `Work::look_up`.
    pub look: IdLook,
}

/// A look for the id of an [`Item`]. The copies of the item share it, so its answer comes to all of
/// them. It says nothing about which file it is: two items are the same with and without it.
#[derive(Clone, Default)]
pub struct IdLook(Option<Arc<OnceLock<Option<u64>>>>);

impl PartialEq for IdLook {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for IdLook {}

impl IdLook {
    /// False when it began before.
    pub(crate) fn begin(&mut self) -> bool {
        let is_new = self.0.is_none();
        self.0.get_or_insert_default();
        is_new
    }

    /// `None` when there is no such file or folder.
    pub(crate) fn answer(&self, id: Option<u64>) {
        if let Some(look) = &self.0 {
            let _ = look.set(id);
        }
    }

    fn found(&self) -> Option<Option<u64>> {
        self.0.as_ref()?.get().copied()
    }

    /// What it found stays when the item is at another path or in another binding. An answer that did
    /// not come yet, or that found nothing, was for the old one.
    pub(crate) fn go_on(&mut self) {
        if self.found().flatten().is_none() {
            self.0 = None;
        }
    }
}

impl Item {
    pub(crate) fn entry_kind(&self) -> EntryKind {
        match self.kind {
            RowKind::Folder => EntryKind::Folder,
            RowKind::Note | RowKind::File => EntryKind::File,
        }
    }

    /// The look said that there is no such file or folder.
    pub(crate) fn is_gone(&self) -> bool {
        self.id.is_none() && self.look.found() == Some(None)
    }

    /// Whether what a list has in its place now is not it, as far as somebody can say. `now` is the id
    /// there.
    pub(crate) fn is_other_than(&self, now: Option<u64>) -> bool {
        let known = self.id.or(self.look.found().flatten());
        self.is_gone() || known.zip(now).is_some_and(|(id, now)| id != now)
    }

    /// Says that it is not there any more, or that something else is.
    pub(crate) fn gone(&self) -> &'static str {
        match self.kind {
            RowKind::Folder => NO_FOLDER,
            RowKind::Note | RowKind::File => NO_FILE,
        }
    }

    /// The library bound again for the same account.
    pub(crate) fn goes_on_in(&mut self, generation: u64) {
        self.generation = generation;
        self.look.go_on();
    }

    /// Follows a change of its path. False when it is gone.
    pub(crate) fn follow(&mut self, change: &Change) -> bool {
        let Some(now) = change.after(self.path.clone()) else {
            return false;
        };
        if now != self.path {
            self.path = now;
            self.look.go_on();
        }
        true
    }

    /// For `Library::within` of the core. Without an id, and before a look found one, only the kind
    /// can say that it is not another one by now.
    pub fn which(&self) -> Which {
        if let Some(id) = self.id {
            return Which::Id(id);
        }
        let (path, kind) = (self.path.clone(), self.entry_kind());
        match self.look.found().flatten() {
            Some(id) => Which::Found { id, path, kind },
            None => Which::At { path, kind },
        }
    }
}

/// A folder that something goes into, as the window showed it. Take it when the dialog opens.
#[derive(Clone, PartialEq, Eq)]
pub struct FolderAt {
    pub path: String,
    /// As in [`Item`].
    pub generation: u64,
}

silent!(FolderAt, Menu, IdLook);

/// Without its path.
impl std::fmt::Debug for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Item")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// An entry of a menu. One that does not apply now is off and not left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub action: Action,
    pub text: &'static str,
    pub enabled: bool,
    /// Why it is off, when the user cannot see it.
    pub why_off: Option<&'static str>,
}

/// A menu and what it is about. Its actions are for this item, whatever the list shows by the time
/// that one is clicked.
#[derive(Clone, PartialEq, Eq)]
pub struct Menu {
    pub items: Vec<MenuItem>,
    /// `None` for an item of the recycle bin.
    pub item: Option<Item>,
}

/// The menu with these actions, of which `can` holds the ones that are on.
pub(crate) fn menu(actions: &[Action], can: impl Fn(Action) -> bool) -> Vec<MenuItem> {
    let item = |action: &Action| MenuItem {
        action: *action,
        text: action.text(),
        enabled: can(*action),
        why_off: None,
    };
    actions.iter().map(item).collect()
}

/// What the menu of a row has.
pub(crate) fn of_row(kind: RowKind) -> &'static [Action] {
    match kind {
        RowKind::Note => &[
            Action::Open,
            Action::SaveMarkdown,
            Action::SavePdf,
            Action::Rename,
            Action::Download,
            Action::Info,
            Action::Delete,
        ],
        RowKind::File => &[
            Action::Rename,
            Action::Download,
            Action::Info,
            Action::Delete,
        ],
        RowKind::Folder => &[
            Action::Open,
            Action::NewFolder,
            Action::AddFiles,
            Action::Rename,
            Action::Info,
            Action::Delete,
        ],
    }
}
