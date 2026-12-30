//! Runs what the library window asks of the core, away from the thread that draws.
//!
//! A [`Worker`] lives as long as the window. It has a fixed number of threads, and all of them sleep
//! until there is something to do: nothing here looks at a clock.
//!
//! - One thread takes the commands in their order. It runs [`Command::Shown`] itself and hands on the
//!   others, so a command starts only after every `Shown` before it returned.
//! - [`SERVER`] threads list folders. They can wait long for a server that does not answer, so the
//!   notes on this Mac have [`STORE`] threads of their own.
//! - One thread takes the events of the core in their order.
//!
//! Every command with an answer gets one, also when its call panics. The text of a panic can have a
//! path or handwriting in it, so nobody sees it: see [`quiet_panics`].

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};

use egui::{Context, ViewportId};
use notedown_app_core::actions::ShownListing;
use notedown_app_core::app::AppCore;
use notedown_app_core::library::{Key, LibraryError, LibraryEvent, Listed, StateView};
use notedown_app_core::name_order::places;
use notedown_app_core::notes::{NotesChanged, ReadLists};
use notedown_app_core::token::token_key;
use notedown_app_model::command::{Command, LinesAsk, ListAsk, NotesAsk, SeenAllAsk};
use notedown_app_model::library::{Library, News};
use notedown_app_model::listings::FolderRead;
use notedown_app_model::notes_lists::NotesRead;
use notedown_app_model::text::LINES;

use crate::fonts;

/// How many folders are listed at once.
const SERVER: usize = 4;
/// How many calls read the notes on this Mac at once.
const STORE: usize = 2;
/// All threads of a worker.
pub const THREADS: usize = 1 + SERVER + STORE + 1;

/// What the window needs of the core. Every call can block, and none is made on the thread that
/// draws.
pub trait Core: Send + Sync + 'static {
    /// The key of the account now, as `token_key` makes it.
    fn account(&self) -> Option<String>;
    fn state(&self) -> Option<StateView>;
    fn shown(&self, listings: &[ShownListing], bin: bool);
    fn list(&self, key: &Key, cursor: Option<&str>) -> Result<Listed, LibraryError>;
    fn read_notes(&self) -> Result<ReadLists, String>;
    fn seen(&self, key: &str) -> Result<(), String>;
    fn seen_all(&self) -> Result<(), String>;
    fn first_lines(&self, path: &str) -> Option<String>;
}

impl Core for AppCore {
    fn account(&self) -> Option<String> {
        token_key(&self.config.current())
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
}

/// What a worker found out, ready for the model.
#[derive(Debug)]
pub struct Answer(Found);

enum Found {
    State(Option<StateView>),
    News(News),
    Notes(NotesChanged),
    Listed(ListAsk, Result<FolderRead, LibraryError>),
    Read(NotesAsk, Result<NotesRead, String>),
    SeenAll(SeenAllAsk, Result<(), String>),
    Lines(LinesAsk, Option<String>),
}

/// Without the texts: the first lines are handwriting.
impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::State(_) => "State",
            Self::News(_) => "News",
            Self::Notes(_) => "Notes",
            Self::Listed(..) => "Listed",
            Self::Read(..) => "Read",
            Self::SeenAll(..) => "SeenAll",
            Self::Lines(..) => "Lines",
        })
    }
}

impl Answer {
    /// Gives the answer to the model. What comes back has to be run too.
    #[must_use = "the next commands"]
    pub fn tell(self, library: &mut Library) -> Vec<Command> {
        match self.0 {
            Found::State(state) => library.first_state(state),
            Found::News(news) => library.news(news),
            Found::Notes(changed) => library.notes_changed(&changed),
            Found::Listed(ask, answer) => library.listed(ask, answer),
            Found::Read(ask, answer) => library.notes_read(ask, answer),
            Found::SeenAll(ask, answer) => library.seen_all(ask, answer),
            Found::Lines(ask, text) => library.first_lines(ask, text.as_deref()),
        }
    }
}

enum Told {
    /// Asks for the state once. It stands in the row with the events, so an event before it is older.
    FirstState,
    Library(LibraryEvent),
    Notes(NotesChanged),
    End,
}

/// The way of the events from the core to the window that is open. Make one for the app, before the
/// core starts, and give a clone to its sink.
///
/// It never waits for a window. Without one the events are dropped: a window that opens reads all it
/// shows.
#[derive(Clone, Default)]
pub struct Events(Arc<Mutex<Option<Ear>>>);

/// Where the events of one worker go in. The number tells the workers apart.
#[derive(Clone)]
struct Ear(u64, Sender<Told>);

impl Events {
    pub fn library(&self, event: LibraryEvent) {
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

    fn lock(&self) -> MutexGuard<'_, Option<Ear>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The threads of one window.
///
/// Dropping it ends them without waiting: what was asked before is still done, and its answers go
/// nowhere. So run the commands of `Library::close` first.
pub struct Worker {
    commands: Sender<Command>,
    answers: Receiver<Answer>,
    events: Events,
    ear: Ear,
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
        };
        let server = desk.pool("server", SERVER)?;
        let store = desk.pool("store", STORE)?;
        let (commands, asked) = mpsc::channel::<Command>();
        let order = desk.clone();
        spawn("order", move || {
            for command in asked {
                let lane = match command {
                    Command::Shown { listings, bin } => {
                        attempt(|| order.core.shown(&listings, bin));
                        continue;
                    }
                    Command::List(_) => &server,
                    _ => &store,
                };
                let _ = lane.send(command);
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
        })
    }

    /// Runs the commands in their order. It waits for nothing.
    pub fn run(&self, commands: impl IntoIterator<Item = Command>) {
        for command in commands {
            let _ = self.commands.send(command);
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

/// What every thread has.
#[derive(Clone)]
struct Desk {
    core: Arc<dyn Core>,
    answer: Sender<Answer>,
    ctx: Context,
    viewport: ViewportId,
}

impl Desk {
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

    fn say(&self, found: Found) {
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
                self.say(Found::Listed(ask, answer));
            }
            Command::ReadNotes(ask) => {
                let answer = attempt(|| {
                    let read = NotesRead::new(core.read_notes()?, ask.paths(), &places);
                    self.fonts(read.texts());
                    Ok(read)
                });
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                self.say(Found::Read(ask, answer));
            }
            Command::Seen { key } => {
                if let Some(Err(why)) = attempt(|| core.seen(&key)) {
                    eprintln!("notedown: a note was not marked as seen: {why}");
                }
            }
            Command::SeenAll(ask) => {
                let answer = attempt(|| core.seen_all());
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                self.say(Found::SeenAll(ask, answer));
            }
            Command::FirstLines(ask) => {
                let answer = attempt(|| {
                    let text = core.first_lines(ask.path());
                    self.fonts(text.as_deref().into_iter());
                    text
                });
                let answer = answer.unwrap_or_else(|| ask.failed().map(str::to_owned));
                self.say(Found::Lines(ask, answer));
            }
        }
    }

    /// An event whose handling panics is lost, as there is nobody to tell. The next one for the same
    /// folder has all of it again.
    fn hear(&self, told: Told) {
        let found = attempt(|| match told {
            Told::FirstState => Some(Found::State(self.core.state())),
            Told::Library(event) => {
                let account = match event {
                    LibraryEvent::Relist { .. } => self.core.account(),
                    _ => None,
                };
                let news = News::of(event, account.as_deref(), &places);
                if let News::Folder { read, .. } = &news {
                    self.fonts(read.texts());
                }
                Some(Found::News(news))
            }
            Told::Notes(changed) => Some(Found::Notes(changed)),
            Told::End => None,
        });
        if let Some(found) = found.flatten() {
            self.say(found);
        }
    }

    fn fonts<'a>(&self, texts: impl Iterator<Item = &'a str>) {
        for text in texts {
            fonts::ensure(&self.ctx, text);
        }
    }
}

thread_local! {
    static IS_WORKER: Cell<bool> = const { Cell::new(false) };
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), String> {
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
fn attempt<T>(call: impl FnOnce() -> T) -> Option<T> {
    // What the call held is dropped, and the core heals its locks itself.
    catch_unwind(AssertUnwindSafe(call)).ok()
}

/// Rust writes the text of each panic to the log. For the threads of a worker only the place in our
/// code is written; all other threads keep what was there before.
fn quiet_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            if !IS_WORKER.get() {
                before(panic);
            } else if let Some(at) = panic.location() {
                eprintln!(
                    "notedown: an error in the library at {}:{}",
                    at.file(),
                    at.line()
                );
            }
        }));
    });
}
