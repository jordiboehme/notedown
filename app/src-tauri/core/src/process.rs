//! The two children the app runs, `notedown serve` and `notedown pipeline`: what each is, the
//! arguments each gets from the config, and how a child is spawned and signalled.

use std::io::{self, Write as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::config::{self, AppConfig, Mode};
use crate::login;
use crate::pause;

/// What the user hears of an answer of the sidecar that this app does not know.
pub const UNKNOWN_ANSWER: &str = "The answer of the notedown program is not known.";

/// An answer of the sidecar as `T`. The message of serde is dropped: it can quote the answer.
pub(crate) fn read_answer<T: DeserializeOwned>(answer: &Value) -> Result<T, String> {
    T::deserialize(answer).map_err(|_| UNKNOWN_ANSWER.to_owned())
}

/// Which child a supervisor runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildKind {
    /// `notedown serve`, Local mode only.
    Server,
    /// `notedown pipeline`, both modes.
    Pipeline,
}

impl ChildKind {
    /// The name in the pid file, the status and the `Outside` state.
    pub fn name(self) -> &'static str {
        match self {
            ChildKind::Server => "server",
            ChildKind::Pipeline => "pipeline",
        }
    }

    /// The `notedown` subcommand.
    pub fn subcommand(self) -> &'static str {
        match self {
            ChildKind::Server => "serve",
            ChildKind::Pipeline => "pipeline",
        }
    }

    /// How long a stop waits after SIGTERM before SIGKILL. The pipeline ends between two pages,
    /// and one page of OCR can take a while.
    pub fn grace(self) -> Duration {
        match self {
            ChildKind::Server => Duration::from_secs(5),
            ChildKind::Pipeline => Duration::from_secs(15),
        }
    }
}

/// The arguments of a child: `<subcommand> --data <dir> --exit-with-parent <pid>`.
pub fn child_args(kind: ChildKind, data_dir: &Path, parent: u32) -> Vec<String> {
    vec![
        kind.subcommand().to_string(),
        "--data".to_string(),
        data_dir.display().to_string(),
        "--exit-with-parent".to_string(),
        parent.to_string(),
    ]
}

/// The pipeline's arguments: [`child_args`], `--model-idle <n>m` (the model idle time of the
/// OCR page; a value it does not offer, from a hand-edited config, gives 5), and with a
/// logged-in account `--markdown-dir <slug>=<dir>`, its Markdown folder
/// ([`AppConfig::markdown_dir`]). Both flags win over the pipeline's own config.
fn pipeline_args(config: &AppConfig, parent: u32) -> Vec<String> {
    let mut args = child_args(ChildKind::Pipeline, &config.data_dir, parent);
    args.push("--model-idle".to_string());
    let minutes = if config::MODEL_IDLE_MINUTES.contains(&config.model_idle_minutes) {
        config.model_idle_minutes
    } else {
        AppConfig::default().model_idle_minutes
    };
    args.push(format!("{minutes}m"));
    if let (Some(slug), Some(dir)) = (config.account_slug(), config.markdown_dir()) {
        args.push("--markdown-dir".to_string());
        args.push(format!("{slug}={}", dir.display()));
    }
    args
}

/// What a supervisor is to do with the config as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    /// The child does not run in this mode.
    Off,
    /// Remote mode without `pipeline.toml`: the pipeline is not set up yet.
    NotConnected,
    /// Start the child with these arguments.
    Start(Vec<String>),
    /// An OCR pause holds: the pipeline does not run, and a running one is killed at once
    /// ([`crate::pause`]).
    Paused,
}

/// The launch of both children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub server: Launch,
    pub pipeline: Launch,
}

/// Local mode runs both children; Remote mode runs the pipeline only, and only when
/// `<data>/pipeline.toml` exists; no mode runs nothing. `parent` is the app's pid. In both
/// modes the pipeline is a child of its own (never `serve --pipeline`), so it alone gets the
/// Markdown folder. While an OCR pause holds at `now_ms`, a pipeline that would start is
/// [`Launch::Paused`]; the server runs on.
pub fn plan(config: &AppConfig, parent: u32, now_ms: u64) -> Plan {
    let mut plan = plan_unpaused(config, parent);
    if matches!(plan.pipeline, Launch::Start(_)) && pause::active(config.ocr_pause.as_ref(), now_ms)
    {
        plan.pipeline = Launch::Paused;
    }
    plan
}

fn plan_unpaused(config: &AppConfig, parent: u32) -> Plan {
    let data = &config.data_dir;
    match config.mode {
        Mode::NotSet => Plan {
            server: Launch::Off,
            pipeline: Launch::Off,
        },
        Mode::Local => Plan {
            server: Launch::Start(child_args(ChildKind::Server, data, parent)),
            pipeline: Launch::Start(pipeline_args(config, parent)),
        },
        Mode::Remote => Plan {
            server: Launch::Off,
            pipeline: if config::existing_setup(data).pipeline {
                Launch::Start(pipeline_args(config, parent))
            } else {
                Launch::NotConnected
            },
        },
    }
}

/// Builds the command of a child from its arguments. The supervisor adds the process group and
/// the pipes, so a spawn function only picks the program.
pub type SpawnFn = Arc<dyn Fn(&[String]) -> Command + Send + Sync>;

/// The sidecar next to the app's executable, where Tauri puts `externalBin`.
pub fn sidecar_path() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| io::Error::other("the app's executable has no folder"))?;
    Ok(dir.join("notedown"))
}

/// A spawn function that runs `program` with the child's arguments.
pub fn spawn_program(program: PathBuf) -> SpawnFn {
    Arc::new(move |args: &[String]| {
        let mut cmd = Command::new(&program);
        cmd.args(args);
        cmd
    })
}

/// Runs a short `notedown` call to its end and returns what it printed. A call that takes
/// longer than `timeout` gets SIGKILL and is an error. The call runs in a process group of its
/// own, and the SIGKILL goes to the whole group: a process it started that still holds its
/// output cannot keep the wait open.
pub fn run_bounded(spawn: &SpawnFn, args: &[String], timeout: Duration) -> Result<Output, String> {
    run_feeding(spawn, args, None, timeout)
}

/// Runs a `notedown` call that reads a password with `--password-stdin`: the password and a
/// `\n` go to its stdin, which is then closed, so the password is never in its arguments. The
/// same bound as [`run_bounded`]. A child that ends before it reads (it refused the call, for
/// example "account already exists") breaks the pipe; that write error is not the answer, the
/// child's own output is. A password that is not one line is refused before the spawn.
pub fn run_with_password(
    spawn: &SpawnFn,
    args: &[String],
    password: &login::Password,
    timeout: Duration,
) -> Result<Output, String> {
    let line = password.one_line()?;
    let mut input = Zeroizing::new(String::with_capacity(line.len() + 1));
    input.push_str(line);
    input.push('\n');
    run_feeding(spawn, args, Some(input), timeout)
}

/// [`run_bounded`] with `input` on the child's stdin. The input is never in its arguments and
/// in no error.
pub fn run_with_input(
    spawn: &SpawnFn,
    args: &[String],
    input: String,
    timeout: Duration,
) -> Result<Output, String> {
    run_feeding(spawn, args, Some(input.into()), timeout)
}

/// [`run_bounded`] with `input` written to the child's stdin (else stdin is empty). The write
/// runs on the waiting thread, so a child that does not read cannot hold the bound up: its
/// SIGKILL closes the pipe and ends the write. The input is overwritten after that.
fn run_feeding(
    spawn: &SpawnFn,
    args: &[String],
    input: Option<Zeroizing<String>>,
    timeout: Duration,
) -> Result<Output, String> {
    let mut command: Command = spawn(args);
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = command
        .spawn()
        .map_err(|e| format!("the notedown program could not start: {e}"))?;
    let pid = child.id();
    let stdin = child.stdin.take();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            // A child that ended before it read breaks the pipe: its own output tells why.
            let _ = stdin.write_all(input.as_bytes());
            // Dropped here: the child reads the end of its input.
        }
        let _ = tx.send(child.wait_with_output());
    });
    match rx.recv_timeout(timeout) {
        Ok(output) => {
            output.map_err(|e| format!("the answer of the notedown program could not be read: {e}"))
        }
        Err(_) => {
            // The waiter has not reaped the child yet, so the group (its pid) is still this
            // call's.
            let _ = signal_group(pid, libc::SIGKILL);
            let _ = rx.recv();
            Err("it did not answer in time".to_owned())
        }
    }
}

/// What a failed `notedown` call says: its last `error: ` line without that prefix (not the
/// warnings before it), else all of its stderr lines, else how it ended.
pub fn error_text(stderr: &[u8], status: ExitStatus) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let text = match lines.iter().rev().find_map(|l| l.strip_prefix("error: ")) {
        Some(error) => error.to_owned(),
        None => lines.join(" "),
    };
    if !text.is_empty() {
        return text;
    }
    match status.code() {
        Some(code) => format!("it ended with exit code {code}"),
        None => "it ended by a signal".to_owned(),
    }
}

/// Sends `signal` to every process in the group `pgid`. A group that is gone is no error.
pub fn signal_group(pgid: u32, signal: i32) -> io::Result<()> {
    let pgid = i32::try_from(pgid).map_err(|_| io::Error::other("pgid out of range"))?;
    // SAFETY: killpg has no memory effects; it only sends a signal.
    if unsafe { libc::killpg(pgid, signal) } == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(e)
    }
}

/// The longest a group kill waits for its group to be empty. A process stuck in the kernel (a hung
/// network or iCloud folder) can hold quit or a pause this long, so the app waits 10 s; the tests
/// wait 120 s, so a loaded machine never fails them. The tests of the app crate get this crate
/// with the feature `testing` and wait 120 s too.
#[cfg(not(any(test, feature = "testing")))]
pub const KILL_GUARD: Duration = Duration::from_secs(10);
#[cfg(any(test, feature = "testing"))]
pub const KILL_GUARD: Duration = Duration::from_secs(120);

/// Kills the group `pgid` until no process of it is left, at most `limit`. True when it is
/// empty. The one implementation for every group the app kills.
///
/// A process that a member forks while the SIGKILL is on its way can miss it (macOS) and live
/// on in the group: so each look that still finds a process kills the group again. It looks
/// before each signal, so an empty group gets none: a group with a member keeps its number,
/// which therefore still names this group. A member that ended but is not reaped yet counts
/// (macOS answers EPERM for it): call it once the leader is reaped, or while its reaper runs.
pub fn kill_group_until_empty(pgid: u32, limit: Duration) -> bool {
    let until = std::time::Instant::now() + limit;
    while group_alive(pgid) {
        if std::time::Instant::now() >= until {
            return false;
        }
        let _ = signal_group(pgid, libc::SIGKILL);
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// Whether any process of the group `pgid` is still there.
pub fn group_alive(pgid: u32) -> bool {
    let Ok(pgid) = i32::try_from(pgid) else {
        return false;
    };
    // SAFETY: signal 0 only checks that the group exists and may be signalled.
    if unsafe { libc::killpg(pgid, 0) } == 0 {
        return true;
    }
    // EPERM: the group exists, but is not ours to signal.
    io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(mode: Mode, data_dir: &Path) -> AppConfig {
        AppConfig {
            mode,
            data_dir: data_dir.to_path_buf(),
            ..AppConfig::default()
        }
    }

    fn args(sub: &str, data: &Path, parent: u32) -> Vec<String> {
        let mut args = vec![
            sub.to_string(),
            "--data".to_string(),
            data.display().to_string(),
            "--exit-with-parent".to_string(),
            parent.to_string(),
        ];
        // The pipeline always gets the model idle time, 5 minutes by default.
        if sub == "pipeline" {
            args.extend(["--model-idle".to_string(), "5m".to_string()]);
        }
        args
    }

    #[test]
    fn the_pipeline_gets_the_model_idle_time() {
        let dir = tempfile::tempdir().unwrap();
        // A value the OCR page does not offer (a hand-edited config.json) gives 5 minutes.
        for (minutes, want) in [(1, 1), (5, 5), (15, 15), (60, 60), (0, 5), (7, 5)] {
            let config = AppConfig {
                model_idle_minutes: minutes,
                ..config(Mode::Local, dir.path())
            };
            let plan = plan(&config, 3, 0);
            let Launch::Start(pipeline) = plan.pipeline else {
                panic!("no pipeline");
            };
            let at = pipeline.iter().position(|a| a == "--model-idle").unwrap();
            assert_eq!(pipeline[at + 1], format!("{want}m"), "{minutes}");
            let Launch::Start(server) = plan.server else {
                panic!("no server");
            };
            assert!(!server.iter().any(|a| a == "--model-idle"));
        }
    }

    #[test]
    fn local_mode_plans_serve_and_the_pipeline() {
        let dir = tempfile::tempdir().unwrap();
        let plan = plan(&config(Mode::Local, dir.path()), 4242, 0);
        assert_eq!(plan.server, Launch::Start(args("serve", dir.path(), 4242)));
        assert_eq!(
            plan.pipeline,
            Launch::Start(args("pipeline", dir.path(), 4242))
        );
    }

    #[test]
    fn remote_mode_runs_the_pipeline_only_with_pipeline_toml() {
        let dir = tempfile::tempdir().unwrap();
        let without = plan(&config(Mode::Remote, dir.path()), 7, 0);
        assert_eq!(without.server, Launch::Off);
        assert_eq!(without.pipeline, Launch::NotConnected);

        std::fs::write(dir.path().join("pipeline.toml"), "").unwrap();
        let with = plan(&config(Mode::Remote, dir.path()), 7, 0);
        assert_eq!(with.server, Launch::Off);
        assert_eq!(
            with.pipeline,
            Launch::Start(args("pipeline", dir.path(), 7))
        );
    }

    #[test]
    fn the_pipeline_gets_the_markdown_dir() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pipeline.toml"), "").unwrap();
        let flag = |dir: &str| vec!["--markdown-dir".to_string(), format!("jordi={dir}")];
        let with_flag = |mode: Mode, dirs: &[(&str, &str)], want: &str| {
            let config = AppConfig {
                account: Some("jordi".into()),
                markdown_dirs: dirs
                    .iter()
                    .map(|(s, d)| ((*s).to_owned(), PathBuf::from(d)))
                    .collect(),
                ..config(mode, dir.path())
            };
            let plan = plan(&config, 9, 0);
            let mut pipeline = args("pipeline", dir.path(), 9);
            pipeline.extend(flag(want));
            assert_eq!(plan.pipeline, Launch::Start(pipeline), "{mode:?}");
            // The server never gets it.
            if let Launch::Start(server) = plan.server {
                assert!(!server.iter().any(|a| a == "--markdown-dir"));
            }
        };
        let default = config::default_markdown_dir().display().to_string();
        // Both modes run the pipeline as a child of its own.
        for mode in [Mode::Local, Mode::Remote] {
            with_flag(mode, &[], &default);
            with_flag(mode, &[("other", "/x")], &default);
            with_flag(mode, &[("jordi", "/notes/md")], "/notes/md");
        }
        // Without an account the pipeline gets no folder.
        let plan = plan(&config(Mode::Local, dir.path()), 9, 0);
        assert_eq!(
            plan.pipeline,
            Launch::Start(args("pipeline", dir.path(), 9))
        );
    }

    #[test]
    fn plan_pauses_the_pipeline_only() {
        let dir = tempfile::tempdir().unwrap();
        let now = 1_763_300_000_000;
        let paused = |mode, until_ms| AppConfig {
            ocr_pause: Some(crate::pause::OcrPause { until_ms }),
            ..config(mode, dir.path())
        };
        // Local: the server runs on.
        let local = plan(&paused(Mode::Local, None), 4242, now);
        assert_eq!(local.server, Launch::Start(args("serve", dir.path(), 4242)));
        assert_eq!(local.pipeline, Launch::Paused);
        // A pause whose time came is over.
        let over = plan(&paused(Mode::Local, Some(now)), 4242, now);
        assert_eq!(
            over.pipeline,
            Launch::Start(args("pipeline", dir.path(), 4242))
        );
        let ahead = plan(&paused(Mode::Local, Some(now + 1)), 4242, now);
        assert_eq!(ahead.pipeline, Launch::Paused);
        // Remote: a pipeline that is not connected stays so; a connected one pauses.
        let remote = plan(&paused(Mode::Remote, None), 7, now);
        assert_eq!(remote.server, Launch::Off);
        assert_eq!(remote.pipeline, Launch::NotConnected);
        std::fs::write(dir.path().join("pipeline.toml"), "").unwrap();
        let remote = plan(&paused(Mode::Remote, None), 7, now);
        assert_eq!(remote.server, Launch::Off);
        assert_eq!(remote.pipeline, Launch::Paused);
        // No mode runs nothing, paused or not.
        let none = plan(&paused(Mode::NotSet, None), 7, now);
        assert_eq!(none.pipeline, Launch::Off);
    }

    #[test]
    fn no_mode_runs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let plan = plan(&config(Mode::NotSet, dir.path()), 7, 0);
        assert_eq!(plan.server, Launch::Off);
        assert_eq!(plan.pipeline, Launch::Off);
    }

    #[test]
    fn the_graces_are_the_decided_ones() {
        assert_eq!(ChildKind::Server.grace(), Duration::from_secs(5));
        assert_eq!(ChildKind::Pipeline.grace(), Duration::from_secs(15));
        assert_eq!(ChildKind::Server.name(), "server");
        assert_eq!(ChildKind::Pipeline.name(), "pipeline");
    }
}
