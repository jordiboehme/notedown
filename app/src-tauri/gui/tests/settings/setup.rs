//! The page Setup: how it opens, what each step shows, and the way through it with the mouse and the keys.

use std::path::Path;
use std::sync::Arc;

use notedown_app_core::config::{SetupRecord, SyncCheck, SyncMark};
use notedown_app_core::import_job::{
    BackupFolder, Checked, JobEvent, JobKind, JobProgress, JobResult,
};
use notedown_app_core::model::ModelState;
use notedown_app_core::setup::{ExistingAccount, ExistingFolder, PipelineFolder, ServerFolder};
use notedown_app_core::status::Connection;
use notedown_app_core::supervisor::ChildState;
use notedown_app_core::token::token_key;
use notedown_app_model::settings::checklist::StepId;
use notedown_app_model::settings::import_flow::{Command, Press, Reply, Run as Job, Stage};
use notedown_app_model::settings::model_files::{ModelAnswer, ModelAsk};
use notedown_app_model::settings::setup::{AccountForm, Found};
use notedown_gui::metrics;
use notedown_gui::widgets::name_clashes;
use serde_json::{Value, json};

use super::*;

const HOME: &str = "/Users/mia";
const FOLDER: &str = "/Users/mia/supernote-backup-2026-12-13";
const SNBAK: &str = "/Users/mia/Downloads/mia.snbak";
const SUPERNOTE: &str = "http://192.168.1.50:8089";
const URL: &str = "http://192.168.1.20:19072";

const SERVER: &str = "1. Choose the server";
const ACCOUNT: &str = "2. Log in";
const CONNECTION: &str = "3. Check the connection";
const MODEL: &str = "4. Download the OCR model";
const IMPORT: &str = "5. Back up and import the Supernote";
const DEVICE: &str = "6. Connect the Supernote";
const AGENT: &str = "7. Connect an agent";
const STEPS: [&str; 7] = [SERVER, ACCOUNT, CONNECTION, MODEL, IMPORT, DEVICE, AGENT];

/// A Mac that never had Notedown.
fn new_mac() -> AppConfig {
    AppConfig {
        data_dir: "/Users/mia/notedown-data".into(),
        notifications: NotificationChoices::default(),
        ..AppConfig::default()
    }
}

/// Everything answers, and nothing is imported.
fn works() -> Status {
    let mut now = well();
    now.server.state = Some(facts::running());
    now.connection = Connection::Reached;
    now.device.last_sync_ms = None;
    now.agents.clear();
    now.existing.pipeline = true;
    now.ocr.token_refused = false;
    now.account = Some(ImportState {
        imported: Some(false),
        app_data_imported: Some(false),
    });
    now
}

fn imported(files: bool, digests: bool) -> Status {
    let mut now = works();
    now.account = Some(ImportState {
        imported: Some(files),
        app_data_imported: Some(digests),
    });
    now
}

/// All is imported, and the Supernote synced.
fn synced() -> Status {
    let mut now = imported(true, true);
    now.device.last_sync_ms = Some(NOW - facts::HOUR);
    now
}

fn nothing_runs() -> Status {
    let mut now = works();
    now.server.state = Some(ChildState::Stopped);
    now.connection = Connection::Unknown;
    now.account = None;
    now
}

/// The first sync after the import was checked.
fn first_sync(config: &AppConfig, files: u64, folders: u64, digests: Option<u64>) -> AppConfig {
    let key = token_key(config).expect("a login");
    let mut config = config.clone();
    config.setup = SetupRecord {
        sync_mark: Some(SyncMark {
            key,
            seq: 1,
            at_ms: NOW - 2 * facts::HOUR,
            sync_at_mark: None,
        }),
        sync_checked: Some(SyncCheck {
            files,
            folders,
            digests,
            ..SyncCheck::default()
        }),
        ..config.setup
    };
    config
}

/// What the page finds on this Mac.
#[derive(Clone)]
struct Mac {
    config: AppConfig,
    status: Option<Status>,
    folders: Vec<ExistingFolder>,
    model: ModelState,
    backup: Option<BackupFolder>,
    snbak_ms: Option<u64>,
}

impl Mac {
    fn new(config: AppConfig, status: Status) -> Self {
        Self {
            config,
            status: Some(status),
            folders: Vec::new(),
            model: ocr::installed(),
            backup: None,
            snbak_ms: None,
        }
    }

    /// Up to the import all is done.
    fn before_the_import() -> Self {
        Self::new(config(), works())
    }

    fn with_backup(mut self, holds: BackupFolder) -> Self {
        self.config.setup.backup_dir = Some(FOLDER.into());
        self.config.setup.backup_url = Some(SUPERNOTE.to_owned());
        self.backup = Some(holds);
        self
    }

    fn without_model(mut self) -> Self {
        self.model = ocr::missing();
        self
    }

    fn finds(mut self, folder: ExistingFolder) -> Self {
        self.folders.push(folder);
        self
    }

    fn answer(&self, ask: &Ask) -> Answer {
        match ask {
            Ask::HasLogin(number) => Answer::HasLogin(*number, self.config.account.is_some()),
            Ask::Model(ModelAsk::Read(number)) => {
                Answer::Model(ModelAnswer::Read(*number, Some(self.model.clone())))
            }
            Ask::Model(ask) => Answer::Model(ocr::well(ask)),
            Ask::Find(number) => Answer::Found(
                *number,
                Found {
                    home: Some(HOME.into()),
                    folders: self.folders.clone(),
                },
            ),
            Ask::SeeFirstSync => Answer::FirstSyncSeen(Ok(())),
            Ask::Import(command) => Answer::Import(match command {
                Command::ReadFolder(number) => {
                    let found = self.backup.clone().map(|holds| (FOLDER.into(), holds));
                    Reply::Folder(*number, Ok(found))
                }
                Command::FindFolder(number) => Reply::Found(*number, Some(FOLDER.into())),
                Command::ReadSnbak(number) => {
                    Reply::Snbak(*number, self.snbak_ms.map(|ms| (SNBAK.into(), ms)))
                }
                Command::ReadJob(number) => Reply::Job(*number, None),
                Command::Run(turn, _) => Reply::Began(*turn, Ok(())),
                Command::UseSnbak(number, file) => {
                    Reply::SnbakUsed(*number, Ok((file.clone(), NOW - facts::HOUR)))
                }
                _ => return ask.lost(),
            }),
            _ => ask.lost(),
        }
    }

    /// The page with the answers to all that it asks when it opens.
    fn page(&self) -> Settings {
        let mut settings = Settings::new(self.config.clone(), PROGRAM.to_owned());
        settings.know_address(facts::address::wifi());
        if let Some(status) = &self.status {
            told(&mut settings, status);
        }
        let asks = settings.open(SettingsPage::Setup);
        self.answers(&mut settings, asks);
        settings
    }

    fn answers(&self, settings: &mut Settings, asks: Vec<Ask>) {
        for ask in asks {
            let next = settings.answer(self.answer(&ask), NOW);
            self.answers(settings, next);
        }
    }

    fn shown(&self, size: Vec2) -> Shown {
        self.shows(size, self.page())
    }

    fn shows(&self, size: Vec2, settings: Settings) -> Shown {
        let status = self.status.as_ref();
        Shown::new(Theme::Light, size, settings, status, &self.config)
    }

    /// The backup is there and was checked.
    fn checked(plan: Value) -> (Self, Settings) {
        let mac = Self::before_the_import().with_backup(complete(NOW - 2 * facts::HOUR));
        let mut settings = mac.page();
        mac.press(&mut settings, Press::Check);
        ends(&mut settings, JobKind::ImportDryRun, plan);
        (mac, settings)
    }

    fn press(&self, settings: &mut Settings, press: Press) {
        let asks = settings.press_import(press, NOW);
        assert!(
            !asks.is_empty() || matches!(press, Press::Tick(..)),
            "{press:?}"
        );
        self.answers(settings, asks);
    }
}

/// The status about the place and the account of now.
fn told(settings: &mut Settings, status: &Status) {
    let mut status = status.clone();
    status.subject = settings.subject();
    settings.know_status(&status, NOW);
}

fn time(ms: u64) -> String {
    use notedown_app_model::time::LocalTime;
    // The day of all of these tests.
    let day = if ms >= Utc.midnight(NOW, 0) {
        "13"
    } else {
        "11"
    };
    format!("2026-12-{day}T{}:00.000Z", Utc.clock(ms))
}

fn complete(ms: u64) -> BackupFolder {
    BackupFolder::Complete { time: time(ms) }
}

fn resumable(ms: u64) -> BackupFolder {
    BackupFolder::Resumable { time: time(ms) }
}

fn plan(change: impl Fn(&mut Value)) -> Value {
    let mut plan = json!({
        "folders": [
            {"source": "Note", "target": "NOTE/Note", "files": 1204, "folders": 41, "bytes": 3_402_000_000_u64},
            {"source": "Document", "target": "DOCUMENT/Document", "files": 37, "folders": 3, "bytes": 212_500_000},
            {"source": "EXPORT", "target": "NOTE/EXPORT", "files": 12, "folders": 0, "bytes": 8_100_000},
        ],
        "skipped": [{"path": "REMOVABLE0", "reason": "it is on the SD card"}],
        "errors": [], "filesPresent": 0, "files": 1253, "bytes": 3_622_600_000_u64, "needsReplace": false,
    });
    change(&mut plan);
    plan
}

fn on_server(files: u64) -> Value {
    plan(|plan| {
        plan["filesPresent"] = files.into();
        plan["needsReplace"] = true.into();
    })
}

fn digests() -> Value {
    json!({
        "dryRun": true, "digests": 48, "groups": 5, "marks": 12, "leftToDevice": ["a"],
        "withoutGroup": ["b"], "skipped": ["c", "d"], "replaced": 0,
    })
}

fn ends(settings: &mut Settings, kind: JobKind, json: Value) {
    let is_check = matches!(kind, JobKind::ImportDryRun | JobKind::AppDataDryRun);
    let done = JobResult {
        kind,
        ok: json.get("error").is_none(),
        json,
        checked: is_check.then(|| Arc::new(Checked::backup(&config(), Path::new(FOLDER)))),
    };
    settings.hear_job(JobEvent::Done(done), NOW);
}

fn fails(settings: &mut Settings, kind: JobKind, why: &str) -> Vec<Ask> {
    let text = why.to_owned();
    settings.hear_job(JobEvent::Failed { kind, text }, NOW)
}

fn goes(settings: &mut Settings, kind: JobKind, change: impl Fn(&mut JobProgress)) {
    let mut progress = JobProgress {
        kind,
        files: None,
        bytes: None,
        done: None,
        total: None,
        phase: None,
    };
    change(&mut progress);
    settings.hear_job(JobEvent::Progress(progress), NOW);
}

fn server_in(path: &str, names: &[&str]) -> ExistingFolder {
    let account = |name: &&str| ExistingAccount {
        slug: (*name).to_owned(),
        email: format!("{name}@example.com"),
        imported: false,
    };
    ExistingFolder {
        path: path.into(),
        server: Some(ServerFolder {
            accounts: names.iter().map(account).collect(),
        }),
        pipeline: None,
    }
}

fn ocr_in(path: &str) -> ExistingFolder {
    ExistingFolder {
        path: path.into(),
        server: None,
        pipeline: Some(PipelineFolder {
            url: Some(URL.to_owned()),
        }),
    }
}

impl Shown {
    fn change(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings.borrow_mut());
        self.window.run();
    }

    /// Whether the title of a done step says that its controls are there. `None` for one without this.
    fn is_open(&self, step: &str) -> Option<bool> {
        let title = self
            .window
            .query_by_role_and_label(Role::Button, step)
            .map(|node| node.accesskit_node().data().is_expanded());
        title.flatten()
    }

    /// Opens every step that is closed.
    fn opens_all(&mut self) {
        for step in STEPS {
            if self.is_open(step) == Some(false) {
                self.click(step);
            }
        }
    }

    fn top(&self, step: &str) -> f32 {
        self.place(step).top()
    }

    /// Where Tab goes behind the sidebar.
    fn stops(&mut self) -> Vec<String> {
        let first = SettingsPage::ALL.len();
        let mut stops = Vec::new();
        for _ in 0..200 {
            press(&mut self.window, Key::Tab);
            let name = focused(&self.window);
            if stops.len() > first && name.as_deref() == Some("General") {
                break;
            }
            stops.push(name.expect("a name"));
        }
        stops.split_off(first)
    }

    /// What the step says beside its title.
    fn says(&self, step: &str) -> String {
        let node = self.window.get_by(|node| {
            matches!(node.role(), Role::Button | Role::Heading)
                && node.label().as_deref() == Some(step)
        });
        node.accesskit_node().value().expect("a state")
    }
}

/// A window with the room for the whole page.
fn all() -> Vec2 {
    whole(3400.0)
}

// How the page opens.

#[test]
fn it_says_that_it_looks_until_all_is_known() {
    let mac = Mac {
        status: None,
        ..Mac::before_the_import()
    };
    let mut shown = mac.shown(SETTINGS_SIZE);
    assert!(heard(&shown).contains("Looking at the setup..."));
    assert!(!heard(&shown).contains(SERVER));
    shown.change(|settings| told(settings, &works()));
    assert!(!heard(&shown).contains("Looking at the setup..."));
    assert!(heard(&shown).contains(SERVER));
}

#[test]
fn it_opens_with_the_step_to_do_at_the_top() {
    for size in [SETTINGS_SIZE, SETTINGS_MIN] {
        let mut shown = Mac::before_the_import().shown(size);
        let top = shown.top(IMPORT);
        assert!((0.0..40.0).contains(&top), "{size:?}: {top}");
        // The one above it does something, and nothing jumps.
        shown.change(|settings| told(settings, &nothing_runs()));
        shown.change(|settings| told(settings, &works()));
        assert_eq!(shown.top(IMPORT), top, "{size:?}");
        shown.change(|settings| settings.type_backup_address("http://x".to_owned()));
        assert_eq!(shown.top(IMPORT), top, "{size:?}");
    }
    // Nothing is chosen: it opens at its name.
    let shown = Mac::new(new_mac(), nothing_runs()).shown(SETTINGS_SIZE);
    let title = shown.window.get_by_role_and_label(Role::Heading, "Setup");
    assert!(title.rect().top() > 0.0);
}

/// A step above what somebody reads gets its rows back, so all below would move.
#[test]
fn what_somebody_reads_stays_where_it_is() {
    let mut shown = Mac::before_the_import().shown(SETTINGS_SIZE);
    let top = shown.top(IMPORT);
    let before = shown.place("Backup folder");
    shown.change(|settings| told(settings, &nothing_runs()));
    // Step 1 has "Start" now, and the form of step 1 is open.
    assert!(heard(&shown).contains("The server is stopped. Press Start."));
    assert_eq!(shown.top(IMPORT), top);
    shown.change(|settings| told(settings, &works()));
    assert_eq!(shown.place("Backup folder"), before);
}

#[test]
fn a_done_step_opens_with_a_click_and_the_keys() {
    let mut shown = Mac::before_the_import().shown(all());
    for step in [SERVER, ACCOUNT, CONNECTION, MODEL] {
        assert_eq!(shown.is_open(step), Some(false), "{step}");
        assert!(shown.says(step).starts_with("Done. "), "{step}");
    }
    assert!(!shown.has("Save") && !shown.has("Check again"));
    shown.click(CONNECTION);
    assert_eq!(shown.is_open(CONNECTION), Some(true));
    assert!(shown.has("Check again") && !shown.has("Log in"));
    for key in [Key::Enter, Key::Space] {
        shown.tab_to(ACCOUNT);
        press(&mut shown.window, key);
        assert_eq!(shown.is_open(ACCOUNT), Some(true));
        assert!(shown.has("Log in"));
        assert_eq!(shown.focused().as_deref(), Some(ACCOUNT));
        press(&mut shown.window, key);
        assert_eq!(shown.is_open(ACCOUNT), Some(false));
    }
    // What is to do cannot be closed.
    assert_eq!(shown.is_open(IMPORT), None);
    assert_eq!(shown.is_open(DEVICE), None);
    assert!(shown.asked().is_empty());
}

/// Somebody opened it, so it is open until the page opens the next time.
#[test]
fn an_open_step_is_closed_the_next_time() {
    let mut shown = Mac::before_the_import().shown(all());
    shown.click(ACCOUNT);
    shown.change(|settings| told(settings, &works()));
    assert_eq!(shown.is_open(ACCOUNT), Some(true));
    shown.click("General");
    shown.click("Setup");
    let mac = Mac::before_the_import();
    let asks: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    for ask in asks {
        if let Action::Ask(ask) = ask {
            shown.answer(mac.answer(&ask));
        }
    }
    assert_eq!(shown.is_open(ACCOUNT), Some(false));
}

#[test]
fn a_step_that_waits_shows_no_controls() {
    let mut shown = Mac::new(new_mac(), nothing_runs()).shown(all());
    assert_eq!(shown.says(SERVER), "To do. Choose where the server runs.");
    assert_eq!(shown.says(ACCOUNT), "Waiting. Do step 1 first.");
    assert!(!heard(&shown).contains("E-mail"));
    assert_eq!(shown.is_open(ACCOUNT), None);
    // Steps 4 and 7 wait for nothing.
    assert!(heard(&shown).contains("Copy MCP config"));
    assert_eq!(
        shown.stops().last().map(String::as_str),
        Some("Copy"),
        "the box of the config"
    );
}

// Names, Tab and VoiceOver.

/// Every page that somebody can see, each with all of its steps open.
fn every_page() -> Vec<(&'static str, Mac, Settings)> {
    let mut all = Vec::new();
    let mut add = |name, mac: Mac, change: &dyn Fn(&Mac, &mut Settings)| {
        let mut settings = mac.page();
        change(&mac, &mut settings);
        all.push((name, mac, settings));
    };
    let still = |_: &Mac, _: &mut Settings| {};
    add("new", Mac::new(new_mac(), nothing_runs()), &still);
    add(
        "found",
        Mac::new(new_mac(), nothing_runs())
            .without_model()
            .finds(server_in("/Users/mia/notedown-data", &["mia"]))
            .finds(ocr_in("/Users/mia/notedown-mac")),
        &still,
    );
    add(
        "account",
        Mac::new(nobody(config()), works()),
        &|_, settings| {
            settings.choose_account_form(notedown_app_model::settings::setup::AccountForm::Create);
        },
    );
    add("import", Mac::before_the_import(), &still);
    let backup = |ms| Mac::before_the_import().with_backup(complete(ms));
    let resume = Mac::before_the_import().with_backup(resumable(NOW - 2 * facts::HOUR));
    add("paused", resume.clone(), &still);
    add("backing up", resume.clone(), &|mac, settings| {
        mac.press(settings, Press::Resume);
        goes(settings, JobKind::Backup, |now| {
            now.files = Some(412);
            now.bytes = Some(1_234_500_000);
        });
    });
    add("backup failed", resume, &|mac, settings| {
        mac.press(settings, Press::Resume);
        let end = json!({"error": "Two files could not be copied.", "stale": [], "errors": [
            {"path": "Note/Garden/Beds.note", "message": "the connection was closed"},
            {"path": "Document/Seeds.pdf", "message": "the Supernote did not answer"},
        ]});
        let done = JobEvent::Done(JobResult {
            kind: JobKind::Backup,
            ok: false,
            json: end,
            checked: None,
        });
        let asks = settings.hear_job(done, NOW);
        mac.answers(settings, asks);
    });
    add("too old", backup(NOW - 48 * facts::HOUR), &still);
    let recent = || backup(NOW - 2 * facts::HOUR);
    add("review", recent(), &|mac, settings| {
        mac.press(settings, Press::Check);
        ends(settings, JobKind::ImportDryRun, plan(|_| {}));
    });
    add("review replace", recent(), &|mac, settings| {
        mac.press(settings, Press::Check);
        ends(settings, JobKind::ImportDryRun, on_server(7));
    });
    add("review errors", recent(), &|mac, settings| {
        mac.press(settings, Press::Check);
        ends(
            settings,
            JobKind::ImportDryRun,
            plan(|plan| {
                plan["errors"] = json!(["Note/Garden/Beds.note is not in the backup any more"]);
            }),
        );
    });
    add("review empty", recent(), &|mac, settings| {
        mac.press(settings, Press::Check);
        let none = json!({"folders": [], "skipped": [], "errors": [], "filesPresent": 0,
            "files": 0, "bytes": 0, "needsReplace": false});
        ends(settings, JobKind::ImportDryRun, none);
    });
    add("importing", recent(), &|mac, settings| {
        mac.press(settings, Press::Check);
        ends(settings, JobKind::ImportDryRun, plan(|_| {}));
        mac.press(settings, Press::Import);
        goes(settings, JobKind::Import, |now| {
            now.phase = Some("importing".to_owned());
            now.done = Some(812);
            now.total = Some(1253);
        });
    });
    add("import failed", recent(), &|mac, settings| {
        mac.press(settings, Press::Check);
        ends(settings, JobKind::ImportDryRun, plan(|_| {}));
        mac.press(settings, Press::Import);
        let asks = fails(settings, JobKind::Import, "the disk is full");
        mac.answers(settings, asks);
    });
    let files = || Mac::new(config(), imported(true, false));
    add("digests", files(), &still);
    let choose = |mac: &Mac, settings: &mut Settings| {
        mac.press(settings, Press::ChooseSnbak);
        let asks = settings.answer(Answer::SnbakFile(SNBAK.into()), NOW);
        mac.answers(settings, asks);
    };
    add("digests review", files(), &|mac, settings| {
        choose(mac, settings);
        ends(settings, JobKind::AppDataDryRun, digests());
    });
    add("digests failed", files(), &|mac, settings| {
        choose(mac, settings);
        ends(settings, JobKind::AppDataDryRun, digests());
        mac.press(settings, Press::ImportDigests);
        fails(settings, JobKind::AppData, "the server did not stop");
    });
    add("done", Mac::new(config(), synced()), &still);
    add("again", Mac::new(config(), synced()), &|mac, settings| {
        mac.press(settings, Press::Again);
    });
    let mut other = works();
    other.existing.pipeline = false;
    add("another machine", Mac::new(remote(), other), &still);
    let mut nobody_there = works();
    nobody_there.connection = Connection::Reached;
    add(
        "another machine, no login",
        Mac::new(nobody(remote()), nobody_there),
        &still,
    );
    let sync = |files, folders| first_sync(&config(), files, folders, Some(0));
    add("sync clean", Mac::new(sync(0, 0), synced()), &still);
    add("sync deletes", Mac::new(sync(3, 1), synced()), &still);
    all
}

#[test]
fn no_two_controls_have_one_name_in_one_place() {
    for (name, mac, settings) in every_page() {
        let mut shown = mac.shows(all(), settings);
        shown.opens_all();
        assert_eq!(
            name_clashes(&shown.window.ctx),
            Vec::<String>::new(),
            "{name}"
        );
    }
}

/// Tab goes from step to step, and every control that can be pressed is one of its stops.
#[test]
fn tab_goes_through_the_steps_in_their_order() {
    for (name, mac, settings) in every_page() {
        let mut shown = mac.shows(all(), settings);
        shown.opens_all();
        let nodes = shown.window.query_all_by(|node| {
            let is_control = matches!(
                node.role(),
                Role::Button | Role::TextInput | Role::PasswordInput | Role::CheckBox | Role::Link
            );
            is_control && !node.is_disabled()
        });
        let side = metrics::SETTINGS_SIDEBAR_W;
        let count = nodes.filter(|node| node.rect().left() > side).count();
        let mut at = Vec::new();
        let first = SettingsPage::ALL.len();
        for n in 0..first + count + 20 {
            press(&mut shown.window, Key::Tab);
            let node = shown
                .window
                .query_all(by())
                .find(|node| node.is_focused() && node.accesskit_node().role() != Role::Window);
            let node = node.unwrap_or_else(|| panic!("{name}: no focus"));
            assert!(
                node.accesskit_node().label().is_some(),
                "{name}: a control without a name"
            );
            if n >= first {
                if node.rect().left() < side {
                    break;
                }
                at.push(node.rect());
            }
        }
        assert!(at.len() >= count, "{name}: {} of {count}", at.len());
        let goes_down = at.windows(2).all(|two| two[1].bottom() > two[0].top());
        assert!(
            goes_down,
            "{name}: the order of Tab is not the one of the page"
        );
    }
}

/// Done steps are closed, but nothing of today is gone: each control is behind the title of its step.
#[test]
fn each_control_is_still_there() {
    let mut found = Mac::new(config(), synced());
    found.folders = vec![
        server_in("/Users/mia/notedown-data", &["mia"]),
        server_in("/Users/mia/notedown-mac", &["mia"]),
    ];
    let mut shown = found.shown(all());
    shown.opens_all();
    let stops = shown.stops();
    for name in [
        "Use it",
        "Data folder",
        "Choose...",
        "Copy address",
        "E-mail",
        "Password",
        "Check again",
        "Remove...",
        "Import again",
        "Copy MCP config",
    ] {
        assert!(stops.iter().any(|stop| stop == name), "{name}: {stops:?}");
    }
    let words = heard(&shown);
    for text in [
        "In use",
        "The server answers",
        "Write access",
        "Address for the Supernote",
        "Turn Auto Sync on, on the Supernote.",
    ] {
        assert!(words.contains(text), "{text}");
    }
    // How to connect it goes with the first sync.
    assert!(!words.contains("Ratta's cloud"));
    let shown = Mac::new(config(), imported(true, true)).shown(all());
    assert!(heard(&shown).contains("Ratta's cloud"));
}

/// A step that changed is read out once, in one place.
#[test]
fn voiceover_hears_a_new_state_once() {
    let mut shown = Mac::before_the_import().shown(all());
    assert_eq!(
        read_out(&shown),
        Vec::<String>::new(),
        "nothing changed yet"
    );
    shown.change(|settings| told(settings, &nothing_runs()));
    assert_eq!(
        read_out(&shown),
        ["1. Choose the server: To do. The server is stopped. Press Start."]
    );
    shown.change(|settings| told(settings, &works()));
    let news = read_out(&shown);
    assert_eq!(news.len(), 1, "{news:?}");
    assert!(news[0].starts_with("1. Choose the server: Done. The server runs on this Mac."));
    // The words of a job change often, its step only once.
    let mac = Mac::before_the_import();
    shown.change(|settings| {
        settings.type_backup_address(SUPERNOTE.to_owned());
        mac.press(settings, Press::MakeBackup);
    });
    let begins = read_out(&shown);
    assert_eq!(
        begins,
        ["5. Back up and import the Supernote: Working. Backing up the Supernote."]
    );
    shown.change(|settings| goes(settings, JobKind::Backup, |now| now.files = Some(3)));
    assert!(heard(&shown).contains("3 files"));
    assert_eq!(read_out(&shown), begins);
}

/// Everything that VoiceOver can read, with plain blanks.
fn heard(shown: &Shown) -> String {
    super::heard(shown).replace('\u{a0}', " ")
}

// Steps 1 to 4.

#[test]
fn a_new_mac_gets_its_place_with_the_keys() {
    let mac = Mac::new(new_mac(), nothing_runs());
    let mut shown = mac.shown(SETTINGS_SIZE);
    shown.tab_to("Save");
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["SetPlace"]);
    assert_eq!(shown.focused().as_deref(), Some("Saving..."));
}

/// A change of the choice brings another folder, and leaves one that somebody typed.
#[test]
fn another_machine_gets_its_own_folder() {
    let mac =
        Mac::new(new_mac(), nothing_runs()).finds(server_in("/Users/mia/notedown-data", &["mia"]));
    let mut shown = mac.shown(all());
    shown.choose("Another machine");
    let folder = |shown: &Shown| shown.settings.borrow().server.form.folder.clone();
    assert_eq!(folder(&shown), "~/notedown-mac");
    assert!(shown.has("The server on another machine"));
    shown.click("The server on another machine");
    assert_eq!(shown.asked(), ["Open(OtherMachine)"]);
    // Its error stands where it was pressed, and only there.
    let why = "The browser did not open.";
    shown.answer(Answer::NotOpened(Link::OtherMachine, why.to_owned()));
    let seen = places_of(&shown, why);
    assert_eq!(seen.len(), 1);
    let near = shown.place("Instructions").distance_to_pos(seen[0]);
    assert!(near < metrics::SETTING_ROW, "{near}");
    type_into(&mut shown, "Data folder", "x");
    let typed = folder(&shown);
    shown.choose("This Mac");
    assert_eq!(folder(&shown), typed);
}

#[test]
fn a_found_folder_is_used_with_one_press() {
    let mac =
        Mac::new(new_mac(), nothing_runs()).finds(server_in("/Users/mia/notedown-data", &["mia"]));
    let mut shown = mac.shown(all());
    shown.click("Use it");
    assert_eq!(shown.asked(), ["SetPlace"]);
}

/// Another folder has another login, so there is the question of the page Server, also here.
#[test]
fn a_new_folder_asks_before_the_login_goes() {
    let mut shown = Mac::before_the_import().shown(all());
    shown.click(SERVER);
    type_into(&mut shown, "Data folder", "x");
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    assert_eq!(shown.focused().as_deref(), Some("Cancel"));
    // It cannot be closed over the question.
    assert_eq!(shown.is_open(SERVER), None);
    press(&mut shown.window, Key::Escape);
    assert_eq!(shown.focused().as_deref(), Some("Data folder"));
}

#[test]
fn the_server_starts_from_its_step() {
    let mut shown = Mac::new(config(), nothing_runs()).shown(all());
    shown.tab_to("Start");
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["Run(Start)"]);
    assert_eq!(shown.focused().as_deref(), Some("Starting..."));
    shown.answer(Answer::Ran(Err("The disk is full.".to_owned())));
    assert!(heard(&shown).contains("The disk is full."));
    assert_eq!(shown.focused().as_deref(), Some("Start"));
    press(&mut shown.window, Key::Enter);
    shown.answer(Answer::Ran(Ok(())));
    server_is(&mut shown, facts::running());
    assert_eq!(shown.is_open(SERVER), Some(false));
    assert_eq!(shown.focused().as_deref(), Some(ACCOUNT));
}

/// The first save of "This Mac" turns it on, which has to be said, also when the step is done.
#[test]
fn start_at_login_is_said_also_in_a_closed_step() {
    let mac = Mac::new(new_mac(), nothing_runs());
    let mut settings = mac.page();
    settings.save_place();
    let mut saved = nobody(config());
    saved.setup.autostart_offered = true;
    settings.know(saved.clone());
    settings.answer(Answer::Place(Ok(None)), NOW);
    told(&mut settings, &works());
    let shown = Mac::new(saved, works()).shows(all(), settings);
    assert_eq!(shown.is_open(SERVER), Some(false));
    let note = "Start at login is on, so the Supernote can always sync.";
    assert!(heard(&shown).contains(note));
}

/// The fields are secret, so a sentence has to say what is wrong with them.
#[test]
fn an_account_is_made_with_the_keys_alone() {
    let mac = Mac::new(nobody(config()), works());
    let mut shown = mac.shown(all());
    shown.choose("Create an account");
    type_into(&mut shown, "E-mail", "Mia.Garden@example.com");
    let name = shown
        .window
        .get_by_role_and_label(Role::TextInput, "Account name")
        .value();
    assert_eq!(name.as_deref(), Some("mia-garden"));
    type_into(&mut shown, "Password", "korrekt-pferd");
    let field = |shown: &mut Shown, text: &str| {
        let name = "Repeat the password";
        let find = |shown: &Shown| {
            shown
                .window
                .get_by_role_and_label(Role::PasswordInput, name)
                .focus()
        };
        find(shown);
        shown.window.run();
        shown
            .window
            .get_by_role_and_label(Role::PasswordInput, name)
            .type_text(text);
        shown.window.run();
        press(&mut shown.window, Key::Enter);
    };
    field(&mut shown, "korrekt");
    assert!(shown.asked().is_empty());
    let differ = "The two passwords are not the same.";
    assert_eq!(read_out(&shown), [differ]);
    assert_eq!(shown.focused().as_deref(), Some("Repeat the password"));
    // The rest of it: nothing that was typed is lost.
    field(&mut shown, "-pferd");
    let asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    let [
        Action::Ask(Ask::CreateAccount {
            name,
            email,
            password,
        }),
    ] = &asked[..]
    else {
        panic!()
    };
    assert_eq!(
        (name.as_str(), email.as_str()),
        ("mia-garden", "Mia.Garden@example.com")
    );
    assert_eq!(password.one_line(), Ok("korrekt-pferd"));
    assert!(!heard(&shown).contains("korrekt"));
    assert_eq!(shown.focused().as_deref(), Some("Password"));
    assert!(heard(&shown).contains("Creating the account..."));
    // The second one is empty at once, as the first.
    let repeat = shown
        .window
        .get_by_role_and_label(Role::PasswordInput, "Repeat the password")
        .value();
    assert_eq!(repeat.unwrap_or_default(), "");
    // Both are empty after it.
    shown.answer(Answer::AccountCreated(Err("The disk is full.".to_owned())));
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    assert!(heard(&shown).contains("Enter a password."));
}

/// Neither another mode nor another page keeps what was typed.
#[test]
fn passwords_do_not_wait() {
    let mac = Mac::new(nobody(config()), works());
    let is_empty = |shown: &mut Shown| {
        type_into(shown, "E-mail", "mia@example.com");
        press(&mut shown.window, Key::Enter);
        assert!(!shown.asked().iter().any(|ask| ask == "LogIn"));
        assert!(heard(shown).contains("Enter the e-mail and the password."));
    };
    let mut shown = mac.shown(all());
    type_into(&mut shown, "Password", "korrekt-pferd");
    shown.click("General");
    shown.click("Setup");
    let asks: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    for ask in asks {
        if let Action::Ask(ask) = ask {
            shown.answer(mac.answer(&ask));
        }
    }
    is_empty(&mut shown);

    let mut shown = mac.shown(all());
    type_into(&mut shown, "Password", "korrekt-pferd");
    shown.change(|settings| {
        settings.know(nobody(remote()));
        told(settings, &works());
    });
    is_empty(&mut shown);
}

/// Another server gets no password that was meant for the one before.
#[test]
fn another_place_empties_all_fields_with_a_password() {
    let mac = Mac::new(config(), works());
    let there_and_back = |shown: &mut Shown, there: AppConfig, back: AppConfig, status: &Status| {
        for config in [there, back] {
            shown.change(|settings| {
                let asks = settings.know(config);
                mac.answers(settings, asks);
                told(settings, status);
            });
        }
    };
    let create = |shown: &mut Shown| shown.choose("Create an account");
    let mut shown = Mac::new(nobody(config()), works()).shown(all());
    create(&mut shown);
    type_into(&mut shown, "Repeat the password", "korrekt-pferd");
    there_and_back(&mut shown, nobody(remote()), nobody(config()), &works());
    create(&mut shown);
    type_into(&mut shown, "E-mail", "mia@example.com");
    type_into(&mut shown, "Password", "korrekt-pferd");
    press(&mut shown.window, Key::Enter);
    assert!(heard(&shown).contains("The two passwords are not the same."));

    let mut status = works();
    status.existing.pipeline = false;
    let mut shown = Mac::new(remote(), status.clone()).shown(all());
    type_into(&mut shown, "Password", "korrekt-pferd");
    assert!(shown.has("Connect"));
    there_and_back(&mut shown, config(), remote(), &status);
    assert!(
        shown.says(CONNECTION).starts_with("To do. "),
        "{}",
        shown.says(CONNECTION)
    );
    assert!(heard(&shown).contains("Connect the OCR"));
    assert!(!shown.has("Connect"));
}

/// The server runs where it did, but it is another one.
#[test]
fn another_place_in_the_same_mode_gets_no_password_either() {
    let mut folder = nobody(config());
    folder.data_dir = "/Users/mia/garden".into();
    let mut address = nobody(remote());
    address.server_url = Some("http://192.168.1.30:19072".to_owned());
    let mut away = works();
    away.existing.pipeline = false;
    let empty = |shown: &Shown, places: usize| {
        let fields = shown
            .window
            .query_all_by(|node| node.role() == Role::PasswordInput);
        let values: Vec<_> = fields
            .map(|node| node.value().unwrap_or_default())
            .collect();
        assert_eq!(values, vec![String::new(); places]);
    };
    for (before, after) in [
        (nobody(config()), folder.clone()),
        (nobody(remote()), address.clone()),
    ] {
        let mut shown = Mac::new(before, works()).shown(all());
        type_into(&mut shown, "Password", "korrekt-pferd");
        shown.change(|settings| {
            settings.know(after);
            told(settings, &works());
        });
        empty(&shown, 1);
    }
    let mut shown = Mac::new(remote(), away.clone()).shown(all());
    type_into(&mut shown, "Password", "korrekt-pferd");
    shown.change(|settings| {
        let asks = settings.know(AppConfig {
            account: Some("mia".to_owned()),
            ..address.clone()
        });
        Mac::new(remote(), away.clone()).answers(settings, asks);
        told(settings, &away);
    });
    assert!(heard(&shown).contains("Connect the OCR"));
    empty(&shown, 1);
    // The page Account has the same field.
    let mut shown = Shown::at(
        open(&nobody(remote()), SettingsPage::Account),
        &nobody(remote()),
    );
    type_into(&mut shown, "Password", "korrekt-pferd");
    shown.change(|settings| drop(settings.know(address)));
    empty(&shown, 1);
}

#[test]
fn a_link_that_fails_says_so_only_in_its_step() {
    let mut shown = Mac::new(nobody(remote()), works()).shown(all());
    shown.click(SERVER);
    let buttons = shown
        .window
        .get_all_by_role_and_label(Role::Button, "The server on another machine");
    let buttons: Vec<_> = buttons.collect();
    assert_eq!(buttons.len(), 2);
    buttons[1].click();
    drop(buttons);
    shown.window.run();
    let why = "The browser did not open.";
    shown.answer(Answer::NotOpened(Link::OtherMachine, why.to_owned()));
    let seen = places_of(&shown, why);
    assert_eq!(seen.len(), 1);
    assert!(seen[0].y > shown.top(ACCOUNT));
}

/// Where somebody sees `text`. What only VoiceOver reads does not count.
fn places_of(shown: &Shown, text: &str) -> Vec<egui::Pos2> {
    let nodes = shown.window.query_all_by_value(text);
    let seen = nodes.filter(|node| node.accesskit_node().live() != Live::Polite);
    seen.map(|node| node.rect().center()).collect()
}

#[test]
fn another_machine_shows_the_command_for_an_account() {
    let mut shown = Mac::new(nobody(remote()), works()).shown(all());
    assert!(!heard(&shown).contains("Create an account"));
    type_into(&mut shown, "E-mail", "mia@example.com");
    let command = "notedown cloud account --data ~/notedown-data add mia --email mia@example.com";
    assert!(heard(&shown).contains(command));
    let button = shown
        .window
        .get_all_by_role_and_label(Role::Button, "Copy")
        .next()
        .expect("the button of the row");
    button.click();
    shown.window.step();
    let commands = shown.window.output().platform_output.commands.clone();
    assert!(
        commands
            .iter()
            .any(|one| { matches!(one, egui::OutputCommand::CopyText(text) if text == command) })
    );
    shown.window.run();
    assert!(heard(&shown).contains("Copied. Run it on the other machine."));
}

#[test]
fn the_ocr_of_another_machine_connects_with_the_password() {
    let mut status = works();
    status.existing.pipeline = false;
    let mut shown = Mac::new(remote(), status).shown(all());
    assert!(shown.says(CONNECTION).starts_with("To do. "));
    assert!(!shown.has("Connect"), "there is no password yet");
    type_into(&mut shown, "Password", "korrekt-pferd");
    press(&mut shown.window, Key::Enter);
    let asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    assert!(matches!(&asked[..], [Action::Ask(Ask::Ocr(_))]));
    assert!(!heard(&shown).contains("korrekt"));
    shown.click("Check again");
    assert_eq!(shown.asked(), ["CheckAgain"]);
    assert!(heard(&shown).contains("Checking..."));
}

// Step 5.

/// Presses the button and gives what the app has to do for it.
fn run(shown: &mut Shown, button: &str) -> Job {
    shown.click(button);
    let asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    let job = asked.into_iter().find_map(|ask| match ask {
        Action::Ask(Ask::Import(Command::Run(_, job))) => Some(job),
        _ => None,
    });
    job.unwrap_or_else(|| panic!("{button} begins nothing"))
}

#[test]
fn a_backup_begins_with_the_typed_address_and_pauses() {
    let mac = Mac::before_the_import();
    let mut shown = mac.shown(all());
    assert!(!shown.has("Make a backup"));
    let why = "Enter the address of the Supernote first.";
    let off = shown
        .window
        .get_by_role_and_label(Role::Button, "Make a backup");
    assert_eq!(off.accesskit_node().description().as_deref(), Some(why));
    shown.click("Choose...");
    assert_eq!(shown.asked(), ["ChooseBackup"]);
    type_into(&mut shown, "Supernote address", SUPERNOTE);
    shown.tab_to("Make a backup");
    press(&mut shown.window, Key::Enter);
    let asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    let [Action::Ask(ask)] = &asked[..] else {
        panic!()
    };
    let Ask::Import(Command::Run(_, Job::Backup { address, folder })) = ask else {
        panic!("{ask:?}");
    };
    assert_eq!(
        (address.as_str(), folder.as_path()),
        (SUPERNOTE, Path::new(FOLDER))
    );
    shown.answer(mac.answer(ask));
    // The button that ends it is the next stop, and a second Return does not press it.
    assert_eq!(shown.focused().as_deref(), Some(IMPORT));
    press(&mut shown.window, Key::Tab);
    assert_eq!(shown.focused().as_deref(), Some("Pause"));
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["PauseBackup"]);
}

#[test]
fn return_in_the_address_begins_the_backup() {
    let mut shown = Mac::before_the_import().shown(all());
    type_into(&mut shown, "Supernote address", SUPERNOTE);
    press(&mut shown.window, Key::Enter);
    let asked = shown.asked.borrow();
    let [Action::Ask(Ask::Import(Command::Run(_, job)))] = &asked[..] else {
        panic!();
    };
    assert!(matches!(job, Job::Backup { address, .. } if address == SUPERNOTE));
}

#[test]
fn files_on_the_server_are_replaced_only_after_the_tick() {
    let (mac, settings) = Mac::checked(on_server(7));
    let mut shown = mac.shows(all(), settings);
    assert!(!shown.has("Import"));
    shown
        .window
        .get_by_role_and_label(Role::CheckBox, "Replace")
        .click();
    shown.window.run();
    let Job::Import { replace, .. } = run(&mut shown, "Import") else {
        panic!()
    };
    assert!(replace);
}

#[test]
fn an_empty_supernote_is_imported_by_its_own_button() {
    let (_, mac, settings) = every_page()
        .into_iter()
        .find(|one| one.0 == "review empty")
        .unwrap();
    let mut shown = mac.shows(all(), settings);
    assert!(heard(&shown).contains("The Supernote is empty."));
    let Job::Import { allow_empty, .. } = run(&mut shown, "My Supernote is empty") else {
        panic!()
    };
    assert!(allow_empty);
}

/// The control that had the focus is gone. The next one that deletes nothing gets it.
#[test]
fn the_focus_never_goes_to_a_button_that_deletes() {
    let (_, mac, settings) = every_page()
        .into_iter()
        .find(|one| one.0 == "importing")
        .unwrap();
    // It began with the keys, and has no controls while it runs.
    assert!(!mac.shows(all(), settings).has("Pause"));
    let (_, settings) = Mac::checked(plan(|_| {}));
    let mut shown = mac.shows(all(), settings);
    shown.tab_to("Import");
    press(&mut shown.window, Key::Enter);
    let asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    for ask in asked {
        if let Action::Ask(ask) = ask {
            shown.answer(mac.answer(&ask));
        }
    }
    assert_eq!(shown.settings.borrow().import().stage(), Stage::Importing);
    let mut asks = Vec::new();
    shown.change(|settings| asks = fails(settings, JobKind::Import, "the disk is full"));
    for ask in asks {
        shown.answer(mac.answer(&ask));
    }
    assert!(shown.has("Try again with Replace") && shown.has("Make a new backup"));
    assert_eq!(shown.focused().as_deref(), Some(IMPORT));
    // A second Return does nothing, and Tab goes on from there. The title is no stop of its own.
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    press(&mut shown.window, Key::Tab);
    assert_eq!(shown.focused().as_deref(), Some("Try again with Replace"));
    assert!(!shown.stops().iter().any(|stop| stop == IMPORT));
}

/// "Resume" and "Make a new backup" come in the place of "Pause" at once. Both begin something.
#[test]
fn after_a_backup_that_fails_return_begins_nothing() {
    let (_, mac, settings) = every_page()
        .into_iter()
        .find(|one| one.0 == "backing up")
        .unwrap();
    let mut shown = mac.shows(all(), settings);
    shown.tab_to("Pause");
    let mut asks = Vec::new();
    shown.change(|settings| asks = fails(settings, JobKind::Backup, "the disk is full"));
    for ask in asks {
        shown.answer(mac.answer(&ask));
    }
    assert!(shown.has("Resume") && shown.has("Make a new backup"));
    assert_eq!(shown.focused().as_deref(), Some(IMPORT));
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
}

/// One of the forms of the page.
struct Form {
    mac: Mac,
    step: &'static str,
    next: &'static str,
    fills: fn(&mut Shown),
    /// What is typed again after it did not work.
    fills_again: fn(&mut Shown),
    /// Where Return sends it.
    field: &'static str,
    button: &'static str,
    ask: &'static str,
    /// Where the focus is after the button was pressed with the keys.
    after: &'static str,
    refused: fn(String) -> Answer,
    worked: fn() -> Answer,
    config: AppConfig,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    Return,
    Keys,
    Mouse,
}

impl Form {
    fn sends(&self, shown: &mut Shown, way: Way) {
        match way {
            Way::Return => {
                shown.tab_to(self.field);
                press(&mut shown.window, Key::Enter);
            }
            Way::Keys => {
                shown.tab_to(self.button);
                press(&mut shown.window, Key::Space);
            }
            Way::Mouse => shown.click(self.button),
        }
        assert_eq!(shown.asked(), [self.ask], "{way:?}");
    }

    /// As in the app: first the answer, and the status after it.
    fn works(&self, shown: &mut Shown) {
        shown.change(|settings| {
            settings.know(self.config.clone());
            settings.answer((self.worked)(), NOW);
        });
        shown.change(|settings| told(settings, &works()));
        assert!(shown.says(self.step).starts_with("Done. "));
    }

    fn check(&self) {
        for way in [Way::Return, Way::Keys, Way::Mouse] {
            // The mouse gets only to what is in view.
            let size = match way {
                Way::Mouse => all(),
                _ => SETTINGS_MIN,
            };
            let mut shown = self.mac.shown(size);
            (self.fills)(&mut shown);
            self.sends(&mut shown, way);
            let focus = shown.focused();
            match way {
                Way::Return => assert_eq!(focus.as_deref(), Some(self.field)),
                Way::Keys => assert_eq!(focus.as_deref(), Some(self.after)),
                Way::Mouse => {}
            }
            shown.answer((self.refused)("The disk is full.".to_owned()));
            assert_eq!(read_out(&shown), ["The disk is full."]);
            assert_ne!(shown.is_open(self.step), Some(false), "{way:?}");
            // The button has its own name again.
            let same = focus.map(|name| name.replace("Saving...", self.button));
            assert_eq!(shown.focused(), same, "{way:?}");
            assert!(shown.asked().is_empty());

            (self.fills_again)(&mut shown);
            self.sends(&mut shown, way);
            self.works(&mut shown);
            assert_eq!(shown.is_open(self.step), Some(false), "{way:?}");
            assert_eq!(shown.focused().as_deref(), Some(self.next), "{way:?}");
            for step in [self.step, self.next] {
                let title = shown.place(step);
                let is_seen = title.top() >= 0.0 && title.bottom() <= size.y;
                assert!(is_seen, "{way:?}: {step} at {title:?}");
            }
            assert_eq!(next_frame(&shown), std::time::Duration::MAX);
            // A second Return begins nothing.
            press(&mut shown.window, Key::Enter);
            assert!(shown.asked().is_empty(), "{way:?}");

            // Somebody types on after it was sent.
            let mut shown = self.mac.shown(size);
            (self.fills)(&mut shown);
            self.sends(&mut shown, way);
            type_into(&mut shown, self.field, "x");
            self.works(&mut shown);
            assert_eq!(shown.is_open(self.step), Some(true), "{way:?}");
            let focus = shown.focused();
            if focus.as_deref() == Some(self.field) {
                continue;
            }
            // With nothing left to connect the field is gone, and what was typed goes with it.
            assert_eq!((self.step, focus.as_deref()), (CONNECTION, Some(self.step)));
            shown.tab_to("Download");
            assert_eq!(shown.is_open(self.step), Some(false), "{way:?}");
        }
    }
}

fn login() -> Result<Box<LoggedIn>, String> {
    Ok(Box::new(LoggedIn {
        config: config(),
        keychain: None,
        not_connected: None,
    }))
}

fn types_password(shown: &mut Shown) {
    type_into(shown, "Password", "korrekt-pferd");
}

#[test]
fn a_saved_place_leads_to_the_next_step() {
    let form = Form {
        mac: Mac::new(new_mac(), nothing_runs()),
        step: SERVER,
        next: ACCOUNT,
        fills: |shown| type_into(shown, "Data folder", "x"),
        fills_again: |_| {},
        field: "Data folder",
        button: "Save",
        ask: "SetPlace",
        after: "Saving...",
        refused: |why| Answer::Place(Err(why)),
        worked: || Answer::Place(Ok(None)),
        config: nobody(config()),
    };
    form.check();
}

#[test]
fn a_login_leads_to_the_next_step() {
    let form = Form {
        mac: Mac::new(nobody(config()), works()),
        step: ACCOUNT,
        next: CONNECTION,
        fills: |shown| {
            type_into(shown, "E-mail", "mia@example.com");
            types_password(shown);
        },
        fills_again: types_password,
        field: "Password",
        button: "Log in",
        ask: "LogIn",
        after: "Password",
        refused: |why| Answer::LoggedIn(Err(why)),
        worked: || Answer::LoggedIn(login()),
        config: config(),
    };
    form.check();
}

#[test]
fn a_new_account_leads_to_the_next_step() {
    fn types_both(shown: &mut Shown) {
        types_password(shown);
        type_into(shown, "Repeat the password", "korrekt-pferd");
    }
    let form = Form {
        mac: Mac::new(nobody(config()), works()),
        step: ACCOUNT,
        next: CONNECTION,
        fills: |shown| {
            shown
                .settings
                .borrow_mut()
                .choose_account_form(AccountForm::Create);
            shown.window.run();
            type_into(shown, "E-mail", "mia@example.com");
            types_both(shown);
        },
        fills_again: types_both,
        field: "Password",
        button: "Create account",
        ask: "CreateAccount",
        after: "Password",
        refused: |why| Answer::AccountCreated(Err(why)),
        worked: || Answer::AccountCreated(login()),
        config: config(),
    };
    form.check();
}

#[test]
fn a_connected_ocr_leads_to_the_next_step() {
    use notedown_app_model::settings::ocr::OcrAnswer;
    let mut away = works();
    away.existing.pipeline = false;
    let form = Form {
        mac: Mac::new(remote(), away).without_model(),
        step: CONNECTION,
        next: MODEL,
        fills: types_password,
        fills_again: types_password,
        field: "Password",
        button: "Connect",
        ask: "Connect",
        after: "Password",
        refused: |why| Answer::Ocr(OcrAnswer::Connected(Err(why))),
        worked: || Answer::Ocr(OcrAnswer::Connected(Ok(()))),
        config: remote(),
    };
    form.check();
}

/// Somebody went on by themselves while the login ran.
#[test]
fn a_form_that_worked_takes_the_focus_from_no_other_step() {
    let mut shown = Mac::new(nobody(config()), works()).shown(all());
    type_into(&mut shown, "E-mail", "mia@example.com");
    types_password(&mut shown);
    press(&mut shown.window, Key::Enter);
    shown.tab_to("Copy MCP config");
    shown.change(|settings| {
        settings.know(config());
        settings.answer(Answer::LoggedIn(login()), NOW);
        told(settings, &works());
    });
    assert_eq!(shown.is_open(ACCOUNT), Some(false));
    assert_eq!(shown.focused().as_deref(), Some("Copy MCP config"));
}

/// The other choice of the place is not typed, but it is not saved either.
#[test]
fn another_choice_after_save_keeps_the_step_open() {
    let mut shown = Mac::new(new_mac(), nothing_runs()).shown(all());
    shown.tab_to("Save");
    press(&mut shown.window, Key::Enter);
    shown.choose("Another machine");
    shown.change(|settings| {
        settings.know(nobody(config()));
        settings.answer(Answer::Place(Ok(None)), NOW);
        told(settings, &works());
    });
    assert_eq!(shown.is_open(SERVER), Some(true));
    assert_ne!(shown.focused().as_deref(), Some(ACCOUNT));
}

/// Turns the wheel over the page.
fn scroll(shown: &mut Shown, by: f32) {
    shown.window.hover_at(egui::pos2(400.0, 200.0));
    shown.window.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, by),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    });
    shown.window.run();
}

/// A server can take long. Who clicked elsewhere and reads something else by then stays there.
#[test]
fn a_form_that_worked_leaves_the_view_of_somebody_who_scrolled() {
    for scrolls_after in [true, false] {
        let mut shown = Mac::new(new_mac(), nothing_runs()).shown(SETTINGS_SIZE);
        shown.tab_to("Save");
        if !scrolls_after {
            scroll(&mut shown, -60.0);
        }
        press(&mut shown.window, Key::Enter);
        shown.change(|settings| {
            settings.know(nobody(config()));
            settings.answer(Answer::Place(Ok(None)), NOW);
        });
        server_is(&mut shown, ChildState::Starting);
        shown.window.ctx.memory_mut(|memory| {
            let id = memory.focused().expect("the button");
            memory.surrender_focus(id);
        });
        shown.window.run();
        assert_eq!(shown.focused(), None);
        if scrolls_after {
            scroll(&mut shown, -4000.0);
        }
        let before = shown.top(IMPORT);
        server_is(&mut shown, facts::running());
        assert_eq!(shown.is_open(SERVER), Some(false));
        if scrolls_after {
            assert_eq!(shown.focused(), None);
            let after = shown.top(IMPORT);
            assert!((after - before).abs() < 1.0, "{before} {after}");
        } else {
            assert_eq!(shown.focused().as_deref(), Some(ACCOUNT));
        }
        assert_eq!(next_frame(&shown), std::time::Duration::MAX);
    }
}

/// Somebody reads the end of the page while the login runs.
#[test]
fn the_next_step_comes_into_view_from_far_away() {
    let mut shown = Mac::new(nobody(config()), works()).shown(SETTINGS_MIN);
    type_into(&mut shown, "E-mail", "mia@example.com");
    types_password(&mut shown);
    press(&mut shown.window, Key::Enter);
    scroll(&mut shown, -4000.0);
    let top = shown.top(CONNECTION);
    assert!(top < 0.0, "{top}");
    shown.change(|settings| {
        settings.know(config());
        settings.answer(Answer::LoggedIn(login()), NOW);
        told(settings, &works());
    });
    assert_eq!(shown.focused().as_deref(), Some(CONNECTION));
    // What was done stands above it.
    let tops = [ACCOUNT, CONNECTION].map(|step| shown.top(step));
    let mut seen = 0.0..SETTINGS_MIN.y;
    assert!(tops.iter().all(|top| seen.contains(top)), "{tops:?}");
    seen.end = 40.0;
    assert!(seen.contains(&tops[0]), "{tops:?}");
}

/// Another status of the server on this Mac, with the rest of `works`.
fn server_is(shown: &mut Shown, state: ChildState) {
    let mut now = works();
    now.connection = match state {
        ChildState::Running { .. } => Connection::Reached,
        _ => Connection::Unknown,
    };
    now.server.state = Some(state);
    shown.change(|settings| told(settings, &now));
}

/// Where a field stands.
fn field(shown: &Shown, name: &str) -> egui::Rect {
    let field = shown.window.get_by_role_and_label(Role::TextInput, name);
    field.rect()
}

/// Types where the focus is, whatever that is.
fn types(shown: &mut Shown, text: &str) {
    shown.window.event(egui::Event::Text(text.to_owned()));
    shown.window.run();
}

/// The server runs while somebody types the folder. The letters go on into the same field.
#[test]
fn a_step_stays_open_while_somebody_types_in_it() {
    let mut shown = Mac::new(config(), nothing_runs()).shown(all());
    server_is(&mut shown, ChildState::Starting);
    let folder = |shown: &Shown| shown.settings.borrow().server.form.folder.clone();
    let before = folder(&shown);
    type_into(&mut shown, "Data folder", "-gar");
    server_is(&mut shown, facts::running());
    assert!(shown.says(SERVER).starts_with("Done. "));
    assert_eq!(shown.focused().as_deref(), Some("Data folder"));
    types(&mut shown, "den");
    assert_eq!(folder(&shown), format!("{before}-garden"));
    assert!(shown.settings.borrow().account.email.starts_with("mia"));
    // What is not saved stays in sight, also when somebody goes on.
    shown.tab_to("Copy MCP config");
    assert_eq!(shown.is_open(SERVER), Some(true));
    // A press on the title closes it all the same.
    shown.click(SERVER);
    assert_eq!(shown.is_open(SERVER), Some(false));
    shown.click(SERVER);
    assert_eq!(folder(&shown), format!("{before}-garden"));
}

/// Nothing is typed yet: it closes when the focus goes to another step.
#[test]
fn a_step_closes_when_somebody_leaves_it() {
    let mut shown = Mac::new(config(), nothing_runs()).shown(all());
    server_is(&mut shown, ChildState::Starting);
    shown.tab_to("Data folder");
    server_is(&mut shown, facts::running());
    assert_eq!(shown.is_open(SERVER), Some(true));
    press(&mut shown.window, Key::Tab);
    assert_eq!(shown.focused().as_deref(), Some("Choose..."));
    assert_eq!(
        shown.is_open(SERVER),
        Some(true),
        "it is still the same step"
    );
    for _ in 0..10 {
        press(&mut shown.window, Key::Tab);
        if shown.focused().as_deref() == Some(ACCOUNT) {
            break;
        }
    }
    assert_eq!(shown.focused().as_deref(), Some(ACCOUNT));
    assert_eq!(shown.is_open(SERVER), Some(false));
    assert_eq!(next_frame(&shown), std::time::Duration::MAX);
}

/// The server is away for a moment, and comes back.
#[test]
fn a_field_stays_while_the_server_is_away() {
    for size in [SETTINGS_SIZE, all()] {
        let mut shown = Mac::before_the_import().shown(size);
        type_into(&mut shown, "Supernote address", "http://192.");
        let place = field(&shown, "Supernote address");
        server_is(&mut shown, ChildState::Stopped);
        assert_eq!(shown.says(IMPORT), "Waiting. Do step 1 first.");
        assert_eq!(shown.focused().as_deref(), Some("Supernote address"));
        types(&mut shown, "168.1.50:8089");
        assert!(!shown.has("Make a backup"));
        let off = shown
            .window
            .get_by_role_and_label(Role::Button, "Make a backup");
        let why = off.accesskit_node().description();
        assert_eq!(why.as_deref(), Some("Do the steps above first."));
        assert!(!places_of(&shown, "Do the steps above first.").is_empty());
        if size == SETTINGS_SIZE {
            assert_eq!(
                field(&shown, "Supernote address"),
                place,
                "it does not move"
            );
        }
        server_is(&mut shown, facts::running());
        let address = shown.settings.borrow().import().address().to_owned();
        assert_eq!(address, SUPERNOTE);
        assert_eq!(shown.focused().as_deref(), Some("Supernote address"));
        assert!(shown.has("Make a backup"));
    }
}

/// Whether a step has its controls.
fn has_field(shown: &Shown, role: Role, name: &str) -> bool {
    shown.window.query_by_role_and_label(role, name).is_some()
}

/// It closes like a done one, and what was typed comes back with it.
#[test]
fn a_step_that_waits_can_be_left() {
    let address = "Supernote address";
    for way in [Way::Keys, Way::Mouse] {
        let mut shown = Mac::before_the_import().shown(all());
        type_into(&mut shown, address, "http://192.");
        server_is(&mut shown, ChildState::Stopped);
        assert_eq!(shown.is_open(IMPORT), Some(true));
        match way {
            Way::Mouse => shown.click(IMPORT),
            _ => shown.tab_to("Copy MCP config"),
        }
        assert!(!has_field(&shown, Role::TextInput, address), "{way:?}");
        assert_eq!(shown.is_open(IMPORT), None, "{way:?}");
        assert_eq!(shown.says(IMPORT), "Waiting. Do step 1 first.");
        assert_eq!(next_frame(&shown), std::time::Duration::MAX);
        server_is(&mut shown, facts::running());
        let field = shown
            .window
            .get_by_role_and_label(Role::TextInput, address)
            .value();
        assert_eq!(field.as_deref(), Some("http://192."), "{way:?}");
    }
}

/// It could only fail, and the password would be gone.
#[test]
fn nobody_logs_in_while_the_step_waits() {
    let why = "Do the steps above first.";
    for (form, button) in [
        (AccountForm::LogIn, "Log in"),
        (AccountForm::Create, "Create account"),
    ] {
        let mut shown = Mac::new(nobody(config()), works()).shown(all());
        shown.change(|settings| settings.choose_account_form(form));
        type_into(&mut shown, "E-mail", "mia@example.com");
        if form == AccountForm::Create {
            type_into(&mut shown, "Repeat the password", "korrekt-pferd");
        }
        types_password(&mut shown);
        server_is(&mut shown, ChildState::Stopped);
        assert_eq!(shown.says(ACCOUNT), "Waiting. Do step 1 first.");
        press(&mut shown.window, Key::Enter);
        assert!(shown.asked().is_empty(), "{button}");
        assert!(!shown.has(button));
        assert!(!places_of(&shown, why).is_empty());
        let off = shown.window.get_by_role_and_label(Role::Button, button);
        assert_eq!(off.accesskit_node().description().as_deref(), Some(why));
        assert_eq!(shown.focused().as_deref(), Some("Password"));
        server_is(&mut shown, facts::running());
        press(&mut shown.window, Key::Enter);
        let asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
        let [Action::Ask(Ask::LogIn { password, .. } | Ask::CreateAccount { password, .. })] =
            &asked[..]
        else {
            panic!("{button}")
        };
        assert_eq!(password.one_line(), Ok("korrekt-pferd"));
    }
}

#[test]
fn nobody_connects_while_the_step_waits() {
    let mut away = works();
    away.existing.pipeline = false;
    let mut shown = Mac::new(remote(), away.clone())
        .without_model()
        .shown(all());
    types_password(&mut shown);
    shown.change(|settings| {
        let asks = settings.know(nobody(remote()));
        drop(asks);
        told(settings, &away);
    });
    assert_eq!(shown.says(CONNECTION), "Waiting. Do step 2 first.");
    let off = shown.window.get_by_role_and_label(Role::Button, "Connect");
    let why = "Do the steps above first.";
    assert_eq!(off.accesskit_node().description().as_deref(), Some(why));
    assert!(!shown.has("Connect") && !places_of(&shown, why).is_empty());
}

/// The field is gone then, and a second Return neither pauses the backup nor begins a download.
#[test]
fn after_return_in_the_address_the_focus_is_on_the_title() {
    let mac = Mac::before_the_import().without_model();
    let mut shown = mac.shown(all());
    type_into(&mut shown, "Supernote address", SUPERNOTE);
    press(&mut shown.window, Key::Enter);
    let mut asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    let Some(Action::Ask(ask)) = asked.pop() else {
        panic!()
    };
    shown.answer(mac.answer(&ask));
    assert!(shown.has("Pause") && shown.has("Download"));
    assert_eq!(shown.focused().as_deref(), Some(IMPORT));
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
}

/// The page is at its top, and a step above the field gets its rows.
#[test]
fn a_field_with_the_focus_does_not_move() {
    let mut shown = Mac::new(nobody(config()), works()).shown(SETTINGS_SIZE);
    let mut now = works();
    now.connection = Connection::Unknown;
    type_into(&mut shown, "E-mail", "mia");
    let place = field(&shown, "E-mail");
    shown.change(|settings| {
        now.server.state = Some(ChildState::Stopped);
        told(settings, &now);
    });
    assert!(heard(&shown).contains("The server is stopped. Press Start."));
    assert_eq!(field(&shown, "E-mail"), place);
    types(&mut shown, "@example.com");
    assert_eq!(shown.settings.borrow().account.email, "mia@example.com");
    shown.change(|settings| told(settings, &works()));
    assert_eq!(field(&shown, "E-mail"), place);
}

/// "Check again" was right, so its step closes. A second Return begins no download.
#[test]
fn after_check_again_the_focus_begins_nothing() {
    let mut shown = Mac::before_the_import().without_model().shown(all());
    let mut away = works();
    away.connection = Connection::Failed;
    shown.change(|settings| told(settings, &away));
    shown.tab_to("Check again");
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["CheckAgain"]);
    shown.change(|settings| told(settings, &works()));
    shown.answer(Answer::CheckedAgain(Ok(())));
    assert_eq!(shown.is_open(CONNECTION), Some(false));
    assert_eq!(shown.focused().as_deref(), Some(CONNECTION));
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    assert_eq!(shown.is_open(CONNECTION), Some(true));
}

/// "Import again" is at the end of a page that is at its top. Its new rows come into view.
#[test]
fn import_again_brings_its_step_into_view() {
    for size in [SETTINGS_SIZE, SETTINGS_MIN] {
        let mac = Mac::new(config(), synced());
        let mut shown = mac.shown(size);
        shown.tab_to(IMPORT);
        press(&mut shown.window, Key::Enter);
        shown.tab_to("Import again");
        press(&mut shown.window, Key::Enter);
        let top = shown.top(IMPORT);
        assert!((0.0..40.0).contains(&top), "{size:?}: {top}");
        assert_eq!(next_frame(&shown), std::time::Duration::MAX);
    }
}

/// Each of the warnings is its own line, and what has to be done first is the first one.
#[test]
fn the_warnings_of_import_again_stand_below_each_other() {
    let find = |one: &(&str, Mac, Settings)| one.0 == "again";
    let (_, mac, settings) = every_page().into_iter().find(find).unwrap();
    let shown = mac.shows(all(), settings);
    let view = shown.settings.borrow().import_view(&Utc).unwrap();
    assert_eq!(view.warnings.len(), 3);
    let at = view.warnings.iter().map(|text| {
        let seen = places_of(&shown, text);
        assert_eq!(seen.len(), 1, "{text}");
        seen[0].y
    });
    let at: Vec<_> = at.collect();
    assert!(view.warnings[0].starts_with("Turn Auto Sync off"));
    assert!(at.is_sorted_by(|a, b| a + 10.0 < *b), "{at:?}");
}

/// The state of a step stands once in its title.
#[test]
fn optional_is_said_once() {
    let shown = Mac::before_the_import().shown(all());
    let agent = "Optional. Give an agent the notes over MCP.";
    assert_eq!(shown.says(AGENT), agent);
}

fn many(n: usize) -> Value {
    let skipped =
        (0..n).map(|n| json!({"path": format!("Note/{n}.note"), "reason": "it is no file"}));
    let skipped: Vec<_> = skipped.collect();
    plan(|plan| plan["skipped"] = skipped.clone().into())
}

/// The list has a box of its own, and draws only what somebody can see.
#[test]
fn a_long_list_draws_only_its_rows_in_view() {
    let (mac, settings) = Mac::checked(many(10_000));
    let mut shown = mac.shows(all(), settings);
    let rows = |shown: &Shown| {
        let words = heard(shown);
        let rows = words
            .lines()
            .filter(|line| line.starts_with("Skipped Note/"));
        rows.map(str::to_owned).collect::<Vec<_>>()
    };
    let first = rows(&shown);
    assert!((5..40).contains(&first.len()), "{}", first.len());
    assert!(first[0].contains("Note/0.note"));
    // What comes after it is not far away.
    assert!(shown.has("Import"));
    const LIST: &str = "What the import does, 10,003 lines";
    shown.tab_to(LIST);
    let place = shown.place(LIST);
    assert!(place.height() < metrics::MENU_MAX_H);
    press(&mut shown.window, Key::PageDown);
    let second = rows(&shown);
    assert!(!second.contains(&first[0]) && second != first, "{second:?}");
    press(&mut shown.window, Key::End);
    assert!(rows(&shown).last().unwrap().contains("Note/9999.note"));
    press(&mut shown.window, Key::Home);
    assert_eq!(rows(&shown), first);
    press(&mut shown.window, Key::ArrowDown);
    assert_ne!(rows(&shown), first);
    assert_eq!(shown.focused().as_deref(), Some(LIST));
    // Tab leaves it.
    press(&mut shown.window, Key::Tab);
    assert_eq!(shown.focused().as_deref(), Some("Import"));
}

/// A backup that cannot be imported says why where somebody sees it.
#[test]
fn an_error_stands_before_what_is_left_out() {
    let (mac, settings) = Mac::checked({
        let mut plan = many(500);
        plan["errors"] = json!(["Note/x.note is gone"]);
        plan
    });
    let shown = mac.shows(all(), settings);
    assert!(heard(&shown).contains("Error: Note/x.note is gone"));
}

/// A short one stands on the page, with all of its words.
#[test]
fn a_short_list_needs_no_box() {
    let (mac, settings) = Mac::checked(plan(|_| {}));
    let shown = mac.shows(all(), settings);
    assert!(heard(&shown).contains("Skipped REMOVABLE0 (it is on the SD card)."));
    let mut named = shown.window.query_all_by(|node| {
        let name = node.label();
        name.is_some_and(|name| name.starts_with("What the import does"))
    });
    assert!(named.next().is_none());
}

// The whole way.

/// Somebody at the drawn page: finds each control by its name, and the Mac answers.
struct Person {
    mac: Mac,
    shown: Shown,
}

impl Person {
    fn clicks(&mut self, button: &str) {
        assert!(self.shown.has(button), "{button}: {}", heard(&self.shown));
        self.shown.click(button);
        self.gets_answers();
    }

    /// Gives what the page asked for, in words.
    fn gets_answers(&mut self) -> Vec<String> {
        let asked: Vec<_> = self.shown.asked.borrow_mut().drain(..).collect();
        let asks = asked.into_iter().filter_map(|action| match action {
            Action::Ask(ask) => Some(ask),
            _ => None,
        });
        let asks: Vec<_> = asks.collect();
        let names = asks.iter().map(|ask| format!("{ask:?}")).collect();
        // What comes of these two is another config.
        let mine = |ask: &Ask| !matches!(ask, Ask::SetPlace(_) | Ask::CreateAccount { .. });
        let asks = asks.into_iter().filter(mine).collect();
        let mac = &self.mac;
        self.shown.change(|settings| mac.answers(settings, asks));
        names
    }

    /// The app has another config and another status now.
    fn hears(&mut self, answer: Option<Answer>, status: &Status) {
        let mac = &self.mac;
        self.shown.change(|settings| {
            let asks = settings.know(mac.config.clone());
            mac.answers(settings, asks);
            if let Some(answer) = answer {
                settings.answer(answer, NOW);
            }
            told(settings, status);
        });
    }

    fn job_ends(&mut self, kind: JobKind, json: Value) {
        let is_check = matches!(kind, JobKind::ImportDryRun | JobKind::AppDataDryRun);
        let done = JobEvent::Done(JobResult {
            kind,
            ok: true,
            json,
            checked: is_check.then(|| Arc::new(Checked::backup(&config(), Path::new(FOLDER)))),
        });
        let mac = &self.mac;
        self.shown.change(|settings| {
            let asks = settings.hear_job(done, NOW);
            mac.answers(settings, asks);
        });
    }

    fn sees(&self, step: &str, says: &str) {
        assert_eq!(self.shown.says(step), says);
    }
}

/// From nothing to the first sync, on the drawn page.
#[test]
fn this_mac_gets_to_its_first_sync_on_the_page() {
    let mac = Mac::new(new_mac(), nothing_runs()).without_model();
    let shown = mac.shown(all());
    let mut me = Person { mac, shown };
    me.sees(SERVER, "To do. Choose where the server runs.");
    me.shown.choose("This Mac");
    me.shown.click("Save");
    assert_eq!(me.gets_answers(), ["SetPlace"]);
    me.mac.config = nobody(config());
    me.hears(Some(Answer::Place(Ok(None))), &works());
    me.sees(SERVER, "Done. The server runs on this Mac.");

    me.sees(ACCOUNT, "To do. Log in, or create an account.");
    me.shown.choose("Create an account");
    type_into(&mut me.shown, "E-mail", "mia@example.com");
    type_into(&mut me.shown, "Password", "korrekt-pferd");
    type_into(&mut me.shown, "Repeat the password", "korrekt-pferd");
    me.shown.click("Create account");
    assert_eq!(me.gets_answers(), ["CreateAccount"]);
    me.mac.config = config();
    let made = LoggedIn {
        config: config(),
        keychain: None,
        not_connected: None,
    };
    let made = Answer::AccountCreated(Ok(Box::new(made)));
    me.hears(Some(made), &works());
    me.sees(ACCOUNT, "Done. Logged in as mia.");
    me.sees(CONNECTION, "Done. The server answers, and the login works.");

    me.clicks("Download");
    me.sees(MODEL, "Working. Downloading the OCR model.");
    let there = notedown_app_core::model::ModelEvent::Ready(ocr::installed());
    me.shown.change(|settings| drop(settings.hear_model(there)));
    me.sees(MODEL, "Done. The OCR model is on this Mac.");

    me.sees(IMPORT, "To do. Back up the Supernote and import it.");
    type_into(&mut me.shown, "Supernote address", SUPERNOTE);
    me.clicks("Make a backup");
    me.sees(IMPORT, "Working. Backing up the Supernote.");
    assert!(me.shown.has("Pause"));
    me.mac = me.mac.with_backup(complete(NOW));
    me.hears(None, &works());
    me.job_ends(JobKind::Backup, json!({"errors": [], "stale": []}));
    me.sees(IMPORT, "Working. Checking the backup.");
    me.job_ends(JobKind::ImportDryRun, plan(|_| {}));
    assert!(heard(&me.shown).contains("Note: 1,204 files, 3.4 GB"));
    me.clicks("Import");
    me.sees(IMPORT, "Working. Importing the files.");
    me.job_ends(JobKind::Import, json!({}));
    me.hears(None, &imported(true, false));
    me.sees(
        IMPORT,
        "To do. The files are imported. Import the digests next.",
    );
    me.clicks("My Supernote has no digests");
    me.job_ends(JobKind::AppDataDryRun, digests());
    if me.shown.has("Import the digests") {
        me.clicks("Import the digests");
    }
    me.job_ends(JobKind::AppData, digests());
    me.hears(None, &imported(true, true));
    me.sees(IMPORT, "Done. The Supernote is imported.");

    me.sees(DEVICE, "To do. Connect the Supernote and sync it once.");
    let words = heard(&me.shown);
    for text in ["Ratta's cloud", "Sync once by hand.", "Do not write on"] {
        assert!(words.contains(text), "{text}");
    }
    me.mac.config = first_sync(&me.mac.config, 2, 0, Some(0));
    me.hears(None, &synced());
    me.shown.click("I have seen this");
    assert_eq!(me.gets_answers(), ["SeeFirstSync"]);
    me.mac.config.setup.sync_acknowledged = true;
    me.hears(None, &synced());
    me.sees(
        DEVICE,
        "Done. The first sync is done. Now turn Auto Sync on, on the Supernote.",
    );
    assert_eq!(me.shown.is_open(DEVICE), Some(false));
    assert!(!heard(&me.shown).contains("korrekt"));
}

// Step 6.

#[test]
fn deletes_of_the_first_sync_lead_to_the_bin() {
    let config = first_sync(&config(), 3, 1, Some(0));
    let mut shown = Mac::new(config, synced()).shown(all());
    let text = "The Supernote deleted 3 files on the server. They are in the recycle bin.";
    assert!(heard(&shown).contains(text));
    shown.click("Open the recycle bin");
    shown.click("I have seen this");
    assert_eq!(shown.asked(), ["OpenBin", "SeeFirstSync"]);
    shown.answer(Answer::FirstSyncSeen(Err("The disk is full.".to_owned())));
    assert!(heard(&shown).contains("The disk is full."));
}

/// The step is closed, so its line says what comes next.
#[test]
fn auto_sync_is_said_after_the_first_sync() {
    let next = "Now turn Auto Sync on, on the Supernote.";
    let clean = first_sync(&config(), 0, 0, Some(0));
    let mut seen = first_sync(&config(), 3, 0, Some(0));
    seen.setup.sync_acknowledged = true;
    for config in [clean, seen] {
        let mut shown = Mac::new(config, synced()).shown(all());
        assert_eq!(shown.is_open(DEVICE), Some(false));
        assert!(shown.says(DEVICE).ends_with(next), "{}", shown.says(DEVICE));
        shown.click(DEVICE);
        let words = heard(&shown);
        assert!(!words.contains("Ratta's cloud") && !words.contains("Do not write"));
    }
    // It deleted something. The way to connect it is gone, but it still should not be written on.
    let deleted = first_sync(&config(), 3, 0, Some(0));
    let mut shown = Mac::new(deleted.clone(), synced()).shown(all());
    let words = heard(&shown);
    assert!(!words.contains("Ratta's cloud") && words.contains("Do not write"));
    shown.tab_to("I have seen this");
    press(&mut shown.window, Key::Enter);
    let mut seen = deleted;
    seen.setup.sync_acknowledged = true;
    shown.change(|settings| {
        settings.know(seen);
        settings.answer(Answer::FirstSyncSeen(Ok(())), NOW);
    });
    assert_eq!(shown.focused().as_deref(), Some(DEVICE));
    assert!(shown.says(DEVICE).ends_with(next));
}

// Rest.

#[test]
fn the_page_draws_nothing_while_it_rests() {
    for (name, mac, settings) in every_page() {
        let mut shown = mac.shows(SETTINGS_SIZE, settings);
        shown.window.run();
        assert_eq!(next_frame(&shown), std::time::Duration::MAX, "{name}");
        shown.opens_all();
        assert_eq!(next_frame(&shown), std::time::Duration::MAX, "{name}, open");
    }
}

/// There is one at most on the page.
#[test]
fn the_first_step_that_is_to_do_has_the_main_button() {
    let main = |mac: Mac| {
        let settings = mac.page();
        notedown_app_model::settings::checklist::main_step(&settings.steps())
    };
    assert_eq!(
        main(Mac::new(new_mac(), nothing_runs())),
        Some(StepId::Server)
    );
    assert_eq!(main(Mac::before_the_import()), Some(StepId::Import));
    assert_eq!(
        main(Mac::before_the_import().without_model()),
        Some(StepId::Model)
    );
    let done = first_sync(&config(), 0, 0, Some(0));
    assert_eq!(main(Mac::new(done, synced())), None);
}

// Pictures.

fn picture(
    results: &mut SnapshotResults,
    name: &str,
    size: Vec2,
    mac: &Mac,
    make: &dyn Fn() -> Settings,
) {
    let name = format!("setup-{name}");
    pictures(results, &name, size, &mac.config, mac.status.as_ref(), make);
}

/// The smallest window.
const SMALL: f32 = -1.0;

/// Every stage as the window opens it, and what stands below it.
fn stage(results: &mut SnapshotResults, name: &str, height: f32) {
    let find = || {
        let one = every_page().into_iter().find(|one| one.0 == name);
        one.expect("a page")
    };
    let mac = find().1;
    let file = name.replace(", ", "-").replace(' ', "-");
    let (size, file) = match height {
        0.0 => (SETTINGS_SIZE, file),
        SMALL => (SETTINGS_MIN, format!("{file}-small")),
        height => (whole(height), file),
    };
    picture(results, &file, size, &mac, &|| find().2);
}

/// Each step with its controls, of a server on this Mac and of one on another machine.
#[test]
fn pictures_of_the_open_steps() {
    let mut results = SnapshotResults::new();
    let mut away = Mac::new(remote(), synced());
    away.config = first_sync(&away.config, 0, 0, None);
    for (name, mac) in [
        ("open", Mac::new(config(), synced())),
        ("open-another-machine", away),
    ] {
        for (theme, ending) in THEMES {
            let status = mac.status.as_ref();
            let mut shown = Shown::new(theme, whole(3400.0), mac.page(), status, &mac.config);
            shown.opens_all();
            shown
                .window
                .snapshot(format!("settings-setup-{name}-{ending}"));
            results.extend_harness(&mut shown.window);
        }
    }
}

#[test]
fn pictures_of_the_long_list() {
    let mut results = SnapshotResults::new();
    let mut found = many(500);
    found["errors"] = json!(["Note/x.note is gone"]);
    let make = || Mac::checked(found.clone());
    let mac = make().0;
    picture(&mut results, "long-list", SETTINGS_SIZE, &mac, &|| make().1);
}

/// The server went away while somebody typed the address.
#[test]
fn pictures_of_a_held_step() {
    let mut results = SnapshotResults::new();
    let mac = Mac::before_the_import();
    for (theme, ending) in THEMES {
        let status = mac.status.as_ref();
        let mut shown = Shown::new(theme, SETTINGS_SIZE, mac.page(), status, &mac.config);
        type_into(&mut shown, "Supernote address", SUPERNOTE);
        server_is(&mut shown, ChildState::Stopped);
        shown
            .window
            .snapshot(format!("settings-setup-held-{ending}"));
        results.extend_harness(&mut shown.window);
    }
}

macro_rules! pictures {
    ($($test:ident: $($name:literal $height:tt),+;)+) => {$(
        #[test]
        fn $test() {
            let mut results = SnapshotResults::new();
            $(stage(&mut results, $name, $height);)+
        }
    )+};
}

pictures! {
    pictures_of_the_start: "new" 0.0, "found" 1500.0, "account" 0.0;
    pictures_of_a_backup: "import" 0.0, "backing up" 0.0, "paused" 0.0, "backup failed" 0.0, "too old" 0.0;
    pictures_of_the_review: "review" 1000.0, "review replace" 0.0, "review errors" 900.0, "review empty" 0.0;
    pictures_of_an_import: "importing" 0.0, "import failed" 0.0;
    pictures_of_the_digests: "digests" 0.0, "digests review" 0.0, "digests failed" 0.0;
    pictures_of_the_end: "done" 1100.0, "again" 0.0, "sync clean" 1000.0, "sync deletes" 1100.0;
    pictures_of_the_smallest_window: "new" SMALL, "account" SMALL, "import failed" SMALL, "review replace" SMALL;
    pictures_of_the_smallest_window_later: "digests review" SMALL, "sync deletes" SMALL, "done" SMALL, "another machine, no login" SMALL;
    pictures_of_another_machine: "another machine" 1300.0, "another machine, no login" 1300.0;
}
