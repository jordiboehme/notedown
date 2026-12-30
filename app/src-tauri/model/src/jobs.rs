//! The jobs at the bottom of the window: one quiet line that opens to all of them.
//!
//! A job is a change, an upload or a download. The core numbers them and tells each step. A job that
//! is done or cancelled never goes back, so its events and the answer of its call can come in any
//! order.
//!
//! What to show is built once after a change and kept: a drop can have thousands of files.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use notedown_app_core::library::{Ask, Choice, Job, JobKind, JobState, UploadAsk};

use crate::actions::FolderAt;
use crate::format::size;
use crate::text::{ERROR, NAME, grouped, one_line, silent};

/// How long the row of a job that is done or cancelled stays.
pub const CLEAR_AFTER_MS: u64 = 6_000;
/// How long a finished download stays, for its button.
pub const DOWNLOAD_CLEAR_AFTER_MS: u64 = 60_000;
/// How many waiting jobs of a drop have a row.
const QUEUED_SHOWN: usize = 3;
/// The numbers from here on are not of the core: changes that wait for another one.
const WAITS: u64 = 1 << 63;
/// How long after its end a download still counts as running, so that a double click loads once.
const CLICKS_MS: u64 = 1_000;
/// The box in the question about a file that is there.
pub const FOR_ALL: &str = "Do this for all files of this drop";

/// A button of a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobAction {
    Replace,
    KeepBoth,
    Skip,
    Retry,
    Cancel,
    ShowInFinder,
    Clear,
    Undo,
}

impl JobAction {
    pub fn text(self) -> &'static str {
        match self {
            Self::Replace => "Replace",
            Self::KeepBoth => "Keep both",
            Self::Skip => "Skip",
            Self::Retry => "Retry",
            Self::Cancel => "Cancel",
            Self::ShowInFinder => "Show in Finder",
            Self::Clear => "Clear",
            Self::Undo => "Undo",
        }
    }
}

/// What a row or the line is about, in the order that the line prefers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tone {
    Question,
    Failed,
    Running,
    Done,
}

/// A job in words.
#[derive(Clone, PartialEq)]
pub struct JobRow {
    pub id: u64,
    /// In one line.
    pub label: String,
    pub text: String,
    /// From 0 to 1, for a bar.
    pub progress: Option<f32>,
    pub tone: Tone,
    pub actions: Vec<JobAction>,
    /// The answer that Return gives.
    pub default: Option<JobAction>,
    /// The box [`FOR_ALL`] stands with the question.
    pub for_all: bool,
    /// A restore that asks for another name. Its field is `Bin::asked_by` with this job.
    pub asks_name: bool,
}

/// A line of the open list.
#[derive(Clone, PartialEq)]
pub enum JobLine {
    /// Above the jobs of one drop.
    Drop {
        drop: u64,
        title: String,
        retry_all: bool,
        cancel_all: bool,
    },
    Job(JobRow),
    /// The jobs of the drop that wait and have no row.
    More(String),
}

/// The closed line.
#[derive(Clone, PartialEq)]
pub struct Summary {
    pub tone: Tone,
    /// Empty for the question of an upload.
    pub label: String,
    pub text: String,
    pub progress: Option<f32>,
    /// The job whose buttons these are.
    pub job: Option<u64>,
    pub actions: Vec<JobAction>,
    /// "3 more", when others are as far. Else empty.
    pub more: String,
}

/// The answers to the question before an upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskChoice {
    Yes,
    No,
    Cancel,
}

/// The question before an upload, with its buttons.
#[derive(Clone, PartialEq, Eq)]
pub struct Question {
    pub drop: u64,
    pub text: String,
    pub buttons: Vec<(AskChoice, &'static str)>,
    /// The answer that Return gives.
    pub default: AskChoice,
}

silent!(JobRow, JobLine, Summary, Question);

/// A job as the core told it last.
struct Kept {
    job: Job,
    /// When this heard that it is over.
    ended_ms: Option<u64>,
    /// Its question was answered, so another one is about another file.
    is_answered: bool,
    /// The core refused to go on with it.
    is_stuck: bool,
    /// Its item is looked for in the bin. The row stays until that is known.
    looks: bool,
    undo: Option<InBin>,
}

/// A deleted item: its key in the bin and where it was.
#[derive(Clone)]
pub(crate) struct InBin {
    pub key: String,
    pub path: String,
}

/// What follows from a button.
pub(crate) enum Press {
    Answer(u64, Choice),
    Retry(u64),
    Cancel(u64),
    Reveal(String),
    Restore(InBin),
}

/// A drop that asks something before its upload.
pub(crate) struct Waiting {
    pub drop: u64,
    pub folder: FolderAt,
    pub many: bool,
    pub packages: Option<bool>,
    pub ask: UploadAsk,
}

/// Whether the list is open.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Open {
    #[default]
    Closed,
    /// For a question.
    ByItself,
    ByUser,
}

/// What shows, until something changes.
struct Built {
    lines: Vec<JobLine>,
    summary: Option<Summary>,
}

/// All jobs, and the questions before an upload. They live as long as the app.
#[derive(Default)]
pub struct Jobs {
    jobs: BTreeMap<u64, Kept>,
    /// The jobs that are over, also when their rows are gone.
    over: HashSet<u64>,
    /// The number of the last change that waited.
    last_waits: u64,
    /// How many jobs each drop had.
    totals: HashMap<u64, u64>,
    /// The answers for all files of a drop.
    answers: HashMap<u64, Choice>,
    /// The oldest first.
    waiting: VecDeque<Waiting>,
    open: Open,
    now_ms: u64,
    built: Option<Built>,
    version: u64,
    /// When the next row goes. The outer `None` when that must be looked up again.
    due_ms: Option<Option<u64>>,
}

silent!(Jobs);

fn tone(state: JobState) -> Tone {
    match state {
        JobState::Asking => Tone::Question,
        JobState::Failed => Tone::Failed,
        JobState::Queued | JobState::Running | JobState::Waiting => Tone::Running,
        JobState::Done | JobState::Cancelled => Tone::Done,
    }
}

impl Kept {
    fn tone(&self) -> Tone {
        tone(self.job.state)
    }

    /// When its row goes.
    fn due_ms(&self) -> Option<u64> {
        let is_download = self.job.kind == JobKind::Download && self.job.state == JobState::Done;
        let stays = if is_download {
            DOWNLOAD_CLEAR_AFTER_MS
        } else {
            CLEAR_AFTER_MS
        };
        let ended = self.ended_ms.filter(|_| !self.looks)?;
        Some(ended.saturating_add(stays))
    }

    fn actions(&self) -> Vec<JobAction> {
        let job = &self.job;
        let is_change = job.kind == JobKind::Change;
        match (job.state, &job.question) {
            (JobState::Asking, Some(clash)) if job.kind == JobKind::Upload => {
                let replace = clash.can_replace.then_some(JobAction::Replace);
                let others = [JobAction::KeepBoth, JobAction::Skip, JobAction::Cancel];
                replace.into_iter().chain(others).collect()
            }
            (JobState::Failed, _) if is_change || self.is_stuck => vec![JobAction::Clear],
            (JobState::Failed, _) => vec![JobAction::Retry, JobAction::Cancel],
            (JobState::Asking | JobState::Waiting, _) => vec![JobAction::Cancel],
            (JobState::Queued | JobState::Running, _) if !is_change => vec![JobAction::Cancel],
            (JobState::Queued, _) if job.id >= WAITS => vec![JobAction::Cancel],
            (JobState::Done, _) if job.kind == JobKind::Download && job.result.is_some() => {
                vec![JobAction::ShowInFinder]
            }
            (JobState::Done, _) if self.undo.is_some() => vec![JobAction::Undo],
            _ => Vec::new(),
        }
    }

    fn text(&self) -> String {
        let job = &self.job;
        let text = one_line(job.text.as_deref().unwrap_or_default(), ERROR);
        if !text.is_empty() {
            return text;
        }
        let text = match (job.state, job.kind, job.total) {
            (JobState::Queued, ..) => "Waiting to start.",
            (JobState::Running | JobState::Waiting, JobKind::Change, _) => "Working...",
            (JobState::Running | JobState::Waiting, _, Some(total)) => {
                return format!("{} of {}", size(job.done), size(total));
            }
            (JobState::Running | JobState::Waiting, JobKind::Upload, _) => "Uploading...",
            (JobState::Running | JobState::Waiting, JobKind::Download, _) => "Downloading...",
            (JobState::Asking, ..) => "Waiting for an answer.",
            (JobState::Done, ..) => "Done.",
            (JobState::Failed, ..) => "This did not work.",
            (JobState::Cancelled, ..) => "Cancelled.",
        };
        text.to_owned()
    }

    fn progress(&self) -> Option<f32> {
        let is_shown = self.tone() == Tone::Running && self.job.kind != JobKind::Change;
        let total = self.job.total.filter(|_| is_shown)?;
        if total == 0 {
            return Some(0.0);
        }
        Some((self.job.done as f64 / total as f64).min(1.0) as f32)
    }

    /// `others` of the same drop can still ask.
    fn row(&self, others: bool) -> JobRow {
        let actions = self.actions();
        let is_clash = actions.contains(&JobAction::KeepBoth);
        JobRow {
            id: self.job.id,
            label: one_line(&self.job.label, NAME),
            text: self.text(),
            progress: self.progress(),
            tone: self.tone(),
            default: is_clash.then_some(JobAction::KeepBoth),
            for_all: is_clash && others,
            asks_name: self.job.state == JobState::Asking && self.job.kind == JobKind::Change,
            actions,
        }
    }

    /// The core goes on with it. Until it says so, the row has nothing more to press.
    fn goes_on(&mut self) {
        self.job.state = JobState::Queued;
        self.job.text = None;
        self.job.question = None;
    }
}

/// What the jobs of a drop have in common.
#[derive(Default)]
struct OfDrop {
    ids: Vec<u64>,
    queued: usize,
    /// They can be stopped.
    live: usize,
    failed: usize,
    /// They ask or can still ask.
    can_ask: usize,
}

impl Jobs {
    // What the core says.

    /// A job as the core has it now. Gives the answer when there is one for all files of its drop.
    pub(crate) fn heard(&mut self, job: Job, now_ms: u64) -> Option<Press> {
        self.is_now(now_ms);
        let id = job.id;
        if self.over.contains(&id) {
            return None;
        }
        self.changed();
        let is_over = tone(job.state) == Tone::Done;
        if is_over {
            self.over.insert(id);
        }
        let before = self.jobs.get(&id);
        if let Some(drop) = job.drop_id.filter(|_| before.is_none()) {
            *self.totals.entry(drop).or_default() += 1;
        }
        let was_asking = before.is_some_and(|kept| kept.job.state == JobState::Asking);
        let mut kept = Kept {
            ended_ms: is_over.then_some(now_ms),
            is_answered: before.is_some_and(|kept| kept.is_answered),
            is_stuck: false,
            looks: false,
            undo: None,
            job,
        };
        let mut answer = None;
        if kept.job.state == JobState::Asking && !kept.is_answered {
            let for_all = kept.job.drop_id.and_then(|drop| self.answers.get(&drop));
            answer = for_all.and_then(|choice| answer_with(&mut kept, *choice));
        }
        let asks = kept.job.state == JobState::Asking;
        self.jobs.insert(id, kept);
        self.settle_open(asks && !was_asking);
        answer
    }

    /// What shows is another now.
    fn changed(&mut self) {
        self.version += 1;
        self.built = None;
        self.due_ms = None;
    }

    /// A row for a change that waits for another one. Gives its number.
    pub(crate) fn waits(&mut self, label: String, generation: u64) -> u64 {
        self.last_waits += 1;
        let id = WAITS + self.last_waits;
        let job = Job {
            id,
            kind: JobKind::Change,
            label,
            done: 0,
            total: None,
            state: JobState::Queued,
            text: None,
            question: None,
            result: None,
            drop_id: None,
            generation,
        };
        self.heard(job, self.now_ms);
        id
    }

    /// A change that waited is not made.
    pub(crate) fn gave_up(&mut self, id: u64, state: JobState, why: Option<&str>) {
        if let Some(kept) = self.jobs.get(&id) {
            let text = why.map(str::to_owned);
            let job = Job {
                state,
                text,
                ..kept.job.clone()
            };
            self.heard(job, self.now_ms);
        }
    }

    /// Whether this download runs, or did until just now. One that the core did not tell yet does.
    pub(crate) fn is_loading(&self, id: u64) -> bool {
        match self.jobs.get(&id) {
            Some(kept) => match (kept.tone(), kept.ended_ms) {
                (Tone::Done, Some(ended)) => self.now_ms < ended.saturating_add(CLICKS_MS),
                (tone, _) => tone == Tone::Running,
            },
            None => !self.over.contains(&id),
        }
    }

    /// Forgets a job for good.
    pub(crate) fn forget(&mut self, id: u64) {
        self.over.insert(id);
        self.remove(|kept| kept.job.id == id);
    }

    pub(crate) fn is_over(&self, id: u64) -> bool {
        self.over.contains(&id)
    }

    fn deleted(&mut self, id: u64) -> Option<&mut Kept> {
        let kept = self.jobs.get_mut(&id);
        kept.filter(|kept| kept.job.state == JobState::Done)
    }

    /// What was deleted by this job is looked for in the bin.
    pub(crate) fn looks(&mut self, id: u64) {
        if let Some(kept) = self.deleted(id) {
            kept.looks = true;
            self.changed();
        }
    }

    /// It was looked for. When it was found it can be restored while the row stays, and the row stays
    /// as long as if it ended now.
    pub(crate) fn looked(&mut self, id: u64, in_bin: Option<InBin>, now_ms: u64) {
        self.is_now(now_ms);
        if let Some(kept) = self.deleted(id).filter(|kept| kept.looks) {
            kept.looks = false;
            kept.undo = in_bin;
            if kept.undo.is_some() {
                kept.ended_ms = Some(now_ms);
            }
            self.changed();
        }
    }

    /// The core could not go on with a job. Without this its row would wait for ever. False when there
    /// is no row that says it.
    pub(crate) fn refused(&mut self, id: u64, why: &str) -> bool {
        let kept = self.jobs.get_mut(&id);
        let Some(kept) = kept.filter(|kept| kept.tone() != Tone::Done) else {
            return false;
        };
        kept.job.state = JobState::Failed;
        kept.job.text = Some(why.to_owned());
        kept.job.question = None;
        kept.is_stuck = true;
        self.changed();
        self.settle_open(false);
        true
    }

    pub(crate) fn asks(&mut self, waiting: Waiting) {
        self.waiting.push_back(waiting);
        self.changed();
        self.settle_open(true);
    }

    /// The core forgot the drops before this binding, and says of each job that it ends.
    pub(crate) fn relist(&mut self, generation: u64) {
        let waiting = &mut self.waiting;
        waiting.retain(|one| one.folder.generation >= generation);
        self.changed();
        self.settle_open(false);
    }

    /// Another account since this binding: nothing of before stays. The answers to its changes come
    /// one way and this another, so something of the new one can be here already.
    pub(crate) fn leave(&mut self, since: u64) {
        self.remove(|kept| kept.job.generation < since);
        self.relist(since);
        if self.open == Open::ByUser {
            self.open = Open::Closed;
        }
    }

    // What the user does.

    /// Opens or closes the list.
    pub fn toggle(&mut self) {
        self.open = match self.open {
            Open::Closed => Open::ByUser,
            Open::ByItself | Open::ByUser => Open::Closed,
        };
    }

    /// The answer to the question of a drop: how to go on, once. `None` for a question that is gone.
    pub(crate) fn answer_drop(&mut self, drop: u64) -> Option<Waiting> {
        let at = self.waiting.iter().position(|one| one.drop == drop)?;
        let waiting = self.waiting.remove(at);
        self.changed();
        self.settle_open(false);
        waiting
    }

    /// Only a button that the row has now does something.
    pub(crate) fn press(&mut self, id: u64, action: JobAction, for_all: bool) -> Vec<Press> {
        let kept = self.jobs.get_mut(&id);
        let Some(kept) = kept.filter(|kept| kept.actions().contains(&action)) else {
            return Vec::new();
        };
        self.version += 1;
        self.built = None;
        self.due_ms = None;
        let choice = match action {
            JobAction::Replace => Choice::Replace,
            JobAction::KeepBoth => Choice::KeepBoth,
            JobAction::Skip => Choice::Skip,
            JobAction::Retry => {
                kept.goes_on();
                return vec![Press::Retry(id)];
            }
            JobAction::Cancel => {
                // Its question is answered with this, also for an answer for all.
                if kept.job.state == JobState::Asking {
                    kept.goes_on();
                }
                self.settle_open(false);
                return vec![Press::Cancel(id)];
            }
            JobAction::ShowInFinder => {
                return kept
                    .job
                    .result
                    .clone()
                    .map(Press::Reveal)
                    .into_iter()
                    .collect();
            }
            JobAction::Clear => {
                self.forget(id);
                return Vec::new();
            }
            JobAction::Undo => return kept.undo.take().map(Press::Restore).into_iter().collect(),
        };
        let mut answers: Vec<_> = answer_with(kept, choice).into_iter().collect();
        if let Some(drop) = kept.job.drop_id.filter(|_| for_all) {
            self.answers.insert(drop, choice);
            let asking = self.jobs.values_mut().filter(|kept| {
                kept.job.drop_id == Some(drop) && kept.job.state == JobState::Asking
            });
            answers.extend(asking.filter_map(|kept| answer_with(kept, choice)));
        }
        self.settle_open(false);
        answers
    }

    /// The failed jobs of a drop that can be tried again.
    pub(crate) fn retry_all(&mut self, drop: u64) -> Vec<Press> {
        let jobs = self.jobs.values().filter(|kept| {
            kept.job.drop_id == Some(drop) && kept.actions().contains(&JobAction::Retry)
        });
        let ids: Vec<_> = jobs.map(|kept| kept.job.id).collect();
        let retry = |id| self.press(id, JobAction::Retry, false);
        ids.into_iter().flat_map(retry).collect()
    }

    pub(crate) fn has_drop(&self, drop: u64) -> bool {
        self.totals.contains_key(&drop)
    }

    // Time.

    /// Takes the rows away that are over for long enough.
    pub(crate) fn tick(&mut self, now_ms: u64) {
        self.is_now(now_ms);
        if self.next_change_ms().is_some_and(|due| due <= now_ms) {
            self.remove(|kept| kept.due_ms().is_some_and(|due| due <= now_ms));
        }
    }

    fn is_now(&mut self, now_ms: u64) {
        if now_ms < self.now_ms {
            // The clock was set back.
            for kept in self.jobs.values_mut() {
                kept.ended_ms = kept.ended_ms.map(|ended| ended.min(now_ms));
            }
            self.changed();
        }
        self.now_ms = now_ms;
    }

    /// It builds no rows: without a window nobody looks at them.
    pub(crate) fn next_change_ms(&mut self) -> Option<u64> {
        let jobs = self.jobs.values();
        *self
            .due_ms
            .get_or_insert_with(|| jobs.filter_map(Kept::due_ms).min())
    }

    fn remove(&mut self, is_it: impl Fn(&Kept) -> bool) {
        self.jobs.retain(|_, kept| !is_it(kept));
        let drops: HashSet<u64> = self.jobs.values().filter_map(|k| k.job.drop_id).collect();
        self.totals.retain(|drop, _| drops.contains(drop));
        self.answers.retain(|drop, _| drops.contains(drop));
        self.changed();
        self.settle_open(false);
    }

    // What shows.

    /// Opens for a new question, and closes again when there is none.
    fn settle_open(&mut self, asks: bool) {
        if asks && self.open == Open::Closed {
            self.open = Open::ByItself;
        }
        if self.open == Open::ByItself && !self.has_question() {
            self.open = Open::Closed;
        }
    }

    fn has_question(&self) -> bool {
        let mut jobs = self.jobs.values();
        !self.waiting.is_empty() || jobs.any(|kept| kept.job.state == JobState::Asking)
    }

    /// Whether the list is open and not only its line.
    pub fn is_open(&self) -> bool {
        self.open != Open::Closed
    }

    /// The question before an upload. Of several the oldest shows.
    pub fn question(&self) -> Option<Question> {
        let waiting = self.waiting.front()?;
        let buttons = match waiting.ask.ask {
            Ask::Packages => vec![
                (AskChoice::Yes, "Upload them too"),
                (AskChoice::No, "Leave them out"),
                (AskChoice::Cancel, "Cancel"),
            ],
            Ask::Many => vec![(AskChoice::Yes, "Upload"), (AskChoice::Cancel, "Cancel")],
        };
        Some(Question {
            drop: waiting.drop,
            text: one_line(&waiting.ask.text, ERROR),
            buttons,
            default: AskChoice::Cancel,
        })
    }

    /// The open list: the jobs in the order they started, those of one drop together where the first
    /// one is. The question of [`Jobs::question`] stands above it.
    pub fn lines(&mut self) -> &[JobLine] {
        &self.built().lines
    }

    /// Another number when [`Jobs::lines`] can be other ones, for what is worked out from all of them.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The closed line. `None` when there is nothing to say.
    pub fn line(&mut self) -> Option<&Summary> {
        self.built().summary.as_ref()
    }

    fn built(&mut self) -> &Built {
        let built = self.built.take().unwrap_or_else(|| Built {
            lines: self.build_lines(),
            summary: self.build_summary(),
        });
        self.built.insert(built)
    }

    fn build_lines(&self) -> Vec<JobLine> {
        let mut drops: HashMap<u64, OfDrop> = HashMap::new();
        for kept in self.jobs.values() {
            let Some(drop) = kept.job.drop_id else {
                continue;
            };
            let state = kept.job.state;
            let drop = drops.entry(drop).or_default();
            drop.ids.push(kept.job.id);
            drop.queued += usize::from(state == JobState::Queued);
            drop.live += usize::from(kept.tone() != Tone::Done);
            drop.failed += usize::from(kept.actions().contains(&JobAction::Retry));
            let can_ask = matches!(
                state,
                JobState::Asking | JobState::Queued | JobState::Waiting
            );
            drop.can_ask += usize::from(can_ask);
        }
        let mut lines = Vec::new();
        for kept in self.jobs.values() {
            let Some(id) = kept.job.drop_id else {
                lines.push(JobLine::Job(kept.row(false)));
                continue;
            };
            // All of them stand where the first one is.
            let Some(drop) = drops.remove(&id) else {
                continue;
            };
            self.add_drop(id, &drop, &mut lines);
        }
        lines
    }

    fn add_drop(&self, id: u64, drop: &OfDrop, lines: &mut Vec<JobLine>) {
        let total = self.totals.get(&id).copied().unwrap_or(0);
        let (retry_all, cancel_all) = (drop.failed >= 2, drop.live >= 2);
        if total >= 2 {
            lines.push(JobLine::Drop {
                drop: id,
                title: format!("{} dropped items", grouped(total)),
                retry_all,
                cancel_all,
            });
        }
        let mut queued = 0;
        for kept in drop.ids.iter().filter_map(|id| self.jobs.get(id)) {
            queued += usize::from(kept.job.state == JobState::Queued);
            if kept.job.state != JobState::Queued || queued <= QUEUED_SHOWN {
                lines.push(JobLine::Job(kept.row(drop.can_ask >= 2)));
            }
        }
        if let Some(more) = drop.queued.checked_sub(QUEUED_SHOWN).filter(|n| *n > 0) {
            lines.push(JobLine::More(format!(
                "{} more waiting",
                grouped(more as u64)
            )));
        }
    }

    fn build_summary(&self) -> Option<Summary> {
        let of = |tone| self.jobs.values().filter(move |kept| kept.tone() == tone);
        let asking = self.waiting.len() + of(Tone::Question).count();
        if let Some(question) = self.question() {
            return Some(Summary {
                tone: Tone::Question,
                label: String::new(),
                text: question.text,
                progress: None,
                job: None,
                actions: Vec::new(),
                more: more(asking),
            });
        }
        let moves = |kept: &&Kept| kept.job.state != JobState::Queued;
        let kept = of(Tone::Question)
            .next()
            .or_else(|| of(Tone::Failed).next_back())
            .or_else(|| of(Tone::Running).find(moves))
            .or_else(|| of(Tone::Running).next())
            .or_else(|| of(Tone::Done).max_by_key(|kept| (kept.ended_ms, kept.job.id)))?;
        let row = kept.row(false);
        Some(Summary {
            tone: row.tone,
            label: row.label,
            text: row.text,
            progress: row.progress,
            job: Some(row.id),
            actions: row.actions,
            more: more(of(row.tone).count()),
        })
    }
}

/// What stands for the others of `count`.
fn more(count: usize) -> String {
    match count {
        0 | 1 => String::new(),
        count => format!("{} more", grouped(count as u64 - 1)),
    }
}

/// Answers a job that asks, when it can be answered so. Only a file is replaced.
fn answer_with(kept: &mut Kept, choice: Choice) -> Option<Press> {
    let clash = kept.job.question.as_ref()?;
    if choice == Choice::Replace && !clash.can_replace {
        return None;
    }
    kept.is_answered = true;
    kept.goes_on();
    Some(Press::Answer(kept.job.id, choice))
}
