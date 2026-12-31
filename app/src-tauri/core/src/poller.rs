//! The poller: it calls `notedown pipeline status` and `GET /account` on their own cadence,
//! keeps the last answers and turns them into a [`Status`] whenever something changed.
//!
//! Cadence: `pipeline status` every 5 s while a window or the panel is visible and the queue
//! is not empty, 15 s while visible otherwise, 60 s when hidden; `/account` every 10 s while
//! visible, 60 s when hidden. A poll never starts while the last one of its kind still runs.
//! [`Poller::run`] starts what is due, each call on a thread of its own, and then sleeps until
//! something is due or something wakes it, so an idle app does nothing.

use reqwest::header::{AUTHORIZATION, HeaderValue};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::config::{self, AppConfig, ExistingSetup, Mode, SyncCheck, SyncMark};
use crate::notify::STALE_MS;
use crate::notify::store::{KeyRecord, NotifyStore, SyncCount};
use crate::process::{self, SpawnFn};
use crate::processes::ProcessStates;
use crate::serve_info::{self, ServeInfo};
use crate::status::{
    AccountAnswer, AccountInfo, AccountPoll, Parts, PipelineCall, PipelineFacts, Status, Subject,
    Supernote, next_change_ms, status_from,
};
use crate::supervisor::Clock;
use crate::token::{Token, TokenStore, token_key};
use crate::wake::Wake;

/// The longest [`Poller::run`] sleeps. The due times are times of the wall clock, but the wait is
/// not: on a Mac `Condvar::wait_timeout` gives its time to `pthread_cond_timedwait_relative_np`,
/// and the kernel measures it on the clock of `Instant` (`mach_absolute_time`). That clock stands
/// still while the Mac sleeps, and nobody can set it. The app says when the Mac woke
/// ([`AppCore::clock_moved`](crate::app::AppCore::clock_moved)); without that word, and after
/// somebody set the clock, the poller looks at the wall clock again at most this long after it. A
/// clock that was set back still moves the polls away by as much.
pub const MAX_WAIT: Duration = Duration::from_secs(60);

/// The longest a `pipeline status` call may take before it is ended.
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(60);

/// The longest a check waits: for the call that runs and for its own.
const CHECK_LIMIT: Duration = Duration::from_secs(2 * STATUS_TIMEOUT.as_secs());
const NOT_CHECKED: &str = "The check took too long. Press Check again.";

/// The connect and the whole-request timeouts of `GET /account`.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);

/// The time between two `pipeline status` calls.
pub fn pipeline_every(visible: bool, queue_not_empty: bool) -> Duration {
    Duration::from_secs(match (visible, queue_not_empty) {
        (true, true) => 5,
        (true, false) => 15,
        (false, _) => 60,
    })
}

/// The time between two `/account` polls.
pub fn account_every(visible: bool) -> Duration {
    Duration::from_secs(if visible { 10 } else { 60 })
}

/// The arguments of `pipeline status`: `--account` only when the config names one.
pub fn pipeline_status_args(config: &AppConfig) -> Vec<String> {
    let mut args = vec![
        "pipeline".to_owned(),
        "status".to_owned(),
        "--data".to_owned(),
        config.data_dir.to_string_lossy().into_owned(),
    ];
    if let Some(account) = config.account.as_deref().filter(|a| !a.is_empty()) {
        args.extend(["--account".to_owned(), account.to_owned()]);
    }
    args
}

/// The REST base the app polls: its own server on loopback in Local mode, the configured
/// address in Remote mode, none without a mode or an address.
pub fn rest_base(config: &AppConfig, serve_info: &ServeInfo) -> Option<String> {
    match config.mode {
        Mode::NotSet => None,
        Mode::Local => Some(serve_info::local_rest_base(
            serve_info,
            serve_info::server_toml_addr(&config.data_dir),
        )),
        Mode::Remote => {
            let url = config.server_url.as_deref()?.trim().trim_end_matches('/');
            if url.is_empty() {
                None
            } else if url.ends_with("/rest/v1") {
                Some(url.to_owned())
            } else {
                Some(format!("{url}/rest/v1"))
            }
        }
    }
}

/// Where the answers come from: the sidecar and the server, or fakes in the tests.
pub trait Sources: Send + Sync {
    /// What the data folder `dir` holds. On a disk that sleeps or on a network it can take long.
    fn existing_setup(&self, dir: &Path) -> ExistingSetup {
        config::existing_setup(dir)
    }
    /// Runs `notedown` with `args` (`pipeline status ...`).
    fn pipeline_status(&self, args: &[String]) -> PipelineCall;
    /// `GET <base>/account`, with the token when there is one.
    fn account(&self, base: &str, token: Option<&Token>) -> AccountAnswer;
    /// The highest journal number of the token's account: the `end` of `GET <base>/events`.
    fn events_end(&self, base: &str, token: &Token) -> Result<u64, String>;
    /// What the first sync after the journal number `mark` deleted: the journal end now, then
    /// the device deletes of the config's account up to it (this Mac: the journal on disk,
    /// another machine: `GET /events`).
    fn first_sync(
        &self,
        config: &AppConfig,
        base: &str,
        token: &Token,
        mark: u64,
    ) -> Result<SyncCheck, String>;
    /// What the devices changed after the journal number `cursor`: the journal end now, then
    /// the files the devices changed up to it (`GET /events`).
    fn device_changes(
        &self,
        base: &str,
        token: &Token,
        cursor: u64,
    ) -> Result<DeviceChanges, String>;
}

/// The files the devices changed after a cursor, up to `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceChanges {
    /// `None` when it cannot be told (see [`crate::setup::count_device_files`]).
    pub files: Option<u64>,
    /// The journal end the count went up to: the next count starts after it.
    pub end: u64,
}

/// What the poller reads from the rest of the app at each tick.
#[derive(Clone)]
pub struct Inputs {
    pub config: AppConfig,
    pub config_reset: bool,
    pub processes: ProcessStates,
    pub serve_info: ServeInfo,
    /// What the notifications remember. The poller reads the count of the last device sync
    /// for the status and writes its own fields (the count) only.
    pub notify: Arc<NotifyStore>,
}

pub type InputsFn = Arc<dyn Fn() -> Inputs + Send + Sync>;

type Listener = Box<dyn Fn(&Status) + Send + Sync>;
type MarkListener = Box<dyn Fn(SyncMark) + Send + Sync>;
/// Hears that the Supernote uses another host.
type HostListener = Box<dyn Fn(bool) + Send + Sync>;
type CheckListener = Box<dyn Fn(String, SyncCheck) + Send + Sync>;

/// The status poller. Cheap to share: clones use the same state.
#[derive(Clone)]
pub struct Poller {
    inner: Arc<Inner>,
}

struct Inner {
    sources: Arc<dyn Sources>,
    tokens: Arc<dyn TokenStore>,
    inputs: InputsFn,
    clock: Clock,
    /// Held for a moment only, never during a call or a look at a file: the thread of the UI
    /// takes it too.
    state: Mutex<State>,
    /// Goes with `state`: a poll ended, or the poller stopped.
    ended: Condvar,
    /// Taken before `state` while a status is made and handed out, so listeners see the
    /// statuses in order.
    listeners: Mutex<Vec<Listener>>,
    /// Gets the sync mark of an account on another machine (see [`Poller::on_sync_mark`]).
    marks: Mutex<Option<MarkListener>>,
    /// Gets the check of the first sync (see [`Poller::on_sync_checked`]).
    checks: Mutex<Option<CheckListener>>,
    /// Hear of another host of the Supernote (see [`Poller::on_supernote`]).
    hosts: Mutex<Vec<HostListener>>,
    stopped: AtomicBool,
    /// Wakes [`Poller::run`]. Apart from the rest, so a [`Poller::waker`] holds nothing else.
    wake: Arc<Wake>,
    /// This Mac's server listens since the last `/account` poll started: one more is due. Apart
    /// from the rest for [`Poller::listens`], which holds only this and the wake.
    listens: Arc<AtomicBool>,
    #[cfg(test)]
    hooks: Hooks,
}

/// What the tests see of [`Poller::run`].
#[cfg(test)]
#[derive(Default)]
struct Hooks {
    ticks: std::sync::atomic::AtomicUsize,
    /// No time ends the sleep of `run`, only a wake.
    only_wakes: AtomicBool,
    /// The calls of [`Poller::refresh`] that are through.
    refreshed: std::sync::atomic::AtomicUsize,
}

#[derive(Default)]
struct State {
    visible: bool,
    pipeline: Slot<PipelineCall>,
    account: Slot<AccountPoll>,
    status: Option<Status>,
    existing: Option<Existing>,
    /// When the last call for the mark of a server on another machine failed.
    mark_failed_ms: Option<u64>,
    /// When the last check of the first sync failed.
    check_failed_ms: Option<u64>,
    /// Why it failed, with the mark it was for (shown in the status while that mark holds).
    check_error: Option<(SyncMark, String)>,
    /// When the last call for the count of a device sync (or for the journal end of its
    /// baseline) failed.
    count_failed_ms: Option<u64>,
    /// The `lastSyncMs` whose count fails since `count_failing_since`. Another sync (or none
    /// known, after a start) starts its own [`COUNT_GIVE_UP_MS`].
    failing_sync: Option<u64>,
    /// What the last `/account` answer in this run said of the device syncs.
    sync_seen: Option<SyncSeen>,
    /// The Supernote and the host that it uses, of the last `/account` answer that was an account. It
    /// stays while the server does not answer, such as between two runs.
    supernote: Option<(Subject, Supernote)>,
}

/// The newest device sync of one `/account` answer, for `SyncCount::counted_at_ms`.
struct SyncSeen {
    /// The token key of the login.
    key: String,
    newest: Option<u64>,
    /// When the answer came (this Mac's clock).
    polled_ms: u64,
    /// The newest sync came up since an answer at most [`STALE_MS`] before it: the sync is
    /// recent on this Mac's clock.
    recent: bool,
}

/// The least time between two failed calls for the mark of a server on another machine, and
/// between two failed checks of the first sync or counts of a device sync.
const MARK_RETRY_MS: u64 = 60_000;

/// A count of a device sync that fails this long is given up: the sync is stored without a
/// number.
const COUNT_GIVE_UP_MS: u64 = 5 * 60_000;

/// What the data folder held when it was last looked at.
struct Existing {
    dir: PathBuf,
    setup: ExistingSetup,
    at_ms: u64,
}

/// Without a mode nothing is polled; the setup still sees a new folder within this time.
const EXISTING_EVERY_MS: u64 = 15_000;

/// A due time that is always over.
const AT_ONCE: u64 = 0;

/// One kind of poll: its last result, whether a call runs and when the last one ended.
struct Slot<T> {
    /// The config the result belongs to; a result of another config is dropped.
    key: Option<Subject>,
    last: Option<T>,
    busy: bool,
    ended_ms: Option<u64>,
    /// How many calls began, and how many of them have their status out.
    begun: u64,
    done: u64,
    /// A check waits for a call that begins from now on.
    is_wanted: bool,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            key: None,
            last: None,
            busy: false,
            ended_ms: None,
            begun: 0,
            done: 0,
            is_wanted: false,
        }
    }
}

impl<T> Slot<T> {
    /// A result of another config is no result: start over.
    fn follow(&mut self, key: &Subject) {
        if self.key.as_ref() != Some(key) {
            self.key = Some(key.clone());
            self.last = None;
            self.ended_ms = None;
        }
    }

    /// The last result, when it belongs to `key`.
    fn of(&self, key: &Subject) -> Option<&T> {
        self.last
            .as_ref()
            .filter(|_| self.key.as_ref() == Some(key))
    }

    /// One more call, also after one that runs. Gives how many have to be done then.
    fn want(&mut self) -> u64 {
        self.is_wanted = true;
        self.begun + 1
    }

    fn begins(&mut self) {
        self.busy = true;
        self.begun += 1;
        self.is_wanted = false;
    }

    fn ends(&mut self) {
        self.busy = false;
        self.done = self.begun;
    }

    /// When the next call is due: `every` after the last one for `key` ended, [`AT_ONCE`]
    /// without one. `None` while a call runs: its end wakes the poller.
    fn next_ms(&self, key: &Subject, every: Duration) -> Option<u64> {
        if self.busy {
            return None;
        }
        if self.is_wanted {
            return Some(AT_ONCE);
        }
        let every = u64::try_from(every.as_millis()).unwrap_or(u64::MAX);
        let ended = self.ended_ms.filter(|_| self.key.as_ref() == Some(key));
        Some(ended.map_or(AT_ONCE, |end| end.saturating_add(every)))
    }
}

/// What can be polled now.
struct Polls {
    pipeline: bool,
    /// The REST base of `/account`.
    account: Option<String>,
    /// The server is this Mac's own, the one [`Poller::listens`] is about.
    own_server: bool,
}

impl State {
    /// Every poll is due now; one that runs is not made again.
    fn poll_now(&mut self) {
        self.pipeline.ended_ms = None;
        self.account.ended_ms = None;
    }

    /// When the next `pipeline status` and the next `/account` are due. The queue and the
    /// visibility of this moment give the cadence. This Mac's server is asked at once when
    /// it `listens` now.
    fn next_polls(
        &self,
        key: &Subject,
        polls: &Polls,
        listens: bool,
    ) -> (Option<u64>, Option<u64>) {
        let queue = queue_not_empty(self.pipeline.of(key));
        let pipeline = pipeline_every(self.visible, queue);
        let account = account_every(self.visible);
        (
            polls
                .pipeline
                .then(|| self.pipeline.next_ms(key, pipeline))
                .flatten(),
            polls
                .account
                .as_ref()
                .and_then(|_| self.account.next_ms(key, account))
                .map(|at| {
                    if listens && polls.own_server {
                        AT_ONCE
                    } else {
                        at
                    }
                }),
        )
    }
}

/// The pages the pipeline still has to read; the 5 s cadence is for them.
fn queue_not_empty(call: Option<&PipelineCall>) -> bool {
    matches!(call, Some(PipelineCall::Facts(f)) if f.queued + f.pending > 0)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Poller {
    pub(crate) fn new(
        sources: Arc<dyn Sources>,
        tokens: Arc<dyn TokenStore>,
        inputs: InputsFn,
        clock: Clock,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                sources,
                tokens,
                inputs,
                clock,
                state: Mutex::new(State::default()),
                ended: Condvar::new(),
                listeners: Mutex::new(Vec::new()),
                marks: Mutex::new(None),
                checks: Mutex::new(None),
                hosts: Mutex::default(),
                stopped: AtomicBool::new(false),
                wake: Arc::default(),
                listens: Arc::default(),
                #[cfg(test)]
                hooks: Hooks::default(),
            }),
        }
    }

    /// Looks what is due and starts it, then sleeps until the next time, at most [`MAX_WAIT`], or
    /// until something wakes it: a change of the visibility, [`poll_now`](Self::poll_now),
    /// [`refresh`](Self::refresh), the end of a poll, or a [`waker`](Self::waker). Ends after
    /// [`stop`](Self::stop), also while a poll hangs. Run it once, on a thread of its own.
    pub(crate) fn run(self) {
        let stopped = || self.inner.stopped.load(Ordering::SeqCst);
        while !stopped() {
            let wait = Inner::turn(&self.inner);
            // The turn may have cleared the wake of a stop. A later one ends the wait at once.
            if stopped() {
                break;
            }
            let wait = Some(wait);
            #[cfg(test)]
            let wait = wait.filter(|_| !self.inner.hooks.only_wakes.load(Ordering::SeqCst));
            self.inner.wake.wait(wait);
        }
    }

    /// When the next look is due, from now on.
    #[cfg(test)]
    pub(crate) fn next_due_ms(&self) -> Option<u64> {
        self.inner.next_due_ms((self.inner.clock)())
    }

    /// The Mac woke or its clock was set: [`run`](Self::run) looks again what is due.
    pub(crate) fn clock_moved(&self) {
        self.inner.wake.wake();
    }

    /// Wakes [`run`](Self::run) from outside: the config or an address of the server changed. It
    /// never blocks, takes no lock of the poller and does not keep the poller alive.
    pub(crate) fn waker(&self) -> impl Fn() + Send + Sync + 'static {
        self.inner.wake.waker()
    }

    /// Tells [`run`](Self::run) that this Mac's server listens now: `/account` is polled at once,
    /// also without an account, but only in Local mode. While such a poll runs, one more follows
    /// after it, as the running one may have been sent too early ([`poll_now`](Self::poll_now)
    /// leaves it at the running one, and polls `pipeline status` too). Blocks and holds as
    /// little as a [`waker`](Self::waker).
    pub(crate) fn listens(&self) -> impl Fn() + Send + Sync + 'static {
        let (listens, wake) = (self.inner.listens.clone(), self.inner.wake.clone());
        move || {
            listens.store(true, Ordering::SeqCst);
            wake.wake();
        }
    }

    /// One look, as [`run`](Self::run) makes it: starts every poll that is due, then makes the
    /// status again.
    #[cfg(test)]
    pub(crate) fn tick(&self) {
        Inner::tick(&self.inner);
    }

    /// A window or the panel became visible or hidden: [`run`](Self::run) looks what is due by the
    /// new cadence. When the panel just opened it polls at once, as after
    /// [`poll_now`](Self::poll_now). Without anything new it wakes nobody.
    pub(crate) fn set_visible(&self, visible: bool, panel_opened: bool) {
        let mut state = lock(&self.inner.state);
        let changed = std::mem::replace(&mut state.visible, visible) != visible;
        if panel_opened {
            state.poll_now();
        }
        if changed || panel_opened {
            self.inner.wake.wake();
        }
    }

    /// Wakes [`run`](Self::run), which polls at once what is not running. It never blocks: no
    /// call and no look at a file runs under the lock it takes.
    pub fn poll_now(&self) {
        let mut state = lock(&self.inner.state);
        state.poll_now();
        self.inner.wake.wake();
    }

    /// Asks the pipeline and the server how they are, and waits until the status has both answers. A call
    /// that runs already does not count: it can be older than what somebody wants to see checked. The error
    /// is for the user.
    pub(crate) fn check(&self) -> Result<(), String> {
        let inner = &self.inner;
        let polls = inner.polls(&(inner.inputs)());
        let mut state = lock(&inner.state);
        let pipeline = polls.pipeline.then(|| state.pipeline.want());
        let account = polls.account.map(|_| state.account.want());
        inner.wake.wake();
        let waits = |state: &mut State| {
            let is_open = |needs: Option<u64>, done| needs.is_some_and(|needs| done < needs);
            let waits =
                is_open(pipeline, state.pipeline.done) || is_open(account, state.account.done);
            waits && !inner.stopped.load(Ordering::SeqCst)
        };
        let (mut state, _) = inner
            .ended
            .wait_timeout_while(state, CHECK_LIMIT, waits)
            .unwrap_or_else(PoisonError::into_inner);
        match waits(&mut state) || inner.stopped.load(Ordering::SeqCst) {
            true => Err(NOT_CHECKED.to_owned()),
            false => Ok(()),
        }
    }

    /// Makes the status again from the last answers and tells the listeners when it changed
    /// (a child changed its state).
    pub(crate) fn refresh(&self) {
        self.inner.refresh();
        self.inner.wake.wake();
        #[cfg(test)]
        self.inner.hooks.refreshed.fetch_add(1, Ordering::SeqCst);
    }

    /// The status as it is now, from the last answers. Cheap: it waits for no call.
    pub fn status(&self) -> Status {
        self.inner.make(&(self.inner.inputs)())
    }

    /// `cb` gets every new status. It runs on a poller thread and must not block or call
    /// [`Poller::on_status`].
    pub(crate) fn on_status(&self, cb: impl Fn(&Status) + Send + Sync + 'static) {
        lock(&self.inner.listeners).push(Box::new(cb));
    }

    /// `cb` gets the sync mark of an account on another machine: the journal end when a poll
    /// first sees its files imported while the config has no mark for it. It runs on a poller
    /// thread; the config checks again that the mark still belongs to the account.
    pub(crate) fn on_sync_mark(&self, cb: impl Fn(SyncMark) + Send + Sync + 'static) {
        *lock(&self.inner.marks) = Some(Box::new(cb));
    }

    /// `cb` gets the check of the first sync after the import, with the key of the mark it
    /// belongs to: once, when a poll first sees a device sync after the mark of the login and
    /// the config has no check yet. It runs on a poller thread, before the status with that
    /// sync goes out; the config checks again that the mark is still the login's.
    pub(crate) fn on_sync_checked(&self, cb: impl Fn(String, SyncCheck) + Send + Sync + 'static) {
        *lock(&self.inner.checks) = Some(Box::new(cb));
    }

    /// The Supernote, and the host and the port that it used for the server in its last request.
    pub(crate) fn supernote(&self) -> Option<Supernote> {
        let key = self.inner.current_key();
        let state = lock(&self.inner.state);
        let known = state.supernote.as_ref().filter(|(of, _)| *of == key);
        known.map(|(_, supernote)| supernote.clone())
    }

    /// Runs `cb` whenever [`supernote`](Self::supernote) is another one than before, with `true` when only
    /// the time of its last sync or login is. It runs on a poller thread and must not block.
    pub(crate) fn on_supernote(&self, cb: impl Fn(bool) + Send + Sync + 'static) {
        lock(&self.inner.hosts).push(Box::new(cb));
    }

    /// No poll runs.
    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        let state = lock(&self.inner.state);
        !state.pipeline.busy && !state.account.busy
    }

    /// From now on no time ends the sleep of [`run`](Self::run), only a wake.
    #[cfg(test)]
    pub(crate) fn only_wakes(&self) {
        self.inner.hooks.only_wakes.store(true, Ordering::SeqCst);
        // The sleep that runs may still have a time.
        self.inner.wake.wake();
    }

    /// How many calls of [`refresh`](Self::refresh) are through.
    #[cfg(test)]
    pub(crate) fn refreshed(&self) -> usize {
        self.inner.hooks.refreshed.load(Ordering::SeqCst)
    }

    /// [`run`](Self::run) sleeps, no wake waits for it and no poll runs. It stays so while nobody
    /// wakes it and no time ends its sleep.
    #[cfg(test)]
    pub(crate) fn asleep(&self) -> bool {
        self.idle() && self.inner.wake.sleeps().is_some()
    }

    /// Starts no poll any more (Quit) and ends [`run`](Self::run). It waits for neither.
    pub(crate) fn stop(&self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        self.inner.wake.wake();
        // With the lock, so that a check that is just about to wait hears it.
        let _state = lock(&self.inner.state);
        self.inner.ended.notify_all();
    }
}

impl Inner {
    /// One turn of [`Poller::run`]: a tick, and how long to wait after it. Every wake from its
    /// beginning on ends that wait.
    fn turn(this: &Arc<Self>) -> Duration {
        this.wake.clear();
        let now = (this.clock)();
        Self::tick(this);
        this.wait_after(now)
    }

    /// How long to wait after a tick that began at `tick_ms`. The clock has moved since: a time
    /// that came after the tick made the status is over by now and gives no wait at all.
    fn wait_after(&self, tick_ms: u64) -> Duration {
        self.next_due_ms(tick_ms).map_or(MAX_WAIT, |due| {
            Duration::from_millis(due.saturating_sub((self.clock)())).min(MAX_WAIT)
        })
    }

    /// The earliest time at which a tick has something to do: a poll, a look at the data folder
    /// without a mode, or a status that changes because time passes. A time that is over means
    /// now. `None` when nothing waits for a time; a poll that runs does not count.
    /// The status was made at `made_ms` or later.
    fn next_due_ms(&self, made_ms: u64) -> Option<u64> {
        let inputs = (self.inputs)();
        let key = Subject::of(&inputs.config);
        let polls = self.polls(&inputs);
        let (pipeline, account, folder) = {
            let state = lock(&self.state);
            let folder = match &state.existing {
                Some(e) if e.dir == inputs.config.data_dir => (inputs.config.mode == Mode::NotSet)
                    .then(|| e.at_ms.saturating_add(EXISTING_EVERY_MS)),
                _ => Some(AT_ONCE),
            };
            let listens = self.listens.load(Ordering::SeqCst);
            let (pipeline, account) = state.next_polls(&key, &polls, listens);
            (pipeline, account, folder)
        };
        let change = next_change_ms(&self.parts(&inputs).0, made_ms);
        [pipeline, account, folder, change]
            .into_iter()
            .flatten()
            .min()
    }

    /// What can be polled with `inputs`: nothing without a mode or after the stop.
    fn polls(&self, inputs: &Inputs) -> Polls {
        let pipeline = inputs.config.mode != Mode::NotSet && !self.stopped.load(Ordering::SeqCst);
        Polls {
            pipeline,
            account: rest_base(&inputs.config, &inputs.serve_info).filter(|_| pipeline),
            own_server: inputs.config.mode == Mode::Local,
        }
    }

    fn tick(this: &Arc<Self>) {
        #[cfg(test)]
        this.hooks.ticks.fetch_add(1, Ordering::SeqCst);
        let inputs = (this.inputs)();
        let key = Subject::of(&inputs.config);
        let now = (this.clock)();
        let polls = this.polls(&inputs);
        let due = |state: &mut State| {
            state.pipeline.follow(&key);
            state.account.follow(&key);
            let listens = this.listens.load(Ordering::SeqCst);
            let (pipeline, account) = state.next_polls(&key, &polls, listens);
            (
                pipeline.is_some_and(|at| now >= at),
                account.is_some_and(|at| now >= at),
            )
        };
        let dir = &inputs.config.data_dir;
        let stale = {
            let mut state = lock(&this.state);
            let (pipeline, _) = due(&mut state);
            // The data folder is looked at once per `pipeline status` call, and now and then
            // while there is no mode; never on each tick.
            match &state.existing {
                None => true,
                Some(e) if &e.dir != dir => true,
                Some(e) => {
                    pipeline
                        || (inputs.config.mode == Mode::NotSet
                            && now >= e.at_ms.saturating_add(EXISTING_EVERY_MS))
                }
            }
        };
        // Without the lock: the look can take long. It comes before the polls, so no answer of a
        // server is shown while the folder is not known (the pages rely on it).
        if stale {
            let setup = this.sources.existing_setup(dir);
            if (this.inputs)().config.data_dir != *dir {
                // Another folder meanwhile: the next tick is due at once and looks there.
                return;
            }
            lock(&this.state).existing = Some(Existing {
                dir: dir.clone(),
                setup,
                at_ms: now,
            });
        }
        let (pipeline, account) = {
            let mut state = lock(&this.state);
            let (pipeline, account) = due(&mut state);
            if pipeline {
                state.pipeline.begins();
            }
            if account {
                state.account.begins();
                // This poll is sent after the server said so.
                this.listens.store(false, Ordering::SeqCst);
            }
            (pipeline, account)
        };
        if pipeline {
            let this = this.clone();
            let config = inputs.config.clone();
            std::thread::spawn(move || this.poll_pipeline(&config));
        }
        if let (true, Some(base)) = (account, polls.account) {
            let this = this.clone();
            let config = inputs.config.clone();
            std::thread::spawn(move || this.poll_account(&config, &base));
        }
        this.refresh();
    }

    fn poll_pipeline(&self, config: &AppConfig) {
        let call = self.sources.pipeline_status(&pipeline_status_args(config));
        let key = Subject::of(config);
        let current = self.current_key();
        {
            let mut state = lock(&self.state);
            let slot = &mut state.pipeline;
            if current == key && slot.key.as_ref() == Some(&key) {
                slot.last = Some(call);
                slot.ended_ms = Some((self.clock)());
            }
        }
        self.refresh();
        // Busy until the status with this answer is out, so a poll never overlaps its own
        // hand-out.
        self.poll_ended(|state| state.pipeline.ends());
    }

    fn poll_account(&self, config: &AppConfig, base: &str) {
        // The token is read here, on the poll's thread: the Keychain may take its time.
        let (token, answer) = match token_key(config).map(|k| self.tokens.get(&k)) {
            None | Some(Ok(None)) => (None, self.sources.account(base, None)),
            Some(Ok(Some(token))) => {
                let answer = self.sources.account(base, Some(&token));
                (Some(token), answer)
            }
            Some(Err(e)) => (None, AccountAnswer::Failed(e.to_string())),
        };
        let had_token = token.is_some();
        // The mark and the check of the first sync are saved before the status with this
        // answer goes out: no status shows the import done without its mark, or the first sync
        // without its check. Each runs once (and at most once a minute while it fails) and is
        // bounded: the mark by one REST call (8 s), the check by REST calls of 8 s each and, on
        // this Mac, `journal tail` (`setup::CHECK_TIMEOUT`, 30 s). The status waits that long.
        if let Some(token) = token.as_ref() {
            if self.wants_mark(config, &answer) {
                self.mark_remote(config, base, token, &answer);
            } else if let Some(mark) = self.wants_check(config, &answer) {
                self.check_first_sync(config, base, token, &mark);
            }
            // The count of a device sync is saved before the status with that sync goes out
            // too, so the Supernote page shows it at once. A count ends within
            // `setup::COUNT_BUDGET` (20 s, the journal end and the pages); a failed one is tried
            // again a minute later. The give-up after 5 minutes reads the journal end once more.
            if let AccountAnswer::Account(info) = &answer {
                self.count_sync(config, base, token, info);
            }
        }
        let key = Subject::of(config);
        let current = self.current_key();
        let mut changed = None;
        {
            let now = (self.clock)();
            let mut state = lock(&self.state);
            if let (true, AccountAnswer::Account(info)) = (current == key, &answer) {
                let new = info.supernote(now);
                let old = state.supernote.take().filter(|(of, _)| *of == key);
                let old = old.map(|(_, supernote)| supernote);
                if old.as_ref() != Some(&new) {
                    let same = |old: &Supernote| {
                        (&old.host, old.is_missing) == (&new.host, new.is_missing)
                    };
                    changed = Some(old.as_ref().is_some_and(same));
                }
                state.supernote = Some((key.clone(), new));
            }
            let slot = &mut state.account;
            if current == key && slot.key.as_ref() == Some(&key) {
                // Not answering counts from the first poll of a row without an answer.
                let unreachable_since_ms = match answer {
                    AccountAnswer::Unreachable(_) => Some(
                        slot.last
                            .as_ref()
                            .and_then(|p| p.unreachable_since_ms)
                            .unwrap_or(now),
                    ),
                    _ => None,
                };
                slot.last = Some(AccountPoll {
                    had_token,
                    answer,
                    unreachable_since_ms,
                });
                slot.ended_ms = Some(now);
            }
        }
        if let Some(only_time) = changed {
            for cb in lock(&self.hosts).iter() {
                cb(only_time);
            }
        }
        self.refresh();
        self.poll_ended(|state| state.account.ends());
    }

    /// Lets go of a slot and wakes the poller in one step: the next due time counts from this
    /// poll, and the config may have changed while it ran.
    fn poll_ended(&self, free: impl FnOnce(&mut State)) {
        let mut state = lock(&self.state);
        free(&mut state);
        self.ended.notify_all();
        self.wake.wake();
    }

    /// On another machine the import is done there: the first poll that sees the files
    /// imported, with no mark for the account yet, takes the mark (see [`mark_remote`]).
    ///
    /// [`mark_remote`]: Self::mark_remote
    fn wants_mark(&self, config: &AppConfig, answer: &AccountAnswer) -> bool {
        let AccountAnswer::Account(info) = answer else {
            return false;
        };
        if config.mode != Mode::Remote || info.imported != Some(true) {
            return false;
        }
        let Some(key) = token_key(config) else {
            return false;
        };
        let now = (self.clock)();
        let tried = lock(&self.state).mark_failed_ms;
        !config
            .setup
            .sync_mark
            .as_ref()
            .is_some_and(|m| m.key == key)
            && lock(&self.marks).is_some()
            && tried.is_none_or(|at| now >= at.saturating_add(MARK_RETRY_MS))
    }

    /// Asks the server for the journal end and hands the mark out. A failed call is tried
    /// again at most once in [`MARK_RETRY_MS`].
    fn mark_remote(&self, config: &AppConfig, base: &str, token: &Token, answer: &AccountAnswer) {
        let Some(key) = token_key(config) else {
            return;
        };
        // The newest device sync the server reported: a later one is the first sync.
        let sync_at_mark = match answer {
            AccountAnswer::Account(info) => {
                info.devices.iter().filter_map(|d| d.last_sync_ms).max()
            }
            _ => None,
        };
        match self.sources.events_end(base, token) {
            Ok(seq) => {
                lock(&self.state).mark_failed_ms = None;
                let at_ms = (self.clock)();
                if let Some(cb) = lock(&self.marks).as_ref() {
                    cb(SyncMark {
                        key,
                        seq,
                        at_ms,
                        sync_at_mark,
                    });
                }
            }
            Err(_) => lock(&self.state).mark_failed_ms = Some((self.clock)()),
        }
    }

    /// The mark to check the first sync after (design note 6): the config has a mark of the
    /// login and no check yet, and a device of the account synced after the mark: its
    /// `lastSyncMs` is greater than the newest one at the mark. Both are the server's times.
    fn wants_check(&self, config: &AppConfig, answer: &AccountAnswer) -> Option<SyncMark> {
        let AccountAnswer::Account(info) = answer else {
            return None;
        };
        let key = token_key(config)?;
        let mark = config.setup.sync_mark.as_ref().filter(|m| m.key == key)?;
        if config.setup.sync_checked.is_some() || lock(&self.checks).is_none() {
            return None;
        }
        let synced = info.devices.iter().any(|d| {
            d.last_sync_ms
                .is_some_and(|at| mark.sync_at_mark.is_none_or(|m| at > m))
        });
        let now = (self.clock)();
        let tried = lock(&self.state).check_failed_ms;
        (synced && tried.is_none_or(|at| now >= at.saturating_add(MARK_RETRY_MS)))
            .then(|| mark.clone())
    }

    /// Counts what the first sync deleted and hands the check out. A failed check is tried
    /// again at most once in [`MARK_RETRY_MS`].
    fn check_first_sync(&self, config: &AppConfig, base: &str, token: &Token, mark: &SyncMark) {
        match self.sources.first_sync(config, base, token, mark.seq) {
            Ok(check) => {
                {
                    let mut state = lock(&self.state);
                    state.check_failed_ms = None;
                    state.check_error = None;
                }
                if let Some(cb) = lock(&self.checks).as_ref() {
                    cb(mark.key.clone(), check);
                }
            }
            Err(why) => {
                eprintln!("notedown: the first sync could not be checked: {why}");
                let mut state = lock(&self.state);
                state.check_failed_ms = Some((self.clock)());
                // The first line, for the Setup page.
                let line = why.trim().lines().next().unwrap_or_default().to_owned();
                state.check_error = Some((mark.clone(), line));
            }
        }
    }

    /// Keeps the newest device sync of this `/account` answer. True when that sync is recent on
    /// this Mac's clock: it came up since an answer of the same login at most [`STALE_MS`]
    /// before. The first answer of a run, or one after a long pause (a sleep), cannot tell:
    /// the sync may be hours old.
    fn see_syncs(&self, key: &str, newest: Option<u64>, now: u64) -> bool {
        let mut state = lock(&self.state);
        let recent = match state.sync_seen.as_ref().filter(|seen| seen.key == key) {
            Some(seen) if seen.newest == newest => seen.recent,
            Some(seen) => now <= seen.polled_ms.saturating_add(STALE_MS),
            None => false,
        };
        state.sync_seen = Some(SyncSeen {
            key: key.to_owned(),
            newest,
            polled_ms: now,
            recent,
        });
        recent
    }

    /// Counts the files of a new device sync into notify.json (design note 3 of plan E). Runs
    /// with notifications off too: the Supernote page shows the count.
    ///
    /// - The newest `lastSyncMs` over all devices rose above the stored one and no device of
    ///   the account syncs now: count after the cursor, store the count, the end as the new
    ///   cursor and the sync as counted.
    /// - First sight (neither a sync nor a cursor stored): the baseline, the newest sync and the
    ///   journal end, without a count.
    /// - A sync stored without a cursor: no number, the journal end as the cursor.
    /// - The import mark of the login, while its first sync is not checked: the mark is the
    ///   baseline (its seq and the newest sync at the mark); nothing is counted.
    ///
    /// A failed call stores nothing and is tried again at most once a minute. A count of one
    /// sync that fails for [`COUNT_GIVE_UP_MS`] stores the sync without a number and the
    /// journal end as the cursor, so the next count does not take its files; when that read
    /// fails too, the cursor stays and the next count takes the files of both syncs.
    fn count_sync(&self, config: &AppConfig, base: &str, token: &Token, info: &AccountInfo) {
        let Some(key) = token_key(config) else {
            return;
        };
        let notify = (self.inputs)().notify;
        let save = |what: &str, f: &dyn Fn(&mut KeyRecord)| {
            let saved = notify.update(|record| f(record.keys.entry(key.clone()).or_default()));
            if let Err(e) = saved {
                eprintln!("notedown: {what} was not saved: {e}");
            }
        };
        let now = (self.clock)();
        let newest = info.devices.iter().filter_map(|d| d.last_sync_ms).max();
        let recent = self.see_syncs(&key, newest, now);
        // The import mark: the first sync after it is checked first, then counted from it.
        if let Some(mark) = config.setup.sync_mark.as_ref().filter(|m| m.key == key)
            && config.setup.sync_checked.is_none()
        {
            save("the import mark of the sync count", &|r| {
                r.last_sync_ms = mark.sync_at_mark;
                r.cursor = Some(mark.seq);
            });
            return;
        }
        if info.devices.iter().any(|d| d.syncing) {
            return;
        }
        let record = notify.read().keys.get(&key).cloned().unwrap_or_default();
        let first_sight = record.last_sync_ms.is_none() && record.cursor.is_none();
        let rose = newest.is_some_and(|n| record.last_sync_ms.is_none_or(|last| n > last));
        if !first_sight && !rose {
            return;
        }
        let counted_at_ms = recent.then_some(now);
        let tried = lock(&self.state).count_failed_ms;
        if tried.is_some_and(|at| now < at.saturating_add(MARK_RETRY_MS)) {
            return;
        }
        match (first_sight, record.cursor, newest) {
            // The baseline, or a sync without a cursor: the journal end, without a count.
            (true, _, _) | (false, None, _) => match self.sources.events_end(base, token) {
                Ok(end) => {
                    {
                        let mut state = lock(&self.state);
                        state.count_failed_ms = None;
                        state.failing_sync = None;
                    }
                    save("the baseline of the sync count", &|r| {
                        r.last_sync_ms = newest;
                        r.cursor = Some(end);
                        r.count_failing_since = None;
                        if !first_sight && let Some(at_ms) = newest {
                            r.last_count = Some(SyncCount {
                                at_ms,
                                files: None,
                                counted_at_ms,
                            });
                        }
                    });
                }
                Err(_) => lock(&self.state).count_failed_ms = Some(now),
            },
            (false, Some(cursor), Some(at_ms)) => {
                match self.sources.device_changes(base, token, cursor) {
                    Ok(changes) => {
                        {
                            let mut state = lock(&self.state);
                            state.count_failed_ms = None;
                            state.failing_sync = None;
                        }
                        save("the sync count", &|r| {
                            r.last_sync_ms = Some(at_ms);
                            r.cursor = Some(changes.end);
                            r.last_count = Some(SyncCount {
                                at_ms,
                                files: changes.files,
                                counted_at_ms,
                            });
                            r.count_failing_since = None;
                        });
                    }
                    Err(why) => {
                        eprintln!("notedown: the files of the sync could not be counted: {why}");
                        let same_sync = {
                            let mut state = lock(&self.state);
                            state.count_failed_ms = Some(now);
                            state.failing_sync.replace(at_ms) == Some(at_ms)
                        };
                        let since = record
                            .count_failing_since
                            .filter(|_| same_sync)
                            .unwrap_or(now);
                        let give_up = now >= since.saturating_add(COUNT_GIVE_UP_MS);
                        // One read of the journal end, so the next count starts after this sync.
                        let end = if give_up {
                            lock(&self.state).failing_sync = None;
                            self.sources.events_end(base, token).ok()
                        } else {
                            None
                        };
                        save("the failed sync count", &|r| {
                            if give_up {
                                r.last_sync_ms = Some(at_ms);
                                if let Some(end) = end {
                                    r.cursor = Some(end);
                                }
                                r.last_count = Some(SyncCount {
                                    at_ms,
                                    files: None,
                                    counted_at_ms,
                                });
                                r.count_failing_since = None;
                            } else {
                                r.count_failing_since = Some(since);
                            }
                        });
                    }
                }
            }
            // A rise always has a newest sync.
            (false, Some(_), None) => {}
        }
    }

    fn current_key(&self) -> Subject {
        Subject::of(&(self.inputs)().config)
    }

    /// What the status is made from: `inputs` and the last answers that belong to its config.
    /// And why the last check of a first sync failed, with its mark.
    fn parts(&self, inputs: &Inputs) -> (Parts, Option<(SyncMark, String)>) {
        let key = Subject::of(&inputs.config);
        let sync_count = token_key(&inputs.config)
            .and_then(|k| inputs.notify.read().keys.get(&k).and_then(|r| r.last_count));
        let state = lock(&self.state);
        let parts = Parts {
            config: inputs.config.clone(),
            config_reset: inputs.config_reset,
            existing: match &state.existing {
                Some(e) if e.dir == inputs.config.data_dir => e.setup,
                // Until the first tick looked at a new folder. This may be the thread of the UI,
                // so it does not look itself.
                _ => ExistingSetup::default(),
            },
            server: inputs.processes.server.clone(),
            pipeline: inputs.processes.pipeline.clone(),
            device_urls: inputs.serve_info.device_urls.clone(),
            pipeline_status: state.pipeline.of(&key).cloned(),
            account: state.account.of(&key).cloned(),
            sync_count,
        };
        (parts, state.check_error.clone())
    }

    /// The status from `inputs` and the last answers that belong to its config.
    fn make(&self, inputs: &Inputs) -> Status {
        let (parts, check_error) = self.parts(inputs);
        let mut status = status_from(&parts, (self.clock)());
        // Only for the mark of the login, and only while its first sync is not checked.
        let setup = &inputs.config.setup;
        let login = token_key(&inputs.config);
        status.first_sync_error = check_error
            .filter(|(mark, _)| {
                setup.sync_checked.is_none()
                    && login.as_ref() == Some(&mark.key)
                    && setup.sync_mark.as_ref() == Some(mark)
            })
            .map(|(_, why)| why);
        status
    }

    /// Makes the status and hands it to the listeners when it changed. The listener lock is
    /// held throughout, so two threads cannot hand out their statuses out of order.
    fn refresh(&self) {
        let listeners = lock(&self.listeners);
        let status = self.make(&(self.inputs)());
        {
            let mut state = lock(&self.state);
            if state.status.as_ref() == Some(&status) {
                return;
            }
            state.status = Some(status.clone());
        }
        for listener in listeners.iter() {
            listener(&status);
        }
    }
}

/// The real sources: the sidecar for `pipeline status` and HTTP for `/account`.
pub struct RealSources {
    spawn: SpawnFn,
    /// Made on the first poll, on a poller thread: a blocking client must not be made inside
    /// an async runtime. One for the app's own server on loopback, one for another machine.
    clients: Mutex<Clients>,
}

#[derive(Default)]
struct Clients {
    loopback: Option<reqwest::blocking::Client>,
    remote: Option<reqwest::blocking::Client>,
}

impl RealSources {
    pub fn new(spawn: SpawnFn) -> Self {
        Self {
            spawn,
            clients: Mutex::default(),
        }
    }
}

impl Sources for RealSources {
    fn pipeline_status(&self, args: &[String]) -> PipelineCall {
        run_status(&self.spawn, args, STATUS_TIMEOUT)
    }

    fn events_end(&self, base: &str, token: &Token) -> Result<u64, String> {
        crate::import_job::events_end(base, token.clone())
    }

    fn first_sync(
        &self,
        config: &AppConfig,
        base: &str,
        token: &Token,
        mark: u64,
    ) -> Result<SyncCheck, String> {
        let rest = crate::rest::Rest::with_timeout(base, Some(token.clone()), REQUEST_TIMEOUT)
            .map_err(|e| e.to_string())?;
        let end = crate::setup::journal_end(&rest).map_err(|e| e.to_string())?;
        match (config.mode, config.account_slug()) {
            (Mode::Local, Some(slug)) => {
                crate::setup::sync_check_local(&self.spawn, &config.data_dir, slug, mark, end)
            }
            (Mode::Remote, Some(_)) => {
                crate::setup::sync_check_remote(&rest, mark, end).map_err(|e| e.to_string())
            }
            _ => Err("no account to check".to_owned()),
        }
    }

    fn device_changes(
        &self,
        base: &str,
        token: &Token,
        cursor: u64,
    ) -> Result<DeviceChanges, String> {
        let rest = crate::rest::Rest::with_timeout(base, Some(token.clone()), REQUEST_TIMEOUT)
            .map_err(|e| e.to_string())?;
        // The status waits for the count: every call has to end within its budget.
        let start = std::time::Instant::now();
        let end = crate::setup::journal_end(&rest).map_err(|e| e.to_string())?;
        let files = crate::setup::count_device_files_within(&rest, cursor, end, || {
            crate::setup::page_fits(start.elapsed())
        })
        .map_err(|e| e.to_string())?;
        Ok(DeviceChanges { files, end })
    }

    fn account(&self, base: &str, token: Option<&Token>) -> AccountAnswer {
        let client = match self.client(is_loopback(base)) {
            Ok(client) => client,
            Err(why) => return AccountAnswer::Failed(why),
        };
        let mut request = client.get(format!("{base}/account"));
        if let Some(token) = token {
            // The value never shows in an error or a log line: only the header carries it.
            let Ok(mut value) = HeaderValue::from_str(&format!("Bearer {}", token.expose())) else {
                return AccountAnswer::Failed("the stored login cannot be sent".to_owned());
            };
            value.set_sensitive(true);
            request = request.header(AUTHORIZATION, value);
        }
        let response = match request.send() {
            Ok(response) => response,
            Err(e) if e.is_timeout() => {
                return AccountAnswer::Unreachable("no answer in time".to_owned());
            }
            Err(e) if e.is_connect() => {
                return AccountAnswer::Unreachable(format!("no connection to {}", shown(base)));
            }
            // Without the address: it could carry a user and a password.
            Err(e) => {
                return AccountAnswer::Failed(format!("the request failed: {}", e.without_url()));
            }
        };
        match response.status().as_u16() {
            200 => match response.bytes() {
                Ok(body) => match serde_json::from_slice::<AccountInfo>(&body) {
                    Ok(info) => AccountAnswer::Account(info),
                    Err(e) => AccountAnswer::Failed(format!("the answer could not be read: {e}")),
                },
                Err(e) if e.is_timeout() => {
                    AccountAnswer::Unreachable("no answer in time".to_owned())
                }
                // Without the address, as above.
                Err(e) => AccountAnswer::Failed(format!(
                    "the answer could not be read: {}",
                    e.without_url()
                )),
            },
            401 => AccountAnswer::Refused,
            410 => AccountAnswer::Failed("the account was removed".to_owned()),
            // A proxy in front of a server that is down. A Notedown server that answers 503
            // itself (store_damaged) sends its JSON error and is there.
            code @ (502..=504) => {
                let own_error = code == 503
                    && response
                        .bytes()
                        .ok()
                        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                        .is_some_and(|v| v.get("error").is_some());
                if own_error {
                    AccountAnswer::Failed(format!("the server answered {code}"))
                } else {
                    AccountAnswer::Unreachable(format!(
                        "the server behind {} does not answer ({code})",
                        shown(base)
                    ))
                }
            }
            code => AccountAnswer::Failed(format!("the server answered {code}")),
        }
    }
}

/// Whether `base` is on this Mac: a loopback address or `localhost`.
pub(crate) fn is_loopback(base: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let ip = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || ip
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The address for a line of text, without a user or a password in it.
pub(crate) fn shown(base: &str) -> String {
    match reqwest::Url::parse(base) {
        Ok(mut url) => {
            let _ = url.set_username("");
            let _ = url.set_password(None);
            url.as_str().trim_end_matches('/').to_owned()
        }
        Err(_) => "the server".to_owned(),
    }
}

impl RealSources {
    /// The client for `loopback` or another machine, made once. Neither follows a redirect: a
    /// Notedown server never sends one, so a redirect is shown as "the server answered 301"
    /// and the token never goes to another address. The loopback client uses no proxy: the
    /// app's own server is on this Mac, and a system proxy must not see its token.
    fn client(&self, loopback: bool) -> Result<reqwest::blocking::Client, String> {
        let mut clients = lock(&self.clients);
        let slot = if loopback {
            &mut clients.loopback
        } else {
            &mut clients.remote
        };
        if let Some(client) = slot.as_ref() {
            return Ok(client.clone());
        }
        let mut builder = reqwest::blocking::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none());
        if loopback {
            builder = builder.no_proxy();
        }
        let made = builder
            .build()
            .map_err(|e| format!("no HTTP client: {e}"))?;
        *slot = Some(made.clone());
        Ok(made)
    }
}

/// Runs `pipeline status` and reads its answer; ends it after `timeout`.
pub fn run_status(spawn: &SpawnFn, args: &[String], timeout: Duration) -> PipelineCall {
    match process::run_bounded(spawn, args, timeout) {
        Ok(output) => read_status(&output),
        Err(why) => PipelineCall::Failed(why),
    }
}

fn read_status(output: &Output) -> PipelineCall {
    if output.status.success() {
        return match serde_json::from_slice::<PipelineFacts>(&output.stdout) {
            Ok(facts) => PipelineCall::Facts(facts),
            Err(e) => PipelineCall::Failed(format!("the answer could not be read: {e}")),
        };
    }
    PipelineCall::Failed(process::error_text(&output.stderr, output.status))
}

#[cfg(test)]
mod tests;
