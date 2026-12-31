//! A made-up library in memory, for the scripted run and for the tests of the shell. It reads and writes
//! only below the folder that it gets, and it starts no program.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use notedown_app_core::actions::{LoggedIn, ProcessLogs, ShownListing};
use notedown_app_core::config::{AppConfig, ExistingSetup, Mode, NotificationChoices};
use notedown_app_core::device_address::{Address, AddressState, Addresses, Kind, Mac};
use notedown_app_core::hand::{HandInfo, HandJob, HandLine, HandLook, Practice, Written};
use notedown_app_core::import_job::{BackupFolder, JobKind as SetupJob};
use notedown_app_core::info::{Info, Wanted};
use notedown_app_core::library::{
    Binding, CHANGED, Choice, Entry, EntryKind, FolderState, Found, Job, JobKind, JobState, Key,
    LibraryError, LibraryState, Listed, RecyclePage, StateView, UploadAsk, Which,
};
use notedown_app_core::login::Password;
use notedown_app_core::model::{LicenceFile, ModelState};
use notedown_app_core::notes::{NOTE_GONE, NoteSummary, ReadLists, ReadNew};
use notedown_app_core::notify::deliver::Authorization;
use notedown_app_core::page_image::write_share;
use notedown_app_core::pause::{OcrPause, PauseChoice, pause_for};
use notedown_app_core::process::ChildKind;
use notedown_app_core::review::{BlockView, NoteView, PageState, PageView};
use notedown_app_core::search::ContentHit;
use notedown_app_core::starts::{Starting, Starts};
use notedown_app_core::state::is_new_server;
use notedown_app_core::status::{
    Connection, DeviceStatus, OcrStatus, PipelineStatus, ServerStatus, Setup as Ready, Status,
    Subject,
};
use notedown_app_core::supervisor::{ChildState, Clock};
use notedown_app_core::update::install::InstallError;
use notedown_app_core::update::latest::Download;
use notedown_app_core::update::place::NotWritable;
use notedown_app_core::update::{Checked, UpdateInfo};
use notedown_app_model::settings::import_flow::Run;
use notedown_app_model::settings::setup::Found as Setups;

use crate::files::{FileCore, FindInBin};
use crate::shell::engine::{Engine, Saves, Shown};
use crate::shell::start::Places;
use crate::worker::Core;

#[path = "../tests/common/handwriting.rs"]
mod handwriting;
pub mod setup;

use setup::Setup;

const MINUTE: u64 = 60_000;
/// The pixels of a page of a Nomad.
const PAGE: [u32; 2] = [1404, 1872];
const PAGES: usize = 4;
const FOLDERS: [&str; 7] = [
    "INBOX",
    "EXPORT",
    "SCREENSHOT",
    "NOTE/Note",
    "NOTE/MyStyle",
    "NOTE/Note/Garden",
    "DOCUMENT/Document",
];
const TITLES: [&str; 5] = [
    "Garden plan",
    "Meeting",
    "Shopping",
    "Ideas for the shed",
    "Reading list",
];

pub struct FakeCore {
    places: Places,
    clock: Clock,
    notes: Vec<NoteSummary>,
    page: OnceLock<Arc<[u8]>>,
    searches: AtomicU64,
    said: Mutex<Said>,
    /// A backup runs.
    pub works: AtomicBool,
    /// Whether a job may start.
    pub starts: Starts,
    /// Somebody starts a job at the "look" whether one runs, right after it, or at the "download" of an update.
    pub begins_at: Mutex<&'static str>,
    /// The file of an update is there from an earlier try.
    pub has_file: AtomicBool,
    /// Nobody can change the app where it is.
    pub is_fixed: AtomicBool,
    /// This is the first start of the app.
    pub is_new: AtomicBool,
}

struct Said {
    account: Option<String>,
    /// All but the account.
    config: AppConfig,
    allowed: Authorization,
    /// The last line of the server.
    output: &'static str,
    /// The version that the search for a new one finds.
    update: Result<Option<&'static str>, &'static str>,
    update_notes: &'static str,
    pause: Option<OcrPause>,
    model: ModelState,
    hand: HandInfo,
    setup: Setup,
    /// What was called, in words.
    calls: Vec<String>,
    /// These calls fail with this reason.
    fails: Vec<(&'static str, &'static str)>,
    folders: Vec<(Saves, PathBuf)>,
}

fn no_model() -> ModelState {
    ModelState {
        installed: false,
        size_bytes: 0,
        folder: Some("/Users/somebody/models".to_owned()),
        files: Vec::new(),
        pulling: false,
        progress: None,
        problem: None,
        old_files: false,
        old_bytes: 0,
    }
}

/// All is well.
fn well(now: u64) -> Status {
    let running = || ChildState::Running {
        pid: 0,
        since_ms: 1,
    };
    Status {
        subject: Subject::default(),
        setup: Ready {
            mode: Mode::Local,
            ready: true,
            line: None,
            note: None,
        },
        server: ServerStatus {
            line: "Runs on this Mac".to_owned(),
            state: Some(running()),
            device_urls: Vec::new(),
        },
        pipeline: PipelineStatus {
            line: "Runs".to_owned(),
            state: running(),
        },
        device: DeviceStatus {
            line: None,
            name: Some("Nomad".to_owned()),
            last_sync_ms: Some(now.saturating_sub(4 * MINUTE)),
            syncing: false,
            online: true,
            files_changed: None,
        },
        ocr: OcrStatus {
            line: "Caught up".to_owned(),
            in_work: None,
            last_error: None,
            queued: 0,
            pending: 0,
            waiting: 0,
            last_run_ms: None,
            facts: true,
            token_refused: false,
            paused: false,
        },
        agents: Vec::new(),
        attention: Vec::new(),
        existing: ExistingSetup::default(),
        account: None,
        connection: Connection::Reached,
        first_sync_error: None,
    }
}

/// A handwriting that was learned, with two lines to look at.
fn hand() -> HandInfo {
    let texts = ["Water the tomatoes", "Buy new seeds"];
    let lines = texts.iter().zip(1..).map(|(text, page)| HandLine {
        id: format!("line {page}"),
        text: (*text).to_owned(),
        note: "NOTE/Note/Garden plan.note".to_owned(),
        page,
        strokes: handwriting::written(text, 30.0),
    });
    HandInfo {
        base: true,
        model: true,
        before: false,
        look: Some(HandLook {
            good: 64,
            ask: lines.collect(),
            left_out: 3,
            waiting: 0,
            unreadable: 0,
            landscape: 0,
            rare: "JQ".to_owned(),
        }),
        learning: false,
        stored: true,
        problem: None,
        running: None,
    }
}

impl FakeCore {
    pub fn new(places: Places, clock: Clock, notes: usize) -> Self {
        let now = clock();
        let notes = (0..notes).map(|n| {
            let title = match n / TITLES.len() {
                0 => TITLES[n].to_owned(),
                round => format!("{} {}", TITLES[n % TITLES.len()], round + 1),
            };
            let folder = if n % 3 == 0 { "INBOX" } else { "NOTE/Note" };
            NoteSummary {
                key: format!("key {n}"),
                path: format!("{folder}/{title}.note"),
                title,
                pages: PAGES,
                pages_with_text: PAGES,
                changed_ms: now.saturating_sub(n as u64 * 37 * MINUTE) as i64,
            }
        });
        let config = AppConfig {
            mode: Mode::Local,
            data_dir: "/Users/somebody/notedown-data".into(),
            email: Some("somebody@example.com".to_owned()),
            last_update_check_ms: Some(now),
            ..AppConfig::default()
        };
        Self {
            notes: notes.collect(),
            places,
            clock,
            page: OnceLock::new(),
            searches: AtomicU64::new(0),
            said: Mutex::new(Said {
                account: Some("somebody".to_owned()),
                config,
                allowed: Authorization::Allowed,
                output: "listening",
                update: Ok(None),
                update_notes: "What is new.",
                pause: None,
                model: no_model(),
                hand: hand(),
                setup: Setup::new(well(now)),
                calls: Vec::new(),
                fails: Vec::new(),
                folders: Vec::new(),
            }),
            works: AtomicBool::new(false),
            starts: Starts::default(),
            begins_at: Mutex::default(),
            has_file: AtomicBool::new(false),
            is_fixed: AtomicBool::new(false),
            is_new: AtomicBool::new(false),
        }
    }

    /// Where the made-up Supernote finds the made-up Mac.
    pub fn address(&self) -> Addresses {
        let at = |ip: [u8; 4], kind, name: &str, mac| Address {
            ip: ip.into(),
            port: 19072,
            kind,
            interface: name.to_owned(),
            mac,
            default_route: kind == Kind::WiFi,
            router: (kind == Kind::WiFi).then_some([192, 168, 1, 1].into()),
        };
        Addresses {
            names: vec!["garden-mac.fritz.box".to_owned()],
            ips: vec![
                at(
                    [192, 168, 1, 20],
                    Kind::WiFi,
                    "en0",
                    Some(Mac([0, 0, 0x5e, 0, 0x53, 1])),
                ),
                at([10, 8, 0, 2], Kind::Vpn, "utun4", None),
            ],
            state: AddressState::Stable,
            host_name: Some("garden-mac".to_owned()),
            ..Addresses::default()
        }
    }

    pub fn log_in(&self, account: Option<&str>) {
        self.said().account = account.map(str::to_owned);
    }

    /// What macOS allows from now on.
    pub fn allows(&self, allowed: Authorization) {
        self.said().allowed = allowed;
    }

    /// What there is of the handwriting from now on.
    pub fn has_hand(&self, change: impl FnOnce(&mut HandInfo)) {
        change(&mut self.said().hand);
    }

    /// The server says it.
    pub fn prints(&self, line: &'static str) {
        self.said().output = line;
    }

    /// What the next searches for a new version find.
    pub fn has_update(&self, update: Result<Option<&'static str>, &'static str>) {
        self.said().update = update;
    }

    /// What the notes of that version say.
    pub fn says_of_the_update(&self, notes: &'static str) {
        self.said().update_notes = notes;
    }

    /// From now on this call fails with this reason.
    pub fn fails(&self, call: &'static str, why: &'static str) {
        self.said().fails.push((call, why));
    }

    /// What was called since the last time, without the calls that only read.
    pub fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.said().calls)
    }

    fn said(&self) -> MutexGuard<'_, Said> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn call(&self, name: &str, what: &str) -> Result<(), String> {
        let mut said = self.said();
        said.calls.push(format!("{name} {what}").trim().to_owned());
        let fails = said.fails.iter().find(|(call, _)| *call == name);
        fails.map_or(Ok(()), |(_, why)| Err((*why).to_owned()))
    }

    fn at(&self, path: &str) -> Option<&NoteSummary> {
        self.notes.iter().find(|note| note.path == path)
    }

    fn begins(&self, now: &str) {
        let wanted = *self
            .begins_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if wanted == now && self.starts.may().is_ok() {
            self.works.store(true, Ordering::SeqCst);
        }
    }

    fn job(&self) -> Job {
        Job {
            id: 1,
            kind: JobKind::Change,
            label: "Change".to_owned(),
            done: 0,
            total: None,
            state: JobState::Failed,
            text: Some(NOT_HERE.to_owned()),
            question: None,
            result: None,
            drop_id: None,
            generation: 1,
        }
    }

    /// A page with a few lines on it. Made once, because it takes a moment.
    fn page(&self) -> Arc<[u8]> {
        let draw = || {
            let [width, height] = PAGE;
            let rows = (0..height).flat_map(|y| {
                let is_line = y % 90 < 4 && y > 200;
                (0..width).map(move |x| {
                    let is_word = is_line && x > 120 && x % 200 < 150 && x < width - 120;
                    if is_word { 30 } else { 255 }
                })
            });
            let rows: Vec<u8> = rows.collect();
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(png::ColorType::Grayscale);
            let written = encoder
                .write_header()
                .and_then(|mut writer| writer.write_image_data(&rows));
            // An empty file shows as a page that cannot be drawn.
            written.map(|()| bytes).unwrap_or_default().into()
        };
        self.page.get_or_init(draw).clone()
    }
}

const NOT_HERE: &str = "The made-up library does not do that.";

fn entry(id: usize, path: &str, kind: EntryKind, changed_ms: i64) -> Entry {
    Entry {
        id: id as u64,
        path: path.to_owned(),
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        kind,
        size: matches!(kind, EntryKind::File).then_some(420_000),
        md5: None,
        mtime_ms: changed_ms,
        writable: true,
    }
}

impl Core for FakeCore {
    fn binding(&self) -> Binding {
        Binding {
            generation: 1,
            account: self.said().account.clone(),
        }
    }

    fn state(&self) -> Option<StateView> {
        Some(StateView::of(LibraryState::Ready))
    }

    fn shown(&self, _: &[ShownListing], _: bool) {}

    fn list(&self, key: &Key, _: Option<&str>) -> Result<Listed, LibraryError> {
        let is_in = |path: &str| path.rsplit_once('/').map_or("", |(folder, _)| folder) == key.path;
        let folders = FOLDERS.iter().enumerate().filter(|(_, path)| is_in(path));
        let folders = folders.map(|(n, path)| entry(10_000 + n, path, EntryKind::Folder, 0));
        let files = self.notes.iter().enumerate();
        let files = files.filter(|(_, note)| !key.folders_only && is_in(&note.path));
        let files = files.map(|(n, note)| entry(n, &note.path, EntryKind::File, note.changed_ms));
        Ok(Listed {
            folder: FolderState {
                path: key.path.clone(),
                entries: folders.chain(files).collect(),
                complete: true,
                loading: false,
                error: None,
                generation: 1,
            },
            next: None,
            revision: 1,
        })
    }

    fn read_notes(&self) -> Result<ReadLists, String> {
        let new = self.notes.iter().take(3).map(|note| note.key.clone());
        Ok(ReadLists {
            all: self.notes.clone(),
            new: Ok(new.collect()),
            not_read: None,
        })
    }

    fn seen(&self, key: &str) -> Result<(), String> {
        self.call("seen", key)
    }

    fn seen_all(&self) -> Result<(), String> {
        self.call("seen all", "")
    }

    fn first_lines(&self, path: &str) -> Option<String> {
        self.at(path)
            .map(|note| format!("{}\nThe first line of it", note.title))
    }

    fn begin_search(&self) -> u64 {
        self.searches.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn end_search(&self, _: u64) {}

    fn find_names(&self, _: u64, text: &str, _: Option<&str>) -> Result<Found, LibraryError> {
        let found = self.notes.iter().enumerate();
        let found = found.filter(|(_, note)| note.title.contains(text));
        Ok(Found {
            entries: found
                .map(|(n, note)| entry(n, &note.path, EntryKind::File, note.changed_ms))
                .collect(),
            more: false,
        })
    }

    fn find_text(&self, _: u64, _: &str, _: Option<&str>) -> Result<Vec<ContentHit>, String> {
        Ok(Vec::new())
    }

    fn open_note(&self, path: &str, _: Option<&str>) -> Result<NoteView, String> {
        let note = self.at(path).ok_or(NOTE_GONE)?;
        let pages = (0..note.pages).map(|index| {
            let text = format!("# Page {}\n\nSome words of {}.", index + 1, note.title);
            PageView {
                index,
                page_id: format!("P{index}"),
                state: PageState::Done,
                markdown: text.clone(),
                blocks: vec![BlockView {
                    id: format!("b{index}"),
                    text,
                }],
                landscape: false,
            }
        });
        Ok(NoteView {
            key: Some(note.key.clone()),
            md5: Some("1".to_owned()),
            path: path.to_owned(),
            title: note.title.clone(),
            catching_up: false,
            pages: pages.collect(),
        })
    }

    fn close_note(&self, _: &str) {}

    fn note_renamed(&self, _: &str, _: &str) {}

    fn page_png(&self, _: &str, _: usize) -> Result<Arc<[u8]>, String> {
        Ok(self.page())
    }

    fn drop_page(&self, _: &str, _: usize) {}

    fn info(&self, _: Wanted<'_>) -> Info {
        Info::default()
    }
}

/// Nothing is changed here: each change says so.
impl FileCore for FakeCore {
    fn may_start(&self) -> Result<Starting, String> {
        self.starts.may()
    }

    fn binding(&self) -> Binding {
        Core::binding(self)
    }

    fn new_folder(&self, _: u64, _: &str, _: &str) -> Job {
        self.job()
    }

    fn rename(&self, _: u64, _: &Which, _: &str) -> Job {
        self.job()
    }

    fn move_to(&self, _: u64, _: &Which, _: &str) -> Job {
        self.job()
    }

    fn delete(&self, _: u64, _: &Which) -> (Job, Option<FindInBin>) {
        (self.job(), None)
    }

    fn restore(&self, _: u64, _: &str, _: Option<&str>) -> Job {
        self.job()
    }

    fn empty_bin(&self, _: u64) -> Job {
        self.job()
    }

    fn recycle(&self, _: u64, _: Option<&str>) -> Result<RecyclePage, LibraryError> {
        Ok(RecyclePage {
            items: Vec::new(),
            next: None,
        })
    }

    fn look_up(&self, _: u64, _: &str, _: EntryKind) -> Result<Option<u64>, String> {
        Ok(None)
    }

    fn download(&self, _: u64, _: &Which) -> Result<u64, String> {
        Err(NOT_HERE.to_owned())
    }

    fn add_files(&self, _: u64, paths: Vec<PathBuf>) -> Result<u64, String> {
        self.call("add files", &paths.len().to_string())?;
        Err(NOT_HERE.to_owned())
    }

    fn upload(
        &self,
        _: u64,
        _: u64,
        _: &str,
        _: bool,
        _: Option<bool>,
    ) -> Result<Option<UploadAsk>, String> {
        Err(NOT_HERE.to_owned())
    }

    fn save_pdf(&self, _: u64, _: &Which, target: &Path) -> Result<(), String> {
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        self.call("save pdf", &name)
    }

    fn reveal(&self, _: &str) -> Result<(), String> {
        Err(NOT_HERE.to_owned())
    }

    fn answer(&self, _: u64, _: Choice) -> Result<(), String> {
        Ok(())
    }

    fn retry(&self, _: u64) -> Result<(), String> {
        Ok(())
    }

    fn cancel(&self, _: u64) {}

    fn cancel_drop(&self, _: u64) {}
}

impl Engine for FakeCore {
    fn refuse_jobs(&self, refuses: bool) {
        self.starts.refuse(refuses);
    }

    fn jobs_let_in(&self) -> u64 {
        self.starts.let_in()
    }

    fn account(&self) -> Option<String> {
        self.said().account.clone()
    }

    fn set_visible(&self, shown: Shown, opened: bool) {
        let parts = [
            (shown.panel, "panel"),
            (shown.library, "library"),
            (shown.settings, "settings"),
            (opened, "opened"),
        ];
        let parts: Vec<_> = parts.iter().filter(|one| one.0).map(|one| one.1).collect();
        let _ = self.call("visible", &parts.join(" "));
    }

    fn library_again(&self) {
        let _ = self.call("library again", "");
    }

    fn clock_moved(&self) {
        let _ = self.call("clock moved", "");
    }

    fn look_at_address(&self) {
        let _ = self.call("look at address", "");
    }

    fn is_working(&self) -> bool {
        let works = self.works.load(Ordering::SeqCst) || self.starts.is_starting();
        let works = works || self.has_job().is_some() || self.said().model.pulling;
        self.begins("look");
        works
    }

    fn pause(&self) -> Option<OcrPause> {
        self.said().pause
    }

    fn config(&self) -> AppConfig {
        let said = self.said();
        let account = said.account.clone();
        AppConfig {
            email: said.config.email.clone().filter(|_| account.is_some()),
            account,
            ..said.config.clone()
        }
    }

    fn program(&self) -> String {
        "/Applications/Notedown.app/Contents/MacOS/notedown".to_owned()
    }

    fn look_outside(&self) {
        let _ = self.call("look outside", "");
    }

    fn read_new(&self) -> Result<ReadNew, String> {
        self.call("read new", "")?;
        Ok(ReadNew {
            notes: self.notes.iter().take(3).cloned().collect(),
            not_read: None,
        })
    }

    fn dismiss_reset(&self) -> Result<(), String> {
        self.call("dismiss reset", "")
    }

    fn try_again(&self, _: ChildKind) -> Result<(), String> {
        self.call("try again", "")
    }

    fn check_again(&self) {
        let _ = self.call("check again", "");
    }

    fn check(&self) -> Result<(), String> {
        self.call("check", "")?;
        self.knows(|_| {});
        Ok(())
    }

    fn create_account(&self, name: &str, email: &str, _: Password) -> Result<LoggedIn, String> {
        self.make_account(name, email)
    }

    fn find_setups(&self) -> Setups {
        self.find()
    }

    fn see_first_sync(&self) -> Result<(), String> {
        self.call("see first sync", "")?;
        self.said().config.setup.sync_acknowledged = true;
        Ok(())
    }

    fn begin_job(&self, run: &Run) -> Result<(), String> {
        self.begin(run)
    }

    fn pause_backup(&self) -> Result<(), String> {
        self.pause_job()
    }

    fn running_job(&self) -> Option<SetupJob> {
        self.has_job()
    }

    fn backup_found(&self) -> Option<(PathBuf, BackupFolder)> {
        self.found_backup()
    }

    fn free_backup_folder(&self) -> Option<PathBuf> {
        Some(self.free_folder())
    }

    fn snbak_found(&self) -> Option<(PathBuf, u64)> {
        self.snbak()
    }

    fn use_snbak(&self, file: &Path) -> Result<(PathBuf, u64), String> {
        self.take_snbak(file)
    }

    fn pause_ocr(&self, choice: PauseChoice) -> Result<(), String> {
        self.call("pause", "")?;
        self.said().pause = Some(pause_for(choice, (self.clock)()));
        Ok(())
    }

    fn resume_ocr(&self) -> Result<(), String> {
        self.call("resume", "")?;
        self.said().pause = None;
        Ok(())
    }

    fn note_with_text(&self, path: &str) -> Result<NoteSummary, String> {
        self.call("note", path)?;
        self.at(path).cloned().ok_or_else(|| NOTE_GONE.to_owned())
    }

    fn markdown(&self, key: &str, account: Option<&str>) -> Result<String, String> {
        if self.said().account.as_deref() != account {
            return Err(CHANGED.to_owned());
        }
        self.call("markdown", key)?;
        Ok(format!("The text of {key}\n"))
    }

    fn save_folder(&self, what: Saves) -> PathBuf {
        let said = self.said();
        let last = said.folders.iter().rev().find(|(of, _)| *of == what);
        last.map_or_else(|| self.places.downloads.clone(), |(_, to)| to.clone())
    }

    fn keep_save_folder(&self, what: Saves, folder: &Path) {
        self.said().folders.push((what, folder.to_owned()));
    }

    fn share_file(&self, name: &str, png: &[u8]) -> Result<PathBuf, String> {
        self.call("share", name)?;
        write_share(&self.places.cache, name, png)
    }

    fn open_own_link(&self, url: &str) -> Result<(), String> {
        self.call("open own link", url)
    }

    fn open_link(&self, url: &str) -> Result<(), String> {
        self.call("open link", url)
    }

    fn notification_permission(&self) -> Authorization {
        self.said().allowed
    }

    fn set_notifications(&self, choices: NotificationChoices) -> Result<Authorization, String> {
        self.call("notices", "")?;
        let mut said = self.said();
        said.config.notifications = choices;
        Ok(said.allowed)
    }

    fn has_login(&self) -> bool {
        self.said().account.is_some()
    }

    fn log_in_and_connect(&self, email: &str, _: Password) -> Result<LoggedIn, String> {
        let _start = self.starts.may()?;
        self.call("log in", email)?;
        let mut said = self.said();
        said.account = email.split('@').next().map(str::to_owned);
        said.config.email = Some(email.to_owned());
        drop(said);
        Ok(LoggedIn {
            config: Engine::config(self),
            keychain: None,
            not_connected: None,
        })
    }

    fn log_out(&self) -> Result<(), String> {
        self.call("log out", "")?;
        self.said().account = None;
        Ok(())
    }

    fn set_place(
        &self,
        mode: Mode,
        folder: &str,
        address: Option<String>,
        at_login: &dyn Fn(),
    ) -> Result<Option<String>, String> {
        self.call("place", folder)?;
        let before = Engine::config(self);
        let mut said = self.said();
        if is_new_server(&before, mode, folder, address.as_deref()) {
            said.account = None;
        }
        said.config.mode = mode;
        said.config.data_dir = folder.into();
        said.config.server_url = address;
        said.config.setup.autostart_offered |= mode == Mode::Local;
        drop(said);
        self.starts_at(mode);
        if mode == Mode::Local && before.mode != Mode::Local {
            at_login();
        }
        Ok(None)
    }

    fn start_programs(&self) -> Result<(), String> {
        self.call("start", "")
    }

    fn stop_programs(&self) {
        let _ = self.call("stop programs", "");
    }

    fn process_logs(&self) -> ProcessLogs {
        ProcessLogs {
            server: vec![self.said().output.to_owned()],
            pipeline: Vec::new(),
        }
    }

    fn connect_ocr(&self, _: Password) -> Result<(), String> {
        let _start = self.starts.may()?;
        self.call("connect ocr", "")
    }

    fn set_markdown_folder(&self, folder: PathBuf) -> Result<(), String> {
        self.call("markdown folder", &folder.display().to_string())?;
        let mut said = self.said();
        if let Some(account) = said.account.clone() {
            said.config.markdown_dirs.insert(account, folder);
        }
        Ok(())
    }

    fn show_markdown_folder(&self) -> Result<(), String> {
        self.call("show markdown folder", "")
    }

    fn set_model_idle(&self, minutes: u32) -> Result<(), String> {
        self.call("model idle", &minutes.to_string())?;
        self.said().config.model_idle_minutes = minutes;
        Ok(())
    }

    fn model(&self) -> ModelState {
        self.said().model.clone()
    }

    fn model_licences(&self) -> Result<Vec<LicenceFile>, String> {
        self.call("licences", "")?;
        Ok(vec![LicenceFile {
            model: "Qwen3.5-4B".to_owned(),
            page: "https://huggingface.co/Qwen/Qwen3.5-4B".to_owned(),
            licence: "Apache-2.0".to_owned(),
            licensor: "Qwen team".to_owned(),
        }])
    }

    fn pull_model(&self) -> Result<(), String> {
        let _start = self.starts.may()?;
        self.call("pull model", "")?;
        self.said().model.pulling = true;
        Ok(())
    }

    fn pause_model(&self) -> ModelState {
        let _ = self.call("pause model", "");
        let model = &mut self.said().model;
        model.pulling = false;
        model.clone()
    }

    fn remove_model(&self) -> Result<ModelState, String> {
        self.call("remove model", "")?;
        self.said().model = no_model();
        Ok(no_model())
    }

    fn clean_old_model(&self) -> Result<ModelState, String> {
        self.call("clean old model", "")?;
        Ok(self.model())
    }

    fn hand(&self, from: Option<&str>) -> Result<HandInfo, String> {
        self.call("hand", from.unwrap_or_default())?;
        Ok(self.said().hand.clone())
    }

    fn start_hand(&self, job: HandJob) -> Result<(), String> {
        let _start = self.starts.may()?;
        self.call("start hand", &format!("{job:?}"))
    }

    fn stop_hand(&self) -> Result<HandInfo, String> {
        self.call("stop hand", "")?;
        Ok(self.said().hand.clone())
    }

    fn answer_hand(&self, id: &str, text: Option<&str>, leave_out: bool) -> Result<(), String> {
        self.call("answer hand", &format!("{id} {text:?} {leave_out}"))
    }

    fn practise(&self, count: usize) -> Result<Practice, String> {
        self.call("practise", &count.to_string())?;
        let sentences = vec!["Quick jays vex a big fox.".to_owned(); count];
        Ok(Practice { sentences })
    }

    fn write_by_hand(&self, text: &str, seed: u64) -> Result<Written, String> {
        self.call("write by hand", &format!("{text} {seed}"))?;
        Ok(Written {
            strokes: handwriting::written(text, 1.0),
            hard_to_read: false,
        })
    }

    fn swap_hand(&self) -> Result<HandInfo, String> {
        self.call("swap hand", "")?;
        Ok(self.said().hand.clone())
    }

    fn export_hand(&self, target: &dyn Fn() -> Option<PathBuf>) -> Result<Option<PathBuf>, String> {
        self.call("export hand", "")?;
        Ok(target())
    }

    fn delete_hand(&self) -> Result<HandInfo, String> {
        self.call("delete hand", "")?;
        let mut said = self.said();
        said.hand = HandInfo {
            model: false,
            before: false,
            look: None,
            stored: false,
            ..said.hand.clone()
        };
        Ok(said.hand.clone())
    }

    fn check_update(&self) -> Checked<Download> {
        self.call("check update", "")?;
        let (found, notes) = {
            let said = self.said();
            (said.update?, said.update_notes)
        };
        Ok(found.map(|version| {
            let info = UpdateInfo {
                version: version.to_owned(),
                notes: Some(notes.to_owned()),
            };
            let download = Download {
                url: String::new(),
                signature: String::new(),
            };
            (info, download)
        }))
    }

    fn update_checked(&self, at_ms: u64) {
        self.said().config.last_update_check_ms = Some(at_ms);
    }

    fn prepare_update(
        &self,
        version: &str,
        _: &Download,
        progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<(), InstallError> {
        let done = self.call("prepare update", version);
        if self.is_fixed.load(Ordering::SeqCst) {
            return Err(InstallError::NotWritable(NotWritable::NoRight));
        }
        if self.has_file.load(Ordering::SeqCst) {
            return done.map_err(InstallError::Failed);
        }
        progress(12_000_000, Some(34_000_000));
        self.begins("download");
        done.map_err(InstallError::Failed)?;
        progress(34_000_000, Some(34_000_000));
        Ok(())
    }

    fn install_update(&self) -> Result<(), InstallError> {
        self.call("install update", "")
            .map_err(InstallError::Failed)
    }

    fn start_again(&self) -> Result<(), String> {
        self.call("start again", "")
    }

    fn take_first_start(&self) -> bool {
        self.is_new.swap(false, Ordering::SeqCst)
    }

    fn stop_for_good(&self) {
        let _ = self.call("stop", "");
        #[cfg(feature = "fake")]
        println!("the core stopped");
    }
}
