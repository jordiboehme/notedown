//! Runs what the library window asks of the core, away from the thread that draws.
//!
//! A [`Worker`] lives as long as the window. It has a fixed number of threads, and all of them sleep
//! until there is something to do: nothing here looks at a clock.
//!
//! - One thread takes the commands in their order. It runs [`Command::Shown`] itself and hands on the
//!   others, so a command starts only after every `Shown` before it returned.
//! - [`LISTS`] threads list folders, [`AT_ONCE`] at once for the tree and the newest first. The folder
//!   of the list does not wait for them: see [`Folders`]. They can wait long for a server that does
//!   not answer, so the notes on this Mac have [`STORE`] threads of their own.
//! - [`SEARCHES`] threads look for names and as many look through the text of the notes. Each search has
//!   its number when the user asks, so an older one ends by itself, and of those that wait for a thread
//!   only the newest is left: see [`Newest`].
//! - [`OPENS`] threads read the open note and [`PAGES`] get the files of its pages, the newest first.
//!   What waits for a note that is closed, or for a page that is out of view, is dropped: see
//!   [`Waits`]. The end of such a call goes to the core in the order of the commands, because the
//!   same note can open again right after it.
//! - One thread makes the pictures of the pages.
//! - [`INFOS`] threads look for what "Info" shows. Only the newest ask counts.
//! - One thread takes the events of the core in their order.
//!
//! Every command with an answer gets one, also when its call panics or when nobody wants it any more.
//! The text of a panic can have a path or handwriting in it, so nobody sees it: see [`quiet_panics`].

use std::cell::Cell;
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, PoisonError};

use egui::{Context, ViewportId};
use notedown_app_core::actions::ShownListing;
use notedown_app_core::app::AppCore;
use notedown_app_core::info::{Info, Wanted};
use notedown_app_core::library::{
    Binding, Found, Key, LibraryError, LibraryEvent, LibraryState, Listed, StateView,
};
use notedown_app_core::name_order::places;
use notedown_app_core::notes::{NotesChanged, ReadLists};
use notedown_app_core::review::{NoteView, PAGE_DROPPED, REVIEW_CLOSED};
use notedown_app_core::search::ContentHit;
use notedown_app_model::command::{
    Command, DrawAsk, FindAsk, InfoAsk, LinesAsk, ListAsk, NotesAsk, OpenAsk, PageAsk, SeenAllAsk,
    TextAsk,
};
use notedown_app_model::library::{Library, News};
use notedown_app_model::listings::FolderRead;
use notedown_app_model::note::NoteRead;
use notedown_app_model::notes_lists::NotesRead;
use notedown_app_model::page_images::{Picture, Png};
use notedown_app_model::search::{NamesRead, TextRead};
use notedown_app_model::text::LINES;
use notedown_app_model::work::Heard;

use crate::{fonts, page_picture};

/// How many folders are listed at once before the tree has to wait.
const AT_ONCE: usize = 4;
/// The threads that list folders. The calls for folders that were left hold some of them until the
/// server answers.
pub const LISTS: usize = 3 * AT_ONCE;
/// How many calls read the notes on this Mac at once.
const STORE: usize = 2;
/// The threads that look for names, and as many that look through the text. An older search ends by
/// itself, but the call that it is in can hold its thread until the server or the program answers.
pub const SEARCHES: usize = 4;
/// The threads that read the open note. More than one, because a note that was closed can hold its
/// thread until the server answers.
pub const OPENS: usize = 3;
/// The threads that wait for the pages of a note. The core draws fewer of them at once.
pub const PAGES: usize = 4;
/// The threads for "Info". More than one, because a panel that was closed can hold its thread until the
/// server answers.
pub const INFOS: usize = 2;
/// All threads of a worker.
pub const THREADS: usize = 1 + LISTS + STORE + 2 * SEARCHES + OPENS + PAGES + 1 + INFOS + 1;

/// What the window needs of the core. Every call can block, and none is made on the thread that
/// draws.
pub trait Core: Send + Sync + 'static {
    /// The binding of the library now.
    fn binding(&self) -> Binding;
    fn state(&self) -> Option<StateView>;
    fn shown(&self, listings: &[ShownListing], bin: bool);
    fn list(&self, key: &Key, cursor: Option<&str>) -> Result<Listed, LibraryError>;
    fn read_notes(&self) -> Result<ReadLists, String>;
    fn seen(&self, key: &str) -> Result<(), String>;
    fn seen_all(&self) -> Result<(), String>;
    fn first_lines(&self, path: &str) -> Option<String>;
    /// A new search begins, and the walk of the one before ends. Only this and
    /// [`end_search`](Self::end_search) run on the thread that draws: they count and wait for
    /// nothing.
    fn begin_search(&self) -> u64;
    /// Nobody waits for this search any more. A newer one goes on.
    fn end_search(&self, number: u64);
    fn find_names(
        &self,
        number: u64,
        text: &str,
        under: Option<&str>,
    ) -> Result<Found, LibraryError>;
    fn find_text(
        &self,
        number: u64,
        query: &str,
        under: Option<&str>,
    ) -> Result<Vec<ContentHit>, String>;
    /// The note at `path`, with the text that the store has at `stored`.
    fn open_note(&self, path: &str, stored: Option<&str>) -> Result<NoteView, String>;
    /// Ends the calls for the note at `path`. This and [`drop_page`](Self::drop_page) wait for nothing.
    fn close_note(&self, path: &str);
    /// The open note at `from` is at `to` now. It waits for nothing.
    fn note_renamed(&self, from: &str, to: &str);
    /// The file of a page, from 0.
    fn page_png(&self, path: &str, index: usize) -> Result<Arc<[u8]>, String>;
    /// Ends the call for a page.
    fn drop_page(&self, path: &str, index: usize);
    /// What "Info" shows where the lists do not have it.
    fn info(&self, wanted: Wanted<'_>) -> Info;
}

impl Core for AppCore {
    fn binding(&self) -> Binding {
        self.library.binding()
    }

    fn state(&self) -> Option<StateView> {
        self.library.state()
    }

    fn shown(&self, listings: &[ShownListing], bin: bool) {
        self.library_shown(listings, bin);
    }

    fn list(&self, key: &Key, cursor: Option<&str>) -> Result<Listed, LibraryError> {
        self.library.list(&key.path, cursor, key.folders_only)
    }

    fn read_notes(&self) -> Result<ReadLists, String> {
        self.notes.read_lists()
    }

    fn seen(&self, key: &str) -> Result<(), String> {
        self.notes.seen(key)
    }

    fn seen_all(&self) -> Result<(), String> {
        self.notes.seen_all().map(|_| ())
    }

    fn first_lines(&self, path: &str) -> Option<String> {
        self.notes.first_lines(path, LINES)
    }

    fn begin_search(&self) -> u64 {
        self.searches.begin()
    }

    fn end_search(&self, number: u64) {
        if self.searches.is_current(number) {
            self.searches.begin();
        }
    }

    fn find_names(
        &self,
        number: u64,
        text: &str,
        under: Option<&str>,
    ) -> Result<Found, LibraryError> {
        self.find_names(number, text, under)
    }

    fn find_text(
        &self,
        number: u64,
        query: &str,
        under: Option<&str>,
    ) -> Result<Vec<ContentHit>, String> {
        self.notes_search(number, query, under)
    }

    fn open_note(&self, path: &str, stored: Option<&str>) -> Result<NoteView, String> {
        self.review.open_as(path, stored)
    }

    fn close_note(&self, path: &str) {
        self.review.close(path);
    }

    fn note_renamed(&self, from: &str, to: &str) {
        self.review.renamed(from, to);
    }

    fn page_png(&self, path: &str, index: usize) -> Result<Arc<[u8]>, String> {
        self.review.page_png(path, index)
    }

    fn drop_page(&self, path: &str, index: usize) {
        self.review.drop_page(path, index);
    }

    fn info(&self, wanted: Wanted<'_>) -> Info {
        self.info(wanted)
    }
}

/// What a worker found out, ready for the model.
#[derive(Debug)]
pub struct Answer(Finding);

enum Finding {
    State(Option<StateView>, Binding),
    News(News),
    Notes(NotesChanged),
    Listed(ListAsk, Result<FolderRead, LibraryError>),
    Read(NotesAsk, Result<NotesRead, String>),
    SeenAll(SeenAllAsk, Result<(), String>),
    Lines(LinesAsk, Option<String>),
    Names(FindAsk, Result<NamesRead, LibraryError>),
    Text(TextAsk, Result<TextRead, String>),
    Note(OpenAsk, Result<NoteRead, String>),
    Page(PageAsk, Result<Png, String>),
    Picture(DrawAsk, Result<Picture, String>),
    Info(InfoAsk, Info),
}

/// Without the texts: the text of a note, its pages and what a search found are private.
impl std::fmt::Debug for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::State(..) => "State",
            Self::News(_) => "News",
            Self::Notes(_) => "Notes",
            Self::Listed(..) => "Listed",
            Self::Read(..) => "Read",
            Self::SeenAll(..) => "SeenAll",
            Self::Lines(..) => "Lines",
            Self::Names(..) => "Names",
            Self::Text(..) => "Text",
            Self::Note(..) => "Note",
            Self::Page(..) => "Page",
            Self::Picture(..) => "Picture",
            Self::Info(..) => "Info",
        })
    }
}

impl Answer {
    /// Gives the answer to the model. What comes back has to be run too.
    #[must_use = "the next commands"]
    pub fn tell(self, library: &mut Library) -> Vec<Command> {
        match self.0 {
            Finding::State(state, binding) => library.first_state(state, &binding),
            Finding::News(news) => library.news(news),
            Finding::Notes(changed) => library.notes_changed(&changed),
            Finding::Listed(ask, answer) => library.listed(ask, answer),
            Finding::Read(ask, answer) => library.notes_read(ask, answer),
            Finding::SeenAll(ask, answer) => library.seen_all(ask, answer),
            Finding::Lines(ask, text) => library.first_lines(ask, text.as_deref()),
            Finding::Names(ask, answer) => library.found_names(ask, answer),
            Finding::Text(ask, answer) => library.found_text(ask, answer),
            Finding::Note(ask, answer) => library.note_read(ask, answer),
            Finding::Page(ask, answer) => library.page_file(ask, answer),
            Finding::Picture(ask, answer) => library.page_drawn(ask, answer),
            Finding::Info(ask, found) => library.info_read(ask, found),
        }
    }
}

enum Told {
    /// Asks for the state and the binding once. It stands in the row with the events, so an event
    /// before it is older.
    FirstState,
    Library(LibraryEvent),
    Notes(NotesChanged),
    End,
}

/// The way of the events from the core to the window that is open, and to the jobs of the app. Make
/// one for the app, before the core starts, and give a clone to its sink.
///
/// It never waits for a window. Without one the events for it are dropped: a window that opens reads
/// all it shows. The [`FileWorker`](crate::files::FileWorker) hears the library all the time.
#[derive(Clone, Default)]
pub struct Events {
    window: Arc<Mutex<Option<Ear>>>,
    files: Arc<Mutex<Option<Sender<Heard>>>>,
}

/// Where the events of one worker go in. The number tells the workers apart.
#[derive(Clone)]
struct Ear(u64, Sender<Told>);

impl Events {
    pub fn library(&self, event: LibraryEvent) {
        if let Some(files) = &*self.files.lock().unwrap_or_else(PoisonError::into_inner)
            && let Some(heard) = Heard::of(&event)
        {
            let _ = files.send(heard);
        }
        self.send(Told::Library(event));
    }

    pub fn notes(&self, changed: NotesChanged) {
        self.send(Told::Notes(changed));
    }

    fn send(&self, told: Told) {
        // Held only to put something into the channel, which has no limit.
        if let Some(Ear(_, to)) = &*self.lock() {
            let _ = to.send(told);
        }
    }

    /// From now on `files` gets all events of the library that are about files.
    pub(crate) fn listen(&self, files: Sender<Heard>) {
        *self.files.lock().unwrap_or_else(PoisonError::into_inner) = Some(files);
    }

    fn lock(&self) -> MutexGuard<'_, Option<Ear>> {
        self.window.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The threads of one window.
///
/// Dropping it ends them without waiting: what was asked before is still done, but no folder is listed
/// any more, and the answers go nowhere. So run the commands of `Library::close` first.
pub struct Worker {
    commands: Sender<Vec<Command>>,
    answers: Receiver<Answer>,
    events: Events,
    ear: Ear,
    /// Ends the threads that list folders.
    _folders: Lister,
    /// End the threads that read the note.
    _note: (EndWaits<OpenAsk>, EndWaits<PageAsk>),
    /// Ends those for "Info".
    _infos: EndWaits<InfoAsk>,
    searches: Searches,
}

impl Worker {
    /// Starts the threads, and asks for the state of the library after the events are on their way.
    /// Each answer wakes the window `viewport` of `ctx`. The error is a thread that the system did
    /// not give.
    pub fn start(
        core: Arc<dyn Core>,
        events: &Events,
        ctx: Context,
        viewport: ViewportId,
    ) -> Result<Self, String> {
        quiet_panics();
        let (answer, answers) = mpsc::channel();
        let desk = Desk {
            core,
            answer,
            ctx,
            viewport,
            look_up: fonts::ensure,
        };
        let folders = desk.listers()?;
        let store = desk.pool("store", STORE)?;
        let note = NoteWork {
            opens: desk.waiting("note", OPENS)?,
            pages: desk.waiting("pages", PAGES)?,
            pictures: desk.pool("pictures", 1)?,
        };
        let (opens, pages) = (note.opens.end(), note.pages.end());
        let infos = desk.waiting("info", INFOS)?;
        let end_infos = infos.end();
        let searches = Searches::start(desk.clone())?;
        let (commands, asked) = mpsc::channel::<Vec<Command>>();
        let (order, lists) = (desk.clone(), folders.0.clone());
        spawn("order", move || {
            for commands in asked {
                order.hand_on(commands, &lists, &store, &note, &infos);
            }
        })?;
        let (told, news) = mpsc::channel();
        spawn("events", move || {
            for told in news {
                if matches!(told, Told::End) {
                    break;
                }
                desk.hear(told);
            }
        })?;
        static LAST: AtomicU64 = AtomicU64::new(0);
        let ear = Ear(LAST.fetch_add(1, Ordering::Relaxed), told);
        *events.lock() = Some(ear.clone());
        let _ = ear.1.send(Told::FirstState);
        Ok(Self {
            commands,
            answers,
            events: events.clone(),
            ear,
            _folders: folders,
            _note: (opens, pages),
            _infos: end_infos,
            searches,
        })
    }

    /// Runs the commands in their order. It waits for nothing.
    pub fn run(&self, commands: impl IntoIterator<Item = Command>) {
        let commands = self.searches.take(commands);
        if !commands.is_empty() {
            let _ = self.commands.send(commands);
        }
    }

    /// The answers that are there. Take them at the start of each frame.
    pub fn answers(&self) -> impl Iterator<Item = Answer> {
        self.answers.try_iter()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let Ear(own, told) = &self.ear;
        let mut now = self.events.lock();
        // A window that opened meanwhile keeps its events.
        now.take_if(|ear| ear.0 == *own);
        let _ = told.send(Told::End);
    }
}

/// The folders that wait to be listed.
///
/// A silent server holds each call for a long time. So a call for a folder that was left does not
/// count: another one can start at once, as long as there is a thread. And of what waits the newest
/// goes first, because a person looks at what was opened last. The folder of the list is the one
/// that was clicked: it starts as soon as there is a thread, however many folders of the tree are
/// asked for.
#[derive(Default)]
struct Folders {
    row: Mutex<Row>,
    changed: Condvar,
}

#[derive(Default)]
struct Row {
    /// The newest at the end.
    waiting: Vec<ListAsk>,
    /// The calls that run for a folder that is still wanted, each with its number.
    running: Vec<(u64, Key)>,
    last: u64,
    closed: bool,
}

impl Row {
    /// Takes the ask that is next, if one can start now.
    fn take(&mut self) -> Option<ListAsk> {
        let of_list = self.waiting.iter().rposition(|ask| !ask.key().folders_only);
        match of_list {
            Some(at) => Some(self.waiting.remove(at)),
            None if self.running.len() < AT_ONCE => self.waiting.pop(),
            None => None,
        }
    }

    /// Forgets what is not wanted, and gives what waited of it.
    fn keep(&mut self, wanted: impl Fn(&Key) -> bool) -> Vec<ListAsk> {
        self.running.retain(|(_, key)| wanted(key));
        self.waiting
            .extract_if(.., |ask| !wanted(ask.key()))
            .collect()
    }
}

impl Folders {
    fn row(&self) -> MutexGuard<'_, Row> {
        self.row.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Only these are shown now. Gives the asks that are dropped.
    #[must_use = "each needs its answer"]
    fn shown(&self, listings: &[ShownListing]) -> Vec<ListAsk> {
        let is_shown = |key: &Key| {
            let mut all = listings.iter();
            all.any(|one| one.path == key.path && one.folders_only == key.folders_only)
        };
        let dropped = self.row().keep(is_shown);
        self.changed.notify_all();
        dropped
    }

    /// Lists these too. The model asks for a folder again only when it forgot the ask of before, so
    /// that one is dropped.
    #[must_use = "each needs its answer"]
    fn add(&self, asks: Vec<ListAsk>) -> Vec<ListAsk> {
        let keys: BTreeSet<_> = asks.iter().map(|ask| ask.key().clone()).collect();
        let mut row = self.row();
        let dropped = row.keep(|key| !keys.contains(key));
        row.waiting.extend(asks);
        drop(row);
        self.changed.notify_all();
        dropped
    }

    /// Waits for the next one. `None` when the window is closed.
    fn next(&self) -> Option<(u64, ListAsk)> {
        let mut row = self.row();
        loop {
            if row.closed {
                return None;
            }
            if let Some(ask) = row.take() {
                row.last += 1;
                let number = row.last;
                row.running.push((number, ask.key().clone()));
                return Some((number, ask));
            }
            row = self
                .changed
                .wait(row)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn done(&self, number: u64) {
        self.row().running.retain(|(running, _)| *running != number);
        self.changed.notify_all();
    }
}

/// Its threads end with it, and no folder is listed any more.
struct Lister(Arc<Folders>);

impl Drop for Lister {
    fn drop(&mut self) {
        self.0.row().closed = true;
        self.0.changed.notify_all();
    }
}

/// The newest thing that waits for a thread.
struct Newest<T> {
    /// The number of its search, and `true` when nothing comes any more.
    waiting: Mutex<(Option<(u64, T)>, bool)>,
    changed: Condvar,
}

impl<T> Default for Newest<T> {
    fn default() -> Self {
        Self {
            waiting: Mutex::new((None, false)),
            changed: Condvar::new(),
        }
    }
}

impl<T> Newest<T> {
    fn lock(&self) -> MutexGuard<'_, (Option<(u64, T)>, bool)> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Gives the one that waited until now.
    #[must_use = "it needs its answer"]
    fn put(&self, next: Option<(u64, T)>) -> Option<T> {
        let before = std::mem::replace(&mut self.lock().0, next);
        self.changed.notify_one();
        before.map(|(_, ask)| ask)
    }

    /// Waits for the next one. `None` when the window is closed.
    fn next(&self) -> Option<(u64, T)> {
        let mut waiting = self.lock();
        loop {
            if waiting.1 {
                return None;
            }
            if let Some(next) = waiting.0.take() {
                return Some(next);
            }
            waiting = self
                .changed
                .wait(waiting)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn close(&self) {
        self.lock().1 = true;
        self.changed.notify_all();
    }
}

/// What waits for a thread and can be dropped until then. The newest goes first.
struct Waits<T>(Arc<(Mutex<Waiting<T>>, Condvar)>);

struct Waiting<T> {
    asks: Vec<T>,
    closed: bool,
}

impl<T> Default for Waits<T> {
    fn default() -> Self {
        let none = Waiting {
            asks: Vec::new(),
            closed: false,
        };
        Self(Arc::new((Mutex::new(none), Condvar::new())))
    }
}

impl<T> Clone for Waits<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Waits<T> {
    fn lock(&self) -> MutexGuard<'_, Waiting<T>> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, asks: impl IntoIterator<Item = T>) {
        self.lock().asks.extend(asks);
        self.0.1.notify_all();
    }

    /// Takes these out, before a thread gets them.
    #[must_use = "each needs its answer"]
    fn take(&self, is_one: impl Fn(&T) -> bool) -> Vec<T> {
        let mut waiting = self.lock();
        waiting.asks.extract_if(.., |ask| is_one(ask)).collect()
    }

    /// Waits for the next one. `None` when the window is closed.
    fn next(&self) -> Option<T> {
        let mut waiting = self.lock();
        loop {
            if waiting.closed {
                return None;
            }
            if let Some(ask) = waiting.asks.pop() {
                return Some(ask);
            }
            let next = self.0.1.wait(waiting);
            waiting = next.unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn end(&self) -> EndWaits<T> {
        EndWaits(self.clone())
    }
}

/// Its threads end with it.
struct EndWaits<T>(Waits<T>);

impl<T> Drop for EndWaits<T> {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.0.1.notify_all();
    }
}

/// An ask that [`Waits`] can hold.
trait Ask: Send + 'static {
    fn command(self) -> Command;
}

impl Ask for OpenAsk {
    fn command(self) -> Command {
        Command::OpenNote(self)
    }
}

impl Ask for PageAsk {
    fn command(self) -> Command {
        Command::PageFile(self)
    }
}

impl Ask for InfoAsk {
    fn command(self) -> Command {
        Command::ReadInfo(self)
    }
}

/// The threads for the open note.
struct NoteWork {
    opens: Waits<OpenAsk>,
    pages: Waits<PageAsk>,
    pictures: Sender<Command>,
}

/// The searches of a window. Its threads end with it, and so does the search that still runs.
struct Searches {
    desk: Desk,
    /// The number of the last search.
    last: Cell<Option<u64>>,
    names: Arc<Newest<FindAsk>>,
    text: Arc<Newest<TextAsk>>,
}

impl Searches {
    fn start(desk: Desk) -> Result<Self, String> {
        // Made first, so that an error below ends the threads that are there.
        let searches = Self {
            desk,
            last: Cell::new(None),
            names: Arc::default(),
            text: Arc::default(),
        };
        for _ in 0..SEARCHES {
            let (desk, names) = (searches.desk.clone(), searches.names.clone());
            spawn("names", move || {
                while let Some((number, ask)) = names.next() {
                    desk.find_names(number, ask);
                }
            })?;
            let (desk, text) = (searches.desk.clone(), searches.text.clone());
            spawn("text", move || {
                while let Some((number, ask)) = text.next() {
                    desk.find_text(number, ask);
                }
            })?;
        }
        Ok(searches)
    }

    /// Takes the commands of a search, on the thread that draws, and gives back all others. The
    /// commands that come together are of one search.
    fn take(&self, commands: impl IntoIterator<Item = Command>) -> Vec<Command> {
        let of_now = Cell::new(None);
        let begin = || {
            let number = of_now.get();
            let number = number.unwrap_or_else(|| self.desk.core.begin_search());
            of_now.set(Some(number));
            self.last.set(Some(number));
            number
        };
        let mut others = Vec::new();
        for command in commands {
            match command {
                Command::FindNames(ask) => self.drop_names(self.names.put(Some((begin(), ask)))),
                Command::FindText(ask) => self.drop_text(self.text.put(Some((begin(), ask)))),
                Command::EndSearch => {
                    self.end();
                    of_now.set(None);
                    self.drop_names(self.names.put(None));
                    self.drop_text(self.text.put(None));
                }
                other => others.push(other),
            }
        }
        others
    }

    fn end(&self) {
        if let Some(number) = self.last.take() {
            self.desk.core.end_search(number);
        }
    }

    /// Answers an ask that nobody waits for any more, as [`Desk::drop_asks`] does.
    fn drop_names(&self, ask: Option<FindAsk>) {
        if let Some(ask) = ask {
            let answer = Err(ask.failed());
            self.desk.say(Finding::Names(ask, answer));
        }
    }

    fn drop_text(&self, ask: Option<TextAsk>) {
        if let Some(ask) = ask {
            let answer = Err(ask.failed());
            self.desk.say(Finding::Text(ask, answer));
        }
    }
}

impl Drop for Searches {
    fn drop(&mut self) {
        self.names.close();
        self.text.close();
        self.end();
    }
}

/// What every thread has.
#[derive(Clone)]
struct Desk {
    core: Arc<dyn Core>,
    answer: Sender<Answer>,
    ctx: Context,
    viewport: ViewportId,
    /// Finds the fonts for a text.
    look_up: fn(&Context, &str),
}

impl Desk {
    /// Runs or hands on what the model asked for in one go.
    fn hand_on(
        &self,
        commands: Vec<Command>,
        folders: &Folders,
        store: &Sender<Command>,
        note: &NoteWork,
        infos: &Waits<InfoAsk>,
    ) {
        let mut asks = Vec::new();
        let mut pages = Vec::new();
        for command in commands {
            match command {
                Command::Shown { listings, bin } => {
                    // Asked for before this one, so they may be gone with it.
                    self.drop_asks(folders.add(std::mem::take(&mut asks)));
                    self.drop_asks(folders.shown(&listings));
                    attempt(|| self.core.shown(&listings, bin));
                }
                // Together, so that the newest goes first and not the one that is here first.
                Command::List(ask) => asks.push(ask),
                Command::OpenNote(ask) => note.opens.add([ask]),
                Command::PageFile(ask) => pages.push(ask),
                Command::CloseNote { ref path } => {
                    let of_it = |ask: &PageAsk| ask.path() == path;
                    self.drop_pages(note.pages.take(of_it), REVIEW_CLOSED);
                    for ask in note.opens.take(|ask| ask.path() == path) {
                        self.say(Finding::Note(ask, Err(REVIEW_CLOSED.to_owned())));
                    }
                    self.run(command);
                }
                Command::NoteRenamed { .. } => self.run(command),
                Command::DropPage { ref path, index } => {
                    let is_it = |ask: &PageAsk| ask.path() == path && ask.index() == index;
                    self.drop_pages(note.pages.take(is_it), PAGE_DROPPED);
                    self.run(command);
                }
                Command::DrawPage(_) => {
                    let _ = note.pictures.send(command);
                }
                Command::ReadInfo(ask) => {
                    for ask in infos.take(|_| true) {
                        let found = ask.failed();
                        self.say(Finding::Info(ask, found));
                    }
                    infos.add([ask]);
                }
                other => {
                    let _ = store.send(other);
                }
            }
        }
        self.drop_asks(folders.add(asks));
        // The newest is the last one, and the model says first what it wants first.
        note.pages.add(pages.into_iter().rev());
    }

    fn drop_pages(&self, asks: Vec<PageAsk>, why: &str) {
        for ask in asks {
            self.say(Finding::Page(ask, Err(why.to_owned())));
        }
    }

    /// Answers what nobody waits for any more. The model forgot these asks, so the answer changes
    /// nothing there, and the folder is asked for again when it is shown again.
    fn drop_asks(&self, asks: Vec<ListAsk>) {
        for ask in asks {
            let answer = Err(ask.failed());
            self.say(Finding::Listed(ask, answer));
        }
    }

    /// The threads that list folders.
    fn listers(&self) -> Result<Lister, String> {
        let folders = Lister(Arc::default());
        for _ in 0..LISTS {
            let (desk, folders) = (self.clone(), folders.0.clone());
            spawn("lists", move || {
                while let Some((number, ask)) = folders.next() {
                    desk.run(Command::List(ask));
                    folders.done(number);
                }
            })?;
        }
        Ok(folders)
    }

    /// `count` threads that take the newest ask as soon as they are free.
    fn waiting<T: Ask>(&self, name: &str, count: usize) -> Result<Waits<T>, String> {
        let wanted = Waits::<T>::default();
        for _ in 0..count {
            let (desk, wanted) = (self.clone(), wanted.clone());
            spawn(name, move || {
                while let Some(ask) = wanted.next() {
                    desk.run(ask.command());
                }
            })?;
        }
        Ok(wanted)
    }

    /// `count` threads that take the next command as soon as they are free.
    fn pool(&self, name: &str, count: usize) -> Result<Sender<Command>, String> {
        let (send, asked) = mpsc::channel();
        let asked = Arc::new(Mutex::new(asked));
        for _ in 0..count {
            let (desk, asked) = (self.clone(), asked.clone());
            spawn(name, move || {
                loop {
                    let next = asked.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok(command) = next else { break };
                    desk.run(command);
                }
            })?;
        }
        Ok(send)
    }

    fn say(&self, found: Finding) {
        if self.answer.send(Answer(found)).is_ok() {
            self.ctx.request_repaint_of(self.viewport);
        }
    }

    fn run(&self, command: Command) {
        let core = &*self.core;
        match command {
            Command::Shown { listings, bin } => {
                attempt(|| core.shown(&listings, bin));
            }
            Command::List(ask) => {
                let answer = attempt(|| {
                    let listed = core.list(ask.key(), ask.cursor())?;
                    let read = FolderRead::new(listed, &places);
                    self.fonts(read.texts());
                    Ok(read)
                });
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                self.say(Finding::Listed(ask, answer));
            }
            Command::ReadNotes(ask) => {
                let answer = attempt(|| {
                    let read = NotesRead::new(core.read_notes()?, ask.paths(), &places);
                    self.fonts(read.texts());
                    Ok(read)
                });
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                self.say(Finding::Read(ask, answer));
            }
            Command::Seen { key } => {
                if let Some(Err(why)) = attempt(|| core.seen(&key)) {
                    eprintln!("notedown: a note was not marked as seen: {why}");
                }
            }
            Command::SeenAll(ask) => {
                let answer = attempt(|| core.seen_all());
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                self.say(Finding::SeenAll(ask, answer));
            }
            Command::FirstLines(ask) => {
                let answer = attempt(|| {
                    let text = core.first_lines(ask.path());
                    self.fonts(text.as_deref().into_iter());
                    text
                });
                let answer = answer.unwrap_or_else(|| ask.failed().map(str::to_owned));
                self.say(Finding::Lines(ask, answer));
            }
            // `Worker::run` keeps them for the threads of the search.
            Command::FindNames(_) | Command::FindText(_) | Command::EndSearch => {}
            Command::OpenNote(ask) => {
                let answer = attempt(|| {
                    let read = NoteRead::new(core.open_note(ask.path(), ask.stored())?);
                    self.fonts(std::iter::once(read.title()).chain(read.texts()));
                    Ok(read)
                });
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                self.say(Finding::Note(ask, answer));
            }
            Command::PageFile(ask) => {
                let answer = attempt(|| core.page_png(ask.path(), ask.index()).map(Png::new));
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                self.say(Finding::Page(ask, answer));
            }
            Command::DrawPage(ask) => {
                let made =
                    attempt(|| page_picture::make(ask.png().bytes(), ask.size(), ask.limit()));
                let answer = made.flatten().ok_or_else(|| ask.failed());
                self.say(Finding::Picture(ask, answer));
            }
            Command::CloseNote { path } => {
                attempt(|| core.close_note(&path));
            }
            Command::NoteRenamed { from, to } => {
                attempt(|| core.note_renamed(&from, &to));
            }
            Command::DropPage { path, index } => {
                attempt(|| core.drop_page(&path, index));
            }
            Command::ReadInfo(ask) => {
                let found = attempt(|| core.info(ask.wanted()));
                let found = found.unwrap_or_else(|| ask.failed());
                self.say(Finding::Info(ask, found));
            }
        }
    }

    fn find_names(&self, number: u64, ask: FindAsk) {
        let answer = attempt(|| {
            let read = NamesRead::new(self.core.find_names(number, ask.text(), ask.under())?);
            self.fonts(read.texts());
            Ok(read)
        });
        let answer = answer.unwrap_or_else(|| Err(ask.failed()));
        self.say(Finding::Names(ask, answer));
    }

    fn find_text(&self, number: u64, ask: TextAsk) {
        let answer = attempt(|| {
            let hits = self.core.find_text(number, ask.text(), ask.under())?;
            let read = TextRead::new(hits, ask.text());
            self.fonts(read.texts());
            Ok(read)
        });
        let answer = answer.unwrap_or_else(|| Err(ask.failed()));
        self.say(Finding::Text(ask, answer));
    }

    /// Tells the model what the core says.
    ///
    /// Why there is no state is told also after a panic. Another event is lost then. The next one
    /// for the same folder has all of it again.
    fn hear(&self, told: Told) {
        let found = match told {
            Told::FirstState => {
                let state = attempt(|| self.core.state()).or_else(|| attempt(|| self.core.state()));
                let binding = attempt(|| self.core.binding()).unwrap_or_default();
                let state = state.unwrap_or_else(|| Some(no_state()));
                Some(Finding::State(state, binding))
            }
            Told::Library(event) => attempt(|| {
                let news = News::of(event, &places);
                if let News::Folder { read, .. } = &news {
                    self.fonts(read.texts());
                }
                Finding::News(news)
            }),
            Told::Notes(changed) => Some(Finding::Notes(changed)),
            Told::End => None,
        };
        if let Some(found) = found {
            self.say(found);
        }
    }

    /// Without its fonts a text still shows: egui looks for them when it draws. So a panic here takes
    /// nothing else with it.
    fn fonts<'a>(&self, texts: impl Iterator<Item = &'a str>) {
        attempt(|| {
            for text in texts {
                (self.look_up)(&self.ctx, text);
            }
        });
    }
}

/// The state when the core cannot say it. No page of Settings helps, so there is no button: the name
/// of none is empty.
fn no_state() -> StateView {
    const TEXT: &str =
        "Notedown could not look at the library. Close this window and open it again.";
    StateView {
        page: Some(String::new()),
        ..StateView::with_text(LibraryState::Unreachable, TEXT)
    }
}

thread_local! {
    static IS_WORKER: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), String> {
    std::thread::Builder::new()
        .name(format!("library {name}"))
        .spawn(move || {
            IS_WORKER.set(true);
            work();
        })
        .map(|_| ())
        .map_err(|why| format!("Notedown could not start a thread: {why}"))
}

/// `None` after a panic.
pub(crate) fn attempt<T>(call: impl FnOnce() -> T) -> Option<T> {
    // What the call held is dropped, and the core heals its locks itself.
    catch_unwind(AssertUnwindSafe(call)).ok()
}

/// For what macOS calls: with a panic the app ends. AppKit could go on, and the app would stand there half
/// done.
pub(crate) fn or_end<T>(call: impl FnOnce() -> T) -> T {
    attempt(call).unwrap_or_else(|| std::process::abort())
}

static QUIETS_ALL: AtomicBool = AtomicBool::new(false);

/// From now on no panic of any thread writes its text to the log. For the app itself: the thread that draws
/// has the text of the notes too.
pub(crate) fn quiet_all_panics() {
    QUIETS_ALL.store(true, Ordering::SeqCst);
    quiet_panics();
}

/// Rust writes the text of each panic to the log. For the threads of a worker only the place in our
/// code is written. All other threads keep what was there before, until [`quiet_all_panics`].
pub(crate) fn quiet_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            if !IS_WORKER.get() && !QUIETS_ALL.load(Ordering::SeqCst) {
                before(panic);
            } else if let Some(at) = panic.location() {
                let part = if IS_WORKER.get() {
                    " in the library"
                } else {
                    ""
                };
                eprintln!("notedown: an error{part} at {}:{}", at.file(), at.line());
            }
        }));
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use notedown_app_core::library::{Entry, EntryKind, FolderState};
    use notedown_app_core::review::{BlockView, PageState, PageView};
    use notedown_app_model::library::Memory;

    use super::*;

    /// What the process below ends with after an abort.
    const ABORTED: i32 = 86;

    /// From now on an abort ends the process with [`ABORTED`]. It is still a real one: only its signal calls
    /// this. But macOS writes no crash report, which would stay on the Mac of whoever runs the tests.
    fn abort_without_a_report() {
        const SIGABRT: i32 = 6;
        unsafe extern "C" {
            fn signal(number: i32, handler: extern "C" fn(i32)) -> usize;
            fn _exit(code: i32) -> !;
        }
        extern "C" fn ends(_: i32) {
            // SAFETY: it takes any code, and a handler of a signal may call it.
            unsafe { _exit(ABORTED) }
        }
        // SAFETY: the handler has the type that signal.h wants, and lives as long as the program.
        unsafe { signal(SIGABRT, ends) };
    }

    /// Both change the whole process, so the test below runs this in one of its own.
    #[test]
    #[ignore = "the test below runs it"]
    fn panics_as_in_the_app() {
        abort_without_a_report();
        quiet_all_panics();
        let words = "the words of a note";
        let on_thread = std::thread::spawn(move || panic!("{words}"));
        assert!(on_thread.join().is_err());
        // As AppKit could do it.
        let _ = attempt(|| or_end(|| panic!("{words}")));
        println!("it went on");
    }

    #[test]
    fn a_panic_ends_the_app_and_tells_only_its_place() {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "worker::tests::panics_as_in_the_app",
                "--ignored",
                "--nocapture",
            ])
            .output()
            .unwrap();
        let said = String::from_utf8([run.stdout, run.stderr].concat()).unwrap();
        assert!(!said.contains("words of a note"), "{said}");
        assert_eq!(said.matches("worker.rs:").count(), 2, "{said}");
        assert!(!said.contains("it went on"), "{said}");
        assert_eq!(run.status.code(), Some(ABORTED), "{said}");
    }

    /// A core that nobody asks for anything but a note.
    struct Silent;

    impl Core for Silent {
        fn binding(&self) -> Binding {
            unreachable!()
        }

        fn state(&self) -> Option<StateView> {
            unreachable!()
        }

        fn shown(&self, _listings: &[ShownListing], _bin: bool) {
            unreachable!()
        }

        fn list(&self, _key: &Key, _cursor: Option<&str>) -> Result<Listed, LibraryError> {
            unreachable!()
        }

        fn read_notes(&self) -> Result<ReadLists, String> {
            unreachable!()
        }

        fn seen(&self, _key: &str) -> Result<(), String> {
            unreachable!()
        }

        fn seen_all(&self) -> Result<(), String> {
            unreachable!()
        }

        fn first_lines(&self, _path: &str) -> Option<String> {
            unreachable!()
        }

        fn begin_search(&self) -> u64 {
            unreachable!()
        }

        fn end_search(&self, _number: u64) {
            unreachable!()
        }

        fn find_names(
            &self,
            _number: u64,
            _text: &str,
            _under: Option<&str>,
        ) -> Result<Found, LibraryError> {
            unreachable!()
        }

        fn find_text(
            &self,
            _number: u64,
            _query: &str,
            _under: Option<&str>,
        ) -> Result<Vec<ContentHit>, String> {
            unreachable!()
        }

        fn open_note(&self, path: &str, _stored: Option<&str>) -> Result<NoteView, String> {
            let page = PageView {
                index: 0,
                page_id: "P1".to_owned(),
                state: PageState::Done,
                markdown: String::new(),
                blocks: vec![BlockView {
                    id: "b1".to_owned(),
                    text: "会議".to_owned(),
                }],
                landscape: false,
            };
            Ok(NoteView {
                key: None,
                md5: None,
                path: path.to_owned(),
                title: "日記".to_owned(),
                catching_up: false,
                pages: vec![page],
            })
        }

        fn close_note(&self, _path: &str) {
            unreachable!()
        }

        fn note_renamed(&self, _from: &str, _to: &str) {
            unreachable!()
        }

        fn page_png(&self, _path: &str, _index: usize) -> Result<Arc<[u8]>, String> {
            unreachable!()
        }

        fn drop_page(&self, _path: &str, _index: usize) {
            unreachable!()
        }

        fn info(&self, _wanted: Wanted<'_>) -> Info {
            unreachable!()
        }
    }

    fn desk(look_up: fn(&Context, &str)) -> (Desk, Receiver<Answer>) {
        let (answer, answers) = mpsc::channel();
        let desk = Desk {
            core: Arc::new(Silent),
            answer,
            ctx: Context::default(),
            viewport: ViewportId::ROOT,
            look_up,
        };
        (desk, answers)
    }

    /// Else the thread that draws would look for them.
    #[test]
    fn a_note_comes_with_the_fonts_of_its_title_and_its_text() {
        thread_local! {
            static ASKED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        }
        let (desk, answers) = desk(|_, text| ASKED.with_borrow_mut(|all| all.push(text.into())));
        let memory = Memory {
            account: Some("me".to_owned()),
            note: Some("INBOX/a.note".to_owned()),
            ..Memory::default()
        };
        let (_, commands) = Library::new(memory, Some("me"), true);
        for command in commands {
            if matches!(command, Command::OpenNote(_)) {
                desk.run(command);
            }
        }
        let note = answers.try_iter().next().map(|answer| answer.0);
        assert!(matches!(note, Some(Finding::Note(_, Ok(_)))));
        assert_eq!(ASKED.take(), ["日記", "会議"]);
    }

    #[test]
    fn a_folder_comes_also_when_its_fonts_fail() {
        let (desk, answers) = desk(|_, _| panic!("no fonts"));
        let entry = Entry {
            id: 1,
            path: "INBOX/会議.pdf".to_owned(),
            name: "会議.pdf".to_owned(),
            kind: EntryKind::File,
            size: None,
            md5: None,
            mtime_ms: 0,
            writable: true,
        };
        let folder = FolderState {
            path: "INBOX".to_owned(),
            entries: vec![entry],
            complete: true,
            loading: false,
            error: None,
            generation: 1,
        };
        desk.hear(Told::Library(LibraryEvent::Folder {
            folder,
            folders_only: false,
            next: None,
            revision: 1,
        }));
        let news = answers.try_iter().next().map(|answer| answer.0);
        assert!(matches!(news, Some(Finding::News(News::Folder { .. }))));
    }
}
