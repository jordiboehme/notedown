//! Step 5 of the setup against a small core in random orders: starts, failures, pauses, quits, a page that
//! opens again, syncs, another account, folder or mode also while a job runs, folders that somebody
//! exchanges, words of a job that come late or get lost, and a clock that goes on. Some things may never
//! happen, because they would cost somebody notes, and in the end everything can be imported.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use notedown_app_core::import_job::{
    BACKUP_CHANGED, BACKUP_TOO_OLD, BackupFolder, Checked, IMPORT_HERE_ONLY, JobEvent, JobKind,
    JobProgress, JobResult, SNBAK_CHANGED,
};
use notedown_app_core::status::{ImportState as Imported, Status};
use notedown_app_model::settings::checklist::Seen;
use notedown_app_model::settings::import_flow::{
    Command, Control, ImportState, Input, Known, Press, Reply, Run, Stage, Tick, next,
};
use serde_json::json;

use super::import_flow::{complete, done, resumable};
use super::*;
use crate::common::{DAY, HOUR, MINUTE, Random, Utc, status};

const FOLDERS: [&str; 5] = ["/b/1", "/b/2", "/b/3", "/b/4", "/b/5"];
const OTHER: &str = "/Users/mia/other-data";
const FILES: [&str; 2] = ["/s/a.snbak", "/s/b.snbak"];

#[derive(Clone, Default)]
struct Account {
    files: u64,
    imported: bool,
    digests: bool,
    last_sync_ms: Option<u64>,
}

#[derive(Clone)]
struct Folder {
    holds: BackupFolder,
    made_ms: u64,
    /// Another one with each change, also with one from outside.
    version: u64,
    /// How many files are in it. The import refuses a backup with -1.
    files: i32,
}

/// What a check of the backup saw.
#[derive(Clone, PartialEq, Debug)]
struct Saw {
    account: usize,
    folder: PathBuf,
    version: u64,
    made_ms: u64,
    files_present: u64,
    has_errors: bool,
}

struct Job {
    run: Run,
    account: usize,
    /// The number of the place that it began for.
    place: u32,
    saw: Option<Saw>,
    checked: Option<Arc<Checked>>,
}

/// What a job said, and what only the test knows about it.
struct Event {
    event: JobEvent,
    saw: Option<Saw>,
    place: u32,
}

struct World {
    random: Random,
    now_ms: u64,
    config: AppConfig,
    /// Two accounts in each of two folders.
    accounts: [Account; 4],
    /// Goes on with each change of the place or the account.
    place: u32,
    server_is_on: bool,
    folders: BTreeMap<PathBuf, Folder>,
    versions: u64,
    files: BTreeMap<PathBuf, u64>,
    job: Option<Job>,

    state: ImportState,
    /// Commands on their way, then their answers. Both can overtake each other.
    asked: Vec<Command>,
    replies: Vec<Reply>,
    /// The events of the jobs stay in their order.
    events: VecDeque<Event>,

    // What the step was told, seen from outside.
    /// The files are on the server, since "Import again" was pressed.
    has_files: bool,
    /// An import of them failed, so nobody knows how many are there.
    has_failed: bool,
    saw: Option<Saw>,
    newest_sync_ms: Option<u64>,
    ticked: bool,
    digest_tick: bool,
    /// The digests were checked with Replace.
    checked_digests: Option<bool>,
    /// The time of the chosen file.
    snbak_ms: Option<u64>,

    /// Little comes from outside.
    is_calm: bool,
    /// Nothing fails any more.
    is_lucky: bool,
    /// An import began since "Import again" was pressed.
    is_touched: bool,
    counts: BTreeMap<&'static str, u32>,
}

impl World {
    fn new(seed: u64) -> Self {
        let mut config = local();
        config.setup.backup_url = None;
        let mut world = Self {
            random: Random(seed * 7_919 + 1),
            now_ms: NOW,
            config,
            accounts: Default::default(),
            place: 0,
            server_is_on: true,
            folders: BTreeMap::new(),
            versions: 0,
            files: FILES.map(|file| (file.into(), NOW)).into(),
            job: None,
            state: ImportState::default(),
            asked: Vec::new(),
            replies: Vec::new(),
            events: VecDeque::new(),
            has_files: false,
            has_failed: false,
            saw: None,
            newest_sync_ms: None,
            ticked: false,
            digest_tick: false,
            checked_digests: None,
            snbak_ms: None,
            is_calm: seed % 8 < 4,
            is_lucky: false,
            is_touched: false,
            counts: BTreeMap::new(),
        };
        // Some begin with files on the server, and some with everything imported and one sync.
        for account in &mut world.accounts {
            match seed % 4 {
                0 | 1 => account.files = 3,
                2 => {
                    *account = Account {
                        files: 5,
                        imported: true,
                        digests: true,
                        last_sync_ms: Some(NOW - DAY),
                    }
                }
                _ => {}
            }
        }
        world.know();
        world.put(Input::Opened);
        world
    }

    /// Only what happened in the random part.
    fn count(&mut self, what: &'static str) {
        if self.is_lucky {
            return;
        }
        *self.counts.entry(what).or_default() += 1;
    }

    fn one_in(&mut self, n: usize) -> bool {
        !self.is_lucky && self.random.below(n) == 0
    }

    fn who(&self) -> usize {
        let is_other = |yes| usize::from(yes);
        is_other(self.config.account.as_deref() == Some("ben"))
            + 2 * is_other(self.config.data_dir == Path::new(OTHER))
    }

    fn account(&mut self) -> &mut Account {
        let who = self.who();
        &mut self.accounts[who]
    }

    fn status(&self) -> Status {
        let account = &self.accounts[self.who()];
        let mut status = status();
        status.device.last_sync_ms = account.last_sync_ms.filter(|_| self.server_is_on);
        status.account = self.server_is_on.then_some(Imported {
            imported: Some(account.imported),
            app_data_imported: Some(account.digests),
        });
        status
    }

    fn know(&mut self) {
        let status = self.status();
        self.newest_sync_ms = self.newest_sync_ms.max(status.device.last_sync_ms);
        let is_imported = status.account.is_some_and(|one| one.imported == Some(true));
        self.has_files |= is_imported && !self.state.again_runs();
        let known = Known::new(&self.config, &Seen::new(&status));
        self.put(Input::Know(known));
    }

    fn put(&mut self, input: Input) {
        let press = match &input {
            Input::Press(press) => Some(*press),
            _ => None,
        };
        let (before, _) = next(&self.state, Input::Clock(self.now_ms));
        let offers = press.is_some_and(|press| before.view(&Utc, None).offers(press));
        let (state, commands) = next(&before, input);
        assert!(offers || press.is_none() || (commands.is_empty() && state == before));
        if offers {
            match press {
                Some(Press::Tick(Tick::Files, on)) => self.ticked = on,
                Some(Press::Tick(Tick::Digests, on)) => self.digest_tick = on,
                Some(Press::AnotherSnbak) => self.digest_tick = false,
                Some(Press::Again) => (self.has_files, self.has_failed) = (false, false),
                _ => {}
            }
        }
        for command in &commands {
            if let Command::Run(_, run) = command {
                self.may_run(&before, press, run);
                assert!(!self.has_a_job(), "two jobs at once");
            }
        }
        self.state = state;
        self.asked.extend(commands);
        self.has_a_way_on();
        self.is_at_the_right_stage();
    }

    /// A job runs, was asked for or ended without a word to the step yet.
    fn has_a_job(&self) -> bool {
        let is_run = |command: &Command| matches!(command, Command::Run(..));
        let is_end = |one: &Event| !matches!(one.event, JobEvent::Progress(_));
        self.job.is_some() || self.asked.iter().any(is_run) || self.events.iter().any(is_end)
    }

    /// What must never happen.
    fn may_run(&mut self, before: &ImportState, press: Option<Press>, run: &Run) {
        let again = before.again_runs();
        let account = self.accounts[self.who()].clone();
        match run {
            Run::Backup { .. } | Run::Check => self.ticked = false,
            Run::Resume => self.ticked = false,
            Run::Import { replace, .. } => {
                let saw = self.saw.clone().expect("an import without a check");
                assert_eq!(saw.account, self.who(), "a check for another account");
                assert_eq!(Some(&saw.folder), self.config.setup.backup_dir.as_ref());
                assert!(!saw.has_errors, "the import would refuse it");
                assert!(*replace || !self.has_failed, "half of the files are there");
                assert!(self.now_ms.saturating_sub(saw.made_ms) <= DAY, "too old");
                assert!(self.newest_sync_ms.is_none_or(|sync| saw.made_ms > sync));
                let wants = again || self.ticked || press == Some(Press::RetryImport);
                assert!(wants || !replace, "nobody ticked Replace");
                assert!(*replace || saw.files_present == 0);
                if again && self.server_is_on {
                    assert!(account.last_sync_ms.is_some());
                }
                self.count(match (again, press) {
                    (true, _) => "again",
                    (_, Some(Press::RetryImport)) => "retry",
                    _ if *replace => "replace",
                    _ => "import",
                });
            }
            Run::CheckDigests { replace, .. } => {
                assert_eq!(*replace, again || self.digest_tick, "nobody ticked Replace");
                self.checked_digests = Some(*replace);
            }
            Run::ImportDigests { replace, .. } => {
                let checked = self.checked_digests.expect("digests without a check");
                let wants = checked || press == Some(Press::RetryDigests);
                assert_eq!(*replace, wants, "nobody ticked Replace");
                let chosen = self.snbak_ms.expect("digests without a file");
                assert!(self.now_ms.saturating_sub(chosen) <= DAY, "too old");
                self.count("digests");
            }
        }
    }

    /// Files that are imported are never offered again, but with "Import again".
    fn is_at_the_right_stage(&self) {
        if self.has_files && self.state.job().is_none() && self.config.mode == Mode::Local {
            let stage = self.state.stage();
            let is_after = matches!(
                stage,
                Stage::Digests | Stage::DigestReview | Stage::DigestsFailed | Stage::Done
            );
            assert!(is_after, "{stage:?} after the files are imported");
        }
    }

    fn has_a_way_on(&self) {
        if self.config.mode != Mode::Local {
            return;
        }
        let view = self.state.view(&Utc, None);
        let is_on = |control: &Control| match control {
            Control::Button { press, off, .. } => {
                !matches!(press, Press::ChooseFolder | Press::Leave) && off.is_none()
            }
            Control::Tick(..) => true,
            _ => false,
        };
        let is_on = view.rows.iter().flat_map(|row| &row.controls).any(is_on);
        let waits =
            self.state.job().is_some() || !self.asked.is_empty() || !self.replies.is_empty();
        let types = matches!(self.state.stage(), Stage::Address);
        let stage = self.state.stage();
        let notes: Vec<_> = view.texts().collect();
        // "Import again" waits for the last sync, and only while the server is off.
        let waits = waits
            || !self.server_is_on
                && notes
                    .iter()
                    .any(|note| note.ends_with("Wait until the server answers."));
        assert!(
            is_on || waits || types || stage == Stage::Done,
            "{stage:?}: {notes:?}"
        );
    }

    // The core.

    fn version(&mut self) -> u64 {
        self.versions += 1;
        self.versions
    }

    /// What an import has to be about, as the core would say it now.
    fn looks_at(&self, run: &Run) -> Option<Checked> {
        let setup = &self.config.setup;
        let source = match run {
            Run::Check | Run::Import { .. } => {
                let folder = setup.backup_dir.as_ref()?;
                let version = self.folders.get(folder)?.version;
                Some(format!("{}#{version}", folder.display()))
            }
            Run::CheckDigests { empty: true, .. } | Run::ImportDigests { empty: true, .. } => None,
            Run::CheckDigests { .. } | Run::ImportDigests { .. } => {
                let file = setup.snbak.as_ref()?;
                Some(format!("{}#{}", file.display(), self.files[file]))
            }
            Run::Backup { .. } | Run::Resume => return None,
        };
        let source = source.map(PathBuf::from);
        Some(Checked::snbak(&self.config, source.as_deref()))
    }

    /// The last look of the core, while it holds the server.
    fn refuses(&self, run: &Run) -> Result<(), String> {
        let now = self.looks_at(run);
        let is_same = |checked: &Arc<Checked>| now.as_ref() == Some(&**checked);
        match run {
            Run::Import { checked, .. } if !is_same(checked) => Err(BACKUP_CHANGED.to_owned()),
            Run::Import { .. } => {
                let folder = &self.folders[self.config.setup.backup_dir.as_ref().unwrap()];
                let sync = self.accounts[self.who()].last_sync_ms;
                let is_old = self.now_ms.saturating_sub(folder.made_ms) > DAY
                    || sync.is_some_and(|sync| folder.made_ms <= sync);
                match is_old {
                    true => Err(BACKUP_TOO_OLD.to_owned()),
                    false => Ok(()),
                }
            }
            Run::ImportDigests { checked, .. } if !is_same(checked) => {
                Err(SNBAK_CHANGED.to_owned())
            }
            _ => Ok(()),
        }
    }

    fn start(&mut self, run: &Run) -> Result<(), String> {
        if let Run::Backup { address, folder } = run {
            self.config.setup.backup_url = Some(address.clone());
            self.config.setup.backup_dir = Some(folder.clone());
        }
        if self.job.is_some() || self.one_in(12) {
            return Err("Another step is running.".to_owned());
        }
        if self.config.mode != Mode::Local && run.kind() != JobKind::Backup {
            return Err(IMPORT_HERE_ONLY.to_owned());
        }
        let refused = self.refuses(run);
        if let Err(why) = &refused
            && [BACKUP_CHANGED, SNBAK_CHANGED].contains(&why.as_str())
        {
            self.count("changed");
        }
        refused?;
        let folder = self.config.setup.backup_dir.clone();
        let found = folder
            .as_ref()
            .and_then(|folder| self.folders.get(folder))
            .cloned();
        match (run, &found) {
            (Run::Backup { folder, .. }, None) => {
                let new = Folder {
                    holds: resumable(self.now_ms),
                    made_ms: self.now_ms,
                    version: self.version(),
                    files: [5, 5, 5, 0, -1][self.random.below(if self.is_lucky { 1 } else { 5 })],
                };
                self.folders.insert(folder.clone(), new);
            }
            (Run::Backup { .. }, Some(_)) => return Err("Choose an empty folder.".to_owned()),
            (Run::Resume, Some(folder))
                if matches!(folder.holds, BackupFolder::Resumable { .. }) => {}
            (Run::Resume, _) => return Err("Choose an empty folder.".to_owned()),
            (Run::Check, None) => return Err("Choose the backup folder first.".to_owned()),
            _ => {}
        }
        if matches!(run.kind(), JobKind::Import | JobKind::AppData) {
            self.server_is_on = false;
        }
        if run.kind() == JobKind::Import {
            self.is_touched = true;
            // Whatever happened since: it is the backup that somebody saw.
            let seen = self.saw.as_ref().expect("nobody saw a check");
            assert_eq!(
                Some(seen.version),
                found.as_ref().map(|found| found.version)
            );
        }
        let who = self.who();
        let saw = found.map(|found| Saw {
            account: who,
            folder: folder.unwrap(),
            version: found.version,
            made_ms: found.made_ms,
            files_present: self.accounts[who].files,
            has_errors: found.files < 0,
        });
        self.job = Some(Job {
            run: run.clone(),
            account: who,
            place: self.place,
            saw,
            checked: self.looks_at(run).map(Arc::new),
        });
        Ok(())
    }

    fn work(&mut self) {
        let Some(job) = &self.job else { return };
        let kind = job.run.kind();
        if self.random.below(3) == 0 {
            let progress = JobProgress {
                kind,
                files: Some(1),
                bytes: Some(1),
                done: None,
                total: None,
                phase: None,
            };
            self.says(JobEvent::Progress(progress), None, 0);
            return;
        }
        let job = self.job.take().unwrap();
        self.server_is_on = true;
        let fails = self.one_in(4);
        let folder = self.config.setup.backup_dir.clone();
        let mut saw = None;
        let mut has_errors = false;
        let mut result = json!({});
        match &job.run {
            Run::Backup { .. } | Run::Resume => {
                let version = self.version();
                let stale = self.one_in(9);
                if let Some(folder) = folder.and_then(|folder| self.folders.get_mut(&folder)) {
                    folder.version = version;
                    if !fails {
                        folder.holds = complete(folder.made_ms);
                    }
                }
                result = json!({"errors": [], "stale": if stale { vec!["a"] } else { vec![] }});
            }
            Run::Check => {
                let present = self.accounts[job.account].files;
                let found = folder.and_then(|folder| self.folders.get(&folder));
                let files = found.map_or(5, |found| found.files);
                let errors = if files < 0 {
                    vec!["Note/a: a dot name"]
                } else {
                    vec![]
                };
                has_errors = files < 0;
                result = json!({
                    "folders": [], "skipped": [], "errors": errors, "filesPresent": present,
                    "files": files.max(0), "needsReplace": present > 0,
                });
                saw = job.saw.filter(|_| !fails);
            }
            Run::Import { allow_empty, .. } => {
                let account = &mut self.accounts[job.account];
                account.files = match (fails, allow_empty) {
                    (true, _) => 2,
                    (_, true) => 0,
                    _ => 5,
                };
                account.imported |= !fails;
            }
            Run::CheckDigests { .. } | Run::ImportDigests { .. } => {
                result = json!({
                    "dryRun": true, "digests": 1, "groups": 0, "marks": 0, "leftToDevice": [],
                    "withoutGroup": [], "skipped": [], "replaced": 0,
                });
                if kind == JobKind::AppData && !fails {
                    self.accounts[job.account].digests = true;
                    self.config.setup.backup_dir = None;
                    self.config.setup.snbak = None;
                }
            }
        }
        // A check of the digests can end with an error and still have its numbers.
        let is_check = kind == JobKind::AppDataDryRun;
        let is_bad = has_errors || (is_check && self.one_in(6));
        let error = is_bad.then_some("it ended with exit code 1");
        let mut event = match fails {
            true => JobEvent::Failed {
                kind,
                text: "no".to_owned(),
            },
            false => done(kind, !is_bad, result, error),
        };
        if let JobEvent::Done(JobResult { checked, .. }) = &mut event {
            *checked = job.checked;
        }
        if self.one_in(25) {
            self.count("lost");
        } else {
            self.says(event, saw, job.place);
        }
        // The reader of its output was slow.
        if self.one_in(4) {
            let progress = JobProgress {
                kind,
                files: Some(1),
                bytes: None,
                done: None,
                total: None,
                phase: None,
            };
            self.says(JobEvent::Progress(progress), None, 0);
            self.count("late");
        }
    }

    fn says(&mut self, event: JobEvent, saw: Option<Saw>, place: u32) {
        self.events.push_back(Event { event, saw, place });
    }

    fn execute(&mut self) {
        if self.asked.is_empty() {
            return;
        }
        let command = self.asked.remove(self.random.below(self.asked.len()));
        let is_lost = self.one_in(40);
        let saved = |world: &Self| world.config.setup.backup_dir.clone();
        let reply = match &command {
            // A call that is lost before it did something.
            _ if is_lost => command_lost(&command),
            Command::Run(turn, run) => Reply::Began(*turn, self.start(run)),
            Command::Pause => {
                let is_backup = |job: &Job| job.run.kind() == JobKind::Backup;
                if self.job.as_ref().is_some_and(is_backup) {
                    self.job = None;
                    let kind = JobKind::Backup;
                    self.says(JobEvent::Paused { kind }, None, 0);
                }
                Reply::Paused(Ok(()))
            }
            Command::ReadFolder(number) => {
                let found = saved(self).map(|folder| {
                    let holds = self.folders.get(&folder).map(|found| found.holds.clone());
                    (folder, holds.unwrap_or(BackupFolder::Missing))
                });
                Reply::Folder(*number, Ok(found))
            }
            Command::FindFolder(number) => {
                let free = FOLDERS.map(PathBuf::from);
                let free = free.into_iter().find(|one| !self.folders.contains_key(one));
                Reply::Found(*number, free)
            }
            Command::ReadSnbak(number) => {
                let file = self.config.setup.snbak.clone();
                Reply::Snbak(*number, file.map(|file| (file.clone(), self.files[&file])))
            }
            Command::UseSnbak(number, file) => {
                self.config.setup.snbak = Some(file.clone());
                Reply::SnbakUsed(*number, Ok((file.clone(), self.files[file])))
            }
            Command::ReadJob(turn) => {
                // "No job" is said only after the end of the last one was told.
                while !self.events.is_empty() {
                    self.deliver_event();
                }
                Reply::Job(*turn, self.job.as_ref().map(|job| job.run.kind()))
            }
            Command::ChooseFolder(_) => {
                let folder = FOLDERS[self.random.below(FOLDERS.len())];
                self.put(Input::FolderChosen(folder.into()));
                return;
            }
            Command::ChooseSnbak => {
                let file = PathBuf::from(FILES[self.random.below(FILES.len())]);
                if self.is_lucky || self.random.below(2) == 0 {
                    self.files.insert(file.clone(), self.now_ms);
                }
                self.put(Input::SnbakChosen(file));
                return;
            }
        };
        self.replies.push(reply);
    }

    fn deliver_reply(&mut self) {
        if self.replies.is_empty() {
            return;
        }
        self.know();
        let reply = self.replies.remove(self.random.below(self.replies.len()));
        if let Reply::SnbakUsed(_, Ok((_, ms))) = &reply {
            self.snbak_ms = Some(*ms);
        }
        self.put(Input::Reply(reply));
    }

    fn deliver_event(&mut self) {
        let Some(Event { event, saw, place }) = self.events.pop_front() else {
            return;
        };
        self.know();
        // What the last place or account did says nothing of this one.
        if place == self.place {
            let import = match &event {
                JobEvent::Done(JobResult { kind, ok, .. }) => Some((*kind, *ok)),
                JobEvent::Failed { kind, .. } => Some((*kind, false)),
                _ => None,
            };
            match import {
                Some((JobKind::Import, true)) => self.has_files = true,
                Some((JobKind::Import, false)) => self.has_failed = true,
                _ => {}
            }
            if saw.is_some() {
                self.saw = saw;
                self.has_failed = false;
            }
        }
        self.put(Input::Job(event));
    }

    fn quit(&mut self) {
        self.count("quit");
        self.job = None;
        self.server_is_on = true;
        self.asked.clear();
        self.replies.clear();
        self.events.clear();
        self.state = ImportState::default();
        self.forget();
        self.know();
        self.put(Input::Opened);
    }

    /// The step begins anew.
    fn forget(&mut self) {
        self.has_files = false;
        self.has_failed = false;
        self.saw = None;
        self.newest_sync_ms = None;
        self.ticked = false;
        self.digest_tick = false;
        self.checked_digests = None;
    }

    /// Somebody puts another backup in its place.
    fn exchange(&mut self, folder: PathBuf) {
        let new = Folder {
            holds: complete(self.now_ms),
            made_ms: self.now_ms,
            version: self.version(),
            files: 5,
        };
        self.folders.insert(folder, new);
    }

    /// The same between the press and the start, where the step cannot see it.
    fn exchange_before_the_start(&mut self) {
        let backup = self.config.setup.backup_dir.clone();
        let is_import = |command: &Command| match command {
            Command::Run(_, run) => matches!(run.kind(), JobKind::Import | JobKind::AppData),
            _ => false,
        };
        if !self.asked.iter().any(is_import) || !self.one_in(20) {
            return;
        }
        if let Some(folder) = backup {
            self.exchange(folder);
        }
        if let Some(file) = self.config.setup.snbak.clone() {
            *self.files.get_mut(&file).unwrap() += 1;
        }
    }

    fn step(&mut self) {
        self.exchange_before_the_start();
        let what = self.random.below(60);
        // Half of the worlds are calm, so that they get far.
        if self.is_calm && what > 50 && self.random.below(30) > 0 {
            return self.press_any();
        }
        match what {
            0..12 => self.execute(),
            12..24 => self.deliver_reply(),
            24..32 => self.deliver_event(),
            32..38 => self.work(),
            38..50 => self.press_any(),
            50 => self.put(Input::Address("http://192.168.1.50:8089".to_owned())),
            51 | 52 => {
                let steps = [MINUTE, HOUR, 9 * HOUR];
                self.now_ms += steps[self.random.below(3)];
            }
            53 if self.server_is_on => {
                let now_ms = self.now_ms;
                self.account().last_sync_ms = Some(now_ms);
                self.count("sync");
                self.know();
            }
            54 if self.job.is_none() => {
                self.server_is_on = !self.server_is_on;
                self.know();
            }
            55 => self.put(Input::Opened),
            56 => self.put(Input::Closed),
            57 if self.random.below(6) == 0 => self.quit(),
            58 if self.random.below(4) == 0 => {
                let folder = PathBuf::from(FOLDERS[self.random.below(FOLDERS.len())]);
                match self.random.below(2) {
                    0 => drop(self.folders.remove(&folder)),
                    _ => self.exchange(folder),
                }
            }
            59 if self.random.below(6) == 0 => self.change_place(),
            _ => {
                self.know();
                self.put(Input::Tick(self.now_ms));
            }
        }
    }

    /// Another account, folder of the notes or mode, also while a job runs or one is asked for. Only an
    /// import holds the server.
    fn change_place(&mut self) {
        let kind = self.job.as_ref().map(|job| job.run.kind());
        if matches!(kind, Some(JobKind::Import | JobKind::AppData)) {
            return;
        }
        self.count(if kind.is_some() { "moved" } else { "account" });
        match self.random.below(4) {
            0 | 1 => {
                let is_ben = self.config.account.as_deref() == Some("ben");
                let other = if is_ben { "mia" } else { "ben" };
                self.config.account = Some(other.to_owned());
            }
            2 => {
                let is_other = self.config.data_dir == Path::new(OTHER);
                self.config.data_dir = match is_other {
                    true => local().data_dir,
                    false => OTHER.into(),
                };
            }
            _ => {
                self.config.mode = match self.config.mode {
                    Mode::Local => Mode::Remote,
                    _ => Mode::Local,
                };
            }
        }
        self.place += 1;
        self.forget();
        self.know();
    }

    fn press_any(&mut self) {
        if self.state.address().is_empty() {
            self.put(Input::Address("http://192.168.1.50:8089".to_owned()));
        }
        let presses = [
            Press::ChooseFolder,
            Press::MakeBackup,
            Press::NewBackup,
            Press::Pause,
            Press::Resume,
            Press::Check,
            Press::Import,
            Press::Import,
            Press::RetryImport,
            Press::ChooseSnbak,
            Press::NoDigests,
            Press::ImportDigests,
            Press::RetryDigests,
            Press::AnotherSnbak,
            Press::Again,
            Press::Leave,
            Press::Tick(Tick::Files, true),
            Press::Tick(Tick::Files, false),
            Press::Tick(Tick::Digests, true),
            Press::Tick(Tick::Digests, false),
        ];
        // Mostly what the page offers, but now and then something that it does not.
        let view = self.state.view(&Utc, None);
        let leaves = self.one_in(12);
        let offered: Vec<_> = presses
            .iter()
            .filter(|press| leaves || **press != Press::Leave)
            .filter(|press| view.offers(**press))
            .collect();
        let press = match offered.is_empty() || self.one_in(4) {
            true => presses[self.random.below(presses.len())],
            false => *offered[self.random.below(offered.len())],
        };
        self.press(press);
    }

    fn press(&mut self, press: Press) {
        let (state, _) = next(&self.state, Input::Clock(self.now_ms));
        if press == Press::NoDigests && state.view(&Utc, None).offers(press) {
            self.snbak_ms = Some(self.now_ms);
        }
        let was_again = self.state.again_runs();
        self.put(Input::Press(press));
        match (press, was_again, self.state.again_runs()) {
            (Press::Again, false, true) => self.is_touched = false,
            (Press::Leave, true, false) => {
                assert!(!self.is_touched, "the server can be half empty");
                self.count("left");
            }
            _ => {}
        }
    }

    /// Everything that is on its way comes, and no job runs any more.
    fn rest(&mut self) {
        for _ in 0..1_000 {
            let is_quiet = self.asked.is_empty() && self.replies.is_empty();
            if is_quiet && self.events.is_empty() && self.job.is_none() {
                break;
            }
            self.execute();
            self.deliver_reply();
            self.work();
            self.deliver_event();
        }
        self.know();
        // The end of a job can have been lost.
        if self.state.job().is_some() {
            self.put(Input::Opened);
            self.answer_all();
        }
        assert_eq!(self.state.job(), None, "a job that shows for ever");
    }

    fn answer_all(&mut self) {
        while !self.asked.is_empty() || !self.replies.is_empty() {
            self.execute();
            self.deliver_reply();
        }
    }

    /// Whatever happened: from here somebody gets to the end with the buttons of the page.
    fn finish(&mut self) {
        self.is_lucky = true;
        self.server_is_on = true;
        if self.config.mode != Mode::Local {
            self.config.mode = Mode::Local;
            self.place += 1;
            self.forget();
        }
        self.rest();
        self.now_ms += MINUTE;
        for _ in 0..40 {
            self.know();
            let (state, _) = next(&self.state, Input::Clock(self.now_ms));
            let view = state.view(&Utc, Some(Path::new("/")));
            let press = match state.stage() {
                Stage::Done => return,
                Stage::Address => {
                    self.put(Input::Address("http://192.168.1.50:8089".to_owned()));
                    let view = self.state.view(&Utc, None);
                    let is_taken = view.offers(Press::NewBackup);
                    match is_taken {
                        true => {
                            self.folders.clear();
                            self.put(Input::Press(Press::NewBackup));
                            self.rest();
                        }
                        false if !view.offers(Press::MakeBackup) => {
                            self.put(Input::FolderChosen("/b/new".into()));
                        }
                        false => {}
                    }
                    self.put(Input::Address("http://192.168.1.50:8089".to_owned()));
                    self.now_ms += MINUTE;
                    Press::MakeBackup
                }
                Stage::Paused => Press::Resume,
                Stage::BackupFailed | Stage::TooOld => Press::NewBackup,
                Stage::Review if view.offers(Press::Check) => Press::Check,
                // The import would refuse this one.
                Stage::Review if self.saw.as_ref().is_some_and(|saw| saw.has_errors) => {
                    Press::NewBackup
                }
                Stage::Review => {
                    self.press(Press::Tick(Tick::Files, true));
                    Press::Import
                }
                Stage::ImportFailed if view.offers(Press::RetryImport) => Press::RetryImport,
                Stage::ImportFailed => Press::NewBackup,
                Stage::Digests => Press::NoDigests,
                Stage::DigestReview => Press::ImportDigests,
                Stage::DigestsFailed => Press::RetryDigests,
                stage => panic!("{stage:?} without a job"),
            };
            let had = self.state.stage();
            self.press(press);
            self.rest();
            // A backup that is gone or was refused is no dead end.
            if self.state.stage() == had && had == Stage::Paused {
                self.press(Press::NewBackup);
                self.rest();
            }
        }
        panic!("no way to the end from {:?}", self.state.stage());
    }
}

fn command_lost(command: &Command) -> Reply {
    match Ask::Import(command.clone()).lost() {
        Answer::Import(reply) => reply,
        _ => panic!(),
    }
}

#[test]
fn nothing_that_costs_notes_happens_in_any_order() {
    let mut all = BTreeMap::new();
    for seed in 0..1_500 {
        let mut world = World::new(seed);
        for _ in 0..if world.is_calm { 700 } else { 200 } {
            world.step();
        }
        world.finish();
        for (what, count) in world.counts {
            *all.entry(what).or_insert(0) += count;
        }
    }
    // It got far enough to say something.
    for what in [
        "import", "replace", "retry", "again", "digests", "sync", "quit", "account", "left",
        "moved", "changed", "lost", "late",
    ] {
        assert!(all.get(what).is_some_and(|n| *n >= 20), "{all:?}");
    }
}
