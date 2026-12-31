//! The children are small shell scripts in a temp folder, the other Notedown server is a test
//! listener on loopback, and a child of an "earlier run" is a `/bin/sleep` that belongs to
//! launchd. The real `notedown` never runs here.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::*;
use crate::config::Mode;
use crate::pause::OcrPause;
use crate::pidfile::tests::Orphan;
use crate::probe::test_server::{TestServer, free_port, notedown_401};
use crate::supervisor::system_clock;

const GRACE: Duration = Duration::from_millis(200);
const WAIT: Duration = crate::test_procs::HANG_GUARD;
/// A limit that a server which does not answer reaches soon.
const SHORT: Duration = Duration::from_millis(100);
/// The start of the injected clock of [`Rig::paused_processes`].
pub(crate) const NOW: u64 = 1_763_300_000_000;
const MIN: u64 = 60_000;

/// The server's fake: the start lines of `serve`, then it waits.
const SERVE: &str = "echo 'notedown cloud server'
echo 'listening on: 0.0.0.0:19072'
echo 'device URL: http://192.168.1.20:19072'
echo 'REST API: http://192.168.1.20:19072/rest/v1 (connect a pipeline with notedown connect http://192.168.1.20:19072)'
echo \"data folder: $3\"
exec /bin/sleep 311";

/// The pipeline's fake.
const PIPELINE: &str = "exec /bin/sleep 312";

pub(crate) struct Rig {
    pub(crate) dir: tempfile::TempDir,
    spawned: Arc<AtomicUsize>,
    pipeline_spawned: Arc<AtomicUsize>,
    now: Arc<AtomicU64>,
    ask: Mutex<AskLimits>,
}

impl Rig {
    pub(crate) fn new() -> Self {
        let rig = Self {
            dir: tempfile::tempdir().unwrap(),
            spawned: Arc::new(AtomicUsize::new(0)),
            pipeline_spawned: Arc::new(AtomicUsize::new(0)),
            now: Arc::new(AtomicU64::new(NOW)),
            ask: Mutex::new(AskLimits {
                first: WAIT,
                again: WAIT,
            }),
        };
        std::fs::create_dir_all(rig.data()).unwrap();
        std::fs::write(rig.dir.path().join("serve.sh"), SERVE).unwrap();
        std::fs::write(rig.dir.path().join("pipeline.sh"), PIPELINE).unwrap();
        rig
    }

    /// The pipeline's fake says what it got, then holds `<data>/pipeline/.writer.lock` as the
    /// real pipeline does (exclusive, for its whole run) and waits `secs`.
    fn hold_the_writer_lock(&self, secs: u32) {
        std::fs::write(
            self.dir.path().join("pipeline.sh"),
            format!(
                "echo \"got: $*\"\nmkdir -p \"$3/pipeline\"\n\
                 exec /usr/bin/perl -e 'use Fcntl qw(:flock); open(my $f, \">>\", $ARGV[0]) \
                 or die $!; flock($f, LOCK_EX) or die $!; sleep {secs}' \"$3/pipeline/.writer.lock\""
            ),
        )
        .unwrap();
    }

    /// The pipeline's fake writes `<data>/ready` once its TERM trap is set, and adds a line
    /// to `<data>/term` when a SIGTERM reaches it.
    pub(crate) fn trap_term(&self) {
        std::fs::write(
            self.dir.path().join("pipeline.sh"),
            "trap 'echo term >> \"$3/term\"; exit 0' TERM\n\
             echo ready > \"$3/ready\"\n\
             /bin/sleep 314 &\n\
             wait\n",
        )
        .unwrap();
    }

    /// Whether a SIGTERM reached a pipeline.
    pub(crate) fn got_term(&self) -> bool {
        self.data().join("term").exists()
    }

    /// Waits until a pipeline of [`trap_term`](Self::trap_term) set its trap, and clears the
    /// mark for the next one.
    pub(crate) fn wait_ready(&self) {
        let ready = self.data().join("ready");
        assert!(wait_until(|| ready.exists()), "the pipeline is not ready");
        std::fs::remove_file(ready).unwrap();
    }

    /// How many pipelines were spawned.
    pub(crate) fn pipeline_spawns(&self) -> usize {
        self.pipeline_spawned.load(Ordering::SeqCst)
    }

    /// The limits of the children that are made after it. Without it they are so long that no busy
    /// Mac gets there.
    pub(crate) fn ask_for(&self, first: Duration, again: Duration) {
        *lock(&self.ask) = AskLimits { first, again };
    }

    pub(crate) fn set_now(&self, ms: u64) {
        self.now.store(ms, Ordering::SeqCst);
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn run_dir(&self) -> PathBuf {
        self.dir.path().join("run")
    }

    /// Points `server.toml` at `port` on loopback.
    pub(crate) fn listen_on(&self, port: u16) {
        std::fs::write(
            self.data().join("server.toml"),
            format!("listen = [\"127.0.0.1:{port}\"]\n"),
        )
        .unwrap();
    }

    pub(crate) fn config(&self) -> AppConfig {
        AppConfig {
            mode: Mode::Local,
            data_dir: self.data(),
            ..AppConfig::default()
        }
    }

    /// Runs `serve.sh` or `pipeline.sh` after the subcommand, and counts the spawns.
    fn processes(&self, sidecar: &Path) -> Processes {
        self.processes_with(sidecar, system_clock())
    }

    /// [`processes`](Self::processes) on the rig's own clock, which only
    /// [`set_now`](Self::set_now) moves; it starts at [`NOW`].
    pub(crate) fn paused_processes(&self) -> Processes {
        let now = self.now.clone();
        self.processes_with(
            Path::new("/bin/sleep"),
            Arc::new(move || now.load(Ordering::SeqCst)),
        )
    }

    fn processes_with(&self, sidecar: &Path, clock: Clock) -> Processes {
        let dir = self.dir.path().to_path_buf();
        let spawned = self.spawned.clone();
        let pipeline_spawned = self.pipeline_spawned.clone();
        let spawn: SpawnFn = Arc::new(move |args: &[String]| {
            spawned.fetch_add(1, Ordering::SeqCst);
            let script = if args[0] == "serve" {
                "serve.sh"
            } else {
                pipeline_spawned.fetch_add(1, Ordering::SeqCst);
                "pipeline.sh"
            };
            let mut cmd = Command::new("/bin/sh");
            cmd.arg(dir.join(script)).args(args);
            cmd
        });
        Processes::new(Options {
            spawn,
            clock,
            sidecar: sidecar.to_path_buf(),
            run_dir: self.run_dir(),
            parent: std::process::id(),
            server_grace: GRACE,
            pipeline_grace: GRACE,
            ask: *lock(&self.ask),
        })
    }
}

pub(crate) fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + WAIT;
    while Instant::now() < until {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    done()
}

pub(crate) fn wait_for(sup: &ProcessSupervisor, want: impl Fn(&ChildState) -> bool) -> ChildState {
    let mut last = sup.state();
    assert!(
        wait_until(|| {
            last = sup.state();
            want(&last)
        }),
        "{} stayed {last:?}",
        sup.kind().name()
    );
    last
}

pub(crate) fn running_pid(sup: &ProcessSupervisor) -> u32 {
    match wait_for(sup, |s| matches!(s, ChildState::Running { .. })) {
        ChildState::Running { pid, .. } => pid,
        _ => unreachable!(),
    }
}

fn is_outside(state: &ChildState) -> bool {
    matches!(state, ChildState::Outside { .. })
}

fn outside(what: &str) -> ChildState {
    ChildState::Outside {
        what: what.to_string(),
    }
}

pub(crate) fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

/// A `/bin/sleep` of an "earlier run": no child of the test, leading its own group.
fn orphan_sleep() -> Orphan {
    crate::pidfile::tests::orphan_sleep(313)
}

#[test]
fn our_own_orphan_is_stopped_and_restarted() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let o = orphan_sleep();
    let path = pidfile::path(&rig.run_dir(), ChildKind::Server);
    pidfile::write(&path, &o.pid_file()).unwrap();

    // The sidecar is /bin/sleep, so the orphan is ours.
    let p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    let gone = wait_until(|| !alive(o.pid));
    o.kill();
    assert!(gone, "the orphan still runs");

    let pid = running_pid(p.server());
    assert_ne!(pid, o.pid);
    running_pid(p.pipeline());
    let pf = pidfile::read(&path).expect("no pid file for the new server");
    assert_eq!(pf.pid, pid);
    assert_eq!(pf.pgid, pid);
    assert_eq!(pf.exe, PathBuf::from("/bin/sleep"));
    // What the supervisor writes is ours by the same check a later start makes (pid and
    // group, start time, program): the fake pipeline execs /bin/sleep.
    let pipeline_file = pidfile::path(&rig.run_dir(), ChildKind::Pipeline);
    assert!(
        wait_until(|| pidfile::read(&pipeline_file)
            .is_some_and(|pf| pidfile::ours(&pf, Path::new("/bin/sleep")))),
        "the pipeline's own pid file is not ours: {:?}",
        pidfile::read(&pipeline_file)
    );

    p.stop_all();
    assert!(
        pidfile::read(&path).is_none(),
        "the pid file outlived the stop"
    );
}

#[test]
fn a_foreign_process_stays_outside() {
    let rig = Rig::new();
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);

    let p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    assert_eq!(p.server().state(), outside("server"));
    running_pid(p.pipeline());
    assert_eq!(rig.spawned.load(Ordering::SeqCst), 1, "only the pipeline");

    // Still there: a probe again changes nothing.
    p.reprobe(&rig.config());
    assert_eq!(p.server().state(), outside("server"));
    assert_eq!(rig.spawned.load(Ordering::SeqCst), 1);
}

#[test]
fn a_pid_file_of_a_stranger_does_not_make_it_ours() {
    let rig = Rig::new();
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);
    let o = orphan_sleep();
    let path = pidfile::path(&rig.run_dir(), ChildKind::Server);
    pidfile::write(&path, &o.pid_file()).unwrap();

    // The sidecar is another program: the sleep is not ours and is left alone.
    let p = rig.processes(Path::new("/bin/cat"));
    p.start_all(&rig.config());
    let still = alive(o.pid);
    o.kill();
    assert!(still, "a process that is not ours was stopped");
    assert!(pidfile::read(&path).is_none(), "the stale pid file stayed");
    assert_eq!(p.server().state(), outside("server"));
}

#[test]
fn outside_clears_when_the_port_frees() {
    let rig = Rig::new();
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);

    let p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    assert_eq!(p.server().state(), outside("server"));

    drop(other);
    p.reprobe(&rig.config());
    running_pid(p.server());
}

#[test]
fn an_outside_pipeline_waits_for_the_writer_lock() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let lock = rig.data().join("pipeline").join(".writer.lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let writer = std::fs::File::create(&lock).unwrap();
    writer.try_lock().unwrap();

    let p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    assert_eq!(p.pipeline().state(), outside("pipeline"));
    running_pid(p.server());

    p.reprobe(&rig.config());
    assert_eq!(p.pipeline().state(), outside("pipeline"));

    writer.unlock().unwrap();
    p.reprobe(&rig.config());
    running_pid(p.pipeline());
}

/// Both children fail at their first start, on a clock that stands still: neither starts again by
/// itself. After it both scripts would run.
fn both_failed(rig: &Rig) -> Processes {
    rig.listen_on(free_port());
    for script in ["serve.sh", "pipeline.sh"] {
        std::fs::write(rig.dir.path().join(script), "echo boom >&2\nexit 3").unwrap();
    }
    let p = rig.paused_processes();
    p.start_all(&rig.config());
    for sup in [p.server(), p.pipeline()] {
        wait_for(sup, |s| matches!(s, ChildState::Backoff { .. }));
    }
    std::fs::write(rig.dir.path().join("serve.sh"), SERVE).unwrap();
    std::fs::write(rig.dir.path().join("pipeline.sh"), PIPELINE).unwrap();
    p
}

#[test]
fn only_the_child_that_is_tried_again_starts() {
    for kind in [ChildKind::Server, ChildKind::Pipeline] {
        let rig = Rig::new();
        let p = both_failed(&rig);
        let (tried, other) = match kind {
            ChildKind::Server => (p.server(), p.pipeline()),
            ChildKind::Pipeline => (p.pipeline(), p.server()),
        };
        let waits = other.state();
        p.try_again_with(kind, || rig.config());
        let pid = running_pid(tried);
        assert_eq!(other.state(), waits);
        assert_eq!(rig.spawned.load(Ordering::SeqCst), 3);
        // A child that runs is left alone.
        p.try_again_with(kind, || rig.config());
        assert_eq!(running_pid(tried), pid);
        // So is one that was stopped.
        p.stop_all();
        p.try_again_with(kind, || rig.config());
        assert_eq!(tried.state(), ChildState::Stopped);
        assert_eq!(rig.spawned.load(Ordering::SeqCst), 3);
    }
}

#[test]
fn a_try_looks_for_another_notedown_first() {
    let rig = Rig::new();
    let p = both_failed(&rig);
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);
    p.try_again_with(ChildKind::Server, || rig.config());
    assert_eq!(p.server().state(), outside("server"));
    drop(other);
    // It gave up its own start. The other one is gone now.
    p.try_again_with(ChildKind::Server, || rig.config());
    running_pid(p.server());
    p.quit();
    p.try_again_with(ChildKind::Server, || rig.config());
    assert_eq!(p.server().state(), ChildState::Stopped);
}

/// A pipeline that is tried again has its new arguments: the next relaunch finds no change.
#[test]
fn a_pipeline_that_is_tried_again_is_not_relaunched_for_the_same_config() {
    let rig = Rig::new();
    let p = both_failed(&rig);
    let config = AppConfig {
        model_idle_minutes: 15,
        ..rig.config()
    };
    p.try_again_with(ChildKind::Pipeline, || {
        // Its wait is over: it cannot start by itself before the look for another Notedown.
        assert_eq!(p.pipeline().state(), ChildState::Stopped);
        config.clone()
    });
    let pid = running_pid(p.pipeline());
    p.relaunch_pipeline_with(|| config.clone());
    assert_eq!(running_pid(p.pipeline()), pid);
}

#[test]
fn a_stop_is_not_undone_by_a_probe() {
    let rig = Rig::new();
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);
    let p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    assert_eq!(p.server().state(), outside("server"));
    p.stop_all();
    drop(other);
    p.reprobe(&rig.config());
    assert_eq!(p.server().state(), ChildState::Stopped);
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
}

#[test]
fn nothing_starts_after_quit() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    let server = running_pid(p.server());
    let pipeline = running_pid(p.pipeline());
    p.quit();
    assert_eq!(p.server().state(), ChildState::Stopped);
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
    assert!(!alive(server) && !alive(pipeline));
    p.start_all(&rig.config());
    assert_eq!(p.server().state(), ChildState::Stopped);
    assert_eq!(rig.spawned.load(Ordering::SeqCst), 2);
}

#[test]
fn the_serve_info_follows_the_server() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    running_pid(p.server());
    let data = rig.data();
    assert!(
        wait_until(|| p.serve_info().data_dir.as_deref() == Some(data.as_path())),
        "no serve info: {:?}",
        p.serve_info()
    );
    let info = p.serve_info();
    assert_eq!(info.listen, vec!["0.0.0.0:19072".parse().unwrap()]);
    assert_eq!(info.device_urls, vec!["http://192.168.1.20:19072"]);
    assert_eq!(
        serve_info::local_rest_base(&info, "127.0.0.1:1".parse().unwrap()),
        "http://127.0.0.1:19072/rest/v1"
    );
    p.stop_all();
    assert_eq!(p.serve_info(), ServeInfo::default());
}

#[test]
fn a_new_serve_address_is_told() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let p = rig.processes(Path::new("/bin/sleep"));
    let told = Arc::new(AtomicUsize::new(0));
    let count = told.clone();
    p.on_serve_info(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    p.start_all(&rig.config());
    running_pid(p.server());
    let data = rig.data();
    assert!(wait_until(
        || p.serve_info().data_dir.as_deref() == Some(data.as_path())
    ));
    // The address, the device URL, the REST line and the folder each change it; the header
    // of a fresh start changes nothing.
    assert!(wait_until(|| told.load(Ordering::SeqCst) >= 4));
    assert_eq!(told.load(Ordering::SeqCst), 4);
    // A short, bounded look that no more come.
    let until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < until {
        assert_eq!(told.load(Ordering::SeqCst), 4);
        std::thread::sleep(Duration::from_millis(20));
    }
    p.stop_all();
}

#[test]
fn each_start_of_the_server_tells_once_that_it_listens() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let p = rig.processes(Path::new("/bin/sleep"));
    let told = Arc::new(AtomicUsize::new(0));
    let count = told.clone();
    p.on_listening(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    for start in 1..=3 {
        p.start_all(&rig.config());
        running_pid(p.server());
        assert!(wait_until(|| told.load(Ordering::SeqCst) == start));
        // Its last line: every line of this start is through.
        let data = rig.data();
        assert!(wait_until(
            || p.serve_info().data_dir.as_deref() == Some(data.as_path())
        ));
        assert_eq!(told.load(Ordering::SeqCst), start);
    }
    p.stop_all();
}

/// The listeners run without a lock: one may add another. The ones of the start line come before
/// the ones of what it changed, each in the order they were added.
#[test]
fn a_listener_may_add_a_listener() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let p = Arc::new(rig.processes(Path::new("/bin/sleep")));
    let told: Arc<Mutex<Vec<&str>>> = Arc::default();
    let tell = |what: &'static str| {
        let told = told.clone();
        move || lock(&told).push(what)
    };
    let (weak, late) = (Arc::downgrade(&p), tell("late"));
    let listens = tell("listens");
    p.on_listening(move || {
        listens();
        let p = weak.upgrade().unwrap();
        p.on_listening(|| {});
        p.on_serve_info(late.clone());
    });
    p.on_listening(tell("listens too"));
    let (weak, changed) = (Arc::downgrade(&p), tell("changed"));
    p.on_serve_info(move || {
        changed();
        weak.upgrade().unwrap().on_serve_info(|| {});
    });
    p.start_all(&rig.config());
    let data = rig.data();
    assert!(
        wait_until(
            || p.serve_info().data_dir.as_deref() == Some(data.as_path())
                && lock(&told).len() >= 10
        ),
        "a listener hangs: {:?}",
        lock(&told)
    );
    // The address, the device URL, the REST line and the folder.
    let mut want = vec!["listens", "listens too"];
    want.extend(["changed", "late"].repeat(4));
    assert_eq!(*lock(&told), want);
    p.stop_all();
}

/// The states of the server from now on.
fn server_states(p: &Processes) -> Arc<Mutex<Vec<ChildState>>> {
    let all: Arc<Mutex<Vec<ChildState>>> = Arc::default();
    let seen = all.clone();
    p.server()
        .on_change(move |state| lock(&seen).push(state.clone()));
    all
}

/// Else an import that begins in the middle of a look would not see the other one.
#[test]
fn what_is_still_outside_is_outside_during_the_look_too() {
    let rig = Rig::new();
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);
    let p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    assert!(matches!(p.server().state(), ChildState::Outside { .. }));
    let states = server_states(&p);
    for _ in 0..3 {
        p.reprobe(&rig.config());
    }
    assert_eq!(*lock(&states), []);
    p.stop_all();
}

/// A busy Mac: the other server is there, only too slow for the look.
#[test]
fn a_notedown_that_answers_too_late_is_still_outside() {
    let rig = Rig::new();
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);
    // Only the looks are too short: the first start still gets its answer.
    let mut p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    p.ask.first = SHORT;
    let states = server_states(&p);
    other.fall_silent();
    p.reprobe(&rig.config());
    p.try_again_with(ChildKind::Server, || rig.config());
    // Not even stopped for a moment: an import that begins then would not see it.
    assert_eq!(*lock(&states), []);
    // Its end is noticed all the same.
    drop(other);
    p.reprobe(&rig.config());
    running_pid(p.server());
    p.stop_all();
}

/// Another program can have taken the port of the Notedown that was there: it does not count as one
/// for good.
#[test]
fn what_stays_silent_is_outside_for_three_looks_in_a_row() {
    let rig = Rig::new();
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);
    let mut p = rig.processes(Path::new("/bin/sleep"));
    // Its pipeline is there too, and what a look finds of it does not count for the server.
    let folder = rig.data().join("pipeline");
    std::fs::create_dir_all(&folder).unwrap();
    let writer = std::fs::File::create(folder.join(".writer.lock")).unwrap();
    writer.try_lock().unwrap();
    p.start_all(&rig.config());
    assert!(is_outside(&p.pipeline().state()));
    let states = server_states(&p);
    let look = |p: &mut Processes, first, count| {
        (p.ask.first, p.ask.again) = (first, SHORT);
        (0..count).for_each(|_| p.timed_look_with(|| rig.config()));
    };
    other.fall_silent();
    look(&mut p, SHORT, 3);
    // An answer in between begins the count again.
    other.speak_again();
    look(&mut p, WAIT, 1);
    other.fall_silent();
    look(&mut p, SHORT, 3);
    // Somebody opens the panel or presses Try Again, which can be often in a few seconds.
    for _ in 0..2 {
        p.reprobe(&rig.config());
        p.try_again_with(ChildKind::Server, || rig.config());
    }
    assert_eq!(*lock(&states), []);
    look(&mut p, SHORT, 1);
    running_pid(p.server());
    assert!(!p.is_undecided());
    p.stop_all();
}

/// The own server could not take its port, and a later try found it: it has its three looks again.
#[test]
fn a_notedown_that_is_found_again_has_its_looks_again() {
    let rig = Rig::new();
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);
    std::fs::write(rig.dir.path().join("serve.sh"), "exit 3").unwrap();
    let mut p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    (p.ask.first, p.ask.again) = (SHORT, SHORT);
    other.fall_silent();
    for _ in 0..4 {
        assert!(is_outside(&p.server().state()));
        p.timed_look_with(|| rig.config());
    }
    assert!(!is_outside(&p.server().state()));
    // The later tries ask until one gets its answer in time.
    other.speak_again();
    assert_eq!(wait_for(p.server(), is_outside), outside("server"));
    other.fall_silent();
    let states = server_states(&p);
    for _ in 0..3 {
        p.timed_look_with(|| rig.config());
    }
    assert_eq!(*lock(&states), []);
    p.stop_all();
}

/// Nobody said yet that it is a Notedown: the own server then says that the port is taken.
#[test]
fn a_program_that_never_answered_is_not_outside() {
    let rig = Rig::new();
    let other = TestServer::slow(|_| None);
    rig.listen_on(other.port);
    rig.ask_for(SHORT, SHORT);
    let p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    running_pid(p.server());
    assert_eq!(other.questions(), 2);
    assert!(!p.is_undecided());
    p.stop_all();
}

/// Too late for the first question, in time for the second one.
const LATE: Duration = Duration::from_millis(400);

#[test]
fn a_notedown_that_answers_the_first_question_too_late_is_found() {
    type Wait = fn(usize) -> Option<Duration>;
    let waits: [Wait; 2] = [
        |_| Some(LATE),
        // It has forgotten the first one.
        |question| (question > 0).then_some(Duration::ZERO),
    ];
    for wait in waits {
        let rig = Rig::new();
        let other = TestServer::slow(wait);
        rig.listen_on(other.port);
        rig.ask_for(SHORT, WAIT);
        let p = rig.processes(Path::new("/bin/sleep"));
        let states = server_states(&p);
        p.start_all(&rig.config());
        // The other child does not wait for it.
        running_pid(p.pipeline());
        assert_eq!(wait_for(p.server(), is_outside), outside("server"));
        assert!(wait_until(|| !p.is_undecided()));
        assert_eq!(*lock(&states), [ChildState::Starting, outside("server")]);
        p.stop_all();
    }
}

/// Its answer comes after all limits, as after 20 s in the app. The own server cannot take the port
/// then, and one of its next tries finds the other one.
#[test]
fn a_notedown_that_wakes_up_later_is_found_by_a_later_try() {
    let rig = Rig::new();
    let other = TestServer::slow(|question| (question > 2).then_some(Duration::ZERO));
    rig.listen_on(other.port);
    let taken = "echo 'the port is taken' >&2\nexit 3";
    std::fs::write(rig.dir.path().join("serve.sh"), taken).unwrap();
    rig.ask_for(SHORT, SHORT);
    let p = rig.processes(Path::new("/bin/sleep"));
    let undecided = Arc::new(Mutex::new(Vec::new()));
    let states = server_states(&p);
    p.start_all(&rig.config());
    assert!(wait_until(|| {
        let asks = p.is_undecided();
        lock(&undecided).push((asks, other.questions(), p.server().state()));
        is_outside(&p.server().state())
    }));
    let failed = |state: &ChildState| matches!(state, ChildState::Backoff { last_error, .. } if last_error == "the port is taken");
    assert!(lock(&states).iter().any(failed), "{:?}", lock(&states));
    // Also while a later try asks: the third question gets no answer. The error can still be read.
    let asks_again = |(asks, questions, state): &(bool, usize, ChildState)| {
        *asks && *questions == 3 && failed(state)
    };
    assert!(lock(&undecided).iter().any(asks_again));
    assert!(wait_until(|| !p.is_undecided()));
    p.stop_all();
}

/// It came after the first look: each later try looks again.
#[test]
fn a_notedown_that_starts_later_is_found_by_a_later_try() {
    let rig = Rig::new();
    let port = free_port();
    rig.listen_on(port);
    std::fs::write(rig.dir.path().join("serve.sh"), "echo boom >&2\nexit 3").unwrap();
    let p = rig.processes(Path::new("/bin/sleep"));
    p.start_all(&rig.config());
    wait_for(p.server(), |state| {
        matches!(state, ChildState::Backoff { .. })
    });
    let _other = TestServer::start_on(&format!("127.0.0.1:{port}"), Some(notedown_401()));
    assert_eq!(wait_for(p.server(), is_outside), outside("server"));
    p.stop_all();
}

/// Who asks for both reads "undecided" first: there is no moment with neither of them.
#[test]
fn a_found_notedown_is_outside_before_the_question_ends() {
    let rig = Rig::new();
    let other = TestServer::slow(|_| Some(LATE));
    rig.listen_on(other.port);
    rig.ask_for(SHORT, WAIT);
    let p = Arc::new(rig.processes(Path::new("/bin/sleep")));
    let (weak, asked) = (Arc::downgrade(&p), Arc::new(Mutex::new(Vec::new())));
    let saw = asked.clone();
    p.server().on_change(move |state| {
        if let Some(p) = weak.upgrade().filter(|_| is_outside(state)) {
            lock(&saw).push(p.is_undecided());
        }
    });
    p.start_all(&rig.config());
    assert!(wait_until(|| !p.is_undecided()));
    assert_eq!(*lock(&asked), [true]);
    p.stop_all();
}

/// The usual start: nothing is asked again and nothing waits, neither the first time nor later.
#[test]
fn a_free_port_costs_no_wait() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let p = Arc::new(rig.processes(Path::new("/bin/sleep")));
    let (weak, waited) = (Arc::downgrade(&p), Arc::new(AtomicBool::new(false)));
    let saw = waited.clone();
    p.server().on_change(move |state| {
        let asks = weak.upgrade().is_some_and(|p| p.is_undecided());
        if *state == ChildState::Starting && asks {
            saw.store(true, Ordering::SeqCst);
        }
    });
    let start = Instant::now();
    p.start_all(&rig.config());
    running_pid(p.server());
    assert!(!waited.load(Ordering::SeqCst), "it was asked again");
    // With a wait it would be the limit of the rig.
    assert!(start.elapsed() < WAIT / 4, "{:?}", start.elapsed());
    p.stop_all();

    std::fs::write(rig.dir.path().join("serve.sh"), "echo boom >&2\nexit 3").unwrap();
    p.start_all(&rig.config());
    wait_for(p.server(), |state| {
        matches!(state, ChildState::Backoff { .. })
    });
    let states = server_states(&p);
    let start = Instant::now();
    std::fs::write(rig.dir.path().join("serve.sh"), SERVE).unwrap();
    running_pid(p.server());
    assert!(start.elapsed() < WAIT / 4, "{:?}", start.elapsed());
    assert!(!p.is_undecided());
    // The next try may have come before the new program, so only the last two count.
    let states = lock(&states).clone();
    let last = states.last_chunk().unwrap();
    assert!(
        matches!(last, [ChildState::Starting, ChildState::Running { .. }]),
        "{states:?}"
    );
    p.stop_all();
}

/// Each of them ends the question, in the start as well as in the thread of the child.
#[test]
fn quit_stop_and_another_server_do_not_wait_for_an_answer() {
    type End = fn(&Processes, &AppConfig);
    let ends: [End; 3] = [
        |p, _| p.stop_all(),
        |p, _| p.quit(),
        |p, config| p.start_all(config),
    ];
    for first in [SHORT, WAIT] {
        for (at, end) in ends.iter().enumerate() {
            let rig = Rig::new();
            let other = TestServer::slow(|_| None);
            rig.listen_on(other.port);
            rig.ask_for(first, WAIT);
            let p = rig.processes(Path::new("/bin/sleep"));
            let questions = if first == SHORT { 2 } else { 1 };
            std::thread::scope(|s| {
                s.spawn(|| p.start_all(&rig.config()));
                assert!(wait_until(|| other.questions() == questions));
                if questions == 2 {
                    assert!(p.is_undecided());
                    assert_eq!(p.server().state(), ChildState::Starting);
                }
                // Another server has a port of its own.
                rig.listen_on(free_port());
                let start = Instant::now();
                end(&p, &rig.config());
                assert!(start.elapsed() < WAIT / 4, "{first:?} {at}");
            });
            if at == 2 {
                running_pid(p.server());
            } else {
                assert_eq!(p.server().state(), ChildState::Stopped);
            }
            assert!(!p.is_undecided());
            assert_eq!(other.questions(), questions);
            p.stop_all();
        }
    }
}

#[test]
fn nothing_is_probed_while_nothing_is_outside() {
    let mut look = OutsideLook::new(REPROBE_EVERY);
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);
    let mut probes = 0;
    for second in 0..=60 {
        // Woken each second, as by a child that starts again and again.
        let next = look.next(false, at(second));
        assert_eq!(next, None, "it waits for a state");
        probes += usize::from(next.is_some_and(|wait| wait.is_zero()));
    }
    assert_eq!(probes, 0);
    // Something is outside from the first minute on: 30 s later comes the first look, and new
    // states of the other child neither move it nor make more.
    let due: Vec<u64> = (60..=150)
        .filter(|second| look.next(true, at(*second)) == Some(Duration::ZERO))
        .collect();
    assert_eq!(due, [90, 121]);
    // It is gone, and later another one is there.
    assert_eq!(look.next(false, at(151)), None);
    assert_eq!(look.next(true, at(152)), Some(REPROBE_EVERY));
}

/// No lock is held: the callback may stop the children itself.
#[test]
fn a_new_state_is_told_without_a_lock() {
    let rig = Rig::new();
    let other = TestServer::start(Some(notedown_401()));
    rig.listen_on(other.port);
    let p = Arc::new(rig.processes(Path::new("/bin/sleep")));
    let (weak, seen) = (Arc::downgrade(&p), Arc::new(AtomicBool::new(false)));
    let saw = seen.clone();
    p.on_state(move || {
        if let Some(p) = weak.upgrade()
            && p.is_outside()
        {
            saw.store(true, Ordering::SeqCst);
            p.stop_all();
        }
    });
    assert!(!p.is_outside());
    // On a thread of its own: a callback that holds a lock up would hang the start too.
    let (starts, config) = (p.clone(), rig.config());
    std::thread::spawn(move || starts.start_all(&config));
    assert!(
        wait_until(|| seen.load(Ordering::SeqCst)
            && p.server().state() == ChildState::Stopped
            && p.pipeline().state() == ChildState::Stopped),
        "{:?}",
        p.states()
    );
    assert!(!p.is_outside());
}

#[test]
fn remote_mode_reclaims_and_runs_no_server() {
    let rig = Rig::new();
    let o = orphan_sleep();
    pidfile::write(
        &pidfile::path(&rig.run_dir(), ChildKind::Server),
        &o.pid_file(),
    )
    .unwrap();
    let p = rig.processes(Path::new("/bin/sleep"));
    let config = AppConfig {
        mode: Mode::Remote,
        ..rig.config()
    };
    p.start_all(&config);
    let gone = wait_until(|| !alive(o.pid));
    o.kill();
    assert!(gone, "the orphan server of an earlier Local run still runs");
    assert_eq!(p.server().state(), ChildState::Stopped);
    assert_eq!(p.pipeline().state(), ChildState::NotConnected);
}

#[test]
fn a_start_on_this_mac_makes_the_data_folder_first() {
    let rig = Rig::new();
    // The pipeline fails without its folder, as the real one does.
    std::fs::write(
        rig.dir.path().join("pipeline.sh"),
        "[ -d \"$3\" ] || { echo 'error: no data folder' >&2; exit 1; }\nexec /bin/sleep 312",
    )
    .unwrap();
    let p = rig.processes(Path::new("/bin/sleep"));
    let fresh = rig.dir.path().join("fresh").join("data");
    let config = AppConfig {
        data_dir: fresh.clone(),
        ..rig.config()
    };
    p.start_all(&config);
    assert!(fresh.is_dir(), "the data folder was not made");
    // The pipeline found its folder at its first start. (The server probes the default port
    // here, so it may be Outside on a Mac that runs Notedown; it is not looked at.)
    let pid = running_pid(p.pipeline());
    // A pipeline without its folder is Running for a moment, then in Backoff.
    std::thread::sleep(Duration::from_millis(300));
    let state = p.pipeline().state();
    p.stop_all();
    assert!(
        matches!(state, ChildState::Running { pid: now, .. } if now == pid),
        "{state:?}"
    );
}

#[test]
fn a_start_reads_the_config_inside_its_lock() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let p = rig.processes(Path::new("/bin/sleep"));
    // The config is read only after the start holds the lock, so an older snapshot cannot
    // win against a newer start or a stop.
    let mut held = None;
    p.start_with(|| {
        held = Some(p.ops.try_lock().is_err());
        rig.config()
    });
    assert_eq!(held, Some(true), "the config was read outside the lock");
    running_pid(p.server());
    let mut held = None;
    p.reprobe_with(|| {
        held = Some(p.ops.try_lock().is_err());
        rig.config()
    });
    assert_eq!(
        held,
        Some(true),
        "the probe read the config outside the lock"
    );
    p.stop_all();
}

#[test]
fn changing_the_markdown_folder_restarts_the_pipeline() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    rig.hold_the_writer_lock(326);
    let p = rig.processes(Path::new("/bin/sleep"));
    let with = |dir: &str| AppConfig {
        account: Some("jordi".into()),
        markdown_dirs: [("jordi".to_owned(), PathBuf::from(dir))].into(),
        ..rig.config()
    };
    let said = |dir: &str| {
        let want = format!("--markdown-dir jordi={dir}");
        let p = &p;
        wait_until(move || p.pipeline().log().iter().any(|l| l.contains(&want)))
    };
    p.start_all(&with("/a"));
    let server = running_pid(p.server());
    let first = running_pid(p.pipeline());
    assert!(said("/a"), "{:?}", p.pipeline().log());
    // The app's own pipeline holds the writer lock, as the real one does for its whole run.
    assert!(wait_until(|| probe::pipeline_lock(&rig.data())));

    // The same arguments start nothing again.
    p.relaunch_pipeline_with(|| with("/a"));
    assert_eq!(running_pid(p.pipeline()), first);

    // Another folder: the pipeline starts again with it; the server runs on.
    p.relaunch_pipeline_with(|| with("/b"));
    assert!(said("/b"), "{:?}", p.pipeline().log());
    let second = running_pid(p.pipeline());
    assert_ne!(second, first);
    assert!(!alive(first), "the old pipeline still runs");
    assert_eq!(running_pid(p.server()), server);

    // After Stop, a new folder starts nothing.
    p.stop_all();
    p.relaunch_pipeline_with(|| with("/c"));
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
    assert_eq!(p.server().state(), ChildState::Stopped);
}

#[test]
fn a_quit_during_the_stop_of_the_old_pipeline_starts_none() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    rig.hold_the_writer_lock(328);
    let p = rig.processes(Path::new("/bin/sleep"));
    let with = |dir: &str| AppConfig {
        account: Some("jordi".into()),
        markdown_dirs: [("jordi".to_owned(), PathBuf::from(dir))].into(),
        ..rig.config()
    };
    p.start_all(&with("/a"));
    let first = running_pid(p.pipeline());
    // Quit sets its flag at once and then waits for the relaunch to end: here it comes after
    // the relaunch read the config, while the old pipeline stops.
    p.relaunch_pipeline_with(|| {
        p.quitting.store(true, Ordering::SeqCst);
        with("/b")
    });
    assert!(!alive(first), "the old pipeline still runs");
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
    p.quit();
}

#[test]
fn a_log_in_and_a_log_out_restart_the_pipeline() {
    use crate::login::LoginGate;
    use crate::pause_control::relaunch_pipeline;
    use crate::place::log_out_of;
    use crate::state::ConfigState;
    use crate::token::MemoryStore;
    let rig = Rig::new();
    rig.listen_on(free_port());
    rig.hold_the_writer_lock(327);
    let config_dir = rig.dir.path().join("config");
    crate::config::save(&config_dir, &rig.config()).unwrap();
    let state = ConfigState::load(config_dir);
    let p = Arc::new(rig.processes(Path::new("/bin/sleep")));
    let got = |p: &Processes| -> Vec<String> {
        p.pipeline()
            .log()
            .into_iter()
            .filter(|l| l.starts_with("got: "))
            .collect()
    };
    p.start_with(|| state.current());
    let first = running_pid(p.pipeline());
    assert!(wait_until(|| got(&p).len() == 1));
    assert!(!got(&p)[0].contains("--markdown-dir"), "{:?}", got(&p));
    assert!(wait_until(|| probe::pipeline_lock(&rig.data())));

    // A log in saves the account (login::log_in), then the command relaunches the pipeline.
    state
        .try_update(|c| {
            c.account = Some("jordi".into());
            Ok::<(), ()>(())
        })
        .ok()
        .unwrap();
    relaunch_pipeline(
        &state,
        &p,
        crate::import_job::ServerUse::default().try_use().unwrap(),
    );
    let want = format!(
        "--markdown-dir jordi={}",
        crate::config::default_markdown_dir().display()
    );
    assert!(
        wait_until(|| got(&p).len() == 2 && got(&p)[1].contains(&want)),
        "{:?}",
        p.pipeline().log()
    );
    let second = running_pid(p.pipeline());
    assert_ne!(second, first);
    assert!(wait_until(|| probe::pipeline_lock(&rig.data())));

    // A log out forgets the account: the pipeline runs again without the folder.
    log_out_of(
        &LoginGate::default(),
        &MemoryStore::new(),
        &state,
        &crate::library::idle(),
        // No token is kept, so nothing is revoked.
        &crate::serve_info::ServeInfo::default(),
    )
    .unwrap();
    relaunch_pipeline(
        &state,
        &p,
        crate::import_job::ServerUse::default().try_use().unwrap(),
    );
    assert!(
        wait_until(|| got(&p).len() == 3),
        "{:?}",
        p.pipeline().log()
    );
    assert!(!got(&p)[2].contains("--markdown-dir"), "{:?}", got(&p));
    assert_ne!(running_pid(p.pipeline()), second);
    p.stop_all();
}

/// A pause until resumed, or until `until_ms`.
pub(crate) fn pause(until_ms: Option<u64>) -> Option<OcrPause> {
    Some(OcrPause { until_ms })
}

#[test]
fn a_paused_pipeline_does_not_start_on_start_with() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let p = rig.paused_processes();
    for until in [None, Some(NOW + MIN)] {
        p.start_with(|| AppConfig {
            ocr_pause: pause(until),
            ..rig.config()
        });
        running_pid(p.server());
        assert_eq!(p.pipeline().state(), ChildState::Stopped, "{until:?}");
    }
    // The reprobe finds nothing to start either.
    p.reprobe_with(|| AppConfig {
        ocr_pause: pause(None),
        ..rig.config()
    });
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
    assert_eq!(rig.pipeline_spawns(), 0);
    p.stop_all();
}

#[test]
fn a_pause_kills_the_pipeline_at_once_and_a_resume_starts_it_once() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    rig.trap_term();
    let p = rig.paused_processes();
    p.start_with(|| rig.config());
    let server = running_pid(p.server());
    let first = running_pid(p.pipeline());
    rig.wait_ready();

    p.relaunch_pipeline_with(|| AppConfig {
        ocr_pause: pause(None),
        ..rig.config()
    });
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
    assert!(!alive(first), "the pipeline still runs");
    assert!(
        !rig.got_term(),
        "the pipeline got a SIGTERM: its page would end first"
    );
    assert_eq!(running_pid(p.server()), server);

    p.relaunch_pipeline_with(|| rig.config());
    let second = running_pid(p.pipeline());
    assert_ne!(second, first);
    // Once: the same config again starts nothing.
    p.relaunch_pipeline_with(|| rig.config());
    assert_eq!(running_pid(p.pipeline()), second);
    assert_eq!(rig.pipeline_spawns(), 2);
    assert_eq!(running_pid(p.server()), server);
    p.stop_all();
}

#[test]
fn a_markdown_folder_change_during_a_pause_keeps_it_paused() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    rig.hold_the_writer_lock(329);
    let p = rig.paused_processes();
    let with = |dir: &str| AppConfig {
        account: Some("jordi".into()),
        markdown_dirs: [("jordi".to_owned(), PathBuf::from(dir))].into(),
        ocr_pause: pause(Some(NOW + 5 * MIN)),
        ..rig.config()
    };
    p.start_with(|| with("/a"));
    running_pid(p.server());
    p.relaunch_pipeline_with(|| with("/b"));
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
    assert_eq!(rig.pipeline_spawns(), 0);
    // The resume starts it with the new folder.
    p.relaunch_pipeline_with(|| AppConfig {
        ocr_pause: None,
        ..with("/b")
    });
    running_pid(p.pipeline());
    let want = "--markdown-dir jordi=/b";
    assert!(
        wait_until(|| p.pipeline().log().iter().any(|l| l.contains(want))),
        "{:?}",
        p.pipeline().log()
    );
    assert_eq!(rig.pipeline_spawns(), 1);
    p.stop_all();
}

#[test]
fn a_login_during_a_pause_keeps_it_paused() {
    use crate::state::ConfigState;
    let rig = Rig::new();
    rig.listen_on(free_port());
    let config_dir = rig.dir.path().join("config");
    crate::config::save(
        &config_dir,
        &AppConfig {
            ocr_pause: pause(None),
            ..rig.config()
        },
    )
    .unwrap();
    let state = ConfigState::load(config_dir);
    let p = rig.paused_processes();
    p.start_with(|| state.current());
    running_pid(p.server());
    // A log in saves the account, then relaunches the pipeline with its Markdown folder.
    state
        .try_update(|c| {
            c.account = Some("jordi".into());
            Ok::<(), ()>(())
        })
        .ok()
        .unwrap();
    p.relaunch_pipeline_with(|| state.current());
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
    // And a log out.
    state.forget_login().unwrap();
    p.relaunch_pipeline_with(|| state.current());
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
    assert_eq!(rig.pipeline_spawns(), 0);
    p.stop_all();
}

#[test]
fn an_expired_pause_starts_the_pipeline_after_a_restart() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    // The pause ended while the app was closed.
    let config = AppConfig {
        ocr_pause: pause(Some(NOW - MIN)),
        ..rig.config()
    };
    let p = rig.paused_processes();
    p.start_with(|| config.clone());
    running_pid(p.pipeline());
    assert_eq!(rig.pipeline_spawns(), 1);
    p.stop_all();

    // A pause that is still on at the start ends at its time: the clock decides.
    let p = rig.paused_processes();
    let config = AppConfig {
        ocr_pause: pause(Some(NOW + MIN)),
        ..rig.config()
    };
    p.start_with(|| config.clone());
    running_pid(p.server());
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
    rig.set_now(NOW + MIN);
    p.start_with(|| config.clone());
    running_pid(p.pipeline());
    assert_eq!(rig.pipeline_spawns(), 2);
    p.stop_all();
}

#[test]
fn a_pause_does_not_hide_another_notedowns_pipeline() {
    let rig = Rig::new();
    rig.listen_on(free_port());
    let lock = rig.data().join("pipeline").join(".writer.lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let writer = std::fs::File::create(&lock).unwrap();
    writer.try_lock().unwrap();
    let paused = || AppConfig {
        ocr_pause: pause(None),
        ..rig.config()
    };

    let p = rig.paused_processes();
    p.start_with(|| rig.config());
    assert_eq!(p.pipeline().state(), outside("pipeline"));
    // A pause cannot stop it: it stays outside, also at a start and a reprobe.
    p.relaunch_pipeline_with(paused);
    assert_eq!(p.pipeline().state(), outside("pipeline"));
    p.start_with(paused);
    assert_eq!(p.pipeline().state(), outside("pipeline"));
    p.reprobe_with(paused);
    assert_eq!(p.pipeline().state(), outside("pipeline"));

    // Once it is gone, the pause holds and nothing starts.
    writer.unlock().unwrap();
    p.reprobe_with(paused);
    assert_eq!(p.pipeline().state(), ChildState::Stopped);
    assert_eq!(rig.pipeline_spawns(), 0);
    p.stop_all();
}
