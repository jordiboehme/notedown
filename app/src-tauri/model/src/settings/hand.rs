//! The page Handwriting: what it shows in each state, and its steps. The files belong to the core.
//!
//! [`view`] says what shows. [`Hand`] is what the page knows. All of it belongs to one place, which is a
//! data folder and an account: an answer for another place is thrown away. The state is read when the page
//! opens, after something failed, when a step ends while an answer is saved, and when the next lines need
//! their ink, never on a timer. The answers for the lines are counted here.
//!
//! The lines and the samples are private. They are only here, without `Debug`, and the ink goes with the
//! page. Of thousands of lines only the one that shows and the next ones have their ink. More of it is read
//! before somebody gets there.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;

use notedown_app_core::hand::{
    HandEvent, HandInfo, HandJob, HandLine, HandLook, Learned, RunningJob, Stroke, Written,
};

use super::{Ask, DID_NOT_WORK, Tone};
use crate::text::{ERROR, NAME, count, one_line, silent};

/// The good lines that a learning needs (gargot-learn, `ENOUGH`).
const ENOUGH: u64 = 50;
/// With less than so many next lines with ink, more is read. Much less than [`INK_AHEAD`].
///
/// [`INK_AHEAD`]: notedown_app_core::hand::INK_AHEAD
const EARLY: usize = 10;
/// The ink of the answers that can be taken back, less than 1 MB. The core has it again only after that.
const UNDO_POINTS: usize = 100_000;
/// The sentences that show at a time.
const SENTENCES: usize = 10;

const READING: &str = "Looking at your handwriting...";
/// After the reason why a new read failed.
const OLD: &str = "This page shows what was read before.";
const LOOK: &str = "Notedown looks for written lines in your notes and checks which ones are good to \
                    learn from. This happens on your Mac.";
const LEARN: &str = "This takes about 10 minutes. You can use your Mac meanwhile.";
const ELSEWHERE: &str = "A learning runs that this window did not start. Open this page again when it is \
                         done.";
const STOPPED: &str = "The learning was stopped.";
const FINDING: &str = "Looking for sentences...";
const ENOUGH_LETTERS: &str = "Your lines hold enough of every letter. You can still add more.";
const RARE: &str = "Sentences with letters that are still rare in your lines";
const FIRST_SAMPLE: &str = "Notedown can write like me.";
const WRITING: &str = "Writing...";
const TRY: &str = "Each time it looks a little different.";
const EXPORT: &str = "Saves the model as a file. It can imitate your handwriting, so keep it private. \
                      The terms of the base model apply: non-commercial research.";
const SWAP: &str = "Two learnings can differ. The model in use is kept, so you can change back.";
const DELETE: &str = "Removes all that Notedown learned from your handwriting.";
const DELETING: &str = "Deleting...";
const CORRECT: &str = "Correct the text if it is wrong, then press Right. Leave out what is not normal \
                       writing.";

pub const SIZE: &str = "15 MB";
pub const TERMS: &str = "The base model comes from Ductus and learned from the IAM handwriting database, \
                         which is free for non-commercial research. The same terms apply to the base \
                         model and to the model that learns your hand.";
/// On the paper of a line whose ink is still being read.
pub const LOADING: &str = "Loading the line...";
pub const ALL_SEEN: &str = "You looked at all lines.";
pub const COPY: &str = "Copy these into any note, one sentence per line. After the next sync and OCR, \
                        press Look for Lines again.";
pub const WARNING: &str = "The new model can imitate your handwriting. Only let it learn a hand whose \
                           owner agrees, and keep the file private.";
pub const KEPT: &str = "The handwriting model from before is still in place.";
pub const HARD_TO_READ: &str = "This one is hard to read. Write it again for another try.";
pub const OWN_TEXT: &str = "Your own text";
pub const FLATCRAFT_NOTE: &str = "FlatCraft writes longer texts with the exported file, and a cutting \
                                  plotter draws them with a pen. This needs FlatCraft 0.6.0 or later.";
/// The question before a delete, and what it does.
pub const QUESTION: (&str, &str) = (
    "Delete your handwriting?",
    "Notedown deletes your answers and the handwriting models of this account. Your notes stay.",
);

/// The name of the ink of a line for VoiceOver.
pub fn ink_name(text: &str) -> String {
    format!("Your handwriting. The text that was read: {text}")
}

/// The name of the ink that the model wrote.
pub fn sample_name(text: &str) -> String {
    format!("In your handwriting: {text}")
}

/// What the page asks of the core.
pub enum HandAsk {
    /// The state, with the ink of the line `from` and the next ones. The answer has the same number,
    /// as with all others that have one.
    Read {
        number: u64,
        from: Option<String>,
    },
    Start(HandJob),
    Stop,
    /// An answer for a line: its right text, or that it is left out, or none of both, which takes the
    /// answer back.
    Save {
        id: String,
        text: Option<String>,
        leave_out: bool,
    },
    /// So many sentences to copy.
    Practise(u64, usize),
    Write {
        number: u64,
        text: String,
        seed: u64,
    },
    /// Uses the model before again.
    Swap,
    /// Asks where the file goes, and saves it there.
    Export,
    Delete,
}

/// What came of a [`HandAsk`]. The errors are for the user.
pub enum HandAnswer {
    Read(u64, Result<HandInfo, String>),
    Started(HandJob, Result<(), String>),
    Stopped(Result<HandInfo, String>),
    Saved(Result<(), String>),
    Practice(u64, Result<Vec<String>, String>),
    Written(u64, Result<Written, String>),
    Swapped(Result<HandInfo, String>),
    /// `None` after Cancel.
    Exported(Result<Option<PathBuf>, String>),
    Deleted(Result<HandInfo, String>),
}

/// What a step tells while it runs and when it ends.
pub enum HandNews {
    Progress {
        job: HandJob,
        value: f64,
    },
    Done {
        job: HandJob,
        info: HandInfo,
        learned: Option<Learned>,
    },
    /// `done`: the step itself went well, only the state after it could not be read.
    Failed {
        job: HandJob,
        done: bool,
        text: String,
    },
}

/// Where an error shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandPlace {
    Pull,
    Look,
    Learn,
    Ask,
    Practice,
    Write,
    Export,
    Swap,
    Delete,
}

/// How the last learning ended when it gave no model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LearnEnd {
    Failed,
    Stopped,
}

/// What the page depends on besides the state.
pub struct HandUi<'a> {
    /// Why the last read of the state failed.
    pub unread: Option<&'a str>,
    pub is_logged_in: bool,
    pub learned: Option<&'a Learned>,
    pub learn_end: Option<LearnEnd>,
    pub is_deleting: bool,
}

/// What stands above the steps, or instead of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub is_bad: bool,
    /// With the button "Retry".
    pub retries: bool,
    /// The page Account is the next step.
    pub logs_in: bool,
}

/// What the page shows and which buttons work.
#[derive(Default)]
pub struct HandView {
    pub notice: Option<Notice>,
    // The sections.
    pub base: bool,
    pub lines: bool,
    pub ask: bool,
    pub practice: bool,
    pub learn: bool,
    pub result: bool,
    pub remove: bool,
    pub counts: Option<String>,
    /// How many good lines are missing for a learning, and what helps.
    pub missing: Option<String>,
    /// Why lines of some notes are not there. While lines wait it also says how many are missing: they
    /// come next, and stay in view then.
    pub below_lines: Option<String>,
    pub running: Option<(HandJob, f64)>,
    /// Why Learn is off, how the last learning ended, or how long one takes.
    pub learn_note: String,
    /// Nothing was learned yet: the warning shows.
    pub is_first_time: bool,
    /// A learning gave no model, and the one before is still in use.
    pub is_kept: bool,
    /// How well the model in use can be read.
    pub readable: Option<String>,
    /// There is a model before.
    pub before: bool,
    /// Download and Look for Lines work.
    pub can_start: bool,
    pub can_learn: bool,
    pub can_swap: bool,
}

impl HandAsk {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::Read { .. } => "ReadHand",
            Self::Start(_) => "StartStep",
            Self::Stop => "StopStep",
            Self::Save { .. } => "SaveLine",
            Self::Practise(..) => "Practise",
            Self::Write { .. } => "Write",
            Self::Swap => "Swap",
            Self::Export => "Export",
            Self::Delete => "DeleteHand",
        }
    }

    pub(super) fn lost(&self) -> HandAnswer {
        let why = DID_NOT_WORK.to_owned();
        match self {
            Self::Read { number, .. } => HandAnswer::Read(*number, Err(why)),
            Self::Start(job) => HandAnswer::Started(*job, Err(why)),
            Self::Stop => HandAnswer::Stopped(Err(why)),
            Self::Save { .. } => HandAnswer::Saved(Err(why)),
            Self::Practise(number, _) => HandAnswer::Practice(*number, Err(why)),
            Self::Write { number, .. } => HandAnswer::Written(*number, Err(why)),
            Self::Swap => HandAnswer::Swapped(Err(why)),
            Self::Export => HandAnswer::Exported(Err(why)),
            Self::Delete => HandAnswer::Deleted(Err(why)),
        }
    }
}

impl HandAnswer {
    pub(super) fn texts(&self) -> Vec<&str> {
        match self {
            Self::Read(_, Ok(info))
            | Self::Stopped(Ok(info))
            | Self::Swapped(Ok(info))
            | Self::Deleted(Ok(info)) => texts(info),
            Self::Practice(_, Ok(sentences)) => sentences.iter().map(String::as_str).collect(),
            Self::Exported(Ok(path)) => {
                let path = path.as_ref().and_then(|path| path.to_str());
                path.into_iter().collect()
            }
            Self::Started(_, Ok(())) | Self::Saved(Ok(())) | Self::Written(_, Ok(_)) => Vec::new(),
            Self::Read(_, Err(why))
            | Self::Started(_, Err(why))
            | Self::Stopped(Err(why))
            | Self::Saved(Err(why))
            | Self::Practice(_, Err(why))
            | Self::Written(_, Err(why))
            | Self::Swapped(Err(why))
            | Self::Exported(Err(why))
            | Self::Deleted(Err(why)) => vec![why],
        }
    }
}

fn texts(info: &HandInfo) -> Vec<&str> {
    let look = info.look.as_ref();
    let rare = look.map(|look| look.rare.as_str());
    let lines = look.into_iter().flat_map(|look| &look.ask);
    let lines = lines.flat_map(|line| [line.text.as_str(), line.note.as_str()]);
    let first = info.problem.as_deref().into_iter().chain(rare);
    first.chain(lines).collect()
}

impl From<HandEvent> for HandNews {
    fn from(event: HandEvent) -> Self {
        match event {
            HandEvent::Progress { job, value } => Self::Progress { job, value },
            HandEvent::Done {
                job,
                status,
                learned,
            } => match status.info(None) {
                Ok(info) => Self::Done { job, info, learned },
                Err(text) => Self::Failed {
                    job,
                    done: true,
                    text,
                },
            },
            HandEvent::Failed { job, done, text } => Self::Failed { job, done, text },
        }
    }
}

impl HandNews {
    /// See [`super::Answer::texts`].
    pub fn texts(&self) -> Vec<&str> {
        match self {
            Self::Progress { .. } => Vec::new(),
            Self::Done { info, .. } => texts(info),
            Self::Failed { text, .. } => vec![text],
        }
    }
}

impl From<HandJob> for HandPlace {
    fn from(job: HandJob) -> Self {
        match job {
            HandJob::Pull => Self::Pull,
            HandJob::Look => Self::Look,
            HandJob::Learn => Self::Learn,
        }
    }
}

// What shows.

fn counts(look: &HandLook) -> String {
    let good = count(look.good, "good line", "good lines");
    let ask = look.ask.len();
    format!("{good}, {ask} to look at, {} left out", look.left_out)
}

fn needed(look: &HandLook) -> Option<String> {
    let lines = ENOUGH.saturating_sub(look.good);
    let lines_in_words = count(lines, "more good line", "more good lines");
    (lines > 0).then(|| format!("You need {lines_in_words}."))
}

fn missing(look: &HandLook) -> Option<String> {
    let needed = needed(look).filter(|_| look.ask.is_empty())?;
    Some(format!("{needed} Copy some practice sentences."))
}

fn below_lines(look: &HandLook) -> Option<String> {
    let needed = needed(look).filter(|_| !look.ask.is_empty());
    let mut parts: Vec<_> = needed.into_iter().collect();
    if look.unreadable > 0 {
        let notes = count(look.unreadable, "note", "notes");
        parts.push(format!("{notes} could not be read."));
    }
    if look.landscape > 0 {
        let pages = count(look.landscape, "landscape page was", "landscape pages were");
        parts.push(format!("{pages} left out."));
    }
    if look.waiting > 0 {
        let pages = count(look.waiting, "page waits for its", "pages wait for their");
        parts.push(format!("{pages} text. Look again later."));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn notice(info: Option<&HandInfo>, ui: &HandUi<'_>) -> Option<Notice> {
    let (text, is_bad, retries, logs_in) = match (info, ui.unread) {
        (None, None) => (READING.to_owned(), false, false, false),
        (None, Some(why)) => (
            why.to_owned(),
            ui.is_logged_in,
            ui.is_logged_in,
            !ui.is_logged_in,
        ),
        (Some(_), Some(why)) => (format!("{why} {OLD}"), true, true, false),
        (Some(info), None) => (one_line(info.problem.as_ref()?, ERROR), true, false, false),
    };
    Some(Notice {
        text,
        is_bad,
        retries,
        logs_in,
    })
}

/// What the page shows of this state, which is `None` until it was read.
pub fn view(info: Option<&HandInfo>, ui: &HandUi<'_>) -> HandView {
    let notice = notice(info, ui);
    let Some(info) = info else {
        return HandView {
            notice,
            ..HandView::default()
        };
    };
    let look = info.look.as_ref();
    let running = info.running.as_ref();
    let runs = |job| running.is_some_and(|running| running.job == job);
    let can_start = running.is_none() && !ui.is_deleting;
    let has_enough = look.is_some_and(|look| look.good >= ENOUGH);
    // The steps need the file that cannot be read. One that runs keeps its Stop.
    let works = info.base && info.problem.is_none();
    let learn_note = match look {
        _ if info.learning && !runs(HandJob::Learn) => ELSEWHERE.to_owned(),
        Some(look) if !has_enough => {
            let good = look.good;
            format!("Learning needs {ENOUGH} good lines. You have {good}.")
        }
        _ if ui.learn_end == Some(LearnEnd::Stopped) => STOPPED.to_owned(),
        _ => LEARN.to_owned(),
    };
    let readable = ui.learned.filter(|_| info.model).map(|learned| {
        let Learned {
            readable, words, ..
        } = learned;
        format!("{readable} of {words} test words can be read")
    });
    HandView {
        notice,
        base: !info.base,
        lines: works || (info.base && runs(HandJob::Look)),
        ask: works && look.is_some_and(|look| !look.ask.is_empty()),
        practice: works,
        learn: (works && look.is_some()) || (info.base && runs(HandJob::Learn)),
        result: info.model,
        remove: info.stored,
        counts: look.map(counts),
        missing: look.and_then(missing),
        below_lines: look.and_then(below_lines),
        running: running.map(|running| (running.job, running.value)),
        learn_note,
        is_first_time: !info.model,
        is_kept: info.model && ui.learn_end.is_some(),
        readable,
        before: info.model && info.before,
        can_start,
        can_learn: can_start && has_enough && !info.learning,
        can_swap: !ui.is_deleting && !info.learning && !runs(HandJob::Learn),
    }
}

fn count_points(strokes: &[Stroke]) -> usize {
    strokes.iter().map(|stroke| stroke.0.len()).sum()
}

/// The left, the top, the width and the height of the ink, with some room for the pen.
pub fn ink_box(strokes: &[Stroke]) -> [f32; 4] {
    let mut points = strokes.iter().flat_map(|stroke| &stroke.0);
    let Some(&[x, y]) = points.next() else {
        return [0.0, 0.0, 1.0, 1.0];
    };
    let first = ([x, y], [x, y]);
    let ([left, top], [right, bottom]) = points.fold(first, |(least, most), [x, y]| {
        (
            [least[0].min(*x), least[1].min(*y)],
            [most[0].max(*x), most[1].max(*y)],
        )
    });
    let (width, height) = (right - left, bottom - top);
    // Very small ink is shown like a dot: its own size is next to nothing.
    let pad = match width.max(height) < 0.1 {
        true => 1.0,
        false => (height * 0.1).max(width * 0.01),
    };
    [left - pad, top - pad, width + 2.0 * pad, height + 2.0 * pad]
}

// What the page knows.

/// Where an answer counts: a right text makes a good line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Counted {
    Good,
    LeftOut,
}

impl Counted {
    fn of(self, look: &mut HandLook) -> &mut u64 {
        match self {
            Self::Good => &mut look.good,
            Self::LeftOut => &mut look.left_out,
        }
    }
}

/// An answer that can be taken back.
struct Undo {
    line: HandLine,
    /// Where the line was.
    at: usize,
    counted: Counted,
}

/// What is being saved.
enum Change {
    Answer(Undo),
    TakeBack,
}

struct Saving {
    change: Change,
    /// [`Hand::looks`] at the start.
    looks: u64,
}

/// The command that a button waits for. The number is [`Hand::answers`] at its start.
#[derive(Clone, Copy)]
enum Busy {
    Stop(HandJob, u64),
    Swap(u64),
    Export,
}

/// The last text that the model wrote. Without a seed it is written in a new way.
struct Last {
    text: String,
    seed: Option<u64>,
}

/// All of it belongs to one place. The next place begins with a new one.
#[derive(Default)]
pub struct Hand {
    /// Somebody can see the page.
    is_open: bool,
    /// Counts the places and the deletes. An answer for another one is thrown away.
    place: u64,
    info: Option<HandInfo>,
    /// Why the last read failed. The state from before it stays.
    unread: Option<String>,
    /// The error of each place, the newest at the end. It stays until its place is used again.
    problems: Vec<(HandPlace, String)>,
    /// The line that shows.
    at: usize,
    /// Its text in the field.
    pub draft: String,
    /// What somebody typed to see it in their handwriting.
    pub own_text: String,
    saving: Option<Saving>,
    /// The answers since the last look.
    undo: Vec<Undo>,
    /// Somebody went to another line, and nothing else happened since then.
    has_moved: bool,
    /// The step that did not say yet how it ended.
    job: Option<HandJob>,
    /// The sentences to copy, once somebody asked for them.
    sentences: Option<Vec<String>>,
    is_finding: bool,
    /// How well the model in use can be read, when it was learned in this run.
    learned: Option<Learned>,
    learn_end: Option<LearnEnd>,
    /// What the model wrote, while the page is there.
    sample: Option<Written>,
    last: Option<Last>,
    /// The text and the seed that it writes now.
    writes: Option<(String, u64)>,
    /// Where the model was exported to.
    exported: Option<String>,
    busy: Option<Busy>,
    asks: bool,
    is_deleting: bool,

    /// Counts the reads. An older one is thrown away.
    reads: u64,
    is_reading: bool,
    /// The line whose ink the read asked for.
    read_from: Option<String>,
    /// Counts the answers for lines, also the failed ones: they can be saved all the same.
    answers: u64,
    /// `answers` at the start of the step that runs.
    answers_at_start: u64,
    /// A state came while an answer was being saved.
    read_after_save: bool,
    /// The step that starts made a read too old.
    read_after_start: bool,
    /// The sample is missing. It is written after the next read.
    needs_sample: bool,
    /// A learning is done. What the model is comes with the next read.
    needs_model: bool,
    /// Counts the looks.
    looks: u64,
    finds: u64,
    written: u64,
    seed: u64,
}

silent!(Hand);

impl Hand {
    fn ask(&self, ask: HandAsk) -> Vec<Ask> {
        vec![Ask::Hand(self.place, ask)]
    }

    pub(super) fn view(&self, is_logged_in: bool) -> HandView {
        let ui = HandUi {
            unread: self.unread.as_deref(),
            is_logged_in,
            learned: self.learned.as_ref(),
            learn_end: self.learn_end,
            is_deleting: self.is_deleting,
        };
        let mut view = view(self.info.as_ref(), &ui);
        // The last answer can be taken back after the last line.
        view.ask |= view.lines && self.can_undo();
        view
    }

    pub(super) fn said(&self, view: &HandView) -> String {
        if self.is_deleting {
            return DELETING.to_owned();
        }
        if self.has_moved {
            return self.head().map_or(ALL_SEEN.to_owned(), |(_, place)| place);
        }
        if let Some((_, why)) = self.problems.last() {
            return why.clone();
        }
        if self.learn_end == Some(LearnEnd::Stopped) {
            return STOPPED.to_owned();
        }
        if let Some(notice) = view.notice.as_ref().filter(|_| self.has_notice()) {
            return notice.text.clone();
        }
        let last = view.readable.as_ref().or(view.counts.as_ref());
        last.cloned().unwrap_or_default()
    }

    /// Something is wrong, and it is more than that the state comes soon.
    fn has_notice(&self) -> bool {
        let problem = self.info.as_ref().and_then(|info| info.problem.as_ref());
        self.unread.is_some() || problem.is_some()
    }

    /// Counts the accounts and data folders, and the deletes: whose handwriting this is.
    pub fn place(&self) -> u64 {
        self.place
    }

    pub fn info(&self) -> Option<&HandInfo> {
        self.info.as_ref()
    }

    fn look(&mut self) -> Option<&mut HandLook> {
        self.info.as_mut()?.look.as_mut()
    }

    /// The lines to look at.
    pub fn lines(&self) -> &[HandLine] {
        let look = self.info.as_ref().and_then(|info| info.look.as_ref());
        look.map_or(&[], |look| &look.ask)
    }

    /// The line that shows.
    pub fn line(&self) -> Option<&HandLine> {
        self.lines().get(self.at)
    }

    /// Whether the ink of the line that shows is still being read.
    pub fn is_loading(&self) -> bool {
        let has_no_ink = self.line().is_some_and(|line| line.strokes.is_empty());
        has_no_ink && (self.is_reading || self.read_after_start)
    }

    /// Its place in [`lines`](Self::lines).
    pub fn at(&self) -> usize {
        self.at
    }

    pub fn problems(&self) -> impl Iterator<Item = (HandPlace, &str)> {
        self.problems.iter().map(|(place, why)| (*place, &**why))
    }

    pub fn problem(&self, place: HandPlace) -> Option<&str> {
        let mut all = self.problems();
        all.find(|(of, _)| *of == place).map(|(_, why)| why)
    }

    /// The error of a place, or what it says else.
    fn or_problem<'a>(&'a self, place: HandPlace, text: Cow<'a, str>) -> (Cow<'a, str>, Tone) {
        match self.problem(place) {
            Some(why) => (why.into(), Tone::Bad),
            None => (text, Tone::Plain),
        }
    }

    /// Below "Model". Look and Learn need the base model too: their error shows here when it is gone.
    pub fn base_problem(&self) -> Option<&str> {
        let places = [HandPlace::Pull, HandPlace::Look, HandPlace::Learn];
        places.into_iter().find_map(|place| self.problem(place))
    }

    /// The counts of the last look, or why there are none.
    pub fn look_note<'a>(&'a self, view: &'a HandView) -> (Cow<'a, str>, Tone) {
        match &view.counts {
            Some(counts) => (counts.into(), Tone::Plain),
            None => self.or_problem(HandPlace::Look, LOOK.into()),
        }
    }

    /// Why a new look failed, while the counts of the last one show.
    pub fn look_problem(&self, view: &HandView) -> Option<&str> {
        let problem = self.problem(HandPlace::Look);
        problem.filter(|_| view.counts.is_some())
    }

    pub fn learn_note<'a>(&'a self, view: &'a HandView) -> (Cow<'a, str>, Tone) {
        self.or_problem(HandPlace::Learn, view.learn_note.as_str().into())
    }

    /// Where the line that shows is from, and its place in the lines.
    pub fn head(&self) -> Option<(String, String)> {
        let line = self.line()?;
        let from = format!("{}, page {}", one_line(&line.note, NAME), line.page);
        Some((from, format!("{} of {}", self.at + 1, self.lines().len())))
    }

    fn clear(&mut self, place: HandPlace) {
        self.problems.retain(|(of, _)| *of != place);
    }

    fn fail(&mut self, place: HandPlace, why: &str) {
        self.clear(place);
        self.has_moved = false;
        self.problems.push((place, one_line(why, ERROR)));
    }

    // The page and its place.

    /// The page opens, or somebody wants to read the state again.
    pub fn open(&mut self) -> Vec<Ask> {
        self.is_open = true;
        self.asks = false;
        self.has_moved = false;
        self.needs_sample = true;
        self.read()
    }

    /// The page is gone. What runs goes on, and the ink is read again with the page.
    pub(super) fn close(&mut self) {
        self.is_open = false;
        self.is_reading = false;
        self.asks = false;
        self.own_text.clear();
        self.sample = None;
        self.drop_ink();
    }

    fn drop_ink(&mut self) {
        let look = self.info.as_mut().and_then(|info| info.look.as_mut());
        let lines = look.into_iter().flat_map(|look| &mut look.ask);
        let saving = self
            .saving
            .as_mut()
            .and_then(|saving| match &mut saving.change {
                Change::Answer(undo) => Some(&mut undo.line),
                Change::TakeBack => None,
            });
        let undo = self.undo.iter_mut().map(|undo| &mut undo.line);
        for line in lines.chain(saving).chain(undo) {
            line.strokes = Vec::new();
        }
    }

    /// How many points of ink are in the memory.
    pub fn points(&self) -> usize {
        let undo = self.undo.iter().map(|undo| &undo.line);
        let saving = self
            .saving
            .iter()
            .filter_map(|saving| match &saving.change {
                Change::Answer(undo) => Some(&undo.line),
                Change::TakeBack => None,
            });
        let lines = self.lines().iter().chain(undo).chain(saving);
        let sample = self.sample.iter().map(|written| &written.strokes);
        let ink = lines.map(|line| &line.strokes).chain(sample);
        ink.map(|strokes| count_points(strokes)).sum()
    }

    /// Another account or data folder: nothing of the one before is left.
    pub(super) fn another_place(&mut self) -> Vec<Ask> {
        self.reset();
        match self.is_open {
            true => self.open(),
            false => Vec::new(),
        }
    }

    fn reset(&mut self) {
        *self = Self {
            is_open: self.is_open,
            place: self.place + 1,
            seed: self.seed,
            ..Self::default()
        };
    }

    // The state.

    /// Without the page nobody needs it: it is read when the page opens.
    fn read(&mut self) -> Vec<Ask> {
        if !self.is_open {
            return Vec::new();
        }
        self.reads += 1;
        self.is_reading = true;
        self.read_from = self.line().map(|line| line.id.clone());
        self.ask(HandAsk::Read {
            number: self.reads,
            from: self.read_from.clone(),
        })
    }

    /// Reads the ink of the next lines while there is still some, so nobody waits for it.
    fn more_ink(&mut self) -> Vec<Ask> {
        let next = self.lines().iter().cycle().skip(self.at);
        let next = next.take(self.lines().len().min(EARLY + 1));
        let needs = next.into_iter().any(|line| line.strokes.is_empty());
        match needs && !self.is_reading && !self.is_saving() {
            true => self.read(),
            false => Vec::new(),
        }
    }

    /// Takes the ink that is missing, and drops the one of lines that are not near.
    fn take_ink(&mut self, from: HandInfo) {
        let lines = from.look.into_iter().flat_map(|look| look.ask);
        let lines = lines.filter(|line| !line.strokes.is_empty());
        let mut ink: HashMap<_, _> = lines.map(|line| (line.id, line.strokes)).collect();
        let at = self.at;
        let Some(look) = self.look() else { return };
        for line in look.ask.iter_mut().filter(|line| line.strokes.is_empty()) {
            line.strokes = ink.remove(&line.id).unwrap_or_default();
        }
        look.keep_ink(at);
    }

    /// Somebody goes to another line.
    fn go_to(&mut self, at: usize) {
        self.show(at);
        self.has_moved = true;
    }

    /// Shows the line at `at`, or the first one after the last.
    fn show(&mut self, at: usize) {
        self.at = if at < self.lines().len() { at } else { 0 };
        self.draft = self
            .line()
            .map(|line| line.text.clone())
            .unwrap_or_default();
    }

    /// A state from the core. The line that shows stays, with what was typed.
    fn take(&mut self, info: HandInfo) {
        self.reads += 1;
        self.is_reading = false;
        self.unread = None;
        let id = self.line().map(|line| line.id.clone());
        let running = info.running.as_ref().map(|running| running.job);
        self.job = running.or(self.job);
        // A learning that this app did not start can change the model.
        if !info.model || (info.learning && running != Some(HandJob::Learn)) {
            self.learned = None;
        }
        let before = self.info.replace(info);
        match self
            .lines()
            .iter()
            .position(|line| Some(&line.id) == id.as_ref())
        {
            Some(at) => self.at = at,
            None => self.show(0),
        }
        if let Some(before) = before {
            self.take_ink(before);
        }
        if !self.is_open {
            self.drop_ink();
        }
    }

    /// Takes the state from the end of a command or a step. `before` is [`Hand::answers`] at its start: a
    /// later answer can be missing in it, so the state is read again.
    fn take_end(&mut self, info: HandInfo, before: u64) -> Vec<Ask> {
        self.take(info);
        if self.saving.is_some() {
            self.read_after_save = true;
            return Vec::new();
        }
        match self.answers == before {
            true => self.more_ink(),
            false => self.read(),
        }
    }

    /// Writes the sample when a read was waited for with it.
    fn after_read(&mut self) -> Vec<Ask> {
        if std::mem::take(&mut self.needs_model) {
            return self.new_model(None);
        }
        let has_model = self.info.as_ref().is_some_and(|info| info.model);
        let needs = std::mem::take(&mut self.needs_sample) && has_model;
        match needs && self.sample.is_none() && self.writes.is_none() {
            true => self.write_last(),
            false => Vec::new(),
        }
    }

    pub(super) fn answer(&mut self, place: u64, answer: HandAnswer) -> Vec<Ask> {
        if place != self.place {
            return Vec::new();
        }
        match answer {
            HandAnswer::Read(number, answer) => self.was_read(number, answer),
            HandAnswer::Started(job, answer) => self.has_started(job, answer),
            HandAnswer::Stopped(answer) => self.has_stopped(answer),
            HandAnswer::Saved(answer) => self.was_saved(answer),
            HandAnswer::Practice(number, answer) => self.found(number, answer),
            HandAnswer::Written(number, answer) => self.was_written(number, answer),
            HandAnswer::Swapped(answer) => self.was_swapped(answer),
            HandAnswer::Exported(answer) => self.was_exported(answer),
            HandAnswer::Deleted(answer) => self.was_deleted(answer),
        }
    }

    fn was_read(&mut self, number: u64, answer: Result<HandInfo, String>) -> Vec<Ask> {
        if !self.is_open {
            return Vec::new();
        }
        if number != self.reads {
            // The state is too old, but the ink of a line stays the same.
            if let Ok(info) = answer {
                self.take_ink(info);
            }
            return Vec::new();
        }
        self.is_reading = false;
        let mut asks = Vec::new();
        match answer {
            Ok(info) => {
                self.take(info);
                // Not for the same line again: the program has no more for it.
                if self.line().map(|line| &line.id) != self.read_from.as_ref() {
                    asks = self.more_ink();
                }
            }
            Err(why) => {
                self.has_moved = false;
                self.unread = Some(one_line(&why, ERROR));
            }
        }
        asks.extend(self.after_read());
        asks
    }

    // The steps.

    fn set_running(&mut self, running: Option<RunningJob>) {
        if let Some(info) = &mut self.info {
            info.running = running;
        }
    }

    fn running(&self) -> Option<HandJob> {
        let info = self.info.as_ref()?;
        info.running.as_ref().map(|running| running.job)
    }

    pub fn start(&mut self, job: HandJob) -> Vec<Ask> {
        if self.info.is_none() || self.running().is_some() || self.is_deleting {
            return Vec::new();
        }
        self.set_running(Some(RunningJob { job, value: 0.0 }));
        self.job = Some(job);
        self.answers_at_start = self.answers;
        self.clear(job.into());
        if job == HandJob::Learn {
            self.learn_end = None;
        }
        // A read from before the start does not know the step.
        self.read_after_start = self.is_reading;
        self.reads += 1;
        self.is_reading = false;
        self.ask(HandAsk::Start(job))
    }

    fn has_started(&mut self, job: HandJob, answer: Result<(), String>) -> Vec<Ask> {
        let reads_again = std::mem::take(&mut self.read_after_start);
        match answer {
            Ok(()) if reads_again => self.read(),
            Ok(()) => Vec::new(),
            Err(why) => {
                self.fail(job.into(), &why);
                self.set_running(None);
                self.job = None;
                self.read()
            }
        }
    }

    pub fn stop(&mut self) -> Vec<Ask> {
        let Some(job) = self.running().filter(|_| self.is_free()) else {
            return Vec::new();
        };
        self.busy = Some(Busy::Stop(job, self.answers));
        self.clear(job.into());
        self.ask(HandAsk::Stop)
    }

    fn has_stopped(&mut self, answer: Result<HandInfo, String>) -> Vec<Ask> {
        let Some(Busy::Stop(job, before)) = self.busy.take() else {
            return Vec::new();
        };
        match answer {
            Ok(info) => {
                // Else the learning ended by itself meanwhile, and that was heard.
                if job == HandJob::Learn && self.running().is_some() {
                    self.learn_end = Some(LearnEnd::Stopped);
                    self.has_moved = false;
                }
                self.take_end(info, before)
            }
            Err(why) => {
                self.fail(job.into(), &why);
                self.read()
            }
        }
    }

    /// Something happened to a step. It goes on without the page.
    pub fn hear(&mut self, news: HandNews) -> Vec<Ask> {
        match news {
            HandNews::Progress { job, value } => {
                // A late one, after a stop, does not show the step as running.
                if self.running() == Some(job) {
                    self.set_running(Some(RunningJob { job, value }));
                }
                Vec::new()
            }
            // It can be one of the account before, with its lines.
            HandNews::Done { job, .. } | HandNews::Failed { job, .. } if self.job != Some(job) => {
                self.read()
            }
            HandNews::Done { job, info, learned } => {
                self.job = None;
                self.has_ended(job, info, learned)
            }
            HandNews::Failed { job, done, text } => {
                self.job = None;
                self.has_failed(job, done, &text)
            }
        }
    }

    fn has_ended(&mut self, job: HandJob, info: HandInfo, learned: Option<Learned>) -> Vec<Ask> {
        self.has_moved = false;
        match job {
            // With the base model the steps that missed it can start again.
            HandJob::Pull => self.problems.clear(),
            HandJob::Look | HandJob::Learn => self.clear(job.into()),
        }
        let mut asks = match job {
            HandJob::Look => self.new_look(),
            HandJob::Pull | HandJob::Learn => Vec::new(),
        };
        asks.extend(self.take_end(info, self.answers_at_start));
        if job == HandJob::Learn {
            asks.extend(self.new_model(learned));
        }
        asks
    }

    fn has_failed(&mut self, job: HandJob, done: bool, why: &str) -> Vec<Ask> {
        self.fail(job.into(), why);
        self.set_running(None);
        let mut asks = Vec::new();
        match job {
            HandJob::Look if done => asks = self.new_look(),
            HandJob::Learn if done => {
                self.learned = None;
                self.needs_model = true;
            }
            HandJob::Learn => self.learn_end = Some(LearnEnd::Failed),
            HandJob::Pull | HandJob::Look => {}
        }
        asks.extend(self.read());
        asks
    }

    /// The lines were judged again: the answers are in it, and other letters can be rare now.
    fn new_look(&mut self) -> Vec<Ask> {
        self.undo.clear();
        self.looks += 1;
        match self.sentences {
            Some(_) => self.practise(),
            None => Vec::new(),
        }
    }

    /// Another model is in use: the text is written again with it.
    fn new_model(&mut self, learned: Option<Learned>) -> Vec<Ask> {
        self.learned = learned;
        self.learn_end = None;
        self.exported = None;
        self.sample = None;
        // What the model before writes now does not count.
        self.writes = None;
        if let Some(last) = &mut self.last {
            last.seed = None;
        }
        let has_model = self.info.as_ref().is_some_and(|info| info.model);
        match has_model && self.is_open {
            true => self.write_last(),
            false => Vec::new(),
        }
    }

    // The lines to look at.

    pub fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    pub fn can_skip(&self) -> bool {
        self.lines().len() > 1 && !self.is_deleting
    }

    /// The next line without an answer.
    pub fn skip(&mut self) -> Vec<Ask> {
        if self.can_skip() && !self.is_saving() {
            self.go_to(self.at + 1);
            return self.more_ink();
        }
        Vec::new()
    }

    pub fn can_say_right(&self) -> bool {
        self.can_leave_out() && !self.draft.trim().is_empty()
    }

    /// The text in the field is right.
    pub fn right(&mut self) -> Vec<Ask> {
        match self.can_say_right() {
            true => self.save_line(Counted::Good, Some(self.draft.trim().to_owned())),
            false => Vec::new(),
        }
    }

    /// Nobody can answer for a line whose ink is still being read.
    pub fn can_leave_out(&self) -> bool {
        self.line().is_some_and(|line| !line.strokes.is_empty()) && !self.is_deleting
    }

    pub fn leave_out(&mut self) -> Vec<Ask> {
        match self.can_leave_out() {
            true => self.save_line(Counted::LeftOut, None),
            false => Vec::new(),
        }
    }

    fn save_line(&mut self, counted: Counted, text: Option<String>) -> Vec<Ask> {
        let Some(line) = self.line().cloned() else {
            return Vec::new();
        };
        let ask = HandAsk::Save {
            id: line.id.clone(),
            text,
            leave_out: counted == Counted::LeftOut,
        };
        let at = self.at;
        self.save(Change::Answer(Undo { line, at, counted }), ask)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() && !self.is_deleting
    }

    /// Takes the last answer back.
    pub fn undo(&mut self) -> Vec<Ask> {
        let Some(last) = self.undo.last() else {
            return Vec::new();
        };
        let ask = HandAsk::Save {
            id: last.line.id.clone(),
            text: None,
            leave_out: false,
        };
        self.save(Change::TakeBack, ask)
    }

    /// Saves one at a time.
    fn save(&mut self, change: Change, ask: HandAsk) -> Vec<Ask> {
        if self.is_saving() || self.is_deleting {
            return Vec::new();
        }
        self.saving = Some(Saving {
            change,
            looks: self.looks,
        });
        self.clear(HandPlace::Ask);
        self.ask(ask)
    }

    fn was_saved(&mut self, answer: Result<(), String>) -> Vec<Ask> {
        let Some(Saving { change, looks }) = self.saving.take() else {
            return Vec::new();
        };
        self.answers += 1;
        let mut reads_again = std::mem::take(&mut self.read_after_save) || self.is_reading;
        match answer {
            Err(why) => {
                self.fail(HandPlace::Ask, &why);
                reads_again = true;
            }
            // After a new look only the core knows whether the answer is in the counts.
            Ok(()) if looks != self.looks => reads_again = true,
            Ok(()) => reads_again |= self.count(change),
        }
        match reads_again {
            true => self.read(),
            false => self.more_ink(),
        }
    }

    /// Counts what was saved, as `notedown hand status` does it. Says whether the state has to be read.
    fn count(&mut self, change: Change) -> bool {
        match change {
            Change::Answer(undo) => {
                let id = &undo.line.id;
                if let Some(look) = self.look()
                    && let Some(at) = look.ask.iter().position(|line| line.id == *id)
                {
                    look.ask.remove(at);
                    *undo.counted.of(look) += 1;
                }
                self.go_to(undo.at);
                self.undo.push(undo);
                self.drop_old_undo_ink();
                false
            }
            Change::TakeBack => {
                let Some(undo) = self.undo.pop() else {
                    return false;
                };
                let id = undo.line.id.clone();
                // Its ink went with the page.
                let has_no_ink = undo.line.strokes.is_empty();
                if let Some(look) = self.look()
                    && !look.ask.iter().any(|line| line.id == id)
                {
                    let good = undo.counted.of(look);
                    *good = good.saturating_sub(1);
                    look.ask.insert(undo.at.min(look.ask.len()), undo.line);
                }
                let at = self.lines().iter().position(|line| line.id == id);
                self.go_to(at.unwrap_or(0));
                has_no_ink
            }
        }
    }

    /// Only the newest answers keep their ink. Who takes back more waits for a read.
    fn drop_old_undo_ink(&mut self) {
        let mut points = 0;
        for undo in self.undo.iter_mut().rev() {
            points += count_points(&undo.line.strokes);
            if points > UNDO_POINTS {
                undo.line.strokes = Vec::new();
            }
        }
    }

    /// Below the field: what to do, or why the last answer was not saved.
    pub fn ask_note(&self) -> (Cow<'_, str>, Tone) {
        let text = if self.line().is_some() { CORRECT } else { "" };
        self.or_problem(HandPlace::Ask, text.into())
    }

    // The practice.

    /// The sentences to copy.
    pub fn sentences(&self) -> Option<&[String]> {
        self.sentences.as_deref()
    }

    pub fn is_finding(&self) -> bool {
        self.is_finding
    }

    pub fn practise(&mut self) -> Vec<Ask> {
        if self.is_deleting {
            return Vec::new();
        }
        self.finds += 1;
        self.is_finding = true;
        self.clear(HandPlace::Practice);
        self.ask(HandAsk::Practise(self.finds, SENTENCES))
    }

    fn found(&mut self, number: u64, answer: Result<Vec<String>, String>) -> Vec<Ask> {
        if number != self.finds {
            return Vec::new();
        }
        self.is_finding = false;
        match answer {
            Ok(sentences) => {
                self.sentences = Some(sentences);
                Vec::new()
            }
            Err(why) => {
                self.fail(HandPlace::Practice, &why);
                self.read()
            }
        }
    }

    pub fn practice_note(&self) -> (Cow<'_, str>, Tone) {
        let look = self.info.as_ref().and_then(|info| info.look.as_ref());
        let text = match look {
            _ if self.is_finding => FINDING.into(),
            Some(look) if look.rare.is_empty() => ENOUGH_LETTERS.into(),
            Some(look) => {
                let letters: Vec<_> = look.rare.chars().map(String::from).collect();
                format!("{RARE}: {}", letters.join(" ")).into()
            }
            None => format!("{RARE}.").into(),
        };
        self.or_problem(HandPlace::Practice, text)
    }

    // The result.

    /// What the model wrote last, and its text.
    pub fn sample(&self) -> Option<(&Written, &str)> {
        let last = self.last.as_ref()?;
        Some((self.sample.as_ref()?, &last.text))
    }

    pub fn is_writing(&self) -> bool {
        self.writes.is_some()
    }

    /// Writes `text` in the own hand, each time in another way. Without a text the last one again.
    pub fn write(&mut self, text: &str) -> Vec<Ask> {
        if self.is_writing() || self.is_deleting {
            return Vec::new();
        }
        let last = self.last.as_ref().map(|last| last.text.as_str());
        let text = match text.trim() {
            "" => last.unwrap_or(FIRST_SAMPLE),
            text => text,
        };
        self.begin_write(text.to_owned(), None)
    }

    /// Writes the last text again. When the model is the same, it looks the same.
    fn write_last(&mut self) -> Vec<Ask> {
        match &self.last {
            Some(last) => self.begin_write(last.text.clone(), last.seed),
            None => self.begin_write(FIRST_SAMPLE.to_owned(), None),
        }
    }

    fn begin_write(&mut self, text: String, seed: Option<u64>) -> Vec<Ask> {
        let seed = seed.unwrap_or_else(|| {
            self.seed += 1;
            self.seed
        });
        self.written += 1;
        self.writes = Some((text.clone(), seed));
        self.clear(HandPlace::Write);
        self.ask(HandAsk::Write {
            number: self.written,
            text,
            seed,
        })
    }

    fn was_written(&mut self, number: u64, answer: Result<Written, String>) -> Vec<Ask> {
        if number != self.written {
            return Vec::new();
        }
        let Some((text, seed)) = self.writes.take() else {
            return Vec::new();
        };
        match answer {
            Ok(written) => {
                let seed = Some(seed);
                self.last = Some(Last { text, seed });
                self.sample = self.is_open.then_some(written);
                Vec::new()
            }
            Err(why) => {
                self.fail(HandPlace::Write, &why);
                self.read()
            }
        }
    }

    pub fn write_note(&self) -> (Cow<'_, str>, Tone) {
        let text = if self.is_writing() { WRITING } else { TRY };
        self.or_problem(HandPlace::Write, text.into())
    }

    /// Whether a stop of the step that runs would be heard now.
    pub fn can_stop(&self) -> bool {
        self.running().is_some() && self.is_free()
    }

    /// Nothing of the result or a stop is waited for, and nothing is deleted.
    fn is_free(&self) -> bool {
        self.busy.is_none() && !self.is_deleting
    }

    /// The step whose stop runs, or the swap, or the export.
    pub fn busy_with(&self) -> Option<HandPlace> {
        self.busy.map(|busy| match busy {
            Busy::Stop(job, _) => job.into(),
            Busy::Swap(_) => HandPlace::Swap,
            Busy::Export => HandPlace::Export,
        })
    }

    pub fn swap_note(&self) -> (Cow<'_, str>, Tone) {
        self.or_problem(HandPlace::Swap, SWAP.into())
    }

    /// Uses the model before again.
    pub fn swap(&mut self) -> Vec<Ask> {
        if !self.is_free() {
            return Vec::new();
        }
        self.busy = Some(Busy::Swap(self.answers));
        self.clear(HandPlace::Swap);
        self.ask(HandAsk::Swap)
    }

    fn was_swapped(&mut self, answer: Result<HandInfo, String>) -> Vec<Ask> {
        let Some(Busy::Swap(before)) = self.busy.take() else {
            return Vec::new();
        };
        match answer {
            Ok(info) => {
                let mut asks = self.take_end(info, before);
                asks.extend(self.new_model(None));
                asks
            }
            Err(why) => {
                self.fail(HandPlace::Swap, &why);
                // The models can be swapped all the same.
                self.learned = None;
                self.read()
            }
        }
    }

    pub fn exported(&self) -> Option<&str> {
        self.exported.as_deref()
    }

    pub fn export_note(&self) -> (Cow<'_, str>, Tone) {
        match (self.problem(HandPlace::Export), &self.exported) {
            (None, Some(path)) => (format!("Saved to {path}").into(), Tone::Fine),
            _ => self.or_problem(HandPlace::Export, EXPORT.into()),
        }
    }

    pub fn export(&mut self) -> Vec<Ask> {
        if !self.is_free() {
            return Vec::new();
        }
        self.busy = Some(Busy::Export);
        self.exported = None;
        self.clear(HandPlace::Export);
        self.ask(HandAsk::Export)
    }

    fn was_exported(&mut self, answer: Result<Option<PathBuf>, String>) -> Vec<Ask> {
        self.busy = None;
        match answer {
            Ok(path) => {
                self.exported = path.map(|path| path.display().to_string());
                Vec::new()
            }
            Err(why) => {
                self.fail(HandPlace::Export, &why);
                self.read()
            }
        }
    }

    // Delete.

    pub fn is_deleting(&self) -> bool {
        self.is_deleting
    }

    pub fn delete_note(&self) -> (Cow<'_, str>, Tone) {
        let text = if self.is_deleting { DELETING } else { DELETE };
        self.or_problem(HandPlace::Delete, text.into())
    }

    /// Asks before everything is deleted.
    pub fn ask_delete(&mut self) {
        let is_stored = self.info.as_ref().is_some_and(|info| info.stored);
        self.asks = is_stored && !self.is_deleting;
    }

    /// Whether the question is open.
    pub fn asks(&self) -> bool {
        self.asks
    }

    /// The question was answered with no.
    pub fn keep(&mut self) {
        self.asks = false;
    }

    /// The question was answered with yes.
    pub fn delete(&mut self) -> Vec<Ask> {
        if !std::mem::take(&mut self.asks) || self.is_deleting {
            return Vec::new();
        }
        self.is_deleting = true;
        self.clear(HandPlace::Delete);
        self.ask(HandAsk::Delete)
    }

    fn was_deleted(&mut self, answer: Result<HandInfo, String>) -> Vec<Ask> {
        match answer {
            Ok(info) => {
                self.reset();
                self.take(info);
                Vec::new()
            }
            Err(why) => {
                self.is_deleting = false;
                self.fail(HandPlace::Delete, &why);
                self.read()
            }
        }
    }
}
