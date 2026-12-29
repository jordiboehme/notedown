//! The answers that the Mac app reads as types, from the real program and made-up data. The
//! workspace of the app does not build the program: its tests read the files in
//! `app/src-tauri/core/tests/answers`, and the tests here check that these files are what the
//! program says. After a change of an answer write them anew, look at the difference and run the
//! tests of the app:
//!
//! `NOTEDOWN_WRITE_ANSWERS=1 cargo test -p notedown --test app_answers`

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

const FOLDERS: [&str; 6] = [
    "Document",
    "EXPORT",
    "INBOX",
    "MyStyle",
    "Note",
    "SCREENSHOT",
];

/// The last JSON line of the program, also of a run that ends with errors in its report.
fn answer(args: &[&str], input: &str) -> Value {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_notedown"))
        .args(args)
        .env("NOTEDOWN_MODEL_DIR", "/nonexistent/models")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A command that takes no input can be gone already.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let last = text.lines().last();
    let Some(line) = last.and_then(|line| serde_json::from_str(line).ok()) else {
        panic!("{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    line
}

fn data_folder() -> tempfile::TempDir {
    let data = tempfile::tempdir().unwrap();
    notedown_cloud::auth::Accounts::new(data.path())
        .create("me", "me@example.org", "secret")
        .unwrap();
    data
}

/// Compares `answers` with the file `name`, or writes it. `same` gives what must be equal.
fn check(name: &str, answers: Value, same: fn(&Value) -> Value) {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../app/src-tauri/core/tests/answers")
        .join(name);
    if std::env::var_os("NOTEDOWN_WRITE_ANSWERS").is_some() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let text = serde_json::to_string_pretty(&answers).unwrap();
        std::fs::write(&file, text + "\n").unwrap();
    }
    let kept = std::fs::read(&file).unwrap_or_default();
    let kept: Value = serde_json::from_slice(&kept).unwrap_or_default();
    assert_eq!(
        same(&kept),
        same(&answers),
        "{name} is old: see the top of tests/app_answers.rs"
    );
}

/// A Supernote that lists a note, a name that cannot be a file, and its folders. It answers until
/// the test process ends.
fn fake_device() -> String {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let entry = |name: &str, uri: &str, folder: bool| {
        json!({"date": "2026-10-01 12:34", "extension": "", "isDirectory": folder,
               "name": name, "size": if folder { 0 } else { 4 }, "uri": uri})
    };
    let page = |entries: Vec<Value>| {
        let list = json!({"deviceName": "Supernote", "fileList": entries});
        format!("<script>\n    const json = '{list}'\n</script>\n")
    };
    let root = page(
        FOLDERS
            .iter()
            .map(|f| entry(f, &format!("/{f}"), true))
            .collect(),
    );
    let notes = page(vec![
        entry("a.note", "/Note/a.note", false),
        entry("b/c.note", "/Note/b", false),
    ]);
    let empty = page(Vec::new());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = BufReader::new(stream.unwrap());
            let mut request = String::new();
            stream.read_line(&mut request).unwrap();
            let mut header = String::new();
            while stream.read_line(&mut header).unwrap() > 2 {
                header.clear();
            }
            let body = match request.split(' ').nth(1).unwrap() {
                "/" => root.as_str(),
                "/Note" => &notes,
                "/Note/a.note" => "note",
                _ => &empty,
            };
            write!(
                stream.get_mut(),
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    url
}

fn backup() -> Value {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Note")).unwrap();
    // The Supernote does not have it any more.
    std::fs::write(dir.path().join("Note/old.note"), "old").unwrap();
    let to = dir.path().to_str().unwrap();
    let mut line = answer(
        &[
            "cloud",
            "backup-device",
            &fake_device(),
            to,
            "--resume",
            "--utc-offset",
            "+00:00",
            "--json",
        ],
        "",
    );
    // These two are new in each run.
    line["report"]["url"] = json!("http://192.168.1.5:8089");
    line["report"]["time"] = json!("2026-10-01T12:34:00Z");
    line
}

fn digests(file: &Path) {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::fs::File::create(file).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("backup/DIGEST/knowledge.json", options)
        .unwrap();
    let records = json!([
        {"serviceId": 42, "content": "an excerpt", "sourcePath": "Note/x.note", "sourceType": 2,
         "commentHandwriteName": "", "metadata": "{}", "knowledgeBaseUniqueAttribute": "g9"},
        {"serviceId": 0, "content": "never synced", "sourcePath": "Note/y.note"},
    ]);
    zip.write_all(records.to_string().as_bytes()).unwrap();
    zip.finish().unwrap();
}

#[test]
fn the_answers_of_the_setup_jobs_are_the_ones_the_app_is_tested_with() {
    let data = data_folder();
    let from = tempfile::tempdir().unwrap();
    for folder in FOLDERS.iter().chain(&["REMOVABLE0"]) {
        std::fs::create_dir(from.path().join(folder)).unwrap();
    }
    std::fs::write(from.path().join("Note/a.note"), "note").unwrap();
    let snbak = from.path().join("device.snbak");
    digests(&snbak);
    let run = |command: &str, what: &Path, extra: &[&str]| {
        let mut args = vec!["cloud", command, what.to_str().unwrap(), "--json"];
        args.extend(["--data", data.path().to_str().unwrap(), "--account", "me"]);
        args.extend(extra);
        answer(&args, "")
    };

    // A name that the store cannot keep stops an import.
    let hidden = from.path().join("Note/.hidden");
    std::fs::write(&hidden, "").unwrap();
    let with_errors = run("import", from.path(), &["--no-report", "--dry-run"]);
    std::fs::remove_file(hidden).unwrap();
    let imported = run("import", from.path(), &["--no-report"]);
    let again = run("import", from.path(), &["--no-report", "--dry-run"]);
    let answers = json!({
        "backup": backup(),
        "importDryRunWithErrors": with_errors,
        "import": imported,
        "importDryRunAgain": again,
        "appDataDryRun": run("import-app-data", &snbak, &["--dry-run"]),
        "appData": run("import-app-data", &snbak, &[]),
    });
    check("setup.json", answers, Value::clone);
}

/// Without the look for lines and the learning: both need the big base model.
#[cfg(feature = "ocr")]
#[test]
fn the_answers_of_the_own_hand_are_the_ones_the_app_is_tested_with() {
    let data = data_folder();
    let run = |args: &[&str], input: &Value| {
        let place = ["--data", data.path().to_str().unwrap()];
        let args = [&["hand"], args, &place].concat();
        answer(&args, &input.to_string())
    };
    let before = run(&["status"], &Value::Null);
    let hand = notedown_hand::HandFolder::at(data.path(), "me").unwrap();
    hand.keep_model(include_bytes!(
        "../../notedown-hand/tests/fixtures/tiny.fchw"
    ))
    .unwrap();
    // The program keeps the last look in this form.
    hand.save_look(&json!({
        "good": 5, "leftOut": 6, "waiting": 1, "unreadable": 2, "landscape": 3, "practice": 4,
        "rare": "JQ",
        "ask": [{"id": "a", "text": "a made-up line", "note": "NOTE/Note/Diary.note", "page": 1,
                 "strokes": [[[1.5, 2.0], [3.0, 4.25]]]}],
    }))
    .unwrap();
    let answers = json!({
        "statusBefore": before,
        "status": run(&["status"], &Value::Null),
        "practice": run(&["practice", "--count", "2"], &Value::Null),
        "write": run(&["write"], &json!({"text": "abc", "seed": 7})),
    });
    check("hand.json", answers, |answers| {
        let mut same = answers.clone();
        // The points come from a model: their last digits may differ between two machines.
        same["write"] = kinds(&answers["write"]);
        same
    });
}

/// The fields and the kinds of the values, without the values.
#[cfg(feature = "ocr")]
fn kinds(value: &Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.clone(), kinds(value)))
            .collect(),
        Value::Array(items) => {
            let mut found: Vec<Value> = Vec::new();
            for kind in items.iter().map(kinds) {
                if !found.contains(&kind) {
                    found.push(kind);
                }
            }
            found.into()
        }
        Value::Null => "null".into(),
        Value::Bool(_) => "bool".into(),
        Value::Number(_) => "number".into(),
        Value::String(_) => "string".into(),
    }
}
