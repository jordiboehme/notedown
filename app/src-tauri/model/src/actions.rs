//! What can be done with a row, a folder or a list, for the buttons and the menus.

use notedown_app_core::library::{EntryKind, Which};
use notedown_app_core::save_markdown;

use crate::rows::RowKind;
use crate::text::silent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewFolder,
    AddFiles,
    Open,
    SaveMarkdown,
    Rename,
    Download,
    Delete,
    MarkAllSeen,
    Restore,
    ShowInFolder,
}

impl Action {
    pub fn text(self) -> &'static str {
        match self {
            Self::NewFolder => "New Folder",
            Self::AddFiles => "Add Files...",
            Self::Open => "Open",
            Self::SaveMarkdown => save_markdown::MENU_TEXT,
            Self::Rename => "Rename",
            Self::Download => "Download",
            Self::Delete => "Delete",
            Self::MarkAllSeen => "Mark All as Seen",
            Self::Restore => "Restore",
            Self::ShowInFolder => "Show in Folder",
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
}

impl Item {
    /// For `Library::within` of the core. Without an id only the kind can say that it is not another
    /// one by now.
    pub fn which(&self) -> Which {
        match self.id {
            Some(id) => Which::Id(id),
            None => Which::At {
                path: self.path.clone(),
                kind: match self.kind {
                    RowKind::Folder => EntryKind::Folder,
                    RowKind::Note | RowKind::File => EntryKind::File,
                },
            },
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

silent!(FolderAt, Menu);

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
    };
    actions.iter().map(item).collect()
}

/// What the menu of a row has.
pub(crate) fn of_row(kind: RowKind) -> &'static [Action] {
    match kind {
        RowKind::Note => &[
            Action::Open,
            Action::SaveMarkdown,
            Action::Rename,
            Action::Download,
            Action::Delete,
        ],
        RowKind::File => &[Action::Rename, Action::Download, Action::Delete],
        RowKind::Folder => &[
            Action::Open,
            Action::NewFolder,
            Action::AddFiles,
            Action::Rename,
            Action::Delete,
        ],
    }
}
