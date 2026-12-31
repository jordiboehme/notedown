//! What the small window shows in every state. The names S12 to S33 are the ones of the feature list.

mod common;

use common::*;
use notedown_app_core::config::Mode;
use notedown_app_core::device_address::Addresses;
use notedown_app_core::process::ChildKind::{Pipeline, Server};
use notedown_app_core::status::{Attention, Connection, InWork, RESET_NOTE, Status};
use notedown_app_core::supervisor::ChildState;
use notedown_app_core::update::UpdateState;
use notedown_app_model::SettingsPage as Page;
use notedown_app_model::panel::{
    Action, Entry, Failed, Known, Mark, NewNotes, PanelView, Pause, QUIT_QUESTION, ready_version,
    view,
};
use notedown_app_model::time::LocalTime;

fn known<'a>(status: &'a Status, notes: &'a NewNotes) -> Known<'a> {
    Known {
        status: Some(status),
        address: None,
        update: None,
        notes,
        quit_asked: false,
        running: &[],
        failed: None,
    }
}

fn shown(status: &Status) -> PanelView {
    view(&known(status, &NewNotes::default()), NOW, &Utc)
}

fn with(change: impl FnOnce(&mut Status)) -> PanelView {
    let mut s = status();
    change(&mut s);
    shown(&s)
}

/// A number and its word stay in one line. Here it is easier to read with a normal space.
fn plain(text: &str) -> String {
    text.replace('\u{a0}', " ")
}

/// An entry in one line: its mark, its words, and its buttons.
fn said(entry: &Entry) -> String {
    let mark = match entry.mark {
        Mark::Fine => "+",
        Mark::Waits => "~",
        Mark::Problem => "!",
        Mark::Off => "o",
    };
    let mut line = format!("{mark} {}", entry.title);
    for part in [&entry.when, &entry.text].into_iter().flatten() {
        line += " | ";
        line += part;
    }
    for button in &entry.buttons {
        line += &format!(" [{}]", button.text);
    }
    plain(&line)
}

fn lines(view: &PanelView) -> Vec<String> {
    view.entries.iter().map(said).collect()
}

fn actions(view: &PanelView) -> Vec<Action> {
    let buttons = view.entries.iter().flat_map(|entry| &entry.buttons);
    buttons.map(|button| button.action.clone()).collect()
}

#[test]
fn s13_all_is_well() {
    let v = shown(&status());
    assert_eq!(lines(&v), ["+ All in sync | 4 min ago"]);
    assert_eq!(v.synced, None);
    assert!(v.library);
    assert_eq!(v.pause, Pause::Offered);
    // On another machine.
    let v = with(|s| {
        s.setup.mode = Mode::Remote;
        s.server.state = None;
        s.server.line = "Runs on https://notes.example".to_owned();
    });
    assert_eq!(lines(&v), ["+ All in sync | 4 min ago"]);
}

type Change = fn(&mut Status);

/// Every single thing that is not well takes "All in sync" away.
#[test]
fn s13_not_all_is_well() {
    let changes: [(&str, Change); 16] = [
        ("not set up", |s| *s = not_set_up()),
        ("no account", |s| s.setup.ready = false),
        ("reset", |s| s.setup.note = Some(RESET_NOTE.to_owned())),
        ("refused", token_refused),
        ("server", server_backoff),
        ("unreachable", unreachable),
        ("pipeline", pipeline_backoff),
        ("ocr", ocr_error),
        ("old", old_sync),
        ("stopped", |s| s.server.state = Some(ChildState::Stopped)),
        ("no device", |s| device(s, "No Supernote yet")),
        ("syncing", |s| s.device.syncing = true),
        ("paused", |s| paused(s, "OCR paused")),
        ("queued", |s| s.ocr.queued = 1),
        ("settles", |s| s.ocr.waiting = 1),
        ("no facts", |s| {
            s.ocr.facts = false;
            s.ocr.line = "Checking...".to_owned();
        }),
    ];
    for (name, change) in changes {
        let v = with(change);
        assert!(!v.entries.is_empty(), "{name} says nothing");
        assert!(v.entries.iter().all(|e| e.mark != Mark::Fine), "{name}");
    }
}

#[test]
fn s9_waits_for_the_first_status() {
    let notes = one_note();
    let mut k = known(&NOTHING, &notes);
    k.status = None;
    let v = view(&k, NOW, &Utc);
    assert_eq!(lines(&v), ["o Looking at the status..."]);
    assert!(v.library && v.notes.is_some());
    assert_eq!(v.pause, Pause::Off("Looking at the status..."));
}

static NOTHING: std::sync::LazyLock<Status> = std::sync::LazyLock::new(status);

#[test]
fn s14_the_server() {
    let stopped = |s: &mut Status, state: ChildState, line: &str| {
        s.server.state = Some(state);
        s.server.line = line.to_owned();
        device(s, "Waiting for the server");
    };
    let v = with(|s| stopped(s, ChildState::Starting, "Starting..."));
    assert_eq!(lines(&v), ["~ Server | Starting..."]);
    let v = with(|s| stopped(s, ChildState::Stopping, "Stopping..."));
    assert_eq!(lines(&v), ["~ Server | Stopping..."]);
    // Stop stops both, and that is said once.
    let v = with(|s| {
        stopped(s, ChildState::Stopped, "Stopped");
        s.pipeline.state = ChildState::Stopped;
        s.pipeline.line = "Stopped".to_owned();
    });
    assert_eq!(lines(&v), ["o Server | Stopped"]);
    // Another Notedown does the work of both, and the Supernote syncs with it.
    let v = with(|s| {
        s.server.state = Some(outside());
        s.server.line = OUTSIDE.to_owned();
        s.pipeline.state = outside();
        s.pipeline.line = OUTSIDE.to_owned();
        device(s, "No Supernote yet");
    });
    let server = "o Notedown runs outside the app | Stop it there, then press Start in Settings > \
                  Server. [Show Server]";
    assert_eq!(lines(&v), [server, "o Supernote | No Supernote yet"]);
    assert_eq!(actions(&v), [Action::OpenSettings(Some(Page::Server))]);
    // Only the OCR does.
    let v = with(|s| {
        s.pipeline.state = outside();
        s.pipeline.line = OUTSIDE.to_owned();
    });
    assert_eq!(lines(&v), [server]);

    // On another machine.
    let remote = |line: &str, connection| {
        with(|s| {
            s.setup.mode = Mode::Remote;
            s.server.state = None;
            s.server.line = line.to_owned();
            s.connection = connection;
            let device_line = match connection {
                Connection::Unknown => "Checking...",
                _ => "The server does not answer",
            };
            device(s, device_line);
        })
    };
    for (line, connection) in [
        (
            "https://notes.example does not answer",
            Connection::Unreachable,
        ),
        ("Checking https://notes.example...", Connection::Unknown),
        ("No server address yet", Connection::Unknown),
    ] {
        let v = remote(line, connection);
        assert_eq!(lines(&v), [format!("o Server | {line}")]);
    }
}

#[test]
fn s15_the_supernote() {
    for line in [
        "No Supernote yet",
        "Not synced yet",
        "Not logged in yet",
        "Checking...",
        // Not for long enough to be a problem.
        "The server does not answer",
        "The device status is not available: 500",
    ] {
        let v = with(|s| device(s, line));
        assert_eq!(lines(&v), [format!("o Supernote | {line}")]);
    }
    let v = with(|s| s.device.syncing = true);
    assert_eq!(lines(&v), ["~ Syncing now"]);
}

#[test]
fn s16_agents_that_are_behind() {
    let v = with(|s| s.agents = vec![agent("Codex", 0), agent("Claude", 3)]);
    // An agent with something to read is no problem.
    assert_eq!(lines(&v), ["+ All in sync | 4 min ago"]);
    assert_eq!(v.agents, ["Claude: 3\u{a0}notes behind"]);
    assert_eq!(v.more_agents, None);

    let mut many = agent("Many", 0);
    many.more = true;
    many.behind = "0+ notes behind".to_owned();
    let mut more = agent("More", 1_240);
    more.more = true;
    let v = with(|s| s.agents = vec![many, more, agent("Lots", 1_240)]);
    assert_eq!(
        v.agents,
        [
            "Many: More notes behind",
            "More: 1,240+\u{a0}notes behind",
            "Lots: 1,240\u{a0}notes behind"
        ]
    );

    let of = |n: usize| with(|s| s.agents = (1..=n).map(|i| agent(&format!("A{i}"), 1)).collect());
    assert_eq!((of(3).agents.len(), of(3).more_agents), (3, None));
    let v = of(4);
    assert_eq!(v.agents.last().unwrap(), "A3: 1\u{a0}note behind");
    assert_eq!(v.more_agents.unwrap(), "1\u{a0}more agent is behind");
    assert_eq!(of(6).more_agents.unwrap(), "3\u{a0}more agents are behind");
}

#[test]
fn s17_the_ocr() {
    let ocr = |queued, pending, waiting, line: &str| {
        with(|s| {
            (s.ocr.queued, s.ocr.pending, s.ocr.waiting) = (queued, pending, waiting);
            s.ocr.line = line.to_owned();
        })
    };
    // The words come from the numbers, so that every number looks the same.
    for (queued, pending, waiting, line) in [
        (3, 1, 0, "~ 4 pages waiting"),
        (1, 0, 5, "~ 1 page waiting"),
        (1_200, 40, 0, "~ 1,240 pages waiting"),
        (0, 0, 1, "~ 1 page waits for the note to settle"),
        (0, 0, 1_240, "~ 1,240 pages wait for the note to settle"),
    ] {
        let v = ocr(queued, pending, waiting, "other words");
        assert_eq!(lines(&v), [line]);
        // The last sync is still good to know.
        let synced = v.synced.as_deref().map(plain);
        assert_eq!(synced.as_deref(), Some("Supernote synced 4 min ago"));
    }

    let work = |queued, pending| {
        with(|s| {
            (s.ocr.queued, s.ocr.pending) = (queued, pending);
            s.ocr.line = "pages waiting".to_owned();
            s.ocr.in_work = Some(InWork {
                note: "Meeting".to_owned(),
                page: 2,
                pages: 5,
                ..InWork::default()
            });
        })
    };
    let v = work(1_200, 4);
    assert_eq!(lines(&v), ["~ Reading 1,204 pages | Meeting, page 2 of 5"]);
    assert_eq!(
        lines(&work(1, 0)),
        ["~ Reading 1 page | Meeting, page 2 of 5"]
    );
    assert_eq!(
        lines(&work(0, 0)),
        ["~ Reading 1 page | Meeting, page 2 of 5"]
    );

    // Without an answer of the pipeline.
    let why = "OCR status is not available: timeout";
    let v = with(|s| {
        s.ocr.facts = false;
        s.ocr.line = why.to_owned();
    });
    assert_eq!(lines(&v), [format!("o OCR | {why}")]);
    let v = with(|s| {
        s.pipeline.state = ChildState::NotConnected;
        s.ocr.facts = false;
        s.ocr.line = "Not connected yet".to_owned();
    });
    assert_eq!(lines(&v), ["o OCR | Not connected yet"]);
    // The pipeline does not run: the page it had in work does not count.
    let v = with(|s| {
        s.pipeline.state = ChildState::Starting;
        s.pipeline.line = "Starting...".to_owned();
        s.ocr.in_work = Some(InWork::default());
    });
    assert_eq!(lines(&v), ["~ OCR | Starting..."]);
    // At the start both are asked, and that is said once.
    let v = with(|s| {
        device(s, "Checking...");
        s.ocr.facts = false;
        s.ocr.line = "Checking...".to_owned();
    });
    assert_eq!(lines(&v), ["o Supernote | Checking..."]);
    // Both work.
    let v = with(|s| {
        s.device.syncing = true;
        s.ocr.queued = 2;
        s.ocr.line = "2 pages waiting".to_owned();
    });
    assert_eq!(lines(&v), ["~ Syncing now", "~ 2 pages waiting"]);
}

/// The words of the core. Its own test holds them.
const REFUSED: &str =
    "The server no longer accepts the OCR's login. Connect again in Notedown Settings > OCR.";

#[test]
fn s18_each_problem_has_its_buttons() {
    type Case = (Change, String, Vec<Action>);
    let settings = |page| Action::OpenSettings(Some(page));
    let cases: [Case; 7] = [
        (
            token_refused,
            "! The server refused the login [Log In]".to_owned(),
            vec![settings(Page::Account)],
        ),
        (
            server_backoff,
            format!("! The server has stopped | {BACKOFF} [Try Again]"),
            vec![Action::TryAgain(Server)],
        ),
        (
            unreachable,
            "! The server does not answer [Check Again] [Show Server]".to_owned(),
            vec![Action::CheckAgain, settings(Page::Server)],
        ),
        (
            pipeline_backoff,
            format!("! The OCR has stopped | {BACKOFF} [Try Again]"),
            vec![Action::TryAgain(Pipeline)],
        ),
        (
            ocr_error,
            "! The last OCR pass failed | 3 min ago | no model [Show OCR]".to_owned(),
            vec![settings(Page::Ocr)],
        ),
        (
            |s| {
                ocr_error(s);
                s.ocr.token_refused = true;
                s.ocr.line = REFUSED.to_owned();
            },
            "! The server no longer accepts the OCR's login | 3 min ago | Connect again in \
             Notedown Settings > OCR. [Connect Again]"
                .to_owned(),
            vec![settings(Page::Ocr)],
        ),
        (
            old_sync,
            "! No sync for 9 days [Show Supernote]".to_owned(),
            vec![settings(Page::Supernote)],
        ),
    ];
    for (change, line, wanted) in cases {
        let v = with(change);
        assert_eq!(lines(&v), [line]);
        assert_eq!(actions(&v), wanted);
    }
}

#[test]
fn s18_problems_stand_by_rank() {
    // All six at once, in the wrong order. The core never says that, but the rank must hold.
    let v = with(|s| {
        old_sync(s);
        ocr_error(s);
        pipeline_backoff(s);
        unreachable(s);
        server_backoff(s);
        token_refused(s);
    });
    let ids: Vec<_> = v.entries.iter().map(|e| e.id).collect();
    assert_eq!(
        ids,
        [
            "token refused",
            "server stopped",
            "server silent",
            "ocr stopped",
            "ocr failed",
            "old sync"
        ]
    );
    // Two at once, and the sync below them. Each has the words of its own part.
    let v = with(|s| {
        ocr_error(s);
        pipeline_backoff(s);
    });
    assert_eq!(
        lines(&v),
        [
            format!("! The OCR has stopped | {BACKOFF} [Try Again]"),
            "! The last OCR pass failed | 3 min ago | no model [Show OCR]".to_owned(),
        ]
    );
    assert_eq!(v.synced.as_deref(), Some("Supernote synced 4\u{a0}min ago"));
}

#[test]
fn a_problem_stands_above_what_works() {
    let v = with(|s| {
        old_sync(s);
        s.device.syncing = true;
        s.ocr.queued = 2;
        s.ocr.line = "2 pages waiting".to_owned();
    });
    assert_eq!(
        lines(&v),
        [
            "! No sync for 9 days [Show Supernote]",
            "~ Syncing now",
            "~ 2 pages waiting"
        ]
    );
    // The problem says it already.
    assert_eq!(v.synced, None);
    assert_eq!(with(old_sync).synced, None);
    assert_eq!(with(unreachable).synced, None);
}

#[test]
fn s20_paused() {
    let v = with(|s| {
        paused(s, "OCR paused until 14:32");
        s.ocr.queued = 3;
    });
    assert_eq!(lines(&v), ["o OCR paused until 14:32 [Resume]"]);
    assert_eq!(v.paused(), Some("OCR paused until 14:32"));
    assert_eq!(with(|_| ()).paused(), None);
    assert_eq!(v.synced.as_deref(), Some("Supernote synced 4\u{a0}min ago"));
    assert_eq!(actions(&v), [Action::ResumeOcr]);
    assert_eq!(v.pause, Pause::Hidden);
    let v = with(|s| paused(s, "OCR paused"));
    assert_eq!(lines(&v), ["o OCR paused [Resume]"]);
    // Right after the pause the pipeline still runs, and it says so.
    let v = with(|s| {
        paused(s, "OCR paused");
        s.pipeline.state = running();
    });
    assert_eq!(lines(&v), ["o OCR paused [Resume]"]);
}

#[test]
fn s21_the_settings_were_reset() {
    let v = with(|s| {
        s.setup.note = Some(RESET_NOTE.to_owned());
        pipeline_backoff(s);
    });
    let note = "~ The settings file could not be read | It was set aside and the \
                settings were reset. [OK]";
    let problem = format!("! The OCR has stopped | {BACKOFF} [Try Again]");
    assert_eq!(lines(&v), [note, &problem]);
    assert_eq!(actions(&v)[0], Action::DismissReset);
    // Alone it leaves the last sync below.
    let v = with(|s| s.setup.note = Some(RESET_NOTE.to_owned()));
    assert_eq!(lines(&v), [note]);
    assert_eq!(v.synced.as_deref(), Some("Supernote synced 4\u{a0}min ago"));
    let mut s = not_set_up();
    s.setup.note = Some(RESET_NOTE.to_owned());
    assert_eq!(lines(&shown(&s)).len(), 2);
    assert_eq!(lines(&shown(&s))[0], note);
}

#[test]
fn s22_not_set_up() {
    let mut no_account = status();
    no_account.setup.ready = false;
    no_account.setup.line = Some("Notedown has no account yet".to_owned());
    no_account.agents = vec![agent("Claude", 3)];
    server_backoff(&mut no_account);
    let notes = one_note();
    for (s, line) in [
        // The title and the button say it all.
        (not_set_up(), "o Set up Notedown [Set up]"),
        (
            no_account,
            "o Set up Notedown | Notedown has no account yet [Set up]",
        ),
    ] {
        let mut k = known(&s, &notes);
        k.update = Some("0.5.0");
        let v = view(&k, NOW, &Utc);
        assert_eq!(lines(&v), [line]);
        assert_eq!(actions(&v), [Action::OpenSettings(Some(Page::Setup))]);
        assert!(v.notes.is_none() && v.update.is_none() && v.agents.is_empty());
        assert!(!v.library && v.synced.is_none());
        assert_eq!(v.pause, Pause::Hidden);
    }
}

#[test]
fn s23_an_update_is_ready() {
    let notes = NewNotes::default();
    let s = status();
    let mut k = known(&s, &notes);
    k.update = Some("0.5.0");
    let v = view(&k, NOW, &Utc);
    assert_eq!(v.update.as_deref(), Some("Notedown 0.5.0 is ready"));
    assert_eq!(lines(&v), ["+ All in sync | 4 min ago"]);

    let version = |v: &str| v.to_owned();
    let found = UpdateState::Found {
        version: version("0.5.1"),
        notes: None,
    };
    let failed = UpdateState::InstallFailed {
        version: version("0.5.1"),
        reason: String::new(),
    };
    let installing = UpdateState::Installing {
        version: version("0.5.1"),
    };
    let loads = UpdateState::Downloading {
        version: version("0.5.1"),
        done: 1,
        total: None,
    };
    let asks = UpdateState::Asks {
        version: version("0.5.1"),
    };
    let not_writable = UpdateState::NotWritable {
        version: version("0.5.1"),
        reason: String::new(),
    };
    let no_answer = UpdateState::Failed {
        reason: String::new(),
    };
    for (state, wanted) in [
        (found, Some("0.5.1")),
        (failed, Some("0.5.1")),
        (installing, None),
        (loads, None),
        // The line leads to the question, and to the reason.
        (asks, Some("0.5.1")),
        (not_writable, Some("0.5.1")),
        (UpdateState::UpToDate, None),
        (UpdateState::Idle, Some("0.5.0")),
        // The check of each day does not make the line come and go.
        (UpdateState::Checking, Some("0.5.0")),
        (no_answer, Some("0.5.0")),
    ] {
        assert_eq!(ready_version(&state, Some("0.5.0")), wanted, "{state:?}");
    }
    assert_eq!(ready_version(&UpdateState::Idle, None), None);
}

#[test]
fn s25_the_quit_question() {
    assert_eq!(
        QUIT_QUESTION,
        "The Supernote cannot sync while Notedown is not running. Quit anyway?"
    );
    let notes = one_note();
    let s = status();
    let mut k = known(&s, &notes);
    assert!(!view(&k, NOW, &Utc).quit_asked);
    k.quit_asked = true;
    let v = view(&k, NOW, &Utc);
    assert!(v.quit_asked);
    // The rest stays below.
    assert_eq!(lines(&v), ["+ All in sync | 4 min ago"]);
    assert!(v.notes.is_some());
}

fn one_note() -> NewNotes {
    NewNotes::read(
        &all_read(&[note("Garden plan", "NOTE/Note/Home/Garden plan.note", NOW)]),
        |_| None,
    )
}

fn notes_part(notes: &NewNotes) -> Option<notedown_app_model::panel::NotesPart> {
    view(&known(&status(), notes), NOW, &Utc).notes
}

#[test]
fn s27_new_notes() {
    let all = [
        note(
            "Garden plan",
            "NOTE/Note/Home/Garden plan.note",
            NOW - 4 * MINUTE,
        ),
        note("Ideas", "NOTE/Note/Work/2026/Ideas.note", NOW - DAY),
        note("Top", "NOTE/Note/Top.note", NOW - 30 * DAY),
        note("Loose", "Loose.note", NOW),
        note("Other", "DOCUMENT/Document/a/Other.note", NOW),
        note("Sixth", "NOTE/Note/Sixth.note", NOW),
    ];
    let mut asked = Vec::new();
    let notes = NewNotes::read(&all_read(&all), |path| {
        asked.push(path.to_owned());
        (asked.len() == 1).then(|| "\nTwo  raised beds\n \nTomatoes\n".to_owned())
    });
    // Only the ones that show cost a read.
    assert_eq!(asked.len(), 5);
    assert_eq!(notes.more, 1);
    let part = notes_part(&notes).unwrap();
    let rows: Vec<_> = part
        .rows
        .iter()
        .map(|r| (r.title.as_str(), r.folder.as_str(), r.when.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Garden plan", "Home", "14:02"),
            ("Ideas", "Work / 2026", "Yesterday"),
            ("Top", "", "day 20770"),
            ("Loose", "", "14:06"),
            ("Other", "Document / a", "14:06"),
        ]
    );
    // The whole path is there for the tooltip.
    let places: Vec<_> = part.rows.iter().map(|r| r.place.as_str()).collect();
    assert_eq!(
        places,
        [
            "Note / Home / Garden plan",
            "Note / Work / 2026 / Ideas",
            "Note / Top",
            "Loose",
            "Document / a / Other",
        ]
    );
    let text = part.rows[0].text.as_ref().unwrap();
    assert_eq!(text.as_str(), "Two raised beds \u{b7} Tomatoes");
    assert_eq!(part.rows[1].text, None);
    assert_eq!(part.rows[0].path, "NOTE/Note/Home/Garden plan.note");
    assert_eq!(part.more.as_deref(), Some("1\u{a0}more"));
    // Nothing new, nothing shown.
    assert_eq!(notes_part(&NewNotes::read(&all_read(&[]), |_| None)), None);
}

#[test]
fn a_folder_that_only_starts_like_one_of_the_device() {
    let all = [
        note("x", "NOTE/Notebook/x.note", NOW),
        note("x", "EXPORT/Note/x.note", NOW),
    ];
    let part = notes_part(&NewNotes::read(&all_read(&all), |_| None)).unwrap();
    assert_eq!(part.rows[0].folder, "NOTE / Notebook");
    // Only the folder of the notes is left out, not each one with its name.
    assert_eq!(part.rows[1].folder, "Export / Note");
}

#[test]
fn an_ocr_that_failed_and_goes_on() {
    let v = with(|s| {
        ocr_error(s);
        s.ocr.queued = 2;
    });
    assert_eq!(v.entries.len(), 1);
    let v = with(|s| {
        ocr_error(s);
        s.ocr.queued = 2;
        s.ocr.in_work = Some(InWork {
            note: "Plan".to_owned(),
            page: 1,
            pages: 3,
            ..InWork::default()
        });
    });
    assert_eq!(lines(&v)[1], "~ Reading 2 pages | Plan, page 1 of 3");
}

#[test]
fn s28_n_more() {
    let of = |n: u64| {
        let all: Vec<_> = (0..n)
            .map(|i| note(&i.to_string(), "a.note", NOW))
            .collect();
        notes_part(&NewNotes::read(&all_read(&all), |_| None)).unwrap()
    };
    assert_eq!((of(5).rows.len(), of(5).more), (5, None));
    assert_eq!(of(1_209).more.as_deref(), Some("1,204\u{a0}more"));
}

/// The notes that could be read are there, and beside them why some are missing.
#[test]
fn some_new_notes_cannot_be_read() {
    let mut read = all_read(&[note("Plan", "NOTE/Note/Plan.note", NOW)]);
    read.not_read = Some("Some notes could not be read.".to_owned());
    let notes = NewNotes::read(&read, |_| None);
    let s = status();
    let v = view(&known(&s, &notes), NOW, &Utc);
    assert_eq!(lines(&v), ["! Some notes could not be read [Try Again]"]);
    assert_eq!(v.notes.unwrap().rows[0].title, "Plan");
    // The next read has them all.
    read.not_read = None;
    let notes = NewNotes::read(&read, |_| None);
    let v = view(&known(&s, &notes), NOW, &Utc);
    assert!(lines(&v)[0].contains("All in sync"), "{:?}", lines(&v));
}

#[test]
fn the_new_notes_cannot_be_read() {
    let s = status();
    let why = "The notes could not be read.";
    let none = NewNotes::default().read_failed(why);
    let v = view(&known(&s, &none), NOW, &Utc);
    // Not everything is well, so nothing says so.
    assert_eq!(lines(&v), ["! The notes could not be read [Try Again]"]);
    assert_eq!(actions(&v), [Action::ReadNotes]);
    assert_eq!(v.synced.as_deref(), Some("Supernote synced 4\u{a0}min ago"));
    assert_eq!(v.notes, None);
    // The last list stays.
    let notes = one_note().read_failed(why);
    assert_eq!(notes_part(&notes).unwrap().rows.len(), 1);
    let mut k = known(&s, &notes);
    k.running = &[Action::ReadNotes];
    let v = view(&k, NOW, &Utc);
    let button = &v.entries[0].buttons[0];
    assert_eq!((button.busy, button.busy_text), (true, "Reading"));

    // It says what the core said.
    for (why, line) in [
        (
            "Notedown could not read which notes you have seen.",
            "! Notedown could not read which notes you have seen [Try Again]",
        ),
        (
            "The disk is gone. Connect it.",
            "! The disk is gone | Connect it. [Try Again]",
        ),
        (" ", "! The notes could not be read [Try Again]"),
    ] {
        let notes = NewNotes::default().read_failed(why);
        assert_eq!(lines(&view(&known(&s, &notes), NOW, &Utc)), [line]);
    }

    // Below the problems that can be the reason, above what works.
    let mut s = status();
    server_backoff(&mut s);
    s.ocr.queued = 2;
    let ids: Vec<_> = view(&known(&s, &none), NOW, &Utc)
        .entries
        .iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(ids, ["server stopped", "notes not read", "waiting"]);
    // Before the first status, too, but not before the setup.
    let mut k = known(&s, &none);
    k.status = None;
    assert_eq!(view(&k, NOW, &Utc).entries[0].id, "notes not read");
    let s = not_set_up();
    assert_eq!(view(&known(&s, &none), NOW, &Utc).entries.len(), 1);
}

/// The core says it only after 7 days. When the clock was set back since, it is still so.
#[test]
fn an_old_sync_is_at_least_a_week_old() {
    for (days, line) in [
        (0, "! No sync for 7 days [Show Supernote]"),
        (1, "! No sync for 7 days [Show Supernote]"),
        (7, "! No sync for 7 days [Show Supernote]"),
        (8, "! No sync for 8 days [Show Supernote]"),
        (1_240, "! No sync for 1,240 days [Show Supernote]"),
    ] {
        let mut s = status();
        old_sync(&mut s);
        s.device.last_sync_ms = Some(NOW - days * DAY);
        let v = shown(&s);
        assert_eq!(lines(&v), [line]);
        let next = NOW + (days.max(7) - days + 1) * DAY;
        assert_eq!(v.next_change_ms, Some(next));
        // The OCR failed 3 min ago, and that changes first.
        ocr_error(&mut s);
        assert_eq!(shown(&s).next_change_ms, Some(NOW + MINUTE));
    }
}

#[test]
fn a_reason_without_words_is_no_empty_line() {
    let v = with(|s| {
        ocr_error(s);
        s.ocr.last_error.as_mut().unwrap().text = " \n".to_owned();
        s.ocr.line = "The last OCR pass failed:  ".to_owned();
    });
    assert_eq!(v.entries[0].text, None);
    // The words of the error, not a part cut off a sentence.
    let v = with(|s| {
        ocr_error(s);
        s.ocr.line = "Other words".to_owned();
    });
    assert_eq!(v.entries[0].text.as_deref(), Some("no model"));

    let mut s = status();
    pipeline_backoff(&mut s);
    let notes = NewNotes::default();
    let failed = Failed {
        action: Action::TryAgain(Pipeline),
        reason: " ".to_owned(),
    };
    let mut k = known(&s, &notes);
    k.failed = Some(&failed);
    let v = view(&k, NOW, &Utc);
    // Without a reason the failure is still told.
    assert_eq!(v.entries[0].failed, None);
    assert_eq!(lines(&v)[1], "! That did not work");
}

/// The line of a server on another machine has its address, so it is not the same again.
#[test]
fn a_silent_server_elsewhere_says_where_it_is() {
    let v = with(|s| {
        unreachable(s);
        s.setup.mode = Mode::Remote;
        s.server.state = None;
        s.server.line = "http://nas.local:8080 does not answer".to_owned();
    });
    let text = v.entries[0].text.as_deref();
    assert_eq!(text, Some("http://nas.local:8080 does not answer"));
}

/// What VoiceOver reads out when it changes.
#[test]
fn the_live_text_says_what_is_new() {
    let notes = NewNotes::default();
    let live = |s: &Status, failed: Option<&Failed>, now| {
        let mut k = known(s, &notes);
        k.failed = failed;
        view(&k, now, &Utc).live
    };
    let fine = live(&status(), None, NOW);
    assert_eq!(fine, "Notedown: All in sync");
    // Time that passes is nothing new.
    assert_eq!(live(&status(), None, NOW + HOUR), fine);
    let mut s = status();
    old_sync(&mut s);
    for days in 0..3 {
        let said = live(&s, None, NOW + days * DAY);
        assert_eq!(said, "Notedown: No sync for days");
    }
    let mut s = status();
    paused(&mut s, "OCR paused until 14:32");
    assert_eq!(live(&s, None, NOW), "Notedown: OCR paused");
    let mut s = status();
    pipeline_backoff(&mut s);
    assert_eq!(live(&s, None, NOW), "Notedown: The OCR has stopped");
    let mut failed = Failed {
        action: Action::TryAgain(Pipeline),
        reason: "The import uses the server.".to_owned(),
    };
    assert_eq!(
        live(&s, Some(&failed), NOW),
        "Notedown: The OCR has stopped. The import uses the server."
    );
    // A failure with a line of its own.
    failed.action = Action::PauseMenu;
    assert_eq!(
        live(&s, Some(&failed), NOW),
        "Notedown: The OCR has stopped. The OCR was not paused. The import uses the server."
    );
    assert_eq!(
        live(&status(), Some(&failed), NOW),
        "Notedown: The OCR was not paused. The import uses the server."
    );
    // Each page that is read would be too much.
    for queued in [2, 3] {
        let mut s = status();
        s.ocr.queued = queued;
        assert_eq!(live(&s, None, NOW), "Notedown: Pages are waiting");
        s.ocr.in_work = Some(InWork::default());
        assert_eq!(live(&s, None, NOW), "Notedown: Reading pages");
    }
}

/// "12" at the end of a line and "notes" in the next one is hard to read.
#[test]
fn a_number_stays_with_its_word() {
    let mut s = status();
    old_sync(&mut s);
    ocr_error(&mut s);
    s.ocr.queued = 12;
    s.ocr.in_work = Some(InWork::default());
    s.agents = (0..5).map(|_| agent("A", 12)).collect();
    let all: Vec<_> = (0..9)
        .map(|i| note(&i.to_string(), "a.note", NOW))
        .collect();
    let notes = NewNotes::read(&all_read(&all), |_| None);
    let v = view(&known(&s, &notes), NOW, &Utc);
    let mut found = 0;
    for text in v.texts() {
        found += text.matches('\u{a0}').count();
        for (at, _) in text.match_indices(' ') {
            let digit = text[..at].ends_with(|c: char| c.is_ascii_digit());
            assert!(!digit || text.contains(", page "), "{text}");
        }
    }
    // Two problems, the pages, three agents, more agents and more notes.
    assert_eq!(found, 8);
}

#[test]
fn s30_when_a_pause_is_offered() {
    let v = with(|s| s.pipeline.state = ChildState::NotConnected);
    assert_eq!(v.pause, Pause::Off("The OCR is not connected yet"));
    let v = with(|s| s.pipeline.state = outside());
    assert_eq!(v.pause, Pause::Off("Notedown runs outside the app"));
    for state in [ChildState::Stopped, ChildState::Starting, backoff()] {
        let v = with(|s| s.pipeline.state = state);
        assert_eq!(v.pause, Pause::Offered);
    }
}

#[test]
fn s33_a_failure_stands_at_its_line() {
    let notes = NewNotes::default();
    let mut s = status();
    server_backoff(&mut s);
    pipeline_backoff(&mut s);
    let fail = |action| Failed {
        action,
        reason: "The import\nuses the server.".to_owned(),
    };
    let failed = fail(Action::TryAgain(Pipeline));
    let mut k = known(&s, &notes);
    k.failed = Some(&failed);
    let v = view(&k, NOW, &Utc);
    assert_eq!(v.entries.len(), 2);
    assert_eq!(v.entries[0].failed, None);
    let reason = v.entries[1].failed.as_deref();
    assert_eq!(reason, Some("The import uses the server."));

    // Without a line of its own it gets one, below the problems.
    for (action, title) in [
        (Action::PauseMenu, "! The OCR was not paused"),
        (Action::OpenLibrary, "! That did not work"),
    ] {
        let failed = fail(action);
        let mut k = known(&s, &notes);
        k.failed = Some(&failed);
        let v = view(&k, NOW, &Utc);
        let line = format!("{title} | The import uses the server.");
        assert_eq!(lines(&v)[2], line);
        let mut calm = known(&NOTHING, &notes);
        calm.failed = Some(&failed);
        assert_eq!(lines(&view(&calm, NOW, &Utc)), [line]);
    }
    // It never stands above the note about the settings.
    let mut s = status();
    s.setup.note = Some(RESET_NOTE.to_owned());
    let failed = fail(Action::PauseMenu);
    let mut k = known(&s, &notes);
    k.failed = Some(&failed);
    let v = view(&k, NOW, &Utc);
    assert_eq!((v.entries[0].id, v.entries[1].id), ("reset", "failed"));
    // The problem went away, and its failure with it.
    for action in [
        Action::TryAgain(Pipeline),
        Action::CheckAgain,
        Action::ResumeOcr,
        Action::DismissReset,
        Action::ReadNotes,
    ] {
        let failed = fail(action);
        let mut calm = known(&NOTHING, &notes);
        calm.failed = Some(&failed);
        let v = view(&calm, NOW, &Utc);
        assert_eq!(lines(&v), ["+ All in sync | 4 min ago"]);
    }
}

#[test]
fn a_running_action_makes_its_button_busy() {
    let notes = NewNotes::default();
    let mut s = status();
    server_backoff(&mut s);
    pipeline_backoff(&mut s);
    let running = [Action::TryAgain(Server)];
    let mut k = known(&s, &notes);
    k.running = &running;
    let v = view(&k, NOW, &Utc);
    let busy: Vec<_> = v.entries.iter().map(|e| e.buttons[0].busy).collect();
    assert_eq!(busy, [true, false]);
    assert_eq!(v.entries[0].buttons[0].busy_text, "Starting");
}

#[test]
fn long_and_hostile_texts_get_short() {
    let long = "x\u{202e}\n".repeat(500_000);
    let mut s = status();
    s.pipeline.line = long.clone();
    s.pipeline.state = backoff();
    s.attention = vec![Attention::PipelineBackoff];
    s.agents = vec![agent(&long, 2)];
    let summary = note(
        &long,
        &format!("NOTE/Note/{}/a.note", long.replace('\n', "/")),
        NOW,
    );
    let notes = NewNotes::read(&all_read(&[summary]), |_| Some(long.clone()));
    let mut k = known(&s, &notes);
    k.update = Some(&long);
    let v = view(&k, NOW, &Utc);
    // The path is kept as it is, it says which note to open.
    let mut texts = 0;
    for text in v.texts() {
        texts += 1;
        assert!(
            text.chars().count() < 500,
            "{} letters",
            text.chars().count()
        );
        assert!(!text.contains(['\n', '\u{202e}']));
    }
    assert!(texts >= 10, "{texts}");
    assert!(v.agents[0].ends_with(": 2\u{a0}notes behind"));
}

/// The caller looks for the letters of all of them before the window draws.
#[test]
fn the_texts_are_all_there() {
    let mut s = status();
    s.agents = (0..5).map(|_| agent("agent", 1)).collect();
    s.setup.note = Some("reset.".to_owned());
    ocr_error(&mut s);
    let failed = Failed {
        action: Action::PauseMenu,
        reason: "reason".to_owned(),
    };
    let notes = [note("title", "NOTE/Note/folder/a.note", NOW)];
    let notes = NewNotes::read(&all_read(&notes), |_| Some("words".to_owned()));
    let mut k = known(&s, &notes);
    k.failed = Some(&failed);
    k.update = Some("9.9.9");
    let v = view(&k, NOW, &Utc);
    let texts: Vec<_> = v.texts().collect();
    for wanted in [
        "reset",
        "The last OCR pass failed",
        "3\u{a0}min ago",
        "no model",
        "reason",
        "Supernote synced 4\u{a0}min ago",
        "agent: 1\u{a0}note behind",
        "Notedown 9.9.9 is ready",
        "title",
        "folder",
        "Note / folder / title",
        "words",
        "14:06",
    ] {
        assert!(texts.contains(&wanted), "{wanted}");
    }
}

#[test]
fn handwriting_is_not_in_debug() {
    let all = [note("Plan", "a.note", NOW)];
    let notes = NewNotes::read(&all_read(&all), |_| Some("my secret".to_owned()));
    let s = status();
    let v = view(&known(&s, &notes), NOW, &Utc);
    let debug = format!("{notes:?} {v:?} {:?}", known(&s, &notes));
    assert!(!debug.contains("secret"), "{debug}");
    assert!(v.texts().any(|text| text == "my secret"));
}

/// At `next_change_ms` something reads differently, and one ms before it nothing does.
#[test]
fn the_window_sleeps_until_the_next_change() {
    let words = |k: &Known<'_>, now| {
        let v = view(k, now, &Utc);
        v.texts().map(str::to_owned).collect::<Vec<_>>()
    };
    let check = |s: &Status, notes: &NewNotes| {
        let k = known(s, notes);
        let mut now = NOW;
        for _ in 0..300 {
            let Some(next) = view(&k, now, &Utc).next_change_ms else {
                return now;
            };
            assert!(next > now);
            assert_eq!(words(&k, next - 1), words(&k, now));
            assert_ne!(words(&k, next), words(&k, now));
            now = next;
        }
        now
    };
    let none = NewNotes::default();
    let next = |s: &Status, notes: &NewNotes| view(&known(s, notes), NOW, &Utc).next_change_ms;

    let s = status();
    assert_eq!(next(&s, &none), Some(NOW + MINUTE));
    check(&s, &none);
    // The time of the notes changes at midnight only.
    let mut syncing = status();
    syncing.device.syncing = true;
    assert_eq!(next(&syncing, &one_note()), Some(20_801 * DAY));
    assert_eq!(next(&syncing, &none), None);
    check(&syncing, &one_note());
    let mut s = status();
    ocr_error(&mut s);
    check(&s, &one_note());
    let mut s = status();
    old_sync(&mut s);
    assert_eq!(next(&s, &none), Some(NOW + DAY - HOUR));
    check(&s, &none);
    assert_eq!(next(&not_set_up(), &one_note()), None);
}

#[test]
fn no_long_dashes() {
    for change in [
        token_refused,
        unreachable,
        ocr_error,
        old_sync,
        server_backoff,
    ] {
        let v = with(change);
        let words = format!("{v:?}{QUIT_QUESTION}");
        assert!(!words.contains(['\u{2013}', '\u{2014}']), "{words}");
    }
    assert_eq!(Utc.midnight(NOW, 0), 20_800 * DAY);
}

fn with_address(known_address: &Addresses, change: impl FnOnce(&mut Status)) -> PanelView {
    let mut status = status();
    change(&mut status);
    let notes = NewNotes::default();
    let known = Known {
        address: Some(known_address),
        ..known(&status, &notes)
    };
    view(&known, NOW, &Utc)
}

/// Nobody knows whether this is the own network, so it is a hint and stands below what is really wrong.
#[test]
fn a_lost_address_is_a_hint_below_the_problems() {
    let lost = address::lost("192.168.1.20", true);
    let v = with_address(&lost, |_| {});
    let entry = &v.entries[0];
    assert_eq!((entry.id, entry.mark), ("lost address", Mark::Waits));
    assert_eq!(
        entry.title,
        "If this is your home network: the Supernote looks at an old address"
    );
    let text = "This Mac is now at 192.168.1.35, not at 192.168.1.20.";
    assert_eq!(entry.text.as_deref(), Some(text));
    assert_eq!(entry.buttons[0].text, "Show Address");
    assert_eq!(actions(&v), [Action::ShowAddress]);
    assert!(v.synced.is_some());
    assert_eq!(v.live, format!("Notedown: {}", entry.title));
    let ids = |change: &[Attention]| {
        let v = with_address(&lost, |s| s.attention = change.to_vec());
        v.entries.iter().map(|entry| entry.id).collect::<Vec<_>>()
    };
    let (old, silent) = (Attention::OldSync, Attention::ServerUnreachable);
    assert_eq!(ids(&[old]), ["old sync", "lost address"]);
    let stopped = Attention::ServerBackoff;
    for (change, last) in [
        (vec![old, silent], "old sync"),
        (vec![stopped], "server stopped"),
    ] {
        let ids = ids(&change);
        let at = ids.iter().position(|id| *id == "lost address").unwrap();
        assert_eq!(ids[at - 1], last, "{ids:?}");
    }
    // The note about the reset stays at the top.
    let v = with_address(&lost, |s| {
        s.setup.note = Some("Notedown began again.".to_owned())
    });
    assert_eq!(v.entries[1].id, "lost address");
}

#[test]
fn another_port_is_in_the_small_window_too() {
    let v = with_address(
        &address::used(address::wifi(), "192.168.1.20", 8080),
        |_| {},
    );
    let text = "This Mac is now at http://192.168.1.20:19072, not at http://192.168.1.20:8080.";
    assert_eq!(v.entries[0].text.as_deref(), Some(text));
}

#[test]
fn an_address_that_nobody_has_to_change_says_nothing() {
    let all_well = with(|_| {});
    let away = address::lost("192.168.7.20", false);
    assert_eq!(with_address(&away, |_| {}), all_well);
    assert_eq!(with_address(&address::wifi(), |_| {}), all_well);
    let stopped = |s: &mut Status| s.server.state = Some(ChildState::Stopped);
    let lost = address::lost("192.168.1.20", true);
    assert_eq!(with_address(&lost, stopped), with(stopped));
}
