//! The whole app without its UI: [`AppCore::start`] starts and connects the children, the
//! poller, the library, the notes and the jobs, [`AppCore::stop_for_good`] stops them.
//!
//! What happens is told as [`Event`]s. Every source only sends into one channel, which never
//! blocks, and one thread takes the events from it and calls the UI's [`Sink`]: so the order of
//! the events stays, and a slow UI holds up neither a child nor a poll.
//!
//! No thread and no callback holds the [`AppCore`]. They hold the parts they need, and the
//! threads that would keep those alive (the parts hold each other's channels) end at the stop.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::config::{Mode, SyncCheck, SyncMark};
use crate::device_address::{self, Addresses};
use crate::hand::{self, HandEvent, HandJobs};
use crate::import_job::{self, AppHost, ImportJobs, JobEvent, ServerUse};
use crate::library::{self, Library, LibraryEvent};
use crate::login::LoginGate;
use crate::model::{ModelControl, ModelEvent};
use crate::notes::{NOTES_EVERY, Notes, NotesChanged};
use crate::notify::deliver::Deliver;
use crate::notify::notifier::{self, Notifier, Reads, StopNotifier};
use crate::notify::store::NotifyStore;
use crate::page_image;
use crate::pause_control::{self, PauseTick, PauseWatch};
use crate::poller::{Inputs, Poller, RealSources};
use crate::process::{self, ChildKind, SpawnFn};
use crate::processes::{AskLimits, Options, OutsideLook, Processes, REPROBE_EVERY};
use crate::rest;
use crate::review::{self, Review, WeakReview};
use crate::search::Searches;
use crate::serve_info::server_toml_listen;
use crate::starts::Starts;
use crate::state::ConfigState;
use crate::status::Status;
use crate::supervisor::{ChildState, Clock};
use crate::token::{TokenStore, token_key};
use crate::wake::Wake;

/// How long a stopped model download may take to end before SIGKILL. A download has nothing
/// to save: its part file is kept as it is.
const MODEL_GRACE: Duration = Duration::from_secs(2);

/// Where the core finds and keeps its files.
pub struct Paths {
    /// `config.json`, `notify.json` and `seen.json`.
    pub config_dir: PathBuf,
    /// The app's own data: the pid files of the children, in `run`.
    pub data_dir: PathBuf,
    /// The rendered pages and the shared pictures.
    pub cache_dir: PathBuf,
    /// The Downloads folder; without one the library downloads nothing. Nothing reads it
    /// before the first download.
    pub downloads: Option<PathBuf>,
    /// The `notedown` program.
    pub sidecar: PathBuf,
}

/// What the core tells the UI. It has no `Debug`: `Hand` holds texts and strokes, which are for
/// the settings window only and never for a log.
pub enum Event {
    /// A new status. Told only when it changed. The very first event is one.
    Status(Box<Status>),
    /// A child has a new state. The status that follows from it comes after it.
    Process {
        kind: ChildKind,
        state: ChildState,
    },
    Library(LibraryEvent),
    Notes(NotesChanged),
    Model(ModelEvent),
    Hand(HandEvent),
    Job(JobEvent),
    /// The poller saved the import mark or the check of the first sync in the config.
    SetupRecord,
    /// An OCR pause began, got another end or is over: the config says whether one holds. Also
    /// told once at the start, when a pause that ended while the app was closed is cleared.
    PauseChanged,
    /// The address for the Supernote changed. Only after
    /// [`look_at_address`](AppCore::look_at_address).
    Address(Box<Addresses>),
}

/// Gets every event, one at a time, on a thread of the core. The first ones can come before
/// [`AppCore::start`] returns. A sink that holds the core (or a part of it) keeps it alive. A
/// sink that panics loses that event only. Rust prints the message of the panic on stderr, so a
/// panic in a sink must never hold data of an event: it can be handwriting.
pub type Sink = Box<dyn Fn(Event) + Send>;

/// What the core needs of the system around it.
pub struct Outside {
    /// Shows the notices. Their clicks are the UI's: the core never sees them.
    pub deliver: Arc<dyn Deliver>,
    pub tokens: Arc<dyn TokenStore>,
    /// The time in ms since 1970.
    pub clock: Clock,
}

/// The running app without its UI. Dropping it stops it, as
/// [`stop_for_good`](Self::stop_for_good) does.
pub struct AppCore {
    pub config: ConfigState,
    pub processes: Arc<Processes>,
    pub poller: Poller,
    pub library: Library,
    pub notes: Notes,
    pub review: Review,
    pub model: ModelControl,
    pub hand: HandJobs,
    pub jobs: ImportJobs,
    pub(crate) starts: Starts,
    pub searches: Arc<Searches>,
    pub(crate) gate: LoginGate,
    /// For the tests only: the notifier and the poller have their own handles.
    #[cfg(test)]
    pub(crate) notify: Arc<NotifyStore>,
    /// Runs the `notedown` program.
    pub sidecar: SpawnFn,
    /// Where that program is, as [`Paths::sidecar`] named it.
    pub(crate) sidecar_path: PathBuf,
    /// Where the login of the account is.
    pub(crate) tokens: Arc<dyn TokenStore>,
    pub(crate) deliver: Arc<dyn Deliver>,
    /// To the thread that calls the sink.
    pub(crate) tell: Sender<Event>,
    /// The library was visible at the last [`set_visible`](Self::set_visible).
    library_visible: AtomicBool,
    notifier: StopNotifier,
    ending: Arc<Ending>,
    /// Shared with the thread that looks after the address for the Supernote.
    address: Arc<device_address::Shared>,
    /// The threads that wait for a [`Nudge`].
    nudged: [Sender<Nudge>; 2],
}

impl AppCore {
    /// Starts everything. Call it only once the app knows that it is the only one that runs (the
    /// single instance check): it stops the children an earlier run left behind, and those of a
    /// running app look the same.
    ///
    /// It waits for no child, no call, no Keychain read and no look at the data folder. The
    /// error is a thread that the system did not give; nothing runs then.
    pub fn start(paths: Paths, outside: Outside, sink: Sink) -> Result<Arc<AppCore>, String> {
        let Outside {
            deliver,
            tokens,
            clock,
        } = outside;
        let (tell, told) = mpsc::channel::<Event>();
        let config = ConfigState::load(paths.config_dir.clone());
        // What the notifications remember; the poller writes the count of each device sync.
        let notify = Arc::new(NotifyStore::load(&paths.config_dir));
        let notes = notes_for(&config, paths.config_dir, tell.clone());
        notes.start_scanning(NOTES_EVERY);
        let spawn = process::spawn_program(paths.sidecar.clone());
        let processes = Arc::new(Processes::new(Options {
            spawn: spawn.clone(),
            clock: clock.clone(),
            sidecar: paths.sidecar.clone(),
            run_dir: paths.data_dir.join("run"),
            parent: std::process::id(),
            server_grace: ChildKind::Server.grace(),
            pipeline_grace: ChildKind::Pipeline.grace(),
            ask: AskLimits::default(),
        }));
        let model = model_control(spawn.clone(), tell.clone());
        let hand = hand_jobs(spawn.clone(), &config, tell.clone());
        let poller = poller_for(
            spawn.clone(),
            tokens.clone(),
            &config,
            &processes,
            &notify,
            clock.clone(),
        );
        // Another server or login is polled at once.
        config.on_change(poller.waker());
        keep_the_setup_record(&poller, &config, &tell);
        let jobs = import_jobs(spawn.clone(), &config, &processes, &poller, tell.clone());
        // The files of the shares of the last run (page_image.rs): none runs now.
        page_image::clear_shares(&paths.cache_dir);
        let leaving = Arc::new(OnceLock::new());
        let library = library_for(
            tokens.clone(),
            &config,
            &processes,
            &notes,
            leaving.clone(),
            tell.clone(),
        );
        if let Some(downloads) = paths.downloads {
            library.set_downloads(downloads);
        }
        // The review renders pages with the sidecar into the app cache. It holds the library and
        // the notes index; neither holds it.
        let review = Review::new(
            library.clone(),
            notes.clone(),
            spawn.clone(),
            paths.cache_dir,
            rest::monotonic_clock(),
            review::CACHE_LIMIT,
        );
        // Before the library first binds.
        let _ = leaving.set(review.downgrade());
        // Before the first thread that nudges, polls or starts a child. The events of the parts
        // above wait in the channel until here.
        tell_the_ui(told, sink)?;
        let notifier = notify_statuses(
            &poller,
            &config,
            &jobs,
            &notes,
            notify.clone(),
            deliver.clone(),
            clock,
        );
        let statuses = tell.clone();
        poller.on_status(move |status| {
            let _ = statuses.send(Event::Status(Box::new(status.clone())));
        });
        // The first event is the status: nothing above tells anything yet.
        poller.refresh();
        let rebind = library_worker(library.clone());
        library.start_following(library::FOLLOW_EVERY);
        let again = rebind.clone();
        let wake = poller.waker();
        processes.on_serve_info(move || {
            let _ = again.send(Nudge::Again);
            // The status shows the addresses, and no change of a state comes with them.
            wake();
        });
        // The polls of the start find no server yet: the next one would be a minute away.
        processes.on_listening(poller.listens());
        let changed = follow_states(&processes, poller.clone(), rebind.clone(), &tell);
        // The first binding reads the Keychain: on the library's own thread.
        let _ = rebind.send(Nudge::Again);
        let ending = Arc::new(Ending::default());
        // A pause that is set, moved or ended changes what the watch waits for, and a child that
        // finds another Notedown gives the look outside something to do.
        config.on_change(ending.pause.waker());
        processes.on_state(ending.outside.waker());
        supervise(Supervised {
            ending: ending.clone(),
            config: config.clone(),
            processes: processes.clone(),
            server: jobs.server_use(),
            poller: poller.clone(),
            tell: tell.clone(),
        });
        {
            let poller = poller.clone();
            std::thread::spawn(move || poller.run());
        }
        Ok(Arc::new(AppCore {
            config,
            processes,
            poller,
            library,
            notes,
            review,
            model,
            hand,
            jobs,
            starts: Starts::default(),
            searches: Arc::default(),
            gate: LoginGate::default(),
            #[cfg(test)]
            notify,
            sidecar: spawn,
            sidecar_path: paths.sidecar,
            tokens,
            deliver,
            tell,
            library_visible: AtomicBool::new(false),
            notifier,
            address: Arc::new(device_address::Shared::new(ending.address.clone())),
            ending,
            nudged: [changed, rebind],
        }))
    }

    /// Which windows are visible now, and whether the panel just opened (the status is then
    /// polled at once). It waits for no call and no look at the data folder. Call it for one change
    /// at a time.
    ///
    /// - The poller polls more often while any window is visible.
    /// - The library follows the server's changes while its window is visible. When it hides, its
    ///   reviews close and their renders stop.
    /// - The notes are scanned while the panel or the library is visible.
    pub fn set_visible(&self, panel: bool, library: bool, settings: bool, panel_opened: bool) {
        self.poller
            .set_visible(panel || library || settings, panel_opened);
        let was = self.library_visible.swap(library, Ordering::SeqCst);
        if library != was {
            self.library.set_visible(library);
            if !library {
                self.review.close_all();
            }
        }
        self.notes.set_visible(panel || library);
    }

    /// The Mac woke, or somebody set its clock: what waits for a time of the clock looks at it
    /// again now, as the waits do not count the time the Mac is asleep. These are the restart of
    /// a child that failed, the end of an OCR pause, the next poll and a notice that waits. The
    /// UI calls it when the system says so. It only wakes threads and never blocks.
    pub fn clock_moved(&self) {
        self.processes.clock_moved();
        self.ending.pause.wake();
        self.poller.clock_moved();
        self.notifier.clock_moved();
        self.address.look_again()();
    }

    /// Looks for the address under which the Supernote finds this Mac, and asks the DNS server of
    /// the home network for a name. From the first call on the core does it by itself whenever
    /// something changed, and tells each other result as [`Event::Address`]. A page calls it when
    /// it opens. It never blocks.
    pub fn look_at_address(&self) {
        self.look_at_address_with(device_address::System);
    }

    fn look_at_address_with(&self, look: impl device_address::Look) {
        let shared = self.address.clone();
        if shared.begun.swap(true, Ordering::SeqCst) {
            shared.look_again()();
            return;
        }
        // Each of these can change where the server is, or where the Supernote looks for it.
        self.config.on_change(shared.wake.waker());
        self.processes.on_serve_info(shared.wake.waker());
        // Its first line can come before its state, and the lines count only while it runs.
        self.processes.on_state(shared.wake.waker());
        // A newer sync can only prove an address that counts as an old one.
        let (address, wake) = (self.address.clone(), shared.wake.waker());
        self.poller.on_supernote(move |only_time| {
            if !only_time || address.has_moved() {
                wake();
            }
        });
        let (ending, tell) = (self.ending.clone(), self.tell.clone());
        let (config, poller) = (self.config.reader(), self.poller.clone());
        let processes = self.processes.clone();
        std::thread::spawn(move || {
            let inputs = || {
                let config = config.current();
                let local = config.mode != Mode::Remote;
                let supernote = poller.supernote().filter(|_| local).unwrap_or_default();
                device_address::Inputs {
                    // Before the server says it, and while it does not run, its file counts.
                    listen: local.then(|| match processes.serve_info().listen {
                        listen if listen.is_empty() => server_toml_listen(&config.data_dir),
                        listen => listen,
                    }),
                    used: supernote.host,
                    seen_ms: supernote.seen_ms,
                    no_supernote: supernote.is_missing,
                }
            };
            let told = |addresses: &Addresses| {
                let _ = tell.send(Event::Address(Box::new(addresses.clone())));
            };
            device_address::follow(&shared, &look, || ending.ended(), inputs, told);
        });
    }

    /// The address as the last look found it; `None` until the first look is through.
    pub fn address(&self) -> Option<Addresses> {
        self.address.last()
    }

    /// Stops both children, the model download, the handwriting step and the setup's backup or
    /// import for good, all at once. It returns when they are gone, and waits for no thread and
    /// no sink. Safe from any thread: a call during another one waits for the children too, a
    /// later one finds nothing left to stop.
    ///
    /// The threads that work by themselves are told to end: the poller's, the probe of what
    /// is outside, the pause watch, the notifier and the two that follow the children. The
    /// others end only when the core and every handle to its parts are dropped: the one that
    /// calls the sink (it still tells what comes, such as the last states of the children), the
    /// one behind [`Processes::on_state`], the library's follower and the scanner of the notes.
    /// While a window is visible, the last two go on with their work.
    pub fn stop_for_good(&self) {
        self.poller.stop();
        self.ending.end();
        // Quitting the children makes statuses that look like problems: no notice for them.
        self.notifier.stop();
        std::thread::scope(|s| {
            // Kills the running renders, and gives the saves as a PDF a moment to clean up.
            s.spawn(|| self.review.quit());
            s.spawn(|| self.model.quit());
            s.spawn(|| self.hand.quit());
            // An import that Quit ends does not start the server again.
            s.spawn(|| self.jobs.quit());
            self.processes.quit();
        });
        // After the last states of the children, which are told as every other.
        for thread in &self.nudged {
            let _ = thread.send(Nudge::End);
        }
    }
}

impl Drop for AppCore {
    fn drop(&mut self) {
        self.stop_for_good();
    }
}

/// Says to the threads that work now and then that the core stops, also in the middle of their
/// wait: each sleeps on its own [`Wake`]. Those are shared apart from the rest, so what wakes a
/// thread holds nothing else.
#[derive(Default)]
struct Ending {
    ended: AtomicBool,
    /// The sleep of [`watch_the_pause`].
    pause: Arc<Wake>,
    /// The sleep of [`look_outside`].
    outside: Arc<Wake>,
    /// The sleep of [`device_address::follow`].
    address: Arc<Wake>,
}

impl Ending {
    fn end(&self) {
        self.ended.store(true, Ordering::SeqCst);
        self.pause.wake();
        self.outside.wake();
        self.address.wake();
    }

    /// The core stops: the thread ends. To be asked after the thread cleared its wake and before
    /// it waits.
    fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}

/// What a thread that waits for work hears.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Nudge {
    Again,
    /// The core stops. The thread cannot wait for the end of its channel: it holds what holds
    /// the senders.
    End,
}

/// The one thread that calls the sink. It ends when nobody can send any more: every part of the
/// core is gone then. A panic in the sink costs the event it came with, never the thread.
fn tell_the_ui(told: Receiver<Event>, sink: Sink) -> Result<(), String> {
    std::thread::Builder::new()
        .spawn(move || {
            for event in told {
                // The sink is called again after a panic, with the next event: what it keeps is
                // its own to keep whole.
                if catch_unwind(AssertUnwindSafe(|| sink(event))).is_err() {
                    // Not which one: an event can hold handwriting.
                    eprintln!("notedown: an event was lost, its handler panicked");
                }
            }
        })
        .map(drop)
        .map_err(|e| format!("Notedown could not start a thread: {e}"))
}

/// The notes index of the account in the config.
fn notes_for(config: &ConfigState, config_dir: PathBuf, tell: Sender<Event>) -> Notes {
    let config = config.reader();
    Notes::new(
        Arc::new(move || {
            let config = config.current();
            (config.data_dir, config.account)
        }),
        config_dir,
        Arc::new(move |changed| {
            let _ = tell.send(Event::Notes(changed));
        }),
    )
}

fn model_control(spawn: SpawnFn, tell: Sender<Event>) -> ModelControl {
    ModelControl::new(
        spawn,
        MODEL_GRACE,
        Arc::new(move |event: &ModelEvent| {
            let _ = tell.send(Event::Model(event.clone()));
        }),
    )
}

fn hand_jobs(spawn: SpawnFn, config: &ConfigState, tell: Sender<Event>) -> HandJobs {
    let config = config.reader();
    HandJobs::new(
        spawn,
        hand::HAND_GRACE,
        Arc::new(move || config.current()),
        Arc::new(move |event: &HandEvent| {
            let _ = tell.send(Event::Hand(event.clone()));
        }),
    )
}

/// The status poller. It reads the config and the children through handles of their own.
fn poller_for(
    spawn: SpawnFn,
    tokens: Arc<dyn TokenStore>,
    config: &ConfigState,
    processes: &Arc<Processes>,
    notify: &Arc<NotifyStore>,
    clock: Clock,
) -> Poller {
    let (config, processes, notify) = (config.reader(), processes.clone(), notify.clone());
    Poller::new(
        Arc::new(RealSources::new(spawn)),
        tokens,
        Arc::new(move || Inputs {
            config: config.current(),
            config_reset: config.was_reset(),
            processes: processes.states(),
            serve_info: processes.serve_info(),
            notify: notify.clone(),
        }),
        clock,
    )
}

/// The import mark and the check of the first sync that the poller finds go into the config.
/// Both are saved and told on the poll's thread, before the status with that answer goes out.
fn keep_the_setup_record(poller: &Poller, config: &ConfigState, tell: &Sender<Event>) {
    let (marking, told) = (config.clone(), tell.clone());
    poller.on_sync_mark(move |mark| keep_mark(&marking, &told, mark));
    let (checking, told) = (config.clone(), tell.clone());
    poller.on_sync_checked(move |key, check| keep_check(&checking, &told, &key, check));
}

fn keep_mark(config: &ConfigState, tell: &Sender<Event>, mark: SyncMark) {
    match config.take_sync_mark(mark) {
        Ok(true) => {
            let _ = tell.send(Event::SetupRecord);
        }
        Ok(false) => {}
        Err(why) => eprintln!("notedown: the import mark was not saved: {why}"),
    }
}

fn keep_check(config: &ConfigState, tell: &Sender<Event>, key: &str, check: SyncCheck) {
    match config.set_sync_checked(key, check) {
        Ok(true) => {
            let _ = tell.send(Event::SetupRecord);
        }
        Ok(false) => {}
        Err(why) => eprintln!("notedown: the first sync check was not saved: {why}"),
    }
}

/// The backup and the imports of the setup.
fn import_jobs(
    spawn: SpawnFn,
    config: &ConfigState,
    processes: &Arc<Processes>,
    poller: &Poller,
    tell: Sender<Event>,
) -> ImportJobs {
    ImportJobs::new(
        spawn,
        import_job::JOB_GRACE,
        Arc::new(move |event: &JobEvent| {
            let _ = tell.send(Event::Job(event.clone()));
        }),
        Arc::new(AppHost {
            config: config.clone(),
            processes: processes.clone(),
            poller: poller.clone(),
        }),
    )
}

/// The library of the account in the config. It reads the config and the server's start lines
/// through handles of their own. Each binding (the start, a login, a log out, a new place) also
/// wakes a scan of the notes, so a new account gets its baseline at its login. Another account
/// (a login, a log out, another server) closes the review `leaving` before it is told: the
/// window shows another place, and no render of the old one runs on, however slow the UI is. The
/// saves as a PDF of the old account end there too.
fn library_for(
    tokens: Arc<dyn TokenStore>,
    config: &ConfigState,
    processes: &Arc<Processes>,
    notes: &Notes,
    // The review holds the library: held here, neither would ever end.
    leaving: Arc<OnceLock<WeakReview>>,
    tell: Sender<Event>,
) -> Library {
    let (config, processes, notes) = (config.reader(), processes.clone(), notes.clone());
    Library::new(
        tokens,
        Arc::new(move || (config.current(), processes.serve_info())),
        Arc::new(move |event| {
            // A wake of the scanner's thread: it does not block either.
            if matches!(event, LibraryEvent::Relist { .. }) {
                notes.wake();
            }
            // It waits for no call and no render, and never takes the library's locks.
            if let Some(review) = leaving.get() {
                review.heard(&event);
            }
            let _ = tell.send(Event::Library(event));
        }),
    )
}

/// The thread that binds the library again when the server's address may have changed (a new
/// start line, a new state of the server) and once at start. A send never blocks; sends that
/// pile up while it binds make one binding.
fn library_worker(library: Library) -> Sender<Nudge> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        while rx.recv() == Ok(Nudge::Again) {
            if rx.try_iter().any(|nudge| nudge == Nudge::End) {
                return;
            }
            library.refresh();
        }
    });
    tx
}

/// Tells every state change of the children, then makes the status again and tells the library,
/// whose address may have changed with the server. The supervisors' listeners only send, which
/// never blocks; the thread of the sender this answers does the rest.
fn follow_states(
    processes: &Processes,
    poller: Poller,
    rebind: Sender<Nudge>,
    tell: &Sender<Event>,
) -> Sender<Nudge> {
    let (tx, rx) = mpsc::channel();
    for sup in [processes.server(), processes.pipeline()] {
        let (tell, tx) = (tell.clone(), tx.clone());
        let kind = sup.kind();
        sup.on_change(move |state| {
            // First: the status that follows from it comes after it.
            let _ = tell.send(Event::Process {
                kind,
                state: state.clone(),
            });
            let _ = tx.send(Nudge::Again);
        });
    }
    std::thread::spawn(move || {
        while rx.recv() == Ok(Nudge::Again) {
            poller.refresh();
            let _ = rebind.send(Nudge::Again);
        }
    });
    tx
}

/// The notifier thread: the poller's listener only puts each status into its channel.
fn notify_statuses(
    poller: &Poller,
    config: &ConfigState,
    jobs: &ImportJobs,
    notes: &Notes,
    notify: Arc<NotifyStore>,
    deliver: Arc<dyn Deliver>,
    clock: Clock,
) -> StopNotifier {
    let (read, jobs, notes) = (config.reader(), jobs.clone(), notes.clone());
    let reads = Reads {
        config: Box::new(move || read.current()),
        holds_server: Box::new(move || jobs.holds_server()),
        notes_newer_than: Box::new(move |seq| notes.notes_newer_than(seq)),
        now_ms: Box::new(move || clock()),
    };
    let (tx, rx) = mpsc::channel();
    let (notifier, stop) = Notifier::new(notify, deliver, reads, tx.clone());
    let login = config.reader();
    poller.on_status(notifier::listener(tx, move || token_key(&login.current())));
    std::thread::spawn(move || notifier.run(rx));
    stop
}

/// What the threads of [`supervise`] work with.
#[derive(Clone)]
struct Supervised {
    ending: Arc<Ending>,
    config: ConfigState,
    processes: Arc<Processes>,
    server: ServerUse,
    poller: Poller,
    tell: Sender<Event>,
}

/// Starts the children as the config asks, then looks after what is `Outside`. A pause whose end
/// came while the app was closed is cleared first.
fn supervise(with: Supervised) {
    std::thread::spawn(move || {
        let (config, processes) = (&with.config, &with.processes);
        // The watch starts after this clear: a failure is told here once, not again by it.
        let watch = match config.clear_expired_pause(processes.now_ms()) {
            Ok(_) => PauseWatch::default(),
            Err(e) => {
                eprintln!("notedown: the ended OCR pause was not cleared: {e}");
                PauseWatch::after_failed_clear(config.current().ocr_pause)
            }
        };
        watch_the_pause(with.clone(), watch);
        // Before the pipeline first starts with `--markdown-dir`: an account without a Markdown
        // folder in the app keeps the one the pipeline was set up with. Here, as it reads a file
        // in the data folder, which can take long.
        if let Err(why) = config.seed_markdown_dir() {
            eprintln!("notedown: the Markdown folder was not kept: {why}");
        }
        let _ = with.tell.send(Event::PauseChanged);
        first_start(config, processes, &with.server);
        look_outside(&with.ending, processes, REPROBE_EVERY, || {
            processes.timed_look_with(|| config.current());
        });
    });
}

/// Starts the children for the first time, unless somebody did it or stopped them already: this
/// runs on a thread of its own, and a new place or an import can be quicker.
///
/// An import works alone with the data folder, so the start waits for its end. Most imports start
/// the children themselves then. One that could not begin does not, and nobody else would.
fn first_start(config: &ConfigState, processes: &Processes, server: &ServerUse) {
    let _server = server.use_when_free();
    processes.first_start_with(|| config.current());
}

/// Calls `probe` after each `every` while something runs outside the app, else it sleeps until
/// the children get a new state. Returns when the core stops.
fn look_outside(ending: &Ending, processes: &Processes, every: Duration, probe: impl Fn()) {
    let mut look = OutsideLook::new(every);
    loop {
        ending.outside.clear();
        if ending.ended() {
            return;
        }
        match look.next(processes.is_outside(), Instant::now()) {
            Some(wait) if wait.is_zero() => probe(),
            wait => ending.outside.wait(wait),
        }
    }
}

/// Ends a timed OCR pause at its time: clears it and starts the pipeline, as Resume does. A
/// clear that cannot be saved still starts the pipeline, and is told once. Without a timed pause
/// it sleeps until the config changes.
fn watch_the_pause(with: Supervised, mut watch: PauseWatch) {
    std::thread::spawn(move || {
        loop {
            with.ending.pause.clear();
            if with.ending.ended() {
                return;
            }
            let now = with.processes.now_ms();
            let tick = watch.tick(&with.config, &with.processes, &with.server, now);
            if let PauseTick::EndedNotSaved(why) = &tick {
                eprintln!("notedown: the ended OCR pause was not cleared: {why}");
            }
            if tick != PauseTick::Holds {
                let _ = with.tell.send(Event::PauseChanged);
                with.poller.poll_now();
            }
            // With the time of the tick: a pause that ended since is waited for, not taken for
            // one that could not be cleared.
            let pause = with.config.current().ocr_pause;
            let wait = pause_control::look_again(pause.as_ref(), now);
            with.ending.pause.wait(wait);
        }
    });
}

#[cfg(test)]
pub(crate) mod tests;
