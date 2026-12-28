//! `notedown hand` as the Mac app starts it. All texts and strokes are made up.

#[cfg(not(feature = "ocr"))]
#[test]
fn the_build_without_ocr_has_no_hand() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_notedown"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success());
    let help = String::from_utf8(out.stdout).unwrap();
    let is_hand = |line: &str| line.split_whitespace().next() == Some("hand");
    assert!(!help.lines().any(is_hand), "{help}");
}

#[cfg(feature = "ocr")]
mod hand {
    use std::path::Path;
    use std::process::{Child, Command, Output, Stdio};

    use notedown_hand::{Answer, HandFolder};
    use notedown_note::{Notebook, VersionPolicy};
    use notedown_pipeline::model::{Block, NoteState, PageOcrState, PageState};
    use notedown_pipeline::page::stroke_list;
    use notedown_pipeline::store::{TextStore, WriterLock};
    use serde_json::{Value, json};

    /// It must never be on stderr.
    const SECRET: &str = "purple walrus";
    const TINY: &[u8] = include_bytes!("../../notedown-hand/tests/fixtures/tiny.fchw");
    const NOTE: &[u8] = include_bytes!("../../../tests/fixtures/notes/test1.note");

    /// A data folder with the account `me` and nothing else.
    fn setup() -> (tempfile::TempDir, HandFolder) {
        let data = tempfile::tempdir().unwrap();
        notedown_cloud::auth::Accounts::new(data.path())
            .create("me", "me@example.org", "secret")
            .unwrap();
        let hand = HandFolder::at(data.path(), "me").unwrap();
        (data, hand)
    }

    fn start(data: &Path, args: &[&str]) -> Child {
        Command::new(env!("CARGO_BIN_EXE_notedown"))
            .arg("hand")
            .args(args)
            .arg("--data")
            .arg(data)
            .env("NOTEDOWN_MODEL_DIR", data.join("no-models"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn write_stdin(child: &mut Child, input: &[u8]) {
        use std::io::Write;
        // A command that takes no input can be gone already.
        if let Err(e) = child.stdin.take().unwrap().write_all(input) {
            assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "{e}");
        }
    }

    fn run(data: &Path, args: &[&str], input: impl AsRef<[u8]>) -> Output {
        let mut child = start(data, args);
        write_stdin(&mut child, input.as_ref());
        let out = child.wait_with_output().unwrap();
        assert!(!stderr(&out).contains(SECRET), "{}", stderr(&out));
        out
    }

    fn stderr(out: &Output) -> String {
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    /// The JSON lines of a run that went well.
    fn lines(out: &Output) -> Vec<Value> {
        assert!(out.status.success(), "{}", stderr(out));
        assert_eq!(stderr(out), "");
        let text = std::str::from_utf8(&out.stdout).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn ask(data: &Path, args: &[&str], input: &Value) -> Value {
        let mut lines = lines(&run(data, args, input.to_string()));
        assert_eq!(lines.len(), 1);
        lines.remove(0)
    }

    fn status(data: &Path) -> Value {
        ask(data, &["status"], &json!(null))
    }

    /// Fails with just `message`.
    fn refused(out: &Output, message: &str) {
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(stderr(out), format!("error: {message}\n"));
    }

    fn files(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(files(&path));
            }
            found.push(path);
        }
        found.sort();
        found
    }

    fn nothing() -> Value {
        json!({
            "base": false, "model": false, "before": false, "look": null, "learning": false,
            "stored": false, "problem": null,
        })
    }

    fn line(id: &str, text: &str, page: usize) -> Value {
        json!({"id": id, "text": text, "note": "Diary", "page": page, "strokes": [[[1.5, 2.0]]]})
    }

    fn look(good: usize, ask: Value, left_out: usize) -> Value {
        json!({
            "good": good, "ask": ask, "leftOut": left_out, "waiting": 1, "unreadable": 2,
            "landscape": 3, "practice": 4, "rare": "JQ",
        })
    }

    #[test]
    fn status_of_an_empty_folder_creates_nothing() {
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(status(empty.path()), nothing());
        assert_eq!(files(empty.path()), [] as [&Path; 0]);

        let (data, _) = setup();
        let before = files(data.path());
        assert_eq!(status(data.path()), nothing());
        assert_eq!(files(data.path()), before);
    }

    #[test]
    fn an_unknown_account_is_refused() {
        let (data, _) = setup();
        let out = run(data.path(), &["status", "--account", "you"], "");
        refused(&out, "no account you in this data folder; its accounts: me");
    }

    #[test]
    fn status_applies_the_answers_to_the_last_look() {
        let (data, hand) = setup();
        let data = data.path();
        let all = json!([
            line("a", SECRET, 1),
            line("b", "two", 2),
            line("c", "three", 3)
        ]);
        hand.save_look(&look(5, all.clone(), 6)).unwrap();
        assert_eq!(status(data)["look"], look(5, all.clone(), 6));

        let ok = json!({"ok": true});
        let text = json!({"id": "a", "text": SECRET});
        assert_eq!(ask(data, &["answer"], &text), ok);
        assert_eq!(status(data)["look"], look(6, json!([all[1], all[2]]), 6));
        assert_eq!(
            ask(data, &["answer"], &json!({"id": "b", "leaveOut": true})),
            ok
        );
        assert_eq!(status(data)["look"], look(6, json!([all[2]]), 7));
        assert_eq!(hand.answers().unwrap()["a"], Answer::Text(SECRET.into()));

        // Taken back: the lines are there again.
        assert_eq!(ask(data, &["answer"], &json!({"id": "a"})), ok);
        assert_eq!(ask(data, &["answer"], &json!({"id": "b"})), ok);
        assert_eq!(status(data)["look"], look(5, all, 6));
    }

    /// Made in the format of Notedown 0.3.0.
    const LOOK_0_3_0: &str = include_str!("../../notedown-hand/tests/fixtures/look-0.3.0.json");

    #[test]
    fn a_look_of_0_3_0_keeps_its_numbers() {
        let (data, hand) = setup();
        let data = data.path();
        hand.claim().unwrap();
        let file = data.join("hand/me/look.json");
        std::fs::write(&file, LOOK_0_3_0).unwrap();
        let old: Value = serde_json::from_str(LOOK_0_3_0).unwrap();
        let mut wanted = old["look"].clone();
        for (field, number) in [("waiting", 4), ("unreadable", 1), ("landscape", 2)] {
            assert_eq!(wanted[field], number, "{field}");
        }
        assert_eq!(status(data)["look"], wanted);

        // An answer changes only the numbers of the lines, and not the file.
        ask(
            data,
            &["answer"],
            &json!({"id": "99ee88dd77cc66bb", "text": "b"}),
        );
        wanted["good"] = json!(53);
        wanted["ask"].as_array_mut().unwrap().remove(2);
        assert_eq!(status(data)["look"], wanted);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), LOOK_0_3_0);
    }

    const NEWER: &str = r#"{"version": 2, "purple walrus": 1}"#;

    fn damaged(name: &str) -> String {
        format!(
            "The file {name} of your handwriting is damaged. Delete the handwriting data and \
             start again."
        )
    }

    fn newer(name: &str) -> String {
        format!(
            "The file {name} of your handwriting comes from a newer Notedown. Update Notedown to \
             use it."
        )
    }

    #[test]
    fn a_damaged_look_is_none_and_a_newer_one_a_problem() {
        let (data, hand) = setup();
        let file = data.path().join("hand/me/look.json");
        // It is still there to delete.
        let mut no_look = nothing();
        no_look["stored"] = json!(true);
        hand.save_look(&json!({"good": 1})).unwrap();
        assert_eq!(status(data.path()), no_look);
        std::fs::write(&file, SECRET).unwrap();
        assert_eq!(status(data.path()), no_look);
        std::fs::write(&file, NEWER).unwrap();
        no_look["problem"] = json!(newer("look.json"));
        assert_eq!(status(data.path()), no_look);
        assert_eq!(std::fs::read(&file).unwrap(), NEWER.as_bytes());
    }

    #[test]
    fn answers_that_cannot_be_read_leave_the_models_and_the_delete() {
        let (data, hand) = setup();
        let data = data.path();
        hand.keep_model(b"one").unwrap();
        hand.keep_model(TINY).unwrap();
        hand.answer("a", Some(Answer::LeaveOut)).unwrap();
        let file = data.join("hand/me/answers.json");
        for (bytes, problem) in [
            (SECRET, damaged("answers.json")),
            (NEWER, newer("answers.json")),
        ] {
            std::fs::write(&file, bytes).unwrap();
            let mut wanted = json!({
                "base": false, "model": true, "before": true, "look": null, "learning": false,
                "stored": true, "problem": problem,
            });
            // Also when there is no look yet.
            assert_eq!(status(data), wanted);
            hand.save_look(&look(5, json!([]), 6)).unwrap();
            let _learning = hand.lock().unwrap();
            wanted["learning"] = json!(true);
            assert_eq!(status(data), wanted);
            drop(_learning);
            std::fs::remove_file(data.join("hand/me/look.json")).unwrap();

            // What needs the answers says the same.
            let answer = json!({"id": "a", "text": "b"}).to_string();
            refused(&run(data, &["answer"], answer), &problem);
            refused(&run(data, &["practice", "--count", "1"], ""), &problem);
            assert_eq!(std::fs::read(&file).unwrap(), bytes.as_bytes());
        }
        // The model still writes, and all of it can be deleted.
        ask(data, &["write"], &json!({"text": "abc", "seed": 1}));
        ask(data, &["delete"], &json!(null));
        assert_eq!(status(data), nothing());
    }

    /// A test version before the first release kept drawn lines in this file.
    #[test]
    fn an_old_file_with_drawn_lines_is_ignored_until_the_delete() {
        let (data, hand) = setup();
        let data = data.path();
        hand.claim().unwrap();
        add_note(data);
        let old = data.join("hand/me/drawn.json");
        std::fs::write(&old, SECRET).unwrap();
        let mut only_old = nothing();
        only_old["stored"] = json!(true);
        assert_eq!(status(data), only_old);
        ask(data, &["practice", "--count", "1"], &json!(null));
        ask(data, &["answer"], &json!({"id": "a", "text": "b"}));
        assert!(old.exists());
        ask(data, &["delete"], &json!(null));
        assert_eq!(status(data), nothing());
        assert!(!old.exists());
    }

    #[test]
    fn input_that_is_not_valid_is_refused_without_showing_it() {
        let (data, hand) = setup();
        for (action, input) in [
            ("answer", SECRET.to_string()),
            ("answer", String::new()),
            ("answer", json!({"text": SECRET}).to_string()),
            ("answer", json!({"id": "a", SECRET: 1}).to_string()),
            ("answer", json!({"id": "a", "leaveOut": SECRET}).to_string()),
            (
                "answer",
                json!({"id": "a", "text": SECRET, "leaveOut": true}).to_string(),
            ),
            ("write", json!({"text": SECRET, "seed": -1}).to_string()),
        ] {
            let out = run(data.path(), &[action], &input);
            refused(&out, "the input is not valid");
        }
        assert!(hand.answers().unwrap().is_empty());
    }

    #[test]
    fn input_over_4_mb_is_refused() {
        let (data, hand) = setup();
        let limit = 4 * 1024 * 1024;
        let input = |bytes: usize| {
            let frame = json!({"id": "a", "text": ""}).to_string().len();
            json!({"id": "a", "text": "x".repeat(bytes - frame)}).to_string()
        };
        let out = run(data.path(), &["answer"], input(limit + 1));
        refused(&out, "the input is larger than 4 MB");
        assert!(hand.answers().unwrap().is_empty());
        lines(&run(data.path(), &["answer"], input(limit)));
        assert_eq!(hand.answers().unwrap().len(), 1);
    }

    #[test]
    fn practice_is_for_the_letters_that_are_missing() {
        let (data, _) = setup();
        let data = data.path();
        // The note has at least 15 "j".
        add_note(data);

        let found = ask(data, &["practice", "--count", "3"], &json!(null));
        assert_eq!(found["sentences"].as_array().unwrap().len(), 3);
        let rare = found["rare"].as_str().unwrap();
        for (letter, wanted) in [('j', false), ('q', true), ('z', true), ('J', true)] {
            assert_eq!(rare.contains(letter), wanted, "{letter} in {rare}");
        }
    }

    /// The public fixture as a note of `me`, with a made-up text for its lines of ink.
    fn add_note(data: &Path) {
        let path = data.join("accounts/me/files/NOTE/Note/Diary.note");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, NOTE).unwrap();
        let nb = Notebook::open(&path, VersionPolicy::AllowUnknown).unwrap();
        let strokes: Vec<notedown_hand::Stroke> = nb
            .strokes(0)
            .unwrap()
            .iter()
            .filter(|r| r.is_live_ink())
            .map(|r| {
                let points = r.points_px.iter();
                points.map(|p| [f64::from(p.0), f64::from(p.1)]).collect()
            })
            .collect();
        let text = vec!["j".repeat(15); notedown_hand::ink_lines(&strokes).len()].join("\n");
        let page = PageState {
            page_id: nb.pages[0].id.clone().unwrap(),
            state: PageOcrState::Done,
            stroke_list: stroke_list(&nb, 0).unwrap(),
            blocks: vec![Block {
                id: "b1".into(),
                label: "Text".into(),
                bbox: [0, 0, 1000, 1000],
                text,
                replaces: Vec::new(),
            }],
            ..PageState::default()
        };
        let note = NoteState {
            key: "F1".into(),
            path: "NOTE/Note/Diary.note".into(),
            title: "Diary".into(),
            pages: vec![page],
            ..NoteState::default()
        };
        let lock = WriterLock::take(data).unwrap();
        let store = TextStore::open_writer(data, "me", &lock).unwrap();
        store.save_note(&lock, &note).unwrap();
    }

    #[test]
    fn without_the_folder_of_the_notes_there_is_an_error_and_not_an_empty_answer() {
        let (data, _) = setup();
        let data = data.path();
        add_note(data);
        std::fs::remove_dir_all(data.join("accounts/me/files")).unwrap();
        refused(
            &run(data, &["practice", "--count", "3"], ""),
            "The folder with the notes is not there. Connect it and try again.",
        );
    }

    #[test]
    fn without_the_base_model_nothing_is_looked_for_or_learned() {
        let (data, hand) = setup();
        hand.keep_model(TINY).unwrap();
        for action in ["look", "learn"] {
            let out = run(data.path(), &[action], "");
            refused(&out, "The base model is missing. Download it first.");
            assert!(out.stdout.is_empty());
        }
        assert_eq!(hand.model().unwrap().unwrap(), TINY);
        assert!(!hand.has_before());
        assert!(hand.look().unwrap().is_none());
    }

    #[test]
    fn one_learning_at_a_time() {
        let (data, hand) = setup();
        let lock = hand.lock().unwrap();
        assert_eq!(status(data.path())["learning"], true);
        for action in ["learn", "delete"] {
            let out = run(data.path(), &[action], "");
            refused(
                &out,
                "A learning of this account runs already. Wait until it is done or stop it.",
            );
        }
        drop(lock);
        assert_eq!(status(data.path())["learning"], false);
    }

    #[test]
    fn a_line_is_written_with_the_own_model() {
        let (data, hand) = setup();
        let data = data.path();
        let abc = json!({"text": "abc", "seed": 7});
        let out = run(data, &["write"], abc.to_string());
        refused(&out, "There is no model of this hand yet. Learn it first.");

        hand.keep_model(TINY).unwrap();
        let written = ask(data, &["write"], &abc);
        assert!(written["strokes"][0][0][1].is_number(), "{written}");
        assert!(written["hardToRead"].is_boolean());
        assert_eq!(written, ask(data, &["write"], &abc));
        assert_ne!(
            written,
            ask(data, &["write"], &json!({"text": "abc", "seed": 8}))
        );

        // The letters are not named: a text in another script would be shown as a whole.
        for text in ["漢字", &"a".repeat(201)] {
            let out = run(
                data,
                &["write"],
                json!({"text": text, "seed": 1}).to_string(),
            );
            assert_eq!(out.status.code(), Some(1));
            let message = stderr(&out);
            assert!(message.contains("change the text"), "{message}");
            assert!(message.is_ascii() && !message.contains("aa"), "{message}");
        }

        hand.keep_model(b"damaged").unwrap();
        let out = run(data, &["write"], abc.to_string());
        refused(&out, "The model of this hand is damaged. Learn it again.");
    }

    #[test]
    fn models_are_swapped_and_deleted() {
        let (data, hand) = setup();
        let data = data.path();
        refused(
            &run(data, &["swap"], ""),
            "There is no model before this one. Learn again to get one.",
        );
        hand.keep_model(b"one").unwrap();
        hand.keep_model(b"two").unwrap();
        let shown = status(data);
        assert_eq!(
            (&shown["model"], &shown["before"]),
            (&json!(true), &json!(true))
        );
        assert_eq!(ask(data, &["swap"], &json!(null)), json!({"ok": true}));
        assert_eq!(hand.model().unwrap().unwrap(), b"one");
        assert_eq!(ask(data, &["delete"], &json!(null)), json!({"ok": true}));
        assert_eq!(status(data), nothing());
        assert!(!data.join("hand/me").exists());
    }

    /// The input is of the old person, so it must not get to the new one.
    #[test]
    fn a_command_from_before_a_removed_account_writes_nothing() {
        let (data, hand) = setup();
        let accounts = notedown_cloud::auth::Accounts::new(data.path());
        let journal = notedown_cloud::journal::Journal::open(data.path()).unwrap();
        let answer = json!({"id": "a", "text": SECRET});
        // It waits for its input.
        let mut child = start(data.path(), &["answer"]);
        let started = std::time::Instant::now();
        while !data.path().join("hand/me/.lock").exists() {
            assert!(child.try_wait().unwrap().is_none(), "it ended");
            assert!(started.elapsed().as_secs() < 60, "it claims nothing");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        accounts.remove("me", &journal).unwrap();
        accounts.create("me", "me@example.org", "secret").unwrap();
        write_stdin(&mut child, answer.to_string().as_bytes());
        let out = child.wait_with_output().unwrap();
        refused(
            &out,
            "The handwriting data was deleted meanwhile. Nothing was saved.",
        );
        assert!(!data.path().join("hand/me").exists());
        assert!(!hand.has_stored().unwrap());
    }

    #[test]
    fn a_closed_stdout_does_not_stop_the_work() {
        let (data, hand) = setup();
        let mut child = start(data.path(), &["answer"]);
        // Before the input, so it is closed before the answer is printed.
        drop(child.stdout.take());
        write_stdin(
            &mut child,
            json!({"id": "a", "text": "b"}).to_string().as_bytes(),
        );
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        assert_eq!(stderr(&out), "");
        assert_eq!(hand.answers().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn it_ends_when_the_parent_is_gone() {
        use std::os::unix::process::ExitStatusExt;
        let (data, _) = setup();
        // Process 1 is not the parent, so this looks like an app that died. The open stdin
        // would keep the command waiting.
        let mut child = start(data.path(), &["answer", "--exit-with-parent", "1"]);
        let stdin = child.stdin.take();
        assert_eq!(child.wait().unwrap().signal(), Some(15));
        drop(stdin);
    }
}
