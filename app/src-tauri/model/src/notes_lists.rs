//! New and All notes.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use notedown_app_core::library::Plain;
use notedown_app_core::notes::{NoteSummary, ReadLists};

use crate::NameOrder;
use crate::command::{Command, NotesAsk, Run, SeenAllAsk};
use crate::here::{Here, Now};
use crate::paths::{folder_label, moved, name_of, note_title};
use crate::place::Change;
use crate::text::notes_reason;

/// Both lists as the core read them, with the places of the names. Make it on a worker: the places
/// take time.
#[derive(Clone, Debug)]
pub struct NotesRead {
    notes: Vec<NoteRow>,
    /// The keys of the new ones, or why nobody knows which they are.
    new: Result<HashSet<String>, String>,
    not_read: Option<String>,
    /// The places of title and folder for the paths of the ask.
    places: HashMap<String, (u32, u32)>,
}

/// One note with text.
#[derive(Clone, Debug)]
pub struct NoteRow {
    summary: NoteSummary,
    folder: String,
    /// The name of its file, for the search.
    plain: Plain,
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

    pub(crate) fn plain(&self) -> &Plain {
        &self.plain
    }

    /// The note is at another path. Without `places` it keeps those of before until the next read.
    fn move_to(&mut self, path: String, places: Option<(u32, u32)>) {
        if name_of(&path) != name_of(&self.summary.path) {
            self.summary.title = note_title(&path);
            self.plain = Plain::new(name_of(&path));
        }
        self.folder = folder_label(&path);
        self.summary.path = path;
        if let Some((title, folder)) = places {
            self.title_place = title;
            self.folder_place = folder;
        }
    }
}

impl NotesRead {
    /// `paths` are those of [`NotesAsk::paths`].
    pub fn new(lists: ReadLists, paths: &[String], order: NameOrder<'_>) -> Self {
        let from_here: Vec<_> = paths.iter().map(|path| note_title(path)).collect();
        let titles = lists.all.iter().map(|note| note.title.as_str());
        let titles: Vec<_> = titles.chain(from_here.iter().map(String::as_str)).collect();
        let all_paths = lists.all.iter().map(|note| &note.path).chain(paths);
        let folders: Vec<_> = all_paths.map(|path| folder_label(path)).collect();
        let title_places = order(&titles);
        let folder_places = order(&folders.iter().map(String::as_str).collect::<Vec<_>>());
        let place = |places: &[u32], index: usize| places.get(index).copied().unwrap_or(0);
        let after = lists.all.len()..;
        let places = paths.iter().zip(after).map(|(path, index)| {
            let places = (place(&title_places, index), place(&folder_places, index));
            (path.clone(), places)
        });
        let places = places.collect();
        let notes = lists.all.into_iter().zip(folders).enumerate();
        Self {
            places,
            notes: notes
                .map(|(index, (summary, folder))| NoteRow {
                    plain: Plain::new(name_of(&summary.path)),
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
        let notes = notes.flat_map(|note| [note.summary.title.as_str(), note.folder.as_str()]);
        notes.chain(self.places.keys().map(String::as_str))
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

/// What happened before the first read, so that nobody knew the notes.
#[derive(Clone, Debug)]
enum Early {
    Change(Change),
    /// The reader found the key at the path.
    Found {
        key: String,
        path: String,
    },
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
    /// The keys of the notes that were seen while the first read ran. They are marked after it,
    /// because it says whether they were new.
    waiting: Vec<String>,
    here: Here,
    early: Vec<Early>,
    /// Counts what can give a note another path or take it away.
    changes: u64,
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
        let paths = self.here.paths().map(str::to_owned).collect();
        Some(Command::ReadNotes(NotesAsk { run, paths }))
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
        self.changes += 1;
        match answer {
            Ok(mut read) => {
                self.put_here(&mut read);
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
                self.read = Some(Arc::new(read));
                self.count_new();
                for early in std::mem::take(&mut self.early) {
                    self.again |= match early {
                        Early::Change(change) => self.move_rows(&change),
                        Early::Found { key, path } => self.move_row(&key, path),
                    };
                }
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

    /// Puts the notes where they are and leaves out what was deleted here.
    fn put_here(&mut self, read: &mut NotesRead) {
        let keys: HashSet<_> = read.notes.iter().map(|n| n.summary.key.clone()).collect();
        let places = &read.places;
        read.notes.retain_mut(|note| {
            let summary = &note.summary;
            let given = self
                .here
                .given(&summary.key, &summary.path, summary.changed_ms);
            if let Now::At(path) = &given {
                note.move_to(path.clone(), places.get(path).copied());
            }
            given != Now::Deleted
        });
        // The core keeps the notes that it knew when some files cannot be read. When it could read
        // none, it says nothing about them.
        if read.not_read.is_none() || !keys.is_empty() {
            self.here.retain(&keys);
        }
    }

    fn count_new(&mut self) {
        let notes = self.read.iter().flat_map(|read| read.notes());
        self.new_count = self.new.as_ref().map(|new| {
            let keys = notes.map(|note| &note.summary.key);
            keys.filter(|key| new.contains(*key)).count()
        });
    }

    /// A file or a folder was renamed, moved or deleted here. The rows follow at once. A read puts
    /// the new names in their order.
    pub fn follow(&mut self, change: &Change) -> Option<Command> {
        self.changes += 1;
        if self.read.is_none() {
            self.early.push(Early::Change(change.clone()));
            return None;
        }
        if self.move_rows(change) {
            self.read()
        } else {
            None
        }
    }

    /// The reader found the note with this key at `path`. It looks at the server, so it knows more
    /// than the lists. A note that was deleted here has its row again.
    pub fn found(&mut self, key: &str, path: &str) -> Option<Command> {
        self.changes += 1;
        let (key, path) = (key.to_owned(), path.to_owned());
        if self.read.is_none() {
            self.early.push(Early::Found { key, path });
            return None;
        }
        if self.here.found(&key, &path) || self.move_row(&key, path) {
            self.read()
        } else {
            None
        }
    }

    /// Something from the recycle bin that was deleted at `from` is at `to` now.
    pub fn restored(&mut self, from: &str, to: &str) -> Option<Command> {
        self.changes += 1;
        if self.here.restore(from, to) {
            self.read()
        } else {
            None
        }
    }

    /// The server has no note at `path`. When the path is from here, the row goes back to what the
    /// lists give.
    pub fn gone(&mut self, path: &str) -> Option<Command> {
        self.changes += 1;
        if self.here.gone(path) {
            self.read()
        } else {
            None
        }
    }

    /// Whether more than one note has this path. One of them is elsewhere, and the lists do not know
    /// it yet.
    pub fn is_shared(&self, path: &str) -> bool {
        let notes = self.read.iter().flat_map(|read| read.notes());
        notes
            .filter(|note| note.summary.path == path)
            .nth(1)
            .is_some()
    }

    /// True when a row has another name or folder now.
    fn move_rows(&mut self, change: &Change) -> bool {
        let notes = self.read.iter().flat_map(|read| read.notes());
        let to = |path: &str| {
            let to = change.to.as_deref().unwrap_or(&change.from);
            let path = moved(path, &change.from, to)?;
            Some(change.to.is_some().then_some(path))
        };
        let moves =
            notes.filter_map(|note| Some((note.summary.key.clone(), to(&note.summary.path)?)));
        self.put(&moves.collect())
    }

    fn move_row(&mut self, key: &str, path: String) -> bool {
        self.put(&HashMap::from([(key.to_owned(), Some(path))]))
    }

    fn put(&mut self, moves: &HashMap<String, Option<String>>) -> bool {
        let Some(read) = self.read.as_mut().filter(|_| !moves.is_empty()) else {
            return false;
        };
        let mut has_moved = false;
        Arc::make_mut(read).notes.retain_mut(|note| {
            let summary = &note.summary;
            let Some(to) = moves
                .get(&summary.key)
                .filter(|to| to.as_ref() != Some(&summary.path))
            else {
                return true;
            };
            let changed_ms = summary.changed_ms;
            self.here
                .put(&summary.key, &summary.path, changed_ms, to.clone());
            if let Some(to) = to {
                note.move_to(to.clone(), None);
                has_moved = true;
            }
            to.is_some()
        });
        self.count_new();
        has_moved
    }

    /// The path under which the store has the note that is at `path`. `None` when it has another
    /// note there.
    pub fn stored_path<'a>(&'a self, path: &'a str) -> Option<&'a str> {
        self.here.stored(path)
    }

    /// Where the note is that the store has at `stored`.
    pub fn shown_path<'a>(&'a self, stored: &'a str) -> &'a str {
        self.here.shown(stored)
    }

    /// Where the note with this key is that the store has at `stored`. `None` when it was deleted here.
    pub(crate) fn path_now(&self, key: &str, stored: &str) -> Option<String> {
        let mut path = match self.here.now(key, stored) {
            Now::AsGiven => Some(stored.to_owned()),
            Now::At(path) => Some(path),
            Now::Deleted => None,
        };
        for early in &self.early {
            path = match early {
                Early::Change(change) => path.and_then(|path| change.after(path)),
                Early::Found { key: of, path } if of == key => Some(path.clone()),
                Early::Found { .. } => path,
            };
        }
        path
    }

    /// See [`Here::take_learned`].
    pub(crate) fn take_learned(&mut self) -> Vec<(String, Option<String>)> {
        self.here.take_learned()
    }

    /// While it is the same, [`NotesLists::path_now`] gives the same.
    pub(crate) fn changes(&self) -> u64 {
        self.changes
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

    /// The note with this key counts as seen. In New its row stays. While the first read runs nobody
    /// knows whether it was new, so the mark waits for [`NotesLists::take_marks`].
    pub fn mark_seen(&mut self, key: String) -> Option<Command> {
        if self.read.is_none() && self.reading.is_some() {
            self.waiting.push(key);
            return None;
        }
        Some(self.mark(key))
    }

    fn mark(&mut self, key: String) -> Command {
        let mut notes = self.read.iter().flat_map(|read| read.notes());
        if self.in_new && notes.any(|note| note.summary.key == key && self.is_new(note)) {
            self.kept.insert(key.clone());
        }
        Command::Seen { key }
    }

    /// The marks that waited. They count after each answer, also when it failed, and when the window
    /// closes.
    pub fn take_marks(&mut self) -> Vec<Command> {
        let waiting = std::mem::take(&mut self.waiting);
        waiting.into_iter().map(|key| self.mark(key)).collect()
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
