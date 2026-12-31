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

use notedown_app_core::library::{Key, LibraryError, LibraryState, StateView};
use notedown_app_core::notify::LibraryAt;

use crate::bin::BinNow;
use crate::command::{Binding, Command, FindAsk, Run, TextAsk};
use crate::first_lines::FirstLines;
use crate::info::Info;
use crate::listings::Listings;
use crate::note::Note;
use crate::notes_lists::{List, NotesLists};
use crate::paths::{is_in_tree, parent_of};
use crate::place::{At, Block, Opening, Place};
use crate::rows::{Form, Heights, Move, RowId, RowKind, RowView, Rows, Source};
use crate::search::{NamesRead, Scope, Search, SearchView, Shown, TextRead, Where};
use crate::seen::SeenTimer;
use crate::sort::{Column, ListKind, Sort, Sorts};
use crate::text::{Handwriting, silent};
use crate::time::LocalTime;
use crate::tree::Tree;

/// How long the arrow keys rest on a note before it opens. A held key opens nothing on its way.
pub const OPEN_AFTER_MS: u64 = 150;

mod info;
mod menus;
mod naming;
mod news;
mod open_note;
mod view;

use naming::Naming;
pub use naming::{NameAt, Named};
pub use news::News;
pub use view::{Instead, ListView, Sidebar, SidebarRow};

/// What the window knows from before, and what to save when it closes.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Memory {
    /// Whose library it was. For another one only the sorts count: paths are names of the user.
    pub account: Option<String>,
    pub at: At,
    /// The open folders of the tree.
    pub open: Vec<String>,
    /// The path of the open note.
    pub note: Option<String>,
    pub sorts: Sorts,
}

silent!(Memory);

/// Where the focus must go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    List,
    Note,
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
    found: bool,
}

const ALL: Dirty = Dirty {
    tree: true,
    rows: true,
    found: true,
};

/// The text for the card of the note at `path`, as [`FirstLines::known`] gives it. A note that is
/// not in the store yet has none.
fn text_of(lines: &FirstLines, lists: &NotesLists, path: &str) -> Option<Option<Handwriting>> {
    match lists.stored_path(path) {
        Some(stored) => lines.known(stored),
        None => Some(None),
    }
}

/// Everything that the library window shows. It lives as long as the window: a new one starts from
/// [`Memory`], and answers for the old one do nothing.
#[derive(Clone, Debug)]
pub struct Library {
    account: Option<String>,
    /// The number of the binding of the core, and the first one of this account.
    generation: u64,
    since: u64,
    binding: Binding,
    state: Option<StateView>,
    listings: Listings,
    tree: Tree,
    place: Place,
    lists: NotesLists,
    bin: BinNow,
    /// The bin must be listed again.
    bin_again: bool,
    /// The path of a folder that was made here and has no row yet.
    made: Option<String>,
    /// The row that was picked when the name of the last new folder was typed. The folder is picked
    /// only while that is still so. The outer `None` after the user went on.
    made_beside: Option<Option<RowId>>,
    /// The name that is typed.
    naming: Option<Naming>,
    /// Names that were typed, until `Work::tell` takes them.
    named: Vec<Named>,
    /// The shown list. While a search is on it waits behind the results, as it was.
    rows: Rows,
    search: Search,
    /// The results of the search.
    found: Rows,
    lines: FirstLines,
    /// The open panel with the facts about something.
    info: Option<Info>,
    /// The open note as it is read. It follows [`Place::note`].
    note: Option<Note>,
    seen: SeenTimer,
    /// The window shows neither a text nor a page of the note, so nothing counts.
    note_is_hidden: bool,
    /// The dialog of a save is open.
    is_saving: bool,
    /// The dialog for the place of a PDF is open.
    asks_pdf: bool,
    /// The paths of the notes that are saved as a PDF.
    pdfs: Vec<String>,
    sorts: Sorts,
    /// All pages of the list are loaded: a head was clicked since it opened, or a file is looked for.
    loads_all: bool,
    rest: Option<Rest>,
    focus: Option<Focus>,
    notice: Option<String>,
    visible: bool,
    /// How often another account came.
    accounts_left: u64,
    dirty: Dirty,
}

impl Library {
    /// A window that opens. Its first commands read the notes; the folders wait for the state.
    /// `account` says whose library it is: `notedown_app_core::token::token_key` of the config. It is
    /// the same text only for the same server and login, and nothing shows it. A window that opens
    /// behind others is not `visible`.
    pub fn new(memory: Memory, account: Option<&str>, visible: bool) -> (Self, Vec<Command>) {
        let memory = if account.is_some() && memory.account.as_deref() == account {
            memory
        } else {
            Memory {
                sorts: memory.sorts,
                ..Memory::default()
            }
        };
        let mut library = Self {
            account: account.map(str::to_owned),
            generation: 0,
            since: 0,
            binding: Binding(Run::next()),
            state: None,
            listings: Listings::default(),
            tree: Tree::with_open(memory.open),
            place: Place::default(),
            lists: NotesLists::default(),
            bin: BinNow::default(),
            bin_again: false,
            made: None,
            made_beside: None,
            naming: None,
            named: Vec::new(),
            rows: Rows::default(),
            search: Search::default(),
            found: Rows::default(),
            lines: FirstLines::default(),
            info: None,
            note: None,
            seen: SeenTimer::default(),
            note_is_hidden: false,
            is_saving: false,
            asks_pdf: false,
            pdfs: Vec::new(),
            sorts: memory.sorts,
            loads_all: false,
            rest: None,
            focus: None,
            notice: None,
            visible,
            accounts_left: 0,
            dirty: ALL,
        };
        // Nothing counts yet, so the time does not matter.
        library.seen.visible(visible, 0);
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

    /// The window closes: what to save, and what is still to do for the notes that were seen. Run
    /// these commands, although no answer finds the window any more.
    pub fn close(mut self) -> (Memory, Vec<Command>) {
        let mut commands = self.lists.take_marks();
        commands.extend(self.close_read());
        (self.memory(), commands)
    }

    /// What to save, so that the next window opens as this one was. A place of another account is
    /// not in it.
    pub fn memory(&self) -> Memory {
        let at = if self.place.is_of_other_account() {
            At::New
        } else {
            self.place.at().clone()
        };
        Memory {
            account: self.account.clone(),
            at,
            open: self.tree.opened().map(str::to_owned).collect(),
            note: self.place.note().map(|note| note.path.clone()),
            sorts: self.sorts,
        }
    }

    /// The path under which the store has the text of the note that is at `path`. It is another one
    /// after a rename or a move here, until the pipeline wrote it. `None` when the store has another
    /// note there, which was renamed, moved or deleted here: this one is not in the store yet.
    pub fn stored_path<'a>(&'a self, path: &'a str) -> Option<&'a str> {
        self.lists.stored_path(path)
    }

    /// For [`Library::bin_changed`].
    pub fn binding(&self) -> Binding {
        self.binding
    }

    /// How often the account changed since the window opened. When this is another number, the window
    /// has to forget all that it keeps itself: it belongs to somebody else.
    pub fn accounts_left(&self) -> u64 {
        self.accounts_left
    }

    // What the window shows.

    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// The rows on the screen: the list, or the results of a search.
    pub fn rows(&self) -> &Rows {
        if self.search.is_on() {
            &self.found
        } else {
            &self.rows
        }
    }

    fn rows_mut(&mut self) -> &mut Rows {
        if self.search.is_on() {
            &mut self.found
        } else {
            &mut self.rows
        }
    }

    pub fn search(&self) -> SearchView<'_> {
        self.search.view(Where::of(&self.place))
    }

    /// Whether the results of a search stand in the place of the list.
    pub fn is_searching(&self) -> bool {
        self.search.is_on()
    }

    pub fn sort(&self) -> Sort {
        self.sorts.get(self.kind())
    }

    /// The kind of the list, for its columns and its Sort menu. The results of a search have neither.
    pub fn kind(&self) -> ListKind {
        match self.place.at() {
            At::New | At::All => ListKind::Notes,
            At::Bin => ListKind::Bin,
            At::Folder(_) => ListKind::Folder,
        }
    }

    /// The rows for this frame in words.
    pub fn rows_in_view(&mut self, now_ms: u64, local: &dyn LocalTime) -> &[RowView] {
        let rows = if self.search.is_on() {
            &mut self.found
        } else {
            &mut self.rows
        };
        let text = |path: &str| text_of(&self.lines, &self.lists, path);
        rows.views(now_ms, local, &text)
    }

    /// The picked row in words, with its index, when it is not in
    /// [`Library::rows_in_view`]. VoiceOver names it also then.
    pub fn picked_out_of_view(
        &self,
        now_ms: u64,
        local: &dyn LocalTime,
    ) -> Option<(usize, RowView)> {
        let text = |path: &str| text_of(&self.lines, &self.lists, path);
        self.rows().picked_out_of_view(now_ms, local, &text)
    }

    /// Where the list must scroll to, once.
    pub fn take_jump(&mut self) -> Option<f32> {
        self.rows_mut().take_jump()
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

    /// Something went wrong elsewhere that the user has to know.
    pub fn say(&mut self, why: String) {
        self.notice = Some(why);
    }

    // The bin. It lives longer than the window, see `Work::tell`.

    pub(crate) fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    /// The number of the binding that it shows. A higher one is a newer binding.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn shows_bin(&self) -> bool {
        *self.place.at() == At::Bin && self.is_ready()
    }

    /// Whether "Try Again" was pressed.
    pub(crate) fn take_bin_again(&mut self) -> bool {
        std::mem::take(&mut self.bin_again)
    }

    pub(crate) fn wants_more_of_bin(&self) -> bool {
        self.loads_all || self.sort() != self.kind().first_sort() || self.rows.near_end()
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

    // The window and its clock.

    pub fn set_heights(&mut self, heights: Heights) {
        self.rows.set_heights(heights);
        self.found.set_heights(heights);
    }

    /// Where the list is scrolled to and how high its view is, in each frame. It costs nothing while
    /// both stay.
    pub fn scrolled(&mut self, top: f32, height: f32) -> Vec<Command> {
        if !self.rows_mut().scrolled(top, height) || self.search.is_on() {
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
        self.seen.visible(visible && !self.note_is_hidden, now_ms);
        let refresh = visible.then(|| self.window_is_back());
        refresh.flatten().into_iter().collect()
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
        let mut commands = self.search_again(false, read);
        commands.extend(self.window_is_back());
        commands
    }

    /// When the window must be drawn again and [`Library::tick`] called, if nothing else happens.
    pub fn next_change_ms(&self) -> Option<u64> {
        if !self.visible {
            return None;
        }
        let rest = self.rest.map(|rest| rest.due_ms);
        let times = [
            rest,
            self.seen.due_ms(),
            self.search.due_ms(),
            self.rows().next_change_ms(),
            self.note
                .as_ref()
                .and_then(|note| note.images().next_change_ms()),
        ];
        times.into_iter().flatten().min()
    }

    pub fn tick(&mut self, now_ms: u64) -> Vec<Command> {
        let mut commands = Vec::new();
        if let Some(key) = self.seen.tick(now_ms) {
            commands.extend(self.lists.mark_seen(key));
        }
        if self.search.due_ms().is_some() {
            let shown = Shown::new(&self.place, &self.lists);
            commands.extend(self.search.tick(now_ms, &shown));
            // It runs now, and that changes the lines between the rows.
            if self.search.due_ms().is_none() {
                self.dirty.found = true;
                commands.extend(self.settle(None));
            }
        }
        // Too far away when the clock was set back.
        let waits = now_ms.saturating_add(1)..=now_ms.saturating_add(OPEN_AFTER_MS);
        if self
            .rest
            .take_if(|rest| !waits.contains(&rest.due_ms))
            .is_some()
        {
            self.open_picked(false);
            commands.extend(self.settle(None));
        }
        // Rows that are not drawn now would ask for the next frame again and again.
        if self
            .rows()
            .next_change_ms()
            .is_some_and(|due| due <= now_ms)
        {
            self.rows_mut().words_changed();
        }
        commands
    }

    /// The time zone or the region of the Mac changed, or its clock was set.
    pub fn words_changed(&mut self) {
        self.rows.words_changed();
    }

    /// The text of this opening of a note is on the screen. Say it in each frame: `revision` is a
    /// number that is another one when the text is, and the same one changes nothing. A note without
    /// a key is not in the store yet and does not count as seen.
    pub fn note_text_shown(
        &mut self,
        opening: Opening,
        key: &str,
        revision: u64,
        now_ms: u64,
    ) -> Vec<Command> {
        let Some(note) = self.place.note_mut().filter(|note| note.opening == opening) else {
            return Vec::new();
        };
        self.seen.text_shown(key, revision, now_ms);
        if note.key.as_deref() == Some(key) {
            return Vec::new();
        }
        note.key = Some(key.to_owned());
        // The lists had another key at this path or none. Before the first read a path that is not
        // from the server is one of older lists, and the read knows more.
        let read = if note.from_folder || self.lists.notes().is_some() {
            self.lists.found(key, &note.path)
        } else {
            None
        };
        self.dirty.rows |= self.kind() == ListKind::Notes;
        self.settle(read)
    }

    /// The reader says that the note of this opening is not on the server. When its path is from a
    /// rename or a move here, the row and the note go back to what the lists give. The note can have
    /// another path after the next read, and then the reader looks again.
    pub fn note_is_gone(&mut self, opening: Opening) -> Vec<Command> {
        let note = self.place.note().filter(|note| note.opening == opening);
        match note.and_then(|note| self.lists.gone(&note.path)) {
            Some(read) => self.settle(Some(read)),
            None => Vec::new(),
        }
    }

    // The sidebar and the path.

    /// A click in the sidebar. It ends a search. The note stays open, but the bin needs the whole
    /// width.
    pub fn show(&mut self, at: At) -> Vec<Command> {
        self.leave_name();
        let ended = self.leave_search();
        self.place.show(at);
        self.opened_place();
        self.settle_after(ended)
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
        self.loads_all = false;
        self.made = None;
        self.made_beside = None;
        self.rest = None;
        self.rows.open();
        self.dirty = ALL;
    }

    /// Opens or closes a folder of the tree.
    pub fn toggle(&mut self, path: &str) -> Vec<Command> {
        self.leave_name_below(path);
        self.tree.toggle(path);
        self.dirty.tree = true;
        self.settle(None)
    }

    /// A click on a folder of the path. In the folder of the open note its row is picked.
    pub fn open_part(&mut self, path: &str) -> Vec<Command> {
        self.leave_name();
        let ended = self.leave_search();
        self.place.show(At::Folder(path.to_owned()));
        self.opened_place();
        self.tree.show_once(path);
        let note = self.place.note().map(|note| note.path.clone());
        if let Some(note) = note.filter(|note| parent_of(note) == Some(path)) {
            self.place.pick(&note);
        }
        self.settle_after(ended)
    }

    /// Ends a search, shows the folder that a file is in and picks the file there.
    pub fn show_in_folder(&mut self, path: &str) -> Vec<Command> {
        let Some(folder) = parent_of(path) else {
            return Vec::new();
        };
        self.leave_name();
        let ended = self.leave_search();
        self.place.show(At::Folder(folder.to_owned()));
        self.opened_place();
        self.tree.show_once(folder);
        self.place.pick(path);
        // It can be on any of them.
        self.loads_all = true;
        self.settle_after(ended)
    }

    /// Another part of the app opens the window. Without a place it stays as it is. A note shows
    /// beside the list it is in, else beside New. Its path is the one of the store.
    pub fn open_at(&mut self, at: Option<LibraryAt>) -> Vec<Command> {
        let path = match at {
            None => return Vec::new(),
            Some(LibraryAt::New) => return self.show(At::New),
            Some(LibraryAt::All) => return self.show(At::All),
            Some(LibraryAt::Bin) => return self.show(At::Bin),
            Some(LibraryAt::Note { path }) => self.lists.shown_path(&path).to_owned(),
        };
        if path.is_empty() {
            return Vec::new();
        }
        self.leave_name();
        let ended = self.leave_search();
        let is_here = self.shows_rows() && self.rows.index_of_path(&path).is_some();
        let stays = is_here && *self.place.at() != At::Bin;
        if !stays && *self.place.at() != At::New {
            self.place.show(At::New);
            self.opened_place();
        }
        self.rest = None;
        self.place.pick(&path);
        self.rows.pick(None, false);
        self.start_note(&path, None);
        self.settle_after(ended)
    }

    // The list.

    /// One click picks a row and opens a note.
    pub fn click(&mut self, id: &RowId) -> Vec<Command> {
        let Some(row) = self.pick(id) else {
            return Vec::new();
        };
        if self.rows().kind(row) == Some(RowKind::Note) {
            // A click on the same place in the text goes there again.
            let block = self.rows().block(row).cloned();
            self.open_picked(block.is_some());
        }
        self.settle(None)
    }

    /// The second click of two: a folder opens. A file that a search found shows in its folder.
    pub fn double_click(&mut self, id: &RowId) -> Vec<Command> {
        let Some(row) = self.pick(id) else {
            return Vec::new();
        };
        if self.search.is_on() {
            let is_file = self.found.kind(row) == Some(RowKind::File);
            let path = self.found.path(row).filter(|_| is_file);
            return match path.map(str::to_owned) {
                Some(path) => self.show_in_folder(&path),
                None => self.settle(None),
            };
        }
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
        let Some(row) = self.rows().step(by).filter(|_| self.shows_rows()) else {
            return Vec::new();
        };
        self.pick_row(row);
        if self.rows().form() == Form::Cards && self.picked_note_to_open(false).is_some() {
            self.rest = Some(Rest {
                due_ms: now_ms.saturating_add(OPEN_AFTER_MS),
            });
        }
        self.settle(None)
    }

    /// Return: opens a folder or a note, and beside a note goes on into its text. A file that a search
    /// found shows in its folder.
    pub fn enter(&mut self) -> Vec<Command> {
        let Some(row) = self.rows().picked().filter(|_| self.shows_rows()) else {
            return Vec::new();
        };
        if self.is_bin() {
            return Vec::new();
        }
        let path = self.rows().path(row).unwrap_or_default().to_owned();
        match self.rows().kind(row) {
            Some(RowKind::Folder) => self.show(At::Folder(path)),
            Some(RowKind::File) if self.search.is_on() => self.show_in_folder(&path),
            Some(RowKind::Note) => {
                if self.rows().form() == Form::Cards {
                    self.focus = Some(Focus::Note);
                }
                self.open_picked(false);
                self.settle(None)
            }
            _ => Vec::new(),
        }
    }

    fn pick(&mut self, id: &RowId) -> Option<usize> {
        let row = self.rows().index_of(id).filter(|_| self.shows_rows())?;
        self.pick_row(row);
        Some(row)
    }

    fn pick_row(&mut self, row: usize) {
        if !self.is_named_in(row) {
            self.leave_name();
        }
        self.rest = None;
        self.made = None;
        self.rows_mut().pick(Some(row), true);
        // The list behind the results keeps its own.
        if self.search.is_on() {
            return;
        }
        self.place_picks(row);
    }

    fn place_picks(&mut self, row: usize) {
        let id = self.rows.entry(row).map(|entry| entry.id);
        if let Some(path) = self.rows.path(row) {
            self.place.pick_row(path, id);
        }
    }

    /// The picked note and its place in the text, unless it is open there already. With `again` that
    /// does not count.
    fn picked_note_to_open(&self, again: bool) -> Option<(String, Option<Block>)> {
        let rows = self.rows();
        let row = rows.picked().filter(|_| !self.is_bin())?;
        let path = rows
            .path(row)
            .filter(|_| rows.kind(row) == Some(RowKind::Note))?;
        let block = rows.block(row);
        let is_open = self.place.note().is_some_and(|note| {
            note.path == path && (block.is_none() || note.block.as_ref() == block)
        });
        (again || !is_open).then(|| (path.to_owned(), block.cloned()))
    }

    fn open_picked(&mut self, again: bool) {
        self.rest = None;
        if let Some((path, block)) = self.picked_note_to_open(again) {
            let rows = self.rows();
            let is_from_server = rows.picked().is_some_and(|row| rows.is_from_server(row));
            self.start_note(&path, block);
            if let Some(note) = self.place.note_mut() {
                note.from_folder = is_from_server;
            }
        }
    }

    // The search.

    /// What stands in the search field now.
    pub fn search_for(&mut self, text: &str) -> Vec<Command> {
        self.ask_search(|search, shown| search.set_text(text, shown))
    }

    /// A click on "This folder" or "Everywhere".
    pub fn set_scope(&mut self, scope: Scope) -> Vec<Command> {
        self.ask_search(|search, shown| search.set_scope(scope, shown))
    }

    /// The field gets empty, and the list is back with its picked row and its place.
    pub fn end_search(&mut self) -> Vec<Command> {
        self.leave_name();
        let ended = self.leave_search();
        self.settle_after(ended)
    }

    /// Changes the search. The results and the list take turns with it.
    fn ask_search(
        &mut self,
        ask: impl FnOnce(&mut Search, &Shown<'_>) -> Vec<Command>,
    ) -> Vec<Command> {
        self.leave_name();
        let was_on = self.search.is_on();
        let commands = ask(&mut self.search, &Shown::new(&self.place, &self.lists));
        match (was_on, self.search.is_on()) {
            (false, true) => {
                self.found = self.rows.beside();
                self.rest = None;
                self.made = None;
            }
            (true, false) => self.list_is_back(),
            _ => {}
        }
        self.dirty.found = true;
        self.settle_after(commands)
    }

    /// Ends the search before something else is shown.
    fn leave_search(&mut self) -> Vec<Command> {
        let was_on = self.search.is_on();
        let ended = self.search.clear();
        if was_on {
            self.list_is_back();
        }
        ended
    }

    fn list_is_back(&mut self) {
        self.rest = None;
        self.found = Rows::default();
        self.rows.come_back();
        // The bin takes the whole width, so the open note has New beside it.
        if *self.place.at() == At::Bin && self.place.note().is_some() {
            self.place.show(At::New);
            self.opened_place();
        }
    }

    /// The names that the server found.
    pub fn found_names(
        &mut self,
        ask: FindAsk,
        answer: Result<NamesRead, LibraryError>,
    ) -> Vec<Command> {
        let is_ended = matches!(answer, Err(LibraryError::Changed));
        self.dirty.found |= self.search.found_names(&ask, answer);
        if is_ended {
            self.end_names();
        }
        self.settle(None)
    }

    /// A library that is not ready answers for no names, and it can stay so without a new binding.
    fn end_names(&mut self) {
        let why = self.state.as_ref().and_then(|_| self.not_ready());
        if let Some(why) = why {
            self.dirty.found |= self.search.not_ready(&why.text);
        }
    }

    /// The notes with the text.
    pub fn found_text(&mut self, ask: TextAsk, answer: Result<TextRead, String>) -> Vec<Command> {
        self.dirty.found |= self.search.found_text(&ask, answer);
        self.settle(None)
    }

    /// The search runs again when it failed, and with `all` also when it still runs.
    fn search_again(&mut self, all: bool, first: Option<Command>) -> Vec<Command> {
        let shown = Shown::new(&self.place, &self.lists);
        let mut commands = self.search.try_again(all, &shown);
        self.dirty.found = true;
        commands.extend(self.settle(first));
        commands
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

    /// Learns the key of the open note from the lists, and then where it is. They know what was done
    /// here. A note that is gone stays open: its view says so.
    fn find_open_note(&mut self) {
        let (Some(note), Some(read)) = (self.place.note_mut(), self.lists.notes()) else {
            return;
        };
        let mut all = read.notes().iter().map(|row| row.summary());
        let found = all.find(|one| match &note.key {
            None => one.path == note.path,
            Some(key) => one.key == *key,
        });
        if let Some(one) = found {
            note.key = Some(one.key.clone());
            note.path.clone_from(&one.path);
        }
    }

    // Sorting, seen.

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
        self.loads_all = true;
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
        if self.search.is_on() {
            // The list that a search looks through can be what failed.
            let has_error = [List::New, List::All].map(|list| self.lists.error(list).is_some());
            let reads = self.kind() == ListKind::Notes && has_error.contains(&true);
            let read = reads.then(|| self.lists.try_again()).flatten();
            return self.search_again(false, read);
        }
        let read = match self.list_key() {
            Some(key) => {
                self.listings.try_again(&key);
                None
            }
            None if self.kind() == ListKind::Bin => {
                self.bin_again = true;
                None
            }
            None => self.lists.try_again(),
        };
        self.dirty.rows = true;
        self.settle(read)
    }

    // How it all fits together.

    /// Whether the rows on the screen are those of the bin.
    fn is_bin(&self) -> bool {
        self.kind() == ListKind::Bin && !self.search.is_on()
    }

    fn needs_server(&self) -> bool {
        matches!(self.kind(), ListKind::Folder | ListKind::Bin)
    }

    /// Whether the rows are on the screen, and not a text in their place.
    fn shows_rows(&self) -> bool {
        self.search.is_on() || !self.needs_server() || self.is_ready()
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
            At::Bin => self.bin.read.as_ref().is_some_and(|bin| bin.is_complete()),
            At::Folder(path) => {
                let read = self.listings.folder(&Key::new(path, false));
                read.is_some_and(|read| read.folder().complete)
            }
        }
    }

    fn settle_after(&mut self, mut commands: Vec<Command>) -> Vec<Command> {
        commands.extend(self.settle(None));
        commands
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
            Some(_) if !self.is_bin() => Form::Cards,
            _ => Form::Table,
        };
        self.rows.set_form(form);
        if self.dirty.rows {
            self.rows.set(self.source(), self.sort());
        }
        if self.search.is_on() {
            self.settle_search(&mut commands);
            self.found.set_form(form);
        }
        self.find_made();
        self.find_picked();
        self.settle_name();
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
        let cards = self.rows.cards_in_view();
        let cards =
            cards.filter_map(|(path, changed)| Some((self.lists.stored_path(path)?, changed)));
        commands.extend(self.lines.want(cards));
        commands.extend(self.follow_note());
        self.info_follows_note();
        commands
    }

    /// The search looks through what is shown now, and its rows are what it found.
    fn settle_search(&mut self, commands: &mut Vec<Command>) {
        if self.dirty.rows || self.dirty.tree {
            let shown = Shown::new(&self.place, &self.lists);
            commands.extend(self.search.follow(&shown));
            self.dirty.found = true;
        }
        if !self.search.is_placed(&self.lists) {
            let shown = Shown::new(&self.place, &self.lists);
            self.search.place_notes(&shown, &self.lists);
            self.dirty.found = true;
        }
        if self.search.take_restart() {
            self.found.open();
            self.rest = None;
        }
        if self.dirty.found {
            let found = Source::Found(self.search.found());
            // Its order is its own.
            self.found.set(found, ListKind::Notes.first_sort());
        }
    }

    fn ask_for_list(&mut self, key: &Key) -> Option<Command> {
        if self.listings.is_missing(key) {
            return self.listings.list(key);
        }
        // After an error the next page waits for a scroll.
        if self.listings.error(key).is_some() {
            return None;
        }
        let all = self.loads_all || self.sort() != self.kind().first_sort();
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
            At::Bin => return self.bin.read.clone().map_or(Source::Nothing, Source::Bin),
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
    /// rename. One without a row waits until the list is complete.
    fn find_picked(&mut self) {
        if let Some(row) = self.rows.picked() {
            self.place_picks(row);
            return;
        }
        let Some(path) = self.place.picked() else {
            return;
        };
        // Another file can have the path by now.
        let row = match self.place.picked_id() {
            Some(id) => self.rows.index_of(&RowId::Entry(id)),
            None => self.rows.index_of_path(path),
        };
        match row {
            Some(row) => {
                self.rows.pick(Some(row), true);
                self.place_picks(row);
            }
            None if self.is_complete() => self.place.unpick(),
            None => {}
        }
    }
}
