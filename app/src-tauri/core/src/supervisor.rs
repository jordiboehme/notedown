//! Runs one child (`serve` or `pipeline`), restarts it after a crash with a backoff, and stops it
//! with its whole process group.
//!
//! Each child gets its own process group, so a stop reaches what the child started too. A
//! supervising thread spawns the child and reaps it with `wait()`; the exit is seen from there,
//! never from the end of a pipe, which a grandchild may hold open. Two reader threads only fill
//! the log ring.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::pidfile::{self, PidFile};
use crate::process::{self, ChildKind, Launch, SpawnFn};
use crate::wake::Wake;

/// Milliseconds since the Unix epoch. Injected, so tests move time by hand.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The wall clock.
pub fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0)
    })
}

/// The part of the pipeline's refusal when another pipeline holds the writer lock
/// (`notedown_pipeline::Error::WriterBusy`, printed as `error: <text>`).
pub const WRITER_BUSY: &str = "another notedown pipeline runs for this data folder";

/// How many lines of stdout and stderr the log keeps.
pub const LOG_LINES: usize = 500;
/// A run this long resets the backoff.
const RESET_AFTER_MS: u64 = 5 * 60 * 1000;
/// How long the reaper waits for the last stderr lines after the exit. Bounded, as a
/// grandchild can hold the pipe.
const DRAIN: Duration = Duration::from_millis(250);

/// The state of one supervised child.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChildState {
    /// Not running, and not to run.
    Stopped,
    /// Remote mode without `pipeline.toml`: the pipeline is not set up yet.
    NotConnected,
    /// About to spawn.
    Starting,
    Running {
        pid: u32,
        since_ms: u64,
    },
    /// SIGTERM is sent; SIGKILL follows after the grace.
    Stopping,
    /// The child ended without a stop and starts again at `until_ms`. `last_error` is its last
    /// stderr line, or how it ended when it said nothing.
    Backoff {
        until_ms: u64,
        last_error: String,
    },
    /// Another Notedown process does this job; the app does not start a second one.
    Outside {
        what: String,
    },
}

/// The wait before restart number `attempt + 1`: 1, 2, 4, 8, 16, 32 s, then 60 s.
pub fn backoff_ms(attempt: u32) -> u64 {
    const SECS: [u64; 6] = [1, 2, 4, 8, 16, 32];
    let secs = usize::try_from(attempt)
        .ok()
        .and_then(|a| SECS.get(a).copied())
        .unwrap_or(60);
    secs * 1000
}

/// Whether another Notedown does the job of the child. It can take long, and ends soon once what
/// it is given says that nobody waits for it.
pub(crate) type Ask = Arc<dyn Fn(&dyn Fn() -> bool) -> bool + Send + Sync>;

type Listener = Box<dyn Fn(&ChildState) + Send + Sync>;
type LineListener = Box<dyn Fn(&str) + Send + Sync>;

/// Runs one child. Dropping it stops the child.
pub struct ProcessSupervisor {
    inner: Arc<Inner>,
}

struct Inner {
    kind: ChildKind,
    spawn: SpawnFn,
    clock: Clock,
    grace: Duration,
    /// Serializes start and stop.
    control: Mutex<()>,
    shared: Mutex<Shared>,
    /// A copy of `Shared::state` for [`ProcessSupervisor::state`]. Nobody waits for anything
    /// while holding it, so a listener can read it while another thread holds `shared` and
    /// waits for the listeners.
    current: Mutex<ChildState>,
    changed: Condvar,
    /// An [`Ask`] is not answered yet. The thread of the child takes it back, also after
    /// a stop, which waits for that thread.
    asking: AtomicBool,
    /// The wait before a restart. Only the supervising thread sleeps on it. The time the Mac is
    /// asleep does not count: [`ProcessSupervisor::clock_moved`] ends the wait after it.
    sleep: Wake,
    listeners: Mutex<Vec<Listener>>,
    /// Called with every stdout line, on the reader thread.
    line_listeners: Arc<Mutex<Vec<LineListener>>>,
    log: Arc<Mutex<VecDeque<String>>>,
    /// The pid file and the program it names, while a child runs.
    pid_file: Mutex<Option<(PathBuf, PathBuf)>>,
}

struct Shared {
    state: ChildState,
    /// Bumped by every start and stop. A thread of an older generation changes nothing.
    generation: u64,
    /// The process group of the current child (its pid), until it is cleaned up.
    pgid: Option<u32>,
    /// The current child has not been reaped yet.
    alive: bool,
    worker: Option<JoinHandle<()>>,
}

/// How one run ended.
struct Ended {
    ran_ms: u64,
    last_error: String,
    busy: bool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ProcessSupervisor {
    /// `grace` is the wait between SIGTERM and SIGKILL ([`ChildKind::grace`] in the app).
    pub fn new(kind: ChildKind, spawn: SpawnFn, clock: Clock, grace: Duration) -> Self {
        let shared = Shared {
            state: ChildState::Stopped,
            generation: 0,
            pgid: None,
            alive: false,
            worker: None,
        };
        Self {
            inner: Arc::new(Inner {
                kind,
                spawn,
                clock,
                grace,
                control: Mutex::new(()),
                shared: Mutex::new(shared),
                current: Mutex::new(ChildState::Stopped),
                changed: Condvar::new(),
                asking: AtomicBool::new(false),
                sleep: Wake::default(),
                listeners: Mutex::new(Vec::new()),
                line_listeners: Arc::new(Mutex::new(Vec::new())),
                log: Arc::new(Mutex::new(VecDeque::new())),
                pid_file: Mutex::new(None),
            }),
        }
    }

    pub fn kind(&self) -> ChildKind {
        self.inner.kind
    }

    /// Starts the child with `args` (a running one is stopped first) and keeps it running
    /// until [`stop`](Self::stop).
    pub fn start(&self, args: Vec<String>) {
        self.start_asking(args, None, false);
    }

    /// [`start`](Self::start) that asks before each restart whether another Notedown does the job
    /// by now, with `first` also before the first start. The child is `Starting` during the first
    /// one and in `Backoff` during a later one, so that its error can still be read. After a yes it
    /// is `Outside`.
    pub(crate) fn start_asking(&self, args: Vec<String>, ask: Option<Ask>, first: bool) {
        let _control = lock(&self.inner.control);
        self.inner.stop();
        let mut s = lock(&self.inner.shared);
        s.generation += 1;
        let generation = s.generation;
        let inner = self.inner.clone();
        let asks = first && ask.is_some();
        self.inner.asking.store(asks, Ordering::SeqCst);
        s.worker = Some(std::thread::spawn(move || {
            inner.run(generation, args, ask, asks);
        }));
        self.inner.set(s, ChildState::Starting);
    }

    /// Whether it is not known yet if another Notedown does the job. Who also needs the state
    /// reads it after this: an answer changes the state first.
    pub(crate) fn asks(&self) -> bool {
        self.inner.asking.load(Ordering::SeqCst)
    }

    /// Stops the child: SIGTERM to its group, SIGKILL after the grace. Returns when the group
    /// is gone. Nothing restarts after it.
    pub fn stop(&self) {
        let _control = lock(&self.inner.control);
        self.inner.stop();
    }

    /// Kills the child at once: SIGKILL to its group, with no SIGTERM and no grace, so the
    /// pipeline drops the page in work. Returns when the group is gone. Nothing restarts after
    /// it.
    pub fn kill_now(&self) {
        let _control = lock(&self.inner.control);
        self.inner.stop_with(None);
    }

    /// Stops the child and shows that another Notedown process does its job (`what`). When it is
    /// shown already, nothing changes, not even for a moment.
    pub fn outside(&self, what: &str) {
        let _control = lock(&self.inner.control);
        let outside = ChildState::Outside {
            what: what.to_string(),
        };
        if lock(&self.inner.shared).state == outside {
            return;
        }
        self.inner.stop();
        let mut s = lock(&self.inner.shared);
        s.generation += 1;
        self.inner.set(s, outside);
    }

    /// Keeps a pid file at `path` while a child runs; `exe` is the program it names.
    pub fn keep_pid_file(&self, path: PathBuf, exe: PathBuf) {
        *lock(&self.inner.pid_file) = Some((path, exe));
    }

    /// Calls `cb` with every stdout line of every run, in order. The same rules as for
    /// [`on_change`](Self::on_change) hold, and `cb` runs on a reader thread, so it must be
    /// quick.
    pub fn on_line(&self, cb: impl Fn(&str) + Send + Sync + 'static) {
        lock(&self.inner.line_listeners).push(Box::new(cb));
    }

    /// Stops the child and shows that the pipeline is not set up yet.
    pub fn not_connected(&self) {
        let _control = lock(&self.inner.control);
        self.inner.stop();
        let mut s = lock(&self.inner.shared);
        s.generation += 1;
        self.inner.set(s, ChildState::NotConnected);
    }

    /// The clock moved without the wait for the restart: the wait looks at it again.
    pub(crate) fn clock_moved(&self) {
        self.inner.sleep.wake();
    }

    /// Does what [`process::plan`] decided for this child.
    pub fn launch(&self, launch: &Launch) {
        match launch {
            Launch::Off => self.stop(),
            Launch::NotConnected => self.not_connected(),
            Launch::Start(args) => self.start(args.clone()),
            Launch::Paused => self.kill_now(),
        }
    }

    pub fn state(&self) -> ChildState {
        lock(&self.inner.current).clone()
    }

    /// The last [`LOG_LINES`] lines of stdout and stderr, over restarts.
    pub fn log(&self) -> Vec<String> {
        lock(&self.inner.log).iter().cloned().collect()
    }

    /// Calls `cb` with every new state, in order. `cb` may call [`state`](Self::state) and
    /// [`log`](Self::log), but not `on_change`, `start` or `stop`.
    pub fn on_change(&self, cb: impl Fn(&ChildState) + Send + Sync + 'static) {
        lock(&self.inner.listeners).push(Box::new(cb));
    }
}

impl Drop for ProcessSupervisor {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Inner {
    /// Sets the state and tells the listeners. The listener lock is taken before the state
    /// lock is let go, so listeners see the changes in the order they were made.
    fn set(&self, mut s: MutexGuard<'_, Shared>, state: ChildState) {
        if s.state == state {
            return;
        }
        s.state = state.clone();
        *lock(&self.current) = state.clone();
        let listeners = lock(&self.listeners);
        drop(s);
        self.changed.notify_all();
        for cb in listeners.iter() {
            cb(&state);
        }
    }

    /// Sets the state only while `generation` is current.
    fn set_if(&self, generation: u64, state: ChildState) -> bool {
        let s = lock(&self.shared);
        if s.generation != generation {
            return false;
        }
        self.set(s, state);
        true
    }

    /// Ends the current generation with the supervisor's grace; the caller holds `control`.
    fn stop(&self) {
        self.stop_with(Some(self.grace));
    }

    /// Ends the current generation; the caller holds `control`. With a grace, SIGTERM goes
    /// first and SIGKILL after the grace; without one, SIGKILL goes at once.
    fn stop_with(&self, grace: Option<Duration>) {
        let mut s = lock(&self.shared);
        s.generation += 1;
        let worker = s.worker.take();
        let pgid = s.pgid;
        let term = pgid.filter(|_| s.alive).zip(grace);
        if term.is_some() {
            self.set(s, ChildState::Stopping);
        } else {
            drop(s);
            self.changed.notify_all();
        }
        self.sleep.wake();

        if let Some((pgid, grace)) = term {
            let _ = process::signal_group(pgid, libc::SIGTERM);
            let until = Instant::now() + grace;
            let mut s = lock(&self.shared);
            while s.alive {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                s = self
                    .changed
                    .wait_timeout(s, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
        // Also what ignored SIGTERM or outlived the leader.
        if let Some(pgid) = pgid {
            let _ = process::signal_group(pgid, libc::SIGKILL);
        }
        if let Some(worker) = worker {
            let _ = worker.join();
        }
        // A process forked while the SIGKILL was on its way can have missed it: kill again
        // until the group is empty, so a stop or a pause leaves nothing of the child running.
        if let Some(pgid) = pgid
            && !process::kill_group_until_empty(pgid, process::KILL_GUARD)
        {
            eprintln!("notedown: the process group {pgid} is still there after the kill");
        }
        // Only the file of this supervisor's own child: a pid file of an earlier run of the
        // app stays for the start to find.
        if pgid.is_some() {
            self.remove_pid_file();
        }
        let mut s = lock(&self.shared);
        s.pgid = None;
        s.alive = false;
        self.set(s, ChildState::Stopped);
    }

    /// Writes the pid file of a child that just started. A failure only goes to the log: the
    /// child runs all the same, only a crash of the app would leave it unknown.
    fn write_pid_file(&self, pid: u32, started_ms: u64) {
        let Some((path, exe)) = lock(&self.pid_file).clone() else {
            return;
        };
        let pf = PidFile {
            pid,
            pgid: pid,
            started_ms,
            exe,
        };
        if let Err(e) = pidfile::write(&path, &pf) {
            push_line(&self.log, format!("the pid file was not written: {e}"));
        }
    }

    fn remove_pid_file(&self) {
        if let Some((path, _)) = lock(&self.pid_file).as_ref() {
            pidfile::remove(path);
        }
    }

    /// Asks before a start. `true`: another Notedown does the job, and the state says so.
    fn is_outside(&self, generation: u64, ask: &Ask) -> bool {
        let outside = ask(&|| lock(&self.shared).generation != generation);
        let state = if outside {
            let what = self.kind.name().to_string();
            ChildState::Outside { what }
        } else {
            ChildState::Starting
        };
        self.set_if(generation, state);
        self.asking.store(false, Ordering::SeqCst);
        outside
    }

    /// The supervising thread of one generation: spawn, reap, back off, again. With `asks` it asks
    /// before the first spawn too.
    fn run(&self, generation: u64, args: Vec<String>, ask: Option<Ask>, mut asks: bool) {
        let mut attempt: u32 = 0;
        loop {
            if let Some(ask) = ask.as_ref().filter(|_| asks)
                && self.is_outside(generation, ask)
            {
                return;
            }
            asks = true;
            let Some(ended) = self.run_once(generation, &args) else {
                return;
            };
            if self.kind == ChildKind::Pipeline && ended.busy {
                self.set_if(
                    generation,
                    ChildState::Outside {
                        what: ChildKind::Pipeline.name().to_string(),
                    },
                );
                return;
            }
            if ended.ran_ms >= RESET_AFTER_MS {
                attempt = 0;
            }
            let wait_ms = backoff_ms(attempt);
            let until_ms = (self.clock)().saturating_add(wait_ms);
            attempt = attempt.saturating_add(1);
            let backoff = ChildState::Backoff {
                until_ms,
                last_error: ended.last_error,
            };
            if !self.set_if(generation, backoff) {
                return;
            }
            loop {
                // Before the look at the generation: a stop changes that first, then wakes.
                self.sleep.clear();
                let s = lock(&self.shared);
                if s.generation != generation {
                    return;
                }
                let left_ms = until_ms.saturating_sub((self.clock)());
                if left_ms == 0 {
                    if ask.is_some() {
                        self.asking.store(true, Ordering::SeqCst);
                    } else {
                        self.set(s, ChildState::Starting);
                    }
                    break;
                }
                drop(s);
                // Never longer than the whole wait, also when somebody sets the clock back.
                let left = Duration::from_millis(left_ms.min(wait_ms));
                self.sleep.wait(Some(left));
            }
        }
    }

    /// Spawns the child and waits for its exit. `None` when a stop ended this generation.
    fn run_once(&self, generation: u64, args: &[String]) -> Option<Ended> {
        let mut cmd = (self.spawn)(args);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);

        // Spawned under the lock: a stop sees either no child or the child's group.
        let mut s = lock(&self.shared);
        if s.generation != generation {
            return None;
        }
        let started = (self.clock)();
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                drop(s);
                return Some(Ended {
                    ran_ms: 0,
                    last_error: format!("could not start: {e}"),
                    busy: false,
                });
            }
        };
        let pid = child.id();
        s.pgid = Some(pid);
        s.alive = true;
        // Before the state says Running, so whoever sees the pid finds its pid file too.
        self.write_pid_file(pid, started);
        self.set(
            s,
            ChildState::Running {
                pid,
                since_ms: started,
            },
        );

        let last = Arc::new(Mutex::new(None::<String>));
        let (eof_tx, eof_rx) = mpsc::channel::<()>();
        if let Some(out) = child.stdout.take() {
            self.read_lines(out, None, None, Some(self.line_listeners.clone()));
        }
        if let Some(err) = child.stderr.take() {
            self.read_lines(err, Some(last.clone()), Some(eof_tx), None);
        }

        let status = child.wait();
        let mut s = lock(&self.shared);
        s.alive = false;
        let stopped = s.generation != generation;
        drop(s);
        self.changed.notify_all();
        if stopped {
            return None;
        }

        // What the child left in its group goes with it, so it holds no lock or port. Killed
        // until the group is empty: a process forked during the kill can have missed it.
        if !process::kill_group_until_empty(pid, process::KILL_GUARD) {
            eprintln!("notedown: the process group {pid} is still there after the kill");
        }
        self.remove_pid_file();
        let _ = eof_rx.recv_timeout(DRAIN);
        let mut s = lock(&self.shared);
        if s.generation == generation {
            s.pgid = None;
        }
        drop(s);

        let said = lock(&last).take();
        let busy = said.as_deref().is_some_and(|l| l.contains(WRITER_BUSY));
        let last_error = said.unwrap_or_else(|| describe(status));
        let ran_ms = (self.clock)().saturating_sub(started);
        Some(Ended {
            ran_ms,
            last_error,
            busy,
        })
    }

    /// A thread that puts each line into the log; for stderr it keeps the last non-blank line
    /// and drops `eof` at the end of the pipe; for stdout it hands each line to `lines`.
    fn read_lines(
        &self,
        pipe: impl Read + Send + 'static,
        last: Option<Arc<Mutex<Option<String>>>>,
        eof: Option<mpsc::Sender<()>>,
        lines: Option<Arc<Mutex<Vec<LineListener>>>>,
    ) {
        let log = self.log.clone();
        std::thread::spawn(move || {
            let _eof = eof;
            let mut reader = BufReader::new(pipe);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let line = String::from_utf8_lossy(&buf)
                    .trim_end_matches(['\n', '\r'])
                    .to_string();
                if let Some(last) = &last
                    && !line.trim().is_empty()
                {
                    *lock(last) = Some(line.clone());
                }
                if let Some(lines) = &lines {
                    for cb in lock(lines).iter() {
                        cb(&line);
                    }
                }
                push_line(&log, line);
            }
        });
    }
}

fn push_line(log: &Mutex<VecDeque<String>>, line: String) {
    let mut log = lock(log);
    if log.len() == LOG_LINES {
        log.pop_front();
    }
    log.push_back(line);
}

/// How a child ended, when it said nothing on stderr.
fn describe(status: std::io::Result<ExitStatus>) -> String {
    match status {
        Ok(status) => match (status.code(), status.signal()) {
            (Some(code), _) => format!("ended with exit code {code}"),
            (None, Some(signal)) => format!("ended by signal {signal}"),
            (None, None) => "ended".to_string(),
        },
        Err(e) => format!("could not wait for the child: {e}"),
    }
}

#[cfg(test)]
mod tests;
