//! The setup of the made-up app: a Mac that is new, a Supernote that is backed up in no time, and an import
//! that ends when a test or [`FakeCore::plays`] says so.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use notedown_app_core::actions::{LoggedIn, NO_SNBAK};
use notedown_app_core::app::Event;
use notedown_app_core::config::{AppConfig, ExistingSetup, Mode, SetupRecord, SyncMark};
use notedown_app_core::import_job::{
    ANOTHER_RUNS, BackupFolder, Checked, JobEvent, JobKind, JobProgress, JobResult, RESTARTING,
};
use notedown_app_core::model::ModelEvent;
use notedown_app_core::process::ChildKind;
use notedown_app_core::setup::{existing_details, free_backup_folder, setup_folders};
use notedown_app_core::status::{Connection, ImportState, Status, Subject};
use notedown_app_core::supervisor::ChildState;
use notedown_app_core::token::token_key;
use notedown_app_model::settings::import_flow::Run;
use notedown_app_model::settings::setup::Found;
use serde_json::{Value, json};

use super::{FakeCore, no_model};
use crate::shell::engine::Engine;
use crate::shell::told::Told;

const DAY: u64 = 24 * 60 * 60_000;
/// Between two events of a job that plays by itself.
const STEP: Duration = Duration::from_millis(250);

/// What the made-up app knows for its setup.
pub(super) struct Setup {
    told: Option<Arc<Told>>,
    pub status: Status,
    job: Option<JobKind>,
    /// What the saved folder for the backup holds.
    holds: Option<BackupFolder>,
    /// What the next job says before the one who began it hears that it began.
    early: Vec<JobEvent>,
    /// The thread that goes through each job by itself.
    player: Option<Sender<JobKind>>,
}

impl Setup {
    pub fn new(status: Status) -> Self {
        Self {
            told: None,
            status,
            job: None,
            holds: None,
            early: Vec::new(),
            player: None,
        }
    }
}

/// `ms` since 1970 as the time in a backup.
pub fn utc(ms: u64) -> String {
    let (days, ms) = ((ms / DAY) as i64, ms % DAY);
    // The days of the civil calendar, counted from a 1 March.
    let days = days + 719_468;
    let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let part = (5 * of_year + 2) / 153;
    let (day, month) = (of_year - (153 * part + 2) / 5 + 1, (part + 2) % 12 + 1);
    let year = year + era * 400 + i64::from(month <= 2);
    let (hour, minute) = (ms / 3_600_000, ms / 60_000 % 60);
    let (second, ms) = (ms / 1_000 % 60, ms % 1_000);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z")
}

/// How far a job is.
pub fn progress(kind: JobKind) -> JobProgress {
    JobProgress {
        kind,
        files: None,
        bytes: None,
        done: None,
        total: None,
        phase: None,
    }
}

/// A job ended well, with this as its last line.
pub fn done(kind: JobKind, json: Value) -> JobEvent {
    let is_check = matches!(kind, JobKind::ImportDryRun | JobKind::AppDataDryRun);
    JobEvent::Done(JobResult {
        kind,
        ok: true,
        json,
        checked: is_check.then(Arc::<Checked>::default),
    })
}

/// What a check of a backup with so many files says.
pub fn plan(files: u64, on_server: u64) -> Value {
    json!({
        "folders": [{"source": "Note", "target": "NOTE/Note", "files": files, "folders": 1,
                     "bytes": files * 2_100_000}],
        "skipped": [], "errors": [], "filesPresent": on_server, "files": files,
        "bytes": files * 2_100_000, "needsReplace": on_server > 0,
    })
}

/// What a check or an import of so many digests says.
pub fn digests(count: u64, dry_run: bool) -> Value {
    json!({
        "dryRun": dry_run, "digests": count, "groups": count.min(1), "marks": 0,
        "leftToDevice": [], "withoutGroup": [], "skipped": [], "replaced": 0,
    })
}

impl FakeCore {
    /// Where the app hears from now on what happens.
    pub fn tells(&self, told: Told) {
        self.said().setup.told = Some(Arc::new(told));
    }

    /// From now on each job goes on and ends by itself.
    pub fn plays(self: &Arc<Self>) -> Result<(), String> {
        let (player, jobs) = channel();
        self.said().setup.player = Some(player);
        let core = Arc::downgrade(self);
        let play = move || {
            while let (Ok(kind), Some(core)) = (jobs.recv(), core.upgrade()) {
                core.play(kind);
            }
        };
        let thread = std::thread::Builder::new().name("made-up jobs".to_owned());
        let started = thread.spawn(play).map_err(|why| why.to_string());
        started.map(drop)
    }

    pub(super) fn tell(&self, event: Event) {
        let told = self.said().setup.told.clone();
        if let Some(told) = told {
            told.tell(event);
        }
    }

    /// This Mac never had Notedown.
    pub fn is_fresh(&self) {
        let mut said = self.said();
        said.account = None;
        said.model = no_model();
        said.config = AppConfig {
            data_dir: self.places.home.join("notedown-data"),
            last_update_check_ms: said.config.last_update_check_ms,
            ..AppConfig::default()
        };
        let status = &mut said.setup.status;
        status.server.state = None;
        status.device.last_sync_ms = None;
        status.connection = Connection::Unknown;
        status.account = None;
        status.existing = ExistingSetup::default();
    }

    /// Changes what the config remembers of the setup, and tells it.
    pub fn records(&self, change: impl FnOnce(&mut SetupRecord)) {
        change(&mut self.said().config.setup);
        self.tell(Event::SetupRecord);
    }

    /// The next job is that fast.
    pub fn next_job_says(&self, events: Vec<JobEvent>) {
        self.said().setup.early = events;
    }

    /// From now on no call fails.
    pub fn works_again(&self) {
        self.said().fails.clear();
    }

    /// The config that an earlier run of the app saved, with its account.
    pub fn had(&self, config: AppConfig) {
        let mut said = self.said();
        said.account.clone_from(&config.account);
        said.setup.holds = config.setup.backup_dir.is_some().then(|| {
            let time = utc((self.clock)());
            BackupFolder::Resumable { time }
        });
        said.config = config;
    }

    /// A program of this Mac ended, or began.
    pub fn program_changes(&self, kind: ChildKind) {
        self.tell(Event::Process {
            kind,
            state: ChildState::Stopped,
        });
    }

    /// The download of the OCR model ended.
    pub fn has_model(&self) {
        let mut said = self.said();
        said.model.pulling = false;
        said.model.installed = true;
        said.model.size_bytes = 3_600_000_000;
        let model = said.model.clone();
        drop(said);
        self.tell(Event::Model(ModelEvent::Ready(model)));
    }

    /// Changes what the status says from now on, and tells it.
    pub fn knows(&self, change: impl FnOnce(&mut Status)) {
        change(&mut self.said().setup.status);
        self.tell(Event::Status(Box::new(self.status())));
    }

    /// The status for the config of now.
    pub fn status(&self) -> Status {
        let config = Engine::config(self);
        let mut status = self.said().setup.status.clone();
        status.setup.mode = config.mode;
        status.subject = Subject::of(&config);
        status
    }

    /// The job that runs says this.
    pub fn job_says(&self, event: JobEvent) {
        let now = (self.clock)();
        let key = token_key(&Engine::config(self)).unwrap_or_default();
        let mut guard = self.said();
        let said = &mut *guard;
        let setup = &mut said.setup;
        let time = utc(now);
        match &event {
            JobEvent::Progress(_) => {}
            JobEvent::Done(result) => match result.kind {
                JobKind::Backup if result.ok => setup.holds = Some(BackupFolder::Complete { time }),
                JobKind::Import | JobKind::AppData if result.ok => {
                    let account = setup.status.account.get_or_insert(ImportState {
                        imported: Some(false),
                        app_data_imported: Some(false),
                    });
                    match result.kind {
                        JobKind::Import => account.imported = Some(true),
                        _ => {
                            account.app_data_imported = Some(true);
                            let record = &mut said.config.setup;
                            (record.backup_dir, record.snbak) = (None, None);
                            // The next sync is the first one.
                            record.sync_mark = Some(SyncMark {
                                key,
                                seq: 0,
                                at_ms: now,
                                sync_at_mark: None,
                            });
                        }
                    }
                }
                _ => {}
            },
            JobEvent::Failed {
                kind: JobKind::Backup,
                ..
            }
            | JobEvent::Paused { .. } => setup.holds = Some(BackupFolder::Resumable { time }),
            JobEvent::Failed { .. } => {}
        }
        if !matches!(event, JobEvent::Progress(_)) {
            setup.job = None;
        }
        drop(guard);
        self.tell(Event::Job(event));
    }

    pub(super) fn has_job(&self) -> Option<JobKind> {
        self.said().setup.job
    }

    /// What the page asks for in the made-up app, by the names of [`Engine`].
    pub(super) fn make_account(&self, name: &str, email: &str) -> Result<LoggedIn, String> {
        let _start = self.starts.may()?;
        self.call("create account", &format!("{name} {email}"))?;
        let mut said = self.said();
        said.account = Some(name.to_owned());
        said.config.email = Some(email.to_owned());
        said.setup.status.connection = Connection::Reached;
        said.setup.status.account = Some(ImportState {
            imported: Some(false),
            app_data_imported: Some(false),
        });
        drop(said);
        Ok(LoggedIn {
            config: Engine::config(self),
            keychain: None,
            not_connected: None,
        })
    }

    /// Only what is below the folder of this app.
    pub(super) fn find(&self) -> Found {
        let home = &self.places.home;
        let mut folders = setup_folders(&Engine::config(self), Some(home));
        folders.retain(|folder| folder.starts_with(home));
        Found {
            home: Some(home.clone()),
            folders: existing_details(&folders),
        }
    }

    pub(super) fn begin(&self, run: &Run) -> Result<(), String> {
        let _start = self.starts.may()?;
        let what = match run {
            Run::Backup { address, .. } => format!("Backup {address}"),
            Run::Resume => "Resume".to_owned(),
            Run::Check => "Check".to_owned(),
            Run::Import {
                replace,
                allow_empty,
                ..
            } => format!("Import {replace} {allow_empty}"),
            Run::CheckDigests { empty, replace } => format!("CheckDigests {empty} {replace}"),
            Run::ImportDigests { empty, replace, .. } => {
                format!("ImportDigests {empty} {replace}")
            }
        };
        if self.has_job().is_some() {
            return Err(ANOTHER_RUNS.to_owned());
        }
        self.call("job", &what)?;
        let mut said = self.said();
        if let Run::Backup { address, folder } = run {
            said.config.setup.backup_url = Some(address.clone());
            said.config.setup.backup_dir = Some(folder.clone());
        }
        said.setup.job = Some(run.kind());
        let early = std::mem::take(&mut said.setup.early);
        if let Some(player) = &said.setup.player {
            let _ = player.send(run.kind());
        }
        drop(said);
        early.into_iter().for_each(|event| self.job_says(event));
        Ok(())
    }

    /// Goes through a job by itself, for a person who looks at the made-up app.
    fn play(&self, kind: JobKind) {
        let says = |event| {
            std::thread::sleep(STEP);
            // Somebody pressed Pause.
            let runs = self.has_job() == Some(kind);
            if runs {
                self.job_says(event);
            }
            runs
        };
        for n in 1..=20 {
            let own = match kind {
                JobKind::Backup => JobProgress {
                    files: Some(6 * n),
                    bytes: Some(12_600_000 * n),
                    ..progress(kind)
                },
                JobKind::Import => JobProgress {
                    phase: Some("importing".to_owned()),
                    done: Some(6 * n),
                    total: Some(120),
                    ..progress(kind)
                },
                _ => break,
            };
            if !says(JobEvent::Progress(own)) {
                return;
            }
        }
        if matches!(kind, JobKind::Import | JobKind::AppData) {
            says(JobEvent::Progress(JobProgress {
                phase: Some(RESTARTING.to_owned()),
                ..progress(kind)
            }));
        }
        says(done(
            kind,
            match kind {
                JobKind::Backup => json!({"errors": [], "stale": []}),
                JobKind::ImportDryRun => plan(120, 0),
                JobKind::Import => json!({}),
                JobKind::AppDataDryRun => digests(0, true),
                JobKind::AppData => digests(0, false),
            },
        ));
        self.knows(|_| {});
    }

    pub(super) fn pause_job(&self) -> Result<(), String> {
        self.call("pause backup", "")?;
        if let Some(kind) = self.has_job() {
            self.job_says(JobEvent::Paused { kind });
        }
        Ok(())
    }

    pub(super) fn found_backup(&self) -> Option<(PathBuf, BackupFolder)> {
        let said = self.said();
        let folder = said.config.setup.backup_dir.clone()?;
        let holds = said.setup.holds.clone();
        Some((folder, holds.unwrap_or(BackupFolder::Empty)))
    }

    pub(super) fn free_folder(&self) -> PathBuf {
        free_backup_folder(&self.places.home, (self.clock)())
    }

    pub(super) fn snbak(&self) -> Option<(PathBuf, u64)> {
        let file = self.said().config.setup.snbak.clone()?;
        Some((file, (self.clock)()))
    }

    pub(super) fn take_snbak(&self, file: &Path) -> Result<(PathBuf, u64), String> {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        self.call("use snbak", &name)?;
        self.said().config.setup.snbak = Some(file.to_owned());
        self.snbak().ok_or_else(|| NO_SNBAK.to_owned())
    }

    /// A new place has a server that runs, and says nothing of an account yet.
    pub(super) fn starts_at(&self, mode: Mode) {
        let status = &mut self.said().setup.status;
        status.server.state = (mode == Mode::Local).then_some(ChildState::Running {
            pid: 7,
            since_ms: 1,
        });
        status.connection = match mode {
            Mode::NotSet => Connection::Unknown,
            // Nobody is logged in.
            _ => Connection::Refused,
        };
        status.account = None;
        status.existing.server = mode == Mode::Local;
        status.existing.pipeline = false;
    }
}
