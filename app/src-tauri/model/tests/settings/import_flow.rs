//! Step 5 of the setup: its stages, what they show and what each press does.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use notedown_app_core::import_job::{
    BACKUP_CHANGED, BackupFolder, Checked, JobEvent, JobKind, JobProgress, JobResult,
    SNBAK_CHANGED, rfc3339_ms,
};
use notedown_app_core::status::{ImportState as Imported, Status};
use notedown_app_model::settings::checklist::Seen;
use notedown_app_model::settings::import_flow::{
    Command, Control, ImportState, Input, Known, Press, Reply, Run, Stage, Tick, View, next,
};
use serde_json::{Value, json};

use super::*;
use crate::common::{DAY, HOUR, MINUTE, Utc, status};

pub const FOLDER: &str = "/Users/mia/supernote-backup-2026-12-13";
pub const SECOND: &str = "/Users/mia/supernote-backup-2026-12-13-2";
const SNBAK: &str = "/Users/mia/Downloads/mia.snbak";
const ADDRESS: &str = "http://192.168.1.50:8089";
/// When the backup of most tests was made: today at 12:05.
const MADE: u64 = NOW - 2 * HOUR - MINUTE;

const NOT_SEEN: &str =
    "Notedown cannot see the last sync of the Supernote. Wait until the server answers.";

/// `ms` as the time in a backup.
pub fn time(ms: u64) -> String {
    let (days, secs) = ((ms / DAY) as i64, ms % DAY / 1_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, (mp + 2) % 12 + 1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (secs / 3_600, secs / 60 % 60, secs % 60);
    let millis = ms % 1_000;
    let text =
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z");
    assert_eq!(rfc3339_ms(&text), Some(ms));
    text
}

pub fn complete(ms: u64) -> BackupFolder {
    BackupFolder::Complete { time: time(ms) }
}

pub fn resumable(ms: u64) -> BackupFolder {
    BackupFolder::Resumable { time: time(ms) }
}

fn plan(change: impl Fn(&mut Value)) -> Value {
    let mut plan = json!({
        "folders": [
            {"source": "Note", "target": "NOTE/Note", "files": 120, "folders": 4, "bytes": 340_200_000},
            {"source": "Document", "target": "DOCUMENT/Document", "files": 1, "folders": 0,
             "bytes": 1_250_000},
        ],
        "skipped": [{"path": "REMOVABLE0", "reason": "SD card"}],
        "errors": [], "filesPresent": 0, "files": 121, "bytes": 341_450_000, "needsReplace": false,
    });
    change(&mut plan);
    plan
}

fn on_server(n: u64) -> Value {
    plan(|plan| {
        plan["filesPresent"] = n.into();
        plan["needsReplace"] = true.into();
    })
}

fn digests(replaced: u64) -> Value {
    json!({
        "dryRun": true, "digests": 4, "groups": 1, "marks": 2, "leftToDevice": ["a"],
        "withoutGroup": [], "skipped": ["b", "c"], "replaced": replaced,
    })
}

pub fn done(kind: JobKind, ok: bool, mut json: Value, error: Option<&str>) -> JobEvent {
    if let Some(error) = error {
        json["error"] = error.into();
    }
    let is_check = matches!(kind, JobKind::ImportDryRun | JobKind::AppDataDryRun);
    JobEvent::Done(JobResult {
        kind,
        ok,
        json,
        checked: is_check.then(|| Arc::new(looked_at(FOLDER))),
    })
}

/// What a check in this folder looked at.
fn looked_at(folder: &str) -> Checked {
    Checked::backup(&local(), Path::new(folder))
}

fn failed(kind: JobKind, text: &str) -> JobEvent {
    JobEvent::Failed {
        kind,
        text: text.to_owned(),
    }
}

fn progress(kind: JobKind, change: impl Fn(&mut JobProgress)) -> JobEvent {
    let mut progress = JobProgress {
        kind,
        files: None,
        bytes: None,
        done: None,
        total: None,
        phase: None,
    };
    change(&mut progress);
    JobEvent::Progress(progress)
}

/// The step with the clock, the config and the status around it.
struct Flow {
    state: ImportState,
    now_ms: u64,
    config: AppConfig,
    status: Status,
}

impl Flow {
    /// On this Mac with nothing saved, before the page was opened.
    fn closed() -> Self {
        let mut flow = Self {
            state: ImportState::default(),
            now_ms: NOW,
            config: local(),
            status: status(),
        };
        flow.status.device.last_sync_ms = None;
        flow.imported(false, false);
        flow
    }

    /// The page is open, and a free folder was found.
    fn new() -> Self {
        let mut flow = Self::closed();
        let asks = flow.put(Input::Opened);
        flow.answer(&asks);
        flow
    }

    /// With a backup in the saved folder.
    fn with(holds: BackupFolder) -> Self {
        let mut flow = Self::closed();
        flow.config.setup.backup_dir = Some(FOLDER.into());
        flow.config.setup.backup_url = Some(ADDRESS.to_owned());
        flow.know();
        let asks = flow.put(Input::Opened);
        flow.answer(&asks);
        flow.folder(&asks, FOLDER, holds);
        flow
    }

    /// With a checked backup.
    fn checked(plan: Value) -> Self {
        let mut flow = Self::with(complete(MADE));
        flow.press(Press::Check);
        flow.end(JobKind::ImportDryRun, plan);
        flow
    }

    /// The files are imported here, and the server says so.
    fn with_files() -> Self {
        let mut flow = Self::new();
        flow.imported(true, false);
        flow
    }

    /// The .snbak file was chosen and checked.
    fn with_digests() -> Self {
        let mut flow = Self::with_files();
        flow.choose_snbak(NOW - HOUR);
        flow.end(JobKind::AppDataDryRun, digests(0));
        flow
    }

    /// "Import again" was pressed, and the folder for it was found.
    fn again() -> Self {
        let mut flow = Self::with(complete(MADE));
        flow.sync(MADE - HOUR);
        flow.imported(true, true);
        let asks = flow.press(Press::Again);
        flow.answer(&asks);
        flow
    }

    fn put(&mut self, input: Input) -> Vec<Command> {
        let clock = Input::Clock(self.now_ms);
        let (state, none) = next(&self.state, clock);
        assert!(none.is_empty());
        let (state, commands) = next(&state, input);
        self.state = state;
        commands
    }

    fn press(&mut self, press: Press) -> Vec<Command> {
        assert!(self.view().offers(press), "{press:?}");
        self.put(Input::Press(press))
    }

    fn know(&mut self) -> Vec<Command> {
        let known = Known::new(&self.config, &Seen::new(&self.status));
        self.put(Input::Know(known))
    }

    fn imported(&mut self, files: bool, digests: bool) {
        self.status.account = Some(Imported {
            imported: Some(files),
            app_data_imported: Some(digests),
        });
        self.know();
    }

    fn sync(&mut self, at_ms: u64) {
        self.status.device.last_sync_ms = Some(at_ms);
        self.know();
    }

    /// The plain answers: a job began, nothing else runs, nothing is saved.
    fn answer(&mut self, asks: &[Command]) {
        for ask in asks {
            let reply = match ask {
                Command::Run(turn, _) => Reply::Began(*turn, Ok(())),
                Command::FindFolder(number) => Reply::Found(*number, Some(SECOND.into())),
                Command::ReadJob(turn) => Reply::Job(*turn, None),
                Command::ReadSnbak(number) => Reply::Snbak(*number, None),
                Command::ReadFolder(number) if self.config.setup.backup_dir.is_none() => {
                    Reply::Folder(*number, Ok(None))
                }
                _ => continue,
            };
            assert!(self.put(Input::Reply(reply)).is_empty());
        }
    }

    /// Answers the read of the folder in `asks`.
    fn folder(&mut self, asks: &[Command], folder: &str, holds: BackupFolder) -> Vec<Command> {
        let number = asks.iter().find_map(|ask| match ask {
            Command::ReadFolder(number) => Some(*number),
            _ => None,
        });
        let read = Ok(Some((folder.into(), holds)));
        self.put(Input::Reply(Reply::Folder(number.unwrap(), read)))
    }

    /// A job ended well.
    fn end(&mut self, kind: JobKind, json: Value) -> Vec<Command> {
        self.put(Input::Job(done(kind, true, json, None)))
    }

    /// A job that the page did not begin, or whose start it did not hear.
    fn runs(&mut self, kind: JobKind) {
        let asks = self.put(Input::Job(progress(kind, |_| {})));
        assert_eq!(names(&asks), ["ReadJob"]);
        self.put(Input::Reply(Reply::Job(turn(&asks), Some(kind))));
    }

    fn fail(&mut self, kind: JobKind, why: &str) -> Vec<Command> {
        self.put(Input::Job(failed(kind, why)))
    }

    /// Begins a backup in the folder of the field.
    fn begin_backup(&mut self) -> String {
        self.put(Input::Address(format!(" {ADDRESS} ")));
        let asks = self.press(Press::MakeBackup);
        let [Command::Run(_, Run::Backup { address, folder })] = &asks[..] else {
            panic!("{asks:?}");
        };
        assert_eq!(address, ADDRESS);
        self.config.setup.backup_url = Some(address.clone());
        self.config.setup.backup_dir = Some(folder.clone());
        let folder = folder.to_str().unwrap().to_owned();
        self.know();
        self.answer(&asks);
        folder
    }

    /// A whole backup that was made at `ms`, up to its check.
    fn make_backup(&mut self, ms: u64) {
        let folder = self.begin_backup();
        let asks = self.end(JobKind::Backup, json!({"errors": [], "stale": []}));
        let asks = self.folder(&asks, &folder, complete(ms));
        assert_eq!(names(&asks), ["CheckBackup"]);
        self.answer(&asks);
    }

    fn choose_snbak(&mut self, ms: u64) -> Vec<Command> {
        assert_eq!(names(&self.press(Press::ChooseSnbak)), ["ChooseSnbak"]);
        let asks = self.put(Input::SnbakChosen(SNBAK.into()));
        let [Command::UseSnbak(number, file)] = &asks[..] else {
            panic!("{asks:?}");
        };
        let used = Reply::SnbakUsed(*number, Ok((file.clone(), ms)));
        let asks = self.put(Input::Reply(used));
        self.answer(&asks);
        asks
    }

    fn stage(&self) -> Stage {
        self.state.stage()
    }

    fn view(&self) -> View {
        self.state.view(&Utc, Some(Path::new("/Users/mia")))
    }

    /// The rows in words: "!" for a problem, then the buttons with "*" for the main one and why one is
    /// off.
    fn rows(&self) -> Vec<String> {
        let mark = |tone| match tone {
            Tone::Bad => "!",
            Tone::Fine => "+",
            Tone::Plain => "",
        };
        let rows = self.view().rows.into_iter().flat_map(|row| {
            let list = row.list.iter();
            let list = list.map(|(text, tone)| format!("{}: {text}", mark(*tone)));
            let mark = mark(row.tone);
            let mut text = format!("{mark}{}: {}", row.title, row.note);
            for control in row.controls {
                text += &match control {
                    Control::Button {
                        text, is_main, off, ..
                    } => {
                        let star = if is_main { "*" } else { "" };
                        let off = off.map(|why| format!(" off: {why}"));
                        format!(" [{star}{text}{}]", off.unwrap_or_default())
                    }
                    Control::Tick(name, _, on) => format!(" [{name}={on}]"),
                    Control::Address => " [address]".to_owned(),
                    Control::Link(text, _) => format!(" [{text}]"),
                };
            }
            let lines = std::iter::once(text).chain(list);
            lines
                .map(|text| text.replace('\u{a0}', " "))
                .collect::<Vec<_>>()
        });
        rows.collect()
    }

    fn row(&self, title: &str) -> String {
        let start = format!("{title}: ");
        let row = self.rows().into_iter().find(|row| {
            let row = row.trim_start_matches(['!', '+']);
            row.starts_with(&start)
        });
        row.unwrap_or_else(|| panic!("{title} is not in {:?}", self.rows()))
    }
}

pub fn names(asks: &[Command]) -> Vec<String> {
    let all = asks.iter().map(|ask| {
        // As an ask of the settings, which says no name and no path.
        format!("{:?}", Ask::Import(ask.clone()))
    });
    all.collect()
}

fn run(asks: &[Command]) -> &Run {
    let run = asks.iter().find_map(|ask| match ask {
        Command::Run(_, run) => Some(run),
        _ => None,
    });
    run.unwrap()
}

fn turn(asks: &[Command]) -> u64 {
    let turn = asks.iter().find_map(|ask| match ask {
        Command::Run(turn, _) | Command::ReadJob(turn) => Some(*turn),
        _ => None,
    });
    turn.unwrap()
}

// The stages: the cases of the page of today.

#[test]
fn it_begins_at_the_address() {
    assert_eq!(Flow::new().stage(), Stage::Address);
    for holds in [
        BackupFolder::Missing,
        BackupFolder::Empty,
        BackupFolder::Foreign,
        BackupFolder::Unreadable,
    ] {
        assert_eq!(Flow::with(holds).stage(), Stage::Address);
    }
}

#[test]
fn the_job_that_runs_decides() {
    for (kind, stage) in [
        (JobKind::Backup, Stage::BackingUp),
        (JobKind::ImportDryRun, Stage::Review),
        (JobKind::Import, Stage::Importing),
        (JobKind::AppDataDryRun, Stage::DigestReview),
        (JobKind::AppData, Stage::ImportingDigests),
    ] {
        // Whatever else is known, also that all is done.
        for all in [false, true] {
            let mut flow = Flow::new();
            flow.imported(all, all);
            flow.runs(kind);
            assert_eq!(flow.stage(), stage);
            assert_eq!(flow.state.job(), Some(kind));
        }
    }
}

#[test]
fn a_backup_that_did_not_finish_goes_on() {
    assert_eq!(Flow::with(resumable(MADE)).stage(), Stage::Paused);
    // One that is too old does not.
    let old = Flow::with(resumable(NOW - DAY - 1));
    assert_eq!(old.stage(), Stage::TooOld);
}

#[test]
fn a_new_backup_goes_to_the_review() {
    let mut flow = Flow::with(complete(MADE));
    assert_eq!(flow.stage(), Stage::Review);
    flow.press(Press::Check);
    assert_eq!(flow.stage(), Stage::Review);
    flow.end(JobKind::ImportDryRun, plan(|_| {}));
    assert_eq!(flow.stage(), Stage::Review);
}

/// The end of a backup with errors in a folder that `holds` this now.
fn backup_failed(holds: BackupFolder, stale: Value) -> Flow {
    let mut flow = Flow::new();
    let folder = flow.begin_backup();
    let errors = json!([{"path": "Note/a.note", "message": "no answer"}]);
    let report = json!({"errors": errors, "stale": stale});
    let end = done(JobKind::Backup, false, report, Some("1 file failed"));
    let asks = flow.put(Input::Job(end));
    assert_eq!(names(&asks), ["ReadFolder"]);
    // No check of a backup with errors.
    assert_eq!(names(&flow.folder(&asks, &folder, holds)), NOTHING);
    flow
}

#[test]
fn a_backup_with_errors_shows_its_report() {
    // Such a run leaves a finished folder. The core goes on with none of those.
    let mut flow = backup_failed(complete(MADE), json!([]));
    assert_eq!(flow.stage(), Stage::BackupFailed);
    assert_eq!(
        flow.rows(),
        [
            "!Backup: 1 file failed",
            "!: Note/a.note: no answer",
            "Try again: Make a new backup into a new folder. [*Make a new backup]",
        ]
    );
    flow.now_ms = MADE + DAY + 1;
    assert_eq!(flow.put(Input::Clock(flow.now_ms)), []);
    assert_eq!(flow.stage(), Stage::TooOld);

    let flow = backup_failed(resumable(MADE), json!([]));
    assert_eq!(flow.stage(), Stage::BackupFailed);
    let row = "Try again: Resume fetches the files that failed. [*Resume] [Make a new backup]";
    assert_eq!(flow.row("Try again"), row);
    // Files that the Supernote no longer has stay in the folder, so nothing makes it right.
    for holds in [complete(MADE), resumable(MADE)] {
        let flow = backup_failed(holds, json!(["Note/gone.note"]));
        assert_eq!(flow.stage(), Stage::TooOld);
    }
}

/// The report names files that are gone, though the backup says that it went well.
#[test]
fn a_backup_with_files_that_are_gone_is_never_checked() {
    let mut flow = Flow::new();
    let folder = flow.begin_backup();
    let report = json!({"errors": [], "stale": ["Note/gone.note"]});
    let asks = flow.end(JobKind::Backup, report);
    assert_eq!(names(&flow.folder(&asks, &folder, complete(MADE))), NOTHING);
    assert_eq!(flow.stage(), Stage::TooOld);
}

#[test]
fn a_backup_that_could_not_begin_is_back_at_the_address_with_its_error() {
    let mut flow = Flow::new();
    let folder = flow.begin_backup();
    let asks = flow.fail(JobKind::Backup, "no connection");
    flow.folder(&asks, &folder, BackupFolder::Empty);
    assert_eq!(flow.stage(), Stage::Address);
    assert_eq!(
        flow.row("Backup"),
        "!Backup: no connection [*Make a backup]"
    );
}

#[test]
fn a_backup_is_too_old_after_a_day() {
    let mut flow = Flow::checked(plan(|_| {}));
    flow.now_ms = MADE + DAY;
    flow.put(Input::Clock(flow.now_ms));
    assert_eq!(flow.stage(), Stage::Review);
    flow.now_ms += 1;
    flow.put(Input::Clock(flow.now_ms));
    assert_eq!(flow.stage(), Stage::TooOld);
    let old = "!Backup: This backup is older than 24 hours. Make a new backup into a new folder. \
               [*Make a new backup]";
    assert_eq!(flow.rows(), [old]);
}

/// The same limit as in the core: also one from the moment of the sync is too old.
#[test]
fn a_backup_is_too_old_after_a_sync() {
    for (sync, stage) in [
        (MADE - 1, Stage::Review),
        (MADE, Stage::TooOld),
        (MADE + 1, Stage::TooOld),
    ] {
        let mut flow = Flow::checked(plan(|_| {}));
        flow.sync(sync);
        assert_eq!(flow.stage(), stage);
    }
    let mut flow = Flow::checked(plan(|_| {}));
    flow.sync(MADE);
    let synced = "!Backup: The Supernote synced after this backup. Make a new backup into a new \
                  folder. [*Make a new backup]";
    assert_eq!(flow.rows(), [synced]);
}

/// The status has no sync while the server is off, but there was one.
#[test]
fn a_sync_is_not_forgotten_while_the_server_is_off() {
    let mut flow = Flow::with(complete(MADE));
    flow.sync(MADE + 1);
    flow.status.device.last_sync_ms = None;
    flow.status.account = None;
    flow.know();
    assert_eq!(flow.stage(), Stage::TooOld);
    // An older one is no news either.
    flow.sync(MADE - HOUR);
    assert_eq!(flow.stage(), Stage::TooOld);
}

#[test]
fn a_time_that_cannot_be_read_is_too_old() {
    for holds in [
        BackupFolder::Complete {
            time: "yesterday".to_owned(),
        },
        BackupFolder::Resumable {
            time: String::new(),
        },
    ] {
        let flow = Flow::with(holds);
        assert_eq!(flow.stage(), Stage::TooOld);
        let row = "!Backup: The time of this backup is not known. Make a new backup into a new \
                   folder. [*Make a new backup]";
        assert_eq!(flow.rows(), [row]);
    }
    let flow = backup_failed(complete(MADE), json!(["Note/gone.note"]));
    let row = "!Backup: The Supernote no longer has some files of this backup. Make a new backup \
               into a new folder. [*Make a new backup]";
    assert_eq!(flow.rows(), [row]);
}

/// The import of a checked backup failed.
fn import_failed(plan: Value) -> Flow {
    let mut flow = Flow::checked(plan);
    if flow.view().offers(Press::Tick(Tick::Files, true)) {
        flow.press(Press::Tick(Tick::Files, true));
    }
    let asks = flow.press(Press::Import);
    flow.answer(&asks);
    let asks = flow.fail(JobKind::Import, "the disk is full");
    assert_eq!(names(&asks), ["ReadFolder"]);
    flow.folder(&asks, FOLDER, complete(MADE));
    flow
}

#[test]
fn an_import_that_failed_can_be_tried_again_with_replace() {
    let mut flow = import_failed(plan(|_| {}));
    assert_eq!(flow.stage(), Stage::ImportFailed);
    let row = "!Import: The import did not finish: the disk is full [*Try again with Replace] \
               [Make a new backup]";
    assert_eq!(flow.rows(), [row]);
    let asks = flow.press(Press::RetryImport);
    let again = Run::Import {
        replace: true,
        allow_empty: false,
        checked: Arc::new(looked_at(FOLDER)),
    };
    assert_eq!(run(&asks), &again);

    // The error of the last line counts as well, and one without a word.
    let mut flow = Flow::checked(plan(|_| {}));
    flow.press(Press::Import);
    let end = done(JobKind::Import, false, json!({}), Some("no space"));
    flow.put(Input::Job(end));
    assert!(flow.rows()[0].starts_with("!Import: The import did not finish: no space ["));
    let mut flow = Flow::checked(plan(|_| {}));
    flow.press(Press::Import);
    flow.put(Input::Job(done(JobKind::Import, false, json!({}), None)));
    assert!(flow.rows()[0].starts_with("!Import: The import did not finish: it stopped ["));
}

#[test]
fn the_next_try_needs_a_backup_that_is_still_good() {
    let mut flow = import_failed(plan(|_| {}));
    flow.now_ms = MADE + DAY + 1;
    flow.put(Input::Clock(flow.now_ms));
    assert_eq!(flow.stage(), Stage::TooOld);
    let mut flow = import_failed(plan(|_| {}));
    flow.sync(MADE + HOUR);
    assert_eq!(flow.stage(), Stage::TooOld);
}

/// Somebody deleted the folder after the check.
#[test]
fn an_import_without_its_folder_needs_a_new_backup() {
    let mut flow = import_failed(plan(|_| {}));
    let asks = flow.put(Input::Opened);
    flow.folder(&asks, FOLDER, BackupFolder::Missing);
    assert_eq!(flow.stage(), Stage::ImportFailed);
    let row = "!Import: The import did not finish: the disk is full. The backup is not in its \
               folder any more. [*Try again with Replace off: The backup is not in its folder \
               any more.] [Make a new backup]";
    assert_eq!(flow.rows(), [row]);
    // Another backup is there now: nobody checked that one.
    let asks = flow.put(Input::Opened);
    flow.folder(&asks, FOLDER, complete(MADE + MINUTE));
    let row = "!Import: The import did not finish: the disk is full [*Check the backup] [Make a \
               new backup]";
    assert_eq!(flow.rows(), [row]);
    flow.press(Press::Check);
    assert_eq!(flow.stage(), Stage::Review);
}

#[test]
fn digests_that_failed_need_a_new_file_after_a_day() {
    let mut flow = Flow::with_digests();
    flow.press(Press::ImportDigests);
    flow.fail(JobKind::AppData, "x");
    assert_eq!(flow.stage(), Stage::DigestsFailed);
    flow.now_ms = NOW - HOUR + DAY + 1;
    flow.put(Input::Clock(flow.now_ms));
    assert_eq!(flow.stage(), Stage::Digests);
}

#[test]
fn the_digests_come_after_the_files() {
    let mut flow = Flow::with_files();
    assert_eq!(flow.stage(), Stage::Digests);
    flow.choose_snbak(NOW - HOUR);
    assert_eq!(flow.stage(), Stage::DigestReview);
    flow.end(JobKind::AppDataDryRun, digests(0));
    assert_eq!(flow.stage(), Stage::DigestReview);
    flow.press(Press::ImportDigests);
    flow.fail(JobKind::AppData, "x");
    assert_eq!(flow.stage(), Stage::DigestsFailed);
    flow.imported(true, true);
    assert_eq!(flow.stage(), Stage::Done);
}

#[test]
fn a_bad_file_goes_back_to_the_choice_and_not_to_the_files() {
    let mut flow = Flow::checked(plan(|_| {}));
    let asks = flow.press(Press::Import);
    flow.answer(&asks);
    flow.end(JobKind::Import, json!({}));
    flow.choose_snbak(NOW - HOUR);
    flow.fail(JobKind::AppDataDryRun, "the .snbak holds no digests");
    assert_eq!(flow.stage(), Stage::Digests);
    assert_eq!(
        flow.rows(),
        [
            "!Digests: the .snbak holds no digests [*Choose the .snbak file...] [My Supernote has \
             no digests]",
            "Replace: Clear the digests on the server first. [Replace the digests=false]",
        ]
    );
}

#[test]
fn a_file_of_more_than_a_day_is_not_even_checked() {
    let mut flow = Flow::with_files();
    assert_eq!(names(&flow.choose_snbak(NOW - DAY)), ["CheckDigests"]);
    let mut flow = Flow::with_files();
    assert_eq!(names(&flow.choose_snbak(NOW - DAY - 1)), NOTHING);
    assert_eq!(flow.stage(), Stage::Digests);
    let old = "!Digests: This .snbak file is older than 24 hours. Make a new one on the Supernote \
               and copy it to this Mac. [*Choose the .snbak file...] [My Supernote has no digests]";
    assert_eq!(flow.rows(), [old]);
    // One that was checked can become too old as well.
    let mut flow = Flow::with_digests();
    flow.now_ms = NOW - HOUR + DAY + 1;
    flow.put(Input::Clock(flow.now_ms));
    assert_eq!(flow.stage(), Stage::Digests);
    assert_eq!(flow.rows(), [old]);
}

#[test]
fn what_was_imported_counts_while_the_server_starts_again() {
    let mut flow = Flow::checked(plan(|_| {}));
    flow.press(Press::Import);
    flow.status.account = None;
    flow.know();
    flow.end(JobKind::Import, json!({"files": 121}));
    assert_eq!(flow.stage(), Stage::Digests);
    flow.choose_snbak(NOW);
    flow.end(JobKind::AppDataDryRun, digests(0));
    flow.press(Press::ImportDigests);
    flow.end(JobKind::AppData, digests(0));
    assert_eq!(flow.stage(), Stage::Done);
}

#[test]
fn another_machine_imports_there() {
    let mut flow = Flow::new();
    flow.config = remote();
    flow.know();
    let row = "Import: Import the Supernote on the other machine. [Instructions]";
    assert_eq!(flow.rows(), [row]);
    assert_eq!(flow.view().warnings, NOTHING);
    // Nothing of this Mac can be pressed there.
    assert_eq!(names(&flow.put(Input::Press(Press::MakeBackup))), NOTHING);
    flow.config.mode = Mode::NotSet;
    flow.know();
    assert_eq!(flow.rows(), NOTHING);
}

// E81 in its order: each case fits a later line too.

#[test]
fn the_digests_go_line_by_line() {
    // 1. Both are done, though the last import of digests failed.
    let mut flow = Flow::with_digests();
    flow.press(Press::ImportDigests);
    flow.fail(JobKind::AppData, "x");
    flow.imported(true, true);
    assert_eq!(flow.stage(), Stage::Done);
    // 2. Without a file, though the last import failed.
    flow.imported(true, false);
    assert_eq!(flow.stage(), Stage::DigestsFailed);
    flow.press(Press::AnotherSnbak);
    assert_eq!(flow.stage(), Stage::Digests);
    // 3. An old file, though the last import failed.
    flow.choose_snbak(NOW - HOUR);
    flow.end(JobKind::AppDataDryRun, digests(0));
    flow.press(Press::ImportDigests);
    flow.fail(JobKind::AppData, "x");
    let failed_at = flow.now_ms;
    flow.now_ms = NOW + DAY;
    flow.put(Input::Clock(flow.now_ms));
    assert_eq!(flow.stage(), Stage::Digests);
    // 4. The last import failed, though the result of its check is there.
    flow.now_ms = failed_at;
    flow.put(Input::Clock(flow.now_ms));
    assert_eq!(flow.stage(), Stage::DigestsFailed);
    // 5. The last check failed, though the one before it did not.
    flow.press(Press::AnotherSnbak);
    flow.choose_snbak(NOW);
    flow.end(JobKind::AppDataDryRun, digests(0));
    assert_eq!(flow.stage(), Stage::DigestReview);
    flow.press(Press::AnotherSnbak);
    flow.choose_snbak(NOW);
    flow.fail(JobKind::AppDataDryRun, "x");
    assert_eq!(flow.stage(), Stage::Digests);
}

#[test]
fn the_files_go_line_by_line() {
    // 1. The last import failed, though its folder is gone. For one that is too old see above.
    let mut flow = import_failed(plan(|_| {}));
    let asks = flow.put(Input::Opened);
    flow.folder(&asks, FOLDER, BackupFolder::Foreign);
    assert_eq!(flow.stage(), Stage::ImportFailed);
    // 2. No backup in the folder, though the last one failed.
    let flow = backup_failed(BackupFolder::Foreign, json!(["Note/gone.note"]));
    assert_eq!(flow.stage(), Stage::Address);
    // 3. The last backup failed, though it can go on, and it is too old or not.
    assert_eq!(
        backup_failed(resumable(MADE), json!([])).stage(),
        Stage::BackupFailed
    );
    assert_eq!(
        backup_failed(resumable(NOW - DAY - 1), json!([])).stage(),
        Stage::TooOld
    );
    // 4. Too old, though it can go on. 5. It can go on, or it is there.
    assert_eq!(Flow::with(resumable(NOW - DAY - 1)).stage(), Stage::TooOld);
    assert_eq!(Flow::with(resumable(MADE)).stage(), Stage::Paused);
    assert_eq!(Flow::with(complete(MADE)).stage(), Stage::Review);
}

// Import again.

#[test]
fn import_again_is_there_once_all_is_imported_and_a_sync_is_known() {
    let mut flow = Flow::new();
    flow.imported(true, true);
    let all = "+Import: The files and the digests of the Supernote are on the server.";
    assert_eq!(flow.rows(), [all]);
    assert_eq!(flow.view().warnings, NOTHING);
    flow.sync(NOW - HOUR);
    let again = "Import again: Import again only if the server lost files. Make a new backup \
                 first: a file that is missing on the server is deleted on the Supernote. [Import \
                 again]";
    assert_eq!(flow.rows(), [all, again]);
}

#[test]
fn import_again_takes_nothing_from_before() {
    let mut flow = Flow::again();
    assert_eq!(flow.stage(), Stage::Address);
    assert!(flow.state.again_runs());
    assert_eq!(
        flow.view().warnings,
        [
            "Turn Auto Sync off on the Supernote before you make the new backup.",
            "Do not write on the Supernote until the first sync in step 6 is done.",
            "Import again only if the server lost files. Make a new backup first: a file that is \
             missing on the server is deleted on the Supernote.",
        ]
    );
    // The saved backup is finished and new enough, and the saved file is too.
    let asks = flow.put(Input::Opened);
    assert_eq!(names(&asks[..3]), ["ReadFolder", "FindFolder", "ReadSnbak"]);
    flow.folder(&asks, FOLDER, complete(MADE));
    let Command::ReadSnbak(number) = &asks[2] else {
        panic!();
    };
    let found = Reply::Snbak(*number, Some((SNBAK.into(), NOW)));
    flow.put(Input::Reply(found));
    flow.answer(&asks[1..2]);
    assert_eq!(flow.stage(), Stage::Address);
    // A new one goes on, though the server says that all is imported.
    flow.now_ms = NOW + MINUTE;
    flow.make_backup(NOW);
    flow.end(JobKind::ImportDryRun, on_server(7));
    assert_eq!(flow.stage(), Stage::Review);
    // Without a box: it always replaces.
    let review = flow.rows();
    assert!(review.iter().all(|row| !row.contains("Replace=")));
    let asks = flow.press(Press::Import);
    let import = Run::Import {
        replace: true,
        allow_empty: false,
        checked: Arc::new(looked_at(FOLDER)),
    };
    assert_eq!(run(&asks), &import);
    flow.answer(&asks);
    flow.end(JobKind::Import, json!({}));
    assert_eq!(flow.stage(), Stage::Digests);
    let choose = "Digests: Make the Supernote's own backup (Settings, then Backup) and copy the \
                  .snbak file to this Mac. [*Choose the .snbak file...] [My Supernote has no \
                  digests]";
    assert_eq!(flow.rows(), [choose]);
    assert!(flow.state.again_runs());
    let asks = flow.press(Press::NoDigests);
    let check = Run::CheckDigests {
        empty: true,
        replace: true,
    };
    assert_eq!(run(&asks), &check);
    flow.answer(&asks);
    // No box after an error either.
    flow.fail(JobKind::AppDataDryRun, "x");
    assert_eq!(flow.rows().len(), 1);
    let asks = flow.press(Press::NoDigests);
    flow.answer(&asks);
    flow.end(JobKind::AppDataDryRun, digests(3));
    let asks = flow.press(Press::ImportDigests);
    let import = Run::ImportDigests {
        empty: true,
        replace: true,
        checked: Arc::new(looked_at(FOLDER)),
    };
    assert_eq!(run(&asks), &import);
    flow.answer(&asks);
    flow.end(JobKind::AppData, digests(3));
    assert_eq!(flow.stage(), Stage::Done);
    assert!(!flow.state.again_runs());
}

/// A backup from before the last sync cannot be told without knowing that sync.
#[test]
fn import_again_waits_until_a_sync_is_known() {
    let mut flow = Flow::again();
    flow.now_ms = NOW + MINUTE;
    flow.make_backup(NOW);
    flow.end(JobKind::ImportDryRun, on_server(7));
    flow.status.device.last_sync_ms = None;
    flow.know();
    let off = format!("!Import: {NOT_SEEN} [*Import off: {NOT_SEEN}]{NOT_NOW}");
    assert_eq!(flow.row("Import"), off);
    assert_eq!(names(&flow.put(Input::Press(Press::Import))), NOTHING);
    flow.sync(MADE - HOUR);
    let asks = flow.press(Press::Import);
    flow.answer(&asks);
    let asks = flow.fail(JobKind::Import, "x");
    flow.folder(&asks, SECOND, complete(NOW));
    flow.status.device.last_sync_ms = None;
    flow.know();
    let off = format!(
        "!Import: {NOT_SEEN} [*Try again with Replace off: {NOT_SEEN}] [Make a new backup]"
    );
    assert_eq!(flow.rows(), [off]);
    // The first import has no sync to wait for.
    let flow = Flow::checked(plan(|_| {}));
    assert!(flow.view().offers(Press::Import));
}

/// Nobody has to finish what did not begin.
#[test]
fn import_again_ends_with_the_window_while_nothing_was_made() {
    let mut flow = Flow::again();
    let asks = flow.put(Input::Opened);
    flow.folder(&asks, FOLDER, complete(MADE));
    flow.put(Input::Closed);
    assert_eq!(flow.stage(), Stage::Done);
    assert!(!flow.state.again_runs());
    let mut flow = Flow::again();
    flow.begin_backup();
    flow.put(Input::Closed);
    assert!(flow.state.again_runs());
    flow.end(JobKind::Backup, json!({"errors": []}));
    flow.put(Input::Closed);
    assert!(flow.state.again_runs());
    // Closing the window changes nothing else.
    let mut flow = Flow::checked(plan(|_| {}));
    let before = flow.rows();
    flow.put(Input::Closed);
    assert_eq!(flow.rows(), before);
}

const NOT_NOW: &str = " [Not now]";

/// Whether the step can be left, which its page offers beside its next step.
fn can_be_left(flow: &Flow) -> bool {
    let rows = flow.rows();
    let offers: Vec<_> = rows.iter().filter(|row| row.contains(NOT_NOW)).collect();
    assert!(offers.iter().all(|row| row.contains("[*")), "{offers:?}");
    assert_eq!(offers.len() == 1, flow.view().offers(Press::Leave));
    !offers.is_empty()
}

/// Until the import itself begins, the server is as it was.
#[test]
fn import_again_can_be_left_until_the_import_begins() {
    let all = "+Import: The files and the digests of the Supernote are on the server.";
    let leaves = |mut flow: Flow, stage: Stage| {
        assert_eq!(flow.stage(), stage);
        assert!(can_be_left(&flow), "{stage:?}");
        assert_eq!(names(&flow.press(Press::Leave)), NOTHING);
        assert_eq!(flow.stage(), Stage::Done);
        assert_eq!(flow.rows()[0], all);
        assert!(!flow.state.again_runs());
        // The backup is still there, but "Import again" does not take it.
        let asks = flow.press(Press::Again);
        flow.answer(&asks);
        assert_eq!(flow.stage(), Stage::Address);
    };
    leaves(Flow::again(), Stage::Address);
    let made = |ms: u64| {
        let mut flow = Flow::again();
        flow.now_ms = NOW + MINUTE;
        flow.make_backup(ms);
        flow
    };
    let mut flow = made(NOW);
    assert!(!can_be_left(&flow), "the check runs");
    flow.end(JobKind::ImportDryRun, on_server(7));
    leaves(flow, Stage::Review);
    let mut flow = made(NOW);
    flow.fail(JobKind::ImportDryRun, "x");
    leaves(flow, Stage::Review);
    let mut flow = made(NOW);
    flow.end(JobKind::ImportDryRun, on_server(7));
    flow.sync(NOW + MINUTE);
    leaves(flow, Stage::TooOld);
    let ended = |event: JobEvent, holds: BackupFolder| {
        let mut flow = Flow::again();
        let folder = flow.begin_backup();
        assert!(!can_be_left(&flow), "the backup runs");
        let asks = flow.put(Input::Job(event));
        flow.folder(&asks, &folder, holds);
        flow
    };
    let kind = JobKind::Backup;
    leaves(
        ended(JobEvent::Paused { kind }, resumable(NOW)),
        Stage::Paused,
    );
    leaves(
        ended(failed(kind, "x"), resumable(NOW)),
        Stage::BackupFailed,
    );
    // The first import has nothing to go back to.
    assert!(!can_be_left(&Flow::new()));
    assert!(!can_be_left(&Flow::checked(plan(|_| {}))));
}

/// From then on files can be missing on the server.
#[test]
fn import_again_cannot_be_left_after_the_import_began() {
    let begins = || {
        let mut flow = Flow::again();
        flow.now_ms = NOW + MINUTE;
        flow.make_backup(NOW);
        flow.end(JobKind::ImportDryRun, on_server(7));
        let asks = flow.press(Press::Import);
        (flow, asks)
    };
    // The import that failed can say so before the answer to its start comes, or after it.
    for answers in [false, true] {
        let (mut flow, asks) = begins();
        if answers {
            flow.answer(&asks);
        }
        let asks = flow.fail(JobKind::Import, "x");
        flow.folder(&asks, SECOND, complete(NOW));
        assert_eq!(flow.stage(), Stage::ImportFailed);
        assert!(!can_be_left(&flow));
        // Nor with the next backup.
        let asks = flow.press(Press::NewBackup);
        flow.answer(&asks);
        assert_eq!(flow.stage(), Stage::Address);
        assert!(!can_be_left(&flow));
        flow.put(Input::Closed);
        assert!(flow.state.again_runs(), "nor with the window");
    }
    // Nor before the digests are there too.
    let (mut flow, asks) = begins();
    flow.answer(&asks);
    flow.end(JobKind::Import, json!({}));
    assert_eq!(flow.stage(), Stage::Digests);
    assert!(!can_be_left(&flow));
    // One that did not even start changed nothing.
    let (mut flow, asks) = begins();
    let no = Reply::Began(turn(&asks), Err("The disk is full.".to_owned()));
    let asks = flow.put(Input::Reply(no));
    assert!(!can_be_left(&flow), "it is not known yet what runs");
    flow.answer(&asks);
    flow.folder(&asks, SECOND, complete(NOW));
    assert_eq!(flow.stage(), Stage::Review);
    assert!(can_be_left(&flow));
}

// The review.

const NEW: &str = " [Make a new backup]";

#[test]
fn the_review_says_what_is_in_the_backup() {
    let found = plan(|plan| {
        plan["errors"] = json!(["Note/x.note: a dot name"]);
        plan["filesPresent"] = 7.into();
        plan["needsReplace"] = true.into();
    });
    let flow = Flow::checked(found);
    assert_eq!(
        flow.rows(),
        [
            "Review: Backup made today at 12:05.",
            ": Note: 120 files, 340.2 MB",
            ": Document: 1 file, 1.3 MB",
            "!: Error: Note/x.note: a dot name",
            ": Skipped REMOVABLE0 (SD card).",
            ": The server already holds 7 files. Replace moves them to the recycle bin first.",
            "Replace: Move the files on the server to the recycle bin first. [Replace=false]",
            "Import: The import refuses this backup. [*Import off: The import refuses this backup.]",
            &format!("New backup: Make a new backup into a new folder.{NEW}"),
        ]
    );
}

#[test]
fn a_backup_has_its_day_and_time() {
    let line = |made, now_ms| {
        let mut flow = Flow::with(complete(made));
        flow.press(Press::Check);
        flow.end(JobKind::ImportDryRun, plan(|_| {}));
        flow.now_ms = now_ms;
        flow.put(Input::Clock(now_ms));
        flow.rows().remove(0)
    };
    let midnight = NOW / DAY * DAY;
    let today = "Review: Backup made today at 00:00.";
    assert_eq!(line(midnight, NOW), today);
    let yesterday = "Review: Backup made yesterday at 23:59.";
    assert_eq!(line(midnight - 1, NOW), yesterday);
    // The clock of the Mac was set back.
    let far = "Review: Backup made on 20800 in 56 at 14:06.";
    assert_eq!(line(NOW, NOW - DAY), far);
    let yesterday = "Review: Backup made yesterday at 14:06.";
    assert_eq!(line(NOW, NOW + DAY), yesterday);
}

#[test]
fn an_empty_supernote_is_imported_as_one() {
    let empty = |plan: &mut Value| {
        plan["folders"] = json!([]);
        plan["skipped"] = json!([]);
        plan["files"] = 0.into();
    };
    // The check ends with an error for it, but the plan has none.
    let mut flow = Flow::with(complete(MADE));
    flow.press(Press::Check);
    let why = Some("the backup holds no files");
    let end = done(JobKind::ImportDryRun, false, plan(empty), why);
    flow.put(Input::Job(end));
    let import = "Import: Until the import is done, the Supernote cannot sync with this server. \
                  [*My Supernote is empty]";
    assert_eq!(
        flow.rows(),
        [
            "Review: Backup made today at 12:05.",
            ": The Supernote is empty.",
            import,
        ]
    );
    let asks = flow.press(Press::Import);
    let run_it = Run::Import {
        replace: false,
        allow_empty: true,
        checked: Arc::new(looked_at(FOLDER)),
    };
    assert_eq!(run(&asks), &run_it);
    flow.answer(&asks);
    // The next try knows it too.
    let asks = flow.fail(JobKind::Import, "x");
    flow.folder(&asks, FOLDER, complete(MADE));
    let asks = flow.press(Press::RetryImport);
    let retry = Run::Import {
        replace: true,
        allow_empty: true,
        checked: Arc::new(looked_at(FOLDER)),
    };
    assert_eq!(run(&asks), &retry);
}

#[test]
fn files_on_the_server_are_replaced_only_with_the_tick() {
    let mut flow = Flow::checked(on_server(7));
    assert!(flow.state.files_on_server());
    let off = "Import: Tick Replace first. [*Import off: Tick Replace first.]";
    assert_eq!(flow.row("Import"), off);
    assert_eq!(names(&flow.put(Input::Press(Press::Import))), NOTHING);
    flow.press(Press::Tick(Tick::Files, true));
    let row = "Replace: Move the files on the server to the recycle bin first. [Replace=true]";
    assert_eq!(flow.row("Replace"), row);
    flow.press(Press::Tick(Tick::Files, false));
    assert!(!flow.view().offers(Press::Import));
    flow.press(Press::Tick(Tick::Files, true));
    let asks = flow.press(Press::Import);
    let import = Run::Import {
        replace: true,
        allow_empty: false,
        checked: Arc::new(looked_at(FOLDER)),
    };
    assert_eq!(run(&asks), &import);

    let mut flow = Flow::checked(plan(|_| {}));
    assert!(!flow.state.files_on_server());
    // There is no box, so nobody can tick it.
    flow.put(Input::Press(Press::Tick(Tick::Files, true)));
    let asks = flow.press(Press::Import);
    let import = Run::Import {
        replace: false,
        allow_empty: false,
        checked: Arc::new(looked_at(FOLDER)),
    };
    assert_eq!(run(&asks), &import);
}

/// A tick is for what somebody saw when they made it.
#[test]
fn a_tick_does_not_go_over_to_the_next_check() {
    let ticked = || {
        let mut flow = Flow::checked(on_server(7));
        flow.press(Press::Tick(Tick::Files, true));
        flow
    };
    let needs_it = |mut flow: Flow| {
        flow.end(JobKind::ImportDryRun, on_server(8));
        assert!(!flow.view().offers(Press::Import));
    };
    let mut flow = ticked();
    flow.now_ms = NOW + MINUTE;
    let asks = flow.put(Input::Opened);
    flow.folder(&asks, FOLDER, BackupFolder::Missing);
    let asks = flow.press(Press::NewBackup);
    flow.answer(&asks);
    flow.make_backup(NOW);
    needs_it(flow);
    // Another backup in the same folder.
    let mut flow = ticked();
    let asks = flow.put(Input::Opened);
    flow.folder(&asks, FOLDER, complete(MADE + MINUTE));
    flow.press(Press::Check);
    needs_it(flow);
}

/// The answer of its start got lost, so the old tick came back. The check runs all the same.
#[test]
fn a_tick_does_not_come_back_with_a_lost_start() {
    let mut flow = Flow::checked(on_server(7));
    flow.press(Press::Tick(Tick::Files, true));
    let asks = flow.press(Press::Import);
    let why = notedown_app_core::import_job::BACKUP_CHANGED;
    refuse(&mut flow, &asks, why);
    let asks = flow.press(Press::Check);
    let asks = loses(&mut flow, &asks[0]);
    let look = asks.iter().find_map(|ask| match ask {
        Command::ReadJob(turn) => Some(*turn),
        _ => None,
    });
    let runs = Some(JobKind::ImportDryRun);
    flow.put(Input::Reply(Reply::Job(look.unwrap(), runs)));
    flow.end(JobKind::ImportDryRun, on_server(8));
    assert!(flow.row("Replace").ends_with("[Replace=false]"));
    assert!(!flow.view().offers(Press::Import));
}

#[test]
fn a_check_never_replaces() {
    let mut flow = Flow::again();
    flow.now_ms = NOW + MINUTE;
    flow.make_backup(NOW);
    // It is one command without any choice.
    assert_eq!(flow.state.job(), Some(JobKind::ImportDryRun));
    assert_eq!(flow.rows(), ["Review: Checking the backup."]);
}

#[test]
fn without_a_result_the_backup_is_checked_first() {
    let mut flow = Flow::with(complete(MADE));
    let row = "Review: Check the backup before the import. [*Check the backup] [Make a new backup]";
    assert_eq!(flow.rows(), [row]);
    assert_eq!(names(&flow.put(Input::Press(Press::Import))), NOTHING);
    assert_eq!(names(&flow.press(Press::Check)), ["CheckBackup"]);
    flow.fail(JobKind::ImportDryRun, "no permission");
    let row = "!Review: no permission [*Check the backup] [Make a new backup]";
    assert_eq!(flow.rows(), [row]);
    // An answer that nobody can read is no result.
    flow.press(Press::Check);
    flow.end(JobKind::ImportDryRun, json!({"later": 1}));
    assert!(flow.rows()[0].starts_with("!Review: "));
    assert!(!flow.view().offers(Press::Import));
}

// The other stages.

#[test]
fn the_address_has_its_rows() {
    let mut flow = Flow::new();
    let address = "Supernote address: On the Supernote, open Settings, then Browse & Access, and \
                   turn it on. Enter the address it shows. [address]";
    let folder = "Backup folder: ~/supernote-backup-2026-12-13-2 [Choose...]";
    let copies = "Backup: Notedown copies every file of the Supernote into the folder.";
    // The reason stands in the row while the button is off.
    let make = |off: &str| match off {
        "" => format!("{copies} [*Make a backup]"),
        why => format!("Backup: {why} [*Make a backup off: {why}]"),
    };
    let missing = make("Enter the address of the Supernote first.");
    assert_eq!(flow.rows(), [address, folder, &missing]);
    flow.put(Input::Address("  ".to_owned()));
    assert_eq!(flow.rows()[2], missing);
    assert_eq!(names(&flow.put(Input::Press(Press::MakeBackup))), NOTHING);
    flow.put(Input::Address(ADDRESS.to_owned()));
    assert_eq!(flow.rows()[2], make(""));
    let keep_off = "Do not write on the Supernote until the first sync in step 6 is done.";
    assert_eq!(flow.view().warnings, [keep_off]);
    // The dialog begins at the folder that is there.
    let asks = flow.press(Press::ChooseFolder);
    let begins = Command::ChooseFolder(Some(SECOND.into()));
    assert_eq!(asks, [begins]);
    flow.put(Input::FolderChosen("/Volumes/x/backup".into()));
    assert_eq!(
        flow.rows()[1],
        "Backup folder: /Volumes/x/backup [Choose...]"
    );

    // With a folder that holds something else there is a way to a new one.
    let mut flow = Flow::with(BackupFolder::Foreign);
    assert_eq!(flow.state.address(), ADDRESS);
    let folder = "Backup folder: ~/supernote-backup-2026-12-13 [Choose...]";
    assert_eq!(flow.rows()[1], folder);
    let new = format!("New folder: Make the backup into a new, empty folder.{NEW}");
    assert_eq!(flow.rows()[3], new);
    let asks = flow.press(Press::NewBackup);
    assert_eq!(names(&asks), ["FindFolder"]);
    // Until one is found there is nothing to begin with.
    assert_eq!(flow.rows().len(), 3);
    let none = "Backup folder: Choose an empty folder for the backup. [Choose...]";
    assert_eq!(flow.rows()[1], none);
    let off = make("Choose a folder for the backup first.");
    assert_eq!(flow.rows()[2], off);
    flow.answer(&asks);
    assert_eq!(flow.rows()[2], make(""));
}

/// The search for a free folder ends after somebody chose one.
#[test]
fn a_chosen_folder_stays() {
    let mut flow = Flow::with(BackupFolder::Foreign);
    let asks = flow.press(Press::NewBackup);
    flow.put(Input::FolderChosen("/Volumes/x/backup".into()));
    flow.answer(&asks);
    assert_eq!(
        flow.rows()[1],
        "Backup folder: /Volumes/x/backup [Choose...]"
    );
}

#[test]
fn a_backup_counts_its_files_and_can_be_paused() {
    let mut flow = Flow::new();
    let folder = flow.begin_backup();
    assert_eq!(flow.rows(), ["Backing up: Starting the backup. [Pause]"]);
    for (files, bytes, line) in [
        (42, Some(12_345_678), "42 files, 12.3 MB so far"),
        (1, Some(0), "1 file, 0.0 MB so far"),
        (2, None, "2 files, 0.0 MB so far"),
        (1_204, Some(2_345_949_999), "1,204 files, 2.3 GB so far"),
        (3, Some(999_949_999), "3 files, 999.9 MB so far"),
        (3, Some(999_950_000), "3 files, 1.0 GB so far"),
        (3, Some(1_234_567_000_000), "3 files, 1,234.6 GB so far"),
        (3, Some(1_250_000), "3 files, 1.3 MB so far"),
        (3, Some(1_249_999), "3 files, 1.2 MB so far"),
    ] {
        flow.put(Input::Job(progress(JobKind::Backup, |progress| {
            (progress.files, progress.bytes) = (Some(files), bytes);
        })));
        assert_eq!(flow.rows(), [format!("Backing up: {line} [Pause]")]);
    }
    assert_eq!(names(&flow.press(Press::Pause)), ["PauseBackup"]);
    let stops = "Backing up: The backup is stopping. [Pause off: The backup is stopping.]";
    assert_eq!(flow.rows(), [stops]);
    // It was too early to stop it: it can be tried again.
    flow.put(Input::Reply(Reply::Paused(Ok(()))));
    flow.press(Press::Pause);
    let asks = flow.put(Input::Job(JobEvent::Paused {
        kind: JobKind::Backup,
    }));
    assert_eq!(names(&asks), ["ReadFolder"]);
    flow.folder(&asks, &folder, resumable(MADE));
    let paused = "Backup: The backup did not finish. Resume continues it in the same folder. \
                  [*Resume] [Make a new backup]";
    assert_eq!(flow.rows(), [paused]);
    let asks = flow.press(Press::Resume);
    assert_eq!(run(&asks), &Run::Resume);
    flow.answer(&asks);
    // It is still the one that was made here, and goes on to its check.
    let asks = flow.end(JobKind::Backup, json!({"errors": []}));
    let asks = flow.folder(&asks, &folder, complete(MADE));
    assert_eq!(names(&asks), ["CheckBackup"]);
}

#[test]
fn a_pause_that_did_not_work_says_so() {
    let mut flow = Flow::new();
    flow.begin_backup();
    let asks = flow.press(Press::Pause);
    let lost = Answer::Import(match Ask::Import(asks[0].clone()).lost() {
        Answer::Import(reply) => reply,
        _ => panic!(),
    });
    let Answer::Import(reply) = lost else {
        panic!()
    };
    flow.put(Input::Reply(reply));
    assert_eq!(flow.row("Problem"), "!Problem: That did not work.");
    assert!(flow.view().offers(Press::Pause));
}

#[test]
fn a_backup_without_a_saved_address_cannot_go_on() {
    let mut flow = Flow::with(resumable(MADE));
    flow.config.setup.backup_url = None;
    flow.know();
    assert_eq!(names(&flow.press(Press::Resume)), NOTHING);
    let row = "!Problem: Enter the address of the Supernote first.";
    assert_eq!(flow.row("Problem"), row);
    assert_eq!(flow.stage(), Stage::Paused);
    assert!(flow.view().offers(Press::NewBackup));
}

#[test]
fn an_import_says_its_phase() {
    let mut flow = Flow::checked(plan(|_| {}));
    flow.press(Press::Import);
    let line = "Importing: Importing the files. The server is stopped meanwhile.";
    assert_eq!(flow.rows(), [line]);
    for (phase, line) in [
        ("recycling", "Moving 30 files to the recycle bin."),
        ("importing", "Imported 1,100 of 1,340 files."),
        ("verifying", "Checking every file against the backup."),
        ("restarting", "Starting the server again."),
        (
            "something new",
            "Importing the files. The server is stopped meanwhile.",
        ),
    ] {
        flow.put(Input::Job(progress(JobKind::Import, |progress| {
            progress.phase = Some(phase.to_owned());
            progress.files = Some(30);
            (progress.done, progress.total) = (Some(1_100), Some(1_340));
        })));
        assert_eq!(flow.rows(), [format!("Importing: {line}")]);
    }
}

#[test]
fn the_digests_have_their_rows() {
    let mut flow = Flow::with_files();
    let choose = "Digests: Make the Supernote's own backup (Settings, then Backup) and copy the \
                  .snbak file to this Mac. [*Choose the .snbak file...] [My Supernote has no \
                  digests]";
    assert_eq!(flow.rows(), [choose]);
    flow.press(Press::ChooseSnbak);
    let asks = flow.put(Input::SnbakChosen(SNBAK.into()));
    let [Command::UseSnbak(number, _)] = asks[..] else {
        panic!();
    };
    // Only one at a time: the last one that is saved has to be the one that is shown.
    assert!(!flow.view().offers(Press::ChooseSnbak));
    assert!(!flow.view().offers(Press::NoDigests));
    assert_eq!(
        names(&flow.put(Input::SnbakChosen("/other.snbak".into()))),
        NOTHING
    );
    let used = Reply::SnbakUsed(number, Ok((SNBAK.into(), NOW)));
    let asks = flow.put(Input::Reply(used));
    let check = Run::CheckDigests {
        empty: false,
        replace: false,
    };
    assert_eq!(run(&asks), &check);
    flow.answer(&asks);
    assert_eq!(flow.rows(), ["Digests: Checking the .snbak file."]);
    flow.end(JobKind::AppDataDryRun, digests(3));
    assert_eq!(
        flow.rows(),
        [
            "Digests: 4 digests, 1 group and 2 handwritten comments.",
            ": 1 record stays on the Supernote.",
            ": 2 entries are skipped: no imported digest names them.",
            ": Replace clears 3 digest records on the server first.",
            "Import: Until the import is done, the Supernote cannot sync with this server. \
             [*Import the digests] [Choose another file]",
        ]
    );
    let asks = flow.press(Press::ImportDigests);
    let import = Run::ImportDigests {
        empty: false,
        replace: false,
        checked: Arc::new(looked_at(FOLDER)),
    };
    assert_eq!(run(&asks), &import);
    flow.answer(&asks);
    let line = "Importing: Importing the digests. The server is stopped meanwhile.";
    assert_eq!(flow.rows(), [line]);
    flow.fail(JobKind::AppData, "no permission");
    let row = "!Digests: The import of the digests did not finish: no permission [*Try again with \
               Replace] [Choose another file]";
    assert_eq!(flow.rows(), [row]);
    let asks = flow.press(Press::RetryDigests);
    let again = Run::ImportDigests {
        empty: false,
        replace: true,
        checked: Arc::new(looked_at(FOLDER)),
    };
    assert_eq!(run(&asks), &again);
    flow.answer(&asks);
    flow.put(Input::Job(done(JobKind::AppData, false, json!({}), None)));
    assert!(flow.rows()[0].contains("did not finish: it stopped ["));
}

#[test]
fn each_line_about_the_digests_has_its_singular() {
    let lines = |digests: u64, left: usize, alone: usize, skipped: usize, replaced: u64| {
        let mut flow = Flow::with_files();
        flow.choose_snbak(NOW);
        let list = |n| vec!["x"; n];
        flow.end(
            JobKind::AppDataDryRun,
            json!({
                "dryRun": true, "digests": digests, "groups": digests, "marks": digests,
                "leftToDevice": list(left), "withoutGroup": list(alone), "skipped": list(skipped),
                "replaced": replaced,
            }),
        );
        let mut rows = flow.rows();
        rows.pop();
        rows
    };
    assert_eq!(lines(0, 0, 0, 0, 0), ["Digests: No digests."]);
    assert_eq!(
        lines(1, 1, 1, 1, 1),
        [
            "Digests: 1 digest, 1 group and 1 handwritten comment.",
            ": 1 record stays on the Supernote.",
            ": 1 digest keeps no group: its group is not imported.",
            ": 1 entry is skipped: no imported digest names them.",
            ": Replace clears 1 digest record on the server first.",
        ]
    );
    assert_eq!(
        lines(2, 2, 2, 2, 2),
        [
            "Digests: 2 digests, 2 groups and 2 handwritten comments.",
            ": 2 records stay on the Supernote.",
            ": 2 digests keep no group: its group is not imported.",
            ": 2 entries are skipped: no imported digest names them.",
            ": Replace clears 2 digest records on the server first.",
        ]
    );
}

#[test]
fn no_digests_are_a_choice_too() {
    let mut flow = Flow::with_files();
    let asks = flow.press(Press::NoDigests);
    let check = Run::CheckDigests {
        empty: true,
        replace: false,
    };
    assert_eq!(run(&asks), &check);
    flow.answer(&asks);
    // The server has some, so it needs Replace.
    flow.fail(JobKind::AppDataDryRun, "the account holds digests");
    flow.press(Press::Tick(Tick::Digests, true));
    let asks = flow.press(Press::NoDigests);
    let check = Run::CheckDigests {
        empty: true,
        replace: true,
    };
    assert_eq!(run(&asks), &check);
    flow.answer(&asks);
    flow.end(JobKind::AppDataDryRun, digests(3));
    let asks = flow.press(Press::ImportDigests);
    let import = Run::ImportDigests {
        empty: true,
        replace: true,
        checked: Arc::new(looked_at(FOLDER)),
    };
    assert_eq!(run(&asks), &import);
}

/// Whoever goes back to the choice sees no box, so there may be no tick either.
#[test]
fn the_tick_for_the_digests_is_never_hidden() {
    let mut flow = Flow::with_files();
    flow.choose_snbak(NOW);
    flow.fail(JobKind::AppDataDryRun, "the account holds digests");
    flow.press(Press::Tick(Tick::Digests, true));
    // Another file that is too old: the error of the check is gone, the tick is not.
    flow.choose_snbak(NOW - 2 * DAY);
    let row = "Replace: Clear the digests on the server first. [Replace the digests=true]";
    assert_eq!(flow.rows()[1], row);
    flow.choose_snbak(NOW);
    flow.end(JobKind::AppDataDryRun, digests(3));
    flow.press(Press::AnotherSnbak);
    assert_eq!(flow.rows().len(), 1);
    let asks = flow.choose_snbak(NOW);
    let check = Run::CheckDigests {
        empty: false,
        replace: false,
    };
    assert_eq!(run(&asks), &check);
}

#[test]
fn a_file_that_cannot_be_used_says_why() {
    let mut flow = Flow::with_files();
    flow.press(Press::ChooseSnbak);
    let asks = flow.put(Input::SnbakChosen(SNBAK.into()));
    let [Command::UseSnbak(number, _)] = asks[..] else {
        panic!();
    };
    let why = Reply::SnbakUsed(number, Err("no permission".to_owned()));
    assert_eq!(names(&flow.put(Input::Reply(why))), NOTHING);
    assert_eq!(flow.row("Problem"), "!Problem: no permission");
    assert!(flow.view().offers(Press::ChooseSnbak));
}

/// The dialog can be open while the step goes on.
#[test]
fn a_file_counts_only_where_it_is_asked_for() {
    let mut flow = Flow::with(complete(MADE));
    let asks = flow.put(Input::SnbakChosen(SNBAK.into()));
    assert_eq!(names(&asks), NOTHING);
}

// What is remembered: starts, ends, refusals and what comes late.

#[test]
fn a_new_backup_is_saved_begun_and_checked_by_itself() {
    let mut flow = Flow::new();
    let folder = flow.begin_backup();
    assert_eq!(folder, SECOND);
    assert_eq!(flow.stage(), Stage::BackingUp);
    let asks = flow.end(JobKind::Backup, json!({"errors": []}));
    // The check waits for what is in the folder.
    assert_eq!(names(&asks), ["ReadFolder"]);
    let asks = flow.folder(&asks, &folder, complete(MADE));
    assert_eq!(names(&asks), ["CheckBackup"]);
}

/// A sync came while the backup was made.
#[test]
fn a_backup_that_is_already_too_old_is_not_checked() {
    let mut flow = Flow::new();
    let folder = flow.begin_backup();
    flow.sync(NOW);
    let asks = flow.end(JobKind::Backup, json!({"errors": []}));
    assert_eq!(names(&flow.folder(&asks, &folder, complete(MADE))), NOTHING);
    assert_eq!(flow.stage(), Stage::TooOld);
}

#[test]
fn a_refused_backup_leaves_what_was_there() {
    let mut flow = Flow::again();
    flow.put(Input::Address(ADDRESS.to_owned()));
    let asks = flow.press(Press::MakeBackup);
    let why = "The folder holds a finished backup. Choose an empty folder.";
    let refused = Reply::Began(turn(&asks), Err(why.to_owned()));
    let asks = flow.put(Input::Reply(refused));
    assert_eq!(names(&asks), ["ReadJob", "ReadFolder"]);
    // Nothing else can begin before it is known what runs.
    assert_eq!(flow.stage(), Stage::BackingUp);
    flow.answer(&asks);
    flow.folder(&asks, SECOND, complete(MADE));
    assert_eq!(flow.row("Problem"), format!("!Problem: {why}"));
    // It was not made here, so "Import again" does not take it.
    assert_eq!(flow.stage(), Stage::Address);
}

#[test]
fn a_refused_resume_keeps_the_backup() {
    let mut flow = Flow::again();
    let folder = flow.begin_backup();
    let asks = flow.put(Input::Job(JobEvent::Paused {
        kind: JobKind::Backup,
    }));
    flow.folder(&asks, &folder, resumable(MADE));
    let asks = flow.press(Press::Resume);
    let refused = Reply::Began(turn(&asks), Err("Another step is running.".to_owned()));
    let asks = flow.put(Input::Reply(refused));
    flow.answer(&asks);
    flow.folder(&asks, &folder, resumable(MADE));
    assert_eq!(flow.stage(), Stage::Paused);
    let row = "!Problem: Another step is running.";
    assert_eq!(flow.row("Problem"), row);
}

#[test]
fn a_refused_import_does_not_show_as_one_that_runs() {
    let mut flow = Flow::checked(plan(|_| {}));
    let asks = flow.press(Press::Import);
    let why = "The notedown program could not start: gone";
    let refused = Reply::Began(turn(&asks), Err(why.to_owned()));
    let asks = flow.put(Input::Reply(refused));
    assert_eq!(names(&asks), ["ReadJob", "ReadFolder"]);
    // The server starts again, which can come before or after the answer.
    let restarts = || {
        progress(JobKind::Import, |progress| {
            progress.phase = Some("restarting".to_owned());
        })
    };
    flow.put(Input::Job(restarts()));
    flow.answer(&asks);
    assert_eq!(flow.state.job(), None);
    flow.put(Input::Job(restarts()));
    assert_eq!(flow.state.job(), None);
    assert_eq!(flow.row("Problem"), format!("!Problem: {why}"));
    // What was checked is still right.
    assert_eq!(flow.stage(), Stage::Review);
    assert!(flow.view().offers(Press::Import));
    // A real progress shows, as soon as it is known that the job runs.
    flow.runs(JobKind::Import);
    flow.put(Input::Job(progress(JobKind::Import, |progress| {
        progress.phase = Some("importing".to_owned());
        (progress.done, progress.total) = (Some(1), Some(4));
    })));
    assert_eq!(flow.rows()[0], "Importing: Imported 1 of 4 files.");
}

/// Another job ran that the page did not know, and it ends while its answer is on its way.
#[test]
fn no_job_shows_for_ever() {
    let mut flow = Flow::with(complete(MADE));
    let asks = flow.press(Press::Check);
    let begun = turn(&asks);
    let refused = Reply::Began(begun, Err("Another step is running.".to_owned()));
    let asks = flow.put(Input::Reply(refused));
    let asked = turn(&asks);
    let asks = flow.fail(JobKind::Backup, "x");
    assert_eq!(names(&asks), ["ReadFolder"]);
    // The answer is from before that end.
    let late = Reply::Job(asked, Some(JobKind::Backup));
    let asks = flow.put(Input::Reply(late));
    assert_eq!(names(&asks), ["ReadJob"]);
    flow.answer(&asks);
    assert_eq!(flow.state.job(), None);
    // The end of another job says nothing of this backup.
    assert_eq!(flow.stage(), Stage::Review);
}

/// Somebody moved the folder away while the page was open.
#[test]
fn a_check_that_does_not_work_looks_at_the_folder_again() {
    let mut flow = Flow::with(complete(MADE));
    let asks = flow.press(Press::Check);
    let refused = Reply::Began(
        turn(&asks),
        Err("Choose the backup folder first.".to_owned()),
    );
    let asks = flow.put(Input::Reply(refused));
    flow.answer(&asks);
    flow.folder(&asks, FOLDER, BackupFolder::Missing);
    assert_eq!(flow.stage(), Stage::Address);

    let mut flow = Flow::with(complete(MADE));
    let asks = flow.press(Press::Check);
    flow.answer(&asks);
    let asks = flow.fail(JobKind::ImportDryRun, "gone");
    flow.folder(&asks, FOLDER, BackupFolder::Missing);
    assert_eq!(flow.stage(), Stage::Address);
}

/// A late answer about an earlier start changes nothing of the job that runs now.
#[test]
fn a_late_answer_does_not_touch_the_next_job() {
    let mut flow = Flow::with(complete(MADE));
    let asks = flow.press(Press::Check);
    let first = turn(&asks);
    flow.end(JobKind::ImportDryRun, plan(|_| {}));
    let asks = flow.press(Press::Import);
    assert_ne!(turn(&asks), first);
    flow.put(Input::Reply(Reply::Began(first, Ok(()))));
    // The import is still only asked for. Its own answer comes, and a look from before it says nothing.
    let asks = flow.put(Input::Opened);
    assert_eq!(names(&asks), ["ReadFolder", "ReadSnbak", "ReadJob"]);
    flow.put(Input::Reply(Reply::Job(turn(&asks), None)));
    flow.put(Input::Reply(Reply::Began(first, Err("late".to_owned()))));
    assert!(!flow.state.has_problem());
    assert_eq!(flow.state.job(), Some(JobKind::Import));
}

/// The page opened, and somebody began a job before the look for one came back.
#[test]
fn a_look_from_before_the_start_does_not_end_the_job() {
    let mut flow = Flow::with(complete(MADE));
    let looks = flow.put(Input::Opened);
    let asks = flow.press(Press::Check);
    let late = flow.put(Input::Reply(Reply::Job(turn(&looks), None)));
    assert_eq!(names(&late), NOTHING);
    assert_eq!(flow.state.job(), Some(JobKind::ImportDryRun));
    flow.answer(&asks);
    flow.put(Input::Reply(Reply::Job(turn(&looks), None)));
    assert_eq!(flow.state.job(), Some(JobKind::ImportDryRun));
}

/// The call broke after the job had begun.
#[test]
fn a_job_whose_answer_was_lost_is_found() {
    let mut flow = Flow::with(complete(MADE));
    let asks = flow.press(Press::Check);
    let Answer::Import(lost) = Ask::Import(asks[0].clone()).lost() else {
        panic!();
    };
    let asks = flow.put(Input::Reply(lost));
    let runs = Reply::Job(turn(&asks), Some(JobKind::ImportDryRun));
    flow.put(Input::Reply(runs));
    assert_eq!(flow.state.job(), Some(JobKind::ImportDryRun));
    flow.end(JobKind::ImportDryRun, plan(|_| {}));
    assert!(flow.view().offers(Press::Import));
}

#[test]
fn the_page_that_opens_finds_the_job_that_runs() {
    let mut flow = Flow::closed();
    // Before that nobody follows a job.
    flow.put(Input::Job(progress(JobKind::Backup, |_| {})));
    assert_eq!(flow.state.job(), None);
    flow.config.setup.backup_dir = Some(FOLDER.into());
    flow.know();
    let asks = flow.put(Input::Opened);
    assert_eq!(names(&asks), ["ReadFolder", "ReadSnbak", "ReadJob"]);
    let runs = Reply::Job(turn(&asks), Some(JobKind::Backup));
    flow.put(Input::Reply(runs));
    flow.folder(&asks, FOLDER, resumable(MADE));
    assert_eq!(flow.stage(), Stage::BackingUp);
    let asks = flow.end(JobKind::Backup, json!({"errors": []}));
    let asks = flow.folder(&asks, FOLDER, complete(MADE));
    assert_eq!(names(&asks), ["CheckBackup"]);
}

/// Quit and open again, in each stage that is on the disk.
#[test]
fn after_a_restart_it_goes_on_where_it_was() {
    assert_eq!(Flow::with(resumable(MADE)).stage(), Stage::Paused);
    // A check, an import that was stopped or one that failed: the backup is checked again.
    let mut flow = Flow::with(complete(MADE));
    assert_eq!(flow.stage(), Stage::Review);
    assert!(!flow.view().offers(Press::Import));
    // The server has a part of the files now.
    flow.press(Press::Check);
    flow.end(JobKind::ImportDryRun, on_server(60));
    assert!(flow.state.files_on_server());
    assert!(!flow.view().offers(Press::Import));

    // With the files there, and the saved .snbak: it has to be checked again too.
    let opened = |ms| {
        let mut flow = Flow::with(complete(MADE));
        flow.imported(true, false);
        flow.put(Input::Clock(NOW));
        let asks = flow.put(Input::Opened);
        let number = asks.iter().find_map(|ask| match ask {
            Command::ReadSnbak(number) => Some(*number),
            _ => None,
        });
        let found = Some((PathBuf::from(SNBAK), ms));
        flow.put(Input::Reply(Reply::Snbak(number.unwrap(), found)));
        flow
    };
    let flow = opened(NOW - HOUR);
    assert_eq!(flow.stage(), Stage::Digests);
    assert!(flow.rows()[0].starts_with("Digests: Make the Supernote's own backup"));
    let flow = opened(NOW - 2 * DAY);
    assert!(flow.rows()[0].starts_with("!Digests: This .snbak file is older than 24 hours."));
    let mut flow = opened(NOW);
    flow.imported(true, true);
    assert_eq!(flow.stage(), Stage::Done);
}

#[test]
fn the_page_that_opens_again_keeps_what_was_done() {
    let mut flow = Flow::checked(on_server(7));
    flow.press(Press::Tick(Tick::Files, true));
    let asks = flow.put(Input::Opened);
    flow.answer(&asks);
    flow.folder(&asks, FOLDER, complete(MADE));
    assert!(flow.view().offers(Press::Import));
    // What was typed and not used is gone.
    let mut flow = Flow::new();
    flow.put(Input::Address("typed".to_owned()));
    flow.put(Input::Opened);
    assert_eq!(flow.state.address(), "");
}

#[test]
fn only_the_newest_read_of_the_folder_counts() {
    let mut flow = Flow::with(complete(MADE));
    let old = flow.put(Input::Opened);
    let new = flow.put(Input::Opened);
    flow.folder(&new, FOLDER, BackupFolder::Missing);
    flow.folder(&old, FOLDER, complete(MADE));
    assert_eq!(flow.stage(), Stage::Address);
    // A new backup begins: what was read before it says nothing of it.
    let old = flow.put(Input::Opened);
    let folder = flow.begin_backup();
    flow.folder(&old, FOLDER, complete(MADE));
    let asks = flow.put(Input::Job(JobEvent::Paused {
        kind: JobKind::Backup,
    }));
    flow.folder(&asks, &folder, resumable(NOW));
    assert_eq!(flow.stage(), Stage::Paused);
}

#[test]
fn a_folder_that_is_not_read_says_so() {
    let mut flow = Flow::with(complete(MADE));
    let asks = flow.put(Input::Opened);
    let asks = loses(&mut flow, &asks[0]);
    assert!(!flow.state.has_problem(), "it looks once more");
    loses(&mut flow, &asks[0]);
    assert_eq!(flow.row("Problem"), "!Problem: That did not work.");
    // What was known stays.
    assert_eq!(flow.stage(), Stage::Review);
}

/// The core imports into the account that is logged in now, not into the one that was checked.
#[test]
fn another_account_or_folder_starts_anew() {
    let changes: [fn(&mut AppConfig); 3] = [
        |config| config.account = Some("ben".to_owned()),
        |config| config.data_dir = "/Users/mia/other".into(),
        |config| config.account = None,
    ];
    for change in changes {
        let mut flow = Flow::checked(plan(|_| {}));
        flow.sync(MADE - HOUR);
        change(&mut flow.config);
        flow.status.device.last_sync_ms = None;
        let asks = flow.know();
        assert_eq!(names(&asks), ["ReadFolder", "ReadSnbak"]);
        assert!(!flow.view().offers(Press::Import));
        assert!(flow.view().offers(Press::Check));
        // A check that began for the other one says nothing of this one.
        let mut flow = Flow::with(complete(MADE));
        flow.press(Press::Check);
        change(&mut flow.config);
        flow.know();
        assert_eq!(flow.stage(), Stage::Review);
        assert_eq!(
            names(&flow.end(JobKind::ImportDryRun, plan(|_| {}))),
            ["ReadFolder"]
        );
        assert!(!flow.view().offers(Press::Import));
    }
    // A sync of the other account is none of this one.
    let mut flow = Flow::with(complete(MADE));
    flow.sync(NOW);
    assert_eq!(flow.stage(), Stage::TooOld);
    flow.config.account = Some("ben".to_owned());
    flow.status.device.last_sync_ms = None;
    flow.know();
    assert_eq!(flow.stage(), Stage::Review);
    // What was imported for the other one is not there for this one.
    let mut flow = Flow::checked(plan(|_| {}));
    let asks = flow.press(Press::Import);
    flow.answer(&asks);
    flow.end(JobKind::Import, json!({}));
    assert_eq!(flow.stage(), Stage::Digests);
    flow.config.account = Some("ben".to_owned());
    flow.imported(false, false);
    assert_eq!(flow.stage(), Stage::Review);
    // "Import again" was for the other one too.
    let mut flow = Flow::again();
    flow.config.account = Some("ben".to_owned());
    flow.know();
    assert!(!flow.state.again_runs());
}

/// The file that was being saved for another account is not checked for this one.
#[test]
fn a_file_for_another_account_is_not_checked() {
    let mut flow = Flow::with_files();
    flow.press(Press::ChooseSnbak);
    let asks = flow.put(Input::SnbakChosen(SNBAK.into()));
    let [Command::UseSnbak(number, _)] = asks[..] else {
        panic!();
    };
    flow.config.account = Some("ben".to_owned());
    flow.know();
    let used = Reply::SnbakUsed(number, Ok((SNBAK.into(), NOW)));
    assert_eq!(names(&flow.put(Input::Reply(used))), NOTHING);
    assert!(flow.view().offers(Press::ChooseSnbak));
}

/// E80 needs to know whether something ended, also when the result was used up.
#[test]
fn a_job_that_ended_is_remembered() {
    let mut flow = Flow::with(complete(MADE));
    assert!(!flow.state.has_result());
    flow.press(Press::Check);
    assert!(!flow.state.has_result());
    flow.end(JobKind::ImportDryRun, plan(|_| {}));
    assert!(flow.state.has_result());
    let asks = flow.press(Press::Import);
    let refused = Reply::Began(turn(&asks), Err("no".to_owned()));
    let asks = flow.put(Input::Reply(refused));
    flow.answer(&asks);
    assert!(flow.state.has_result());
}

// The clock.

#[test]
fn the_clock_runs_only_while_something_can_become_too_old() {
    let wait = |flow: &Flow| flow.state.next_ms(&Utc);
    assert_eq!(wait(&Flow::new()), None);
    let mut flow = Flow::with(complete(MADE));
    // Somebody can set the clock of the Mac, so it looks at least this often.
    assert_eq!(wait(&flow), Some(30_000));
    flow.now_ms = MADE + DAY;
    flow.put(Input::Clock(flow.now_ms));
    assert_eq!(wait(&flow), Some(1));
    flow.now_ms += 1;
    flow.put(Input::Clock(flow.now_ms));
    assert_eq!(wait(&flow), None);
    // "today" ends at midnight.
    flow.now_ms = NOW / DAY * DAY + DAY - 4_000;
    flow.put(Input::Clock(flow.now_ms));
    assert_eq!(wait(&flow), Some(4_000));
    for (flow, waits) in [
        (Flow::with(resumable(MADE)), true),
        (backup_failed(complete(MADE), json!([])), true),
        (import_failed(plan(|_| {})), true),
        (Flow::with_files(), false),
        (Flow::with_digests(), true),
        (Flow::with(BackupFolder::Foreign), false),
    ] {
        assert_eq!(wait(&flow).is_some(), waits);
    }
    let mut flow = Flow::with_digests();
    flow.press(Press::ImportDigests);
    flow.fail(JobKind::AppData, "x");
    assert!(wait(&flow).is_some());
    flow.imported(true, true);
    assert_eq!(wait(&flow), None);
}

/// The focus goes to no other one by itself: a second Return begins nothing and forgets nothing.
#[test]
fn a_press_that_starts_something_is_known() {
    let tick = Press::Tick(Tick::Files, true);
    for press in [Press::ChooseFolder, Press::ChooseSnbak, tick] {
        assert!(press.is_harmless(), "{press:?}");
    }
    for press in [
        Press::MakeBackup,
        Press::NewBackup,
        Press::Pause,
        Press::Resume,
        Press::Check,
        Press::Import,
        Press::RetryImport,
        Press::NoDigests,
        Press::ImportDigests,
        Press::RetryDigests,
        Press::AnotherSnbak,
        Press::Again,
        Press::Leave,
    ] {
        assert!(!press.is_harmless(), "{press:?}");
    }
}

/// The line of the step says what stopped, so it does not begin from the start again.
#[test]
fn what_stopped_has_its_own_line() {
    let backup_failed = |holds| {
        let mut flow = Flow::new();
        let folder = flow.begin_backup();
        let asks = flow.fail(JobKind::Backup, "the disk is full");
        flow.folder(&asks, &folder, holds);
        flow.state.stopped()
    };
    let backup = Some("The backup did not work. Try again.");
    assert_eq!(backup_failed(BackupFolder::Missing), backup);
    assert_eq!(backup_failed(resumable(NOW)), backup);
    assert_eq!(
        Flow::with(resumable(MADE)).state.stopped(),
        Some("The backup did not finish. Resume it.")
    );
    assert_eq!(
        Flow::with(complete(NOW - 2 * DAY)).state.stopped(),
        Some("This backup cannot be imported any more. Make a new one.")
    );
    assert_eq!(
        import_failed(plan(|_| {})).state.stopped(),
        Some("The import did not finish. Try again.")
    );
    let mut flow = Flow::with(complete(MADE));
    flow.press(Press::Check);
    flow.fail(JobKind::ImportDryRun, "x");
    assert_eq!(
        flow.state.stopped(),
        Some("The check of the backup did not work. Try again.")
    );
    let mut flow = Flow::with_digests();
    assert_eq!(flow.state.stopped(), None);
    flow.press(Press::ImportDigests);
    assert_eq!(flow.state.stopped(), None, "it runs");
    flow.fail(JobKind::AppData, "x");
    assert_eq!(
        flow.state.stopped(),
        Some("The import of the digests did not finish. Try again.")
    );
    for flow in [Flow::new(), Flow::checked(plan(|_| {})), Flow::with_files()] {
        assert_eq!(flow.state.stopped(), None);
    }
}

// What comes from outside.

#[test]
fn names_and_errors_stay_in_one_line_and_out_of_logs() {
    let found = plan(|plan| {
        plan["folders"][0]["source"] = "No\nte\u{202e}".into();
        plan["errors"] = json!(["a\nb"]);
    });
    let flow = Flow::checked(found);
    assert_eq!(flow.rows()[1], ": No te: 120 files, 340.2 MB");
    assert_eq!(flow.rows()[3], "!: Error: a b");
    let text = format!("{:?} {:?}", flow.state, flow.view());
    assert_eq!(text, "ImportState(..) View(..)");
    let view = flow.view();
    assert!(view.texts().any(|text| text.starts_with("No te")));
    let reply = Reply::SnbakUsed(1, Ok((SNBAK.into(), 1)));
    assert_eq!(Answer::Import(reply).texts(), [SNBAK]);
}

/// A number stays with its word.
#[test]
fn a_count_does_not_break() {
    let flow = Flow::checked(plan(|_| {}));
    let view = flow.view();
    let (line, _) = &view.rows[0].list[0];
    assert_eq!(line, "Note: 120\u{a0}files, 340.2\u{a0}MB");
}

// What the review of the first version found.

const UNHEARD: &str = "Notedown did not hear how it ended.";

/// The files were imported in an earlier run of the app. While the digests are imported and the server
/// starts again, nobody says so.
#[test]
fn files_of_an_earlier_run_are_not_offered_again_while_the_server_is_off() {
    for ends_well in [true, false] {
        let mut flow = Flow::with(complete(MADE));
        flow.imported(true, false);
        flow.choose_snbak(NOW - HOUR);
        flow.end(JobKind::AppDataDryRun, digests(0));
        flow.press(Press::ImportDigests);
        flow.status.account = None;
        flow.know();
        let stage = match ends_well {
            true => {
                flow.end(JobKind::AppData, digests(0));
                Stage::Done
            }
            false => {
                flow.fail(JobKind::AppData, "x");
                Stage::DigestsFailed
            }
        };
        assert_eq!(flow.stage(), stage);
    }
    // Another account has its own files.
    let mut flow = Flow::with_files();
    flow.config.account = Some("ben".to_owned());
    flow.status.account = None;
    flow.know();
    assert_eq!(flow.stage(), Stage::Address);
}

fn refuse(flow: &mut Flow, asks: &[Command], why: &str) {
    let refused = Reply::Began(turn(asks), Err(why.to_owned()));
    let asks = flow.put(Input::Reply(refused));
    flow.answer(&asks);
    if names(&asks).contains(&"ReadFolder".to_owned()) {
        flow.folder(&asks, FOLDER, complete(MADE));
    }
}

/// Else the page would offer an import without Replace over half of the files.
#[test]
fn a_try_that_is_refused_keeps_the_failure() {
    let why = "Notedown is still starting or changing the server. Try again in a moment.";
    let mut flow = Flow::checked(plan(|_| {}));
    flow.press(Press::Import);
    let asks = flow.fail(JobKind::Import, "The disk is full.");
    flow.folder(&asks, FOLDER, complete(MADE));
    let before = flow.rows();
    let asks = flow.press(Press::RetryImport);
    refuse(&mut flow, &asks, why);
    assert_eq!(flow.stage(), Stage::ImportFailed);
    assert_eq!(flow.row("Problem"), format!("!Problem: {why}"));
    assert_eq!(flow.rows()[..before.len()], before);

    let mut flow = Flow::with_digests();
    flow.press(Press::ImportDigests);
    flow.fail(JobKind::AppData, "The disk is full.");
    let asks = flow.press(Press::RetryDigests);
    refuse(&mut flow, &asks, why);
    assert_eq!(flow.stage(), Stage::DigestsFailed);

    // The error of a check and what a backup could not copy are still there too.
    let mut flow = Flow::with(complete(MADE));
    flow.press(Press::Check);
    let asks = flow.fail(JobKind::ImportDryRun, "The disk is gone.");
    flow.folder(&asks, FOLDER, complete(MADE));
    let asks = flow.press(Press::Check);
    refuse(&mut flow, &asks, why);
    assert!(flow.row("Review").contains("The disk is gone."));
    let mut flow = Flow::with(resumable(MADE));
    flow.press(Press::Resume);
    let asks = flow.fail(JobKind::Backup, "no answer");
    flow.folder(&asks, FOLDER, resumable(MADE));
    let asks = flow.press(Press::Resume);
    let refused = Reply::Began(turn(&asks), Err(why.to_owned()));
    let asks = flow.put(Input::Reply(refused));
    flow.answer(&asks);
    flow.folder(&asks, FOLDER, resumable(MADE));
    assert_eq!(flow.stage(), Stage::BackupFailed);
    // One that begins starts anew.
    let asks = flow.press(Press::Resume);
    flow.answer(&asks);
    flow.put(Input::Job(JobEvent::Paused {
        kind: JobKind::Backup,
    }));
    assert_eq!(flow.stage(), Stage::Paused);
}

/// The core compares it with what is there when the import starts.
#[test]
fn an_import_says_what_was_checked() {
    let checked = Arc::new(looked_at("/somewhere/else"));
    let ends = |kind, json| {
        JobEvent::Done(JobResult {
            kind,
            ok: true,
            json,
            checked: Some(checked.clone()),
        })
    };
    let mut flow = Flow::with(complete(MADE));
    flow.press(Press::Check);
    flow.put(Input::Job(ends(JobKind::ImportDryRun, plan(|_| {}))));
    let asks = flow.press(Press::Import);
    assert!(matches!(run(&asks), Run::Import { checked: own, .. } if *own == checked));
    flow.fail(JobKind::Import, "x");
    let asks = flow.press(Press::RetryImport);
    assert!(matches!(run(&asks), Run::Import { checked: own, .. } if *own == checked));

    let mut flow = Flow::with_files();
    flow.choose_snbak(NOW - HOUR);
    flow.put(Input::Job(ends(JobKind::AppDataDryRun, digests(0))));
    let asks = flow.press(Press::ImportDigests);
    assert!(matches!(run(&asks), Run::ImportDigests { checked: own, .. } if *own == checked));
    flow.fail(JobKind::AppData, "x");
    let asks = flow.press(Press::RetryDigests);
    assert!(matches!(run(&asks), Run::ImportDigests { checked: own, .. } if *own == checked));
}

/// The old check offers nothing any more.
#[test]
fn a_backup_that_changed_has_to_be_checked_again() {
    for has_failed in [false, true] {
        let mut flow = Flow::checked(on_server(3));
        flow.press(Press::Tick(Tick::Files, true));
        let mut asks = flow.press(Press::Import);
        if has_failed {
            flow.answer(&asks);
            flow.fail(JobKind::Import, "x");
            asks = flow.press(Press::RetryImport);
        }
        refuse(&mut flow, &asks, BACKUP_CHANGED);
        assert!(flow.row("Problem").contains("Check it again."));
        assert!(!flow.view().offers(Press::Import) && !flow.view().offers(Press::RetryImport));
        flow.press(Press::Check);
        flow.end(JobKind::ImportDryRun, on_server(3));
        assert!(!flow.view().offers(Press::Import), "the box has no tick");
    }
    for has_failed in [false, true] {
        let mut flow = Flow::with_digests();
        let mut asks = flow.press(Press::ImportDigests);
        if has_failed {
            flow.answer(&asks);
            flow.fail(JobKind::AppData, "x");
            asks = flow.press(Press::RetryDigests);
        }
        refuse(&mut flow, &asks, SNBAK_CHANGED);
        assert_eq!(flow.stage(), Stage::Digests);
        assert!(flow.row("Problem").contains("Choose it again."));
        assert!(flow.view().offers(Press::ChooseSnbak));
    }
}

/// The core reads the output of a program that is gone for a moment longer.
#[test]
fn a_progress_after_the_end_begins_no_job() {
    let mut flow = Flow::new();
    let folder = flow.begin_backup();
    let late = || progress(JobKind::Backup, |progress| progress.files = Some(3));
    let asks = flow.end(JobKind::Backup, json!({"errors": [], "stale": []}));
    let looks = flow.put(Input::Job(late()));
    assert_eq!(names(&looks), ["ReadJob"]);
    assert_eq!(flow.state.job(), None);
    // One look is enough for many of them.
    assert_eq!(names(&flow.put(Input::Job(late()))), NOTHING);
    let checks = flow.folder(&asks, &folder, complete(NOW));
    assert_eq!(names(&checks), ["CheckBackup"]);
    let more = flow.put(Input::Reply(Reply::Job(turn(&looks), None)));
    assert_eq!(names(&more), NOTHING);
    // The check runs, and another late one does not take its place.
    flow.answer(&checks);
    let looks = flow.put(Input::Job(late()));
    assert_eq!(names(&looks), ["ReadJob"]);
    assert_eq!(flow.state.job(), Some(JobKind::ImportDryRun));
    let runs = Reply::Job(turn(&looks), Some(JobKind::ImportDryRun));
    flow.put(Input::Reply(runs));
    flow.end(JobKind::ImportDryRun, plan(|_| {}));
    assert!(flow.view().offers(Press::Import));
}

/// Opens the page again and says that no job runs.
fn hears_of_no_job(flow: &mut Flow) {
    let asks = flow.put(Input::Opened);
    let looks = flow.put(Input::Reply(Reply::Job(turn(&asks), None)));
    assert_eq!(names(&looks), ["ReadFolder"]);
    flow.folder(&looks, FOLDER, complete(MADE));
}

#[test]
fn a_job_whose_end_was_lost_does_not_show_for_ever() {
    let mut flow = Flow::checked(plan(|_| {}));
    let asks = flow.press(Press::Import);
    flow.answer(&asks);
    // A read that did not work says nothing.
    let asks = flow.put(Input::Opened);
    loses(&mut flow, &Command::ReadJob(turn(&asks)));
    assert_eq!(flow.stage(), Stage::Importing);
    hears_of_no_job(&mut flow);
    // Nobody knows how many files are there now, so only Replace is right.
    assert_eq!(flow.stage(), Stage::ImportFailed);
    assert!(flow.row("Import").contains(UNHEARD));
    assert!(flow.view().offers(Press::RetryImport));
    // The end comes after all.
    flow.end(JobKind::Import, json!({}));
    assert_eq!(flow.stage(), Stage::Digests);

    // It was for another account.
    let mut flow = Flow::checked(plan(|_| {}));
    let asks = flow.press(Press::Import);
    flow.answer(&asks);
    flow.config.account = Some("ben".to_owned());
    flow.imported(false, false);
    hears_of_no_job(&mut flow);
    assert_eq!(flow.stage(), Stage::Review);
    flow.end(JobKind::Import, json!({}));
    assert_eq!(flow.stage(), Stage::Review);

    let mut flow = Flow::with_digests();
    let asks = flow.press(Press::ImportDigests);
    flow.answer(&asks);
    hears_of_no_job(&mut flow);
    assert_eq!(flow.stage(), Stage::DigestsFailed);
    for (press, stage) in [
        (Press::Check, Stage::Review),
        (Press::NewBackup, Stage::BackupFailed),
    ] {
        let mut flow = Flow::with(complete(MADE));
        let asks = match press {
            Press::Check => flow.press(press),
            _ => {
                flow.press(press);
                flow.put(Input::FolderChosen(FOLDER.into()));
                flow.put(Input::Address(ADDRESS.to_owned()));
                flow.press(Press::MakeBackup)
            }
        };
        flow.answer(&asks);
        hears_of_no_job(&mut flow);
        assert_eq!(flow.stage(), stage);
        assert!(flow.rows().iter().any(|row| row.contains(UNHEARD)));
    }
}

/// A look from before the answer of the start says "no job".
#[test]
fn a_look_from_before_the_job_began_does_not_end_it() {
    let mut flow = Flow::with(complete(MADE));
    let begins = flow.press(Press::Check);
    let looks = flow.put(Input::Opened);
    flow.answer(&begins);
    flow.put(Input::Reply(Reply::Job(turn(&looks), None)));
    assert_eq!(flow.state.job(), Some(JobKind::ImportDryRun));
}

/// Somebody looks at the page all the time, so it never opens again.
#[test]
fn a_job_without_a_word_is_asked_for() {
    let mut flow = Flow::checked(plan(|_| {}));
    let asks = flow.press(Press::Import);
    flow.answer(&asks);
    let tick = |flow: &mut Flow, ms: u64| {
        flow.now_ms += ms;
        let now_ms = flow.now_ms;
        names(&flow.put(Input::Tick(now_ms)))
    };
    assert_eq!(flow.state.next_ms(&Utc), Some(30_000));
    assert_eq!(tick(&mut flow, 29_000), NOTHING);
    flow.put(Input::Job(progress(JobKind::Import, |progress| {
        progress.done = Some(1);
    })));
    assert_eq!(tick(&mut flow, 29_000), NOTHING);
    assert_eq!(flow.state.next_ms(&Utc), Some(1_000));
    assert_eq!(tick(&mut flow, 1_000), ["ReadJob"]);
    // It waits for the answer, and the next look has its time again.
    assert_eq!(tick(&mut flow, 1_000), NOTHING);
    assert_eq!(flow.state.next_ms(&Utc), Some(29_000));
}

/// The folder became another backup while its check ran.
#[test]
fn a_check_counts_only_for_the_backup_that_it_read() {
    let mut flow = Flow::with(complete(MADE));
    let asks = flow.press(Press::Check);
    flow.answer(&asks);
    let looks = flow.put(Input::Opened);
    let runs = Reply::Job(turn(&looks), Some(JobKind::ImportDryRun));
    flow.put(Input::Reply(runs));
    flow.folder(&looks, FOLDER, complete(MADE + MINUTE));
    flow.end(JobKind::ImportDryRun, plan(|_| {}));
    assert_eq!(flow.stage(), Stage::Review);
    assert!(!flow.view().offers(Press::Import));
    assert!(flow.view().offers(Press::Check));
}

#[test]
fn digests_with_an_error_in_their_check_are_not_offered() {
    let mut flow = Flow::with_files();
    flow.choose_snbak(NOW - HOUR);
    let event = done(
        JobKind::AppDataDryRun,
        false,
        digests(0),
        Some("a bad page"),
    );
    flow.put(Input::Job(event));
    assert_eq!(flow.stage(), Stage::Digests);
    assert_eq!(
        flow.row("Digests").split(" [").next(),
        Some("!Digests: a bad page")
    );
}

#[test]
fn a_file_of_digests_waits_while_another_job_runs() {
    let mut flow = Flow::with_files();
    flow.press(Press::ChooseSnbak);
    let asks = flow.put(Input::SnbakChosen(SNBAK.into()));
    let [Command::UseSnbak(number, file)] = &asks[..] else {
        panic!("{asks:?}");
    };
    flow.runs(JobKind::Backup);
    let used = Reply::SnbakUsed(*number, Ok((file.clone(), NOW - HOUR)));
    assert_eq!(names(&flow.put(Input::Reply(used))), NOTHING);
    assert_eq!(flow.state.job(), Some(JobKind::Backup));
}

/// "Import again" takes only a backup that was made for it.
#[test]
fn a_backup_in_another_folder_was_not_made_here() {
    let mut flow = Flow::again();
    let folder = flow.begin_backup();
    assert_eq!(folder, SECOND);
    let asks = flow.end(JobKind::Backup, json!({"errors": [], "stale": []}));
    let asks = flow.folder(&asks, FOLDER, complete(NOW));
    assert_eq!(names(&asks), NOTHING);
    assert_eq!(flow.stage(), Stage::Address);
}

#[test]
fn a_pause_that_worked_takes_no_problem_away() {
    let mut flow = Flow::new();
    flow.begin_backup();
    flow.press(Press::Pause);
    let mut asks = flow.put(Input::Opened);
    for _ in 0..2 {
        asks = loses(&mut flow, &asks[0]);
    }
    assert_eq!(flow.row("Problem"), "!Problem: That did not work.");
    flow.put(Input::Reply(Reply::Paused(Ok(()))));
    assert_eq!(flow.row("Problem"), "!Problem: That did not work.");
}

/// The page opened again with the saved folder. The free one of the look before comes too late.
#[test]
fn a_late_free_folder_does_not_replace_the_saved_one() {
    let mut flow = Flow::closed();
    let old = flow.put(Input::Opened);
    let find = old.iter().find_map(|ask| match ask {
        Command::FindFolder(number) => Some(*number),
        _ => None,
    });
    flow.config.setup.backup_dir = Some(FOLDER.into());
    flow.know();
    flow.put(Input::Opened);
    flow.put(Input::Reply(Reply::Found(
        find.unwrap(),
        Some(SECOND.into()),
    )));
    let row = flow.row("Backup folder");
    assert!(row.contains(FOLDER.trim_start_matches("/Users/mia")));
    assert!(
        !row.contains(SECOND.trim_start_matches("/Users/mia")),
        "{row}"
    );
}

/// The call broke, or the system gave no thread.
fn loses(flow: &mut Flow, ask: &Command) -> Vec<Command> {
    let Answer::Import(lost) = Ask::Import(ask.clone()).lost() else {
        panic!();
    };
    flow.put(Input::Reply(lost))
}

/// The backup is there, only the look at its folder got lost.
#[test]
fn a_lost_look_at_the_folder_is_done_again() {
    let mut flow = Flow::again();
    let folder = flow.begin_backup();
    let asks = flow.end(JobKind::Backup, json!({"errors": [], "stale": []}));
    let asks = loses(&mut flow, &asks[0]);
    assert_eq!(names(&asks), ["ReadFolder"]);
    // Also the second one: then it says so, and the next opening goes on.
    assert_eq!(names(&loses(&mut flow, &asks[0])), NOTHING);
    assert_eq!(flow.row("Problem"), "!Problem: That did not work.");
    let asks = flow.put(Input::Opened);
    let looks: Vec<_> = asks
        .iter()
        .filter(|ask| !matches!(ask, Command::ReadFolder(_)))
        .cloned()
        .collect();
    flow.answer(&looks);
    let asks = flow.folder(&asks, &folder, complete(NOW));
    assert_eq!(names(&asks), ["CheckBackup"]);
}

/// Thousands of lines are made once, and not for each frame.
#[test]
fn the_lines_of_a_check_are_made_once() {
    let mut flow = Flow::checked(plan(|_| {}));
    let lines = |flow: &Flow| flow.view().rows[0].list.clone();
    let first = lines(&flow);
    flow.now_ms += MINUTE;
    flow.put(Input::Clock(flow.now_ms));
    assert!(Arc::ptr_eq(&first, &lines(&flow)));
    let flow = backup_failed(complete(MADE), json!([]));
    assert!(Arc::ptr_eq(&lines(&flow), &lines(&flow)));
}
