//! The search of the library: what is asked, when, and what was found.
//!
//! The names of a shown list of notes are looked through here at once, with every key. The names on
//! the server and the text of the notes are asked for [`WAIT_MS`] after the last key. Each search is a
//! run with a number of its own. An answer to an older run changes nothing, however late it comes.
//!
//! The rows show where the files are now: they follow a rename and a delete here at once, and the
//! notes also when a later run finds them where the store still has them.
//!
//! What is typed and what is found is private: `Debug` shows none of it.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;
use std::sync::Arc;

use notedown_app_core::library::{Entry, Found as FoundFiles, LibraryError, Plain};
use notedown_app_core::search::{ContentHit, MIN_CHARS, NOT_SEARCHED, wants_text};

use crate::command::{Command, FindAsk, Run, TextAsk};
use crate::marks;
use crate::notes_lists::{List, NoteRow, NotesLists, NotesRead};
use crate::paths::{folder_label, is_in, name_of, note_title};
use crate::place::{At, Block, Change, Place};
use crate::text::{ERROR, Handwriting, NAME, one_line};

/// How long the search waits after the last key before it asks the core.
pub const WAIT_MS: u64 = 200;
/// How many characters go into the search field.
pub const LONGEST: usize = 200;
/// The most characters of a found line. The core cuts it at 200 and puts "..." where it is cut.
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
}

/// What kind of place the window shows, as far as the search cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Where {
    List,
    Folder,
    /// The bin, or a folder of another account.
    Nothing,
}

impl Where {
    pub fn of(place: &Place) -> Self {
        match place.at() {
            At::New | At::All => Self::List,
            At::Folder(_) if !place.is_of_other_account() => Self::Folder,
            At::Folder(_) | At::Bin => Self::Nothing,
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
    /// Whether [`Scope::Here`] can be chosen. Else [`NOT_HERE`] says why.
    pub can_be_here: bool,
    /// The words on the switch, in the order of [`Scope::ALL`].
    pub labels: [&'static str; 2],
}

/// A file whose name holds the text.
#[derive(Clone, PartialEq, Eq)]
struct FoundFile {
    /// The path when it was found. The row keeps it when the file is renamed.
    id: String,
    /// The id of the server.
    entry: u64,
    path: String,
    folder: String,
}

/// The files whose names hold the text.
#[derive(Clone)]
enum Names {
    Server(Arc<Vec<FoundFile>>),
    /// The notes of a list, as indices into `read`.
    List {
        read: Arc<NotesRead>,
        which: Arc<Vec<u32>>,
    },
}

impl Default for Names {
    fn default() -> Self {
        Self::Server(Arc::default())
    }
}

/// One of [`Names`].
#[derive(Clone, Copy)]
pub(crate) struct FoundName<'a> {
    /// The key of a note of a list, else the path.
    pub id: &'a str,
    pub path: &'a str,
    pub folder: &'a str,
    /// The id of the server, when it is the one that found it. Then the path is of the server too, and
    /// not of the lists.
    pub entry: Option<u64>,
}

impl Names {
    fn len(&self) -> usize {
        match self {
            Self::Server(files) => files.len(),
            Self::List { which, .. } => which.len(),
        }
    }

    fn get(&self, index: usize) -> Option<FoundName<'_>> {
        Some(match self {
            Self::Server(files) => {
                let file = files.get(index)?;
                FoundName {
                    id: &file.id,
                    path: &file.path,
                    folder: &file.folder,
                    entry: Some(file.entry),
                }
            }
            Self::List { read, which } => {
                let note = read.notes().get(*which.get(index)? as usize)?;
                FoundName {
                    id: &note.summary().key,
                    path: &note.summary().path,
                    folder: note.folder(),
                    entry: None,
                }
            }
        })
    }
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

impl FoundNote {
    fn move_to(&mut self, path: String) {
        if name_of(&path) != name_of(&self.path) {
            self.title = note_title(&path);
        }
        self.folder = folder_label(&path);
        self.path = path;
    }
}

/// The names that the server has, ready for the rows. Make it on a worker.
#[derive(Clone)]
pub struct NamesRead {
    names: Vec<FoundFile>,
    more: bool,
}

impl NamesRead {
    pub fn new(found: FoundFiles) -> Self {
        let name = |entry: Entry| FoundFile {
            id: entry.path.clone(),
            entry: entry.id,
            folder: folder_label(&entry.path),
            path: entry.path,
        };
        Self {
            names: found.entries.into_iter().map(name).collect(),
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
pub struct TextRead(Vec<Arc<FoundNote>>);

impl TextRead {
    /// `query` is the one of the ask.
    pub fn new(hits: Vec<ContentHit>, query: &str) -> Self {
        let query = marks::words(query).into_iter();
        let query: HashSet<String> = query.map(|(_, word)| word).collect();
        let note = |hit: ContentHit| {
            let line = one_line(&hit.context, FOUND_LINE);
            let found = marks::words(&line).into_iter();
            let found = found.filter(|(_, word)| query.contains(word));
            Arc::new(FoundNote {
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
            })
        };
        Self(hits.into_iter().map(note).collect())
    }

    /// All texts that can show, for the fonts.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let notes = self.0.iter();
        notes.flat_map(|note| [&note.title, &note.folder, note.line.as_str()])
    }
}

/// A line between the rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Heading(&'static str),
    Text(&'static str),
    /// Why this part could not be searched. "Try Again" stands beside it.
    Error(String),
}

/// What was found, in the order of the rows: the names first, then the notes.
#[derive(Clone, Default)]
pub struct Found {
    names: Names,
    /// Another number for other names. A rename changes the files, but not the number.
    names_run: u64,
    /// What the names hold.
    named: Plain,
    notes: Arc<Vec<Arc<FoundNote>>>,
    /// The line below the names and the one below the notes.
    below: [Option<Line>; 2],
}

/// A step of the results from top to bottom.
pub(crate) enum Step {
    Line(Line),
    Name,
    Note,
}

impl Found {
    /// Whether the names are those of another run.
    pub(crate) fn has_other_names(&self, before: &Self) -> bool {
        self.names_run != before.names_run
    }

    pub(crate) fn len(&self) -> usize {
        self.names.len() + self.notes.len()
    }

    pub(crate) fn name(&self, index: usize) -> Option<FoundName<'_>> {
        self.names.get(index)
    }

    /// Where `name` holds what was searched for.
    pub(crate) fn marks_in(&self, name: &str) -> Vec<Range<usize>> {
        marks::in_name(name, &self.named)
    }

    pub(crate) fn note(&self, index: usize) -> Option<&FoundNote> {
        let note = self.notes.get(index.checked_sub(self.names.len())?);
        note.map(AsRef::as_ref)
    }

    pub(crate) fn steps(&self) -> impl Iterator<Item = Step> {
        let line = |line: &Option<Line>| line.clone().map(Step::Line);
        let heading = |text| std::iter::once(Step::Line(Line::Heading(text)));
        let names = (0..self.names.len()).map(|_| Step::Name);
        let notes = self.notes.iter().map(|_| Step::Note);
        heading(NAMES)
            .chain(names)
            .chain(line(&self.below[OF_NAMES]))
            .chain(heading(TEXTS))
            .chain(notes)
            .chain(line(&self.below[OF_TEXT]))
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

/// The notes of a list, as indices into the read of both.
pub(crate) struct ListNotes<'a> {
    read: &'a Arc<NotesRead>,
    which: Vec<u32>,
}

impl<'a> ListNotes<'a> {
    fn iter(&self) -> impl Iterator<Item = (u32, &'a NoteRow)> {
        let which = self.which.iter();
        which.filter_map(|index| Some((*index, self.read.notes().get(*index as usize)?)))
    }
}

/// What the window shows, with what [`Scope::Here`] looks through.
pub(crate) enum Shown<'a> {
    /// New or All notes, in the order of the core.
    List {
        list: List,
        notes: Option<ListNotes<'a>>,
        /// Why there are no notes.
        error: Option<&'a str>,
    },
    Folder(&'a str),
    /// The bin, or a folder of another account.
    Nothing,
}

impl<'a> Shown<'a> {
    pub fn new(place: &'a Place, lists: &'a NotesLists) -> Self {
        let list = match (Where::of(place), place.at()) {
            (Where::List, At::New) => List::New,
            (Where::List, _) => List::All,
            (Where::Folder, At::Folder(path)) => return Self::Folder(path),
            (Where::Folder | Where::Nothing, _) => return Self::Nothing,
        };
        // Which notes are new can be unknown although all notes are there.
        let read = lists.notes().filter(|_| lists.count(list).is_some());
        Self::List {
            list,
            notes: read.map(|read| ListNotes {
                read,
                which: lists.rows(list),
            }),
            error: lists.error(list),
        }
    }

    fn place(&self) -> Where {
        match self {
            Self::List { .. } => Where::List,
            Self::Folder(_) => Where::Folder,
            Self::Nothing => Where::Nothing,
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
    names: Names,
    names_run: u64,
    /// What `names` were searched for.
    named: Plain,
    more: bool,
    /// What the core answered, with the paths of the store as far as the lists know them.
    hits: Arc<Vec<Arc<FoundNote>>>,
    /// Those of `hits` that show, where they are now.
    notes: Arc<Vec<Arc<FoundNote>>>,
    /// The state of the lists that `notes` were made with. `None` when they must be made again.
    placed_at: Option<u64>,
    /// Why the names and the text could not be searched.
    failed: [Option<String>; 2],
}

const OF_NAMES: usize = 0;
const OF_TEXT: usize = 1;

impl Search {
    pub fn is_on(&self) -> bool {
        !self.text.trim().is_empty()
    }

    pub fn is_busy(&self) -> bool {
        self.wait.is_some() || self.asked.is_some() || self.waits_for_list
    }

    /// What stands in the field.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn view(&self, place: Where) -> SearchView<'_> {
        let here = match place {
            Where::List => "This list",
            Where::Folder | Where::Nothing => "This folder",
        };
        SearchView {
            text: &self.text,
            is_on: self.is_on(),
            is_busy: self.is_busy(),
            scope: self.scope_in(place),
            can_be_here: place != Where::Nothing,
            labels: [here, "Everywhere"],
        }
    }

    pub fn scope_in(&self, place: Where) -> Scope {
        match place {
            Where::Nothing => Scope::Everywhere,
            Where::List | Where::Folder => self.scope,
        }
    }

    /// What was found, for the rows.
    pub fn found(&self) -> Found {
        let below = |part: usize, is_empty: bool, text| {
            let nothing = (is_empty && !self.is_busy()).then_some(Line::Text(text));
            self.failed[part].clone().map(Line::Error).or(nothing)
        };
        let below_names = if self.more {
            Some(Line::Text(MORE_NAMES))
        } else {
            below(OF_NAMES, self.names.len() == 0, NO_NAMES)
        };
        let below_notes = if self.text.trim().chars().count() < MIN_CHARS {
            Some(Line::Text(TOO_SHORT))
        } else {
            below(OF_TEXT, self.notes.is_empty(), NO_TEXTS)
        };
        Found {
            names: self.names.clone(),
            names_run: self.names_run,
            named: self.named.clone(),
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
        // Only the text is new. What it looks through is known, and `follow` sees when that changes.
        let through = self.through.take();
        self.wait_again(through, shown)
    }

    pub fn set_scope(&mut self, scope: Scope, shown: &Shown<'_>) -> Vec<Command> {
        if scope == self.scope_in(shown.place()) || shown.place() == Where::Nothing {
            return Vec::new();
        }
        self.scope = scope;
        self.placed_at = None;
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
        let has_failed = self.failed.iter().any(Option::is_some);
        if self.is_on() && (has_failed || all && self.asked.is_some()) {
            self.again(shown)
        } else {
            Vec::new()
        }
    }

    fn through(&self, shown: &Shown<'_>) -> Through {
        if self.scope_in(shown.place()) == Scope::Everywhere {
            return Through::Everything;
        }
        match shown {
            Shown::Nothing => Through::Everything,
            Shown::Folder(path) => Through::Folder((*path).to_owned()),
            Shown::List { list, notes, error } => match notes {
                Some(notes) => {
                    let mut hash = DefaultHasher::new();
                    for (_, note) in notes.iter() {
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
        self.failed[part] = Some(one_line(why, ERROR));
    }

    fn has_hits(&mut self, hits: Vec<Arc<FoundNote>>) {
        self.hits = Arc::new(hits);
        self.placed_at = None;
    }

    /// Waits for the next run. The names of a list follow at once, all other rows stay until their
    /// answer is there. Only a text that is too short for the notes has none of them.
    pub fn again(&mut self, shown: &Shown<'_>) -> Vec<Command> {
        self.wait_again(None, shown)
    }

    /// `through` is what it looks through, when that is known.
    fn wait_again(&mut self, through: Option<Through>, shown: &Shown<'_>) -> Vec<Command> {
        let ended = self.stop();
        self.through = through.or_else(|| Some(self.through(shown)));
        if !self.is_on() {
            // What stands in the field can still have spaces.
            let text = std::mem::take(&mut self.text);
            self.clear();
            self.text = text;
            return ended;
        }
        let plain = Plain::new(self.text.trim());
        if !wants_text(self.text.trim()) {
            self.has_hits(Vec::new());
            self.failed[OF_TEXT] = None;
        }
        if let (Scope::Here, Shown::List { notes, error, .. }) = (self.scope, shown) {
            self.has_other_rows();
            self.names_run += 1;
            self.more = false;
            self.failed = Default::default();
            let Some(notes) = notes else {
                self.names = Names::default();
                self.has_hits(Vec::new());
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
            let named = notes.iter().filter(|(_, note)| note.plain().holds(&plain));
            self.names = Names::List {
                which: Arc::new(named.map(|(index, _)| index).collect()),
                read: notes.read.clone(),
            };
            self.named = plain;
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
        self.failed = Default::default();
        let run = Run::next();
        let text = self.text.trim().to_owned();
        let (is_list, under) = match (self.scope_in(shown.place()), shown) {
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

    /// The names were searched, or not. True when something changed.
    pub fn found_names(&mut self, ask: &FindAsk, answer: Result<NamesRead, LibraryError>) -> bool {
        // The library binds again, and then this runs again. When it does not, `not_ready` says so.
        if self.waits_for(ask.run).is_none() || matches!(answer, Err(LibraryError::Changed)) {
            return false;
        }
        let names = answer.map_err(|why| why.to_string());
        self.names_are(&ask.text, names)
    }

    /// The library is not there, so nobody answers for the names. `why` is what it says itself.
    pub fn not_ready(&mut self, why: &str) -> bool {
        self.names_are("", Err(why.to_owned()))
    }

    fn names_are(&mut self, text: &str, names: Result<NamesRead, String>) -> bool {
        let Some(asked) = self.asked.as_mut().filter(|asked| asked.names) else {
            return false;
        };
        asked.names = false;
        self.answered();
        self.names_run += 1;
        self.names = Names::default();
        self.named = Plain::new(text);
        self.more = false;
        match names {
            Ok(read) => {
                self.names = Names::Server(Arc::new(read.names));
                self.more = read.more;
            }
            Err(why) => self.fails(OF_NAMES, &why),
        }
        true
    }

    /// The text was searched, or not. True when something changed.
    pub fn found_text(&mut self, ask: &TextAsk, answer: Result<TextRead, String>) -> bool {
        let Some(asked) = self.waits_for(ask.run).filter(|asked| asked.text) else {
            return false;
        };
        asked.text = false;
        self.answered();
        match answer {
            Ok(TextRead(hits)) => self.has_hits(hits),
            Err(_) => {
                // The reason is of the program that searches and can have a path in it.
                self.has_hits(Vec::new());
                self.fails(OF_TEXT, NOT_SEARCHED);
            }
        }
        true
    }

    /// A file or a folder was renamed, moved or deleted here. The server knows it, but it was asked
    /// before. The notes follow the lists, see [`Search::place_notes`].
    pub fn follow_change(&mut self, change: &Change) {
        let Names::Server(files) = &mut self.names else {
            return;
        };
        if !files.iter().any(|file| is_in(&file.path, &change.from)) {
            return;
        }
        Arc::make_mut(files).retain_mut(|file| {
            let Some(path) = change.after(std::mem::take(&mut file.path)) else {
                return false;
            };
            file.folder = folder_label(&path);
            file.path = path;
            true
        });
    }

    /// The store has these notes at another path than when it was searched, or not any more. The lists
    /// say it only once, so the hits must know it until the next answer.
    pub fn store_has(&mut self, learned: Vec<(String, Option<String>)>) {
        if self.hits.is_empty() {
            return;
        }
        let learned: HashMap<_, _> = learned.into_iter().collect();
        let mut hits = Vec::clone(&self.hits);
        hits.retain_mut(|hit| match learned.get(&hit.key) {
            Some(Some(path)) => {
                Arc::make_mut(hit).move_to(path.clone());
                true
            }
            Some(None) => false,
            None => true,
        });
        self.has_hits(hits);
    }

    /// Puts the notes where they are now and leaves out those that were deleted here: the store does
    /// not know it yet.
    pub fn place_notes(&mut self, shown: &Shown<'_>, lists: &NotesLists) {
        self.placed_at = Some(lists.changes());
        if self.hits.is_empty() {
            self.notes = Arc::default();
            return;
        }
        let listed: Option<HashSet<&str>> = match (self.scope, shown) {
            (Scope::Here, Shown::List { notes, .. }) => {
                let notes = notes.iter().flat_map(ListNotes::iter);
                Some(notes.map(|(_, note)| &*note.summary().key).collect())
            }
            _ => None,
        };
        let folder = match (self.scope, shown) {
            (Scope::Here, Shown::Folder(folder)) => Some(*folder),
            _ => None,
        };
        let place = |note: &Arc<FoundNote>| {
            if listed
                .as_ref()
                .is_some_and(|keys| !keys.contains(&*note.key))
            {
                return None;
            }
            let path = lists.path_now(&note.key, &note.path)?;
            if folder.is_some_and(|folder| !is_in(&path, folder)) {
                return None;
            }
            if path == note.path {
                return Some(note.clone());
            }
            let mut note = FoundNote::clone(note);
            note.move_to(path);
            Some(Arc::new(note))
        };
        self.notes = Arc::new(self.hits.iter().filter_map(place).collect());
    }

    /// Whether the notes are where the lists have them now.
    pub fn is_placed(&self, lists: &NotesLists) -> bool {
        self.placed_at == Some(lists.changes())
    }
}
