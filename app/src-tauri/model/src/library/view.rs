//! What the window shows around the rows: the sidebar, the head of the list, its errors and the texts
//! in place of the rows.

use notedown_app_core::library::{Key, LibraryState};

use super::Library;
use crate::SettingsPage;
use crate::notes_lists::List;
use crate::paths::parts;
use crate::place::{At, LIBRARY};
use crate::search::{Scope, Where};
use crate::text::{ERROR, grouped, one_line};
use crate::tree::TreeRow;

const LOADING: &str = "Loading...";

/// A line in place of the rows or the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instead {
    pub text: String,
    /// The page that the button "Settings" opens.
    pub settings: Option<SettingsPage>,
}

/// The list without its rows. While a search is on it is about the results. Then the title is still the
/// one of the list when the search looks only there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListView {
    pub title: String,
    /// Whether the button "Mark All as Seen" is on. `None` where there is none.
    pub mark_all: Option<bool>,
    /// An error above the rows, which stay. With the button "Try Again".
    pub error: Option<String>,
    /// Shown in place of the rows. Then no row can be used.
    pub instead: Option<Instead>,
    /// The line below the rows.
    pub below: Option<&'static str>,
}

/// A row of the sidebar that is not a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarRow {
    pub label: &'static str,
    /// The number beside it. None for 0.
    pub count: Option<String>,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sidebar<'a> {
    pub new: SidebarRow,
    pub all: SidebarRow,
    /// The tree and the bin are there only while the library is ready.
    pub tree: Option<&'a [TreeRow]>,
    pub bin: Option<SidebarRow>,
    /// Why they are not.
    pub state: Option<Instead>,
}

/// The title of the results from everywhere.
const RESULTS: &str = "Search Results";

impl Library {
    pub fn sidebar(&self) -> Sidebar<'_> {
        let at = self.place.at();
        let row = |label, place, count: Option<usize>| SidebarRow {
            label,
            count: count
                .filter(|count| *count > 0)
                .map(|count| grouped(count as u64)),
            selected: *at == place,
        };
        let ready = self.is_ready();
        Sidebar {
            new: row("New", At::New, self.lists.count(List::New)),
            all: row("All notes", At::All, self.lists.count(List::All)),
            tree: ready.then(|| self.tree.rows()),
            bin: ready.then(|| row("Recycle bin", At::Bin, None)),
            state: self.not_ready(),
        }
    }

    /// Whether the core said how the library is. Until then the text in its place is no news.
    pub fn knows_state(&self) -> bool {
        self.state.is_some()
    }

    pub fn list(&self) -> ListView {
        let title = match self.place.at() {
            At::New => "New notes".to_owned(),
            At::All => "All notes".to_owned(),
            At::Bin => "Recycle bin".to_owned(),
            At::Folder(_) if self.place.is_of_other_account() => LIBRARY.to_owned(),
            At::Folder(path) => parts(path)
                .pop()
                .map_or_else(String::new, |part| part.label),
        };
        if self.search.is_on() {
            let title = match self.search.scope_in(Where::of(&self.place)) {
                Scope::Here => title,
                Scope::Everywhere => RESULTS.to_owned(),
            };
            return ListView {
                title,
                mark_all: None,
                // It stands below the heading of its part, see `Rows::lines`.
                error: None,
                instead: None,
                below: None,
            };
        }
        let error = self.error();
        let instead = self.instead(error.is_some());
        let more = match self.list_key() {
            Some(key) => self.listings.has_more(&key),
            None => self.bin.read.is_some() && *self.place.at() == At::Bin && !self.is_complete(),
        };
        ListView {
            title,
            mark_all: (*self.place.at() == At::New).then(|| self.lists.can_mark_all()),
            below: (more && instead.is_none() && error.is_none()).then_some("Loading more..."),
            error,
            instead,
        }
    }

    fn error(&self) -> Option<String> {
        let text = match self.place.at() {
            At::New => self.lists.error(List::New),
            At::All => self.lists.error(List::All),
            At::Bin if !self.is_ready() => None,
            At::Bin => self.bin.error.as_deref(),
            At::Folder(_) if !self.is_ready() => None,
            At::Folder(path) => self.listings.error(&Key::new(path, false)),
        };
        text.map(str::to_owned)
    }

    fn instead(&self, failed: bool) -> Option<Instead> {
        let say = |text: &str| {
            Some(Instead {
                text: text.to_owned(),
                settings: None,
            })
        };
        if self.needs_server()
            && let Some(state) = self.not_ready()
        {
            return Some(state);
        }
        if !self.rows.is_empty() {
            return None;
        }
        let (is_loaded, empty) = match self.place.at() {
            At::New => (self.lists.count(List::New).is_some(), "No new notes."),
            At::All => (self.lists.notes().is_some(), "No notes with text yet."),
            At::Bin => (self.is_complete(), "The recycle bin is empty."),
            At::Folder(_) => (self.is_complete(), "This folder is empty."),
        };
        match (is_loaded, failed) {
            // The field of a new folder stands there.
            (true, _) if self.is_naming_folder() => None,
            (true, _) => say(empty),
            (false, false) => say(LOADING),
            (false, true) => None,
        }
    }

    pub(super) fn not_ready(&self) -> Option<Instead> {
        let Some(view) = &self.state else {
            return Some(Instead {
                text: "Looking at the library...".to_owned(),
                settings: None,
            });
        };
        if view.state == LibraryState::Ready {
            return None;
        }
        let text = view.text.as_deref().map(|text| one_line(text, ERROR));
        let text = text.filter(|text| !text.is_empty());
        let page = view.page.as_deref().or(view.state.settings_page());
        Some(Instead {
            text: text.unwrap_or_else(|| view.state.text().unwrap_or_default().to_owned()),
            settings: page.and_then(settings_page),
        })
    }
}

/// The page with the name that the core uses.
fn settings_page(name: &str) -> Option<SettingsPage> {
    match name {
        "server" => Some(SettingsPage::Server),
        "account" => Some(SettingsPage::Account),
        "setup" => Some(SettingsPage::Setup),
        _ => None,
    }
}
