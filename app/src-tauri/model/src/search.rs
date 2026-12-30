//! The search of the library: what is asked, when, and what was found.
//!
//! The names of a shown list of notes are looked through here at once, with every key. The names on
//! the server and the text of the notes are asked for [`WAIT_MS`] after the last key. Each search is a
//! run with a number of its own. An answer to an older run changes nothing, however late it comes.
//!
//! What is typed and what is found is private: `Debug` shows none of it.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;
use std::sync::Arc;

use notedown_app_core::library::{Found as Names, LibraryError, name_matches};
use notedown_app_core::search::{ContentHit, MIN_CHARS, NOT_SEARCHED, wants_text};

use crate::command::{Command, FindAsk, Run, TextAsk};
use crate::notes_lists::{List, NoteRow, NotesLists};
use crate::paths::{folder_label, name_of, note_title};
use crate::place::{At, Block, Place};
use crate::text::{ERROR, Handwriting, NAME, one_line};

/// How long the search waits after the last key before it asks the core.
pub const WAIT_MS: u64 = 200;
/// How many characters go into the search field.
pub const LONGEST: usize = 200;
/// The most characters of a found line. The core cuts it at 200 and puts "..." behind it.
const FOUND_LINE: usize = 220;

/// Why "This folder" is off.
pub const NOT_HERE: &str = "Pick a folder or a list of notes to search in it.";

const NAMES: &str = "Names";
const TEXTS: &str = "In the Text";
const NO_NAMES: &str = "No names match.";
const NO_TEXTS: &str = "No text matches.";
const MORE_NAMES: &str = "More than 200 names. Type more to narrow the list.";
const TOO_SHORT: &str = "Type 2 characters or more to search the text.";
const _: () = assert!(MIN_CHARS == 2 && notedown_app_core::actions::FIND_LIMIT == 200);

/// Where a search looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// In the shown folder and below it, or in the shown list of notes.
    Here,
    #[default]
    Everywhere,
}

impl Scope {
    /// In the order of the switch.
    pub const ALL: [Self; 2] = [Self::Here, Self::Everywhere];

    pub fn label(self) -> &'static str {
        match self {
            Self::Here => "This folder",
            Self::Everywhere => "Everywhere",
        }
    }
}

/// The search as the window draws it. The rows are in `Library::rows` while it is on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SearchView<'a> {
    /// What stands in the field, with its spaces.
    pub text: &'a str,
    /// The results stand in the place of the list.
    pub is_on: bool,
    /// Not everything is answered yet: "Searching..."
    pub is_busy: bool,
    /// Where it looks now, which is not always what was chosen.
    pub scope: Scope,
    /// Whether "This folder" can be chosen. Else [`NOT_HERE`] says why.
    pub can_be_here: bool,
}

/// A file whose name holds the text.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FoundName {
    /// The key of a note of a list, else the path.
    pub id: String,
    pub path: String,
    /// The path is the one of the server, and not the one of the lists.
    pub from_server: bool,
    pub folder: String,
}

/// A note whose text holds the words, at the first block that does.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FoundNote {
    pub key: String,
    pub path: String,
    pub title: String,
    pub folder: String,
    pub page: usize,
    pub block: Block,
    pub line: Handwriting,
    /// The found words in `line`.
    pub marks: Vec<Range<usize>>,
}

/// The names that the server has, ready for the rows. Make it on a worker.
#[derive(Clone)]
pub struct NamesRead {
    names: Vec<FoundName>,
    more: bool,
}

impl NamesRead {
    pub fn new(found: Names) -> Self {
        let name = |path: String| FoundName {
            id: path.clone(),
            from_server: true,
            folder: folder_label(&path),
            path,
        };
        Self {
            names: found
                .entries
                .into_iter()
                .map(|entry| name(entry.path))
                .collect(),
            more: found.more,
        }
    }

    /// All texts that can show, for the fonts.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(|name| name.path.as_str())
    }
}

/// The notes with the text, ready for the rows. Make it on a worker.
#[derive(Clone)]
pub struct TextRead(Vec<FoundNote>);

impl TextRead {
    /// `query` is the one of the ask.
    pub fn new(hits: Vec<ContentHit>, query: &str) -> Self {
        let query: HashSet<String> = words(query).map(|(_, word)| word).collect();
        let note = |hit: ContentHit| {
            let line = one_line(&hit.context, FOUND_LINE);
            let found = words(&line).filter(|(_, word)| query.contains(word));
            FoundNote {
                marks: found.map(|(place, _)| place).collect(),
                line: Handwriting::new(line),
                folder: folder_label(&hit.path),
                title: one_line(&hit.title, NAME),
                key: hit.key,
                path: hit.path,
                page: hit.page,
                block: Block {
                    page: hit.page_id,
                    block: hit.block_id,
                },
            }
        };
        Self(hits.into_iter().map(note).collect())
    }

    /// All texts that can show, for the fonts.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let notes = self.0.iter();
        notes.flat_map(|note| [&note.title, &note.folder, note.line.as_str()])
    }
}

/// The words of a text with their places, as the search of the pipeline takes them: the letters and
/// digits between other signs, without case.
fn words(text: &str) -> impl Iterator<Item = (Range<usize>, String)> {
    let parts = text.split(|c: char| !c.is_alphanumeric());
    let parts = parts.filter(|word| !word.is_empty());
    parts.map(|word| {
        // A part of the text knows where it stands in it.
        let from = word.as_ptr() as usize - text.as_ptr() as usize;
        (from..from + word.len(), word.to_lowercase())
    })
}

/// A line between the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Heading(&'static str),
    Text(&'static str),
}

/// What was found, in the order of the rows: the names first, then the notes.
#[derive(Clone, Default)]
pub struct Found {
    pub(crate) names: Arc<Vec<FoundName>>,
    pub(crate) notes: Arc<Vec<FoundNote>>,
    /// The line below the names and the one below the notes.
    below: [Option<&'static str>; 2],
}

/// A step of the results from top to bottom.
pub(crate) enum Step {
    Line(Line),
    Name,
    Note,
}

impl Found {
    pub(crate) fn len(&self) -> usize {
        self.names.len() + self.notes.len()
    }

    pub(crate) fn name(&self, index: usize) -> Option<&FoundName> {
        self.names.get(index)
    }

    pub(crate) fn note(&self, index: usize) -> Option<&FoundNote> {
        self.notes.get(index.checked_sub(self.names.len())?)
    }

    pub(crate) fn steps(&self) -> impl Iterator<Item = Step> {
        let line = |text: Option<&'static str>| text.map(|text| Step::Line(Line::Text(text)));
        let heading = |text| std::iter::once(Step::Line(Line::Heading(text)));
        let names = self.names.iter().map(|_| Step::Name);
        let notes = self.notes.iter().map(|_| Step::Note);
        heading(NAMES)
            .chain(names)
            .chain(line(self.below[0]))
            .chain(heading(TEXTS))
            .chain(notes)
            .chain(line(self.below[1]))
    }
}

macro_rules! says_nothing {
    ($($name:ident $(<$life:lifetime>)?),*) => {$(
        /// Without what was typed or found.
        impl std::fmt::Debug for $name $(<$life>)? {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($name), "(..)"))
            }
        }
    )*};
}
says_nothing!(SearchView<'_>, NamesRead, TextRead, Found, Search);

/// What the window shows, as far as the search cares: "This folder" means it.
pub(crate) enum Shown<'a> {
    /// New or All notes, in the order of the core.
    List {
        list: List,
        notes: Option<Vec<&'a NoteRow>>,
        /// Why there are no notes.
        error: Option<&'a str>,
    },
    Folder(&'a str),
    /// The bin, or a folder of another account.
    Nothing,
}

impl<'a> Shown<'a> {
    pub fn new(place: &'a Place, lists: &'a NotesLists) -> Self {
        let list = match place.at() {
            At::New => List::New,
            At::All => List::All,
            At::Folder(path) if !place.is_of_other_account() => return Self::Folder(path),
            At::Folder(_) | At::Bin => return Self::Nothing,
        };
        // Which notes are new can be unknown although all notes are there.
        let read = lists.notes().filter(|_| lists.count(list).is_some());
        let notes = read.map(|read| {
            let rows = lists.rows(list).into_iter();
            rows.filter_map(|row| read.notes().get(row as usize))
                .collect()
        });
        Self::List {
            list,
            notes,
            error: lists.error(list),
        }
    }
}

/// What a run looked through. While it is the same, nothing has to run again.
#[derive(Clone, PartialEq, Eq)]
enum Through {
    Everything,
    Folder(String),
    /// With a number for its notes and their paths.
    List(List, u64),
    /// It is not loaded, and maybe because it failed.
    NoList(List, bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wait {
    /// Since the last frame. The next one says from when.
    New,
    Until(u64),
}

/// The calls of one run that are not answered.
#[derive(Clone, Copy)]
struct Asked {
    run: Run,
    names: bool,
    text: bool,
}

/// The search field with its results.
#[derive(Clone, Default)]
pub(crate) struct Search {
    text: String,
    scope: Scope,
    wait: Option<Wait>,
    asked: Option<Asked>,
    /// The list to look through is still to come.
    waits_for_list: bool,
    through: Option<Through>,
    /// The next rows are for another question than the ones that are there.
    is_other: bool,
    /// The rows are for another question since the last look.
    restarts: bool,
    names: Arc<Vec<FoundName>>,
    more: bool,
    notes: Arc<Vec<FoundNote>>,
    /// Why the names and the text could not be searched, and which of them failed last.
    failed: [bool; 2],
    error: Option<String>,
}

const OF_NAMES: usize = 0;
const OF_TEXT: usize = 1;

impl Search {
    pub fn is_on(&self) -> bool {
        !self.text.trim().is_empty()
    }

    fn is_busy(&self) -> bool {
        self.wait.is_some() || self.asked.is_some() || self.waits_for_list
    }

    /// The last thing that failed.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn view(&self, shown: &Shown<'_>) -> SearchView<'_> {
        SearchView {
            text: &self.text,
            is_on: self.is_on(),
            is_busy: self.is_busy(),
            scope: self.scope_in(shown),
            can_be_here: !matches!(shown, Shown::Nothing),
        }
    }

    fn scope_in(&self, shown: &Shown<'_>) -> Scope {
        match shown {
            Shown::Nothing => Scope::Everywhere,
            _ => self.scope,
        }
    }

    /// What was found, for the rows.
    pub fn found(&self) -> Found {
        let is_busy = self.is_busy();
        let nothing = |part: usize, is_empty: bool, text| {
            // Nobody knows it after an error.
            (is_empty && !is_busy && !self.failed[part]).then_some(text)
        };
        let below_names = if self.more {
            Some(MORE_NAMES)
        } else {
            nothing(OF_NAMES, self.names.is_empty(), NO_NAMES)
        };
        let below_notes = if self.text.trim().chars().count() < MIN_CHARS {
            Some(TOO_SHORT)
        } else {
            nothing(OF_TEXT, self.notes.is_empty(), NO_TEXTS)
        };
        Found {
            names: self.names.clone(),
            notes: self.notes.clone(),
            below: [below_names, below_notes],
        }
    }

    /// Whether the rows start anew since the last call, because they are for another question.
    pub fn take_restart(&mut self) -> bool {
        std::mem::take(&mut self.restarts)
    }

    pub fn due_ms(&self) -> Option<u64> {
        self.wait.map(|wait| match wait {
            Wait::New => 0,
            Wait::Until(due_ms) => due_ms,
        })
    }

    /// Another text stands in the field.
    pub fn set_text(&mut self, text: &str, shown: &Shown<'_>) -> Vec<Command> {
        if text == self.text {
            return Vec::new();
        }
        let is_same = text.trim() == self.text.trim();
        self.text = text.to_owned();
        if is_same {
            return Vec::new();
        }
        self.is_other = true;
        self.again(shown)
    }

    pub fn set_scope(&mut self, scope: Scope, shown: &Shown<'_>) -> Vec<Command> {
        if scope == self.scope_in(shown) || matches!(shown, Shown::Nothing) {
            return Vec::new();
        }
        self.scope = scope;
        self.is_other = true;
        self.again(shown)
    }

    /// Empties the field. The scope stays.
    pub fn clear(&mut self) -> Vec<Command> {
        let ended = self.stop();
        *self = Self {
            scope: self.scope,
            ..Self::default()
        };
        ended
    }

    /// Runs again when the shown place or its notes changed what is looked through.
    pub fn follow(&mut self, shown: &Shown<'_>) -> Vec<Command> {
        if self.is_on() && self.through.as_ref() != Some(&self.through(shown)) {
            self.again(shown)
        } else {
            Vec::new()
        }
    }

    /// Runs again when something failed. With `all` also a run without its answers: the binding of
    /// the library can have ended it.
    pub fn try_again(&mut self, all: bool, shown: &Shown<'_>) -> Vec<Command> {
        let has_failed = self.failed.contains(&true);
        if self.is_on() && (has_failed || all && self.asked.is_some()) {
            self.again(shown)
        } else {
            Vec::new()
        }
    }

    fn through(&self, shown: &Shown<'_>) -> Through {
        if self.scope_in(shown) == Scope::Everywhere {
            return Through::Everything;
        }
        match shown {
            Shown::Nothing => Through::Everything,
            Shown::Folder(path) => Through::Folder((*path).to_owned()),
            Shown::List { list, notes, error } => match notes {
                Some(notes) => {
                    let mut hash = DefaultHasher::new();
                    for note in notes {
                        (&note.summary().key, &note.summary().path).hash(&mut hash);
                    }
                    Through::List(*list, hash.finish())
                }
                None => Through::NoList(*list, error.is_some()),
            },
        }
    }

    /// Ends what waits and what runs.
    fn stop(&mut self) -> Vec<Command> {
        self.wait = None;
        self.waits_for_list = false;
        let ended = self.asked.take().map(|_| Command::EndSearch);
        ended.into_iter().collect()
    }

    fn has_other_rows(&mut self) {
        self.restarts |= std::mem::take(&mut self.is_other);
    }

    fn fails(&mut self, part: usize, why: &str) {
        self.failed[part] = true;
        self.error = Some(one_line(why, ERROR));
    }

    /// Waits for the next run. The names of a list follow at once, all other rows stay until their
    /// answer is there.
    pub fn again(&mut self, shown: &Shown<'_>) -> Vec<Command> {
        let ended = self.stop();
        self.through = Some(self.through(shown));
        if !self.is_on() {
            // What stands in the field can still have spaces.
            let text = std::mem::take(&mut self.text);
            self.clear();
            self.text = text;
            return ended;
        }
        if let (Scope::Here, Shown::List { notes, error, .. }) = (self.scope, shown) {
            self.has_other_rows();
            self.more = false;
            self.failed = [false; 2];
            self.error = None;
            let Some(notes) = notes else {
                self.names = Arc::default();
                self.notes = Arc::default();
                match error {
                    // It runs when the list comes after all.
                    Some(why) => {
                        self.fails(OF_NAMES, why);
                        self.fails(OF_TEXT, why);
                    }
                    None => self.waits_for_list = true,
                }
                return ended;
            };
            let text = self.text.trim();
            let named = notes.iter().map(|note| (note, &note.summary().path));
            let named = named.filter(|(_, path)| name_matches(name_of(path), text));
            let named = named.map(|(note, path)| FoundName {
                id: note.summary().key.clone(),
                path: path.clone(),
                from_server: false,
                folder: note.folder().to_owned(),
            });
            self.names = Arc::new(named.collect());
        }
        self.wait = Some(Wait::New);
        ended
    }

    /// Starts the run when its time has come.
    pub fn tick(&mut self, now_ms: u64, shown: &Shown<'_>) -> Vec<Command> {
        let last = now_ms.saturating_add(WAIT_MS);
        match self.wait {
            None => Vec::new(),
            Some(Wait::New) => {
                self.wait = Some(Wait::Until(last));
                Vec::new()
            }
            // Too far away when the clock was set back.
            Some(Wait::Until(due)) if due > now_ms && due <= last => Vec::new(),
            Some(Wait::Until(_)) => self.run(shown),
        }
    }

    fn run(&mut self, shown: &Shown<'_>) -> Vec<Command> {
        self.wait = None;
        self.failed = [false; 2];
        self.error = None;
        let run = Run::next();
        let text = self.text.trim().to_owned();
        let (is_list, under) = match (self.scope_in(shown), shown) {
            (Scope::Here, Shown::Folder(path)) => (false, Some((*path).to_owned())),
            (Scope::Here, Shown::List { .. }) => (true, None),
            _ => (false, None),
        };
        let mut commands = Vec::new();
        if !is_list {
            commands.push(Command::FindNames(FindAsk {
                run,
                text: text.clone(),
                under: under.clone(),
            }));
        }
        let wants_text = wants_text(&text);
        if wants_text {
            commands.push(Command::FindText(TextAsk { run, text, under }));
        } else {
            self.notes = Arc::default();
        }
        self.asked = Some(Asked {
            run,
            names: !is_list,
            text: wants_text,
        })
        .filter(|asked| asked.names || asked.text);
        commands
    }

    /// Whether an answer to this run counts.
    fn waits_for(&mut self, run: Run) -> Option<&mut Asked> {
        self.asked.as_mut().filter(|asked| asked.run == run)
    }

    fn answered(&mut self) {
        self.asked = self.asked.filter(|asked| asked.names || asked.text);
        self.has_other_rows();
    }

    /// True when something changed.
    pub fn found_names(&mut self, ask: &FindAsk, answer: Result<NamesRead, LibraryError>) -> bool {
        let Some(asked) = self.waits_for(ask.run).filter(|asked| asked.names) else {
            return false;
        };
        // The library binds again, and then this runs again.
        if matches!(answer, Err(LibraryError::Changed)) {
            return false;
        }
        asked.names = false;
        self.answered();
        match answer {
            Ok(read) => {
                self.names = Arc::new(read.names);
                self.more = read.more;
            }
            Err(why) => {
                self.names = Arc::default();
                self.more = false;
                self.fails(OF_NAMES, &why.to_string());
            }
        }
        true
    }

    /// True when something changed.
    pub fn found_text(
        &mut self,
        ask: &TextAsk,
        answer: Result<TextRead, String>,
        shown: &Shown<'_>,
        lists: &NotesLists,
    ) -> bool {
        let Some(asked) = self.waits_for(ask.run).filter(|asked| asked.text) else {
            return false;
        };
        asked.text = false;
        self.answered();
        let Ok(TextRead(mut notes)) = answer else {
            // The reason is of the program that searches and can have a path in it.
            self.notes = Arc::default();
            self.fails(OF_TEXT, NOT_SEARCHED);
            return true;
        };
        if let (Scope::Here, Shown::List { notes: listed, .. }) = (self.scope, shown) {
            let listed = listed.iter().flatten();
            let keys: HashSet<&str> = listed.map(|note| note.summary().key.as_str()).collect();
            notes.retain(|note| keys.contains(note.key.as_str()));
        }
        for note in &mut notes {
            // It was renamed or moved here, and the store does not know it yet.
            let path = lists.shown_path(&note.path);
            if path != note.path {
                note.title = note_title(path);
                note.folder = folder_label(path);
                note.path = path.to_owned();
            }
        }
        self.notes = Arc::new(notes);
        true
    }
}
