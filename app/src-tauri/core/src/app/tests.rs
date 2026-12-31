//! The whole core in a temp folder: the sidecar is a small shell script, the tokens are in
//! memory, the notices are only counted, and the server is a closed port on loopback. The
//! config names its data folder, so the default one in the user's home is never looked at.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Instant;

use super::*;
use crate::config::{AppConfig, Mode, NotificationChoices, StartView};
use crate::import_job::Host as _;
use crate::notify::deliver::FakeDeliver;
use crate::notify::store::{KeyRecord, SyncCount};
use crate::pause::{OcrPause, PauseChoice};
use crate::probe::test_server::{TestServer, free_port, notedown_401};
use crate::processes;
use crate::processes::tests::{running_pid, wait_until};
use crate::rest::test_http::{Act, Routed, answer};
use crate::supervisor::{ChildState, system_clock};
use crate::test_procs::{HANG_GUARD, gone, kill_in, left_in, tagged_sleep};
use crate::token::MemoryStore;

/// The sidecar of a rig: it writes each call into `calls`. `serve` waits, and `pipeline` waits
/// or, while there is a file `ends`, ends at once. Every other call fails, unless the script of
/// [`Rig::also`] takes it.
const SIDECAR: &str = r#"#!/bin/sh
dir="${0%/*}"
echo "$*" >> "$dir/calls"
if [ -e "$dir/also" ]; then . "$dir/also"; fi
case "$1 $2" in
  "serve --data") exec "$dir/sleep" 331 ;;
  "pipeline --data")
    if [ -e "$dir/ends" ]; then echo "error: the test ends it" >&2; exit 3; fi
    exec "$dir/sleep" 332 ;;
esac
echo "error: not in this test" >&2
exit 1
"#;

pub(crate) struct Rig {
    dir: tempfile::TempDir,
    pub(crate) deliver: Arc<FakeDeliver>,
    pub(crate) tokens: Arc<MemoryStore>,
}

/// Whatever a failed test leaves running goes with its folder.
impl Drop for Rig {
    fn drop(&mut self) {
        kill_in(self.dir.path());
    }
}

/// A started core and what it told.
pub(crate) struct Started {
    pub(crate) core: Arc<AppCore>,
    pub(crate) told: Receiver<Event>,
}

impl Started {
    /// Waits until the first start of the children is through. It uses the server until then.
    pub(crate) fn first_start_is_over(&self) {
        let server = self.core.jobs.server_use();
        let over = || self.core.processes.began() && server.hold_for_test().is_some();
        assert!(wait_until(over), "the first start does not end");
    }
}

impl Rig {
    pub(crate) fn new() -> Self {
        let rig = Self {
            dir: tempfile::tempdir().unwrap(),
            deliver: Arc::new(FakeDeliver::default()),
            tokens: Arc::new(MemoryStore::new()),
        };
        std::fs::create_dir_all(rig.data()).unwrap();
        rig.listen_on(free_port());
        tagged_sleep(rig.dir.path());
        let sidecar = rig.sidecar();
        std::fs::write(&sidecar, SIDECAR).unwrap();
        std::fs::set_permissions(&sidecar, std::fs::Permissions::from_mode(0o755)).unwrap();
        rig
    }

    /// Points `server.toml` at `port` on loopback.
    pub(crate) fn listen_on(&self, port: u16) {
        std::fs::write(
            self.data().join("server.toml"),
            format!("listen = [\"127.0.0.1:{port}\"]\n"),
        )
        .unwrap();
    }

    /// The sidecar runs `script` first in each call; it goes on when that does not end it.
    /// `$dir` is the rig's folder and `$dir/sleep` its own sleep.
    pub(crate) fn also(&self, script: &str) {
        std::fs::write(self.path("also"), script).unwrap();
    }

    /// `name` in the rig's folder.
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn sidecar(&self) -> PathBuf {
        self.path("notedown")
    }

    pub(crate) fn data(&self) -> PathBuf {
        self.path("data")
    }

    pub(crate) fn config_dir(&self) -> PathBuf {
        self.path("config")
    }

    /// A config of this folder. The Markdown folder is named, so nobody asks for the default.
    pub(crate) fn config(&self, mode: Mode) -> AppConfig {
        AppConfig {
            mode,
            data_dir: self.data(),
            server_url: (mode == Mode::Remote).then(|| format!("http://127.0.0.1:{}", free_port())),
            account: (mode != Mode::NotSet).then(|| "jordi".to_owned()),
            markdown_dirs: [("jordi".to_owned(), self.dir.path().join("md"))].into(),
            notifications: NotificationChoices {
                enabled: true,
                ..NotificationChoices::default()
            },
            ..AppConfig::default()
        }
    }

    fn paths(&self) -> Paths {
        Paths {
            config_dir: self.config_dir(),
            data_dir: self.dir.path().join("support"),
            cache_dir: self.dir.path().join("cache"),
            downloads: Some(self.dir.path().join("Downloads")),
            sidecar: self.sidecar(),
        }
    }

    fn start_with(&self, config: &AppConfig, sink: Sink) -> Arc<AppCore> {
        self.start_at(config, system_clock(), sink)
    }

    /// Starts a core that reads the time from `clock`.
    fn start_at(&self, config: &AppConfig, clock: Clock, sink: Sink) -> Arc<AppCore> {
        crate::config::save(&self.config_dir(), config).unwrap();
        let outside = Outside {
            deliver: self.deliver.clone(),
            tokens: self.tokens.clone(),
            clock,
        };
        AppCore::start(self.paths(), outside, sink).unwrap()
    }

    pub(crate) fn start(&self, config: &AppConfig) -> Started {
        self.start_on(config, system_clock())
    }

    /// A core that only a wake gets to work, once its start is over: the clock stands still, so
    /// no poll gets due by itself, and no time ends the sleep of the poller. The start is over
    /// when the poller made the first status, followed the `changes` of the children's states and
    /// sleeps.
    pub(crate) fn start_asleep(&self, config: &AppConfig, changes: usize) -> Started {
        let now = system_clock()();
        let started = self.start_on(config, Arc::new(move || now));
        let poller = &started.core.poller;
        poller.only_wakes();
        assert!(
            wait_until(|| poller.refreshed() == 1 + changes && poller.asleep()),
            "the start does not end, {} times",
            poller.refreshed()
        );
        started
    }

    pub(crate) fn start_on(&self, config: &AppConfig, clock: Clock) -> Started {
        let (tx, told) = mpsc::channel();
        let core = self.start_at(
            config,
            clock,
            Box::new(move |event| {
                let _ = tx.send(event);
            }),
        );
        Started { core, told }
    }

    /// The calls of the sidecar that run a child.
    pub(crate) fn children_called(&self) -> Vec<String> {
        let mut calls = self.called("serve");
        calls.extend(self.called("pipeline --data"));
        calls
    }

    /// The calls of the sidecar that begin with `start`.
    pub(crate) fn called(&self, start: &str) -> Vec<String> {
        std::fs::read_to_string(self.path("calls"))
            .unwrap_or_default()
            .lines()
            .filter(|l| l.starts_with(start))
            .map(str::to_owned)
            .collect()
    }
}

impl Started {
    /// The next event that `pick` takes.
    fn next<T>(&self, what: &str, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        let until = Instant::now() + HANG_GUARD;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.told.recv_timeout(left) {
                Ok(event) => {
                    if let Some(found) = pick(event) {
                        return found;
                    }
                }
                Err(_) => panic!("no {what}"),
            }
        }
    }

    fn status(&self) -> Status {
        self.next("status", |event| match event {
            Event::Status(status) => Some(*status),
            _ => None,
        })
    }
}

#[test]
fn a_new_mac_starts_without_children_and_tells_a_status() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    assert_eq!(started.status().setup.mode, Mode::NotSet);
    // A start in the test's own hands: the core's own may still wait for its turn.
    let core = &started.core;
    core.processes.start_with(|| core.config.current());
    assert_eq!(core.processes.server().state(), ChildState::Stopped);
    assert_eq!(core.processes.pipeline().state(), ChildState::Stopped);
    core.stop_for_good();
    assert_eq!(rig.children_called(), Vec::<String>::new());
}

/// A UI has something to show from its first event on, whatever comes first of the rest.
#[test]
fn the_first_event_is_the_status() {
    for mode in [Mode::NotSet, Mode::Local, Mode::Remote] {
        // The other threads of the start can be fast or slow.
        for round in 0..5 {
            let rig = Rig::new();
            let started = rig.start(&rig.config(mode));
            let first = started.told.recv_timeout(HANG_GUARD).expect("no event");
            let Event::Status(status) = first else {
                panic!("{mode:?}, round {round}: another event came first");
            };
            assert_eq!(status.setup.mode, mode);
        }
    }
}

/// The first status comes from the thread of the UI: it knows nothing of the folder yet.
#[test]
fn the_first_status_is_made_without_a_look_at_the_data_folder() {
    let rig = Rig::new();
    std::fs::write(rig.data().join("pipeline.toml"), "").unwrap();
    let started = rig.start(&rig.config(Mode::Remote));
    let Ok(Event::Status(first)) = started.told.recv_timeout(HANG_GUARD) else {
        panic!("the status is not the first event");
    };
    assert!(!first.existing.pipeline);
    started.next("the look at the folder", |event| match event {
        Event::Status(status) => status.existing.pipeline.then_some(()),
        _ => None,
    });
}

/// The folder is on a disk that does not answer: a pipe that nobody writes to stands for it.
#[test]
fn a_data_folder_that_hangs_does_not_hold_the_start() {
    let rig = Rig::new();
    let file = rig.data().join("pipeline.toml");
    let made = std::process::Command::new("mkfifo").arg(&file).status();
    assert!(made.unwrap().success());
    let mut config = rig.config(Mode::Local);
    // The app then reads which one the pipeline has.
    config.markdown_dirs.clear();
    let start = Instant::now();
    let release = {
        let file = file.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            // Ends the read.
            drop(std::fs::OpenOptions::new().write(true).open(file));
        })
    };
    let started = rig.start(&config);
    // The thread that starts the children is at the file by now.
    std::thread::sleep(Duration::from_millis(300));
    // The app asks this on the thread of the UI right after the start.
    assert!(!started.core.take_first_start());
    let took = start.elapsed();
    release.join().unwrap();
    drop(started);
    assert!(took < Duration::from_secs(2), "{took:?}");
}

#[test]
fn a_child_that_ends_is_told_and_the_status_follows() {
    let rig = Rig::new();
    std::fs::write(rig.data().join("pipeline.toml"), "").unwrap();
    std::fs::write(rig.dir.path().join("ends"), "").unwrap();
    // On another machine only the pipeline is a child.
    let started = rig.start(&rig.config(Mode::Remote));
    // Each end has its own time, so its status is known. The poller's own second can come
    // right between an end and its event: then the next end counts.
    let mut ended: Option<ChildState> = None;
    started.next("status after the end of a child", |event| match event {
        Event::Process {
            kind: ChildKind::Pipeline,
            state: state @ ChildState::Backoff { .. },
        } => {
            let ChildState::Backoff { last_error, .. } = &state else {
                unreachable!()
            };
            assert_eq!(last_error, "error: the test ends it");
            ended = Some(state);
            None
        }
        Event::Status(status) => (ended.as_ref() == Some(&status.pipeline.state)).then_some(()),
        _ => None,
    });
}

#[test]
fn leaving_an_account_closes_the_review_before_it_is_told() {
    let rig = Rig::new();
    let review = Arc::new(Mutex::new(None::<Review>));
    let (seen, closed) = (review.clone(), mpsc::channel());
    let tell = closed.0;
    let core = rig.start_with(
        &rig.config(Mode::Remote),
        Box::new(move |event| {
            if let Event::Library(LibraryEvent::Relist { leave, .. }) = event {
                let closes = seen.lock().unwrap().as_ref().map(Review::all_closes);
                let _ = tell.send((leave, closes));
            }
        }),
    );
    let next = || closed.1.recv_timeout(HANG_GUARD).expect("no relist");
    // The first binding keeps the review.
    assert!(!next().0);
    *review.lock().unwrap() = Some(core.review.clone());
    assert_eq!(core.review.all_closes(), 0);
    core.config.forget_login().unwrap();
    core.library.relogin();
    assert_eq!(next(), (true, Some(1)));
    // The sink of this test holds the review, which holds the library: let it go.
    *review.lock().unwrap() = None;
}

/// The review closes on the thread that finds the account gone: a sink that hangs holds up what
/// the window hears, and never the end of the old account's renders.
#[test]
fn a_sink_that_hangs_does_not_delay_the_close_of_the_review() {
    let rig = Rig::new();
    let (open, gate) = mpsc::channel::<()>();
    let core = rig.start_with(
        &rig.config(Mode::Remote),
        Box::new(move |_| {
            // Waits until the test lets go of the other end.
            let _ = gate.recv();
        }),
    );
    assert!(
        wait_until(|| core.library.state().is_some()),
        "the library does not bind"
    );
    core.config.forget_login().unwrap();
    core.library.relogin();
    assert_eq!(core.review.all_closes(), 1);
    drop(open);
}

#[test]
fn a_sink_that_panics_loses_one_event_only() {
    let rig = Rig::new();
    let (tx, told) = mpsc::channel();
    let first = AtomicBool::new(true);
    let core = rig.start_with(
        &rig.config(Mode::NotSet),
        Box::new(move |event| {
            if first.swap(false, Ordering::SeqCst) {
                let _ = tx.send(None);
                panic!("the sink of this test panics once");
            }
            let _ = tx.send(Some(event));
        }),
    );
    assert!(matches!(told.recv_timeout(HANG_GUARD), Ok(None)));
    // One that comes after the panic for certain.
    core.library.relogin();
    loop {
        match told.recv_timeout(HANG_GUARD) {
            Ok(Some(Event::Library(LibraryEvent::Relist { .. }))) => break,
            Ok(_) => {}
            Err(_) => panic!("no event after the panic"),
        }
    }
}

#[test]
fn stop_for_good_ends_the_children_and_shows_no_notice() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::Local));
    let core = &started.core;
    running_pid(core.processes.server());
    running_pid(core.processes.pipeline());

    core.stop_for_good();
    assert_eq!(core.processes.server().state(), ChildState::Stopped);
    assert_eq!(core.processes.pipeline().state(), ChildState::Stopped);
    assert!(gone(rig.dir.path()), "{}", left_in(rig.dir.path()));

    // Something to say, had the notifier lived: its thread is gone, and with it its hold of
    // the deliverer (the rig and the core have the only other ones).
    synced(core);
    core.poller.refresh();
    assert!(
        wait_until(|| Arc::strong_count(&rig.deliver) == 2),
        "the notifier still runs"
    );
    assert_eq!(rig.deliver.shown().len(), 0);

    // A second call, from another thread, finds nothing to wait for.
    let (done, second) = mpsc::channel();
    let again = started.core.clone();
    std::thread::spawn(move || {
        again.stop_for_good();
        let _ = done.send(());
    });
    second.recv_timeout(HANG_GUARD).expect("it waits");
    core.processes.start_with(|| core.config.current());
    assert_eq!(core.processes.server().state(), ChildState::Stopped);
}

/// A device sync of 12 files, counted now and not shown yet.
fn synced(core: &AppCore) {
    let now = system_clock()();
    let key = token_key(&core.config.current()).unwrap();
    core.notify
        .update(|record| {
            record.keys.insert(
                key,
                KeyRecord {
                    last_sync_ms: Some(now),
                    cursor: Some(1),
                    last_count: Some(SyncCount {
                        at_ms: now,
                        files: Some(12),
                        counted_at_ms: Some(now),
                    }),
                    sync_shown_at: Some(1),
                    ..KeyRecord::default()
                },
            );
        })
        .unwrap();
}

/// The other half of the test above: while the core runs, the same sync is shown.
#[test]
fn a_counted_sync_reaches_the_deliverer() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::Remote));
    synced(&started.core);
    assert!(wait_until(|| {
        started.core.poller.refresh();
        !rig.deliver.shown().is_empty()
    }));
    assert_eq!(rig.deliver.shown()[0].body, "12 files changed.");
}

#[test]
fn nothing_of_the_core_lives_after_the_stop() {
    let rig = Rig::new();
    let Started { core, told } = rig.start(&rig.config(Mode::Local));
    running_pid(core.processes.server());
    running_pid(core.processes.pipeline());
    core.stop_for_good();

    let (weak, processes) = (Arc::downgrade(&core), Arc::downgrade(&core.processes));
    drop(core);
    assert!(weak.upgrade().is_none(), "something holds the core");
    // The poller, the library and the jobs hold the children: they are gone too, with every
    // thread that held one of them.
    assert!(
        wait_until(|| processes.strong_count() == 0),
        "something holds the children"
    );
    // The events that were on their way, until the sink itself is gone.
    let until = Instant::now() + HANG_GUARD;
    while told
        .recv_timeout(until.saturating_duration_since(Instant::now()))
        .is_ok()
    {}
    assert!(Instant::now() < until, "the thread of the sink still runs");
    assert!(matches!(
        told.recv_timeout(Duration::from_millis(200)),
        Err(RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn a_core_that_is_only_dropped_stops_too() {
    let rig = Rig::new();
    let Started { core, told } = rig.start(&rig.config(Mode::Local));
    running_pid(core.processes.server());
    drop(core);
    assert!(gone(rig.dir.path()), "{}", left_in(rig.dir.path()));
    while told.recv_timeout(HANG_GUARD).is_ok() {}
    assert!(matches!(
        told.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

/// It costs Quit its time once, and the children end all the same.
#[test]
fn a_save_that_hangs_holds_the_end_up_once() {
    let rig = Rig::new();
    let target = rig.dir.path().join("Plan.pdf");
    let Started { core, told: _told } = rig.start(&rig.config(Mode::Local));
    running_pid(core.processes.server());
    core.review.hang_a_save(&target);
    core.stop_for_good();
    assert!(gone(rig.dir.path()), "{}", left_in(rig.dir.path()));
    let start = Instant::now();
    drop(core);
    let again = start.elapsed();
    assert!(again < crate::review::pdf::QUIT_WAIT / 2, "{again:?}");
    // One that is only dropped.
    let rig = Rig::new();
    let Started { core, told: _told } = rig.start(&rig.config(Mode::Local));
    running_pid(core.processes.server());
    core.review.hang_a_save(&target);
    drop(core);
    assert!(gone(rig.dir.path()), "{}", left_in(rig.dir.path()));
}

/// Senders never wait: with a sink that hangs at its first event the children start and stop.
#[test]
fn a_sink_that_hangs_holds_nobody_up_and_loses_nothing() {
    let rig = Rig::new();
    let (open, gate) = mpsc::channel::<()>();
    let (tx, told) = mpsc::channel();
    let core = rig.start_with(
        &rig.config(Mode::Local),
        Box::new(move |event| {
            // Waits until the test lets go of the other end.
            let _ = gate.recv();
            let _ = tx.send(event);
        }),
    );
    running_pid(core.processes.server());
    running_pid(core.processes.pipeline());
    core.stop_for_good();
    assert!(told.try_recv().is_err());
    drop(open);
    drop(core);
    let mut states = Vec::new();
    while let Ok(event) = told.recv_timeout(HANG_GUARD) {
        if let Event::Process {
            kind: ChildKind::Server,
            state,
        } = event
        {
            states.push(state);
        }
    }
    assert!(
        matches!(
            states[..],
            [
                ChildState::Starting,
                ChildState::Running { .. },
                ChildState::Stopping,
                ChildState::Stopped
            ]
        ),
        "{states:?}"
    );
}

/// `T` has a `Debug` output: the inherent constant is only there for such a type, and it goes
/// before the one of the trait.
struct Shows<T>(std::marker::PhantomData<T>);

trait NoDebug {
    const DEBUG: bool = false;
}

impl<T> NoDebug for Shows<T> {}

impl<T: std::fmt::Debug> Shows<T> {
    const DEBUG: bool = true;
}

#[test]
fn the_hand_events_have_no_debug_output() {
    const { assert!(Shows::<Status>::DEBUG) };
    const { assert!(!Shows::<Event>::DEBUG) };
}

/// The changes of the children's states in a start on this Mac: each is `Starting`, then
/// `Running`.
const LOCAL_START: usize = 4;

/// Waits for an event with a status that `pick` takes.
fn status_with(started: &Started, what: &str, pick: impl Fn(&Status) -> bool) {
    started.next(what, |event| match event {
        Event::Status(status) => pick(&status).then_some(()),
        _ => None,
    });
}

/// The addresses come after the state of the server, so no change of a state tells them.
#[test]
fn a_new_address_of_the_server_shows_at_once() {
    let rig = Rig::new();
    rig.also(
        r#"if [ "$1" = serve ]; then
  while [ ! -e "$dir/go" ]; do "$dir/sleep" 0.1; done
  echo "notedown cloud server"
  echo "device URL: http://192.168.1.20:19072"
fi"#,
    );
    let started = rig.start_asleep(&rig.config(Mode::Local), LOCAL_START);
    std::fs::write(rig.path("go"), "").unwrap();
    status_with(&started, "address", |s| !s.server.device_urls.is_empty());
}

/// The first poll finds no server. The account is asked again when the server says that it
/// listens, once, however many addresses it has.
#[test]
fn a_server_that_comes_up_is_asked_for_the_account_at_once() {
    let rig = Rig::new();
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    let account = r#"{"slug":"jordi","userId":7,"devices":[]}"#;
    let server = Routed::start_with(
        vec![(
            "GET /rest/v1/account".to_owned(),
            Act::Answer(answer("200 OK", account)),
        )],
        move |line| {
            if line.contains("/account") {
                *count.lock().unwrap() += 1;
            }
        },
    );
    rig.also(&format!(
        r#"if [ "$1" = serve ]; then
  while [ ! -e "$dir/go" ]; do "$dir/sleep" 0.1; done
  echo "notedown cloud server"
  echo "listening on: 127.0.0.1:{}"
  echo "listening on: 127.0.0.1:1"
  echo "device URL: http://192.168.1.20:19072"
fi"#,
        server.port
    ));
    let started = rig.start_asleep(&rig.config(Mode::Local), LOCAL_START);
    let poller = &started.core.poller;
    assert_eq!(
        poller.status().connection,
        crate::status::Connection::Unreachable
    );
    std::fs::write(rig.path("go"), "").unwrap();
    // The device URL is the last line.
    status_with(&started, "answer of the server", |s| {
        s.connection == crate::status::Connection::Reached && !s.server.device_urls.is_empty()
    });
    assert!(wait_until(|| poller.asleep()));
    assert_eq!(*asked.lock().unwrap(), 1);
}

/// Another account in the config is polled at once, by nothing else than the saved change.
#[test]
fn a_saved_change_of_the_config_wakes_the_poller_of_the_core() {
    let rig = Rig::new();
    // The pipeline is not set up: its only new state.
    let started = rig.start_asleep(&rig.config(Mode::Remote), 1);
    let of = |slug: &str| {
        rig.called("pipeline status")
            .iter()
            .any(|call| call.ends_with(&format!("--account {slug}")))
    };
    assert!(of("jordi") && !of("other"));
    let changed = started.core.config.try_update(|c| {
        c.account = Some("other".to_owned());
        Ok::<(), ()>(())
    });
    assert!(changed.is_ok());
    assert!(wait_until(|| of("other")), "nothing woke the poller");
}

/// The mark and the check of the first sync tell the UI when the config took them, else not.
#[test]
fn a_saved_mark_and_a_saved_check_tell_the_setup_record() {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig {
        mode: Mode::Remote,
        server_url: Some("http://127.0.0.1:1".to_owned()),
        account: Some("jordi".to_owned()),
        data_dir: dir.path().join("data"),
        ..AppConfig::default()
    };
    let key = token_key(&config).unwrap();
    crate::config::save(dir.path(), &config).unwrap();
    let state = ConfigState::load(dir.path().to_owned());
    let (tell, told) = mpsc::channel();
    let records = || {
        told.try_iter()
            .filter(|e| matches!(e, Event::SetupRecord))
            .count()
    };
    let mark = |key: &str| SyncMark {
        key: key.to_owned(),
        seq: 7,
        at_ms: 1,
        sync_at_mark: None,
    };
    keep_mark(&state, &tell, mark("another login"));
    assert_eq!(records(), 0);
    keep_mark(&state, &tell, mark(&key));
    assert_eq!(records(), 1);
    keep_mark(&state, &tell, mark(&key));
    assert_eq!(records(), 0, "the login has a mark already");
    keep_check(&state, &tell, &key, SyncCheck::default());
    assert_eq!(records(), 1);
    keep_check(&state, &tell, &key, SyncCheck::default());
    assert_eq!(records(), 0, "the first sync is checked already");
    // Nothing is told of a mark or a check that was not saved.
    crate::config::save(dir.path(), &config).unwrap();
    let full = ConfigState::load_with(
        dir.path().to_owned(),
        Arc::new(|_: &Path, _: &AppConfig| Err(std::io::Error::other("disk full"))),
    );
    keep_mark(&full, &tell, mark(&key));
    assert_eq!(records(), 0);
}

/// A panel that opens or closes next to the library says nothing new about the library: its
/// reviews close only when it hides.
#[test]
fn only_a_library_that_hides_closes_its_reviews() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    let core = &started.core;
    core.set_visible(true, false, false, true);
    core.set_visible(true, true, false, false);
    core.set_visible(false, true, false, false);
    assert_eq!(core.review.all_closes(), 0);
    core.set_visible(false, false, false, false);
    assert_eq!(core.review.all_closes(), 1);
    core.set_visible(true, false, false, true);
    assert_eq!(core.review.all_closes(), 1);
}

/// A pause that ended while the app was closed, and one that ends while it runs.
#[test]
fn an_ended_pause_is_cleared_and_told() {
    let rig = Rig::new();
    let ended = Some(crate::pause::OcrPause { until_ms: Some(1) });
    let started = rig.start(&AppConfig {
        ocr_pause: ended,
        ..rig.config(Mode::NotSet)
    });
    for _ in 0..2 {
        started.next("changed pause", |event| {
            matches!(event, Event::PauseChanged).then_some(())
        });
        assert_eq!(started.core.config.current().ocr_pause, None);
        started.core.config.set_ocr_pause(ended).unwrap();
    }
}

/// A clock that only the test moves.
fn hand_clock() -> (Arc<AtomicU64>, Clock) {
    let now = Arc::new(AtomicU64::new(system_clock()()));
    let read = now.clone();
    (now, Arc::new(move || read.load(Ordering::SeqCst)))
}

/// Waits until the watch of the pause sleeps for `time`.
fn watch_sleeps(core: &AppCore, time: Option<Duration>) {
    assert!(
        wait_until(|| core.ending.pause.sleeps() == Some(time)),
        "it sleeps for {:?}",
        core.ending.pause.sleeps()
    );
}

/// Drops the core and answers how often a changed pause was told, from its start on.
fn pauses_told(started: Started) -> usize {
    let Started { core, told } = started;
    drop(core);
    let mut changes = 0;
    loop {
        match told.recv_timeout(HANG_GUARD) {
            Ok(Event::PauseChanged) => changes += 1,
            Ok(_) => {}
            Err(why) => {
                assert_eq!(why, RecvTimeoutError::Disconnected);
                return changes;
            }
        }
    }
}

const MIN: u64 = 60_000;

/// Waits until the first pipeline runs and has noted its call. A child that is stopped before that
/// is missing in the calls.
fn first_pipeline_ran(rig: &Rig, core: &AppCore) {
    running_pid(core.processes.pipeline());
    assert!(wait_until(|| rig.called("pipeline --data").len() == 1));
}

#[test]
fn a_pause_set_later_wakes_the_watch() {
    let rig = Rig::new();
    let (now, clock) = hand_clock();
    let started = rig.start_on(&rig.config(Mode::Local), clock);
    let core = &started.core;
    first_pipeline_ran(&rig, core);
    watch_sleeps(core, None);

    core.pause_ocr(PauseChoice::OneMinute).unwrap();
    // Nobody else wakes it: it slept without a time.
    watch_sleeps(core, Some(Duration::from_secs(30)));
    assert!(wait_until(
        || core.processes.pipeline().state() == ChildState::Stopped
    ));
    // A clock that is set back an hour: it still looks twice a minute.
    now.fetch_sub(60 * MIN, Ordering::SeqCst);
    core.ending.pause.wake();
    watch_sleeps(core, Some(Duration::from_secs(30)));
    now.fetch_add(60 * MIN, Ordering::SeqCst);
    assert!(core.config.current().ocr_pause.is_some());

    // The end came: the next saved change of the config makes it look.
    now.fetch_add(MIN, Ordering::SeqCst);
    core.config.set_start_view(StartView::Columns).unwrap();
    running_pid(core.processes.pipeline());
    watch_sleeps(core, None);
    assert_eq!(core.config.current().ocr_pause, None);
    // The child notes its call only after it runs.
    assert!(wait_until(|| rig.called("pipeline --data").len() == 2));
    // The start, the pause and its end.
    assert_eq!(pauses_told(started), 3);
    assert_eq!(rig.called("pipeline --data").len(), 2);
}

/// The waits are real time: without the call each of these would come much later.
#[test]
fn a_moved_clock_ends_the_waits_whose_time_came() {
    let rig = Rig::new();
    std::fs::write(rig.path("ends"), "").unwrap();
    let (now, clock) = hand_clock();
    let started = rig.start_on(&rig.config(Mode::Local), clock);
    let core = &started.core;
    running_pid(core.processes.server());
    let start = Instant::now();

    // The pipeline fails six times: its waits are 1, 2, 4, 8, 16 and 32 seconds, 63 in all.
    let mut last = 0;
    for _ in 0..6 {
        let mut until = 0;
        assert!(wait_until(|| match core.processes.pipeline().state() {
            ChildState::Backoff { until_ms, .. } if until_ms > last => {
                until = until_ms;
                true
            }
            _ => false,
        }));
        last = until;
        now.store(until, Ordering::SeqCst);
        core.clock_moved();
    }
    std::fs::remove_file(rig.path("ends")).unwrap();

    // A pause is looked at twice a minute.
    core.pause_ocr(PauseChoice::OneMinute).unwrap();
    watch_sleeps(core, Some(Duration::from_secs(30)));
    now.fetch_add(MIN, Ordering::SeqCst);
    core.clock_moved();
    watch_sleeps(core, None);
    assert_eq!(core.config.current().ocr_pause, None);

    // The poller sleeps for a minute.
    core.poller.only_wakes();
    assert!(wait_until(|| core.poller.asleep()));
    let polls = rig.called("pipeline status").len();
    now.fetch_add(MIN, Ordering::SeqCst);
    core.clock_moved();
    assert!(wait_until(|| rig.called("pipeline status").len() > polls));
    let took = start.elapsed();
    assert!(took < Duration::from_secs(25), "{took:?}");
}

/// Nothing wakes the watch here but the time.
#[test]
fn a_pause_ends_at_its_time_by_itself() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    let core = &started.core;
    watch_sleeps(core, None);
    let until = system_clock()() + 300;
    core.config
        .set_ocr_pause(Some(OcrPause {
            until_ms: Some(until),
        }))
        .unwrap();
    assert!(wait_until(|| core.config.current().ocr_pause.is_none()));
    assert!(system_clock()() >= until, "it ended too early");
    watch_sleeps(core, None);
    assert_eq!(pauses_told(started), 2);
}

/// The user resumes in the moment the pause ends by itself: it ends once.
#[test]
fn a_pause_that_is_resumed_at_its_end_ends_once() {
    let rig = Rig::new();
    let (now, clock) = hand_clock();
    let started = rig.start_on(&rig.config(Mode::Local), clock);
    let core = &started.core;
    let rounds = 8;
    for round in 1..=rounds {
        running_pid(core.processes.pipeline());
        assert!(wait_until(|| rig.called("pipeline --data").len() == round));
        core.pause_ocr(PauseChoice::OneMinute).unwrap();
        assert!(wait_until(
            || core.processes.pipeline().state() == ChildState::Stopped
        ));
        now.fetch_add(MIN, Ordering::SeqCst);
        std::thread::scope(|s| {
            s.spawn(|| core.ending.pause.wake());
            s.spawn(|| core.resume_ocr().unwrap());
        });
        watch_sleeps(core, None);
    }
    running_pid(core.processes.pipeline());
    assert!(wait_until(
        || rig.called("pipeline --data").len() == rounds + 1
    ));
    // The one of the start, then each pause and its end.
    assert_eq!(pauses_told(started), 1 + 2 * rounds);
    assert_eq!(rig.called("pipeline --data").len(), rounds + 1);
}

/// The same without a race: the watch was first.
#[test]
fn a_resume_after_the_end_tells_nothing_new() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    started.core.resume_ocr().unwrap();
    assert_eq!(pauses_told(started), 1);
}

/// While an import holds the server the end is saved and told; the import starts the children.
#[test]
fn a_pause_that_ends_during_an_import_starts_nothing_and_lets_the_watch_sleep() {
    let rig = Rig::new();
    let (now, clock) = hand_clock();
    let started = rig.start_on(&rig.config(Mode::Local), clock);
    let core = &started.core;
    first_pipeline_ran(&rig, core);
    core.pause_ocr(PauseChoice::OneMinute).unwrap();
    let mut held = None;
    assert!(wait_until(|| {
        held = core.jobs.server_use().hold_for_test();
        held.is_some()
    }));
    assert_eq!(core.processes.pipeline().state(), ChildState::Stopped);
    now.fetch_add(MIN, Ordering::SeqCst);
    core.ending.pause.wake();
    watch_sleeps(core, None);
    assert_eq!(core.config.current().ocr_pause, None);
    assert_eq!(core.processes.pipeline().state(), ChildState::Stopped);
    assert_eq!(rig.called("pipeline --data").len(), 1);
    // What the import does at its end.
    core.processes.start_with(|| core.config.current());
    drop(held);
    running_pid(core.processes.pipeline());
    assert!(wait_until(|| rig.called("pipeline --data").len() == 2));
    assert_eq!(pauses_told(started), 3);
    assert_eq!(rig.called("pipeline --data").len(), 2);
}

#[test]
fn an_end_that_cannot_be_saved_does_not_spin() {
    let rig = Rig::new();
    let (now, clock) = hand_clock();
    let started = rig.start_on(&rig.config(Mode::Local), clock);
    let core = &started.core;
    first_pipeline_ran(&rig, core);
    core.pause_ocr(PauseChoice::OneMinute).unwrap();
    assert!(wait_until(
        || core.processes.pipeline().state() == ChildState::Stopped
    ));
    // A file is where the folder was.
    std::fs::remove_dir_all(rig.config_dir()).unwrap();
    std::fs::write(rig.config_dir(), "").unwrap();
    now.fetch_add(MIN, Ordering::SeqCst);
    core.ending.pause.wake();
    // The pipeline starts all the same, once, and the next try is half a minute away.
    running_pid(core.processes.pipeline());
    watch_sleeps(core, Some(Duration::from_secs(30)));
    assert!(core.config.current().ocr_pause.is_some());
    core.ending.pause.wake();
    watch_sleeps(core, Some(Duration::from_secs(30)));

    std::fs::remove_file(rig.config_dir()).unwrap();
    core.ending.pause.wake();
    watch_sleeps(core, None);
    assert_eq!(core.config.current().ocr_pause, None);
    // The child notes its call only after it runs, and it runs only as long as the core.
    assert!(wait_until(|| rig.called("pipeline --data").len() == 2));
    // The start, the pause, its end, and that it is cleared now.
    assert_eq!(pauses_told(started), 4);
    assert_eq!(rig.called("pipeline --data").len(), 2);
}

/// Quit in the moment a pause ends: no child stays, and the end is told once at most.
#[test]
fn a_quit_at_the_end_of_a_pause_leaves_no_pipeline() {
    let rig = Rig::new();
    let (now, clock) = hand_clock();
    let started = rig.start_on(&rig.config(Mode::Local), clock);
    let core = &started.core;
    running_pid(core.processes.pipeline());
    core.pause_ocr(PauseChoice::OneMinute).unwrap();
    assert!(wait_until(
        || core.processes.pipeline().state() == ChildState::Stopped
    ));
    now.fetch_add(MIN, Ordering::SeqCst);
    std::thread::scope(|s| {
        s.spawn(|| core.ending.pause.wake());
        s.spawn(|| core.stop_for_good());
    });
    assert_eq!(core.processes.pipeline().state(), ChildState::Stopped);
    assert!(gone(rig.dir.path()), "{}", left_in(rig.dir.path()));
    // Both threads are over: the core has the only hold.
    assert!(wait_until(|| Arc::strong_count(&core.ending) == 1));
    let told = pauses_told(started);
    assert!((2..=3).contains(&told), "{told}");
}

#[test]
fn a_stop_ends_the_threads_that_sleep() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    let core = &started.core;
    watch_sleeps(core, None);
    assert!(wait_until(|| core.ending.outside.sleeps() == Some(None)));
    core.stop_for_good();
    assert!(
        wait_until(|| Arc::strong_count(&core.ending) == 1),
        "a thread still sleeps"
    );
}

/// The look outside gets something to do when a start finds another Notedown, not before.
#[test]
fn a_notedown_that_a_start_finds_wakes_the_look_outside() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::Local));
    let core = &started.core;
    running_pid(core.processes.server());
    let sleeps = || core.ending.outside.sleeps();
    assert!(wait_until(|| sleeps() == Some(None)), "{:?}", sleeps());
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);
    core.processes.start_with(|| core.config.current());
    // On a busy Mac only the second question gets its answer.
    assert!(wait_until(|| core.processes.is_outside()));
    assert!(
        wait_until(|| sleeps().flatten().is_some_and(|time| time <= REPROBE_EVERY)),
        "{:?}",
        sleeps()
    );
}

/// An import reads it from the real children.
#[test]
fn what_is_not_decided_yet_is_known_to_the_import() {
    let rig = processes::tests::Rig::new();
    let other = TestServer::slow(|question| (question > 1).then_some(Duration::ZERO));
    rig.ask_for(Duration::from_millis(100), HANG_GUARD);
    let (config, processes) = not_started(&rig);
    rig.listen_on(other.port);
    let started = Rig::new();
    let started = started.start(&started.config(Mode::NotSet));
    let host = AppHost {
        config,
        processes,
        poller: started.core.poller.clone(),
    };
    assert!(!host.undecided());
    host.start();
    assert!(host.undecided() && !host.outside());
    host.stop_all();
    assert!(!host.undecided());
    // Now it answers.
    host.start();
    assert!(wait_until(|| !host.undecided()));
    assert!(host.outside());
    host.stop_all();
}

#[test]
fn a_notedown_outside_the_app_is_still_noticed_when_it_ends() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::Local));
    let core = &started.core;
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);
    core.processes.start_with(|| core.config.current());
    // On a busy Mac only the second question gets its answer.
    assert!(wait_until(|| core.processes.is_outside()));

    // A look like the one of the core, which waits less.
    let ending = Ending::default();
    core.processes.on_state(ending.outside.waker());
    let probes = AtomicUsize::new(0);
    let count = || probes.load(Ordering::SeqCst);
    std::thread::scope(|s| {
        s.spawn(|| {
            look_outside(&ending, &core.processes, Duration::from_millis(20), || {
                probes.fetch_add(1, Ordering::SeqCst);
                core.processes.reprobe_with(|| core.config.current());
            });
        });
        let seen = wait_until(|| count() >= 3) && core.processes.is_outside();
        drop(other);
        let runs =
            wait_until(|| matches!(core.processes.server().state(), ChildState::Running { .. }));
        // Nothing is outside any more: no look follows.
        let sleeps = wait_until(|| ending.outside.sleeps() == Some(None));
        let before = count();
        std::thread::sleep(Duration::from_millis(200));
        let after = count();
        ending.end();
        assert!(seen, "it was not looked at");
        assert!(runs, "the end was not noticed");
        assert!(sleeps, "it still looks");
        assert_eq!(before, after);
    });
}

// The first start of the children runs on a thread of its own, so everything else can come first.

/// A Local setup whose children have not started yet.
fn not_started(rig: &processes::tests::Rig) -> (ConfigState, Arc<Processes>) {
    rig.listen_on(free_port());
    let dir = rig.dir.path().join("config");
    crate::config::save(&dir, &rig.config()).unwrap();
    (ConfigState::load(dir), Arc::new(rig.paused_processes()))
}

fn pids(p: &Processes) -> (u32, u32) {
    (running_pid(p.server()), running_pid(p.pipeline()))
}

#[test]
fn a_late_first_start_comes_after_a_start_and_starts_nothing_again() {
    let rig = processes::tests::Rig::new();
    let (config, p) = not_started(&rig);
    // A new place, a new login and so on.
    p.start_with(|| config.current());
    let before = pids(&p);
    first_start(&config, &p, &ServerUse::default());
    assert_eq!(pids(&p), before);
}

#[test]
fn a_late_first_start_does_not_undo_a_stop() {
    let rig = processes::tests::Rig::new();
    let (config, p) = not_started(&rig);
    p.stop_all();
    first_start(&config, &p, &ServerUse::default());
    let states = p.states();
    assert_eq!(states.server, ChildState::Stopped);
    assert_eq!(states.pipeline, ChildState::Stopped);
}

/// An import stops the children, works in the data folder and starts them again.
#[test]
fn a_late_first_start_leaves_an_import_alone() {
    let rig = processes::tests::Rig::new();
    let (config, p) = not_started(&rig);
    let server = ServerUse::default();
    let held = server.hold_for_test().unwrap();
    p.stop_all();
    let before = std::thread::scope(|s| {
        let first = s.spawn(|| first_start(&config, &p, &server));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(p.states().server, ChildState::Stopped);
        assert_eq!(p.states().pipeline, ChildState::Stopped);
        p.start_with(|| config.current());
        let before = pids(&p);
        drop(held);
        first.join().unwrap();
        before
    });
    assert_eq!(pids(&p), before);
}

/// An import that cannot begin lets the server go and never stopped or started anything.
#[test]
fn the_first_start_comes_after_an_import_that_did_not_begin() {
    let rig = processes::tests::Rig::new();
    let (config, p) = not_started(&rig);
    let server = ServerUse::default();
    let held = server.hold_for_test().unwrap();
    std::thread::scope(|s| {
        s.spawn(|| first_start(&config, &p, &server));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(p.states().server, ChildState::Stopped);
        drop(held);
        pids(&p);
    });
    // It let the server go, too.
    assert!(server.hold_for_test().is_some());
    p.stop_all();
}

/// No import begins while the children start.
#[test]
fn the_first_start_uses_the_server_until_it_is_through() {
    let rig = processes::tests::Rig::new();
    let (config, p) = not_started(&rig);
    let server = ServerUse::default();
    std::thread::scope(|s| {
        // In here, so that a failure ends the wait too.
        let (go, wait) = mpsc::channel::<()>();
        // A start in work, which the first start has to wait for.
        let (processes, read) = (&p, &config);
        s.spawn(move || {
            processes.start_with(|| {
                let _ = wait.recv();
                read.current()
            });
        });
        assert!(wait_until(|| p.starts()));
        let first = s.spawn(|| first_start(&config, &p, &server));
        assert!(wait_until(|| server.hold_for_test().is_none()));
        std::thread::sleep(Duration::from_millis(50));
        assert!(server.hold_for_test().is_none());
        go.send(()).unwrap();
        first.join().unwrap();
        assert!(server.hold_for_test().is_some());
    });
}

/// Quit waits for nobody: what comes after it starts nothing.
#[test]
fn a_late_first_start_after_quit_starts_nothing() {
    let rig = processes::tests::Rig::new();
    let (config, p) = not_started(&rig);
    p.quit();
    first_start(&config, &p, &ServerUse::default());
    assert_eq!(p.states().server, ChildState::Stopped);
}

/// The server says where the Supernote looks for it, and the network where it is.
#[test]
fn a_lost_address_is_told_once_somebody_asked_for_it() {
    use crate::device_address::AddressState;
    use crate::device_address::tests::{Fake, wifi};

    let rig = Rig::new();
    let now = crate::supervisor::system_clock()();
    let account = &format!(
        r#"{{"slug":"jordi","userId":7,"devices":[
        {{"serial":"SN1","bound":true,"lastSyncMs":{now},"host":"192.168.1.20"}}]}}"#
    );
    let server = Routed::start_with(
        vec![(
            "GET /rest/v1/account".to_owned(),
            Act::Answer(answer("200 OK", account)),
        )],
        |_| (),
    );
    rig.also(&format!(
        r#"if [ "$1" = serve ]; then
  while [ ! -e "$dir/go" ]; do "$dir/sleep" 0.1; done
  echo "notedown cloud server"
  echo "listening on: 0.0.0.0:{}"
fi"#,
        server.port
    ));
    let started = rig.start_asleep(&rig.config(Mode::Local), LOCAL_START);
    let core = &started.core;
    // Not before the start is over: its first poll would take the word of the server for its own
    // and ask the port of `server.toml`.
    std::fs::write(rig.path("go"), "").unwrap();
    assert!(wait_until(|| core
        .poller
        .supernote()
        .is_some_and(|one| one.host.is_some())));
    assert_eq!(core.address(), None, "nobody asked yet");

    let world = Fake::at(wifi("192.168.1.20"));
    core.look_at_address_with(world.clone());
    let address = |what: &str| {
        started.next(what, |event| match event {
            Event::Address(a) if !a.looking => Some(*a),
            _ => None,
        })
    };
    let first = address("address");
    assert_eq!(first.state, AddressState::MayChange);
    let url = format!("http://192.168.1.20:{}", server.port);
    assert_eq!(first.best(), Some(url));
    assert_eq!(core.address(), Some(first));

    // Another address after the sleep of the Mac.
    world.0.lock().unwrap().network = wifi("192.168.1.35");
    core.clock_moved();
    assert_eq!(
        address("lost address").moved().map(|m| (m.from, m.to)),
        Some(("192.168.1.20".to_owned(), "192.168.1.35".to_owned()))
    );

    // A page that opens asks again, on the same thread.
    let asked = || world.0.lock().unwrap().names_asked;
    assert!(wait_until(|| core.ending.address.sleeps() == Some(None)));
    let before = asked();
    core.look_at_address_with(world.clone());
    assert!(wait_until(|| asked() == before + 1));

    // A saved change of the config is looked at too.
    core.config
        .set_mode(
            Mode::Remote,
            None,
            Some(format!("http://127.0.0.1:{}", free_port())),
        )
        .unwrap();
    started.next("empty address", |event| match event {
        Event::Address(a) => a.ips.is_empty().then_some(()),
        _ => None,
    });
}

#[test]
fn a_stop_ends_the_look_after_the_address() {
    use crate::device_address::tests::{Fake, wifi};

    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    let core = &started.core;
    let world = Fake::at(wifi("192.168.1.20"));
    core.look_at_address_with(world.clone());
    assert!(wait_until(|| core.ending.address.sleeps() == Some(None)));
    // Before the setup too: the port is the one of `server.toml`.
    assert!(core.address().is_some());
    core.stop_for_good();
    assert!(
        wait_until(|| Arc::strong_count(&core.ending) == 1),
        "the thread still sleeps"
    );
}

/// Nothing but the start line of the server wakes the look here: its port is closed, so no
/// answer comes with it.
#[test]
fn a_server_that_comes_up_has_its_address_at_once() {
    use crate::device_address::tests::{Fake, wifi};

    let rig = Rig::new();
    let port = free_port();
    rig.also(&format!(
        r#"if [ "$1" = serve ]; then
  while [ ! -e "$dir/go" ]; do "$dir/sleep" 0.1; done
  echo "notedown cloud server"
  echo "listening on: 0.0.0.0:{port}"
fi"#
    ));
    let started = rig.start_asleep(&rig.config(Mode::Local), LOCAL_START);
    let core = &started.core;
    core.look_at_address_with(Fake::at(wifi("192.168.1.35")));
    // `server.toml` names loopback only.
    assert!(wait_until(|| core.address().is_some()));
    assert_eq!(core.address().unwrap().best(), None);
    std::fs::write(rig.path("go"), "").unwrap();
    let url = Some(format!("http://192.168.1.35:{port}"));
    started.next("address", |event| match event {
        Event::Address(a) => (a.best() == url).then_some(()),
        _ => None,
    });
    // While it does not run its file counts. The new state of the server is the only word of it.
    core.processes.server().stop();
    started.next("address without the server", |event| match event {
        Event::Address(a) => a.best().is_none().then_some(()),
        _ => None,
    });
}

#[test]
fn another_host_of_the_supernote_changes_the_address_that_is_told() {
    use crate::device_address::AddressState;
    use crate::device_address::tests::{Fake, wifi};

    let rig = Rig::new();
    let now = crate::supervisor::system_clock()();
    let answers = |host: &str| {
        let account = format!(
            r#"{{"slug":"jordi","userId":7,"devices":[
                {{"serial":"SN1","bound":true,"lastSyncMs":{now},"host":"{host}"}}]}}"#
        );
        (
            "GET /rest/v1/account".to_owned(),
            Act::Answer(answer("200 OK", &account)),
        )
    };
    // Each answers once; after them the server only fails.
    let routes = vec![answers("192.168.1.20"), answers("192.168.1.35")];
    let server = Routed::start_with(routes, |_| ());
    rig.also(&format!(
        r#"if [ "$1" = serve ]; then
  while [ ! -e "$dir/go" ]; do "$dir/sleep" 0.1; done
  echo "notedown cloud server"
  echo "listening on: 0.0.0.0:{}"
fi"#,
        server.port
    ));
    let started = rig.start_asleep(&rig.config(Mode::Local), LOCAL_START);
    let core = &started.core;
    core.look_at_address_with(Fake::at(wifi("192.168.1.35")));
    std::fs::write(rig.path("go"), "").unwrap();
    let state = |want: AddressState| {
        started.next("state of the address", |event| match event {
            Event::Address(a) => (a.used.is_some() && a.state == want).then_some(()),
            _ => None,
        });
    };
    state(AddressState::Lost);
    assert!(wait_until(|| core.poller.asleep()));
    // Somebody logged in again on the Supernote.
    core.poller.poll_now();
    state(AddressState::MayChange);
    let host = || core.poller.supernote().and_then(|one| one.host);
    assert_eq!(host().as_deref(), Some("192.168.1.35"));
    // A server that fails says nothing about the Supernote.
    assert!(wait_until(|| core.poller.asleep()));
    let polls = server.received().len();
    core.poller.poll_now();
    let mut more = 0;
    assert!(wait_until(|| {
        more += server.received().len();
        more > 0 && core.poller.asleep()
    }));
    assert_eq!(polls, 2);
    assert_eq!(host().as_deref(), Some("192.168.1.35"));
    // It is the one of the account that was asked.
    let other = core.config.try_update(|c| {
        c.account = Some("kirsten".into());
        Ok::<(), ()>(())
    });
    assert!(other.is_ok());
    assert_eq!(host(), None);
}

/// The proof wakes the look only while it can change something.
#[test]
fn a_newer_sync_wakes_the_look_only_while_the_address_counts_as_moved() {
    use crate::device_address::Found;
    use crate::device_address::tests::{Fake, wifi};

    let rig = Rig::new();
    let start = crate::supervisor::system_clock()();
    let synced = |at: u64| {
        let account = format!(
            r#"{{"slug":"jordi","userId":7,"devices":[
                {{"serial":"SN1","bound":true,"lastSyncMs":{at},"host":"192.168.1.2"}}]}}"#
        );
        (
            "GET /rest/v1/account".to_owned(),
            Act::Answer(answer("200 OK", &account)),
        )
    };
    let routes = vec![synced(start - 5), synced(start + 5), synced(start + 8)];
    let server = Routed::start_with(routes, |_| ());
    rig.also(&format!(
        r#"if [ "$1" = serve ]; then
  while [ ! -e "$dir/go" ]; do "$dir/sleep" 0.1; done
  echo "notedown cloud server"
  echo "listening on: 0.0.0.0:{}"
fi"#,
        server.port
    ));
    let started = rig.start_asleep(&rig.config(Mode::Local), LOCAL_START);
    let core = &started.core;
    let world = Fake::at(wifi("192.168.1.35"));
    world.0.lock().unwrap().now_ms = Some(start);
    core.look_at_address_with(world.clone());
    std::fs::write(rig.path("go"), "").unwrap();
    let becomes = |want: Found| {
        started.next("where the host leads", |event| match event {
            Event::Address(a) => a.used.is_some_and(|used| used.found == want).then_some(()),
            _ => None,
        });
    };
    let rests = || {
        assert!(wait_until(|| core.poller.asleep()));
        assert!(wait_until(|| core.ending.address.sleeps() == Some(None)));
    };
    becomes(Found::Gone);
    rests();
    world.0.lock().unwrap().now_ms = Some(start + 10);
    core.poller.poll_now();
    becomes(Found::Works);
    rests();
    let looks = || world.0.lock().unwrap().looks;
    let before = looks();
    core.poller.poll_now();
    let seen = || core.poller.supernote().and_then(|one| one.seen_ms);
    assert!(wait_until(|| seen() == Some(start + 8)));
    rests();
    assert_eq!(looks(), before);
}
