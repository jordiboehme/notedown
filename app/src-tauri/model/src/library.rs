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

use notedown_app_core::library::{Key, LibraryState, StateView};
use notedown_app_core::notify::LibraryAt;

use crate::actions::Action;
use crate::command::{Binding, Command, Run};
use crate::first_lines::FirstLines;
use crate::listings::Listings;
use crate::notes_lists::{List, NotesLists};
use crate::paths::{is_in_tree, parent_of};
use crate::place::{At, Block, Opening, Place};
use crate::rows::{BinRead, Form, Heights, Move, RowId, RowKind, RowView, Rows, Source};
use crate::seen::SeenTimer;
use crate::sort::{Column, ListKind, Sort, Sorts};
use crate::text::Handwriting;
use crate::time::LocalTime;
use crate::tree::Tree;

/// How long the arrow keys rest on a note before it opens. A held key opens nothing on its way.
pub const OPEN_AFTER_MS: u64 = 150;

mod menus;
mod news;
mod view;

pub use news::News;
pub use view::{Instead, ListView, RowsInView, Sidebar, SidebarRow};

/// What the window knows from before, and what to save when it closes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
}

const ALL: Dirty = Dirty {
    tree: true,
    rows: true,
};

/// The text for the card of the note at `path`, as [`FirstLines::known`] gives it. A note that is not in
/// the store yet has none.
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
    binding: Binding,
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
            binding: Binding(Run::next()),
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
        (self.memory(), self.lists.take_marks())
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

    /// The rows for this frame in words.
    pub fn rows_in_view(&mut self, now_ms: u64, local: &dyn LocalTime) -> RowsInView<'_> {
        let visible = self.rows.visible();
        let (lines, lists) = (&self.lines, &self.lists);
        let text = |path: &str| text_of(lines, lists, path);
        RowsInView {
            rows: self.rows.views(now_ms, local, &text),
            above: visible.above,
            below: visible.below,
        }
    }

    /// The picked row in words, with its index and where it begins, when it is not in
    /// [`Library::rows_in_view`]. VoiceOver names it also then.
    pub fn picked_out_of_view(
        &self,
        now_ms: u64,
        local: &dyn LocalTime,
    ) -> Option<(usize, f32, RowView)> {
        let text = |path: &str| text_of(&self.lines, &self.lists, path);
        self.rows.picked_out_of_view(now_ms, local, &text)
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
            commands.extend(self.lists.mark_seen(key));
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
        // Rows that are not drawn now would ask for the next frame again and again.
        if self.rows.next_change_ms().is_some_and(|due| due <= now_ms) {
            self.rows.words_changed();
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
            let is_from_folder = self.kind() == ListKind::Folder;
            if let Some(note) = self.place.note_mut() {
                note.from_folder = is_from_folder;
            }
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
        let cards = self.rows.cards_in_view();
        let cards =
            cards.filter_map(|(path, changed)| Some((self.lists.stored_path(path)?, changed)));
        commands.extend(self.lines.want(cards));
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
