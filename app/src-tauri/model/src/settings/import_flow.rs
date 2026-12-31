//! Step 5 of the setup: the backup of the Supernote, the import of its files and then the one of its
//! digests. The command line refuses the digests before the files, so the order is fixed.
//!
//! [`ImportState`] is all that is remembered, and only [`next`] changes it: an [`Input`] goes in, the new
//! state and what the core has to do come out. Each [`Command`] but the two dialogs has one [`Reply`],
//! also when it was lost. The stage and the rows are worked out from the state, so there is no flag that
//! could say something else.
//!
//! A file that is missing on the server is deleted on the Supernote by its next sync. That is why a
//! backup has to be newer than the last sync and a day old at most, why each import needs a check of the
//! same backup, and why the core looks again right before the import.
//!
//! A press counts only when [`ImportState::view`] offers it: what is off on the page cannot be done.

mod view;

use std::path::PathBuf;
use std::sync::Arc;

use notedown_app_core::actions::NO_BACKUP_URL;
use notedown_app_core::config::{AppConfig, Mode};
use notedown_app_core::import_job::{
    AppDataResult, BACKUP_CHANGED, BackupFolder, Checked, ImportPlan, JobEvent, JobKind,
    JobProgress, JobResult, RESTARTING, ResultData, SNBAK_CHANGED, rfc3339_ms,
};
use notedown_app_core::status;
use notedown_app_core::token::token_key;

use super::checklist::Seen;
use super::{DID_NOT_WORK, Link, Tone, short_path};
use crate::text::{ERROR, NAME, count, grouped, one_line, silent};
use crate::time::{Clock, DAY, LocalTime};

pub(super) use view::NoWords;
pub use view::{Control, Line, Lines, View};

/// The clock moves this often at least while something can become too old: somebody can set the clock of
/// the Mac. And a job that says nothing for so long is asked for.
const CLOCK_MS: u64 = 30_000;

/// A job is over, and what came of it is not known.
const UNHEARD: &str = "Notedown did not hear how it ended.";

pub const ADDRESS_HINT: &str = "http://192.168.1.20:8089";

/// What the step has to know of the config and the status.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Known {
    mode: Mode,
    /// The place and the account that the results belong to.
    place: String,
    address: Option<String>,
    folder: Option<PathBuf>,
    account: Option<status::ImportState>,
    last_sync_ms: Option<u64>,
}

impl Known {
    pub fn new(config: &AppConfig, seen: &Seen) -> Self {
        let key = token_key(config).unwrap_or_default();
        Self {
            mode: config.mode,
            place: format!("{key}|{}", config.data_dir.display()),
            address: config.setup.backup_url.clone(),
            folder: config.setup.backup_dir.clone(),
            account: seen.account,
            last_sync_ms: seen.last_sync_ms,
        }
    }
}

/// The two boxes that let an import replace what the server has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Files,
    Digests,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    ChooseFolder,
    MakeBackup,
    /// Forgets this backup and looks for a new folder.
    NewBackup,
    Pause,
    Resume,
    Check,
    Import,
    RetryImport,
    ChooseSnbak,
    NoDigests,
    ImportDigests,
    RetryDigests,
    /// Forgets the .snbak file.
    AnotherSnbak,
    Again,
    /// Leaves "Import again" before its import began.
    Leave,
    Tick(Tick, bool),
}

impl Press {
    /// Whether it begins nothing and forgets nothing. The focus never goes to another button by itself.
    pub fn is_harmless(self) -> bool {
        matches!(
            self,
            Self::ChooseFolder | Self::ChooseSnbak | Self::Pause | Self::Tick(..)
        )
    }
}

pub enum Input {
    /// The page Setup is there.
    Opened,
    /// The window or the page is gone.
    Closed,
    /// The config or the status is another one.
    Know(Known),
    Clock(u64),
    /// The same while somebody can see the page: now it can ask for a job that says nothing.
    Tick(u64),
    /// The address was typed.
    Address(String),
    /// The two dialogs. Nothing comes after Cancel.
    FolderChosen(PathBuf),
    SnbakChosen(PathBuf),
    Press(Press),
    Job(JobEvent),
    Reply(Reply),
}

/// A job for the core.
#[derive(Clone, PartialEq, Eq)]
pub enum Run {
    /// Saves the address and the folder, then makes the backup.
    Backup { address: String, folder: PathBuf },
    /// Goes on with the backup in the saved folder.
    Resume,
    /// Checks the backup in the saved folder. It never replaces, so that it says what is on the server.
    Check,
    /// The core refuses it when the backup or the account is not the one of the check any more.
    Import {
        replace: bool,
        allow_empty: bool,
        checked: Arc<Checked>,
    },
    /// With the saved .snbak file, or `empty` without one.
    CheckDigests { empty: bool, replace: bool },
    ImportDigests {
        empty: bool,
        replace: bool,
        checked: Arc<Checked>,
    },
}

impl Run {
    pub fn kind(&self) -> JobKind {
        match self {
            Self::Backup { .. } | Self::Resume => JobKind::Backup,
            Self::Check => JobKind::ImportDryRun,
            Self::Import { .. } => JobKind::Import,
            Self::CheckDigests { .. } => JobKind::AppDataDryRun,
            Self::ImportDigests { .. } => JobKind::AppData,
        }
    }
}

/// What the core has to do. A number comes back in the [`Reply`].
#[derive(Clone, PartialEq, Eq)]
pub enum Command {
    Run(u64, Run),
    /// Stops the backup, which can go on later.
    Pause,
    /// What the saved folder of the backup holds.
    ReadFolder(u64),
    /// The first folder for a new backup that is free.
    FindFolder(u64),
    /// The saved .snbak file and its time.
    ReadSnbak(u64),
    /// Saves this .snbak file and reads its time.
    UseSnbak(u64, PathBuf),
    /// Which job runs.
    ReadJob(u64),
    /// The dialog for the folder of the backup, which begins at this one.
    ChooseFolder(Option<PathBuf>),
    /// The dialog for the .snbak file.
    ChooseSnbak,
}

/// What came of a [`Command`]. The errors are for the user.
pub enum Reply {
    /// Whether the job began. How it goes on comes as [`Input::Job`].
    Began(u64, Result<(), String>),
    Paused(Result<(), String>),
    /// `None` when no folder is saved.
    Folder(u64, Result<Option<(PathBuf, BackupFolder)>, String>),
    Found(u64, Option<PathBuf>),
    /// `None` when there is no file any more, or none was saved.
    Snbak(u64, Option<(PathBuf, u64)>),
    SnbakUsed(u64, Result<(PathBuf, u64), String>),
    Job(u64, Option<JobKind>),
    /// The look for the job did not work.
    JobNotRead,
    /// Of a dialog that did not open.
    NotChosen,
}

impl Command {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::Run(_, Run::Backup { .. }) => "Backup",
            Self::Run(_, Run::Resume) => "ResumeBackup",
            Self::Run(_, Run::Check) => "CheckBackup",
            Self::Run(_, Run::Import { .. }) => "Import",
            Self::Run(_, Run::CheckDigests { .. }) => "CheckDigests",
            Self::Run(_, Run::ImportDigests { .. }) => "ImportDigests",
            Self::Pause => "PauseBackup",
            Self::ReadFolder(_) => "ReadFolder",
            Self::FindFolder(_) => "FindFolder",
            Self::ReadSnbak(_) => "ReadSnbak",
            Self::UseSnbak(..) => "UseSnbak",
            Self::ReadJob(_) => "ReadJob",
            Self::ChooseFolder(_) => "ChooseBackup",
            Self::ChooseSnbak => "ChooseSnbak",
        }
    }

    pub(super) fn lost(&self) -> Reply {
        let why = || DID_NOT_WORK.to_owned();
        match self {
            Self::Run(number, _) => Reply::Began(*number, Err(why())),
            Self::Pause => Reply::Paused(Err(why())),
            Self::ReadFolder(number) => Reply::Folder(*number, Err(why())),
            Self::FindFolder(number) => Reply::Found(*number, None),
            Self::ReadSnbak(number) => Reply::Snbak(*number, None),
            Self::UseSnbak(number, _) => Reply::SnbakUsed(*number, Err(why())),
            Self::ReadJob(_) => Reply::JobNotRead,
            Self::ChooseFolder(_) | Self::ChooseSnbak => Reply::NotChosen,
        }
    }
}

impl Reply {
    pub(super) fn texts(&self) -> Vec<&str> {
        match self {
            Self::Began(_, Err(why))
            | Self::Paused(Err(why))
            | Self::Folder(_, Err(why))
            | Self::SnbakUsed(_, Err(why)) => vec![why],
            Self::Folder(_, Ok(Some((path, _))))
            | Self::Found(_, Some(path))
            | Self::Snbak(_, Some((path, _)))
            | Self::SnbakUsed(_, Ok((path, _))) => path.to_str().into_iter().collect(),
            Self::Began(_, Ok(()))
            | Self::Paused(Ok(()))
            | Self::Folder(_, Ok(None))
            | Self::Found(_, None)
            | Self::Snbak(_, None)
            | Self::Job(..)
            | Self::JobNotRead
            | Self::NotChosen => Vec::new(),
        }
    }
}

/// Every text of an event that came from outside. Give them to `fonts::ensure` before the page draws them.
pub fn job_texts(event: &JobEvent) -> Vec<String> {
    match event {
        JobEvent::Progress(_) | JobEvent::Paused { .. } => Vec::new(),
        JobEvent::Failed { text, .. } => vec![text.clone()],
        JobEvent::Done(result) => {
            let error = result.error().map(str::to_owned);
            let rest = match result.data() {
                Ok(ResultData::Backup(backup)) => {
                    let problems = backup.errors.into_iter();
                    problems.flat_map(|one| [one.path, one.message]).collect()
                }
                Ok(ResultData::ImportDryRun(plan)) => {
                    let folders = plan.folders.into_iter().map(|folder| folder.source);
                    let skipped = plan.skipped.into_iter();
                    let skipped = skipped.flat_map(|one| [one.path, one.reason]);
                    folders.chain(skipped).chain(plan.errors).collect()
                }
                Ok(_) | Err(_) => Vec::new(),
            };
            error.into_iter().chain(rest).collect()
        }
    }
}

/// What is known of a job.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    /// It was asked for.
    Asked,
    /// It did not begin. It stays until it is known whether another one runs, so that none can begin.
    Refused,
    Runs,
}

#[derive(Clone, PartialEq, Eq)]
struct Job {
    kind: JobKind,
    /// The number of its [`Command::Run`].
    turn: u64,
    stands: Stands,
    /// When it said something last, or when it was asked for.
    heard_ms: u64,
    progress: Option<JobProgress>,
    /// It began for another place or account, so its result says nothing about this one.
    is_old: bool,
    /// It is being stopped.
    pauses: bool,
}

impl Job {
    fn new(kind: JobKind, turn: u64, stands: Stands, now_ms: u64) -> Self {
        Self {
            kind,
            turn,
            stands,
            heard_ms: now_ms,
            progress: None,
            is_old: false,
            pauses: false,
        }
    }

    /// It said nothing for so long that somebody should look whether it still runs.
    fn is_quiet(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.heard_ms) >= CLOCK_MS
    }
}

/// How the last job ended.
#[derive(Clone, PartialEq, Eq)]
struct Ended {
    kind: JobKind,
    is_ok: bool,
    error: Option<String>,
    /// The files that the backup could not copy, a line for each.
    problems: Lines,
    /// The backup has files that the Supernote no longer has. The import refuses it.
    is_stale: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Backup {
    folder: PathBuf,
    holds: BackupFolder,
    /// Made since the app started, and not only found there.
    is_new: bool,
}

impl Backup {
    /// The time in the folder, `None` when it holds no backup. An inner `None` cannot be read.
    fn time(&self) -> Option<Option<u64>> {
        match &self.holds {
            BackupFolder::Resumable { time } | BackupFolder::Complete { time } => {
                Some(rfc3339_ms(time))
            }
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Snbak {
    /// `None` when the Supernote has no digests.
    file: Option<PathBuf>,
    time_ms: u64,
    /// Chosen since the app started.
    is_new: bool,
}

/// The files as they were checked.
#[derive(Clone, PartialEq, Eq)]
struct Plan {
    found: Arc<ImportPlan>,
    /// A line for each folder and each file with a problem.
    lines: Lines,
    checked: Arc<Checked>,
}

/// The digests as they were checked.
#[derive(Clone, PartialEq, Eq)]
struct Digests {
    result: AppDataResult,
    checked: Arc<Checked>,
    /// The check was one with Replace, and so is its import.
    replace: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Address,
    BackingUp,
    Paused,
    /// The backup ended with errors.
    BackupFailed,
    TooOld,
    Review,
    Importing,
    ImportFailed,
    Digests,
    DigestReview,
    ImportingDigests,
    DigestsFailed,
    Done,
}

/// What a press changes before its job begins. A start that is refused brings it back.
#[derive(Clone, PartialEq, Eq)]
struct Before {
    last: Option<Ended>,
    backup: Option<Backup>,
    plan: Option<Plan>,
    replace: bool,
    snbak: Option<Snbak>,
}

/// All that step 5 remembers. It lives as long as the app.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ImportState {
    /// The page was there once. Before that nobody follows the jobs.
    is_followed: bool,
    now_ms: u64,
    known: Known,
    /// The newest sync that was ever seen here. The status forgets it while the server is off.
    newest_sync_ms: Option<u64>,

    /// The fields for a new backup.
    address: String,
    folder: Option<PathBuf>,

    job: Option<Job>,
    /// It is over, but its end was not heard. It can still come.
    unheard: Option<Job>,
    /// Goes on with each start and end of a job. An answer with an older number says nothing any more.
    turn: u64,
    /// The look for the job that runs is on its way.
    looks: bool,
    before: Option<Before>,
    last: Option<Ended>,
    /// A job ended here.
    has_ended: bool,
    /// Why a press did not work.
    problem: Option<String>,

    backup: Option<Backup>,
    plan: Option<Plan>,
    replace: bool,
    /// The check begins as soon as the folder was read.
    checks_next: bool,
    /// The last look at the folder got lost, and this is the second one.
    reads_again: bool,

    snbak: Option<Snbak>,
    digests: Option<Digests>,
    replace_digests: bool,
    /// The .snbak file is being saved.
    saves_snbak: bool,

    /// "Import again": only what was made since then counts, and both imports replace.
    again: bool,
    /// The import of the files began since then, so the server can have fewer of them now.
    is_touched: bool,
    files_done: bool,
    digests_done: bool,

    /// The numbers of the newest reads.
    folder_read: u64,
    find: u64,
    snbak_read: u64,
}

silent!(
    ImportState,
    Known,
    Run,
    Command,
    Snbak,
    Backup,
    View,
    Line,
    Plan,
    Digests,
    Before
);

/// What happens after `input`.
pub fn next(state: &ImportState, input: Input) -> (ImportState, Vec<Command>) {
    let mut state = state.clone();
    let commands = state.take(input);
    (state, commands)
}

impl ImportState {
    fn take(&mut self, input: Input) -> Vec<Command> {
        let before = matches!(input, Input::Press(_)).then(|| Before {
            last: self.last.clone(),
            backup: self.backup.clone(),
            plan: self.plan.clone(),
            replace: self.replace,
            snbak: self.snbak.clone(),
        });
        let commands = self.takes(input);
        if commands
            .iter()
            .any(|command| matches!(command, Command::Run(..)))
        {
            self.before = before;
        }
        let job = self.job.as_ref();
        self.is_touched |=
            job.is_some_and(|job| job.kind == JobKind::Import && job.stands == Stands::Runs);
        commands
    }

    fn takes(&mut self, input: Input) -> Vec<Command> {
        match input {
            Input::Opened => self.opened(),
            Input::Closed => {
                // Nothing was made yet, so nobody has to finish it.
                let has_backup = self.backup.as_ref().is_some_and(|backup| backup.is_new);
                if self.can_leave() && !has_backup {
                    self.forget_run();
                }
                Vec::new()
            }
            Input::Know(known) => self.know(known),
            Input::Clock(now_ms) => {
                self.now_ms = now_ms;
                Vec::new()
            }
            Input::Tick(now_ms) => {
                self.now_ms = now_ms;
                match &mut self.job {
                    Some(job) if job.is_quiet(now_ms) => {
                        job.heard_ms = now_ms;
                        self.look_for_job()
                    }
                    _ => Vec::new(),
                }
            }
            Input::Address(address) => {
                self.address = address;
                Vec::new()
            }
            Input::FolderChosen(folder) => {
                self.find += 1;
                self.folder = Some(folder);
                Vec::new()
            }
            Input::SnbakChosen(file) => self.use_snbak(file),
            Input::Press(press) if self.view(&NoWords, None).offers(press) => self.press(press),
            Input::Press(_) => Vec::new(),
            Input::Job(event) => self.hear(event),
            Input::Reply(reply) => self.reply(reply),
        }
    }

    // What comes from the rest of the app.

    fn opened(&mut self) -> Vec<Command> {
        self.is_followed = true;
        self.address = self.known.address.clone().unwrap_or_default();
        let mut commands = vec![self.read_folder()];
        match &self.known.folder {
            Some(folder) if !self.again => {
                self.find += 1;
                self.folder = Some(folder.clone());
            }
            _ => commands.push(self.find_folder()),
        }
        commands.extend(self.read_snbak());
        // Also when one is known: its end can have been lost.
        self.looks = false;
        commands.extend(self.look_for_job());
        commands
    }

    fn know(&mut self, known: Known) -> Vec<Command> {
        let is_other_place = known.place != self.known.place || known.mode != self.known.mode;
        let account = self.known.account.filter(|_| !is_other_place);
        self.known = known;
        // The status does not say it while the server is off. What was imported stays so.
        self.known.account = self.known.account.or(account);
        if is_other_place {
            self.forget_run();
            self.newest_sync_ms = None;
        }
        self.newest_sync_ms = self.newest_sync_ms.max(self.known.last_sync_ms);
        if !is_other_place || !self.is_followed {
            return Vec::new();
        }
        let mut commands = vec![self.read_folder()];
        commands.extend(self.read_snbak());
        commands
    }

    fn read_snbak(&mut self) -> Option<Command> {
        if self.snbak.is_some() || self.saves_snbak {
            return None;
        }
        self.snbak_read += 1;
        Some(Command::ReadSnbak(self.snbak_read))
    }

    /// Nothing that was made or checked counts any more.
    fn forget_run(&mut self) {
        self.forget_results();
        self.has_ended = false;
        self.again = false;
        self.is_touched = false;
        self.files_done = false;
        self.digests_done = false;
        self.replace_digests = false;
        self.digests = None;
        self.saves_snbak = false;
        self.snbak_read += 1;
        if let Some(backup) = &mut self.backup {
            backup.is_new = false;
        }
        for job in [&mut self.job, &mut self.unheard].into_iter().flatten() {
            job.is_old = true;
        }
        self.before = None;
    }

    /// The results of the backup and of its check.
    fn forget_results(&mut self) {
        self.last = None;
        self.problem = None;
        self.plan = None;
        self.replace = false;
        self.checks_next = false;
    }

    // Presses.

    fn press(&mut self, press: Press) -> Vec<Command> {
        if !matches!(
            press,
            Press::Tick(..) | Press::ChooseFolder | Press::ChooseSnbak
        ) {
            self.problem = None;
        }
        match press {
            Press::ChooseFolder => vec![Command::ChooseFolder(self.folder.clone())],
            Press::MakeBackup => self.make_backup(),
            Press::NewBackup => self.new_backup(),
            Press::Pause => {
                if let Some(job) = &mut self.job {
                    job.pauses = true;
                }
                vec![Command::Pause]
            }
            Press::Resume => {
                // Only the saved address belongs to this backup.
                if self.known.address.is_none() {
                    self.problem = Some(NO_BACKUP_URL.to_owned());
                    return Vec::new();
                }
                self.forget_results();
                vec![self.begin(Run::Resume)]
            }
            Press::Check => vec![self.check()],
            Press::Import => {
                let needs = self
                    .plan
                    .as_ref()
                    .is_some_and(|plan| plan.found.needs_replace);
                self.import(self.again || (needs && self.replace))
            }
            // The button says that it replaces.
            Press::RetryImport => self.import(true),
            Press::ChooseSnbak => vec![Command::ChooseSnbak],
            Press::NoDigests => {
                self.snbak_read += 1;
                self.last = None;
                self.snbak = Some(Snbak {
                    file: None,
                    time_ms: self.now_ms,
                    is_new: true,
                });
                vec![self.check_digests()]
            }
            Press::ImportDigests => {
                let replace = self.digests.as_ref().is_some_and(|checked| checked.replace);
                self.import_digests(replace)
            }
            Press::RetryDigests => self.import_digests(true),
            Press::AnotherSnbak => {
                self.snbak_read += 1;
                self.snbak = None;
                self.digests = None;
                self.last = None;
                // The box is not there any more, and nobody may replace something without seeing it.
                self.replace_digests = false;
                Vec::new()
            }
            Press::Again => {
                self.forget_run();
                self.again = true;
                self.snbak = None;
                self.new_backup()
            }
            Press::Leave => {
                self.forget_run();
                Vec::new()
            }
            Press::Tick(Tick::Files, on) => {
                self.replace = on;
                Vec::new()
            }
            Press::Tick(Tick::Digests, on) => {
                self.replace_digests = on;
                Vec::new()
            }
        }
    }

    fn make_backup(&mut self) -> Vec<Command> {
        let Some(folder) = self.folder.clone() else {
            return Vec::new();
        };
        self.forget_results();
        // A read of the folder before it is about another backup.
        self.folder_read += 1;
        self.backup = Some(Backup {
            folder: folder.clone(),
            holds: BackupFolder::Empty,
            is_new: true,
        });
        let address = self.address.trim().to_owned();
        vec![self.begin(Run::Backup { address, folder })]
    }

    fn new_backup(&mut self) -> Vec<Command> {
        self.forget_results();
        self.folder_read += 1;
        self.backup = None;
        vec![self.find_folder()]
    }

    fn check(&mut self) -> Command {
        self.forget_results();
        self.begin(Run::Check)
    }

    // An import that failed stays one until the next one ends: a start can be refused.
    fn import(&mut self, replace: bool) -> Vec<Command> {
        let Some(plan) = &self.plan else {
            return Vec::new();
        };
        let run = Run::Import {
            replace,
            allow_empty: plan.found.files == 0,
            checked: plan.checked.clone(),
        };
        vec![self.begin(run)]
    }

    fn use_snbak(&mut self, file: PathBuf) -> Vec<Command> {
        // The dialog can stay open while the step goes on.
        if self.stage() != Stage::Digests || self.saves_snbak {
            return Vec::new();
        }
        self.last = None;
        self.problem = None;
        self.digests = None;
        self.saves_snbak = true;
        self.snbak_read += 1;
        vec![Command::UseSnbak(self.snbak_read, file)]
    }

    fn check_digests(&mut self) -> Command {
        self.digests = None;
        self.begin(Run::CheckDigests {
            empty: self.has_no_digests(),
            replace: self.replaces_digests(),
        })
    }

    fn import_digests(&mut self, replace: bool) -> Vec<Command> {
        let Some(digests) = &self.digests else {
            return Vec::new();
        };
        let run = Run::ImportDigests {
            empty: self.has_no_digests(),
            replace,
            checked: digests.checked.clone(),
        };
        vec![self.begin(run)]
    }

    fn has_no_digests(&self) -> bool {
        self.snbak
            .as_ref()
            .is_some_and(|snbak| snbak.file.is_none())
    }

    fn replaces_digests(&self) -> bool {
        self.again || self.replace_digests
    }

    fn begin(&mut self, run: Run) -> Command {
        self.turn += 1;
        self.unheard = None;
        self.job = Some(Job::new(run.kind(), self.turn, Stands::Asked, self.now_ms));
        Command::Run(self.turn, run)
    }

    fn read_folder(&mut self) -> Command {
        self.folder_read += 1;
        Command::ReadFolder(self.folder_read)
    }

    fn find_folder(&mut self) -> Command {
        self.find += 1;
        self.folder = None;
        Command::FindFolder(self.find)
    }

    // The jobs.

    fn hear(&mut self, event: JobEvent) -> Vec<Command> {
        if !self.is_followed {
            return Vec::new();
        }
        match event {
            JobEvent::Progress(progress) => self.progress(progress),
            JobEvent::Done(result) => self.ended(result.kind, Some(&result), None),
            JobEvent::Failed { kind, text } => self.ended(kind, None, Some(text)),
            JobEvent::Paused { kind } => {
                if self.end_job(kind).is_some() {
                    self.last = None;
                }
                vec![self.read_folder()]
            }
        }
    }

    fn progress(&mut self, progress: JobProgress) -> Vec<Command> {
        let restarts = progress.phase.as_deref() == Some(RESTARTING);
        match &mut self.job {
            Some(job) if job.kind == progress.kind => {
                // Its start has its own answer: this can be a word of the one before.
                job.heard_ms = self.now_ms;
                job.progress = Some(progress);
                Vec::new()
            }
            // After a start that was refused the server only starts again.
            _ if restarts => Vec::new(),
            // It can be the last word of a job that is over, or one that somebody else began.
            _ => self.look_for_job(),
        }
    }

    fn look_for_job(&mut self) -> Vec<Command> {
        match std::mem::replace(&mut self.looks, true) {
            true => Vec::new(),
            false => vec![Command::ReadJob(self.turn)],
        }
    }

    /// Which job runs, seen when `turn` was the newest number.
    fn found_job(&mut self, turn: u64, runs: Option<JobKind>) -> Vec<Command> {
        self.looks = false;
        let found = |turn, now_ms| runs.map(|kind| Job::new(kind, turn, Stands::Runs, now_ms));
        match self.job.as_ref().map(|job| job.stands) {
            // A job began or ended since that look.
            Some(Stands::Refused) if turn != self.turn => self.look_for_job(),
            _ if turn != self.turn => Vec::new(),
            // Its own answer is on the way.
            Some(Stands::Asked) => Vec::new(),
            Some(Stands::Runs) if self.job() == runs => Vec::new(),
            Some(Stands::Runs) => {
                let commands = self.not_heard();
                self.job = found(self.turn, self.now_ms);
                commands
            }
            None | Some(Stands::Refused) => {
                self.job = found(self.turn, self.now_ms);
                Vec::new()
            }
        }
    }

    /// The job is over, and nobody said how. So nothing that it did counts as done.
    fn not_heard(&mut self) -> Vec<Command> {
        self.turn += 1;
        self.unheard = self.job.take();
        if let Some(job) = self.unheard.as_ref().filter(|job| !job.is_old) {
            self.has_ended = true;
            self.last = Some(Ended {
                kind: job.kind,
                is_ok: false,
                error: Some(UNHEARD.to_owned()),
                problems: Lines::default(),
                is_stale: false,
            });
        }
        vec![self.read_folder()]
    }

    /// The job that ended, `None` when another one was asked for meanwhile.
    fn end_job(&mut self, kind: JobKind) -> Option<Job> {
        self.turn += 1;
        match &self.job {
            Some(job) if job.kind != kind => None,
            Some(_) => self.job.take(),
            None => {
                let unheard = self.unheard.take().filter(|job| job.kind == kind);
                unheard.or(Some(Job::new(kind, self.turn, Stands::Runs, self.now_ms)))
            }
        }
    }

    fn ended(
        &mut self,
        kind: JobKind,
        result: Option<&JobResult>,
        error: Option<String>,
    ) -> Vec<Command> {
        let job = self.end_job(kind);
        if job.is_none_or(|job| job.is_old) {
            return vec![self.read_folder()];
        }
        self.has_ended = true;
        let is_ok = result.is_some_and(|result| result.ok);
        let checked = result.and_then(|result| result.checked.clone());
        let mut last = Ended {
            kind,
            is_ok,
            error: error.or_else(|| Some(result?.error()?.to_owned())),
            problems: Lines::default(),
            is_stale: false,
        };
        let data = result.map(JobResult::data);
        // An answer that cannot be read is no good answer. What an import did is done all the same.
        if let Some(Err(why)) = &data
            && kind != JobKind::AppData
        {
            last.is_ok = false;
            last.error = last.error.or_else(|| Some(why.clone()));
        }
        let data = data.and_then(Result::ok);
        let is_ok = last.is_ok;
        let mut commands = Vec::new();
        match (kind, data) {
            (JobKind::Backup, data) => {
                if let Some(ResultData::Backup(backup)) = data {
                    last.problems = view::problem_lines(&backup.errors);
                    last.is_stale = !backup.stale.is_empty();
                    last.is_ok &= !last.is_stale;
                }
                commands.push(self.read_folder());
                // Only a good one gets to the review, where the check begins.
                self.checks_next = true;
            }
            // A check with errors has its plan too.
            (JobKind::ImportDryRun, data) => {
                // A tick is for what this one found.
                self.replace = false;
                self.plan = match (data, checked) {
                    (Some(ResultData::ImportDryRun(plan)), Some(checked)) => Some(Plan {
                        lines: view::plan_lines(&plan),
                        found: Arc::new(plan),
                        checked,
                    }),
                    _ => None,
                };
                if self.plan.is_none() {
                    commands.push(self.read_folder());
                }
            }
            (JobKind::Import, _) => {
                self.is_touched = true;
                self.files_done = is_ok;
                if !is_ok {
                    commands.push(self.read_folder());
                }
            }
            (JobKind::AppDataDryRun, data) => {
                self.digests = match (data, checked) {
                    (Some(ResultData::AppDataDryRun(result)), Some(checked)) if is_ok => {
                        Some(Digests {
                            result,
                            checked,
                            replace: self.replaces_digests(),
                        })
                    }
                    _ => None,
                };
            }
            (JobKind::AppData, _) => self.digests_done = is_ok,
        }
        self.last = Some(last);
        commands
    }

    // Replies.

    fn reply(&mut self, reply: Reply) -> Vec<Command> {
        match reply {
            Reply::Began(turn, answer) => self.began(turn, answer),
            Reply::Paused(answer) => {
                // The backup is gone by now, or it had just ended by itself.
                if let Some(job) = &mut self.job {
                    job.pauses = false;
                }
                self.problem = answer.err().or(self.problem.take());
                Vec::new()
            }
            Reply::Folder(number, answer) if number == self.folder_read => self.was_read(answer),
            Reply::Found(number, folder) if number == self.find => {
                self.folder = folder;
                Vec::new()
            }
            Reply::Snbak(number, found) if number == self.snbak_read => {
                self.snbak = found.map(|(file, time_ms)| Snbak {
                    file: Some(file),
                    time_ms,
                    is_new: false,
                });
                Vec::new()
            }
            Reply::SnbakUsed(number, answer) if number == self.snbak_read => {
                self.saves_snbak = false;
                match answer {
                    Ok((file, time_ms)) => {
                        self.snbak = Some(Snbak {
                            file: Some(file),
                            time_ms,
                            is_new: true,
                        });
                        let can = self.job.is_none() && !is_too_old(time_ms, self.now_ms);
                        can.then(|| self.check_digests()).into_iter().collect()
                    }
                    Err(why) => {
                        self.problem = Some(why);
                        Vec::new()
                    }
                }
            }
            Reply::Job(turn, runs) => self.found_job(turn, runs),
            Reply::JobNotRead => {
                self.looks = false;
                // It did not begin, and the core refuses the next one if another one runs.
                self.job.take_if(|job| job.stands == Stands::Refused);
                Vec::new()
            }
            Reply::Folder(..)
            | Reply::Found(..)
            | Reply::Snbak(..)
            | Reply::SnbakUsed(..)
            | Reply::NotChosen => Vec::new(),
        }
    }

    fn began(&mut self, turn: u64, answer: Result<(), String>) -> Vec<Command> {
        let Some(job) = self.job.as_mut().filter(|job| job.turn == turn) else {
            return Vec::new();
        };
        let before = self.before.take();
        let Err(why) = answer else {
            job.stands = Stands::Runs;
            // A look from before this says nothing of it.
            self.turn += 1;
            return Vec::new();
        };
        job.stands = Stands::Refused;
        let kind = job.kind;
        if let Some(before) = before {
            self.last = before.last;
            self.backup = before.backup;
            self.plan = before.plan;
            self.replace = before.replace;
            self.snbak = before.snbak;
        }
        match why.as_str() {
            BACKUP_CHANGED => self.plan = None,
            SNBAK_CHANGED => self.digests = None,
            _ => {}
        }
        self.problem = Some(why);
        self.looks = false;
        let mut commands = self.look_for_job();
        if matches!(kind, JobKind::AppDataDryRun | JobKind::AppData) {
            return commands;
        }
        // Somebody can have moved the folder away.
        commands.push(self.read_folder());
        commands
    }

    fn was_read(
        &mut self,
        answer: Result<Option<(PathBuf, BackupFolder)>, String>,
    ) -> Vec<Command> {
        let checks_next = std::mem::take(&mut self.checks_next);
        let found = match answer {
            Ok(found) => found,
            Err(why) => {
                self.checks_next = checks_next;
                if !std::mem::replace(&mut self.reads_again, true) {
                    return vec![self.read_folder()];
                }
                self.reads_again = false;
                self.problem = Some(why);
                return Vec::new();
            }
        };
        self.reads_again = false;
        let backup = found.map(|(folder, holds)| Backup {
            is_new: self
                .backup
                .as_ref()
                .is_some_and(|old| old.is_new && old.folder == folder),
            folder,
            holds,
        });
        if backup != self.backup {
            // It is not what was checked.
            self.plan = None;
            if let Some(job) = &mut self.job
                && job.kind == JobKind::ImportDryRun
            {
                job.is_old = true;
            }
        }
        self.backup = backup;
        match checks_next && self.job.is_none() && self.stage() == Stage::Review {
            true => vec![self.check()],
            false => Vec::new(),
        }
    }

    // What is shown.

    /// The job that runs.
    pub fn job(&self) -> Option<JobKind> {
        self.job.as_ref().map(|job| job.kind)
    }

    /// A job ended since the app started. Its result stays while the server starts again.
    pub fn has_result(&self) -> bool {
        self.has_ended
    }

    /// The last job or the last press did not work.
    pub fn has_problem(&self) -> bool {
        self.problem.is_some() || self.last.as_ref().is_some_and(|last| !last.is_ok)
    }

    /// The line of the step after a backup or an import that did not get to its end.
    pub fn stopped(&self) -> Option<&'static str> {
        const BACKUP: &str = "The backup did not work. Try again.";
        let failed = |kind| self.failed(kind).is_some();
        match self.stage() {
            Stage::Address => failed(JobKind::Backup).then_some(BACKUP),
            Stage::BackupFailed => Some(BACKUP),
            Stage::Paused => Some("The backup did not finish. Resume it."),
            Stage::TooOld => Some("This backup cannot be imported any more. Make a new one."),
            Stage::Review if self.job.is_none() && self.plan.is_none() => {
                failed(JobKind::ImportDryRun)
                    .then_some("The check of the backup did not work. Try again.")
            }
            Stage::ImportFailed => Some("The import did not finish. Try again."),
            Stage::DigestsFailed => Some("The import of the digests did not finish. Try again."),
            _ => None,
        }
    }

    /// "Import again" was pressed, and not both imports are done since then.
    pub fn again_runs(&self) -> bool {
        self.again && !(self.files_done && self.digests_done)
    }

    /// "Import again" can still be left: nothing changed on the server.
    fn can_leave(&self) -> bool {
        self.again && !self.is_touched && self.job.is_none()
    }

    /// The last check found files on the server.
    pub fn files_on_server(&self) -> bool {
        self.plan
            .as_ref()
            .is_some_and(|plan| plan.found.files_present > 0)
    }

    /// The address in the field.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Where the step stands. The first line that fits counts.
    pub fn stage(&self) -> Stage {
        if let Some(job) = &self.job {
            return match job.kind {
                JobKind::Backup => Stage::BackingUp,
                JobKind::ImportDryRun => Stage::Review,
                JobKind::Import => Stage::Importing,
                JobKind::AppDataDryRun => Stage::DigestReview,
                JobKind::AppData => Stage::ImportingDigests,
            };
        }
        match self.is_done(self.files_done, |account| account.imported) {
            true => self.digest_stage(),
            false => self.file_stage(),
        }
    }

    /// What was done here counts at once, also while the server starts again after it.
    fn is_done(&self, here: bool, says: impl Fn(status::ImportState) -> Option<bool>) -> bool {
        here || (!self.again && self.known.account.and_then(says) == Some(true))
    }

    fn failed(&self, kind: JobKind) -> Option<&Ended> {
        self.last
            .as_ref()
            .filter(|last| last.kind == kind && !last.is_ok)
    }

    fn digest_stage(&self) -> Stage {
        if self.is_done(self.digests_done, |account| account.app_data_imported) {
            return Stage::Done;
        }
        let Some(snbak) = self.snbak.as_ref().filter(|one| one.is_new || !self.again) else {
            return Stage::Digests;
        };
        // Before each import, also before the next try of one that failed.
        if is_too_old(snbak.time_ms, self.now_ms) {
            return Stage::Digests;
        }
        match (&self.digests, self.failed(JobKind::AppData)) {
            (None, _) => Stage::Digests,
            (Some(_), Some(_)) => Stage::DigestsFailed,
            (Some(_), None) => Stage::DigestReview,
        }
    }

    fn file_stage(&self) -> Stage {
        let is_old = self.backup_problem().is_some();
        if self.failed(JobKind::Import).is_some() {
            return if is_old {
                Stage::TooOld
            } else {
                Stage::ImportFailed
            };
        }
        let backup = self.backup.as_ref().filter(|one| one.is_new || !self.again);
        let Some(backup) = backup.filter(|backup| backup.time().is_some()) else {
            return Stage::Address;
        };
        match (&backup.holds, self.failed(JobKind::Backup)) {
            _ if is_old => Stage::TooOld,
            (_, Some(_)) => Stage::BackupFailed,
            (BackupFolder::Resumable { .. }, _) => Stage::Paused,
            _ => Stage::Review,
        }
    }

    /// Why the backup may not be imported any more, not even its rest. `None` without a backup too.
    fn backup_problem(&self) -> Option<&'static str> {
        let made = self.backup.as_ref()?.time()?;
        let Some(made) = made else {
            return Some("The time of this backup is not known.");
        };
        if is_too_old(made, self.now_ms) {
            return Some("This backup is older than 24 hours.");
        }
        // A backup from the moment of the sync can be from before it.
        if self.newest_sync_ms.is_some_and(|sync| made <= sync) {
            return Some("The Supernote synced after this backup.");
        }
        let last = self.failed(JobKind::Backup);
        last.is_some_and(|last| last.is_stale)
            .then_some("The Supernote no longer has some files of this backup.")
    }

    /// In how many ms the words change because time goes by. `None` when nothing can become too old.
    pub fn next_ms(&self, local: &dyn LocalTime) -> Option<u64> {
        if let Some(job) = &self.job {
            let quiet_ms = self.now_ms.saturating_sub(job.heard_ms);
            return Some(CLOCK_MS.saturating_sub(quiet_ms).max(1));
        }
        let backup = || self.backup.as_ref()?.time()?;
        let ends = |at: u64| at.saturating_add(DAY + 1);
        let at = match self.stage() {
            Stage::Review => {
                let tomorrow = local.midnight(self.now_ms, 1);
                backup().map(|made| ends(made).min(tomorrow))
            }
            Stage::Paused | Stage::BackupFailed | Stage::ImportFailed => backup().map(ends),
            Stage::DigestReview | Stage::DigestsFailed => {
                self.snbak.as_ref().map(|snbak| ends(snbak.time_ms))
            }
            _ => None,
        }?;
        Some(at.saturating_sub(self.now_ms).clamp(1, CLOCK_MS))
    }
}

/// Whether something from `at_ms` is more than a day old. The core has the same rule.
fn is_too_old(at_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(at_ms) > DAY
}
