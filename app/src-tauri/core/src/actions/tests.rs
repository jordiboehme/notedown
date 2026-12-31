//! The actions of a whole core in a temp folder (see `app/tests.rs`): the tokens are in memory,
//! the sidecar is a small script and every server is on loopback.

use std::path::Path;
use std::sync::{Arc, OnceLock, mpsc};

use super::*;
use crate::app::Event;
use crate::app::tests::{Rig, Started};
use crate::config::{self, AppConfig, Mode, NotificationChoices, StartView};
use crate::import_job::{BACKUP_TOO_OLD, HoldGuard, SNBAK_TOO_OLD, ServerUse, now_ms};
use crate::library::{CHANGED, EntryKind, LibraryState};
use crate::login::Password;
use crate::notify::deliver::{Authorization, FakeDeliver};
use crate::pause::PauseChoice;
use crate::processes::tests::{running_pid, wait_for, wait_until};
use crate::rest::test_http::{Act, Routed, answer, file_answer};
use crate::state::{ConfigState, NEEDS_ACCOUNT};
use crate::supervisor::ChildState;
use crate::test_procs::{HANG_GUARD, kill_in, runs_in};
use crate::token::{Token, TokenStore, token_key};

const PASSWORD: &str = "korrekt-pferd-4711";

/// Writes the password it reads into `password`, for the two calls that get one.
const TAKES_PASSWORD: &str = r#"
case "$1 $2" in
  "cloud account") cat > "$dir/password"; exit 0 ;;
  "connect "*) cat > "$dir/password"; : > "$4/pipeline.toml"; exit 0 ;;
esac"#;

fn password() -> Password {
    Password::new(PASSWORD)
}

/// Holds the server as a running import does, once no command uses it.
fn hold_the_server(core: &AppCore) -> HoldGuard {
    let mut held = None;
    assert!(
        wait_until(|| {
            held = core.jobs.server_use().hold_for_test();
            held.is_some()
        }),
        "the server stays in use"
    );
    held.unwrap()
}

/// A core in Local mode with an account whose children run.
fn running(rig: &Rig) -> Started {
    let started = rig.start(&rig.config(Mode::Local));
    running_pid(started.core.processes.server());
    running_pid(started.core.processes.pipeline());
    started
}

/// Waits for a start of the pipeline whose arguments `fits` takes.
fn pipeline_called(rig: &Rig, fits: impl Fn(&str) -> bool) {
    assert!(
        wait_until(|| rig.called("pipeline --data").iter().any(|call| fits(call))),
        "{:?}",
        rig.called("pipeline --data")
    );
}

#[test]
fn nothing_touches_the_server_while_an_import_holds_it() {
    let rig = Rig::new();
    rig.also(TAKES_PASSWORD);
    let started = running(&rig);
    let core = &started.core;
    let children = core.processes.states();
    let config = core.config.current();
    let _held = hold_the_server(core);
    let busy = core.jobs.use_server().err().unwrap();
    assert_eq!(core.start_processes().unwrap_err(), busy);
    for kind in [ChildKind::Server, ChildKind::Pipeline] {
        assert_eq!(core.try_again(kind).unwrap_err(), busy);
    }
    // Each of these would be refused for another reason, had it looked at that first.
    assert_eq!(
        core.set_mode(Mode::Remote, None, None, || panic!("no autostart"))
            .unwrap_err(),
        busy
    );
    assert_eq!(core.log_in("", Password::new("")).unwrap_err(), busy);
    assert_eq!(core.log_out().unwrap_err(), busy);
    assert_eq!(
        core.create_account("No Slug", "a@example.org", password())
            .unwrap_err(),
        busy
    );
    assert_eq!(core.connect_pipeline(password()).unwrap_err(), busy);
    assert_eq!(core.set_markdown_dir("md".into()).unwrap_err(), busy);
    assert_eq!(core.set_model_idle(7).unwrap_err(), busy);
    assert_eq!(core.config.current(), config);
    // A pause is only saved: the import starts the children itself.
    core.pause_ocr(PauseChoice::UntilResumed).unwrap();
    assert!(core.config.current().ocr_pause.is_some());
    core.resume_ocr().unwrap();
    assert!(core.config.current().ocr_pause.is_none());
    assert_eq!(core.processes.states(), children);
    assert!(!rig.path("password").exists());
}

#[test]
fn a_failed_child_is_tried_again_at_once() {
    let rig = Rig::new();
    std::fs::write(rig.path("ends"), "").unwrap();
    // The clock stands still: the pipeline never starts again by itself.
    let now = now_ms();
    let started = rig.start_on(&rig.config(Mode::Local), Arc::new(move || now));
    let core = &started.core;
    let server = running_pid(core.processes.server());
    wait_for(core.processes.pipeline(), |s| {
        matches!(s, ChildState::Backoff { .. })
    });
    std::fs::remove_file(rig.path("ends")).unwrap();
    core.try_again(ChildKind::Pipeline).unwrap();
    running_pid(core.processes.pipeline());
    assert_eq!(running_pid(core.processes.server()), server);
}

/// The import takes the last device sync also from the disk: the status knows none while the
/// server is off. The refusal comes before the import touches the children.
#[test]
fn an_import_gets_the_last_sync_from_the_disk_while_the_server_is_off() {
    let rig = Rig::new();
    let backup = rig.path("backup");
    std::fs::create_dir_all(&backup).unwrap();
    let made = now_ms() / 1000;
    std::fs::write(
        backup.join("backup.json"),
        format!(r#"{{"time":"{}","complete":true}}"#, rfc3339(made)),
    )
    .unwrap();
    let devices = rig.data().join("accounts/jordi/devices");
    std::fs::create_dir_all(&devices).unwrap();
    std::fs::write(
        devices.join("SN1.json"),
        format!(r#"{{"last_sync_ms":{}}}"#, (made + 1) * 1000),
    )
    .unwrap();
    let mut config = rig.config(Mode::Local);
    config.setup.backup_dir = Some(backup);
    let started = rig.start(&config);
    let core = &started.core;
    running_pid(core.processes.server());
    running_pid(core.processes.pipeline());
    core.stop_processes();
    assert_eq!(core.poller.status().device.last_sync_ms, None);
    let server = core.processes.server().state();
    let calls = rig.children_called();
    assert_eq!(
        core.import_run(false, false, None).unwrap_err(),
        BACKUP_TOO_OLD
    );
    // The check after the stop of the server says the same, but starts the children again.
    assert_eq!(core.processes.server().state(), server);
    assert_eq!(rig.children_called(), calls);
}

#[test]
fn a_backup_saves_its_place_and_goes_on_from_there() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::Local));
    let core = &started.core;
    let url = "http://192.168.1.50:8089";
    assert_eq!(core.backup_found(), None);
    assert_eq!(core.backup_resume(), Err(NO_BACKUP_URL.into()));
    let folder = rig.path("backup");
    core.backup_new(&format!(" {url} "), &folder).unwrap();
    let record = || core.config.current().setup;
    assert_eq!(record().backup_url.as_deref(), Some(url));
    assert_eq!(record().backup_dir, Some(folder.clone()));
    let called = |start: &str| rig.called(start);
    let new = format!("cloud backup-device {url} {}", folder.display());
    assert!(wait_until(|| called(&new).len() == 1));
    assert!(wait_until(|| !core.jobs.busy()));
    assert_eq!(
        core.backup_found(),
        Some((folder.clone(), BackupFolder::Missing))
    );

    std::fs::create_dir(&folder).unwrap();
    let time = "2026-11-17T12:00:00Z".to_owned();
    std::fs::write(
        folder.join("backup.json"),
        format!(r#"{{"time":"{time}","complete":false}}"#),
    )
    .unwrap();
    let half = BackupFolder::Resumable { time };
    assert_eq!(core.backup_found(), Some((folder.clone(), half)));
    // A new one does not go into it.
    let not_done = crate::import_job::BACKUP_NOT_DONE;
    assert_eq!(core.backup_new(url, &folder), Err(not_done.into()));
    core.backup_resume().unwrap();
    let again = format!("{new} --resume");
    assert!(wait_until(|| called(&again).len() == 1));
}

/// The import that runs reads the folder of the record.
#[test]
fn a_backup_that_cannot_start_does_not_move_the_folder_of_another_job() {
    let rig = Rig::new();
    rig.also(r#"case "$1 $2" in "cloud import") exec sleep 30 ;; esac"#);
    let backup = rig.path("backup");
    let mut config = rig.config(Mode::Local);
    config.setup.backup_dir = Some(backup.clone());
    let started = rig.start(&config);
    let core = &started.core;
    core.import_dry_run(false, false).unwrap();
    let other = rig.path("other");
    let refused = core.backup_new("http://192.168.1.50:8089", &other);
    assert_eq!(refused, Err(ANOTHER_RUNS.into()));
    let record = core.config.current().setup;
    assert_eq!(record.backup_dir, Some(backup));
    assert_eq!(record.backup_url, None);
    core.jobs.quit();
}

/// macOS allows it, and the folder without the blank can be another one.
#[test]
fn a_blank_at_the_end_of_a_name_belongs_to_it() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::Local));
    let core = &started.core;
    let folder = rig.path("Backup ");
    core.backup_new("http://192.168.1.50:8089", &folder)
        .unwrap();
    let saved = core.config.current().setup.backup_dir;
    assert_eq!(saved, Some(folder.clone()));
    let new = format!(
        "cloud backup-device http://192.168.1.50:8089 {}",
        folder.display()
    );
    assert!(wait_until(|| rig.called(&new).len() == 1));
    let file = rig.path("mia.snbak ");
    std::fs::write(&file, "").unwrap();
    assert_eq!(core.use_snbak(&file).map(|(path, _)| path), Ok(file));
    let notes = rig.path("notes ").display().to_string();
    let same = crate::state::expand_home(Path::new(&notes));
    assert_eq!(same, Ok(PathBuf::from(&notes)));
    // Before it nothing can belong to it.
    let same = crate::state::expand_home(Path::new(&format!(" {notes}")));
    assert_eq!(same, Ok(PathBuf::from(notes)));
}

#[test]
fn a_snbak_file_is_saved_with_its_time() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::Local));
    let core = &started.core;
    assert_eq!(core.snbak_found(), None);
    let file = rig.path("mia.snbak");
    assert!(core.use_snbak(&file).is_err());
    assert_eq!(core.config.current().setup.snbak, None);
    let written = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_795_000_000);
    let made = std::fs::File::create(&file).unwrap();
    made.set_modified(written).unwrap();
    let known = (file.clone(), 1_795_000_000_000);
    assert_eq!(core.use_snbak(&file), Ok(known.clone()));
    assert_eq!(core.snbak_found(), Some(known));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(core.snbak_found(), None);
}

#[test]
fn the_deletes_of_the_first_sync_are_seen_once_and_for_all() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::Local));
    assert!(!started.core.config.current().setup.sync_acknowledged);
    started.core.see_first_sync().unwrap();
    assert!(started.core.config.current().setup.sync_acknowledged);
}

/// `secs` since 1970 as `backup.json` writes a time.
fn rfc3339(secs: u64) -> String {
    let out = std::process::Command::new("/bin/date")
        .args(["-u", "-r", &secs.to_string(), "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn the_imports_need_their_choices_and_fresh_files() {
    let rig = Rig::new();
    let mut config = rig.config(Mode::Local);
    let old = rig.path("old.snbak");
    std::fs::File::create(&old)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 86_400))
        .unwrap();
    let started = rig.start(&config);
    let core = &started.core;
    assert_eq!(core.import_dry_run(false, false), Err(NO_BACKUP_DIR.into()));
    assert_eq!(
        core.import_run(false, false, None),
        Err(NO_BACKUP_DIR.into())
    );
    assert_eq!(core.app_data_dry_run(false, false), Err(NO_SNBAK.into()));
    assert_eq!(core.app_data_run(false, false, None), Err(NO_SNBAK.into()));
    let relative = crate::state::expand_home(Path::new("backup")).unwrap_err();
    assert_eq!(
        core.backup_start("http://sn:8089", Path::new("backup"), false),
        Err(relative)
    );
    // The empty choice needs no file.
    core.app_data_dry_run(true, false).unwrap();
    assert!(wait_until(|| {
        !rig.called("cloud import-app-data --empty").is_empty()
    }));
    drop(started);
    config.setup.snbak = Some(old);
    let started = rig.start(&config);
    assert_eq!(
        started.core.app_data_run(false, false, None),
        Err(SNBAK_TOO_OLD.into())
    );
}

#[test]
fn a_pause_and_a_resume_are_told_once_each() {
    let rig = Rig::new();
    let Started { core, told } = rig.start(&rig.config(Mode::NotSet));
    // The one of the start.
    while !matches!(
        told.recv_timeout(HANG_GUARD).expect("the start tells none"),
        Event::PauseChanged
    ) {}
    core.pause_ocr(PauseChoice::OneHour).unwrap();
    assert!(core.config.current().ocr_pause.is_some());
    core.resume_ocr().unwrap();
    assert_eq!(core.config.current().ocr_pause, None);
    core.pause_ocr(PauseChoice::OneHour).unwrap();
    // Nothing is told of a change that was not saved: a file is where the folder was.
    std::fs::remove_dir_all(rig.config_dir()).unwrap();
    std::fs::write(rig.config_dir(), "").unwrap();
    assert!(core.pause_ocr(PauseChoice::UntilResumed).is_err());
    assert!(core.resume_ocr().is_err());
    // Everything that was told, up to the end of the core.
    drop(core);
    let mut changes = 0;
    loop {
        match told.recv_timeout(HANG_GUARD) {
            Ok(Event::PauseChanged) => changes += 1,
            Ok(_) => {}
            Err(why) => {
                assert_eq!(why, mpsc::RecvTimeoutError::Disconnected);
                break;
            }
        }
    }
    assert_eq!(changes, 3);
}

/// Such as a second press, or one right after the pause ended by itself.
#[test]
fn a_resume_without_a_pause_is_no_failure_and_tells_nothing() {
    let rig = Rig::new();
    let Started { core, told } = rig.start(&rig.config(Mode::NotSet));
    while !matches!(
        told.recv_timeout(HANG_GUARD).expect("the start tells none"),
        Event::PauseChanged
    ) {}
    // A save would fail: a file is where the folder was.
    std::fs::remove_dir_all(rig.config_dir()).unwrap();
    std::fs::write(rig.config_dir(), "").unwrap();
    core.resume_ocr().unwrap();
    drop(core);
    assert!(
        !told
            .iter()
            .any(|event| matches!(event, Event::PauseChanged))
    );
}

#[test]
fn a_login_keeps_its_token_in_the_store_and_holds_the_server_until_the_pipeline_runs_again() {
    let rig = Rig::new();
    std::fs::write(rig.data().join("pipeline.toml"), "").unwrap();
    let (tell, in_use) = mpsc::channel();
    let server_use = Arc::new(OnceLock::<ServerUse>::new());
    let during = server_use.clone();
    let server = Routed::start_with(login_routes("jordi"), move |line| {
        if line == "POST /rest/v1/login" {
            let _ = tell.send(during.get().unwrap().hold_for_test().is_none());
        }
    });
    let started = rig.start(&AppConfig {
        server_url: Some(format!("http://127.0.0.1:{}", server.port)),
        account: None,
        ..rig.config(Mode::Remote)
    });
    let core = &started.core;
    running_pid(core.processes.pipeline());
    assert!(server_use.set(core.jobs.server_use()).is_ok());

    let answer = core.log_in("me@example.org", password()).unwrap();
    assert_eq!(answer.config.account.as_deref(), Some("jordi"));
    assert_eq!(core.config.current(), answer.config);
    assert!(in_use.recv_timeout(HANG_GUARD).unwrap(), "no guard");
    let key = token_key(&answer.config).unwrap();
    let token = rig.tokens.get(&key).unwrap().unwrap();
    assert_eq!(token.expose(), "tok-123");
    assert!(core.has_login().unwrap());
    // The pipeline starts again with the folder of the account.
    pipeline_called(&rig, |call| call.contains("--markdown-dir jordi="));
    drop(hold_the_server(core));
}

/// The two calls of a login, which `slug` answers.
fn login_routes(slug: &str) -> Vec<(String, Act)> {
    vec![
        (
            "POST /rest/v1/login/code".to_owned(),
            Act::Answer(answer(
                "200 OK",
                r#"{"randomCode":"c0de42","timestamp":1763300000000}"#,
            )),
        ),
        (
            "POST /rest/v1/login".to_owned(),
            Act::Answer(answer(
                "201 Created",
                &format!(
                    r#"{{"token":"tok-123","id":"t1","slug":"{slug}","userId":7,"scope":"write"}}"#
                ),
            )),
        ),
    ]
}

#[test]
fn an_entry_is_asked_of_the_server_by_its_path() {
    let rig = Rig::new();
    let mut routes = login_routes("jordi");
    routes.push((
        "GET /rest/v1/entries?path=NOTE%2FNote%2FTo+do+%26+more.note".to_owned(),
        Act::Answer(answer(
            "200 OK",
            r#"{"id":9,"path":"NOTE/Note/To do & more.note","name":"To do & more.note",
                "kind":"file","size":3,"md5":null,"mtimeMs":1,"writable":true,"later":[1]}"#,
        )),
    ));
    routes.push((
        "GET /rest/v1/entries?path=NOTE%2FNote%2Fgone.note".to_owned(),
        Act::Answer(answer("404 Not Found", r#"{"error":"not_found"}"#)),
    ));
    let server = Routed::start_with(routes, |_| {});
    let started = rig.start(&AppConfig {
        server_url: Some(format!("http://127.0.0.1:{}", server.port)),
        account: None,
        ..rig.config(Mode::Remote)
    });
    let core = &started.core;
    assert!(core.entry_at("NOTE/Note/gone.note").is_err());
    core.log_in("me@example.org", password()).unwrap();
    assert!(wait_until(|| {
        core.library
            .state()
            .is_some_and(|view| view.state == LibraryState::Ready)
    }));
    let entry = core.entry_at("NOTE/Note/To do & more.note").unwrap();
    assert_eq!((entry.id, entry.kind), (9, EntryKind::File));
    assert_eq!(entry.path, "NOTE/Note/To do & more.note");
    assert_eq!(
        core.entry_at("NOTE/Note/gone.note").unwrap_err(),
        "This is not there anymore."
    );
}

/// `action` polls at once, with the account `jordi` before and after it. Nothing else can: the
/// clock stands still, and only a new account or a new place would make a poll due.
#[track_caller]
fn polls(config: impl FnOnce(&Rig) -> AppConfig, action: impl FnOnce(&AppCore)) {
    let rig = Rig::new();
    // The pipeline is not set up: its only new state.
    let started = rig.start_asleep(&config(&rig), 1);
    let core = &started.core;
    let account = core.config.current().account;
    let polls = || rig.called("pipeline status").len();
    let before = polls();
    // A saved change of the config wakes the poller, and that alone polls nothing.
    core.config.set_start_view(StartView::Columns).unwrap();
    assert!(wait_until(|| core.poller.asleep()));
    assert_eq!(polls(), before);
    action(core);
    assert_eq!(core.config.current().account, account);
    assert!(wait_until(|| polls() > before), "no poll");
}

#[test]
fn a_login_polls_at_once() {
    let server = Routed::start_with(login_routes("jordi"), |_| {});
    polls(
        |rig| AppConfig {
            server_url: Some(format!("http://127.0.0.1:{}", server.port)),
            ..rig.config(Mode::Remote)
        },
        |core| {
            core.log_in("me@example.org", password()).unwrap();
        },
    );
}

#[test]
fn a_pause_polls_at_once() {
    polls(
        |rig| rig.config(Mode::Remote),
        |core| core.pause_ocr(PauseChoice::OneHour).unwrap(),
    );
}

#[test]
fn a_failed_login_changes_nothing_and_does_not_name_the_password() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::Remote));
    started.first_start_is_over();
    let core = &started.core;
    let before = core.config.current();
    let why = core.log_in("me@example.org", password()).unwrap_err();
    assert!(!why.contains(PASSWORD), "{why}");
    assert_eq!(core.config.current(), before);
    // Free at once: nothing starts again.
    assert!(core.jobs.server_use().hold_for_test().is_some());
}

#[test]
fn a_log_out_forgets_the_token_ends_the_hand_job_and_starts_the_pipeline_again() {
    let rig = Rig::new();
    std::fs::write(rig.data().join("pipeline.toml"), "").unwrap();
    rig.also(r#"[ "$1 $2" = "hand look" ] && exec "$dir/sleep" 333"#);
    let config = rig.config(Mode::Remote);
    let key = token_key(&config).unwrap();
    rig.tokens.set(&key, &Token::new("tok-123")).unwrap();
    let started = rig.start(&config);
    let core = &started.core;
    running_pid(core.processes.pipeline());
    assert!(!core.is_working());
    core.hand.start(crate::hand::HandJob::Look).unwrap();
    // A quit asks first.
    assert!(core.is_working());
    let looks = || crate::test_procs::runs_in(rig.path("").as_path(), "sleep 333");
    assert!(wait_until(looks), "the look does not run");

    let after = core.log_out().unwrap();
    assert_eq!(after.account, None);
    assert_eq!(core.config.current(), after);
    assert_eq!(rig.tokens.get(&key).unwrap(), None);
    assert!(!core.has_login().unwrap());
    assert!(wait_until(|| !looks()), "the look runs on");
    assert!(!core.is_working());
    pipeline_called(&rig, |call| !call.contains("--markdown-dir"));
    drop(hold_the_server(core));
}

#[test]
fn a_new_account_is_made_by_the_sidecar_and_logged_in() {
    let rig = Rig::new();
    rig.also(TAKES_PASSWORD);
    let server = Routed::start_with(login_routes("new"), |_| {});
    rig.listen_on(server.port);
    let started = rig.start(&AppConfig {
        account: None,
        markdown_dirs: [("new".to_owned(), rig.path("md"))].into(),
        ..rig.config(Mode::Local)
    });
    let core = &started.core;
    running_pid(core.processes.pipeline());
    let answer = core
        .create_account("new", "me@example.org", password())
        .unwrap();
    assert_eq!(answer.config.account.as_deref(), Some("new"));
    assert!(rig.tokens.get("local|new").unwrap().is_some());
    let read = std::fs::read_to_string(rig.path("password")).unwrap();
    assert_eq!(read, format!("{PASSWORD}\n"));
    let calls = rig.called("cloud account");
    assert_eq!(calls.len(), 1);
    assert!(!calls[0].contains(PASSWORD));
    pipeline_called(&rig, |call| call.contains("--markdown-dir new="));

    // Its login does not work a second time: the server has no more answers.
    let made = core.create_account("new", "me@example.org", password());
    assert_eq!(made.unwrap_err(), crate::setup::ACCOUNT_MADE);
}

#[test]
fn a_connected_pipeline_starts() {
    let rig = Rig::new();
    rig.also(TAKES_PASSWORD);
    let started = rig.start(&AppConfig {
        email: Some("me@example.org".to_owned()),
        ..rig.config(Mode::Remote)
    });
    let core = &started.core;
    // The start of the core is through: the pipeline is not set up yet.
    wait_for(core.processes.pipeline(), |s| {
        *s == ChildState::NotConnected
    });
    let answer = core.connect_pipeline(password()).unwrap();
    assert_eq!(answer.config, core.config.current());
    assert_eq!(answer.keychain, None);
    let read = std::fs::read_to_string(rig.path("password")).unwrap();
    assert_eq!(read, format!("{PASSWORD}\n"));
    running_pid(core.processes.pipeline());
}

fn remote(server: &Routed, rig: &Rig) -> AppConfig {
    AppConfig {
        server_url: Some(format!("http://127.0.0.1:{}", server.port)),
        account: None,
        ..rig.config(Mode::Remote)
    }
}

#[test]
fn a_login_on_another_machine_connects_the_ocr_with_the_same_password() {
    let rig = Rig::new();
    rig.also(TAKES_PASSWORD);
    let server = Routed::start_with(login_routes("jordi"), |_| {});
    let started = rig.start(&remote(&server, &rig));
    let core = &started.core;
    wait_for(core.processes.pipeline(), |s| {
        *s == ChildState::NotConnected
    });
    let done = core
        .log_in_and_connect("me@example.org", password())
        .unwrap();
    assert_eq!(done.config.account.as_deref(), Some("jordi"));
    assert_eq!((done.keychain, done.not_connected), (None, None));
    let read = std::fs::read_to_string(rig.path("password")).unwrap();
    assert_eq!(read, format!("{PASSWORD}\n"));
    running_pid(core.processes.pipeline());
}

#[test]
fn a_login_stays_when_the_ocr_does_not_connect() {
    let rig = Rig::new();
    rig.also(r#"case "$1" in connect) echo "the server refused the login" >&2; exit 1 ;; esac"#);
    let server = Routed::start_with(login_routes("jordi"), |_| {});
    let started = rig.start(&remote(&server, &rig));
    started.first_start_is_over();
    let core = &started.core;
    let done = core
        .log_in_and_connect("me@example.org", password())
        .unwrap();
    let why = done.not_connected.unwrap();
    assert!(why.contains("the server refused the login"), "{why}");
    assert!(!why.contains(PASSWORD), "{why}");
    assert!(core.has_login().unwrap());
}

/// The status knows the data folder only after its next look, which has not come yet. A connection that
/// is there stays.
#[test]
fn a_login_before_the_look_at_the_folder_does_not_connect_the_ocr_again() {
    let rig = Rig::new();
    rig.also(TAKES_PASSWORD);
    let server = Routed::start_with(login_routes("jordi"), |_| {});
    let started = rig.start(&remote(&server, &rig));
    started.first_start_is_over();
    std::fs::write(rig.data().join("pipeline.toml"), "").unwrap();
    let core = &started.core;
    assert!(!core.poller.status().existing.pipeline);
    let done = core.log_in_and_connect("me@example.org", password());
    assert_eq!(done.unwrap().not_connected, None);
    assert!(!rig.path("password").exists());
}

#[test]
fn a_login_that_fails_connects_nothing() {
    let rig = Rig::new();
    rig.also(TAKES_PASSWORD);
    let started = rig.start(&rig.config(Mode::Remote));
    started.first_start_is_over();
    let core = &started.core;
    assert!(
        core.log_in_and_connect("me@example.org", password())
            .is_err()
    );
    assert!(!rig.path("password").exists());
}

/// The rule of the released app: only another machine has a login of its own for the OCR, and that is
/// made when there is none or when the server refused it.
#[test]
fn the_ocr_connects_only_where_its_login_is_missing_or_refused() {
    for (mode, there, refused, connects) in [
        (Mode::Remote, false, false, true),
        (Mode::Remote, true, false, false),
        (Mode::Remote, true, true, true),
        (Mode::Remote, false, true, true),
        (Mode::Local, false, false, false),
        (Mode::Local, true, true, false),
        (Mode::NotSet, false, false, false),
    ] {
        let said = needs_connection(mode, there, refused);
        assert_eq!(said, connects, "{mode:?} {there} {refused}");
    }
}

#[test]
fn the_permission_is_read_without_asking_for_it() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    let allowed = started.core.notification_permission();
    assert_eq!(allowed, Authorization::Allowed);
    assert_eq!(rig.deliver.requests(), 0);
}

#[test]
fn a_new_place_starts_the_children_and_the_first_on_this_mac_the_autostart() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    started.first_start_is_over();
    let core = &started.core;
    let mut autostarts = 0;
    let refused = core.set_mode(Mode::Remote, None, None, || autostarts += 1);
    assert_eq!(refused.unwrap_err(), crate::state::NEEDS_ADDRESS);
    let answer = core
        .set_mode(Mode::Local, Some(rig.data()), None, || autostarts += 1)
        .unwrap();
    assert_eq!(answer.config.mode, Mode::Local);
    running_pid(core.processes.server());
    let pid = running_pid(core.processes.pipeline());
    // The same place again: nothing starts.
    core.set_mode(Mode::Local, Some(rig.data()), None, || autostarts += 1)
        .unwrap();
    assert_eq!(running_pid(core.processes.pipeline()), pid);
    assert_eq!(autostarts, 1);
    assert!(core.jobs.server_use().hold_for_test().is_some());
}

/// The pipeline ends only once there is a file `go`; `ready` says that it runs and `term` that it
/// was told to end.
const SLOW_PIPELINE: &str = r#"
if [ "$1 $2" = "pipeline --data" ] && [ ! -e "$dir/go" ]; then
  trap ': > "$dir/term"; while [ ! -e "$dir/go" ]; do "$dir/sleep" 0.05; done; exit 0' TERM
  : > "$dir/ready"
  while :; do "$dir/sleep" 0.05; done
fi"#;

/// The answer does not wait for the old pipeline, and no import starts before the new one runs.
#[test]
fn a_new_markdown_folder_holds_the_server_until_the_pipeline_runs_again() {
    let rig = Rig::new();
    rig.also(SLOW_PIPELINE);
    let started = rig.start(&rig.config(Mode::Local));
    let core = &started.core;
    assert!(wait_until(|| rig.path("ready").exists()), "no pipeline");
    let dir = rig.path("other").display().to_string();
    assert_eq!(
        core.set_markdown_dir(rig.path("other")),
        Ok(Some(dir.clone()))
    );
    assert!(wait_until(|| rig.path("term").exists()), "no stop");
    assert!(core.jobs.server_use().hold_for_test().is_none(), "no guard");
    std::fs::write(rig.path("go"), "").unwrap();
    drop(hold_the_server(core));
    pipeline_called(&rig, |call| {
        call.contains(&format!("--markdown-dir jordi={dir}"))
    });
}

/// `action` stops a pipeline that is slow to end: no import starts meanwhile.
fn holds_the_server(action: impl FnOnce(&AppCore, &Rig) + Send) {
    let rig = Rig::new();
    rig.also(SLOW_PIPELINE);
    let started = rig.start(&rig.config(Mode::Local));
    let core = &*started.core;
    assert!(wait_until(|| rig.path("ready").exists()), "no pipeline");
    std::thread::scope(|s| {
        s.spawn(|| action(core, &rig));
        let stops = wait_until(|| rig.path("term").exists());
        let held = core.jobs.server_use().hold_for_test().is_none();
        std::fs::write(rig.path("go"), "").unwrap();
        assert!(stops, "no stop");
        assert!(held, "no guard");
    });
    // Over with the answer.
    assert!(core.jobs.server_use().hold_for_test().is_some());
}

#[test]
fn a_start_holds_the_server_until_it_is_through() {
    holds_the_server(|core, _| {
        core.start_processes().unwrap();
    });
}

#[test]
fn a_new_place_holds_the_server_until_the_children_run_again() {
    holds_the_server(|core, rig| {
        let place = Some(rig.path("elsewhere"));
        core.set_mode(Mode::Local, place, None, || {}).unwrap();
    });
}

#[test]
fn another_idle_time_starts_the_pipeline_again() {
    let rig = Rig::new();
    let started = running(&rig);
    let core = &started.core;
    assert!(core.set_model_idle(7).is_err());
    let saved = core.set_model_idle(15).unwrap();
    assert_eq!(saved.model_idle_minutes, 15);
    pipeline_called(&rig, |call| call.contains("--model-idle 15m"));
}

#[test]
fn a_markdown_folder_needs_an_account() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    assert_eq!(
        started.core.set_markdown_dir(rig.path("other")),
        Err(NEEDS_ACCOUNT.to_owned())
    );
}

#[test]
fn stop_and_start_answer_the_states_of_the_children() {
    let rig = Rig::new();
    let started = running(&rig);
    let core = &started.core;
    assert!(core.needs_quit_question());
    let states = core.stop_processes();
    assert_eq!(states.server, ChildState::Stopped);
    assert_eq!(states.pipeline, ChildState::Stopped);
    assert!(!core.needs_quit_question());
    let states = core.start_processes().unwrap();
    assert_ne!(states.server, ChildState::Stopped);
    assert_ne!(states.pipeline, ChildState::Stopped);
}

/// A search that waited for its thread while a newer one began runs no sidecar.
#[test]
fn only_the_newest_search_runs() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    let core = &started.core;
    let older = core.searches.begin();
    let newer = core.searches.begin();
    assert_eq!(core.notes_search(older, "plan", None), Ok(Vec::new()));
    assert_eq!(rig.called("pipeline search"), Vec::<String>::new());
    // The sidecar of the rig cannot search.
    let why = core.notes_search(newer, "plan", None).unwrap_err();
    assert!(why.starts_with(crate::search::NOT_SEARCHED), "{why}");
    assert_eq!(rig.called("pipeline search").len(), 1);
}

#[test]
fn the_library_keeps_what_the_window_shows_last() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    let core = &started.core;
    // The first binding forgets what was shown before it.
    assert!(
        wait_until(|| core.library.state().is_some()),
        "the library does not bind"
    );
    assert_eq!(core.library.shown(), (None, false));
    let listing = |path: &str, folders_only| ShownListing {
        path: path.to_owned(),
        folders_only,
    };
    core.library_shown(&[listing("NOTE/Note/", false), listing("NOTE", true)], true);
    let shown = vec![Key::new("NOTE", true), Key::new("NOTE/Note", false)];
    assert_eq!(core.library.shown(), (Some(shown), true));
    core.library_shown(&[], false);
    assert_eq!(core.library.shown(), (Some(Vec::new()), false));
}

#[test]
fn a_find_in_no_library_says_why() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    let why = started.core.library_find("plan", None).unwrap_err();
    let text = crate::library::LibraryState::NotSetUp.text().unwrap();
    assert_eq!(why, text);
    // The newest search says it too, an older one does not look.
    let older = started.core.searches.begin();
    let newer = started.core.searches.begin();
    let ended = |number| started.core.find_names(number, "plan", None).unwrap_err();
    assert_eq!(ended(older), crate::library::LibraryError::Changed);
    assert_eq!(ended(newer).to_string(), text);
}

#[test]
fn the_logs_are_the_last_lines_of_each_child() {
    let rig = Rig::new();
    rig.also(r#"[ "$1 $2" = "serve --data" ] && /usr/bin/seq 1 40"#);
    let started = rig.start(&rig.config(Mode::Local));
    let logs = || started.core.process_logs();
    assert!(wait_until(|| {
        logs().server.last().is_some_and(|l| l == "40")
    }));
    assert_eq!(logs().server.len(), LOG_SHOWN);
    assert_eq!(logs().pipeline, Vec::<String>::new());
}

#[test]
fn the_small_answers_read_the_config_and_keep_what_they_save() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    let core = &started.core;
    let info = core.mcp_info();
    assert_eq!(info.data_dir, rig.data().display().to_string());
    // The program the core was started with, not the one next to this test.
    assert_eq!(info.sidecar, rig.path("notedown").display().to_string());
    assert!(core.may_open(crate::links::ABOUT_LINKS[0]));
    assert!(!core.may_open("https://example.org"));
    let page = crate::links::ABOUT_LINKS[0];
    assert_eq!(core.open_own(page, str::to_owned).as_deref(), Some(page));
    let other = core.open_own("https://example.org", |_| panic!("it was opened"));
    assert!(other.is_none());
    core.check_done(42);
    assert_eq!(core.config.current().last_update_check_ms, Some(42));
    assert!(core.take_first_start());
    assert!(!core.take_first_start());
}

/// A config that cannot be saved still gets the setup (then at the next start too).
#[test]
fn a_first_start_that_is_not_saved_still_shows_the_setup() {
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::NotSet));
    std::fs::remove_dir_all(rig.config_dir()).unwrap();
    std::fs::write(rig.config_dir(), "").unwrap();
    assert!(started.core.take_first_start());
}

#[test]
fn the_switch_of_the_notifications_asks_the_deliverer_of_the_core() {
    let rig = Rig::new();
    let started = rig.start(&AppConfig {
        notifications: choices(false),
        ..rig.config(Mode::NotSet)
    });
    let answer = started.core.set_notifications(choices(true)).unwrap();
    assert!(answer.config.notifications.enabled);
    assert_eq!(answer.authorization, Authorization::Allowed);
    assert_eq!(rig.deliver.requests(), 1);
}

fn choices(enabled: bool) -> NotificationChoices {
    NotificationChoices {
        enabled,
        ..NotificationChoices::default()
    }
}

#[test]
fn turning_notifications_on_asks_and_a_denial_keeps_them_on() {
    let dir = tempfile::tempdir().unwrap();
    let state = ConfigState::load(dir.path().to_owned());
    let deliver = FakeDeliver::new(Authorization::Unknown, Authorization::Denied);
    let answer = apply_notifications(&state, &deliver, choices(true)).unwrap();
    assert!(answer.config.notifications.enabled);
    assert_eq!(answer.authorization, Authorization::Denied);
    assert_eq!(deliver.requests(), 1);
    assert_eq!(config::load(dir.path()).notifications, choices(true));
    let json = serde_json::to_value(&answer).unwrap();
    assert_eq!(json["authorization"], "denied");
    assert_eq!(json["config"]["notifications"]["enabled"], true);
}

#[test]
fn only_a_change_from_off_to_on_asks() {
    let dir = tempfile::tempdir().unwrap();
    let state = ConfigState::load(dir.path().to_owned());
    let deliver = FakeDeliver::new(Authorization::Allowed, Authorization::Allowed);
    // Off to off with one choice changed.
    let off = NotificationChoices {
        sync: false,
        ..choices(false)
    };
    let answer = apply_notifications(&state, &deliver, off).unwrap();
    assert_eq!(answer.config.notifications, off);
    assert_eq!(answer.authorization, Authorization::Allowed);
    assert_eq!(deliver.requests(), 0);
    // Off to on asks once.
    apply_notifications(&state, &deliver, choices(true)).unwrap();
    assert_eq!(deliver.requests(), 1);
    // On to on with one choice changed, then on to off: no question.
    let on = NotificationChoices {
        agent: false,
        ..choices(true)
    };
    let answer = apply_notifications(&state, &deliver, on).unwrap();
    assert_eq!(answer.config.notifications, on);
    apply_notifications(&state, &deliver, choices(false)).unwrap();
    assert_eq!(deliver.requests(), 1);
    assert_eq!(state.current().notifications, choices(false));
}

#[test]
fn notifications_not_saved_do_not_ask() {
    let dir = tempfile::tempdir().unwrap();
    let state = ConfigState::load_with(
        dir.path().to_owned(),
        Arc::new(|_: &Path, _: &AppConfig| Err(std::io::Error::other("disk full"))),
    );
    let deliver = FakeDeliver::new(Authorization::Unknown, Authorization::Allowed);
    assert!(apply_notifications(&state, &deliver, choices(true)).is_err());
    assert_eq!(deliver.requests(), 0);
    assert!(!state.current().notifications.enabled);
}

#[test]
fn the_log_shows_its_last_lines() {
    let lines: Vec<String> = (0..50).map(|i| i.to_string()).collect();
    let last = last_lines(lines, 3);
    assert_eq!(last, vec!["47", "48", "49"]);
    assert_eq!(last_lines(vec!["a".into()], 3), vec!["a"]);
}

/// A server that has one note, and a program that makes a PDF of it. With the file `slow` it never ends.
fn with_a_note(rig: &Rig) -> (Routed, Started) {
    let md5 = "5d41402abc4b2a76b9719d911017c592";
    let entry = format!(
        r#"{{"id":9,"path":"NOTE/Note/Plan.note","name":"Plan.note","kind":"file","size":5,"md5":"{md5}","mtimeMs":1,"writable":true}}"#
    );
    let look = || {
        (
            "GET /rest/v1/entries/9".to_owned(),
            Act::Answer(answer("200 OK", &entry)),
        )
    };
    let etag = format!("\"{md5}\"");
    let bytes = Act::Raw(file_answer("200 OK", &[("etag", &etag)], b"hello"));
    let file = ("GET /rest/v1/files/9".to_owned(), bytes);
    let server = Routed::start_with(vec![look(), look(), file], |_| {});
    rig.also(
        r#"if [ "$1" = render ]; then
  for last in "$@"; do
    if [ "$last" = --info ]; then echo '{"pages":[{"id":"P1"}]}'; exit 0; fi
  done
  if [ -e "$dir/slow" ]; then exec "$dir/sleep" 343; fi
  echo "%PDF-1.7" > "$last/a.pdf"; echo "$last/a.pdf"; exit 0
fi"#,
    );
    let config = AppConfig {
        server_url: Some(format!("http://127.0.0.1:{}", server.port)),
        ..rig.config(Mode::Remote)
    };
    let key = token_key(&config).unwrap();
    rig.tokens.set(&key, &Token::new("secret")).unwrap();
    let started = rig.start(&config);
    assert!(wait_until(|| {
        let state = started.core.library.state();
        state.is_some_and(|view| view.state == LibraryState::Ready)
    }));
    (server, started)
}

#[test]
fn a_pdf_is_saved_and_its_folder_is_kept() {
    let rig = Rig::new();
    let (_server, started) = with_a_note(&rig);
    let core = &started.core;
    let of = core.library.binding().generation;
    let gone = rig.path("gone").join("Plan.pdf");
    assert!(core.save_pdf(of, &Which::Id(9), &gone).is_err());
    assert_eq!(core.config.current().last_markdown_save_dir, None);
    let folder = rig.path("mine");
    std::fs::create_dir(&folder).unwrap();
    let target = folder.join("Plan.pdf");
    core.save_pdf(of, &Which::Id(9), &target).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"%PDF-1.7\n");
    let kept = core.config.current().last_markdown_save_dir;
    assert_eq!(kept.as_deref(), Some(&*folder));
}

#[test]
fn a_log_out_ends_a_pdf_that_is_made() {
    let rig = Rig::new();
    let (_server, started) = with_a_note(&rig);
    std::fs::write(rig.path("slow"), "").unwrap();
    let core = &started.core;
    let target = rig.path("Plan.pdf");
    let saving = {
        let (core, target) = (core.clone(), target.clone());
        let of = core.library.binding().generation;
        std::thread::spawn(move || core.save_pdf(of, &Which::Id(9), &target))
    };
    let runs = || runs_in(&rig.path(""), "sleep 343");
    assert!(wait_until(runs));
    // The window hides: the save goes on.
    core.set_visible(false, true, false, false);
    core.set_visible(false, false, false, false);
    assert!(runs() && !saving.is_finished());
    core.config.forget_login().unwrap();
    core.library.relogin();
    let ended = wait_until(|| saving.is_finished());
    kill_in(&rig.path(""));
    let saved = saving.join().unwrap();
    assert!(ended, "it still runs");
    assert_eq!(saved.unwrap_err(), CHANGED);
    assert!(!target.exists());
}

/// While an update takes the place of the app. Each start asks the same door, and a job that was let in counts
/// as running at once.
#[test]
fn no_job_starts_while_an_update_is_installed() {
    use crate::starts::INSTALLING;
    let rig = Rig::new();
    let started = rig.start(&rig.config(Mode::Remote));
    let core = &started.core;
    let refused = Err(INSTALLING.to_owned());
    core.refuse_jobs(true);
    let folder = rig.path("backup");
    assert_eq!(
        core.backup_start("http://127.0.0.1:1", &folder, false),
        refused
    );
    let before = core.config.current();
    assert_eq!(core.backup_new("http://127.0.0.1:1", &folder), refused);
    // Else the next one would go on with a backup that never began.
    assert_eq!(core.config.current(), before);
    let made = core.create_account("new", "me@example.org", password());
    assert_eq!(made.unwrap_err(), INSTALLING);
    let logged_in = core.log_in_and_connect("me@example.org", password());
    assert_eq!(logged_in.unwrap_err(), INSTALLING);
    assert_eq!(core.connect_pipeline(password()).unwrap_err(), INSTALLING);
    assert_eq!(core.import_dry_run(false, false), refused);
    assert_eq!(core.import_run(false, false, None), refused);
    assert_eq!(core.app_data_dry_run(true, false), refused);
    assert_eq!(core.app_data_run(true, false, None), refused);
    assert_eq!(core.pull_model(), refused);
    assert_eq!(core.start_hand(crate::hand::HandJob::Look), refused);
    assert!(core.may_start().is_err() && !core.is_working());
    core.refuse_jobs(false);
    // Now each has its own reason, or none.
    assert_ne!(core.import_dry_run(false, false), refused);
    let start = core.may_start().unwrap();
    assert!(core.is_working());
    drop(start);
}

/// All that the setup begins, each until its end. An update and Quit ask about it.
#[test]
fn each_job_of_the_setup_counts_as_running() {
    type Begin = fn(&AppCore, &Rig) -> Result<(), String>;
    let all: [(&str, Mode, Begin); 8] = [
        ("cloud backup-device", Mode::Local, |core, rig| {
            core.backup_new("http://127.0.0.1:1", &rig.path("new"))
        }),
        ("cloud import", Mode::Local, |core, _| {
            core.import_dry_run(false, false)
        }),
        ("cloud import", Mode::Local, |core, _| {
            core.import_run(false, false, None)
        }),
        ("cloud import-app-data", Mode::Local, |core, _| {
            core.app_data_dry_run(true, false)
        }),
        ("cloud import-app-data", Mode::Local, |core, _| {
            core.app_data_run(true, false, None)
        }),
        ("model pull", Mode::Local, |core, _| core.pull_model()),
        ("cloud account", Mode::Local, |core, _| {
            let made = core.create_account("new", "me@example.org", password());
            made.map(drop)
        }),
        ("connect http", Mode::Remote, |core, _| {
            core.connect_pipeline(password()).map(drop)
        }),
    ];
    for (n, (call, mode, begin)) in all.into_iter().enumerate() {
        let rig = Rig::new();
        rig.also(
            r#"case "$1 $2" in
  "cloud account"|"cloud backup-device"|"cloud import"|"cloud import-app-data"|"model pull"|"connect "*)
    exec "$dir/sleep" 351 ;;
esac"#,
        );
        let backup = rig.path("backup");
        std::fs::create_dir_all(&backup).unwrap();
        let time = rfc3339(now_ms() / 1000);
        let done = format!(r#"{{"time":"{time}","complete":true}}"#);
        std::fs::write(backup.join("backup.json"), done).unwrap();
        let mut config = rig.config(mode);
        config.email = Some("me@example.org".to_owned());
        config.setup.backup_dir = Some(backup);
        let started = rig.start(&config);
        started.first_start_is_over();
        let core = started.core.clone();
        assert!(!core.is_working(), "{n} {call}");
        let let_in = core.jobs_let_in();
        std::thread::scope(|scope| {
            let begins = scope.spawn(|| begin(&core, &rig));
            let runs = wait_until(|| !rig.called(call).is_empty());
            let works = core.is_working();
            let was_let_in = core.jobs_let_in() > let_in;
            kill_in(&rig.path(""));
            let answer = begins.join().unwrap();
            assert!(runs, "{n} {call}: {answer:?}");
            assert!(works && was_let_in, "{n} {call}");
        });
        assert!(wait_until(|| !core.is_working()), "{n} {call}");
    }
}
