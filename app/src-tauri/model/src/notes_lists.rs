//! New and All notes.

use std::collections::HashSet;
use std::sync::Arc;

use notedown_app_core::notes::{NoteSummary, ReadLists};

use crate::NameOrder;
use crate::command::{Command, NotesAsk, Run, SeenAllAsk};
use crate::paths::folder_label;
use crate::text::notes_reason;

/// Both lists as the core read them, with the places of the names. Make it on a worker: the places
/// take time.
#[derive(Clone, Debug)]
pub struct NotesRead {
    notes: Vec<NoteRow>,
    /// The keys of the new ones, or why nobody knows which they are.
    new: Result<HashSet<String>, String>,
    not_read: Option<String>,
}

/// One note with text.
#[derive(Clone, Debug)]
pub struct NoteRow {
    summary: NoteSummary,
    folder: String,
    pub(crate) title_place: u32,
    pub(crate) folder_place: u32,
}

impl NoteRow {
    pub fn summary(&self) -> &NoteSummary {
        &self.summary
    }

    /// Its folder in words: "Note / Work".
    pub fn folder(&self) -> &str {
        &self.folder
    }
}

impl NotesRead {
    pub fn new(lists: ReadLists, order: NameOrder<'_>) -> Self {
        let titles: Vec<_> = lists.all.iter().map(|note| note.title.as_str()).collect();
        let folders: Vec<_> = lists
            .all
            .iter()
            .map(|note| folder_label(&note.path))
            .collect();
        let title_places = order(&titles);
        let folder_places = order(&folders.iter().map(String::as_str).collect::<Vec<_>>());
        let place = |places: &[u32], index: usize| places.get(index).copied().unwrap_or(0);
        let notes = lists.all.into_iter().zip(folders).enumerate();
        Self {
            notes: notes
                .map(|(index, (summary, folder))| NoteRow {
                    summary,
                    folder,
                    title_place: place(&title_places, index),
                    folder_place: place(&folder_places, index),
                })
                .collect(),
            new: match lists.new {
                Ok(keys) => Ok(keys.into_iter().collect()),
                Err(reason) => Err(notes_reason(&reason)),
            },
            not_read: lists.not_read.as_deref().map(notes_reason),
        }
    }

    /// All notes, newest first.
    pub fn notes(&self) -> &[NoteRow] {
        &self.notes
    }

    /// All texts that can show, for the fonts.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let notes = self.notes.iter();
        notes.flat_map(|note| [note.summary.title.as_str(), note.folder.as_str()])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    New,
    All,
}

/// The one read that runs.
#[derive(Clone, Copy, Debug)]
struct Reading {
    run: Run,
    /// It began after all notes were marked as seen, so what it calls new is new.
    after_marks: bool,
}

/// Why New is empty although the core still calls notes new: they were all marked as seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marked {
    /// The core is at it.
    Asked(Run),
    /// It is done, and the next read knows.
    Done,
}

/// Both lists. One read gives both, and only one runs at a time.
#[derive(Clone, Debug, Default)]
pub struct NotesLists {
    read: Option<Arc<NotesRead>>,
    /// The newest known. `None` until a read could say it.
    new: Option<HashSet<String>>,
    /// How many of `read` are in `new`. A frame asks for it, so it is counted once.
    new_count: Option<usize>,
    error: Option<String>,
    new_error: Option<String>,
    reading: Option<Reading>,
    /// Something changed while a read ran.
    again: bool,
    marked: Option<Marked>,
    /// New is shown.
    in_new: bool,
    /// The keys of the notes that were seen since New opened. They stay in it without the dot.
    kept: HashSet<String>,
}

impl NotesLists {
    /// Reads both lists, now or after the read that runs.
    pub fn read(&mut self) -> Option<Command> {
        if self.reading.is_some() {
            self.again = true;
            return None;
        }
        let run = Run::next();
        self.again = false;
        self.reading = Some(Reading {
            run,
            after_marks: self.marked == Some(Marked::Done),
        });
        Some(Command::ReadNotes(NotesAsk { run }))
    }

    /// The button beside an error: the error goes and the lists are read.
    pub fn try_again(&mut self) -> Option<Command> {
        self.error = None;
        self.new_error = None;
        self.read()
    }

    /// The answer of the core. Says whether the lists changed, and what to ask next.
    pub fn answered(
        &mut self,
        ask: NotesAsk,
        answer: Result<NotesRead, String>,
    ) -> (bool, Option<Command>) {
        let Some(reading) = self.reading.take_if(|reading| reading.run == ask.run) else {
            return (false, None);
        };
        match answer {
            Ok(read) => {
                self.error.clone_from(&read.not_read);
                match &read.new {
                    Ok(new) => {
                        self.new = Some(new.clone());
                        self.new_error.clone_from(&read.not_read);
                        if reading.after_marks {
                            self.marked = None;
                        }
                    }
                    // The ones of before stay new.
                    Err(reason) => self.new_error = Some(reason.clone()),
                }
                self.new_count = self.new.as_ref().map(|new| {
                    let keys = read.notes.iter().map(|note| &note.summary.key);
                    keys.filter(|key| new.contains(*key)).count()
                });
                self.read = Some(Arc::new(read));
            }
            Err(reason) => {
                let reason = notes_reason(&reason);
                self.new_error = Some(reason.clone());
                self.error = Some(reason);
            }
        }
        let next = if self.again { self.read() } else { None };
        (true, next)
    }

    /// Another account: nothing of the old one stays, and what runs for it does not count.
    pub fn forget(&mut self) {
        *self = Self {
            in_new: self.in_new,
            ..Self::default()
        };
    }

    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    pub fn notes(&self) -> Option<&Arc<NotesRead>> {
        self.read.as_ref()
    }

    pub fn error(&self, list: List) -> Option<&str> {
        match list {
            List::New => self.new_error.as_deref(),
            List::All => self.error.as_deref(),
        }
    }

    /// Whether the note has the dot.
    pub fn is_new(&self, note: &NoteRow) -> bool {
        let new = self.new.as_ref().filter(|_| self.marked.is_none());
        new.is_some_and(|new| new.contains(&note.summary.key))
    }

    /// The notes of a list as indices into [`NotesLists::notes`], newest first. New has the new ones
    /// and those that were seen since it opened.
    pub fn rows(&self, list: List) -> Vec<u32> {
        let notes = self.read.iter().flat_map(|read| read.notes()).zip(0..);
        let shows = |note: &NoteRow| {
            list == List::All || self.is_new(note) || self.kept.contains(&note.summary.key)
        };
        notes
            .filter(|(note, _)| shows(note))
            .map(|(_, index)| index)
            .collect()
    }

    /// The number beside the list in the sidebar. New counts only the new ones. `None` until it is
    /// known.
    pub fn count(&self, list: List) -> Option<usize> {
        match list {
            List::All => self.read.as_ref().map(|read| read.notes().len()),
            List::New if self.marked.is_some() => self.new_count.and(Some(0)),
            List::New => self.new_count,
        }
    }

    /// The window shows New, or something else: then the notes that were seen in it go.
    pub fn enter(&mut self, new: bool) {
        self.in_new = new;
        if !new {
            self.kept.clear();
        }
    }

    /// The note with this key counts as seen. In New its row stays. Before the first read nobody
    /// knows whether it was new, and when the read comes it is not any more, so it stays too.
    pub fn mark_seen(&mut self, key: &str) {
        let was_new = self.read.as_ref().is_none_or(|read| {
            let mut notes = read.notes().iter();
            notes.any(|note| note.summary.key == key && self.is_new(note))
        });
        if self.in_new && was_new {
            self.kept.insert(key.to_owned());
        }
    }

    /// Whether the button "Mark All as Seen" is on: New is loaded and has a new note.
    pub fn can_mark_all(&self) -> bool {
        self.count(List::New).is_some_and(|count| count > 0)
    }

    /// Marks all notes as seen. New is empty at once. `None` when it is known that none is new; before
    /// that it asks, because the menu does not wait for the list.
    pub fn mark_all(&mut self) -> Option<Command> {
        if self.marked.is_some() || self.count(List::New) == Some(0) {
            return None;
        }
        let run = Run::next();
        self.marked = Some(Marked::Asked(run));
        self.kept.clear();
        Some(Command::SeenAll(SeenAllAsk { run }))
    }

    /// Whether the marks of this ask still count, and not those of an account that is gone.
    pub fn is_marking(&self, ask: &SeenAllAsk) -> bool {
        self.marked == Some(Marked::Asked(ask.run))
    }

    /// The answer of the core. After a failure the notes are back.
    pub fn marked_all(&mut self, ask: SeenAllAsk, ok: bool) -> Option<Command> {
        if !self.is_marking(&ask) {
            return None;
        }
        self.marked = ok.then_some(Marked::Done);
        if ok { self.read() } else { None }
    }
}
