//! `notedown hand`: the own hand for the Mac app, which starts these commands as child
//! processes.
//!
//! Texts and strokes are private. They come over stdin and leave only on stdout, as one JSON
//! object per line. They are never in an argument or on stderr.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow};
use notedown_hand::{Answer, Collected, Control, Drawn, Error, HandFolder, Look, Model, Stroke};
use notedown_pipeline::mcp::resolve_account;
use notedown_pipeline::setup::{Setup, local_accounts};
use notedown_pipeline::store::TextStore;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The most bytes that are read from stdin.
const MAX_INPUT: u64 = 4 * 1024 * 1024;

/// The time between two looks at how far a long work is.
const STEP: Duration = Duration::from_millis(250);

#[derive(clap::Args)]
pub struct HandArgs {
    #[command(subcommand)]
    action: HandAction,
    /// The data folder (default: $NOTEDOWN_DATA, else ~/notedown-data)
    #[arg(long, value_name = "DIR", global = true)]
    data: Option<PathBuf>,
    /// The account slug (can be left out when the data folder has only one account)
    #[arg(long, global = true)]
    account: Option<String>,
    /// Stop when the process PID is no longer the parent (for the Mac app)
    #[arg(long, value_name = "PID", hide = true, global = true)]
    exit_with_parent: Option<u32>,
}

#[derive(clap::Subcommand)]
enum HandAction {
    /// Print what is there: the base model, the own model, the last look and whether a learning
    /// runs. Creates and changes nothing
    Status,
    /// Download the base model that every hand starts from (15 MB)
    Pull,
    /// Find the written lines in the notes and check which ones are good to learn from
    Look,
    /// Keep the answer for a line. stdin: {"id", "text"} with the right text, {"id",
    /// "leaveOut": true} to not learn from it, or {"id"} to take the answer back
    Answer,
    /// Print sentences to copy by hand, for the letters that are still rare
    Practice {
        /// The most sentences to print
        #[arg(long, value_name = "N")]
        count: usize,
    },
    /// Add a line that was drawn with a pen. stdin: {"text", "strokes"}
    Draw,
    /// Learn the hand from the good lines. Takes minutes
    Learn,
    /// Write a line in the own hand. stdin: {"text", "seed"}
    Write,
    /// Use the model before the last learning again
    Swap,
    /// Delete the answers, the drawn lines and the models of the account
    Delete,
}

/// The answer of `hand status`.
#[derive(Default, Serialize)]
struct Status {
    base: bool,
    model: bool,
    before: bool,
    look: Option<LookJson>,
    learning: bool,
    /// There is something that Delete removes, also when all of the above is missing.
    stored: bool,
    /// Why there is no look: a file cannot be read. It says what to do.
    problem: Option<String>,
}

/// A look as it is printed and kept. In look.json `ask` has every line to ask about; the
/// answers that came later are applied when it is read.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LookJson {
    good: usize,
    ask: Vec<AskLine>,
    left_out: usize,
    waiting: usize,
    unreadable: usize,
    landscape: usize,
    practice: usize,
    rare: String,
}

#[derive(Serialize, Deserialize)]
struct AskLine {
    id: String,
    text: String,
    note: String,
    page: usize,
    strokes: Vec<Stroke>,
}

impl From<Look> for LookJson {
    fn from(look: Look) -> LookJson {
        let line = |line: notedown_hand::Line| AskLine {
            id: line.id,
            text: line.text,
            note: line.note,
            page: line.page,
            strokes: rounded(line.strokes),
        };
        LookJson {
            good: look.good,
            ask: look.ask.into_iter().map(line).collect(),
            left_out: look.left_out,
            waiting: look.waiting,
            unreadable: look.unreadable,
            landscape: look.landscape,
            practice: look.practice,
            rare: look.rare.into_iter().collect(),
        }
    }
}

impl LookJson {
    /// Counts the lines that have an answer now, without judging them again.
    fn apply(&mut self, answers: &BTreeMap<String, Answer>) {
        self.ask.retain(|line| {
            match answers.get(&line.id) {
                Some(Answer::Text(_)) => self.good += 1,
                Some(Answer::LeaveOut) => self.left_out += 1,
                None => return true,
            }
            false
        });
    }
}

/// To 1 decimal: enough to show the ink.
fn rounded(mut strokes: Vec<Stroke>) -> Vec<Stroke> {
    for v in strokes.iter_mut().flatten().flatten() {
        *v = (*v * 10.0).round() / 10.0;
    }
    strokes
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AnswerInput {
    id: String,
    text: Option<String>,
    #[serde(default)]
    leave_out: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteInput {
    text: String,
    seed: u64,
}

/// The JSON object on stdin. The errors never quote it.
fn input<T: DeserializeOwned>() -> Result<T> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(MAX_INPUT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| anyhow!("the input cannot be read"))?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err(anyhow!("the input is larger than 4 MB"));
    }
    serde_json::from_slice(&bytes).map_err(|_| not_valid())
}

fn not_valid() -> anyhow::Error {
    anyhow!("the input is not valid")
}

fn print(value: &impl Serialize) {
    super::print_json_line(&serde_json::to_string(value).expect("plain values serialize"));
}

/// Prints `{"progress": ...}` from 0 to 1, only when it grew.
struct Progress(Option<f64>);

impl Progress {
    fn start() -> Progress {
        let mut progress = Progress(None);
        progress.show(0.0);
        progress
    }

    fn show(&mut self, value: f64) {
        let value = (value * 1000.0).round() / 1000.0;
        if self.0.is_none_or(|last| value > last) {
            self.0 = Some(value);
            print(&json!({ "progress": value }));
        }
    }

    /// Does `work` and shows its progress as the part from `from` to 1.
    fn follow<T: Send>(&mut self, from: f64, work: impl FnOnce(&Control) -> T + Send) -> T {
        let control = &Control::new();
        std::thread::scope(|scope| {
            let (working, ended) = channel::<()>();
            let worker = scope.spawn(move || {
                // Dropped at the end, also by a panic. This wakes the loop below.
                let _working = working;
                work(control)
            });
            while ended.recv_timeout(STEP) == Err(RecvTimeoutError::Timeout) {
                self.show(from + (1.0 - from) * control.progress());
            }
            self.show(from + (1.0 - from) * control.progress());
            worker
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }
}

/// One account.
struct Account {
    data: PathBuf,
    slug: String,
    hand: HandFolder,
}

impl Account {
    fn open(data: Option<PathBuf>, account: Option<&str>) -> Result<Account> {
        let data = super::data_dir(data)?;
        let slug = resolve_account(&data, account)?;
        let hand = HandFolder::at(&data, &slug)?;
        Ok(Account { data, slug, hand })
    }

    /// Before anything that ends in a write: the folder is claimed, and the account is still
    /// there after it. So a command that began before the account was removed, or before a
    /// delete, saves nothing after it.
    fn claim(&self) -> Result<()> {
        self.hand.claim()?;
        self.still_there()
    }

    fn still_there(&self) -> Result<()> {
        resolve_account(&self.data, Some(&self.slug))?;
        Ok(())
    }

    /// The written lines of the notes. `progress` gets the notes done and all notes.
    fn lines(&self, progress: &mut dyn FnMut(usize, usize)) -> Result<Collected> {
        let setup = Setup::load(&self.data)?;
        // `at` reads the store where it is and creates nothing.
        let store = TextStore::at(&self.data, &self.slug)?;
        Ok(notedown_hand::collect(
            &*setup.source,
            &store,
            &self.slug,
            progress,
        )?)
    }

    /// As [`lines`](Self::lines), shown as the part of `progress` up to `to`.
    fn lines_up_to(&self, to: f64, progress: &mut Progress) -> Result<Collected> {
        self.lines(&mut |done, all| progress.show(to * done as f64 / all as f64))
    }

    /// The last look with the answers of now. `None` when there is none or it is damaged: it
    /// can be made again.
    fn last_look(&self) -> Result<Option<LookJson>> {
        let value = match self.hand.look() {
            Err(Error::Damaged { .. }) => None,
            other => other?,
        };
        // Also without a look: a new one needs them.
        let answers = self.hand.answers()?;
        let Some(mut look) = value.and_then(|v| serde_json::from_value::<LookJson>(v).ok()) else {
            return Ok(None);
        };
        look.apply(&answers);
        Ok(Some(look))
    }

    fn status(&self, base: bool) -> Result<Status> {
        // Before the models: when no learning runs, its model is already in place.
        let learning = self.hand.is_learning()?;
        // The model and the delete work without the look and the answers.
        let (look, problem) = match self.last_look() {
            Ok(look) => (look, None),
            Err(e) => (None, Some(e.to_string())),
        };
        Ok(Status {
            base,
            model: self.hand.has_model(),
            before: self.hand.has_before(),
            look,
            learning,
            stored: self.hand.has_stored()?,
            problem,
        })
    }

    fn look(&self) -> Result<Value> {
        let base = notedown_hand::load_base()?;
        self.claim()?;
        let mut progress = Progress::start();
        let lines = self.lines_up_to(0.5, &mut progress)?;
        let (answers, drawn) = (self.hand.answers()?, self.hand.drawn()?);
        let look = progress.follow(0.5, |control| {
            notedown_hand::look(&base, &lines, &answers, &drawn, control)
        })?;
        let mut look = LookJson::from(look);
        self.hand.save_look(&serde_json::to_value(&look)?)?;
        // Answers can have come while it judged.
        look.apply(&self.hand.answers()?);
        Ok(json!({ "look": look }))
    }

    fn learn(&self) -> Result<Value> {
        // Held to the end: a second learning is refused before any work.
        let _lock = self.hand.lock()?;
        self.still_there()?;
        let base = notedown_hand::load_base()?;
        let mut progress = Progress::start();
        let lines = self.lines_up_to(0.05, &mut progress)?;
        let (answers, drawn) = (self.hand.answers()?, self.hand.drawn()?);
        // Another one each time: with the same seed a failed learning fails again.
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos() as u64);
        let (model, went) = progress.follow(0.05, |control| {
            notedown_hand::learn(&base, &lines, &answers, &drawn, seed, control)
        })?;
        self.hand.keep_model(&model.to_bytes())?;
        Ok(json!({ "learned": {
            "used": went.used, "readable": went.readable, "words": went.words,
        }}))
    }

    fn practice(&self, count: usize) -> Result<Value> {
        let lines = self.lines(&mut |_, _| {})?;
        let (answers, drawn) = (self.hand.answers()?, self.hand.drawn()?);
        let (sentences, rare) = notedown_hand::practice(&lines, &answers, &drawn, count);
        let rare: String = rare.into_iter().collect();
        Ok(json!({ "sentences": sentences, "rare": rare }))
    }

    fn write(&self, input: &WriteInput) -> Result<Value> {
        let bytes = self
            .hand
            .model()?
            .ok_or_else(|| anyhow!("There is no model of this hand yet. Learn it first."))?;
        let model = Model::from_bytes(&bytes)
            .map_err(|_| anyhow!("The model of this hand is damaged. Learn it again."))?;
        // The message of the error names letters of the text.
        let line = notedown_hand::write(&model, &input.text, input.seed).map_err(|_| {
            anyhow!(
                "The text cannot be written: it is longer than 200 characters or has characters \
                 that cannot be written. Please change the text and try again."
            )
        })?;
        Ok(json!({ "strokes": line.strokes, "hardToRead": line.hard_to_read }))
    }
}

/// `hand status`. A data folder without an account has nothing yet, which is no error.
fn status(data: Option<PathBuf>, account: Option<&str>) -> Result<Status> {
    let data = super::data_dir(data)?;
    // Also false for a damaged one: a download replaces it.
    let base = notedown_hand::load_base().is_ok();
    if local_accounts(&data)?.is_empty() {
        return Ok(Status {
            base,
            ..Status::default()
        });
    }
    Account::open(Some(data), account)?.status(base)
}

fn pull() -> Result<Value> {
    let mut last: Option<Instant> = None;
    notedown_hand::pull_base(&mut |done, total| {
        if done >= total || last.is_none_or(|at| at.elapsed() >= STEP) {
            last = Some(Instant::now());
            let line = super::progress_json(notedown_hand::BASE.file_name, done, total);
            super::print_json_line(&line);
        }
    })?;
    Ok(json!({ "ready": true }))
}

pub fn hand_command(args: HandArgs) -> Result<ExitCode> {
    // SIGTERM ends the process as it is: every file changes with a rename at the end.
    super::exit_with_parent(args.exit_with_parent);
    // One line for the app. The messages say it all, so the causes below them are left out.
    run(args).map_err(|e| super::one_sentence(e.to_string()))?;
    Ok(ExitCode::SUCCESS)
}

fn run(args: HandArgs) -> Result<()> {
    let HandArgs { data, account, .. } = args;
    let account = account.as_deref();
    let open = |data| Account::open(data, account);
    let writer = |data| {
        let account = open(data)?;
        account.claim()?;
        anyhow::Ok(account)
    };
    let ok = json!({ "ok": true });
    let answer = match args.action {
        HandAction::Status => {
            print(&status(data, account)?);
            return Ok(());
        }
        HandAction::Pull => pull()?,
        HandAction::Look => open(data)?.look()?,
        HandAction::Answer => {
            // Before the input: it is for the account that is there now.
            let account = writer(data)?;
            let AnswerInput {
                id,
                text,
                leave_out,
            } = input()?;
            let answer = match (text, leave_out) {
                (Some(_), true) => return Err(not_valid()),
                (Some(text), false) => Some(Answer::Text(text)),
                (None, true) => Some(Answer::LeaveOut),
                (None, false) => None,
            };
            account.hand.answer(&id, answer)?;
            ok
        }
        HandAction::Practice { count } => open(data)?.practice(count)?,
        HandAction::Draw => {
            let account = writer(data)?;
            let line: Drawn = input()?;
            account.hand.add_drawn(line)?;
            ok
        }
        HandAction::Learn => open(data)?.learn()?,
        HandAction::Write => open(data)?.write(&input()?)?,
        HandAction::Swap => {
            writer(data)?.hand.swap_models()?;
            ok
        }
        HandAction::Delete => {
            open(data)?.hand.delete()?;
            ok
        }
    };
    print(&answer);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_is_printed_as_the_app_reads_it() {
        let line = notedown_hand::Line {
            id: "a".into(),
            text: "one".into(),
            strokes: vec![vec![[12.34, 0.05], [7.0, -1.26]]],
            note: "Diary".into(),
            page: 2,
        };
        let look = Look {
            good: 1,
            ask: vec![line],
            left_out: 2,
            waiting: 3,
            unreadable: 4,
            landscape: 5,
            practice: 6,
            rare: vec!['J', 'Q'],
        };
        assert_eq!(
            serde_json::to_value(LookJson::from(look)).unwrap(),
            json!({
                "good": 1, "leftOut": 2, "waiting": 3, "unreadable": 4, "landscape": 5,
                "practice": 6, "rare": "JQ",
                "ask": [{
                    "id": "a", "text": "one", "note": "Diary", "page": 2,
                    "strokes": [[[12.3, 0.1], [7.0, -1.3]]],
                }],
            })
        );
    }

    #[test]
    fn progress_gives_the_result_of_the_work() {
        let mut progress = Progress::start();
        progress.show(0.25);
        // It never goes back.
        progress.show(0.1);
        assert_eq!(progress.0, Some(0.25));
        assert_eq!(progress.follow(0.5, |control| control.progress()), 0.0);
        assert_eq!(progress.0, Some(0.5));
    }
}
