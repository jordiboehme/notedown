//! Both children together: the start that first stops what an earlier run of the app left
//! behind and then looks for another Notedown, the probe again of what is `Outside`, and the
//! stop of both at once.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::config::{AppConfig, Mode};
use crate::pidfile;
use crate::probe::{self, ServerProbe};
use crate::process::{self, ChildKind, Launch, SpawnFn};
use crate::serve_info::{self, ServeInfo};
use crate::supervisor::{Ask, ChildState, Clock, ProcessSupervisor};

/// How often the app looks again whether an `Outside` process is gone.
pub const REPROBE_EVERY: Duration = Duration::from_secs(30);

/// When the next look at what is `Outside` is due. What begins to run outside the app is found by
/// a start of the app's own child, never by a look, so without anything outside none is due.
pub struct OutsideLook {
    every: Duration,
    due: Option<Instant>,
}

impl OutsideLook {
    pub fn new(every: Duration) -> Self {
        Self { every, due: None }
    }

    /// The time from `now` to the next look, zero when it is to be made now (the one after it is
    /// then `every` later). `None` while nothing is `outside`: it waits for a new state. Other new
    /// states of the children move no look.
    pub fn next(&mut self, outside: bool, now: Instant) -> Option<Duration> {
        if !outside {
            self.due = None;
            return None;
        }
        let due = *self.due.get_or_insert(now + self.every);
        let left = due.saturating_duration_since(now);
        if left.is_zero() {
            self.due = None;
        }
        Some(left)
    }
}

/// How long the app waits for the answer of what listens on the server's port. A free port takes
/// no time.
#[derive(Debug, Clone, Copy)]
pub struct AskLimits {
    /// For the first question of a start, which the start waits for.
    pub first: Duration,
    /// For the second one when the first got no answer in time, and for the one before each later
    /// try. The thread of the child waits for it.
    pub again: Duration,
}

impl Default for AskLimits {
    fn default() -> Self {
        Self {
            first: Duration::from_millis(1500),
            again: Duration::from_secs(8),
        }
    }
}

/// What [`Processes::new`] needs.
pub struct Options {
    pub spawn: SpawnFn,
    pub clock: Clock,
    /// The sidecar: a child of an earlier run is ours when it runs this program.
    pub sidecar: PathBuf,
    /// Where the pid files are, `<app data dir>/run`.
    pub run_dir: PathBuf,
    /// The app's pid, for `--exit-with-parent`.
    pub parent: u32,
    pub server_grace: Duration,
    pub pipeline_grace: Duration,
    pub ask: AskLimits,
}

/// The states of both children, for the webview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProcessStates {
    pub server: ChildState,
    pub pipeline: ChildState,
}

/// The server and the pipeline supervisors.
pub struct Processes {
    server: ProcessSupervisor,
    pipeline: ProcessSupervisor,
    sidecar: PathBuf,
    run_dir: PathBuf,
    parent: u32,
    server_grace: Duration,
    pipeline_grace: Duration,
    ask: AskLimits,
    serve_info: Arc<Mutex<ServeInfo>>,
    /// Told when a start line changed the serve info.
    serve_listeners: ServeListeners,
    /// Told when the server listens (see [`Processes::on_listening`]).
    listening: ServeListeners,
    /// Serializes start, probe and stop, so a probe never undoes a stop.
    ops: Mutex<()>,
    /// Starts and stops that wait for `ops`. They end the question of the one that holds it: what
    /// it finds does not count any more.
    newer: AtomicUsize,
    /// How many timed looks in a row got no answer from the server outside. Changed only under `ops`.
    silent_looks: AtomicU32,
    /// Whether anybody started or stopped the children yet. Changed only under `ops`.
    touched: AtomicBool,
    /// What the pipeline was last told to do; `None` before the first start and after a stop.
    pipeline_launch: Mutex<Option<Launch>>,
    quitting: AtomicBool,
    /// The time for the plan: whether an OCR pause holds.
    clock: Clock,
}

/// So many timed looks in a row a server outside can stay silent and still counts as a Notedown.
const SILENT_LOOKS: u32 = 3;

type ServeListeners = Arc<Mutex<Vec<Arc<dyn Fn() + Send + Sync>>>>;

/// Calls the listeners in the order they were added, without the lock of their list.
fn tell(listeners: &ServeListeners) {
    let listeners = lock(listeners).clone();
    for listener in listeners {
        listener();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Processes {
    pub(crate) fn new(options: Options) -> Self {
        let server = ProcessSupervisor::new(
            ChildKind::Server,
            options.spawn.clone(),
            options.clock.clone(),
            options.server_grace,
        );
        let pipeline = ProcessSupervisor::new(
            ChildKind::Pipeline,
            options.spawn,
            options.clock.clone(),
            options.pipeline_grace,
        );
        for sup in [&server, &pipeline] {
            sup.keep_pid_file(
                pidfile::path(&options.run_dir, sup.kind()),
                options.sidecar.clone(),
            );
        }
        let serve_info = Arc::new(Mutex::new(ServeInfo::default()));
        let serve_listeners = ServeListeners::default();
        let listening = ServeListeners::default();
        let (info, listeners) = (serve_info.clone(), serve_listeners.clone());
        let first_address = listening.clone();
        server.on_line(move |line| {
            let (changed, listens) = {
                let mut info = lock(&info);
                let before = info.clone();
                serve_info::parse_line(&mut info, line);
                // The header of each start empties the list, so this is once per start.
                let listens = before.listen.is_empty() && !info.listen.is_empty();
                (*info != before, listens)
            };
            if listens {
                tell(&first_address);
            }
            if changed {
                tell(&listeners);
            }
        });
        Self {
            server,
            pipeline,
            sidecar: options.sidecar,
            run_dir: options.run_dir,
            parent: options.parent,
            server_grace: options.server_grace,
            pipeline_grace: options.pipeline_grace,
            ask: options.ask,
            serve_info,
            serve_listeners,
            listening,
            ops: Mutex::new(()),
            newer: AtomicUsize::new(0),
            silent_looks: AtomicU32::new(0),
            touched: AtomicBool::new(false),
            pipeline_launch: Mutex::new(None),
            quitting: AtomicBool::new(false),
            clock: options.clock,
        }
    }

    /// The time on the clock the plan uses, in ms since 1970.
    pub fn now_ms(&self) -> u64 {
        (self.clock)()
    }

    pub(crate) fn server(&self) -> &ProcessSupervisor {
        &self.server
    }

    pub(crate) fn pipeline(&self) -> &ProcessSupervisor {
        &self.pipeline
    }

    pub fn states(&self) -> ProcessStates {
        ProcessStates {
            server: self.server.state(),
            pipeline: self.pipeline.state(),
        }
    }

    /// The Mac woke or its clock was set: a child that waits for its restart looks at the clock
    /// again.
    pub(crate) fn clock_moved(&self) {
        self.server.clock_moved();
        self.pipeline.clock_moved();
    }

    /// Whether another Notedown does the job of one of the children.
    pub(crate) fn is_outside(&self) -> bool {
        [&self.server, &self.pipeline]
            .iter()
            .any(|sup| matches!(sup.state(), ChildState::Outside { .. }))
    }

    /// Something listens on the server's port and has not said yet whether it is a Notedown. Who
    /// also asks for [`is_outside`](Self::is_outside) does it after this.
    pub(crate) fn is_undecided(&self) -> bool {
        self.server.asks()
    }

    /// Takes `ops` for something that makes what runs there now out of date.
    fn lock_for_newer(&self) -> MutexGuard<'_, ()> {
        self.newer.fetch_add(1, Ordering::SeqCst);
        let ops = lock(&self.ops);
        self.newer.fetch_sub(1, Ordering::SeqCst);
        ops
    }

    /// Runs `cb` after the children got a new state; it reads which. States that come quickly one
    /// after the other may make one call. It runs on a thread of its own, so no lock is held and
    /// it may start and stop the children. The thread ends when the children are dropped: `cb`
    /// must not hold them.
    pub(crate) fn on_state(&self, cb: impl Fn() + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        for sup in [&self.server, &self.pipeline] {
            let tx = tx.clone();
            sup.on_change(move |_| {
                let _ = tx.send(());
            });
        }
        drop(tx);
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                while rx.try_recv().is_ok() {}
                cb();
            }
        });
    }

    /// Runs `cb` whenever a start line of the server changed what [`serve_info`](Self::serve_info)
    /// knows (a new address). It runs on the server's output thread, so it must not block.
    pub(crate) fn on_serve_info(&self, cb: impl Fn() + Send + Sync + 'static) {
        lock(&self.serve_listeners).push(Arc::new(cb));
    }

    /// Runs `cb` once per start of the server, when it says that it listens (its first address).
    /// It runs on the server's output thread, so it must not block.
    pub(crate) fn on_listening(&self, cb: impl Fn() + Send + Sync + 'static) {
        lock(&self.listening).push(Arc::new(cb));
    }

    /// The start lines of the running server; empty while it does not run.
    pub(crate) fn serve_info(&self) -> ServeInfo {
        if matches!(self.server.state(), ChildState::Running { .. }) {
            lock(&self.serve_info).clone()
        } else {
            ServeInfo::default()
        }
    }

    /// Starts what the config asks for, afresh:
    /// 1. stops both children, so the probes do not find the app's own;
    /// 2. stops what an earlier run of the app left behind (its pid files);
    /// 3. per child, probes for another Notedown: found, the child is `Outside`; else it starts.
    ///    When what is on the server's port does not answer in time, the thread of the server asks
    ///    once more and longer before it starts ([`is_undecided`](Self::is_undecided)).
    ///
    /// The config is read once the start holds the lock, so an older snapshot cannot win against
    /// a newer start or a stop. The app passes the live config.
    pub(crate) fn start_with(&self, read: impl FnOnce() -> AppConfig) {
        let _ops = self.lock_for_newer();
        self.start_locked(read);
    }

    /// [`start_with`](Self::start_with) for the start of the app. It does nothing after another
    /// start or a stop: that one was asked for later.
    pub(crate) fn first_start_with(&self, read: impl FnOnce() -> AppConfig) {
        let _ops = lock(&self.ops);
        if !self.touched.load(Ordering::SeqCst) {
            self.start_locked(read);
        }
    }

    /// Call it with `ops` locked.
    fn start_locked(&self, read: impl FnOnce() -> AppConfig) {
        if self.quitting.load(Ordering::SeqCst) {
            return;
        }
        self.touched.store(true, Ordering::SeqCst);
        let config = &read();
        self.stop_both();
        if config.mode == Mode::Local {
            // On a fresh Mac the folder is not there yet; the pipeline would fail at its first
            // start without it. A failure here is only logged: the child then says what is wrong.
            if let Err(e) = std::fs::create_dir_all(&config.data_dir) {
                eprintln!(
                    "notedown: the data folder {} could not be made: {e}",
                    config.data_dir.display()
                );
            }
        }
        std::thread::scope(|s| {
            for sup in [&self.server, &self.pipeline] {
                s.spawn(move || self.reclaim(sup));
            }
        });
        let plan = process::plan(config, self.parent, self.now_ms());
        *lock(&self.pipeline_launch) = Some(plan.pipeline.clone());
        self.launch(&self.server, &plan.server, config, false);
        self.launch(&self.pipeline, &plan.pipeline, config, false);
    }

    /// A start, a probe or a stop is in work.
    #[cfg(test)]
    pub(crate) fn starts(&self) -> bool {
        self.ops.try_lock().is_err()
    }

    /// Somebody started or stopped the children, or does it now.
    #[cfg(test)]
    pub(crate) fn began(&self) -> bool {
        self.touched.load(Ordering::SeqCst)
    }

    /// [`start_with`](Self::start_with) with a fixed config.
    #[cfg(test)]
    pub(crate) fn start_all(&self, config: &AppConfig) {
        self.start_with(|| config.clone());
    }

    /// [`reprobe_with`](Self::reprobe_with) with a fixed config.
    #[cfg(test)]
    pub(crate) fn reprobe(&self, config: &AppConfig) {
        self.reprobe_with(|| config.clone());
    }

    /// Probes again what is `Outside` and starts it when the other process is gone. Skipped
    /// while a start or a stop runs. The config is read inside the lock.
    pub fn reprobe_with(&self, read: impl FnOnce() -> AppConfig) {
        self.reprobe_counting(0, read);
    }

    /// [`reprobe_with`](Self::reprobe_with) at its time. Only these looks count for
    /// [`SILENT_LOOKS`]: the others can come many times in a few seconds.
    pub(crate) fn timed_look_with(&self, read: impl FnOnce() -> AppConfig) {
        self.reprobe_counting(1, read);
    }

    fn reprobe_counting(&self, count: u32, read: impl FnOnce() -> AppConfig) {
        let Ok(_ops) = self.ops.try_lock() else {
            return;
        };
        if self.quitting.load(Ordering::SeqCst) {
            return;
        }
        let config = &read();
        let plan = process::plan(config, self.parent, self.now_ms());
        for (sup, launch) in [
            (&self.server, &plan.server),
            (&self.pipeline, &plan.pipeline),
        ] {
            if matches!(sup.state(), ChildState::Outside { .. }) {
                if sup.kind() == ChildKind::Pipeline {
                    *lock(&self.pipeline_launch) = Some(launch.clone());
                } else {
                    self.silent_looks.fetch_add(count, Ordering::SeqCst);
                }
                self.launch(sup, launch, config, true);
            }
        }
    }

    /// Starts the child `kind` now when it waits after a failure, or gave up because another
    /// Notedown did its job. The other child is left alone. Nothing starts after a stop or after
    /// Quit. The config is read inside the lock.
    pub(crate) fn try_again_with(&self, kind: ChildKind, read: impl FnOnce() -> AppConfig) {
        let _ops = lock(&self.ops);
        if self.quitting.load(Ordering::SeqCst) {
            return;
        }
        let sup = match kind {
            ChildKind::Server => &self.server,
            ChildKind::Pipeline => &self.pipeline,
        };
        let state = sup.state();
        let was_outside = matches!(state, ChildState::Outside { .. });
        if !was_outside && !matches!(state, ChildState::Backoff { .. }) {
            return;
        }
        // Its wait can end right now: the probe would take the app's own child for another
        // Notedown. What is outside has none, and stays outside during the look.
        if !was_outside {
            sup.stop();
        }
        // As in a relaunch: a Quit that came during the stop.
        if self.quitting.load(Ordering::SeqCst) {
            return;
        }
        let config = &read();
        let plan = process::plan(config, self.parent, self.now_ms());
        let launch = match kind {
            ChildKind::Server => plan.server,
            ChildKind::Pipeline => {
                *lock(&self.pipeline_launch) = Some(plan.pipeline.clone());
                plan.pipeline
            }
        };
        self.launch(sup, &launch, config, was_outside);
    }

    /// Starts the pipeline again when what it is to run changed (another Markdown folder, a log
    /// in or a log out, an OCR pause or its end), with the config read inside the lock. During
    /// a pause the plan stays [`Launch::Paused`], so a change of the arguments starts nothing.
    /// The server runs on. Nothing starts after a stop, before the first start or after Quit.
    pub(crate) fn relaunch_pipeline_with(&self, read: impl FnOnce() -> AppConfig) {
        let _ops = lock(&self.ops);
        if self.quitting.load(Ordering::SeqCst) {
            return;
        }
        let config = &read();
        let launch = process::plan(config, self.parent, self.now_ms()).pipeline;
        {
            let mut last = lock(&self.pipeline_launch);
            match &*last {
                Some(before) if *before != launch => *last = Some(launch.clone()),
                _ => return,
            }
        }
        // The app's own pipeline holds the writer lock for its whole run: stop it first, or
        // the probe would take it for another Notedown. A pause kills it at once: the page in
        // work is dropped and read again after the pause.
        if launch == Launch::Paused {
            self.pipeline.kill_now();
        } else {
            self.pipeline.stop();
        }
        // Quit sets its flag before it waits for this lock: one that came during the stop
        // (it can take the grace) starts nothing.
        if self.quitting.load(Ordering::SeqCst) {
            return;
        }
        self.launch(&self.pipeline, &launch, config, false);
    }

    /// Stops both children at once. They stay stopped until the next start.
    pub(crate) fn stop_all(&self) {
        let _ops = self.lock_for_newer();
        self.touched.store(true, Ordering::SeqCst);
        *lock(&self.pipeline_launch) = None;
        self.stop_both();
    }

    /// Stops both children for good: nothing starts again after it. Quit, Cmd+Q and the end of
    /// the app all come here.
    pub(crate) fn quit(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        self.stop_all();
    }

    /// Both stops at once: each can take its grace.
    fn stop_both(&self) {
        std::thread::scope(|s| {
            s.spawn(|| self.server.stop());
            self.pipeline.stop();
        });
    }

    fn reclaim(&self, sup: &ProcessSupervisor) {
        let kind = sup.kind();
        let path = pidfile::path(&self.run_dir, kind);
        // The orphan's own grace: the pipeline ends between two pages.
        pidfile::reclaim(&path, &self.sidecar, self.grace(kind));
    }

    fn grace(&self, kind: ChildKind) -> Duration {
        match kind {
            ChildKind::Server => self.server_grace,
            ChildKind::Pipeline => self.pipeline_grace,
        }
    }

    /// Starts the child unless another Notedown does its job. A paused pipeline looks too: the
    /// pause cannot stop the pipeline of another Notedown, so the status says that it runs
    /// outside the app instead of "OCR paused". It never starts one. `was_outside`: until now
    /// another Notedown did it.
    fn launch(
        &self,
        sup: &ProcessSupervisor,
        launch: &Launch,
        config: &AppConfig,
        was_outside: bool,
    ) {
        let kind = sup.kind();
        let looks = matches!(launch, Launch::Start(_) | Launch::Paused);
        let found = looks.then(|| self.look(kind, config));
        let stays = was_outside
            && found == Some(Found::Undecided)
            && self.silent_looks.load(Ordering::SeqCst) <= SILENT_LOOKS;
        if kind == ChildKind::Server && !stays {
            self.silent_looks.store(0, Ordering::SeqCst);
        }
        match (launch, found) {
            (_, Some(Found::Notedown)) => sup.outside(kind.name()),
            // A server that was a Notedown until now and answers too late still is one, but not for
            // good: another program can have taken its port.
            (_, Some(Found::Undecided)) if stays => sup.outside(kind.name()),
            (Launch::Start(args), found) => {
                let ask = (kind == ChildKind::Server).then(|| self.ask_again(config));
                sup.start_asking(args.clone(), ask, found == Some(Found::Undecided));
            }
            _ => sup.launch(launch),
        }
    }

    /// The question of the server's thread, before a start that is not the first try.
    fn ask_again(&self, config: &AppConfig) -> Ask {
        let (data_dir, limit) = (config.data_dir.clone(), self.ask.again);
        Arc::new(move |ended| {
            let addr = serve_info::server_toml_addr(&data_dir);
            probe::server_at(addr, limit, ended) == ServerProbe::Notedown
        })
    }

    /// Whether another Notedown does the job of `kind`: a server answering on the port, or a
    /// pipeline holding the writer lock. Another program on the port is not Notedown; `serve`
    /// then fails to bind and says so in its backoff.
    fn look(&self, kind: ChildKind, config: &AppConfig) -> Found {
        let is_there = match kind {
            ChildKind::Server => {
                let addr = serve_info::server_toml_addr(&config.data_dir);
                let ended = || self.newer.load(Ordering::SeqCst) > 0;
                match probe::server_at(addr, self.ask.first, &ended) {
                    ServerProbe::Slow => return Found::Undecided,
                    found => found == ServerProbe::Notedown,
                }
            }
            ChildKind::Pipeline => probe::pipeline_lock(&config.data_dir),
        };
        if is_there {
            Found::Notedown
        } else {
            Found::Nothing
        }
    }
}

/// What a look for another Notedown found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    Notedown,
    Nothing,
    /// Something is on the server's port and did not answer in time.
    Undecided,
}

#[cfg(test)]
pub(crate) mod tests;
