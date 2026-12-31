//! What the page shows of the import: the rows of each stage, with why a button is off.

use std::path::Path;

use notedown_app_core::import_job::BackupProblem;

use super::*;

const OFF_UNTIL_SYNC: &str =
    "Do not write on the Supernote until the first sync in step 6 is done.";
const ONLY_IF_LOST: &str = "Import again only if the server lost files. Make a new backup first: a \
                            file that is missing on the server is deleted on the Supernote.";
const NO_SYNC_AFTER: &str = "Until the import is done, the Supernote cannot sync with this server.";
const SYNC_NOT_SEEN: &str = "Notedown cannot see the last sync of the Supernote. Wait until the \
                             server answers.";
const OLD_SNBAK: &str = "This .snbak file is older than 24 hours. Make a new one on the Supernote and \
                         copy it to this Mac.";
const ELSEWHERE: &str = "Import the Supernote on the other machine.";

/// Lines that are made once, however often the page is drawn. There can be thousands.
pub type Lines = Arc<[(String, Tone)]>;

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
    /// Lines below the note, such as one for each file with a problem.
    pub list: Lines,
    pub controls: Vec<Control>,
}

impl Line {
    fn new(title: &str, note: impl Into<String>) -> Self {
        Self {
            title: title.to_owned(),
            note: note.into(),
            tone: Tone::Plain,
            list: Lines::default(),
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

    fn has_main(&self) -> bool {
        let is_main = |one: &Control| matches!(one, Control::Button { is_main: true, .. });
        self.controls.iter().any(is_main)
    }

    fn main(self, text: &'static str, press: Press) -> Self {
        self.main_unless(None, text, press)
    }

    /// Says why its button is off. A problem that is there already stays.
    fn because(mut self, off: Option<&'static str>) -> Self {
        let Some(why) = off else { return self };
        self.note = match self.tone {
            Tone::Bad if self.note == why => self.note,
            Tone::Bad => format!("{}. {why}", self.note.trim_end_matches('.')),
            _ => why.to_owned(),
        };
        self
    }

    fn main_unless(self, off: Option<&'static str>, text: &'static str, press: Press) -> Self {
        self.because(off).with(Control::Button {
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
        self.because(off).with(Control::Button {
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
    /// Nothing can be pressed until something else is done, and the row of the main button says so.
    pub(in crate::settings) fn waits(&mut self, why: &'static str) {
        for row in &mut self.rows {
            if row.has_main() {
                row.note = why.to_owned();
                row.tone = Tone::Plain;
            }
            for control in &mut row.controls {
                if let Control::Button { off, .. } = control {
                    *off = Some(why);
                }
            }
        }
    }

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
        rows.flat_map(|row| {
            let list = row.list.iter().map(|(text, _)| text.as_str());
            [row.title.as_str(), row.note.as_str()]
                .into_iter()
                .chain(list)
        })
    }
}

/// For the rows where only the buttons count.
pub struct NoWords;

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
        if stage == Stage::Address && self.again {
            warnings.push("Turn Auto Sync off on the Supernote before you make the new backup.");
        }
        if stage != Stage::Done {
            warnings.push(OFF_UNTIL_SYNC);
            if self.again {
                warnings.push(ONLY_IF_LOST);
            }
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
        let next = rows.iter_mut().find(|row| row.has_main());
        if let Some(next) = next.filter(|_| self.can_leave()) {
            next.controls.push(Control::Button {
                text: "Not now",
                press: Press::Leave,
                is_main: false,
                off: None,
            });
        }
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
                let size = size(bytes.unwrap_or(0));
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
        let problems = self.last.as_ref().map(|last| last.problems.clone());
        let mut rows = vec![Line {
            list: problems.unwrap_or_default(),
            ..Line::bad("Backup", error)
        }];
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
        let plan = &plan.found;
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
            let note = "Make a new backup into a new folder.";
            rows.push(Line::new("New backup", note).button(NEW_BACKUP, Press::NewBackup));
        }
        rows
    }

    /// With "Import again" the Supernote has synced before, so a backup without a known sync could be from
    /// before the last one.
    fn unseen_sync(&self) -> Option<&'static str> {
        (self.again && self.known.last_sync_ms.is_none()).then_some(SYNC_NOT_SEEN)
    }

    fn plan_rows(&self, plan: &Plan, local: &dyn LocalTime) -> Vec<Line> {
        let made = self.backup.as_ref().and_then(Backup::time).flatten();
        let mut rows = vec![Line {
            list: plan.lines.clone(),
            ..Line::new("Review", made_line(made, self.now_ms, local))
        }];
        let plan = &plan.found;
        // Below the list, where nobody has to look for it.
        let mut say = |line: String| rows.push(Line::new("", line));
        if plan.needs_replace {
            let there = files(plan.files_present);
            say(format!(
                "The server already holds {there}. Replace moves them to the recycle bin first."
            ));
        }
        if plan.files == 0 {
            say("The Supernote is empty.".to_owned());
        }
        rows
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
                row.main_unless(
                    unseen.or(gone),
                    "Try again with Replace",
                    Press::RetryImport,
                )
            }
        };
        row.button(NEW_BACKUP, Press::NewBackup)
    }

    fn digest_rows(&self) -> Vec<Line> {
        let file = self.snbak.as_ref().filter(|snbak| snbak.file.is_some());
        let is_old = file.is_some_and(|snbak| is_too_old(snbak.time_ms, self.now_ms));
        // An import counts too: its file changed since.
        let failed = [JobKind::AppDataDryRun, JobKind::AppData];
        let failed = failed.into_iter().any(|kind| self.failed(kind).is_some());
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
        let (first, rest) = digest_lines(&checked.result);
        let found = Line {
            list: rest.into_iter().map(|line| (line, Tone::Plain)).collect(),
            ..Line::new("Digests", first)
        };
        let import = Line::new("Import", NO_SYNC_AFTER)
            .main("Import the digests", Press::ImportDigests)
            .button("Choose another file", Press::AnotherSnbak);
        vec![found, import]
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

/// What an import would do, a line for each folder and each file that it leaves out.
pub(super) fn plan_lines(plan: &ImportPlan) -> Lines {
    let mut lines = Vec::new();
    let mut say = |line, tone| lines.push((line, tone));
    for folder in &plan.folders {
        let name = one_line(&folder.source, NAME);
        let (n, bytes) = (files(folder.files), size(folder.bytes));
        say(format!("{name}: {n}, {bytes}"), Tone::Plain);
    }
    // They stop the import, and what is left out can be a long list.
    for error in &plan.errors {
        say(format!("Error: {}", one_line(error, ERROR)), Tone::Bad);
    }
    for skipped in &plan.skipped {
        let path = one_line(&skipped.path, NAME);
        let reason = one_line(&skipped.reason, ERROR);
        say(format!("Skipped {path} ({reason})."), Tone::Plain);
    }
    lines.into()
}

/// What a backup could not copy.
pub(super) fn problem_lines(problems: &[BackupProblem]) -> Lines {
    let lines = problems.iter().map(|one| {
        let (path, message) = (one_line(&one.path, NAME), one_line(&one.message, ERROR));
        (format!("{path}: {message}"), Tone::Bad)
    });
    lines.collect()
}

fn files(n: u64) -> String {
    count(n, "file", "files")
}

/// In MB, so that a number that grows keeps its unit for long, and from 1,000 MB on in GB.
fn size(bytes: u64) -> String {
    let tenths = |tenth: u64| bytes.saturating_add(tenth / 2) / tenth;
    let (tenths, unit) = match tenths(100_000) {
        mega @ ..10_000 => (mega, "MB"),
        _ => (tenths(100_000_000), "GB"),
    };
    format!("{}.{}\u{a0}{unit}", grouped(tenths / 10), tenths % 10)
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

/// How many there are, and what else somebody should know.
fn digest_lines(result: &AppDataResult) -> (String, Vec<String>) {
    let (digests, groups, marks) = (result.digests, result.groups, result.marks);
    let first = match (digests, groups, marks) {
        (0, 0, 0) => "No digests.".to_owned(),
        _ => format!(
            "{}, {} and {}.",
            count(digests, "digest", "digests"),
            count(groups, "group", "groups"),
            count(marks, "handwritten comment", "handwritten comments"),
        ),
    };
    let mut lines = Vec::new();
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
    (first, lines)
}
