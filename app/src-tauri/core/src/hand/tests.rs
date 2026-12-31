use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::sync::mpsc;
use std::time::Instant;

use super::*;
use crate::config::Mode;
use crate::process::spawn_program;
use crate::setup::BAD_SLUG;
use crate::test_procs::{HANG_GUARD, gone, left_in, tagged_sleep};

/// The stop grace in tests.
const TEST_GRACE: Duration = Duration::from_millis(200);
/// It must never be in an argument.
const SECRET: &str = "purple walrus";
/// A long job that says its progress and then runs until it is stopped.
const RUNS: &str = r#"echo '{"progress":0.25}'
exec "$S" 306"#;

/// A fake `notedown`, its config and the events. Every call is a line of `calls`.
struct Fake {
    dir: tempfile::TempDir,
    config: Arc<Mutex<AppConfig>>,
    events: Arc<Mutex<Vec<HandEvent>>>,
    jobs: HandJobs,
}

/// `pull`, `look` and `learn` run `job`. `status` names its account as `of` and has `look: 1`
/// once the file `looked` is there. A command with input keeps it in `stdin`. `hold <name>`
/// waits for the file `release` when the file `<name>` is there, and makes `held` before. A held
/// answer adds `answered` to the calls. `fail-once` and `fail-twice` each fail one `status`.
/// With `refuse` a command with input fails, with `panic` every command panics in the app.
fn fake(job: &str) -> Fake {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().display();
    let s = tagged_sleep(dir.path());
    let s = s.display();
    let script = format!(
        r#"#!/bin/sh
D="{d}"
S="{s}"
wait_for() {{
  i=0
  while [ ! -f "$D/$1" ] && [ "$i" -lt 12000 ]; do sleep 0.01; i=$((i + 1)); done
}}
hold() {{
  if mv "$D/$1" "$D/held" 2>/dev/null; then wait_for release; fi
}}
echo "$*" >> "$D/calls"
case "$2" in
status)
  LOOK=null
  if [ -f "$D/looked" ]; then LOOK=1; fi
  hold hold-status
  for f in fail-once fail-twice; do
    if mv "$D/$f" "$D/failed" 2>/dev/null; then echo "error: No state." >&2; exit 1; fi
  done
  echo "{{\"base\":true,\"look\":$LOOK,\"of\":\"$6\"}}"
  ;;
answer)
  cat > "$D/stdin"
  if [ -f "$D/refuse" ]; then echo "error: Not saved." >&2; exit 1; fi
  if [ -f "$D/hold-answer" ]; then hold hold-answer; echo "hand answered" >> "$D/calls"; fi
  echo '{{"ok":true}}'
  ;;
write)
  cat > "$D/stdin"
  if [ -f "$D/refuse" ]; then echo "error: Please change the text." >&2; exit 1; fi
  echo '{{"strokes":[[[0.0,-0.5]]],"hardToRead":false}}'
  ;;
practice) echo '{{"sentences":["One"],"rare":"J"}}' ;;
swap) echo '{{"ok":true}}' ;;
delete) hold hold-delete; echo '{{"ok":true}}' ;;
pull|look|learn)
{job}
  ;;
esac
"#
    );
    let program = dir.path().join("notedown");
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();

    let config = Arc::new(Mutex::new(AppConfig {
        mode: Mode::Local,
        data_dir: dir.path().join("data"),
        account: Some("anna".into()),
        ..AppConfig::default()
    }));
    let events: Arc<Mutex<Vec<HandEvent>>> = Arc::default();
    let (reads, seen) = (config.clone(), events.clone());
    let (spawn, panics) = (spawn_program(program), dir.path().join("panic"));
    let jobs = HandJobs::new(
        Arc::new(move |args: &[String]| {
            assert!(!panics.exists(), "a crash (expected in this test)");
            spawn(args)
        }),
        TEST_GRACE,
        Arc::new(move || reads.lock().unwrap().clone()),
        Arc::new(move |event: &HandEvent| seen.lock().unwrap().push(event.clone())),
    );
    Fake {
        dir,
        config,
        events,
        jobs,
    }
}

impl Fake {
    fn log_in(&self, account: Option<&str>) {
        self.config.lock().unwrap().account = account.map(str::to_owned);
    }

    fn touch(&self, name: &str) {
        fs::write(self.dir.path().join(name), "").unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.dir.path().join(name)).unwrap_or_default()
    }

    /// The actions that were called, in order.
    fn actions(&self) -> Vec<String> {
        let calls = self.read("calls");
        let action = |line: &str| line.split(' ').nth(1).unwrap().to_owned();
        calls.lines().map(action).collect()
    }

    fn events(&self) -> Vec<HandEvent> {
        self.events.lock().unwrap().clone()
    }

    fn until(&self, what: &str, is_so: impl Fn(&Fake) -> bool) {
        let start = Instant::now();
        while !is_so(self) {
            assert!(start.elapsed() < HANG_GUARD, "{what}: {:?}", self.events());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Starts `job` and waits for its first progress.
    fn start(&self, job: HandJob) {
        let before = self.events().len();
        self.jobs.start(job).unwrap();
        self.until("no progress", |f| f.events().len() > before);
    }

    /// Starts `job` and waits until it is over.
    fn run(&self, job: HandJob) {
        self.jobs.start(job).unwrap();
        self.over();
    }

    fn over(&self) {
        self.until("the job still runs", |f| {
            lock(&f.jobs.inner.run).running.is_none()
        });
    }
}

fn progress(job: HandJob, value: f64) -> HandEvent {
    HandEvent::Progress { job, value }
}

fn json(state: &HandState) -> Value {
    serde_json::to_value(state).unwrap()
}

#[test]
fn one_long_job_at_a_time_and_short_commands_beside_it() {
    let fake = fake(RUNS);
    assert!(!fake.jobs.is_running());
    fake.start(HandJob::Look);
    // Quit asks first.
    assert!(fake.jobs.is_running());
    for job in [HandJob::Pull, HandJob::Look, HandJob::Learn] {
        assert_eq!(fake.jobs.start(job), Err(JOB_RUNS.to_owned()));
    }
    let state = json(&fake.jobs.status().unwrap());
    assert_eq!(state["base"], true);
    assert_eq!(state["running"], json!({"job": "look", "value": 0.25}));
    assert_eq!(
        fake.jobs.practice(3).unwrap(),
        json!({"sentences": ["One"], "rare": "J"})
    );
    assert!(
        fake.read("calls")
            .contains("hand practice --count 3 --data")
    );
    fake.jobs.stop().unwrap();
    assert!(!fake.jobs.is_running());
    assert!(gone(fake.dir.path()));
}

#[test]
fn stop_ends_the_whole_group_and_is_no_failure() {
    // The program ends at SIGTERM, what it started does not.
    let fake = fake(
        r#"(trap '' TERM; exec "$S" 317) &
  child=$!
  i=0
  until [ "$(ps -o comm= -p "$child")" = "$S" ] || [ "$i" -ge 500 ]; do
    sleep 0.01
    i=$((i + 1))
  done
  echo '{"progress":0.5}'
  wait"#,
    );
    for _ in 0..2 {
        fake.start(HandJob::Learn);
        let state = json(&fake.jobs.stop().unwrap());
        assert_eq!(state["running"], Value::Null);
        assert!(gone(fake.dir.path()), "{}", left_in(fake.dir.path()));
    }
    assert_eq!(fake.events(), vec![progress(HandJob::Learn, 0.5); 2]);
    // Without a job it only says what is there.
    fake.jobs.stop().unwrap();
}

#[test]
fn quit_ends_the_job_and_nothing_starts_after_it() {
    let fake = fake(RUNS);
    fake.start(HandJob::Learn);
    fake.jobs.quit();
    assert!(gone(fake.dir.path()), "{}", left_in(fake.dir.path()));
    fake.over();
    let calls = fake.read("calls");
    assert!(fake.jobs.start(HandJob::Learn).is_err());
    assert!(fake.jobs.status().is_err());
    assert!(fake.jobs.practice(1).is_err());
    assert!(fake.jobs.delete().is_err());
    assert_eq!(fake.read("calls"), calls);
    assert_eq!(fake.events(), [progress(HandJob::Learn, 0.25)]);
}

#[test]
fn a_crash_sends_the_last_line_of_stderr() {
    for (script, text) in [
        ("echo one >&2; echo two >&2; kill -9 $$", "two"),
        ("echo 'error: Too few lines.' >&2; exit 1", "Too few lines."),
    ] {
        let fake = fake(script);
        fake.run(HandJob::Learn);
        let failed = HandEvent::Failed {
            job: HandJob::Learn,
            done: false,
            text: text.into(),
        };
        assert_eq!(fake.events(), [failed]);
    }
}

#[test]
fn the_end_of_a_learning_has_its_result_and_the_new_status() {
    let fake = fake(
        r#"echo 'not json'
  echo '{"progress":0.5}'
  touch "$D/looked"
  echo '{"learned":{"readable":81,"used":564,"words":160}}'"#,
    );
    fake.run(HandJob::Learn);
    let events = fake.events();
    assert_eq!(events[0], progress(HandJob::Learn, 0.5));
    let [
        _,
        HandEvent::Done {
            job,
            status,
            learned,
        },
    ] = &events[..]
    else {
        panic!("{events:?}");
    };
    assert_eq!(*job, HandJob::Learn);
    assert_eq!(
        json(status),
        json!({"base": true, "look": 1, "of": "anna", "running": null})
    );
    assert_eq!(
        serde_json::to_value(learned).unwrap(),
        json!({"readable": 81, "used": 564, "words": 160})
    );
    // The job ends by itself when the app dies.
    let data = fake.dir.path().join("data");
    let learn = format!(
        "hand learn --data {} --account anna --exit-with-parent {}",
        data.display(),
        std::process::id()
    );
    assert_eq!(fake.read("calls").lines().next(), Some(learn.as_str()));
}

#[test]
fn the_events_are_what_the_page_reads() {
    let status = HandState {
        hand: json!({"base": true}),
        running: None,
    };
    let learned = Some(Learned {
        used: 3,
        readable: 1,
        words: 2,
    });
    let job = HandJob::Learn;
    let done = HandEvent::Done {
        job,
        status,
        learned,
    };
    let failed = HandEvent::Failed {
        job: HandJob::Pull,
        done: true,
        text: "No.".into(),
    };
    for (event, name, payload) in [
        (
            progress(HandJob::Look, 0.5),
            "hand-progress",
            json!({"job": "look", "value": 0.5}),
        ),
        (
            done,
            "hand-done",
            json!({
                "job": "learn",
                "status": {"base": true, "running": null},
                "learned": {"used": 3, "readable": 1, "words": 2},
            }),
        ),
        (
            failed,
            "hand-failed",
            json!({"job": "pull", "done": true, "text": "No."}),
        ),
    ] {
        assert_eq!(event.payload().unwrap(), (name, payload));
    }
}

/// A state that is no JSON object cannot be written into one: an error, no panic.
#[test]
fn a_state_that_cannot_be_written_is_an_error() {
    let event = HandEvent::Done {
        job: HandJob::Look,
        status: HandState::for_test(json!("no object")),
        learned: None,
    };
    assert!(event.payload().is_err());
}

#[test]
fn a_download_shows_its_bytes_as_a_part_of_one() {
    let fake = fake(
        r#"echo '{"file":"b.fchw","done":5,"total":20}'
  echo '{"file":"b.fchw","done":0,"total":0}'
  echo '{"ready":true}'"#,
    );
    fake.run(HandJob::Pull);
    let events = fake.events();
    assert_eq!(events[0], progress(HandJob::Pull, 0.25));
    assert!(
        matches!(&events[1..], [HandEvent::Done { learned: None, .. }]),
        "{events:?}"
    );
}

#[test]
fn input_goes_over_stdin_only() {
    let fake = fake("");
    let sent = |fake: &Fake| serde_json::from_str::<Value>(&fake.read("stdin")).unwrap();

    fake.jobs.answer("a1", Some(SECRET), false).unwrap();
    assert_eq!(
        sent(&fake),
        json!({"id": "a1", "text": SECRET, "leaveOut": false})
    );
    fake.jobs.answer("a1", None, true).unwrap();
    assert_eq!(
        sent(&fake),
        json!({"id": "a1", "text": null, "leaveOut": true})
    );
    let line = fake.jobs.write(SECRET, 7).unwrap();
    assert_eq!(sent(&fake), json!({"text": SECRET, "seed": 7}));
    assert_eq!(line["hardToRead"], false);

    fake.touch("refuse");
    assert_eq!(
        fake.jobs.write(SECRET, 7).unwrap_err(),
        "Please change the text."
    );
    assert_eq!(fake.actions(), ["answer", "answer", "write", "write"]);
    assert!(!fake.read("calls").contains("walrus"));
}

#[test]
fn a_state_never_shows_its_texts_in_debug() {
    let state = HandState {
        hand: json!({"look": {"ask": [{"text": SECRET}]}}),
        running: None,
    };
    assert!(!format!("{state:?}").contains("walrus"));
}

#[test]
fn another_account_ends_the_job_and_gets_its_own_status() {
    let fake = fake(RUNS);
    fake.start(HandJob::Learn);
    // The same account logged in again: the job goes on.
    fake.jobs.follow_account();
    assert!(!json(&fake.jobs.status().unwrap())["running"].is_null());

    fake.log_in(Some("ben"));
    // Before the job has ended, the new account does not see it.
    let state = json(&fake.jobs.status().unwrap());
    assert_eq!(
        (&state["of"], &state["running"]),
        (&json!("ben"), &json!(null))
    );
    fake.jobs.follow_account();
    assert!(gone(fake.dir.path()));
    assert_eq!(fake.events(), [progress(HandJob::Learn, 0.25)]);
    fake.start(HandJob::Learn);

    fake.log_in(None);
    fake.jobs.follow_account();
    assert!(gone(fake.dir.path()));
}

#[test]
fn a_job_of_the_account_before_reports_nothing() {
    for end in ["exit 0", "exit 1"] {
        let fake = fake(&format!(
            "wait_for release\n  echo '{{\"progress\":0.5}}'\n  {end}"
        ));
        fake.jobs.start(HandJob::Look).unwrap();
        fake.log_in(Some("ben"));
        fake.touch("release");
        fake.over();
        assert_eq!(fake.events(), []);
    }
}

#[test]
fn a_status_from_before_the_end_of_a_job_is_asked_again() {
    let fake = fake("wait_for end\n  touch \"$D/looked\"");
    fake.jobs.start(HandJob::Look).unwrap();
    fake.touch("hold-status");
    let (tx, rx) = mpsc::channel();
    let jobs = fake.jobs.clone();
    std::thread::spawn(move || tx.send(jobs.status()));
    fake.until("no status", |f| f.dir.path().join("held").exists());
    fake.touch("end");
    fake.over();
    fake.touch("release");
    let state = json(&rx.recv_timeout(HANG_GUARD).unwrap().unwrap());
    assert_eq!(
        (&state["look"], &state["running"]),
        (&json!(1), &json!(null))
    );
}

#[test]
fn nothing_runs_without_a_login() {
    let fake = fake(RUNS);
    let all = |fake: &Fake| {
        let jobs = &fake.jobs;
        vec![
            jobs.start(HandJob::Pull).unwrap_err(),
            jobs.start(HandJob::Look).unwrap_err(),
            jobs.start(HandJob::Learn).unwrap_err(),
            jobs.status().unwrap_err(),
            jobs.stop().unwrap_err(),
            jobs.answer("a", None, false).unwrap_err(),
            jobs.practice(1).unwrap_err(),
            jobs.write("a", 1).unwrap_err(),
            jobs.swap().unwrap_err(),
            jobs.delete().unwrap_err(),
            jobs.export(|| panic!("no dialog")).unwrap_err(),
        ]
    };
    for (account, why) in [
        (None, "Log in first."),
        (Some(""), "Log in first."),
        (Some("../anna"), BAD_SLUG),
    ] {
        fake.log_in(account);
        assert_eq!(all(&fake), vec![why; 11]);
    }
    assert_eq!(fake.read("calls"), "");
}

#[test]
fn delete_ends_the_job_first_and_none_starts_meanwhile() {
    let fake = fake(RUNS);
    fake.start(HandJob::Look);
    fake.touch("hold-delete");
    let jobs = fake.jobs.clone();
    let deleting = std::thread::spawn(move || jobs.delete());
    fake.until("no delete", |f| f.dir.path().join("held").exists());
    // The delete waits for the release, and the look is gone.
    assert!(lock(&fake.jobs.inner.run).running.is_none());
    assert_eq!(fake.jobs.start(HandJob::Look), Err(DELETE_RUNS.to_owned()));
    assert_eq!(fake.jobs.delete().unwrap_err(), DELETE_RUNS);
    fake.touch("release");
    let state = json(&deleting.join().unwrap().unwrap());
    assert_eq!(state["running"], Value::Null);
    assert_eq!(fake.actions(), ["look", "delete", "status"]);
    assert_eq!(fake.events(), [progress(HandJob::Look, 0.25)]);
    fake.start(HandJob::Look);
    fake.jobs.quit();
}

#[test]
fn the_models_are_not_swapped_while_one_is_learned() {
    let fake = fake(RUNS);
    fake.start(HandJob::Learn);
    assert_eq!(fake.jobs.swap().unwrap_err(), LEARNING);
    assert_eq!(fake.actions(), ["learn"]);
    fake.jobs.stop().unwrap();
    assert_eq!(json(&fake.jobs.swap().unwrap())["of"], "anna");
    assert_eq!(fake.actions()[2..], ["swap", "status"]);
}

/// The model of anna, made up.
fn add_model(fake: &Fake) -> PathBuf {
    let dir = fake.dir.path().join("data/hand/anna");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mine.fchw"), "model").unwrap();
    dir
}

#[test]
fn export_writes_the_model_for_the_owner_only() {
    let fake = fake("");
    add_model(&fake);
    let target = fake.dir.path().join("my-hand.fchw");
    // A file that is replaced does not hand its open mode on.
    fs::write(&target, "old").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
    let saved = fake.jobs.export(|| Some(target.clone())).unwrap();
    assert_eq!(saved, Some(target.clone()));
    assert_eq!(fs::read(&target).unwrap(), b"model");
    let mode = fs::metadata(&target).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(fake.read("calls"), "");
}

#[test]
fn a_cancelled_export_does_nothing() {
    let fake = fake("");
    add_model(&fake);
    let names = || fs::read_dir(fake.dir.path()).unwrap().count();
    let before = names();
    assert_eq!(fake.jobs.export(|| None), Ok(None));
    assert_eq!(names(), before);
}

#[test]
fn export_needs_a_model_and_never_follows_a_link() {
    let fake = fake("");
    let export = || fake.jobs.export(|| panic!("no dialog")).unwrap_err();
    assert_eq!(export(), NO_MODEL);
    let dir = add_model(&fake);
    let root = dir.parent().unwrap().to_owned();
    for place in [dir.join("mine.fchw"), dir, root] {
        let aside = fake.dir.path().join("aside");
        fs::rename(&place, &aside).unwrap();
        symlink(&aside, &place).unwrap();
        assert!(export().contains("is a link"), "{}", place.display());
        fs::remove_file(&place).unwrap();
        fs::rename(&aside, &place).unwrap();
    }
}

#[test]
fn nothing_is_written_while_everything_is_deleted() {
    let fake = fake("");
    fake.touch("hold-delete");
    let jobs = fake.jobs.clone();
    let deleting = std::thread::spawn(move || jobs.delete());
    fake.until("no delete", |f| f.dir.path().join("held").exists());
    let refused = [
        fake.jobs.answer("a", Some(SECRET), false),
        fake.jobs.swap().map(drop),
    ];
    fake.touch("release");
    deleting.join().unwrap().unwrap();
    assert_eq!(refused, [(); 2].map(|()| Err(DELETE_RUNS.to_owned())));
    assert_eq!(fake.actions(), ["delete", "status"]);
    // After it they work again.
    fake.jobs.answer("a", None, true).unwrap();
}

#[test]
fn delete_waits_for_an_answer_that_is_being_written() {
    let fake = fake("");
    fake.touch("hold-answer");
    let jobs = fake.jobs.clone();
    let answering = std::thread::spawn(move || jobs.answer("a", Some(SECRET), false));
    fake.until("no answer", |f| f.dir.path().join("held").exists());
    let jobs = fake.jobs.clone();
    let deleting = std::thread::spawn(move || jobs.delete());
    fake.until("no delete", |f| {
        lock(&f.jobs.inner.run).deleting || deleting.is_finished()
    });
    fake.touch("release");
    answering.join().unwrap().unwrap();
    deleting.join().unwrap().unwrap();
    assert_eq!(fake.actions(), ["answer", "answered", "delete", "status"]);
}

#[test]
fn export_looks_again_after_the_dialog() {
    let fake = fake("");
    let dir = add_model(&fake);
    let target = fake.dir.path().join("my-hand.fchw");

    let other = fake.jobs.export(|| {
        fake.log_in(Some("ben"));
        Some(target.clone())
    });
    assert_eq!(other, Err(OTHER_ACCOUNT.to_owned()));
    fake.log_in(Some("anna"));

    let link = fake.jobs.export(|| {
        let aside = fake.dir.path().join("aside");
        fs::rename(dir.join("mine.fchw"), &aside).unwrap();
        symlink(&aside, dir.join("mine.fchw")).unwrap();
        Some(target.clone())
    });
    assert!(link.unwrap_err().contains("is a link"));
    assert!(!target.exists());
}

const LEARNS: &str = r#"echo '{"learned":{"readable":81,"used":564,"words":160}}'"#;

#[test]
fn a_status_that_fails_once_does_not_lose_the_learning() {
    let fake = fake(LEARNS);
    fake.touch("fail-once");
    fake.run(HandJob::Learn);
    let events = fake.events();
    let [HandEvent::Done { learned, .. }] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(learned.as_ref().unwrap().used, 564);
}

#[test]
fn a_status_that_fails_twice_says_that_the_step_is_done() {
    let fake = fake(LEARNS);
    fake.touch("fail-once");
    fake.touch("fail-twice");
    fake.run(HandJob::Learn);
    let text = "The step is done, but the state of your handwriting could not be read: No state."
        .to_owned();
    let job = HandJob::Learn;
    assert_eq!(
        fake.events(),
        [HandEvent::Failed {
            job,
            done: true,
            text
        }]
    );
}

#[test]
fn a_command_that_fails_or_panics_leaves_a_delete_possible() {
    let fake = fake("");
    fake.touch("refuse");
    fake.jobs.answer("a", None, true).unwrap_err();
    assert_eq!(lock(&fake.jobs.inner.run).writing, 0);

    let panics = |work: fn(&HandJobs)| {
        fake.touch("panic");
        let jobs = fake.jobs.clone();
        assert!(std::thread::spawn(move || work(&jobs)).join().is_err());
        fs::remove_file(fake.dir.path().join("panic")).unwrap();
    };
    panics(|jobs| drop(jobs.answer("a", None, true)));
    assert_eq!(lock(&fake.jobs.inner.run).writing, 0);
    panics(|jobs| drop(jobs.delete()));
    assert!(!lock(&fake.jobs.inner.run).deleting);
    fake.jobs.delete().unwrap();
}

/// Read before the lock, a whole delete could run between the two.
#[test]
fn a_write_reads_its_account_under_the_lock() {
    let fake = fake("");
    let jobs: Arc<std::sync::OnceLock<HandJobs>> = Arc::default();
    let held: Arc<Mutex<Vec<bool>>> = Arc::default();
    let (asked, seen) = (jobs.clone(), held.clone());
    let config = fake.config.clone();
    let made = HandJobs::new(
        fake.jobs.inner.spawn.clone(),
        TEST_GRACE,
        Arc::new(move || {
            let run = &asked.get().unwrap().inner.run;
            seen.lock().unwrap().push(run.try_lock().is_err());
            config.lock().unwrap().clone()
        }),
        Arc::new(|_: &HandEvent| {}),
    );
    assert!(jobs.set(made).is_ok());
    jobs.get().unwrap().answer("a", None, true).unwrap();
    assert_eq!(*held.lock().unwrap(), [true]);
}
