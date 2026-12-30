//! What the core says: its events and its answers.

use std::sync::Arc;

use notedown_app_core::library::{Key, LibraryError, LibraryEvent, Listed, StateView};
use notedown_app_core::notes::NotesChanged;

use super::{ALL, Library};
use crate::NameOrder;
use crate::command::{Binding, Command, LinesAsk, ListAsk, NotesAsk, Run, SeenAllAsk};
use crate::listings::FolderRead;
use crate::notes_lists::NotesRead;
use crate::place::{At, Change};
use crate::rows::BinRead;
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

impl Library {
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
                if let Some(key) = self.list_key() {
                    self.look_for_shown_folder(&key, false);
                }
                self.settle(None)
            }
            News::Relist { leave } => self.relist(leave),
            News::Other(_) => Vec::new(),
        }
    }

    fn relist(&mut self, leave: bool) -> Vec<Command> {
        self.listings.relist();
        self.binding = Binding(Run::next());
        self.bin = None;
        if leave {
            self.account = None;
            self.from_other_account = true;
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
        if !self.from_other_account {
            return;
        }
        if is_gone || self.listings.is_gone(key) {
            self.place.show(At::New);
            self.opened_place();
        } else if self.listings.folder(key).is_some() {
            self.from_other_account = false;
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
        let path = ask.path.clone();
        if self.lines.answered(ask, text) {
            self.rows.text_changed(&path, self.lines.get(&path));
        }
        self.settle(None)
    }

    /// What is loaded of the bin, and for which binding. `None` while nothing is. A late page of an
    /// account of before does nothing.
    pub fn bin_changed(&mut self, of: Binding, bin: Option<BinRead>) -> Vec<Command> {
        if of != self.binding {
            return Vec::new();
        }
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
        // Its row stays until the list is there without it, but no button may use it.
        if self.place.picked().is_none() {
            self.rows.pick(None, false);
        }
        if *self.place.at() != at {
            self.opened_place();
        }
        self.dirty = ALL;
        self.settle(None)
    }
}
