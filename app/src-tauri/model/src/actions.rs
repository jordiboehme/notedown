//! What can be done with a row, a folder or a list, for the buttons and the menus.

use notedown_app_core::save_markdown;

use crate::rows::RowKind;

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
        }
    }
}

/// An entry of a menu. One that does not apply now is off and not left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub action: Action,
    pub text: &'static str,
    pub enabled: bool,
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
