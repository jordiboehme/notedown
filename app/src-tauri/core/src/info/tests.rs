//! The facts against a routed server on loopback and a store in a temp folder.

use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::config::{AppConfig, Mode};
use crate::rest::test_http::{Act, Routed, answer};
use crate::serve_info::ServeInfo;
use crate::token::{MemoryStore, Token, TokenStore, token_key};

/// 30 December 2026, 12:00 in UTC.
const NOW: u64 = 1_798_632_000_000;
const ACCOUNT: &str = "tester";
const PLAN: &str = "NOTE/Note/Plan.note";
const ID: &str = "F20261005225333089589QOPqpMYT9WQV";
const COPY: &str = "path:0123456789abcdef0123456789abcdef";
const LOOK: &str = "GET /rest/v1/entries?path=NOTE%2FNote%2FPlan.note";
const RECORD: &str = "GET /rest/v1/records/path:0123456789abcdef0123456789abcdef";

/// The ids in tests/fixtures/notes.
#[test]
fn a_note_was_made_when_its_id_says() {
    for (id, wanted) in [
        (ID, "2026-10-05T22:53:33Z"),
        ("F20261005225535133622IHP5FqtIJoxD", "2026-10-05T22:55:35Z"),
        ("F20240229000000000000a", "2024-02-29T00:00:00Z"),
        ("F20150101000000", "2015-01-01T00:00:00Z"),
    ] {
        assert_eq!(created_ms(id, NOW), rfc3339_ms(wanted), "{id}");
        assert!(created_ms(id, NOW).is_some());
    }
}

#[test]
fn an_id_without_a_date_that_can_be_true_says_nothing() {
    for id in [
        "",
        "F",
        "none",
        COPY,
        "P20261005225333089589QOPqpMYT9WQV",
        "F2026100522533",
        "F2026100522533x89589QOPqpMYT9WQV",
        "F2026100522533\u{e9}",
        "F20261305225333089589a",
        "F20260005225333089589a",
        "F20260229225333089589a",
        "F20260431225333089589a",
        "F20261000225333089589a",
        "F20261005245333089589a",
        "F20261005226033089589a",
        "F20261005225360089589a",
        "F20141231235959000000a",
        "F00000000000000000000a",
        "F99991231235959000000a",
    ] {
        assert_eq!(created_ms(id, NOW), None, "{id}");
    }
}

/// Its clock can be in a time zone that is ahead.
#[test]
fn a_day_ahead_is_the_most() {
    assert!(created_ms("F20261231120000000000a", NOW).is_some());
    assert_eq!(created_ms("F20261231120001000000a", NOW), None);
}

struct Setup {
    server: Routed,
    library: Library,
    notes: Notes,
    account: Arc<std::sync::Mutex<String>>,
    data: tempfile::TempDir,
    _config: tempfile::TempDir,
}

fn setup(routes: Vec<(&str, Act)>) -> Setup {
    let routes = routes.into_iter().map(|(line, act)| (line.to_owned(), act));
    let server = Routed::start_with(routes.collect(), |_| {});
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let config = AppConfig {
        mode: Mode::Remote,
        server_url: Some(format!("http://127.0.0.1:{}", server.port)),
        account: Some(ACCOUNT.to_owned()),
        data_dir: data.path().to_path_buf(),
        ..AppConfig::default()
    };
    let tokens = Arc::new(MemoryStore::new());
    let key = token_key(&config).unwrap();
    tokens.set(&key, &Token::new("secret")).unwrap();
    let place = move || (config.clone(), ServeInfo::default());
    let library = Library::new(tokens, Arc::new(place), Arc::new(|_| {}));
    library.refresh();
    let account = Arc::new(std::sync::Mutex::new(ACCOUNT.to_owned()));
    let (of, data_dir) = (account.clone(), data.path().to_path_buf());
    let place = move || (data_dir.clone(), Some(of.lock().unwrap().clone()));
    let notes = Notes::new(
        Arc::new(place),
        folder.path().to_path_buf(),
        Arc::new(|_| {}),
    );
    Setup {
        server,
        library,
        notes,
        account,
        data,
        _config: folder,
    }
}

impl Setup {
    /// A note with three pages, and no text on them.
    fn store(&self, key: &str, is_deleted: bool) {
        let dir = self.data.path().join("pipeline").join(ACCOUNT);
        let dir = dir.join("notes");
        std::fs::create_dir_all(&dir).unwrap();
        let page = |id: &str| json!({"pageId": id});
        let note = json!({
            "key": key, "path": PLAN, "title": "Plan", "deleted": is_deleted,
            "pages": [page("P1"), page("P2"), page("P3")],
        });
        let name = key.replace(':', "-");
        std::fs::write(dir.join(format!("{name}.json")), note.to_string()).unwrap();
        self.notes.refresh();
    }

    fn read(&self, entry: bool, stored: Option<&str>) -> Info {
        let wanted = Wanted {
            path: PLAN,
            entry,
            stored,
        };
        read(&self.library, &self.notes, wanted)
    }
}

fn json_of(value: &serde_json::Value) -> Act {
    Act::Answer(answer("200 OK", &value.to_string()))
}

fn entry() -> Act {
    json_of(
        &json!({"id": 1, "path": PLAN, "name": "Plan.note", "kind": "file", "size": 4_200,
        "md5": null, "mtimeMs": 1_700_000_000_000_i64, "writable": true}),
    )
}

#[test]
fn the_server_says_the_size_and_the_store_the_rest() {
    let s = setup(vec![(LOOK, entry())]);
    s.store(ID, false);
    let wanted = Info {
        size: Some(4_200),
        changed_ms: Some(1_700_000_000_000),
        pages: Some(3),
        file_id: Some(ID.to_owned()),
    };
    assert_eq!(s.read(true, Some(PLAN)), wanted);
    // What the list has already is not asked for.
    let looks = || {
        let all = s.server.received().into_iter();
        all.filter(|one| LOOK.ends_with(&one.target)).count()
    };
    assert_eq!(looks(), 1);
    let wanted = Info {
        size: None,
        changed_ms: None,
        ..wanted
    };
    assert_eq!(s.read(false, Some(PLAN)), wanted);
    assert_eq!(s.read(false, None), Info::default());
    assert_eq!(looks(), 0);
}

#[test]
fn a_copy_has_its_id_in_the_record_of_the_server() {
    let record = json!({"record": {"fileId": COPY, "noteId": ID, "path": PLAN, "pages": []},
        "changedMs": 1});
    let s = setup(vec![(RECORD, json_of(&record))]);
    s.store(COPY, false);
    let info = s.read(false, Some(PLAN));
    assert_eq!(info.file_id.as_deref(), Some(ID));
    assert_eq!(info.pages, Some(3));
}

#[test]
fn an_older_server_or_none_leaves_out_what_it_does_not_say() {
    let record = json!({"record": {"fileId": COPY, "path": PLAN, "pages": []}, "changedMs": 1});
    let s = setup(vec![(RECORD, json_of(&record))]);
    s.store(COPY, false);
    let wanted = Info {
        pages: Some(3),
        ..Info::default()
    };
    assert_eq!(s.read(true, Some(PLAN)), wanted);
    // And now it has no record either.
    assert_eq!(s.read(true, Some(PLAN)), wanted);
}

#[test]
fn a_note_that_was_deleted_or_is_of_another_account_says_nothing() {
    let s = setup(Vec::new());
    s.store(ID, true);
    assert_eq!(s.read(false, Some(PLAN)), Info::default());
    s.store(ID, false);
    assert_eq!(s.read(false, Some(PLAN)).pages, Some(3));
    "another".clone_into(&mut s.account.lock().unwrap());
    // No scan was since then.
    assert_eq!(s.read(false, Some(PLAN)), Info::default());
    drop(s.server);
}
