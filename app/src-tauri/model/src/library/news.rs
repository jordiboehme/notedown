//! What the core says: its events and its answers.

use notedown_app_core::library::{
    self as core, Key, LibraryError, LibraryEvent, Listed, StateView,
};
use notedown_app_core::notes::NotesChanged;

use super::{ALL, Library};
use crate::NameOrder;
use crate::bin::BinNow;
use crate::command::{Binding, Command, LinesAsk, ListAsk, NotesAsk, Run, SeenAllAsk};
use crate::listings::FolderRead;
use crate::notes_lists::NotesRead;
use crate::place::{At, Change};
use crate::search::Shown;
use crate::sort::ListKind;
use crate::text::{ERROR, one_line};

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
        /// The account changed.
        leave: bool,
        binding: core::Binding,
    },
    /// The jobs, the drops and the news of the bin are not for this model.
    Other(LibraryEvent),
}

impl News {
    pub fn of(event: LibraryEvent, order: NameOrder<'_>) -> Self {
        match event {
            LibraryEvent::State(state) => Self::State(state),
            LibraryEvent::Relist { leave, binding } => Self::Relist { leave, binding },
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

impl Library {
    /// The state and the binding that were asked for once after the events were subscribed. An event
    /// that came before them is newer. A binding of another account than the one of the window is
    /// about to end or was just made, and its [`News::Relist`] is on its way.
    pub fn first_state(
        &mut self,
        state: Option<StateView>,
        binding: &core::Binding,
    ) -> Vec<Command> {
        if binding.account == self.account {
            self.generation = self.generation.max(binding.generation);
        }
        match state {
            Some(state) if self.state.is_none() => self.news(News::State(state)),
            _ => Vec::new(),
        }
    }

    /// An event of the library. With [`News::Relist`] the open note is read again, or closed
    /// when the account changed.
    pub fn news(&mut self, news: News) -> Vec<Command> {
        match news {
            News::State(state) => {
                let was_ready = self.is_ready();
                self.state = Some(state);
                if !was_ready && self.is_ready() {
                    self.listings.try_failed_again();
                }
                self.dirty = ALL;
                if !was_ready && self.is_ready() {
                    let mut commands = self.search_again(false, None);
                    commands.extend(self.refresh_note());
                    return commands;
                }
                self.end_names();
                self.settle(None)
            }
            News::Folder { folders_only, read } => {
                if self.listings.changed(folders_only, read) {
                    self.folder_changed(folders_only);
                }
                if let Some(key) = self.list_key() {
                    self.look_for_shown_folder(&key, false);
                }
                self.settle(None)
            }
            News::Relist { leave, binding } => self.relist(leave, binding),
            News::Other(_) => Vec::new(),
        }
    }

    fn relist(&mut self, leave: bool, binding: core::Binding) -> Vec<Command> {
        if binding.generation < self.generation {
            return Vec::new();
        }
        // After a binding that failed the core does not know that the account is another one.
        let leave = leave || binding.account != self.account;
        self.generation = binding.generation;
        self.listings.relist();
        self.tree.relist();
        self.binding = Binding(Run::next());
        self.account = binding.account;
        self.bin = BinNow::default();
        let mut ended = Vec::new();
        if leave {
            ended = self.leave_search();
            self.accounts_left += 1;
            // Names can be in it.
            self.notice = None;
            self.made = None;
            self.since = self.generation;
            self.forget_names();
            self.end_info();
            self.lists.forget();
            self.lines.forget();
            self.end_note();
            self.place.leave_account();
            self.tree.leave_account();
            self.rest = None;
        } else {
            self.keep_names();
            self.lines.all_changed();
        }
        self.dirty = ALL;
        let read = self.lists.read();
        // The binding ended the calls of a search that runs.
        ended.extend(self.search_again(true, read));
        if !leave {
            ended.extend(self.relist_note());
        }
        ended
    }

    /// The answer to [`Command::List`].
    pub fn listed(
        &mut self,
        ask: ListAsk,
        answer: Result<FolderRead, LibraryError>,
    ) -> Vec<Command> {
        let key = ask.key.clone();
        let is_gone = answer.as_ref().is_err_and(LibraryError::is_no_folder);
        if self.listings.listed(ask, answer) {
            self.folder_changed(key.folders_only);
            if self.list_key().as_ref() == Some(&key) {
                self.look_for_shown_folder(&key, is_gone);
            }
        }
        self.settle(None)
    }

    /// A folder that the new account does not have is left for New, because its name says something
    /// about the old one. Once it is listed it is a folder like all others.
    fn look_for_shown_folder(&mut self, key: &Key, is_gone: bool) {
        if !self.place.is_of_other_account() {
            return;
        }
        if is_gone || self.listings.is_gone(key) {
            self.place.show(At::New);
            self.opened_place();
        } else if self.listings.folder(key).is_some() {
            self.place.is_known();
        }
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
        let mut commands = self.settle(read);
        commands.extend(self.note_changed(&changed.paths));
        commands
    }

    /// The answer to [`Command::ReadNotes`].
    pub fn notes_read(&mut self, ask: NotesAsk, answer: Result<NotesRead, String>) -> Vec<Command> {
        let (changed, next) = self.lists.answered(ask, answer);
        let mut marks = Vec::new();
        if changed {
            self.find_open_note();
            marks = self.lists.take_marks();
            self.dirty.rows |= self.kind() == ListKind::Notes;
        }
        let learned = self.lists.take_learned();
        let mut commands = if learned.is_empty() {
            self.settle(next)
        } else {
            self.search.store_has(learned);
            self.search_changed(next)
        };
        commands.extend(marks);
        commands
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
        let stored = ask.path.clone();
        if self.lines.answered(ask, text) {
            let path = self.lists.shown_path(&stored);
            self.rows.text_changed(path, self.lines.get(&stored));
        }
        self.settle(None)
    }

    /// What is loaded of the bin, and for which binding. `Work::tell` says it. A late page of an
    /// account of before does nothing.
    pub fn bin_changed(&mut self, of: Binding, bin: BinNow) -> Vec<Command> {
        if of != self.binding {
            return Vec::new();
        }
        self.bin = bin;
        self.dirty.rows |= *self.place.at() == At::Bin;
        self.settle(None)
    }

    /// A file or a folder was renamed, moved or deleted here.
    pub fn follow(&mut self, change: &Change) -> Vec<Command> {
        let (at, was_open) = (self.place.at().clone(), self.place.note().is_some());
        self.place.follow(change);
        self.names_follow(change);
        self.info_follows(change);
        let read = self.lists.follow(change);
        self.tree.follow(&change.from, change.to.as_deref());
        if was_open && self.place.note().is_none() {
            self.note_closed();
        }
        // Its row stays until the list is there without it, but no button may use it.
        if self.place.picked().is_none() {
            self.rows.pick(None, false);
        }
        if *self.place.at() != at {
            self.opened_place();
        }
        self.dirty = ALL;
        self.search.follow_change(change);
        self.search_changed(read)
    }

    /// Runs the search again after a change here, or when the lists know it: a new name can match, or
    /// the old one did.
    fn search_changed(&mut self, first: Option<Command>) -> Vec<Command> {
        let mut commands = Vec::new();
        if self.search.is_on() {
            let shown = Shown::new(&self.place, &self.lists);
            commands = self.search.again(&shown);
            self.dirty.found = true;
        }
        commands.extend(self.settle(first));
        commands
    }

    /// Something from the recycle bin that was deleted at `from` is at `to` now. The lists can have
    /// it at its old path all the time, so they cannot say that it is back.
    pub fn restored(&mut self, from: &str, to: &str) -> Vec<Command> {
        let read = self.lists.restored(from, to);
        self.search_changed(read)
    }
}
