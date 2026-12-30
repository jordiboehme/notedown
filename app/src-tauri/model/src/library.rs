//! The library window without its drawing: every click, key and message of the core comes in here,
//! and what to show and what to ask comes out.
//!
//! Each method that changes something returns the [`Command`]s that follow from it. Between two calls
//! everything fits together: no row of an account that is gone, no answer without its list.
//!
//! In a frame the window takes [`Library::take_jump`] first, then says [`Library::scrolled`], then
//! draws [`Library::rows_in_view`]. It sleeps until [`Library::next_change_ms`] and then calls
//! [`Library::tick`].

use std::collections::BTreeSet;
use std::sync::Arc;

use notedown_app_core::library::{
    Key, LibraryError, LibraryEvent, LibraryState, Listed, StateView,
};
use notedown_app_core::notes::NotesChanged;
use notedown_app_core::notify::LibraryAt;

use crate::actions::{Action, MenuItem, menu, of_row};
use crate::command::{Command, LinesAsk, ListAsk, NotesAsk, SeenAllAsk};
use crate::first_lines::FirstLines;
use crate::listings::{FolderRead, Listings};
use crate::notes_lists::{List, NotesLists, NotesRead};
use crate::paths::{is_in_tree, parent_of, parts, takes_files};
use crate::place::{At, Block, Change, Opening, Place};
use crate::rows::{BinRead, Form, Heights, Move, RowId, RowKind, RowView, Rows, Source};
use crate::seen::SeenTimer;
use crate::sort::{Column, ListKind, Sort, Sorts};
use crate::text::{ERROR, grouped, one_line};
use crate::time::LocalTime;
use crate::tree::{Tree, TreeRow};
use crate::{NameOrder, SettingsPage};

/// How long the arrow keys rest on a note before it opens. A held key opens nothing on its way.
pub const OPEN_AFTER_MS: u64 = 150;

const LOADING: &str = "Loading...";

/// What the window knows from before, and what to save when it closes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub at: At,
    /// The open folders of the tree.
    pub open: Vec<String>,
    /// The path of the open note.
    pub note: Option<String>,
    pub sorts: Sorts,
}

/// An event of the core, ready for the model. Make it with [`News::of`] on one worker that takes the
/// events in their order: it sorts the names of a folder, which is too slow for the thread that draws
/// and for the one that sends.
#[derive(Clone, Debug)]
pub enum News {
    State(StateView),
    Folder {
        folders_only: bool,
        read: FolderRead,
    },
    Relist {
        leave: bool,
    },
    /// The jobs, the drops and the news of the bin are not for this model.
    Other(LibraryEvent),
}

impl News {
    pub fn of(event: LibraryEvent, order: NameOrder<'_>) -> Self {
        match event {
            LibraryEvent::State(state) => Self::State(state),
            LibraryEvent::Relist { leave } => Self::Relist { leave },
            LibraryEvent::Folder {
                folder,
                folders_only,
                next,
                revision,
            } => {
                let listed = Listed {
                    folder,
                    next,
                    revision,
                };
                Self::Folder {
                    folders_only,
                    read: FolderRead::new(listed, order),
                }
            }
            other => Self::Other(other),
        }
    }
}

/// Where the focus must go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    List,
    Note,
}

/// A line in place of the rows or the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instead {
    pub text: String,
    /// The page that the button "Settings" opens.
    pub settings: Option<SettingsPage>,
}

/// An error above the rows, which stay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorLine {
    pub text: String,
    /// With the button "Try Again". The core tries a folder again by itself.
    pub again: bool,
}

/// The list without its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListView {
    pub title: String,
    /// Whether the button "Mark All as Seen" is on. `None` where there is none.
    pub mark_all: Option<bool>,
    pub error: Option<ErrorLine>,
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

/// The rows to draw, with the empty space around them.
#[derive(Clone, Copy, Debug)]
pub struct RowsInView<'a> {
    pub rows: &'a [RowView],
    pub above: f32,
    pub below: f32,
}

/// The note that opens when the arrow keys rest.
#[derive(Clone, Copy, Debug)]
struct Rest {
    due_ms: u64,
}

/// What must be made anew before the next frame.
#[derive(Clone, Copy, Debug, Default)]
struct Dirty {
    tree: bool,
    rows: bool,
}

const ALL: Dirty = Dirty {
    tree: true,
    rows: true,
};

/// Everything that the library window shows. It lives as long as the window: a new one starts from
/// [`Memory`], and answers for the old one do nothing.
#[derive(Clone, Debug)]
pub struct Library {
    state: Option<StateView>,
    listings: Listings,
    tree: Tree,
    place: Place,
    lists: NotesLists,
    bin: Option<Arc<BinRead>>,
    rows: Rows,
    lines: FirstLines,
    seen: SeenTimer,
    sorts: Sorts,
    /// A head was clicked since the list opened, so all its pages are loaded.
    sorted_here: bool,
    rest: Option<Rest>,
    focus: Option<Focus>,
    notice: Option<String>,
    visible: bool,
    dirty: Dirty,
}

impl Library {
    /// A window that opens. Its first commands read the notes; the folders wait for the state.
    pub fn new(memory: Memory) -> (Self, Vec<Command>) {
        let mut library = Self {
            state: None,
            listings: Listings::default(),
            tree: Tree::with_open(memory.open),
            place: Place::default(),
            lists: NotesLists::default(),
            bin: None,
            rows: Rows::default(),
            lines: FirstLines::default(),
            seen: SeenTimer::default(),
            sorts: memory.sorts,
            sorted_here: false,
            rest: None,
            focus: None,
            notice: None,
            visible: false,
            dirty: ALL,
        };
        match memory.at {
            At::Folder(path) if !is_in_tree(&path) => {}
            at => library.place.show(at),
        }
        library.lists.enter(*library.place.at() == At::New);
        if let Some(note) = memory.note.filter(|_| *library.place.at() != At::Bin) {
            library.place.pick(&note);
            library.start_note(&note, None);
        }
        let read = library.lists.read();
        let commands = library.settle(read);
        (library, commands)
    }

    /// What to save, so that the next window opens as this one was.
    pub fn memory(&self) -> Memory {
        Memory {
            at: self.place.at().clone(),
            open: self.tree.opened().map(str::to_owned).collect(),
            note: self.place.note().map(|note| note.path.clone()),
            sorts: self.sorts,
        }
    }

    // What the window shows.

    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn rows(&self) -> &Rows {
        &self.rows
    }

    pub fn sort(&self) -> Sort {
        self.sorts.get(self.kind())
    }

    /// The kind of the shown list, for its columns and its Sort menu.
    pub fn kind(&self) -> ListKind {
        match self.place.at() {
            At::New | At::All => ListKind::Notes,
            At::Bin => ListKind::Bin,
            At::Folder(_) => ListKind::Folder,
        }
    }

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

    pub fn list(&self) -> ListView {
        let title = match self.place.at() {
            At::New => "New notes".to_owned(),
            At::All => "All notes".to_owned(),
            At::Bin => "Recycle bin".to_owned(),
            At::Folder(path) => parts(path)
                .pop()
                .map_or_else(String::new, |part| part.label),
        };
        let error = self.error();
        let instead = self.instead(error.is_some());
        let more = self
            .list_key()
            .is_some_and(|key| self.listings.has_more(&key));
        ListView {
            title,
            mark_all: (*self.place.at() == At::New).then(|| self.lists.can_mark_all()),
            below: (more && instead.is_none() && error.is_none()).then_some("Loading more..."),
            error,
            instead,
        }
    }

    fn error(&self) -> Option<ErrorLine> {
        let (text, again) = match self.place.at() {
            At::New => (self.lists.error(List::New)?, true),
            At::All => (self.lists.error(List::All)?, true),
            // The bin tells its errors itself.
            At::Bin => return None,
            At::Folder(_) if !self.is_ready() => return None,
            At::Folder(path) => (self.listings.error(&Key::new(path, false))?, false),
        };
        Some(ErrorLine {
            text: text.to_owned(),
            again,
        })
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
            (true, _) => say(empty),
            (false, false) => say(LOADING),
            (false, true) => None,
        }
    }

    /// The rows for this frame in words.
    pub fn rows_in_view(&mut self, now_ms: u64, local: &dyn LocalTime) -> RowsInView<'_> {
        let visible = self.rows.visible();
        let lines = &self.lines;
        RowsInView {
            rows: self
                .rows
                .views(now_ms, local, &|path| lines.get(path).cloned()),
            above: visible.above,
            below: visible.below,
        }
    }

    /// Where the list must scroll to, once.
    pub fn take_jump(&mut self) -> Option<f32> {
        self.rows.take_jump()
    }

    /// The row of the tree that must come into view, once.
    pub fn take_tree_scroll(&mut self) -> Option<usize> {
        self.tree.take_scroll()
    }

    /// Where the focus must go, once.
    pub fn take_focus(&mut self) -> Option<Focus> {
        self.focus.take()
    }

    /// What went wrong. It stays until [`Library::dismiss_notice`].
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn dismiss_notice(&mut self) {
        self.notice = None;
    }

    // The core.

    fn is_ready(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|view| view.state == LibraryState::Ready)
    }

    /// Whether a call has a chance. While the server is silent it is how to find out.
    fn can_ask(&self) -> bool {
        let state = self.state.as_ref().map(|view| view.state);
        matches!(
            state,
            Some(LibraryState::Ready | LibraryState::Unreachable | LibraryState::NotImported)
        )
    }

    fn not_ready(&self) -> Option<Instead> {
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

    /// The state that was asked for once after the events were subscribed. An event that came before
    /// it is newer.
    pub fn first_state(&mut self, state: Option<StateView>) -> Vec<Command> {
        match state {
            Some(state) if self.state.is_none() => self.news(News::State(state)),
            _ => Vec::new(),
        }
    }

    /// An event of the library. With [`News::Relist`] the open note is read again by whoever reads
    /// it, and closed here when the account changed.
    pub fn news(&mut self, news: News) -> Vec<Command> {
        match news {
            News::State(state) => {
                let was_ready = self.is_ready();
                self.state = Some(state);
                if !was_ready && self.is_ready() {
                    self.listings.try_failed_again();
                }
                self.dirty = ALL;
                self.settle(None)
            }
            News::Folder { folders_only, read } => {
                if self.listings.changed(folders_only, read) {
                    self.folder_changed(folders_only);
                }
                self.settle(None)
            }
            News::Relist { leave } => self.relist(leave),
            News::Other(_) => Vec::new(),
        }
    }

    fn relist(&mut self, leave: bool) -> Vec<Command> {
        self.listings.relist();
        self.bin = None;
        if leave {
            self.lists.forget();
            self.lines.forget();
            self.place.show(self.place.at().clone());
            self.end_note();
            self.rest = None;
        } else {
            self.lines.all_changed();
        }
        self.dirty = ALL;
        let read = self.lists.read();
        self.settle(read)
    }

    /// The answer to [`Command::List`].
    pub fn listed(
        &mut self,
        ask: ListAsk,
        answer: Result<FolderRead, LibraryError>,
    ) -> Vec<Command> {
        let folders_only = ask.key.folders_only;
        if self.listings.listed(ask, answer) {
            self.folder_changed(folders_only);
        }
        self.settle(None)
    }

    fn folder_changed(&mut self, folders_only: bool) {
        if folders_only {
            self.dirty.tree = true;
        } else {
            self.dirty.rows = true;
        }
    }

    /// The notes changed: the event of `Notes`.
    pub fn notes_changed(&mut self, changed: &NotesChanged) -> Vec<Command> {
        self.lines.changed(&changed.paths);
        let read = self.lists.read();
        self.settle(read)
    }

    /// The answer to [`Command::ReadNotes`].
    pub fn notes_read(&mut self, ask: NotesAsk, answer: Result<NotesRead, String>) -> Vec<Command> {
        let (changed, next) = self.lists.answered(ask, answer);
        if changed {
            self.find_open_note();
            self.dirty.rows |= self.kind() == ListKind::Notes;
        }
        self.settle(next)
    }

    /// The answer to [`Command::SeenAll`].
    pub fn seen_all(&mut self, ask: SeenAllAsk, answer: Result<(), String>) -> Vec<Command> {
        if !self.lists.is_marking(&ask) {
            return Vec::new();
        }
        let next = self.lists.marked_all(ask, answer.is_ok());
        if let Err(reason) = answer {
            self.notice = Some(one_line(&reason, ERROR)).filter(|text| !text.is_empty());
        }
        self.dirty.rows |= self.kind() == ListKind::Notes;
        self.settle(next)
    }

    /// The answer to [`Command::FirstLines`].
    pub fn first_lines(&mut self, ask: LinesAsk, text: Option<&str>) -> Vec<Command> {
        if self.lines.answered(ask, text) {
            self.rows.words_changed();
        }
        self.settle(None)
    }

    /// What is loaded of the bin. `None` while nothing is.
    pub fn bin_changed(&mut self, bin: Option<BinRead>) -> Vec<Command> {
        self.bin = bin.map(Arc::new);
        self.dirty.rows |= *self.place.at() == At::Bin;
        self.settle(None)
    }

    /// A file or a folder was renamed, moved or deleted here.
    pub fn follow(&mut self, change: &Change) -> Vec<Command> {
        let (at, was_open) = (self.place.at().clone(), self.place.note().is_some());
        self.place.follow(change);
        self.tree.follow(&change.from, change.to.as_deref());
        if was_open && self.place.note().is_none() {
            self.note_closed();
        }
        if *self.place.at() != at {
            self.opened_place();
        }
        self.dirty = ALL;
        self.settle(None)
    }

    // The window and its clock.

    pub fn set_heights(&mut self, heights: Heights) {
        self.rows.set_heights(heights);
    }

    /// Where the list is scrolled to and how high its view is, in each frame. It costs nothing while
    /// both stay.
    pub fn scrolled(&mut self, top: f32, height: f32) -> Vec<Command> {
        if !self.rows.scrolled(top, height) {
            return Vec::new();
        }
        // A scroll near the end asks again after an error.
        let next = match self
            .list_key()
            .filter(|_| self.is_ready() && self.rows.near_end())
        {
            Some(key) => self.listings.next(&key),
            None => None,
        };
        self.settle(next)
    }

    /// The window can be seen or not. Hidden, nothing counts and nothing has to be drawn.
    pub fn visible(&mut self, visible: bool, now_ms: u64) -> Vec<Command> {
        self.visible = visible;
        self.seen.visible(visible, now_ms);
        Vec::new()
    }

    /// The window came to the front: what failed is tried again.
    pub fn window_focused(&mut self) -> Vec<Command> {
        if self.listings.try_failed_again() {
            self.dirty = ALL;
        }
        let failed = [List::New, List::All]
            .iter()
            .any(|list| self.lists.error(*list).is_some());
        let read = if failed { self.lists.read() } else { None };
        self.settle(read)
    }

    /// When the window must be drawn again and [`Library::tick`] called, if nothing else happens.
    pub fn next_change_ms(&self) -> Option<u64> {
        if !self.visible {
            return None;
        }
        let rest = self.rest.map(|rest| rest.due_ms);
        let times = [rest, self.seen.due_ms(), self.rows.next_change_ms()];
        times.into_iter().flatten().min()
    }

    pub fn tick(&mut self, now_ms: u64) -> Vec<Command> {
        let mut commands = Vec::new();
        if let Some(key) = self.seen.tick(now_ms) {
            self.lists.mark_seen(&key);
            commands.push(Command::Seen { key });
        }
        // Too far away when the clock was set back.
        let waits = now_ms.saturating_add(1)..=now_ms.saturating_add(OPEN_AFTER_MS);
        if self
            .rest
            .take_if(|rest| !waits.contains(&rest.due_ms))
            .is_some()
        {
            self.open_picked();
            commands.extend(self.settle(None));
        }
        commands
    }

    /// The time zone or the region of the Mac changed, or its clock was set.
    pub fn words_changed(&mut self) {
        self.rows.words_changed();
    }

    /// The text of this opening of a note is on the screen, for the first time or because it
    /// changed. A note without a key is not in the store yet and does not count as seen.
    pub fn note_text_shown(&mut self, opening: Opening, key: &str, now_ms: u64) -> Vec<Command> {
        if let Some(note) = self.place.note_mut().filter(|note| note.opening == opening) {
            note.key = Some(key.to_owned());
            self.seen.text_shown(key, now_ms);
        }
        Vec::new()
    }

    // The sidebar and the path.

    /// A click in the sidebar. The note stays open, but the bin needs the whole width.
    pub fn show(&mut self, at: At) -> Vec<Command> {
        self.place.show(at);
        self.opened_place();
        self.settle(None)
    }

    fn opened_place(&mut self) {
        match self.place.at() {
            At::Bin => self.end_note(),
            At::Folder(path) => {
                self.tree.open_above(path);
                self.listings.try_again(&Key::new(path, false));
            }
            At::New | At::All => {}
        }
        self.lists.enter(*self.place.at() == At::New);
        self.sorted_here = false;
        self.rest = None;
        self.rows.open();
        self.dirty = ALL;
    }

    /// Opens or closes a folder of the tree.
    pub fn toggle(&mut self, path: &str) -> Vec<Command> {
        self.tree.toggle(path);
        self.dirty.tree = true;
        self.settle(None)
    }

    /// A click on a folder of the path. In the folder of the open note its row is picked.
    pub fn open_part(&mut self, path: &str) -> Vec<Command> {
        self.place.show(At::Folder(path.to_owned()));
        self.opened_place();
        self.tree.show_once(path);
        let note = self.place.note().map(|note| note.path.clone());
        if let Some(note) = note.filter(|note| parent_of(note) == Some(path)) {
            self.place.pick(&note);
        }
        self.settle(None)
    }

    /// Another part of the app opens the window. Without a place it stays as it is. A note shows
    /// beside the list it is in, else beside New.
    pub fn open_at(&mut self, at: Option<LibraryAt>) -> Vec<Command> {
        let path = match at {
            None => return Vec::new(),
            Some(LibraryAt::New) => return self.show(At::New),
            Some(LibraryAt::All) => return self.show(At::All),
            Some(LibraryAt::Bin) => return self.show(At::Bin),
            Some(LibraryAt::Note { path }) => path,
        };
        if path.is_empty() {
            return Vec::new();
        }
        let is_here = self.shows_rows() && self.rows.index_of_path(&path).is_some();
        let stays = is_here && *self.place.at() != At::Bin;
        if !stays && *self.place.at() != At::New {
            self.place.show(At::New);
            self.opened_place();
        }
        self.rest = None;
        self.place.end_name();
        self.place.pick(&path);
        self.rows.pick(None, false);
        self.start_note(&path, None);
        self.settle(None)
    }

    // The list.

    /// One click picks a row and opens a note.
    pub fn click(&mut self, id: &RowId) -> Vec<Command> {
        let Some(row) = self.pick(id) else {
            return Vec::new();
        };
        if self.rows.kind(row) == Some(RowKind::Note) {
            self.open_picked();
        }
        self.settle(None)
    }

    /// The second click of two: a folder opens.
    pub fn double_click(&mut self, id: &RowId) -> Vec<Command> {
        let Some(row) = self.pick(id) else {
            return Vec::new();
        };
        match (self.rows.kind(row), self.rows.path(row)) {
            (Some(RowKind::Folder), Some(path)) if self.kind() == ListKind::Folder => {
                self.show(At::Folder(path.to_owned()))
            }
            _ => self.settle(None),
        }
    }

    /// A right click picks the row for the menu and opens nothing.
    pub fn right_click(&mut self, id: &RowId) -> Vec<Command> {
        self.pick(id);
        self.settle(None)
    }

    /// A key that moves the picked row. Beside a note the note under it opens after a rest.
    pub fn key(&mut self, by: Move, now_ms: u64) -> Vec<Command> {
        let Some(row) = self.rows.step(by).filter(|_| self.shows_rows()) else {
            return Vec::new();
        };
        self.pick_row(row);
        if self.rows.form() == Form::Cards && self.picked_note_to_open().is_some() {
            self.rest = Some(Rest {
                due_ms: now_ms.saturating_add(OPEN_AFTER_MS),
            });
        }
        self.settle(None)
    }

    /// Return: opens a folder or a note, and beside a note goes on into its text.
    pub fn enter(&mut self) -> Vec<Command> {
        let Some(row) = self.rows.picked().filter(|_| self.shows_rows()) else {
            return Vec::new();
        };
        if self.kind() == ListKind::Bin {
            return Vec::new();
        }
        match self.rows.kind(row) {
            Some(RowKind::Folder) => {
                let path = self.rows.path(row).unwrap_or_default().to_owned();
                self.show(At::Folder(path))
            }
            Some(RowKind::Note) => {
                if self.rows.form() == Form::Cards {
                    self.focus = Some(Focus::Note);
                }
                self.open_picked();
                self.settle(None)
            }
            _ => Vec::new(),
        }
    }

    fn pick(&mut self, id: &RowId) -> Option<usize> {
        let row = self.rows.index_of(id).filter(|_| self.shows_rows())?;
        self.pick_row(row);
        Some(row)
    }

    fn pick_row(&mut self, row: usize) {
        self.rest = None;
        self.rows.pick(Some(row), true);
        if let Some(path) = self.rows.path(row) {
            self.place.pick(path);
        }
    }

    /// The path of the picked note, unless it is the open one.
    fn picked_note_to_open(&self) -> Option<String> {
        let row = self
            .rows
            .picked()
            .filter(|_| self.kind() != ListKind::Bin)?;
        let path = self
            .rows
            .path(row)
            .filter(|_| self.rows.kind(row) == Some(RowKind::Note))?;
        let open = self.place.note().map(|note| note.path.as_str());
        (open != Some(path)).then(|| path.to_owned())
    }

    fn open_picked(&mut self) {
        self.rest = None;
        if let Some(path) = self.picked_note_to_open() {
            self.start_note(&path, None);
        }
    }

    // The open note.

    /// Opens a note anew, a hit of a search at its block.
    pub fn open_note(&mut self, path: &str, block: Option<Block>) -> Vec<Command> {
        self.rest = None;
        self.start_note(path, block);
        self.settle(None)
    }

    fn start_note(&mut self, path: &str, block: Option<Block>) {
        self.seen.stop();
        self.place.open_note(path, block);
        self.find_open_note();
    }

    /// The close button, or Escape. The list keeps its picked row and gets the focus.
    pub fn close_note(&mut self) -> Vec<Command> {
        self.end_note();
        self.rest = None;
        self.settle(None)
    }

    fn end_note(&mut self) {
        if self.place.note().is_some() {
            self.place.close_note();
            self.note_closed();
        }
    }

    fn note_closed(&mut self) {
        self.seen.stop();
        self.focus = Some(Focus::List);
    }

    /// Learns the key of the open note from the lists, and its new path when it has another one.
    /// A note that is gone stays open: its view says so.
    fn find_open_note(&mut self) {
        let (Some(note), Some(read)) = (self.place.note_mut(), self.lists.notes()) else {
            return;
        };
        let mut all = read.notes().iter().map(|row| row.summary());
        match &note.key {
            None => {
                note.key = all
                    .find(|one| one.path == note.path)
                    .map(|one| one.key.clone());
            }
            Some(key) => {
                if let Some(one) = all.find(|one| one.key == *key) {
                    note.path.clone_from(&one.path);
                }
            }
        }
    }

    // Names, sorting, seen.

    /// Types a new name for the picked row.
    pub fn begin_rename(&mut self) -> Vec<Command> {
        if self.can().contains(&Action::Rename)
            && let Some(path) = self.place.picked().map(str::to_owned)
        {
            self.place.begin_rename(&path);
        }
        Vec::new()
    }

    /// Types the name of a new folder in the shown one.
    pub fn begin_new_folder(&mut self) -> Vec<Command> {
        if self.can().contains(&Action::NewFolder) {
            self.place.begin_new_folder();
        }
        Vec::new()
    }

    /// The name is done or dropped.
    pub fn end_name(&mut self) {
        self.place.end_name();
    }

    /// A click on the head of a column.
    pub fn sort_by(&mut self, column: Column) -> Vec<Command> {
        self.set_sort(self.sort().click(column))
    }

    /// A choice in the Sort menu.
    pub fn set_sort(&mut self, sort: Sort) -> Vec<Command> {
        let kind = self.kind();
        if !kind.columns().contains(&sort.by) {
            return Vec::new();
        }
        self.sorts.set(kind, sort);
        self.sorted_here = true;
        if let Some(key) = self.list_key() {
            self.listings.try_again(&key);
        }
        self.rows.set(self.source(), sort);
        self.rows.pick(self.rows.picked(), true);
        self.settle(None)
    }

    /// The button "Mark All as Seen" and its menu.
    pub fn mark_all_seen(&mut self) -> Vec<Command> {
        let ask = self.lists.mark_all();
        self.dirty.rows |= self.kind() == ListKind::Notes;
        self.settle(ask)
    }

    /// The button "Try Again" beside an error.
    pub fn try_again(&mut self) -> Vec<Command> {
        let read = match self.list_key() {
            Some(key) => {
                self.listings.try_again(&key);
                None
            }
            None => self.lists.try_again(),
        };
        self.dirty.rows = true;
        self.settle(read)
    }

    // Buttons and menus.

    /// The actions whose buttons are on. New Folder and Add Files are for the shown folder, the rest
    /// for the picked row. A note of the lists has no entry here: look it up by its path when the
    /// action runs.
    pub fn can(&self) -> Vec<Action> {
        let mut can = Vec::new();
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
        if ready && is_writable {
            can.extend([Action::Rename, Action::Delete]);
        }
        if ready && kind != Some(RowKind::Folder) {
            can.push(Action::Download);
        }
        can
    }

    /// The menu of the picked row. A right click picks it first.
    pub fn row_menu(&self) -> Vec<MenuItem> {
        let Some(row) = self.rows.picked().filter(|_| self.shows_rows()) else {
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
            Action::SaveMarkdown => self.has_text(path),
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
            At::Folder(_) => {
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

    // How it all fits together.

    fn needs_server(&self) -> bool {
        matches!(self.kind(), ListKind::Folder | ListKind::Bin)
    }

    /// Whether the rows are on the screen, and not a text in their place.
    fn shows_rows(&self) -> bool {
        !self.needs_server() || self.is_ready()
    }

    fn list_key(&self) -> Option<Key> {
        match self.place.at() {
            At::Folder(path) => Some(Key::new(path, false)),
            _ => None,
        }
    }

    /// Whether all rows of the shown list are there.
    fn is_complete(&self) -> bool {
        match self.place.at() {
            // A read that runs can bring more.
            At::New | At::All => self.lists.notes().is_some() && !self.lists.is_reading(),
            At::Bin => self.bin.as_ref().is_some_and(|bin| bin.is_complete()),
            At::Folder(path) => {
                let read = self.listings.folder(&Key::new(path, false));
                read.is_some_and(|read| read.folder().complete)
            }
        }
    }

    /// Brings everything in line after a change, and collects what the core must do. `first` comes
    /// after the word about the shown folders, because the core drops what it does not follow.
    fn settle(&mut self, first: Option<Command>) -> Vec<Command> {
        let list = self.list_key();
        let mut commands = Vec::new();
        if self.dirty.tree {
            let selected = match self.place.at() {
                At::Folder(path) => Some(path.as_str()),
                _ => None,
            };
            // First, because it closes folders that are gone.
            self.tree.build(&self.listings, selected);
            let mut keys: BTreeSet<Key> = self
                .tree
                .opened()
                .map(|path| Key::new(path, true))
                .collect();
            keys.extend(list.clone());
            commands.extend(self.listings.show(keys, *self.place.at() == At::Bin));
        }
        commands.extend(first);
        let form = match self.place.note() {
            Some(_) if self.kind() != ListKind::Bin => Form::Cards,
            _ => Form::Table,
        };
        self.rows.set_form(form);
        if self.dirty.rows {
            self.rows.set(self.source(), self.sort());
        }
        self.find_picked();
        self.dirty = Dirty::default();
        if self.can_ask() {
            for key in self.tree.missing() {
                commands.extend(self.listings.list(key));
            }
            for key in self.tree.more() {
                commands.extend(self.listings.next(key));
            }
            if let Some(key) = list {
                commands.extend(self.ask_for_list(&key));
            }
        }
        commands.extend(self.lines.want(self.rows.cards_in_view()));
        commands
    }

    fn ask_for_list(&mut self, key: &Key) -> Option<Command> {
        if self.listings.is_missing(key) {
            return self.listings.list(key);
        }
        // After an error the next page waits for a scroll.
        if self.listings.error(key).is_some() {
            return None;
        }
        let all = self.sorted_here || self.sort() != self.kind().first_sort();
        if all || self.rows.near_end() {
            self.listings.next(key)
        } else {
            None
        }
    }

    fn source(&self) -> Source {
        let list = match self.place.at() {
            At::New => List::New,
            At::All => List::All,
            At::Bin => return self.bin.clone().map_or(Source::Nothing, Source::Bin),
            At::Folder(path) => {
                let read = self.listings.folder(&Key::new(path, false));
                return read.cloned().map_or(Source::Nothing, Source::Folder);
            }
        };
        let Some(read) = self.lists.notes() else {
            return Source::Nothing;
        };
        let with_new = |index: u32| {
            let note = read.notes().get(index as usize);
            (index, note.is_some_and(|note| self.lists.is_new(note)))
        };
        Source::Notes {
            read: read.clone(),
            which: self.lists.rows(list).into_iter().map(with_new).collect(),
        }
    }

    /// The picked row and the picked path are the same thing. The row wins, because it follows a
    /// rename. A path without a row waits until the list is complete.
    fn find_picked(&mut self) {
        if let Some(row) = self.rows.picked() {
            let path = self.rows.path(row).map(str::to_owned);
            self.place.picked_is_at(path.as_deref());
            return;
        }
        let Some(path) = self.place.picked() else {
            return;
        };
        match self.rows.index_of_path(path) {
            Some(row) => self.rows.pick(Some(row), true),
            None if self.is_complete() => self.place.picked_is_at(None),
            None => {}
        }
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
