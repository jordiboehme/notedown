//! What the shell knows, and what follows from what happens.
//!
//! [`State::handle`] takes one [`Message`] after the other and gives [`Effect`]s: what macOS has to do,
//! in this order. It calls nothing of macOS itself, so all of it can be tested without a window. What can
//! block runs on the [`Worker`].

mod address;
mod install;
mod save;
mod settings;
mod windows;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use egui::{Context, Pos2, ViewportId};
use notedown_app_core::config::AppConfig;
use notedown_app_core::device_address::Addresses;
use notedown_app_core::menu_model::{
    CHECK_UPDATES_ID, OPEN_LIBRARY_ID, QUIT_ID, RESUME_OCR_ID, SETTINGS_ID, TrayEntry,
    TrayIconKind, pause_choice, tray_entries, tray_icon_for,
};
use notedown_app_core::notify::{LibraryAt, Target};
use notedown_app_core::pause::local_clock;
use notedown_app_core::quit::QuitFlow;
use notedown_app_core::status::Status;
use notedown_app_core::supervisor::Clock;
use notedown_app_core::update::{UpdateState, should_show};
use notedown_app_model::SettingsPage;
use notedown_app_model::memory::{OpensWith, WindowMemory};
use notedown_app_model::page_images::Png;
use notedown_app_model::panel::{self, Action, Failed, Known, NewNotes, PanelView, ready_version};
use notedown_app_model::place::At;
use notedown_app_model::settings::{Settings, Words};
use notedown_app_model::work::Work;

use super::autostart::AtLogin;
use super::engine::{Engine, Shown};
use super::inbox::{Edit, Inbox, Message, Window};
use super::panel_place::{Area, Screen, Spot, Why, spot};
use super::worker::Worker;
use crate::files::FileWorker;
use crate::local_time::MacTime;
use crate::panel::{Height, Panel};
use crate::worker::Events;
use crate::{fonts, metrics};
use save::Ask;
use settings::Search;
pub use windows::{
    LIBRARY_TITLE, NOT_OPENED, SETTINGS_TITLE, SMALL_TITLE, hear_closed, show_windows,
};
use windows::{LibraryWindow, SettingsWindow};

/// A click so soon after the small window lost the focus is the click that took it.
pub const GRACE: Duration = Duration::from_millis(300);
/// The small window is seen after this time, also when its frame is not ready.
const REVEAL: Duration = Duration::from_millis(500);

// The entries of the app menu that are not in the menu of the icon.
pub const ABOUT_ID: &str = "about";
pub const SAVE_MARKDOWN_ID: &str = "save-markdown";
pub const CLOSE_ID: &str = "close-window";
pub const EDITS: [(&str, Edit); 6] = [
    ("undo", Edit::Undo),
    ("redo", Edit::Redo),
    ("cut", Edit::Cut),
    ("copy", Edit::Copy),
    ("paste", Edit::Paste),
    ("select-all", Edit::SelectAll),
];

/// What macOS says at the moment.
#[derive(Clone, Debug)]
pub struct World {
    pub now: Instant,
    pub now_ms: u64,
    pub screens: Vec<Screen>,
    /// Where the menu bar icon is, when macOS shows it.
    pub icon: Option<Area>,
    pub mouse: (f64, f64),
}

/// A dialog of macOS for a file.
#[derive(Clone, PartialEq, Eq)]
pub struct Dialog {
    /// The answer has the same.
    pub number: u64,
    pub what: DialogKind,
}

#[derive(Clone, PartialEq, Eq)]
pub enum DialogKind {
    Save {
        name: String,
        folder: PathBuf,
        /// The ending of the name.
        kind: &'static str,
        /// The window that it hangs on.
        on: Window,
    },
    /// Files and folders that are there.
    Open,
    /// One file, with this ending.
    File {
        says: &'static str,
        kind: &'static str,
    },
    /// A folder, new or there.
    Folder {
        /// Where the dialog begins.
        from: PathBuf,
        /// What the folder is for.
        says: Option<&'static str>,
    },
}

impl DialogKind {
    /// The window that it hangs on.
    pub fn window(&self) -> Window {
        match self {
            Self::Save { on, .. } => *on,
            Self::Open => Window::Library,
            Self::File { .. } | Self::Folder { .. } => Window::Settings,
        }
    }
}

/// What macOS has to do.
#[derive(Clone, PartialEq)]
pub enum Effect {
    /// Puts the small window there and in front. Nobody sees it before [`Effect::RevealPanel`].
    ShowPanel(Area),
    MovePanel(Area),
    RevealPanel,
    /// With `back` the app that was in front before is in front again.
    HidePanel {
        back: bool,
    },
    Dock(bool),
    /// The library or the settings came or went.
    Windows,
    Front(Window),
    /// Closes the window in front, as its red button does.
    CloseFront,
    /// The menu bar icon, with the red dot when something needs a look.
    Icon(bool),
    IconMenu(Vec<TrayEntry>),
    /// Turns "Save Markdown..." on or off.
    SaveItem(bool),
    /// Opens the menu of "Pause OCR" there in the small window.
    PauseMenu(Pos2),
    Ask(Dialog),
    CopyImage(Png),
    Share(PathBuf, Pos2),
    Alert {
        title: &'static str,
        text: String,
    },
    Edit(Edit),
    HideAll,
    /// All has stopped: the next app may take the place of this one, which ends soon.
    GivePlace,
    /// A window closed: what it needed goes back to macOS.
    GiveBackMemory,
    End,
    /// The same, after this message.
    EndAfter {
        title: &'static str,
        text: String,
    },
}

/// Without what is in it: names of notes and folders.
impl std::fmt::Debug for Effect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ShowPanel(_) => "ShowPanel",
            Self::MovePanel(_) => "MovePanel",
            Self::RevealPanel => "RevealPanel",
            Self::HidePanel { back: true } => "HidePanel, back",
            Self::HidePanel { back: false } => "HidePanel",
            Self::Dock(true) => "Dock on",
            Self::Dock(false) => "Dock off",
            Self::Windows => "Windows",
            Self::Front(Window::Library) => "Front library",
            Self::Front(Window::Settings) => "Front settings",
            Self::CloseFront => "CloseFront",
            Self::Icon(true) => "Icon with a dot",
            Self::Icon(false) => "Icon",
            Self::IconMenu(_) => "IconMenu",
            Self::SaveItem(true) => "SaveItem on",
            Self::SaveItem(false) => "SaveItem off",
            Self::PauseMenu(_) => "PauseMenu",
            Self::Ask(_) => "Ask",
            Self::CopyImage(_) => "CopyImage",
            Self::Share(..) => "Share",
            Self::Alert { .. } => "Alert",
            Self::Edit(_) => "Edit",
            Self::HideAll => "HideAll",
            Self::GivePlace => "GivePlace",
            Self::GiveBackMemory => "GiveBackMemory",
            Self::End => "End",
            Self::EndAfter { .. } => "EndAfter",
        })
    }
}

/// What a [`State`] is made of.
pub struct Parts {
    pub ctx: Context,
    pub engine: Arc<dyn Engine>,
    /// The one that the core tells its events since its start.
    pub events: Events,
    pub inbox: Inbox,
    pub clock: Clock,
    /// The folder of `windows.json`.
    pub config: PathBuf,
    pub at_login: AtLogin,
}

/// Calls that answer one after the other. While one runs, all that ask again get one more.
#[derive(Default)]
struct Rounds {
    asked: u64,
    is_running: bool,
    /// The answers up to this number are for somebody else.
    skip: u64,
}

impl Rounds {
    /// The number of the round to start, `None` while one runs.
    fn ask(&mut self) -> Option<u64> {
        self.asked += 1;
        (!std::mem::replace(&mut self.is_running, true)).then_some(self.asked)
    }

    /// A round ended. Gives whether its answer counts, and the next one to start.
    fn ended(&mut self, number: u64) -> (bool, Option<u64>) {
        self.is_running = self.asked > number;
        (number > self.skip, self.is_running.then_some(self.asked))
    }

    fn forget(&mut self) {
        self.skip = self.asked;
    }
}

/// The small window.
#[derive(Default)]
struct SmallWindow {
    ui: Panel,
    is_open: bool,
    /// What it hangs from, and where it stands.
    spot: Option<Spot>,
    area: Area,
    /// The last height that its content asked for.
    height: Height,
    /// It waits for a frame with the view of this number, until this time.
    waits: Option<(u64, Instant)>,
    /// When it closed because somebody did something else.
    left: Option<Instant>,
    /// It had its first frame.
    had_frame: bool,
    /// It was open when the mouse button went down on the icon.
    open_at_down: Option<bool>,
}

pub struct State {
    ctx: Context,
    engine: Arc<dyn Engine>,
    events: Events,
    inbox: Inbox,
    worker: Worker,
    clock: Clock,
    local: MacTime,
    file: Arc<MemoryFile>,
    memory: WindowMemory,

    account: Option<String>,
    status: Option<Arc<Status>>,
    /// Where this Mac is for the Supernote, and whether a page showed it in the last turn.
    address: Option<Arc<Addresses>>,
    shows_address: bool,
    follows_address: bool,
    has_dot: bool,
    notes: Arc<NewNotes>,
    reads: Rounds,
    view: Arc<PanelView>,
    /// The number of `view`.
    viewed: u64,
    views: Rounds,

    small: SmallWindow,
    /// What was asked for in the small window and has no answer yet.
    running: Vec<Action>,
    failed: Option<Failed>,

    library: Option<LibraryWindow>,
    settings: Option<SettingsWindow>,
    /// What the settings show and what they wait for. It is there without the window too.
    pages: Settings,
    config: AppConfig,
    words: Arc<Words>,
    wordings: Rounds,
    /// The calls for the settings that have no answer yet.
    asked: usize,
    at_login: AtLogin,
    search: Search,
    in_front: Option<Window>,
    /// The last of the two that was in front.
    was_in_front: Option<Window>,
    told: Shown,

    files: FileWorker,
    work: Work,
    ask: Option<Ask>,
    last_ask: u64,
    /// The saves that write now.
    writing: usize,
    can_save: bool,
    save_item: bool,

    quit_asked: bool,
    flow: Arc<QuitFlow>,
    is_quitting: bool,
    has_ended: bool,
}

/// `windows.json`. The newest one stays, whichever thread comes last.
struct MemoryFile {
    folder: PathBuf,
    written: Mutex<u64>,
    next: std::sync::atomic::AtomicU64,
}

impl MemoryFile {
    fn number(&self) -> u64 {
        let one = self.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        one + 1
    }

    fn write(&self, number: u64, memory: &WindowMemory) {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if number > *written {
            *written = number;
            if let Err(why) = memory.write(&self.folder) {
                eprintln!("notedown: the places of the windows were not saved: {why}");
            }
        }
    }
}

impl State {
    /// The error is for the user: the system gave no thread.
    pub fn new(parts: Parts) -> Result<Self, String> {
        let Parts {
            ctx,
            engine,
            events,
            inbox,
            clock,
            config,
            at_login,
        } = parts;
        let mut memory = WindowMemory::read(&config);
        // Else it is installed now, or a newer one is.
        let is_newer = |found: &String| should_show(found, Some(env!("CARGO_PKG_VERSION")));
        memory.update = memory.update.filter(is_newer);
        if memory.opens_with == OpensWith::New {
            (memory.library.at, memory.library.note) = (At::New, None);
        }
        let account = engine.account();
        let saved = engine.config();
        let mut pages = Settings::new(saved.clone(), engine.program());
        pages.update(UpdateState::Idle, memory.update.clone());
        let to = inbox.clone();
        let wake = move || to.send(Message::Files);
        let files = FileWorker::start(engine.clone(), &events, ctx.clone(), wake)?;
        let changed = inbox.clone();
        let local = MacTime::follow(move || changed.send(Message::TimeChanged));
        let notes = Arc::new(NewNotes::default());
        let view = panel::view(&nothing_known(&notes), clock(), &local);
        let words = Words::new(None, &saved, clock(), &local);
        Ok(Self {
            search: Search::new(&inbox, saved.last_update_check_ms),
            pages,
            config: saved,
            words: Arc::new(words),
            wordings: Rounds::default(),
            asked: 0,
            at_login,
            worker: Worker::new(engine.clone(), inbox.clone()),
            work: Work::new(account.as_deref()),
            file: Arc::new(MemoryFile {
                folder: config,
                written: Mutex::default(),
                next: Default::default(),
            }),
            ctx,
            engine,
            events,
            inbox,
            clock,
            local,
            memory,
            account,
            status: None,
            address: None,
            shows_address: false,
            follows_address: false,
            has_dot: false,
            notes,
            reads: Rounds::default(),
            view: Arc::new(view),
            viewed: 0,
            views: Rounds::default(),
            small: SmallWindow::default(),
            running: Vec::new(),
            failed: None,
            library: None,
            settings: None,
            in_front: None,
            was_in_front: None,
            told: Shown::default(),
            files,
            ask: None,
            last_ask: 0,
            writing: 0,
            can_save: false,
            save_item: false,
            quit_asked: false,
            flow: Arc::new(QuitFlow::new()),
            is_quitting: false,
            has_ended: false,
        })
    }

    /// What to do right after the start.
    pub fn start(&mut self, now_ms: u64) -> Vec<Effect> {
        self.read_notes();
        self.look();
        self.worker.run(
            || Message::NotesChanged,
            |engine| match engine.take_first_start() {
                true => Message::FirstStart,
                false => Message::NotesChanged,
            },
        );
        vec![Effect::Icon(false), self.icon_menu(now_ms)]
    }

    pub fn handle(&mut self, message: Message, world: &World, out: &mut Vec<Effect>) {
        if self.is_quitting {
            match message {
                Message::Stopped => self.has_stopped(out),
                Message::StartAgain => self.starts_again(),
                Message::StartedAgain(answer) => self.started_again(answer, out),
                _ => {}
            }
            return;
        }
        match message {
            Message::Status(status) => {
                // What the status says belongs to the newest place.
                self.config_changed(out);
                // This one was on its way when the place or the account changed. The next one is coming.
                if status.subject != self.pages.subject() {
                    return;
                }
                let has_dot = tray_icon_for(&status.attention) == TrayIconKind::Attention;
                if std::mem::replace(&mut self.has_dot, has_dot) != has_dot {
                    out.push(Effect::Icon(has_dot));
                }
                let asks = self.pages.know_status(&status, world.now_ms);
                self.do_asks(asks, out);
                self.status = Some(Arc::new(*status));
                self.look_if_seen();
                self.look_at_settings();
            }
            Message::Address(address) => self.has_address(*address),
            Message::Bound => self.bound(world.now_ms, out),
            Message::ConfigChanged => self.config_changed(out),
            Message::Model(event) => {
                let asks = self.pages.hear_model(*event);
                self.heard(&[SettingsPage::Ocr, SettingsPage::Setup], asks, out);
            }
            Message::Job(event) => {
                let asks = self.pages.hear_job(*event, world.now_ms);
                self.heard(&[SettingsPage::Setup], asks, out);
            }
            Message::Process if self.settings_are_seen() => {
                let asks = self.pages.program_changed();
                self.do_asks(asks, out);
            }
            Message::Process => {}
            Message::Hand(news) => {
                let asks = self.pages.hand.hear(*news);
                self.heard(&[SettingsPage::Handwriting], asks, out);
            }
            Message::NotesChanged => self.read_notes(),
            Message::PauseChanged => out.push(self.icon_menu(world.now_ms)),

            Message::IconDown(now) => {
                self.small.open_at_down = Some(self.is_or_was_open(now));
            }
            Message::IconUp => {
                let was_open = self.small.open_at_down.take();
                if self.small.is_open {
                    self.hide_small(true, world.now, out);
                } else if !was_open.unwrap_or_else(|| self.is_or_was_open(world.now)) {
                    self.show_small(Why::Click(world.mouse), world, out);
                }
            }
            Message::IconMenu => self.hide_small(false, world.now, out),
            Message::LostFocus(now) | Message::ClickedElsewhere(now) => {
                self.hide_small(false, now, out);
            }
            Message::Menu(id) => self.menu(&id, world, out),
            Message::Notice(target) => match target {
                Target::Library(at) => self.open_library(Some(at), world, out),
                Target::Settings(page) => {
                    self.open_settings(SettingsPage::of_id(&page), world, out);
                }
            },
            Message::SecondStart => self.show_small_again(world, out),
            Message::Reopen => match self.last_window() {
                Some(window) => out.push(Effect::Front(window)),
                None => self.show_small_again(world, out),
            },
            Message::Woke => {
                self.engine.clock_moved();
                self.look_if_seen();
                self.look_at_settings();
            }
            Message::TimeChanged => {
                self.engine.clock_moved();
                self.look_if_seen();
                self.look_at_settings();
                self.act(|library| {
                    library.words_changed();
                    Vec::new()
                });
            }
            Message::InFront(window) => {
                self.in_front = window;
                self.was_in_front = window.or(self.was_in_front);
                if window == Some(Window::Settings) && self.settings.is_some() {
                    // System Settings can have changed something.
                    self.shows_address = false;
                    let asks = self.pages.front();
                    self.do_asks(asks, out);
                }
                self.save_item(out);
            }
            Message::Seen(window, is_seen) => self.seen(window, is_seen, world),
            Message::Failed(why) => self.say(why, false, out),
            Message::Picked(number, paths) => self.picked(number, paths, world.now_ms, out),

            Message::Panel(action, at) => self.panel(action, at, world, out),
            Message::PanelHeight(height) => {
                self.small.height = height;
                if self.small.is_open {
                    let area = self.small_area();
                    if std::mem::replace(&mut self.small.area, area) != area {
                        out.push(Effect::MovePanel(area));
                    }
                }
            }
            Message::PanelPainted(number) => {
                if self.small.waits.is_some_and(|(needs, _)| number >= needs) {
                    self.small.waits = None;
                    out.push(Effect::RevealPanel);
                }
            }
            Message::Library(action) => self.library_asks(action, world, out),
            Message::Settings(action) => self.settings_ask(action, world, out),
            Message::CanSave(can_save) => {
                self.can_save = can_save;
                self.save_item(out);
            }
            Message::Painted(window) => {
                if self.is_open(window) {
                    out.push(Effect::Front(window));
                }
            }
            Message::Closed(window) => self.close(window, out),

            Message::View(number, view) => {
                let (counts, next) = self.views.ended(number);
                if let Some(view) = view.filter(|_| counts) {
                    self.view = Arc::new(*view);
                    self.viewed = number;
                    self.draw_again();
                }
                if let Some(number) = next {
                    self.make_view(number);
                }
            }
            Message::Notes(number, read) => {
                let (counts, next) = self.reads.ended(number);
                if counts {
                    self.notes = Arc::new(match read {
                        Ok(notes) => notes,
                        Err(why) => NewNotes::clone(&self.notes).read_failed(&why),
                    });
                }
                match next {
                    Some(number) => self.start_read(number),
                    None => self.running.retain(|one| *one != Action::ReadNotes),
                }
                self.look_if_seen();
            }
            Message::Did(action, answer) => {
                self.running.retain(|one| *one != action);
                if let Err(reason) = answer {
                    // Nobody would see it in a window that opens later.
                    if self.small.is_open {
                        self.failed = Some(Failed { action, reason });
                    } else {
                        eprintln!("notedown: a button of the small window failed: {reason}");
                    }
                }
                self.look_if_seen();
            }
            Message::Words(number, words) => self.words(number, words),
            Message::Answer(answer) => {
                self.asked -= 1;
                if let Some(answer) = answer {
                    self.answered(*answer, world.now_ms, out);
                }
            }
            Message::Update(state) => {
                self.search.state = state;
                self.update_changed();
            }
            Message::Checked(answer) => self.searched(answer, world),
            Message::NoteToSave(number, note) => self.note_to_save(number, note, out),
            Message::SaveFolder(number, folder) => self.save_folder(number, folder, out),
            Message::Export(folder, to) => self.ask_export(folder, to, out),
            Message::Saved(answer, from_menu) => self.saved(answer, from_menu, out),
            Message::Share(file, at) => match file {
                Ok(file) => out.push(Effect::Share(file, at)),
                Err(why) => self.say(why, false, out),
            },
            // The end of this turn reads them.
            Message::Files => {}
            Message::FirstStart => self.open_settings(Some(SettingsPage::Setup), world, out),
            Message::Prepared(answer) => self.prepared(answer),
            Message::Installed(answer) => self.installed(answer, out),
            // They come only after Quit.
            Message::Stopped | Message::StartAgain | Message::StartedAgain(_) => {}
        }
    }

    /// What comes with the time, and from the jobs. Say it after the messages, also when there was none.
    pub fn tick(&mut self, world: &World, out: &mut Vec<Effect>) {
        if self.is_quitting {
            return;
        }
        self.take_files(world.now_ms);
        if self
            .small
            .waits
            .is_some_and(|(_, until)| world.now >= until)
        {
            self.small.waits = None;
            out.push(Effect::RevealPanel);
        }
        if self.view_is_old(world.now_ms) {
            self.look();
        }
        self.tick_settings(world, out);
        self.needs_address();
    }

    /// How long nothing has to be done, when nothing happens. `None` is for ever.
    pub fn next_wake(&self, world: &World) -> Option<Duration> {
        if self.is_quitting {
            return None;
        }
        let reveal = self.small.waits.map(|(_, until)| until - world.now);
        let change = self.view.next_change_ms.filter(|_| self.is_seen());
        // A round that runs brings its own message.
        let change = change.filter(|_| !self.views.is_running);
        let change = change.map(|at| Duration::from_millis(at.saturating_sub(world.now_ms)));
        let settings = self.settings_wake(world);
        [reveal, change, settings].into_iter().flatten().min()
    }

    // What the windows show.

    fn view_is_old(&self, now_ms: u64) -> bool {
        self.is_seen()
            && !self.views.is_running
            && self.view.next_change_ms.is_some_and(|at| now_ms >= at)
    }

    /// Whether somebody can see the words of the status.
    fn is_seen(&self) -> bool {
        self.small.is_open || self.library.as_ref().is_some_and(|one| one.is_seen)
    }

    fn look_if_seen(&mut self) {
        if self.is_seen() {
            self.look();
        }
    }

    /// Makes the words of the status again, from what is known now.
    fn look(&mut self) {
        if let Some(number) = self.views.ask() {
            self.make_view(number);
        }
    }

    fn make_view(&self, number: u64) {
        let (ctx, clock, local) = (self.ctx.clone(), self.clock.clone(), self.local.clone());
        let (status, notes) = (self.status.clone(), self.notes.clone());
        let (running, failed) = (self.running.clone(), self.failed.clone());
        let (state, quit_asked) = (self.search.state.clone(), self.quit_asked);
        let (update, address) = (self.memory.update.clone(), self.address.clone());
        self.worker.run(
            move || Message::View(number, None),
            move |_| {
                let known = Known {
                    status: status.as_deref(),
                    address: address.as_deref(),
                    update: ready_version(&state, update.as_deref()),
                    notes: &notes,
                    quit_asked,
                    running: &running,
                    failed: failed.as_ref(),
                };
                let view = panel::view(&known, clock(), &local);
                for text in view.texts() {
                    fonts::ensure(&ctx, text);
                }
                Message::View(number, Some(Box::new(view)))
            },
        );
    }

    fn draw_again(&self) {
        if self.small.is_open {
            self.ctx.request_repaint_of(ViewportId::ROOT);
        }
        if self.library.is_some() {
            self.ctx.request_repaint_of(library_id());
        }
    }

    fn read_notes(&mut self) {
        if let Some(number) = self.reads.ask() {
            self.start_read(number);
        }
    }

    fn start_read(&self, number: u64) {
        let lost = move || Message::Notes(number, Err(String::new()));
        self.worker.run(lost, move |engine| {
            let read = engine
                .read_new()
                .map(|read| NewNotes::read(&read, |path| engine.first_lines(path)));
            Message::Notes(number, read)
        });
    }

    fn bound(&mut self, now_ms: u64, out: &mut Vec<Effect>) {
        self.config_changed(out);
        let account = self.engine.account();
        if account != self.account {
            self.account = account;
            self.notes = Arc::default();
            self.reads.forget();
            // The words of the old one go at once, also those that are on their way.
            if let Some(status) = &mut self.status {
                let ocr = &mut Arc::make_mut(status).ocr;
                (ocr.in_work, ocr.last_error) = (None, None);
            }
            let view = panel::view(&nothing_known(&self.notes), now_ms, &self.local);
            self.view = Arc::new(view);
            self.views.forget();
            self.draw_again();
            self.look_if_seen();
        }
        self.read_notes();
    }

    fn icon_menu(&self, now_ms: u64) -> Effect {
        let pause = self.engine.pause();
        Effect::IconMenu(tray_entries(pause.as_ref(), now_ms, local_clock))
    }

    // The small window.

    fn is_or_was_open(&self, now: Instant) -> bool {
        let is_recent = |left: Instant| now.saturating_duration_since(left) < GRACE;
        self.small.is_open || self.small.left.is_some_and(is_recent)
    }

    fn small_area(&self) -> Area {
        let height = self.small.height;
        self.small.spot.map_or(Area::default(), |spot| {
            spot.window(metrics::PANEL_W.into(), |room| {
                height.within(room as f32).max(metrics::PANEL_MIN_H).into()
            })
        })
    }

    fn show_small(&mut self, why: Why, world: &World, out: &mut Vec<Effect>) {
        self.small.spot = spot(&world.screens, world.icon, why);
        if self.small.spot.is_none() {
            return;
        }
        self.small.is_open = true;
        self.small.left = None;
        self.small.ui.opened();
        self.small.area = self.small_area();
        self.look();
        self.small.waits = Some((self.views.asked, world.now + REVEAL));
        out.push(Effect::ShowPanel(self.small.area));
        self.tell_core(true);
        self.worker.go(|engine| engine.look_outside());
    }

    fn show_small_again(&mut self, world: &World, out: &mut Vec<Effect>) {
        if !self.small.is_open {
            self.show_small(Why::Asked(world.mouse), world, out);
        }
    }

    fn hide_small(&mut self, back: bool, now: Instant, out: &mut Vec<Effect>) {
        if !self.small.is_open {
            return;
        }
        self.small.is_open = false;
        self.small.waits = None;
        self.small.left = (!back).then_some(now);
        self.failed = None;
        self.quit_asked = false;
        out.push(Effect::HidePanel { back });
        self.tell_core(false);
    }

    fn panel(&mut self, action: Action, at: Pos2, world: &World, out: &mut Vec<Effect>) {
        if !self.small.is_open {
            return;
        }
        match action {
            Action::Close if !self.quit_asked => self.hide_small(true, world.now, out),
            // Escape ends the question first.
            Action::Close | Action::CancelQuit => {
                self.quit_asked = false;
                self.small.ui.opened();
                self.look();
            }
            Action::Quit => self.quit(out),
            Action::OpenSettings(page) => self.open_settings(page, world, out),
            Action::ShowAddress => {
                self.open_settings(Some(SettingsPage::Supernote), world, out);
                let asks = self.pages.show_address();
                self.do_asks(asks, out);
            }
            Action::OpenLibrary => self.open_library(None, world, out),
            Action::OpenNewNotes => self.open_library(Some(LibraryAt::New), world, out),
            Action::OpenNote(path) => {
                self.open_library(Some(LibraryAt::Note { path }), world, out);
            }
            Action::PauseMenu => {
                self.failed = None;
                self.look();
                out.push(Effect::PauseMenu(at));
            }
            Action::ReadNotes => {
                if self.begins(&action) {
                    self.read_notes();
                }
            }
            Action::DismissReset => self.runs(action, |engine| engine.dismiss_reset()),
            Action::TryAgain(kind) => self.runs(action, move |engine| engine.try_again(kind)),
            Action::ResumeOcr => self.runs(action, |engine| engine.resume_ocr()),
            Action::CheckAgain => self.runs(action, |engine| {
                engine.check_again();
                Ok(())
            }),
        }
    }

    /// Marks it as running. False when it runs already.
    fn begins(&mut self, action: &Action) -> bool {
        if self.running.contains(action) {
            return false;
        }
        self.failed = None;
        self.running.push(action.clone());
        self.look();
        true
    }

    fn runs(
        &mut self,
        action: Action,
        call: impl FnOnce(&dyn Engine) -> Result<(), String> + Send + 'static,
    ) {
        if self.begins(&action) {
            let own = action.clone();
            self.worker.run(
                move || Message::Did(own, Err(DID_NOT_WORK.to_owned())),
                move |engine| Message::Did(action, call(engine)),
            );
        }
    }

    // The menus.

    fn menu(&mut self, id: &str, world: &World, out: &mut Vec<Effect>) {
        if let Some(choice) = pause_choice(id) {
            // The menu of the icon closes the small window, so this is the one inside of it.
            if self.small.is_open {
                return self.runs(Action::PauseMenu, move |engine| engine.pause_ocr(choice));
            }
            return self.worker.go(move |engine| {
                if let Err(why) = engine.pause_ocr(choice) {
                    eprintln!("notedown: the OCR was not paused: {why}");
                }
            });
        }
        if let Some((_, edit)) = EDITS.iter().find(|(name, _)| *name == id) {
            return out.push(Effect::Edit(*edit));
        }
        match id {
            OPEN_LIBRARY_ID => self.open_library(None, world, out),
            SETTINGS_ID => self.open_settings(None, world, out),
            ABOUT_ID => self.open_settings(Some(SettingsPage::About), world, out),
            CHECK_UPDATES_ID => {
                self.open_settings(Some(SettingsPage::About), world, out);
                let asks = self.pages.check_update();
                self.do_asks(asks, out);
            }
            RESUME_OCR_ID => self.worker.go(|engine| {
                if let Err(why) = engine.resume_ocr() {
                    eprintln!("notedown: the OCR pause did not end: {why}");
                }
            }),
            QUIT_ID => self.ask_quit(world, out),
            SAVE_MARKDOWN_ID => self.save_from_menu(out),
            CLOSE_ID if self.small.is_open => self.hide_small(true, world.now, out),
            CLOSE_ID => out.push(Effect::CloseFront),
            _ => {}
        }
    }

    // Quit.

    /// Whether something would be cut off by Quit.
    fn is_busy(&self) -> bool {
        self.work.is_busy() || self.writing > 0 || self.engine.is_working()
    }

    fn ask_quit(&mut self, world: &World, out: &mut Vec<Effect>) {
        if !self.is_busy() {
            return self.quit(out);
        }
        self.quit_asked = true;
        if self.small.is_open {
            self.small.ui.opened();
            self.look();
        } else {
            self.show_small(Why::Asked(world.mouse), world, out);
            if !self.small.is_open {
                // There is no screen to ask on, and nobody who could answer.
                self.quit(out);
            }
        }
    }

    /// The one way out that is not the end of the Mac. The windows go at once, and all else stops on a
    /// thread.
    fn quit(&mut self, out: &mut Vec<Effect>) {
        let stop = self.stops(out);
        let inbox = self.inbox.clone();
        self.flow
            .quit_with(stop, move || inbox.send(Message::Stopped));
    }

    /// Hides all, and gives what stops the rest. That can block.
    fn stops(&mut self, out: &mut Vec<Effect>) -> impl FnOnce() + Send + 'static {
        self.leave();
        out.extend([Effect::HideAll, Effect::Dock(false)]);
        let engine = self.engine.clone();
        let (file, number, memory) = (self.file.clone(), self.file.number(), self.memory.clone());
        move || {
            file.write(number, &memory);
            engine.stop_for_good();
        }
    }

    /// A change of a file, for the scripted run. The made-up core refuses it a moment later.
    #[cfg(feature = "fake")]
    pub fn changes_a_file(&mut self) {
        let folder = notedown_app_model::actions::FolderAt {
            path: "INBOX".to_owned(),
            generation: 1,
        };
        self.files.run(self.work.new_folder(&folder, "New"));
    }

    #[cfg(feature = "fake")]
    pub fn has_work(&self) -> bool {
        self.work.is_busy()
    }

    /// The app ends now, whoever wants it: the Mac shuts down, for example. It returns when all has
    /// stopped, and asks nobody.
    pub fn end_now(&mut self) {
        if std::mem::replace(&mut self.has_ended, true) {
            return;
        }
        self.leave();
        self.file.write(self.file.number(), &self.memory);
        self.engine.stop_for_good();
    }

    fn leave(&mut self) {
        if !std::mem::replace(&mut self.is_quitting, true) {
            self.close_library();
            self.close_settings();
        }
    }

    fn write_memory(&self) {
        let (file, number, memory) = (self.file.clone(), self.file.number(), self.memory.clone());
        self.worker.go(move |_| file.write(number, &memory));
    }

    // The core.

    fn tell_core(&mut self, opened: bool) {
        let shown = Shown {
            panel: self.small.is_open,
            library: self.library.as_ref().is_some_and(|one| one.is_seen),
            settings: self.settings.as_ref().is_some_and(|one| one.is_seen),
        };
        if std::mem::replace(&mut self.told, shown) != shown || opened {
            self.engine.set_visible(shown, opened);
        }
    }
}

const DID_NOT_WORK: &str = "That did not work.";

/// The state, also after a panic in a frame. `None` while somebody further up on this thread has it.
pub fn lock(state: &Mutex<State>) -> Option<MutexGuard<'_, State>> {
    match state.try_lock() {
        Ok(state) => Some(state),
        Err(TryLockError::Poisoned(state)) => Some(state.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

pub fn library_id() -> ViewportId {
    ViewportId::from_hash_of("library")
}

pub fn settings_id() -> ViewportId {
    ViewportId::from_hash_of("settings")
}

fn nothing_known(notes: &NewNotes) -> Known<'_> {
    Known {
        status: None,
        address: None,
        update: None,
        notes,
        quit_asked: false,
        running: &[],
        failed: None,
    }
}

#[cfg(test)]
mod tests;
