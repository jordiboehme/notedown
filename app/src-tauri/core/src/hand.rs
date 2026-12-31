//! The own hand (Settings > Handwriting): runs `notedown hand` for the logged-in account.
//!
//! The long jobs are the download of the base model, the look for lines and the learning. One
//! of them runs at a time, in a process group of its own, so Stop and Quit end it with
//! everything it started. The short commands have a time limit and may run next to it.
//!
//! Texts and strokes are private. They go to the program over stdin and come back on stdout,
//! never into an argument, a log, an error or a `Debug` output.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::io::{self, BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use serde::ser::{Error as _, SerializeMap};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::value::RawValue;
use serde_json::{Value, json, to_value};

use crate::config::AppConfig;
use crate::import_job::{job_error_text, wait_ended};
use crate::process::{self, SpawnFn};
use crate::save_markdown;
use crate::setup::{BAD_SLUG, LOG_IN_FIRST, valid_slug};

mod answer;

pub use answer::{HandInfo, HandLine, HandLook, INK_AHEAD, Practice, Stroke, Written};

pub const HAND_PROGRESS_EVENT: &str = "hand-progress";
pub const HAND_DONE_EVENT: &str = "hand-done";
pub const HAND_FAILED_EVENT: &str = "hand-failed";

/// What a second long job hears while one runs.
pub const JOB_RUNS: &str = "Another handwriting step is running.";
/// What Use the One Before hears while a model is learned.
pub const LEARNING: &str = "Your handwriting is being learned. Wait until it is done or stop it.";
/// What a job, a write or a second Delete hears while everything is deleted.
pub const DELETE_RUNS: &str = "Your handwriting is being deleted.";
/// What Export hears without a model.
pub const NO_MODEL: &str = "There is no model of your handwriting yet. Learn it first.";
/// What Export hears when the account changed while its dialog was open.
pub const OTHER_ACCOUNT: &str = "The account changed. Nothing was exported.";

const QUITTING: &str = "Notedown is quitting.";
const NOT_WRITTEN: &str = "An answer is still being saved. Try again.";
const NOT_STOPPED: &str = "The running step could not be stopped. Try again.";

/// How long a stopped job may take to end before SIGKILL. It has nothing to save: every file
/// changes with a rename.
pub const HAND_GRACE: Duration = Duration::from_secs(2);
/// How long a stop waits for the job to be gone after SIGKILL.
const GONE_WAIT: Duration = Duration::from_secs(5);
/// How long the end of a job waits for its last lines.
const DRAIN: Duration = Duration::from_secs(10);
/// The stderr lines a job keeps for its error text.
const STDERR_LINES: usize = 50;

/// The time limit of a command that reads and writes only small files.
const SHORT: Duration = Duration::from_secs(30);
/// `write` loads the model and tries a line more than once.
const WRITE: Duration = Duration::from_secs(60);
/// `practice` reads all notes.
const PRACTICE: Duration = Duration::from_secs(120);

/// A long job. Its name is also the action of `notedown hand`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HandJob {
    Pull,
    Look,
    Learn,
}

impl HandJob {
    fn action(self) -> &'static str {
        match self {
            HandJob::Pull => "pull",
            HandJob::Look => "look",
            HandJob::Learn => "learn",
        }
    }
}

/// The running job and how far it is, from 0 to 1.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunningJob {
    pub job: HandJob,
    pub value: f64,
}

/// The answer of `hand status` as it is, and the running job as `running`. As JSON it is both in
/// one object, for a web page. [`HandState::info`] reads it as a type.
///
/// It stays the text of the program: with the ink of thousands of lines a [`Value`] of it needs
/// more than ten times the memory. A clone shares it.
#[derive(Clone, PartialEq)]
pub struct HandState {
    answer: Arc<Vec<u8>>,
    running: Option<RunningJob>,
}

impl HandState {
    /// `answer` has to be a JSON object. The message of serde is dropped: it can quote it.
    fn new(answer: Vec<u8>, running: Option<RunningJob>) -> Result<Self, String> {
        match fields(&answer) {
            Ok(_) => Ok(Self {
                answer: Arc::new(answer),
                running,
            }),
            Err(_) => Err(process::UNKNOWN_ANSWER.to_owned()),
        }
    }
}

/// The fields of a JSON object, each as its text.
fn fields(answer: &[u8]) -> serde_json::Result<BTreeMap<String, &RawValue>> {
    serde_json::from_slice(answer)
}

impl Serialize for HandState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let fields = fields(&self.answer).map_err(|_| S::Error::custom(process::UNKNOWN_ANSWER))?;
        let mut map = serializer.serialize_map(Some(fields.len() + 1))?;
        for (name, value) in &fields {
            map.serialize_entry(name, value)?;
        }
        map.serialize_entry("running", &self.running)?;
        map.end()
    }
}

#[cfg(any(test, feature = "testing"))]
impl HandState {
    /// A state with `hand` as the answer of `hand status`, and no running job.
    pub fn for_test(hand: Value) -> Self {
        Self {
            answer: Arc::new(hand.to_string().into_bytes()),
            running: None,
        }
    }
}

/// Without the lines of the look: they are private.
impl fmt::Debug for HandState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HandState(running: {:?})", self.running)
    }
}

/// How a learning went: the lines it used, and how many of the test words can be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learned {
    pub used: u64,
    pub readable: u64,
    pub words: u64,
}

/// What a long job tells the page.
#[derive(Debug, Clone, PartialEq)]
pub enum HandEvent {
    Progress {
        job: HandJob,
        value: f64,
    },
    /// The job is done. `learned` only comes from a learning.
    Done {
        job: HandJob,
        status: HandState,
        learned: Option<Learned>,
    },
    /// `done`: the step itself went well, only the state could not be read after it.
    Failed {
        job: HandJob,
        done: bool,
        text: String,
    },
}

impl HandEvent {
    /// The name of the event and what it carries. An error can hold a part of it: it is not for
    /// a log.
    pub fn payload(&self) -> serde_json::Result<(&'static str, Value)> {
        Ok(match self {
            HandEvent::Progress { job, value } => (
                HAND_PROGRESS_EVENT,
                Value::from_iter([("job", to_value(job)?), ("value", to_value(value)?)]),
            ),
            HandEvent::Done {
                job,
                status,
                learned,
            } => (
                HAND_DONE_EVENT,
                Value::from_iter([
                    ("job", to_value(job)?),
                    ("status", to_value(status)?),
                    ("learned", to_value(learned)?),
                ]),
            ),
            HandEvent::Failed { job, done, text } => (
                HAND_FAILED_EVENT,
                Value::from_iter([
                    ("job", to_value(job)?),
                    ("done", to_value(done)?),
                    ("text", to_value(text)?),
                ]),
            ),
        })
    }
}

/// Gets every event. It must not block: the app only sends it into a channel.
pub type Sink = Arc<dyn Fn(&HandEvent) + Send + Sync>;

/// Reads the config as it is now.
pub type ReadConfig = Arc<dyn Fn() -> AppConfig + Send + Sync>;

/// The long jobs and the short commands. Cheap to clone; every clone is the same control.
#[derive(Clone)]
pub struct HandJobs {
    inner: Arc<Inner>,
}

struct Inner {
    spawn: SpawnFn,
    grace: Duration,
    config: ReadConfig,
    sink: Sink,
    run: Mutex<Run>,
    /// Signals the end of a job's process, of a job and of a write.
    changed: Condvar,
}

#[derive(Default)]
struct Run {
    /// The long job, from its spawn to its event.
    running: Option<Running>,
    /// The jobs that are over. A status from before the end of a job is old.
    ended: u64,
    /// The answers and swaps that are being written. A delete waits for them.
    writing: usize,
    /// No job and no write starts meanwhile.
    deleting: bool,
    /// After Quit nothing starts.
    quitting: bool,
}

struct Running {
    job: HandJob,
    place: Place,
    value: f64,
    /// The process and its group.
    pid: u32,
    /// The process is not reaped, so its number is still its own.
    alive: bool,
    /// Its end is no failure.
    stopped: bool,
}

impl Run {
    /// The job with the process `pid`, until it is over.
    fn of(&mut self, pid: u32) -> Option<&mut Running> {
        self.running.as_mut().filter(|r| r.pid == pid)
    }
}

/// A write that runs. Dropped also by a panic, so a delete never waits for a dead one.
struct Writing<'a>(&'a Inner);

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        lock(&self.0.run).writing -= 1;
        self.0.changed.notify_all();
    }
}

/// The delete that runs. Dropped also by a panic.
struct Deleting<'a>(&'a Inner);

impl Drop for Deleting<'_> {
    fn drop(&mut self) {
        lock(&self.0.run).deleting = false;
    }
}

/// The account in the config and its data folder.
#[derive(Clone, PartialEq, Eq)]
struct Place {
    data: PathBuf,
    slug: String,
}

impl Place {
    /// `hand <action> --data <dir> --account <slug>`. It also ends when the app dies.
    fn args(&self, action: &[&str]) -> Vec<String> {
        let (data, parent) = (self.data.to_string_lossy(), std::process::id().to_string());
        ["hand"]
            .iter()
            .chain(action)
            .chain(&["--data", &*data, "--account", &self.slug])
            .chain(&["--exit-with-parent", &parent])
            .map(|arg| (*arg).to_owned())
            .collect()
    }

    /// The model in use. An error without one, or when a link is in its place: what it points
    /// to is not ours.
    fn model(&self) -> Result<PathBuf, String> {
        let root = self.data.join("hand");
        let dir = root.join(&self.slug);
        let model = dir.join("mine.fchw");
        for path in [&root, &dir, &model] {
            match std::fs::symlink_metadata(path) {
                Ok(meta) if meta.is_symlink() => {
                    return Err(format!(
                        "{} is a link. Notedown does not read it.",
                        path.display()
                    ));
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(NO_MODEL.to_owned()),
                Err(e) => return Err(not_read(path, &e)),
            }
        }
        Ok(model)
    }
}

fn not_read(path: &Path, e: &io::Error) -> String {
    format!("{} could not be read: {e}", path.display())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl HandJobs {
    /// `grace` is the wait between SIGTERM and SIGKILL when a job is stopped.
    pub fn new(spawn: SpawnFn, grace: Duration, config: ReadConfig, sink: Sink) -> Self {
        Self {
            inner: Arc::new(Inner {
                spawn,
                grace,
                config,
                sink,
                run: Mutex::default(),
                changed: Condvar::new(),
            }),
        }
    }

    /// Starts a long job. Its progress and its end come as events.
    pub fn start(&self, job: HandJob) -> Result<(), String> {
        let mut run = lock(&self.inner.run);
        if run.quitting {
            return Err(QUITTING.to_owned());
        }
        // Read under the lock: a change of the account comes before this or sees the job.
        let place = self.inner.place()?;
        if run.deleting {
            return Err(DELETE_RUNS.to_owned());
        }
        if run.running.is_some() {
            return Err(JOB_RUNS.to_owned());
        }
        let child = (self.inner.spawn)(&place.args(&[job.action()]))
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("The notedown program could not start: {e}"))?;
        run.running = Some(Running {
            job,
            place: place.clone(),
            value: 0.0,
            pid: child.id(),
            alive: true,
            stopped: false,
        });
        drop(run);
        let inner = self.inner.clone();
        std::thread::spawn(move || inner.follow(job, &place, child));
        Ok(())
    }

    /// What is there for the logged-in account, and the running job.
    pub fn status(&self) -> Result<HandState, String> {
        loop {
            let ended = lock(&self.inner.run).ended;
            let place = self.inner.place()?;
            let state = self.inner.ask_status(&place)?;
            let run = lock(&self.inner.run);
            // A job that ended or a new account meanwhile makes the answer old, and the page
            // does not ask again by itself.
            if run.ended == ended && self.inner.is_place(&place) {
                let running = run.running.as_ref().filter(|r| r.place == place);
                let running = running.map(|r| RunningJob {
                    job: r.job,
                    value: r.value,
                });
                return Ok(HandState { running, ..state });
            }
        }
    }

    /// Whether a long job runs. Quit would cut it off.
    pub fn is_running(&self) -> bool {
        lock(&self.inner.run).running.is_some()
    }

    /// Ends the running job without an event. A job that ended by itself still sends its
    /// event. Answers what is there after it.
    pub fn stop(&self) -> Result<HandState, String> {
        self.inner.stop(|_| true)?;
        self.status()
    }

    /// Ends a job of another account than the one in the config. Called after each change of
    /// the account or the data folder.
    pub fn follow_account(&self) {
        if let Err(why) = self.inner.stop(|r| !self.inner.is_place(&r.place)) {
            eprintln!("notedown: a handwriting step of the account before: {why}");
        }
    }

    /// Ends the running job for good: nothing starts after it.
    pub fn quit(&self) {
        lock(&self.inner.run).quitting = true;
        if let Err(why) = self.inner.stop(|_| true) {
            eprintln!("notedown: the handwriting step: {why}");
        }
    }

    /// Keeps the answer for a line: the right text, or not to learn from it. Neither of them
    /// takes the answer back.
    pub fn answer(&self, id: &str, text: Option<&str>, leave_out: bool) -> Result<(), String> {
        let input = json!({ "id": id, "text": text, "leaveOut": leave_out });
        self.change("answer", Some(&input))
    }

    /// `{"sentences", "rare"}`: at most `count` sentences to copy. [`Practice::read`] reads it.
    pub fn practice(&self, count: usize) -> Result<Value, String> {
        self.call(&["practice", "--count", &count.to_string()], None, PRACTICE)
    }

    /// `{"strokes", "hardToRead"}`: `text` in the own hand. [`Written::read`] reads it.
    pub fn write(&self, text: &str, seed: u64) -> Result<Value, String> {
        let input = json!({ "text": text, "seed": seed });
        self.call(&["write"], Some(&input), WRITE)
    }

    /// Uses the model before the last learning again.
    pub fn swap(&self) -> Result<HandState, String> {
        let learning = |r: &Running| r.job == HandJob::Learn;
        if lock(&self.inner.run).running.as_ref().is_some_and(learning) {
            return Err(LEARNING.to_owned());
        }
        self.change("swap", None)?;
        self.status()
    }

    /// Deletes the answers and the models of the account. A running job ends first, a write is
    /// waited for, and none starts meanwhile: each would make the folder again.
    pub fn delete(&self) -> Result<HandState, String> {
        {
            let (place, _deleting) = self.inner.start_delete()?;
            self.inner.stop(|_| true)?;
            self.inner.wait_for_writes()?;
            self.inner.ask(&place, &["delete"], None, SHORT)?;
        }
        self.status()
    }

    /// Writes the model of the account to the place that `ask` answers (the save dialog;
    /// `None` for Cancel), readable only for its owner. The dialog can be open for long, so the
    /// account and the model are checked again after it.
    pub fn export(&self, ask: impl FnOnce() -> Option<PathBuf>) -> Result<Option<PathBuf>, String> {
        let place = self.inner.place()?;
        place.model()?;
        let Some(target) = ask() else {
            return Ok(None);
        };
        if !self.inner.is_place(&place) {
            return Err(OTHER_ACCOUNT.to_owned());
        }
        let model = place.model()?;
        let bytes = std::fs::read(&model).map_err(|e| not_read(&model, &e))?;
        save_markdown::write_private_atomically(&target, bytes)?;
        Ok(Some(target))
    }

    /// Runs a command that writes into the folder of the account. Refused during a delete.
    fn change(&self, action: &str, input: Option<&Value>) -> Result<(), String> {
        let (place, _writing) = self.inner.start_write()?;
        self.inner.ask(&place, &[action], input, SHORT).map(drop)
    }

    fn call(
        &self,
        action: &[&str],
        input: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, String> {
        self.inner.ask(&self.inner.place()?, action, input, limit)
    }
}

impl Inner {
    fn place(&self) -> Result<Place, String> {
        let config = (self.config)();
        let slug = config.account_slug().ok_or(LOG_IN_FIRST)?;
        if !valid_slug(slug) {
            return Err(BAD_SLUG.to_owned());
        }
        Ok(Place {
            data: config.data_dir.clone(),
            slug: slug.to_owned(),
        })
    }

    /// Whether `place` is still the one of the config.
    fn is_place(&self, place: &Place) -> bool {
        self.place().is_ok_and(|now| now == *place)
    }

    /// Runs a short command to its end and answers its JSON object.
    fn ask(
        &self,
        place: &Place,
        action: &[&str],
        input: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, String> {
        let answer = self.output(place, action, input, limit)?;
        // The message of serde is dropped: it can quote the answer.
        serde_json::from_slice(&answer)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| process::UNKNOWN_ANSWER.to_owned())
    }

    /// What a short command prints until its end. Its stderr is made for a person and is the
    /// error.
    fn output(
        &self,
        place: &Place,
        action: &[&str],
        input: Option<&Value>,
        limit: Duration,
    ) -> Result<Vec<u8>, String> {
        if lock(&self.run).quitting {
            return Err(QUITTING.to_owned());
        }
        let args = place.args(action);
        let output = match input {
            Some(input) => process::run_with_input(&self.spawn, &args, input.to_string(), limit),
            None => process::run_bounded(&self.spawn, &args, limit),
        }
        .map_err(|why| format!("This did not work: {why}"))?;
        if !output.status.success() {
            return Err(job_error_text(&output.stderr, output.status));
        }
        Ok(output.stdout)
    }

    /// The state without a running job.
    fn ask_status(&self, place: &Place) -> Result<HandState, String> {
        HandState::new(self.output(place, &["status"], None, SHORT)?, None)
    }

    /// Reads the lines of a job until it ends, then reports how it ended.
    fn follow(self: Arc<Self>, job: HandJob, place: &Place, mut child: Child) {
        let pid = child.id();
        let (learned_tx, learned_rx) = mpsc::channel();
        if let Some(stdout) = child.stdout.take() {
            let inner = self.clone();
            std::thread::spawn(move || {
                let mut learned = None;
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Some(result) = inner.read_line(pid, &line) {
                        learned = Some(result);
                    }
                }
                let _ = learned_tx.send(learned);
            });
        }
        let (errors_tx, errors_rx) = mpsc::channel();
        if let Some(stderr) = child.stderr.take() {
            std::thread::spawn(move || {
                let mut last = VecDeque::new();
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    last.push_back(line);
                    if last.len() > STDERR_LINES {
                        last.pop_front();
                    }
                }
                let _ = errors_tx.send(Vec::from(last).join("\n"));
            });
        }
        // Ended, not reaped: a stop must not signal the number from now on.
        wait_ended(pid);
        let stopped = lock(&self.run).of(pid).is_none_or(|running| {
            running.alive = false;
            running.stopped
        });
        self.changed.notify_all();
        let status = child.wait();
        if stopped {
            self.end(place, None);
            return;
        }
        let failed = |text| HandEvent::Failed {
            job,
            done: false,
            text,
        };
        let event = match status {
            // The readers end with the pipes. Something the job left behind can hold them, so
            // the wait is bounded.
            Ok(status) if status.success() => {
                let learned = learned_rx.recv_timeout(DRAIN).ok().flatten();
                // Asked twice: a step that is done must not look failed.
                match self.ask_status(place).or_else(|_| self.ask_status(place)) {
                    Ok(status) => HandEvent::Done {
                        job,
                        status,
                        learned,
                    },
                    Err(why) => HandEvent::Failed {
                        job,
                        done: true,
                        text: format!(
                            "The step is done, but the state of your handwriting could not be \
                             read: {why}"
                        ),
                    },
                }
            }
            Ok(status) => {
                let errors = errors_rx.recv_timeout(DRAIN).unwrap_or_default();
                failed(job_error_text(errors.as_bytes(), status))
            }
            Err(e) => failed(format!("The step could not be followed: {e}")),
        };
        self.end(place, Some(event));
    }

    /// The job is over. Its event is sent under the lock, so no event comes after a stop, a
    /// delete or the start of the next job. The account before never reports to the new one.
    fn end(&self, place: &Place, event: Option<HandEvent>) {
        let mut run = lock(&self.run);
        run.running = None;
        run.ended += 1;
        if let Some(event) = event
            && !run.quitting
            && self.is_place(place)
        {
            (self.sink)(&event);
        }
        self.changed.notify_all();
    }

    /// Sends the progress in a line of the job `pid`. Answers the result of a learning.
    fn read_line(&self, pid: u32, line: &str) -> Option<Learned> {
        let mut line = serde_json::from_str::<Value>(line).ok()?;
        if let Some(learned) = line.get_mut("learned") {
            return serde_json::from_value(learned.take()).ok();
        }
        let number = |key: &str| line.get(key).and_then(Value::as_f64);
        let value = match (number("progress"), number("done"), number("total")) {
            (Some(progress), ..) => progress,
            (None, Some(done), Some(total)) if total > 0.0 => done / total,
            _ => return None,
        };
        let mut run = lock(&self.run);
        // Not after a stop, and not for another account.
        if let Some(running) = run.of(pid)
            && !running.stopped
            && self.is_place(&running.place)
        {
            running.value = value;
            let job = running.job;
            (self.sink)(&HandEvent::Progress { job, value });
        }
        None
    }

    /// Ends the running job when `which` says so: SIGTERM to its group, SIGKILL after the
    /// grace. Returns when the job is over; at a Quit already when its processes are gone.
    fn stop(&self, which: impl FnOnce(&Running) -> bool) -> Result<(), String> {
        let mut run = lock(&self.run);
        let Some(running) = run.running.as_mut().filter(|r| which(r)) else {
            return Ok(());
        };
        let pid = running.pid;
        if running.alive {
            running.stopped = true;
            let _ = process::signal_group(pid, libc::SIGTERM);
            run = self.wait_while(run, self.grace, |r| r.of(pid).is_some_and(|r| r.alive));
            if run.of(pid).is_some_and(|r| r.alive) {
                let _ = process::signal_group(pid, libc::SIGKILL);
                run = self.wait_while(run, GONE_WAIT, |r| r.of(pid).is_some_and(|r| r.alive));
            }
            drop(run);
            // What ignored the SIGTERM or was forked meanwhile goes too. Only a group with a
            // member gets a signal, so its number is still this group's.
            if !process::kill_group_until_empty(pid, process::KILL_GUARD) {
                return Err(NOT_STOPPED.to_owned());
            }
            run = lock(&self.run);
        }
        if run.quitting {
            return Ok(());
        }
        // A job that ended by itself still reads its lines and asks for the status.
        run = self.wait_while(run, DRAIN + 2 * SHORT + GONE_WAIT, |r| r.of(pid).is_some());
        match run.of(pid) {
            Some(_) => Err(NOT_STOPPED.to_owned()),
            None => Ok(()),
        }
    }

    /// Counts a write until the guard is dropped. The account is read under the lock: a delete
    /// cannot run between the two.
    fn start_write(&self) -> Result<(Place, Writing<'_>), String> {
        let mut run = lock(&self.run);
        let place = self.place()?;
        if run.deleting {
            return Err(DELETE_RUNS.to_owned());
        }
        run.writing += 1;
        Ok((place, Writing(self)))
    }

    /// Refuses jobs, writes and another delete until the guard is dropped.
    fn start_delete(&self) -> Result<(Place, Deleting<'_>), String> {
        let mut run = lock(&self.run);
        let place = self.place()?;
        if run.deleting {
            return Err(DELETE_RUNS.to_owned());
        }
        run.deleting = true;
        Ok((place, Deleting(self)))
    }

    /// Waits until no write runs. Each has its own time limit.
    fn wait_for_writes(&self) -> Result<(), String> {
        let run = self.wait_while(lock(&self.run), SHORT + GONE_WAIT, |r| r.writing > 0);
        if run.writing > 0 {
            return Err(NOT_WRITTEN.to_owned());
        }
        Ok(())
    }

    fn wait_while<'a>(
        &self,
        run: MutexGuard<'a, Run>,
        limit: Duration,
        is_so: impl Fn(&mut Run) -> bool,
    ) -> MutexGuard<'a, Run> {
        self.changed
            .wait_timeout_while(run, limit, is_so)
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }
}

#[cfg(test)]
mod tests;
