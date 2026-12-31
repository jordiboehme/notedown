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

use std::path::{Path, PathBuf};
use std::sync::Arc;

use notedown_app_core::actions::NO_BACKUP_URL;
use notedown_app_core::config::{AppConfig, Mode};
use notedown_app_core::import_job::{
    AppDataResult, BackupFolder, BackupProblem, ImportPlan, JobEvent, JobKind, JobProgress,
    JobResult, RESTARTING, ResultData, rfc3339_ms,
};
use notedown_app_core::status;
use notedown_app_core::token::token_key;

use super::checklist::Seen;
use super::{DID_NOT_WORK, Link, Tone, short_path};
use crate::text::{ERROR, NAME, count, grouped, one_line, silent};
use crate::time::{Clock, DAY, LocalTime};

/// The clock moves this often at least while something can become too old: somebody can set the clock of
/// the Mac.
const CLOCK_MS: u64 = 30_000;

pub const ADDRESS_HINT: &str = "http://192.168.1.20:8089";
const KEEP_OFF: &str = "Do not write on the Supernote until the first sync in step 6 is done.";
const ONLY_IF_LOST: &str = "Import again only if the server lost files. Make a new backup first: a \
                            file that is missing on the server is deleted on the Supernote.";
const NO_SYNC_AFTER: &str = "Until the import is done, the Supernote cannot sync with this server.";
const SYNC_NOT_SEEN: &str = "Notedown cannot see the last sync of the Supernote. Wait until the \
                             server answers.";
const OLD_SNBAK: &str = "This .snbak file is older than 24 hours. Make a new one on the Supernote and \
                         copy it to this Mac.";
const ELSEWHERE: &str = "Import the Supernote on the other machine.";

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
    Tick(Tick, bool),
}

pub enum Input {
    /// The page Setup is there.
    Opened,
    /// The window or the page is gone.
    Closed,
    /// The config or the status is another one.
    Know(Known),
    Clock(u64),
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
    Backup {
        address: String,
        folder: PathBuf,
    },
    /// Goes on with the backup in the saved folder.
    Resume,
    /// Checks the backup in the saved folder. It never replaces, so that it says what is on the server.
    Check,
    Import {
        replace: bool,
        allow_empty: bool,
    },
    /// With the saved .snbak file, or `empty` without one.
    CheckDigests {
        empty: bool,
        replace: bool,
    },
    ImportDigests {
        empty: bool,
        replace: bool,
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
            Self::ReadJob(number) => Reply::Job(*number, None),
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
    progress: Option<JobProgress>,
    /// It began for another place or account, so its result says nothing about this one.
    is_old: bool,
    /// It is being stopped.
    pauses: bool,
}

impl Job {
    fn new(kind: JobKind, turn: u64, stands: Stands) -> Self {
        Self {
            kind,
            turn,
            stands,
            progress: None,
            is_old: false,
            pauses: false,
        }
    }
}

/// How the last job ended.
#[derive(Clone, PartialEq, Eq)]
struct Ended {
    kind: JobKind,
    is_ok: bool,
    error: Option<String>,
    /// The files that the backup could not copy.
    problems: Vec<BackupProblem>,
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

/// The digests as they were checked.
#[derive(Clone, PartialEq, Eq)]
struct Checked {
    result: AppDataResult,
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
    /// Goes on with each start and end of a job. An answer with an older number says nothing any more.
    turn: u64,
    last: Option<Ended>,
    /// A job ended here.
    has_ended: bool,
    /// Why a press did not work.
    problem: Option<String>,

    backup: Option<Backup>,
    plan: Option<Arc<ImportPlan>>,
    replace: bool,
    /// The check begins as soon as the folder was read.
    checks_next: bool,

    snbak: Option<Snbak>,
    digests: Option<Checked>,
    replace_digests: bool,
    /// The .snbak file is being saved.
    saves_snbak: bool,

    /// "Import again": only what was made since then counts, and both imports replace.
    again: bool,
    files_done: bool,
    digests_done: bool,

    /// The numbers of the newest reads.
    folder_read: u64,
    find: u64,
    snbak_read: u64,
}

silent!(ImportState, Known, Run, Command, Snbak, Backup, View, Line);

/// What happens after `input`.
pub fn next(state: &ImportState, input: Input) -> (ImportState, Vec<Command>) {
    let mut state = state.clone();
    let commands = state.take(input);
    (state, commands)
}

impl ImportState {
    fn take(&mut self, input: Input) -> Vec<Command> {
        match input {
            Input::Opened => self.opened(),
            Input::Closed => {
                // Nothing was made yet, so nobody has to finish it.
                let has_backup = self.backup.as_ref().is_some_and(|backup| backup.is_new);
                let has_begun = self.job.is_some() || has_backup || self.files_done;
                if self.again && !has_begun {
                    self.forget_run();
                }
                Vec::new()
            }
            Input::Know(known) => self.know(known),
            Input::Clock(now_ms) => {
                self.now_ms = now_ms;
                Vec::new()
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
        // One that was only asked for has its own answer on the way.
        if self.job.is_none() {
            commands.push(Command::ReadJob(self.turn));
        }
        commands
    }

    fn know(&mut self, known: Known) -> Vec<Command> {
        let is_other_place = known.place != self.known.place || known.mode != self.known.mode;
        self.known = known;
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
        self.files_done = false;
        self.digests_done = false;
        self.replace_digests = false;
        self.digests = None;
        self.saves_snbak = false;
        self.snbak_read += 1;
        if let Some(backup) = &mut self.backup {
            backup.is_new = false;
        }
        if let Some(snbak) = &mut self.snbak {
            snbak.is_new = false;
        }
        if let Some(job) = &mut self.job {
            job.is_old = true;
        }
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
                let needs = self.plan.as_ref().is_some_and(|plan| plan.needs_replace);
                vec![self.import(self.again || (needs && self.replace))]
            }
            // The button says that it replaces.
            Press::RetryImport => vec![self.import(true)],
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
                vec![self.import_digests(replace)]
            }
            Press::RetryDigests => vec![self.import_digests(true)],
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

    fn import(&mut self, replace: bool) -> Command {
        self.last = None;
        self.files_done = false;
        let allow_empty = self.plan.as_ref().is_some_and(|plan| plan.files == 0);
        self.begin(Run::Import {
            replace,
            allow_empty,
        })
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

    fn import_digests(&mut self, replace: bool) -> Command {
        self.last = None;
        self.digests_done = false;
        self.begin(Run::ImportDigests {
            empty: self.has_no_digests(),
            replace,
        })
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
        self.job = Some(Job::new(run.kind(), self.turn, Stands::Asked));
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
            JobEvent::Progress(progress) => {
                self.progress(progress);
                Vec::new()
            }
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

    fn progress(&mut self, progress: JobProgress) {
        let restarts = progress.phase.as_deref() == Some(RESTARTING);
        match &mut self.job {
            Some(job) if job.kind == progress.kind => {
                if !restarts {
                    job.stands = Stands::Runs;
                }
                job.progress = Some(progress);
            }
            // After a start that was refused the server only starts again.
            _ if restarts => {}
            // Somebody else began it.
            _ => {
                self.turn += 1;
                self.job = Some(Job {
                    progress: Some(progress.clone()),
                    ..Job::new(progress.kind, self.turn, Stands::Runs)
                });
            }
        }
    }

    /// The job that ended, `None` when another one was asked for meanwhile.
    fn end_job(&mut self, kind: JobKind) -> Option<Job> {
        self.turn += 1;
        match &self.job {
            Some(job) if job.kind != kind => None,
            _ => Some(
                self.job
                    .take()
                    .unwrap_or(Job::new(kind, self.turn, Stands::Runs)),
            ),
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
        let mut last = Ended {
            kind,
            is_ok,
            error: error.or_else(|| Some(result?.error()?.to_owned())),
            problems: Vec::new(),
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
                    last.problems = backup.errors;
                    last.is_stale = !backup.stale.is_empty();
                    last.is_ok &= !last.is_stale;
                }
                commands.push(self.read_folder());
                // Only a good one gets to the review, where the check begins.
                self.checks_next = true;
            }
            // A check with errors has its plan too.
            (JobKind::ImportDryRun, data) => {
                self.plan = match data {
                    Some(ResultData::ImportDryRun(plan)) => Some(Arc::new(plan)),
                    _ => None,
                };
                if self.plan.is_none() {
                    commands.push(self.read_folder());
                }
            }
            (JobKind::Import, _) => {
                self.files_done = is_ok;
                if !is_ok {
                    commands.push(self.read_folder());
                }
            }
            (JobKind::AppDataDryRun, data) => {
                self.digests = match data {
                    Some(ResultData::AppDataDryRun(result)) if is_ok => Some(Checked {
                        result,
                        replace: self.replaces_digests(),
                    }),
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
            Reply::Job(turn, runs) => match self.job.as_ref().map(|job| job.stands) {
                None | Some(Stands::Refused) if turn == self.turn => {
                    self.job = runs.map(|kind| Job::new(kind, turn, Stands::Runs));
                    Vec::new()
                }
                // A job ended since that look.
                Some(Stands::Refused) => vec![Command::ReadJob(self.turn)],
                _ => Vec::new(),
            },
            Reply::Folder(..)
            | Reply::Found(..)
            | Reply::Snbak(..)
            | Reply::SnbakUsed(..)
            | Reply::NotChosen => Vec::new(),
        }
    }

    fn began(&mut self, turn: u64, answer: Result<(), String>) -> Vec<Command> {
        let job = self.job.as_mut().filter(|job| job.turn == turn);
        let Some(job) = job.filter(|job| job.stands == Stands::Asked) else {
            return Vec::new();
        };
        let Err(why) = answer else {
            job.stands = Stands::Runs;
            return Vec::new();
        };
        job.stands = Stands::Refused;
        let kind = job.kind;
        self.problem = Some(why);
        let mut commands = vec![Command::ReadJob(self.turn)];
        if matches!(kind, JobKind::AppDataDryRun | JobKind::AppData) {
            return commands;
        }
        if kind == JobKind::Backup {
            // What the folder holds is not from here, but a backup that was to go on still is.
            let began_new = |backup: &Backup| backup.is_new && backup.holds == BackupFolder::Empty;
            if self.backup.as_ref().is_some_and(began_new) {
                self.backup = None;
            }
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
                self.problem = Some(why);
                return Vec::new();
            }
        };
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
            self.replace = false;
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

    /// "Import again" was pressed, and not both imports are done since then.
    pub fn again_runs(&self) -> bool {
        self.again && !(self.files_done && self.digests_done)
    }

    /// The last check found files on the server.
    pub fn files_on_server(&self) -> bool {
        self.plan
            .as_ref()
            .is_some_and(|plan| plan.files_present > 0)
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
        if self.failed(JobKind::AppData).is_some() {
            return Stage::DigestsFailed;
        }
        match self.digests.is_some() {
            true => Stage::DigestReview,
            false => Stage::Digests,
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

// The page.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    Button {
        text: &'static str,
        press: Press,
        is_main: bool,
        /// Why it is off. `None` when it can be pressed.
        off: Option<&'static str>,
    },
    /// A box, `true` with its tick.
    Tick(&'static str, Tick, bool),
    /// The field for the address of the Supernote.
    Address,
    /// Opens a page in the browser.
    Link(&'static str, Link),
}

/// A row of the step.
#[derive(Clone, PartialEq, Eq)]
pub struct Line {
    /// Empty below a row that it belongs to.
    pub title: String,
    pub note: String,
    pub tone: Tone,
    pub controls: Vec<Control>,
}

impl Line {
    fn new(title: &str, note: impl Into<String>) -> Self {
        Self {
            title: title.to_owned(),
            note: note.into(),
            tone: Tone::Plain,
            controls: Vec::new(),
        }
    }

    fn bad(title: &str, note: impl Into<String>) -> Self {
        Self {
            tone: Tone::Bad,
            ..Self::new(title, note)
        }
    }

    /// The note, or the problem instead.
    fn or(title: &str, problem: Option<String>, note: &str) -> Self {
        match problem {
            Some(why) => Self::bad(title, why),
            None => Self::new(title, note),
        }
    }

    fn with(mut self, control: Control) -> Self {
        self.controls.push(control);
        self
    }

    fn main(self, text: &'static str, press: Press) -> Self {
        self.main_unless(None, text, press)
    }

    fn main_unless(self, off: Option<&'static str>, text: &'static str, press: Press) -> Self {
        self.with(Control::Button {
            text,
            press,
            is_main: true,
            off,
        })
    }

    fn button(self, text: &'static str, press: Press) -> Self {
        self.button_unless(None, text, press)
    }

    fn button_unless(self, off: Option<&'static str>, text: &'static str, press: Press) -> Self {
        self.with(Control::Button {
            text,
            press,
            is_main: false,
            off,
        })
    }
}

/// What the step shows.
#[derive(Clone, PartialEq, Eq)]
pub struct View {
    /// What nobody may forget, above the rows.
    pub warnings: Vec<&'static str>,
    pub rows: Vec<Line>,
}

impl View {
    /// Whether `press` can be done now.
    pub fn offers(&self, press: Press) -> bool {
        let controls = self.rows.iter().flat_map(|row| &row.controls);
        controls.into_iter().any(|control| match (control, press) {
            (
                Control::Button {
                    press: own, off, ..
                },
                _,
            ) => *own == press && off.is_none(),
            (Control::Tick(_, own, _), Press::Tick(tick, _)) => *own == tick,
            _ => false,
        })
    }

    /// Every text of the rows.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let rows = self.rows.iter();
        rows.flat_map(|row| [row.title.as_str(), row.note.as_str()])
    }
}

/// For the rows where only the buttons count.
pub(super) struct NoWords;

impl LocalTime for NoWords {
    fn clock(&self, _: u64) -> String {
        String::new()
    }
    fn date(&self, _: u64) -> String {
        String::new()
    }
    fn short_date(&self, _: u64, _: bool) -> String {
        String::new()
    }
    fn long_date(&self, _: u64, _: Clock) -> String {
        String::new()
    }
    fn midnight(&self, _: u64, _: i32) -> u64 {
        0
    }
}

const NEW_BACKUP: &str = "Make a new backup";

impl ImportState {
    /// What is shown while the step is there. `home` is the home folder, which shows as "~".
    pub fn view(&self, local: &dyn LocalTime, home: Option<&Path>) -> View {
        match self.known.mode {
            Mode::NotSet => View {
                warnings: Vec::new(),
                rows: Vec::new(),
            },
            Mode::Remote => View {
                warnings: Vec::new(),
                rows: vec![
                    Line::new("Import", ELSEWHERE)
                        .with(Control::Link("Instructions", Link::OtherMachine)),
                ],
            },
            Mode::Local => self.own_view(local, home),
        }
    }

    fn own_view(&self, local: &dyn LocalTime, home: Option<&Path>) -> View {
        let stage = self.stage();
        let mut warnings = Vec::new();
        if stage != Stage::Done {
            warnings.push(KEEP_OFF);
            if self.again {
                warnings.push(ONLY_IF_LOST);
            }
        }
        if stage == Stage::Address && self.again {
            warnings.push("Turn Auto Sync off on the Supernote before you make the new backup.");
        }
        let mut rows = match stage {
            Stage::Address => self.address_rows(home),
            Stage::BackingUp => vec![self.backing_up()],
            Stage::Paused => {
                let note = "The backup did not finish. Resume continues it in the same folder.";
                let row = Line::new("Backup", note).main("Resume", Press::Resume);
                vec![row.button(NEW_BACKUP, Press::NewBackup)]
            }
            Stage::BackupFailed => self.backup_failed(),
            Stage::TooOld => {
                let why = self.backup_problem().unwrap_or_default();
                let note = format!("{why} Make a new backup into a new folder.");
                vec![Line::bad("Backup", note).main(NEW_BACKUP, Press::NewBackup)]
            }
            Stage::Review => self.review(local),
            Stage::Importing => {
                let note = "Importing the files. The server is stopped meanwhile.";
                vec![self.importing(note)]
            }
            Stage::ImportFailed => vec![self.import_failed()],
            Stage::Digests => self.digest_rows(),
            Stage::DigestReview => self.digest_review(),
            Stage::ImportingDigests => {
                let note = "Importing the digests. The server is stopped meanwhile.";
                vec![self.importing(note)]
            }
            Stage::DigestsFailed => {
                let why = self.last_error().unwrap_or_else(|| "it stopped".to_owned());
                let note = format!("The import of the digests did not finish: {why}");
                let row = Line::bad("Digests", note);
                let row = row.main("Try again with Replace", Press::RetryDigests);
                vec![row.button("Choose another file", Press::AnotherSnbak)]
            }
            Stage::Done => self.done(),
        };
        if let Some(problem) = &self.problem {
            rows.push(Line::bad("Problem", one_line(problem, ERROR)));
        }
        View { warnings, rows }
    }

    fn last_error(&self) -> Option<String> {
        let last = self.last.as_ref().filter(|last| !last.is_ok)?;
        let error = one_line(last.error.as_deref()?, ERROR);
        (!error.is_empty()).then_some(error)
    }

    fn address_rows(&self, home: Option<&Path>) -> Vec<Line> {
        let where_ = "On the Supernote, open Settings, then Browse & Access, and turn it on. Enter \
                      the address it shows.";
        let folder = match &self.folder {
            Some(folder) => short_path(folder, home),
            None => "Choose an empty folder for the backup.".to_owned(),
        };
        let off = match (self.address.trim().is_empty(), &self.folder) {
            (true, _) => Some(NO_BACKUP_URL),
            (false, None) => Some("Choose a folder for the backup first."),
            (false, Some(_)) => None,
        };
        let error = self.failed(JobKind::Backup).and_then(|_| self.last_error());
        let copies = "Notedown copies every file of the Supernote into the folder.";
        let mut rows = vec![
            Line::new("Supernote address", where_).with(Control::Address),
            Line::new("Backup folder", folder).button("Choose...", Press::ChooseFolder),
            Line::or("Backup", error, copies).main_unless(off, "Make a backup", Press::MakeBackup),
        ];
        if self.backup.is_some() {
            let note = "Make the backup into a new, empty folder.";
            rows.push(Line::new("New folder", note).button(NEW_BACKUP, Press::NewBackup));
        }
        rows
    }

    fn backing_up(&self) -> Line {
        let job = self.job.as_ref();
        let progress = job.and_then(|job| job.progress.as_ref());
        let note = match progress.and_then(|progress| Some((progress.files?, progress.bytes))) {
            Some((n, bytes)) => {
                let size = megabytes(bytes.unwrap_or(0));
                format!("{}, {size} so far", files(n))
            }
            None => "Starting the backup.".to_owned(),
        };
        let off = job.is_some_and(|job| job.pauses);
        let off = off.then_some("The backup is stopping.");
        Line::new("Backing up", note).button_unless(off, "Pause", Press::Pause)
    }

    fn backup_failed(&self) -> Vec<Line> {
        let error = self.last_error();
        let error = error.unwrap_or_else(|| "The backup ended with errors.".to_owned());
        let mut rows = vec![Line::bad("Backup", error)];
        let problems = self.last.iter().flat_map(|last| &last.problems);
        rows.extend(problems.map(|one| {
            let message = one_line(&one.message, ERROR);
            Line::bad(&one_line(&one.path, NAME), message)
        }));
        let holds = self.backup.as_ref().map(|backup| &backup.holds);
        let again = match holds {
            Some(BackupFolder::Resumable { .. }) => {
                Line::new("Try again", "Resume fetches the files that failed.")
                    .main("Resume", Press::Resume)
                    .button(NEW_BACKUP, Press::NewBackup)
            }
            _ => Line::new("Try again", "Make a new backup into a new folder.")
                .main(NEW_BACKUP, Press::NewBackup),
        };
        rows.push(again);
        rows
    }

    fn review(&self, local: &dyn LocalTime) -> Vec<Line> {
        if self.job.is_some() {
            return vec![Line::new("Review", "Checking the backup.")];
        }
        let Some(plan) = &self.plan else {
            let error = self
                .failed(JobKind::ImportDryRun)
                .and_then(|_| self.last_error());
            let row = Line::or("Review", error, "Check the backup before the import.");
            let row = row.main("Check the backup", Press::Check);
            return vec![row.button(NEW_BACKUP, Press::NewBackup)];
        };
        let mut rows = self.plan_rows(plan, local);
        if plan.needs_replace && !self.again {
            let note = "Move the files on the server to the recycle bin first.";
            let tick = Control::Tick("Replace", Tick::Files, self.replace);
            rows.push(Line::new("Replace", note).with(tick));
        }
        let unseen = self.unseen_sync();
        let off = unseen.or_else(|| {
            if !plan.errors.is_empty() {
                return Some("The import refuses this backup.");
            }
            let is_missing = plan.needs_replace && !self.replace && !self.again;
            is_missing.then_some("Tick Replace first.")
        });
        let text = match plan.files {
            0 => "My Supernote is empty",
            _ => "Import",
        };
        let row = Line::or("Import", unseen.map(str::to_owned), NO_SYNC_AFTER);
        rows.push(row.main_unless(off, text, Press::Import));
        if !plan.errors.is_empty() {
            let note = "The import refuses this backup. Make a new one into a new folder.";
            rows.push(Line::new("New backup", note).button(NEW_BACKUP, Press::NewBackup));
        }
        rows
    }

    /// With "Import again" the Supernote has synced before, so a backup without a known sync could be from
    /// before the last one.
    fn unseen_sync(&self) -> Option<&'static str> {
        (self.again && self.known.last_sync_ms.is_none()).then_some(SYNC_NOT_SEEN)
    }

    fn plan_rows(&self, plan: &ImportPlan, local: &dyn LocalTime) -> Vec<Line> {
        let made = self.backup.as_ref().and_then(Backup::time).flatten();
        let mut lines = vec![(made_line(made, self.now_ms, local), Tone::Plain)];
        let mut say = |line: String| lines.push((line, Tone::Plain));
        for folder in &plan.folders {
            let name = one_line(&folder.source, NAME);
            let (n, size) = (files(folder.files), megabytes(folder.bytes));
            say(format!("{name}: {n}, {size}"));
        }
        for skipped in &plan.skipped {
            let path = one_line(&skipped.path, NAME);
            let reason = one_line(&skipped.reason, ERROR);
            say(format!("Skipped {path} ({reason})."));
        }
        for error in &plan.errors {
            let error = format!("Error: {}", one_line(error, ERROR));
            lines.push((error, Tone::Bad));
        }
        let mut say = |line: String| lines.push((line, Tone::Plain));
        // The check is one without Replace, but "Import again" replaces what is there in any case.
        if plan.needs_replace || (self.again && plan.files_present > 0) {
            let there = files(plan.files_present);
            say(format!(
                "The server already holds {there}. Replace moves them to the recycle bin first."
            ));
        }
        if plan.files == 0 {
            say("The Supernote is empty.".to_owned());
        }
        titled("Review", lines)
    }

    fn importing(&self, note: &str) -> Line {
        let progress = self.job.as_ref().and_then(|job| job.progress.as_ref());
        let phase = progress.and_then(phase_line);
        Line::new("Importing", phase.unwrap_or_else(|| note.to_owned()))
    }

    fn import_failed(&self) -> Line {
        let unseen = self.unseen_sync();
        let error = self.last_error().unwrap_or_else(|| "it stopped".to_owned());
        let note = match unseen {
            Some(why) => why.to_owned(),
            None => format!("The import did not finish: {error}"),
        };
        let row = Line::bad("Import", note);
        let holds = self.backup.as_ref().map(|backup| &backup.holds);
        let is_there = matches!(holds, Some(BackupFolder::Complete { .. }));
        let row = match &self.plan {
            // Nobody knows what is in it any more.
            None if is_there => row.main("Check the backup", Press::Check),
            _ => {
                let gone = (!is_there).then_some("The backup is not in its folder any more.");
                let has_errors = self
                    .plan
                    .as_ref()
                    .is_some_and(|plan| !plan.errors.is_empty());
                let refused = has_errors.then_some("The import refuses this backup.");
                let off = unseen.or(gone).or(refused);
                row.main_unless(off, "Try again with Replace", Press::RetryImport)
            }
        };
        row.button(NEW_BACKUP, Press::NewBackup)
    }

    fn digest_rows(&self) -> Vec<Line> {
        let file = self.snbak.as_ref().filter(|snbak| snbak.file.is_some());
        let is_old = file.is_some_and(|snbak| is_too_old(snbak.time_ms, self.now_ms));
        let failed = self.failed(JobKind::AppDataDryRun).is_some();
        let why = match is_old && !(self.again && file.is_some_and(|snbak| !snbak.is_new)) {
            true => Some(OLD_SNBAK.to_owned()),
            false => self.last_error().filter(|_| failed),
        };
        let note = "Make the Supernote's own backup (Settings, then Backup) and copy the .snbak file \
                    to this Mac.";
        let off = self
            .saves_snbak
            .then_some("Notedown reads the .snbak file.");
        let row = Line::or("Digests", why, note)
            .main_unless(off, "Choose the .snbak file...", Press::ChooseSnbak)
            .button_unless(off, "My Supernote has no digests", Press::NoDigests);
        let mut rows = vec![row];
        // A tick that counts can always be seen.
        if !self.again && (failed || self.replace_digests) {
            let tick = Control::Tick("Replace the digests", Tick::Digests, self.replace_digests);
            let note = "Clear the digests on the server first.";
            rows.push(Line::new("Replace", note).with(tick));
        }
        rows
    }

    fn digest_review(&self) -> Vec<Line> {
        let checked = self.digests.as_ref().filter(|_| self.job.is_none());
        let Some(checked) = checked else {
            return vec![Line::new("Digests", "Checking the .snbak file.")];
        };
        let lines = digest_lines(&checked.result).into_iter();
        let mut rows = titled("Digests", lines.map(|line| (line, Tone::Plain)).collect());
        rows.push(
            Line::new("Import", NO_SYNC_AFTER)
                .main("Import the digests", Press::ImportDigests)
                .button("Choose another file", Press::AnotherSnbak),
        );
        rows
    }

    fn done(&self) -> Vec<Line> {
        let all = "The files and the digests of the Supernote are on the server.";
        let mut rows = vec![Line {
            tone: Tone::Fine,
            ..Line::new("Import", all)
        }];
        let is_there = self.known.account.is_some_and(|account| {
            account.imported == Some(true) && account.app_data_imported == Some(true)
        });
        // Without a sync nothing can be lost, and nobody could tell whether a backup is new enough.
        if is_there && self.known.last_sync_ms.is_some() {
            let row = Line::new("Import again", ONLY_IF_LOST);
            rows.push(row.button("Import again", Press::Again));
        }
        rows
    }
}

/// Rows that belong together: only the first has the title.
fn titled(title: &str, lines: Vec<(String, Tone)>) -> Vec<Line> {
    let rows = lines.into_iter().enumerate();
    rows.map(|(i, (note, tone))| Line {
        tone,
        ..Line::new(if i == 0 { title } else { "" }, note)
    })
    .collect()
}

fn files(n: u64) -> String {
    count(n, "file", "files")
}

fn megabytes(bytes: u64) -> String {
    let tenths = bytes.saturating_add(50_000) / 100_000;
    format!("{}.{}\u{a0}MB", grouped(tenths / 10), tenths % 10)
}

/// When the backup was made, by the days of the calendar.
fn made_line(made_ms: Option<u64>, now_ms: u64, local: &dyn LocalTime) -> String {
    let Some(made_ms) = made_ms else {
        return "The time of the backup is not known.".to_owned();
    };
    let begins = |days| local.midnight(now_ms, days);
    let day = if (begins(0)..begins(1)).contains(&made_ms) {
        "today".to_owned()
    } else if (begins(-1)..begins(0)).contains(&made_ms) {
        "yesterday".to_owned()
    } else {
        format!("on {}", local.short_date(made_ms, true))
    };
    format!("Backup made {day} at {}.", local.clock(made_ms))
}

/// What an import does now. `None` for a line of a newer version.
fn phase_line(progress: &JobProgress) -> Option<String> {
    let done = grouped(progress.done.unwrap_or(0));
    Some(match progress.phase.as_deref()? {
        "recycling" => {
            let moved = files(progress.files.unwrap_or(0));
            format!("Moving {moved} to the recycle bin.")
        }
        "importing" => format!("Imported {done} of {}.", files(progress.total.unwrap_or(0))),
        "verifying" => "Checking every file against the backup.".to_owned(),
        RESTARTING => "Starting the server again.".to_owned(),
        _ => return None,
    })
}

fn digest_lines(result: &AppDataResult) -> Vec<String> {
    let (digests, groups, marks) = (result.digests, result.groups, result.marks);
    let mut lines = vec![match (digests, groups, marks) {
        (0, 0, 0) => "No digests.".to_owned(),
        _ => format!(
            "{}, {} and {}.",
            count(digests, "digest", "digests"),
            count(groups, "group", "groups"),
            count(marks, "handwritten comment", "handwritten comments"),
        ),
    }];
    let mut say = |n: u64, one: &str, many: &str, rest: &str| {
        if n > 0 {
            lines.push(format!("{}{rest}", count(n, one, many)));
        }
    };
    let left = result.left_to_device as u64;
    say(left, "record stays", "records stay", " on the Supernote.");
    let alone = result.without_group as u64;
    let no_group = " no group: its group is not imported.";
    say(alone, "digest keeps", "digests keep", no_group);
    let skipped = result.skipped as u64;
    let nameless = " skipped: no imported digest names them.";
    say(skipped, "entry is", "entries are", nameless);
    if result.replaced > 0 {
        let cleared = count(result.replaced, "digest record", "digest records");
        lines.push(format!("Replace clears {cleared} on the server first."));
    }
    lines
}
