//! What a window asks for in its binding, and what happens when the library has another one by then.

use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::{Value, json};

use super::listing_tests::{
    MD5_A, NOTE, Setup, entry, file, folder, not_found, setup, setup_hooked, setup_limited,
    setup_watched, tree,
};
use super::uploads::NOTHING;
use super::within::{Within, found_in_bin};
use super::*;
use crate::rest::test_http::{Request, answer};

const PATH: &str = "NOTE/Note/b.note";
const KEY: &str = "1763290000000/NOTE/Note/b.note";

fn ok(body: Value) -> String {
    answer("200 OK", &body.to_string())
}

fn at(path: &str, kind: EntryKind) -> Which {
    Which::At {
        path: path.to_owned(),
        kind,
    }
}

fn item(path: &str, deleted_at: i64) -> Value {
    json!({"key": format!("{deleted_at}/{path}"), "path": path,
           "name": path.rsplit('/').next().unwrap(), "kind": "file",
           "deletedAt": deleted_at, "size": 5, "files": null})
}

fn bin(items: &[Value]) -> String {
    ok(json!({"items": items, "next": null}))
}

fn deleted(path: &str) -> String {
    ok(json!({"id": 5, "path": path, "seqs": [30], "removed": []}))
}

/// Method and target of the requests so far.
fn requests(s: &Setup) -> Vec<String> {
    let line = |r: Request| {
        let target = r.target.trim_start_matches("/rest/v1").to_owned();
        format!("{} {target}", r.method)
    };
    s.server.received().into_iter().map(line).collect()
}

fn job_events(s: &Setup) -> Vec<Job> {
    let all = std::mem::take(&mut *s.events.0.lock().unwrap());
    let job = |event| match event {
        LibraryEvent::Job { job } => Some(job),
        _ => None,
    };
    all.into_iter().filter_map(job).collect()
}

fn now(s: &Setup) -> u64 {
    s.library.binding().generation
}

/// A name for the failure, and the change in the binding with this number.
type Change = (&'static str, fn(&Library, u64) -> Job);

const CHANGES: [Change; 7] = [
    ("new folder", |l, of| l.within(of).new_folder(NOTE, "a")),
    ("rename", |l, of| {
        l.within(of).rename(&Which::Id(5), "c.note")
    }),
    ("move", |l, of| {
        l.within(of).move_to(&Which::Id(5), "NOTE/Note/a")
    }),
    ("delete", |l, of| l.within(of).delete(&Which::Id(5)).0),
    ("delete by path", |l, of| {
        l.within(of).delete(&at(PATH, EntryKind::File)).0
    }),
    ("restore", |l, of| l.within(of).restore(KEY, None)),
    ("empty", |l, of| l.within(of).empty_bin()),
];

#[test]
fn a_change_for_a_binding_that_is_over_does_nothing() {
    for (name, change) in CHANGES {
        let s = setup(Vec::new());
        let old = now(&s);
        s.library.relogin();
        s.events.0.lock().unwrap().clear();
        let job = change(&s.library, old);
        assert_eq!(job.state, JobState::Cancelled, "{name}");
        assert_eq!(job.text.as_deref(), Some(CHANGED), "{name}");
        assert_eq!(job.generation, old, "{name}");
        assert!(!job.label.is_empty(), "{name}");
        assert_eq!(s.events.all(), [], "{name}");
        assert_eq!(requests(&s), [""; 0], "{name}");
        // Neither for one that is not there yet.
        assert_eq!(change(&s.library, old + 2).state, JobState::Cancelled);
        assert_eq!(requests(&s), [""; 0], "{name}");
    }
}

#[test]
fn a_change_ends_with_the_binding_it_began_in() {
    for (name, change) in CHANGES {
        // At its first event.
        let s = setup_watched(
            Vec::new(),
            |_, _, _| {},
            |event, library| {
                // The other events come while the library binds, and it must not be asked then.
                let is_job = matches!(event, LibraryEvent::Job { .. });
                if is_job && library.binding().generation == 1 {
                    library.relogin();
                }
            },
        );
        s.events.0.lock().unwrap().clear();
        let job = change(&s.library, 1);
        assert_eq!(job.state, JobState::Cancelled, "{name}");
        assert_eq!(requests(&s), [""; 0], "{name}");
        let told = job_events(&s);
        assert_eq!(told.len(), 2, "{name}");
        assert!(told.iter().all(|job| job.generation == 1), "{name}");
    }
}

#[test]
fn a_new_binding_after_the_look_into_the_bin_deletes_nothing() {
    let answers = vec![entry(&file(5, PATH, MD5_A)), bin(&[]), deleted(PATH)];
    let s = setup_hooked(answers, |n, _, library| {
        if n == 1 {
            library.relogin();
        }
    });
    let (job, look) = s.library.within(1).delete(&Which::Id(5));
    assert_eq!(job.state, JobState::Cancelled);
    assert!(look.is_none());
    assert_eq!(requests(&s), ["GET /entries/5", "GET /recycle"]);
}

#[test]
fn a_question_stays_when_its_answer_is_for_another_binding() {
    let taken = answer(
        "409 Conflict",
        &json!({"error": "name_taken", "existing": "b.note"}).to_string(),
    );
    let s = setup(vec![
        taken,
        ok(json!({"id": 5, "path": "NOTE/Note/c.note", "kind": "file", "seqs": [30]})),
    ]);
    let asks = s.library.within(1).restore(KEY, None);
    assert_eq!(asks.state, JobState::Asking);
    let refused = s.library.within(2).restore(KEY, Some("NOTE/Note/c.note"));
    assert_eq!(refused.state, JobState::Cancelled);
    assert_ne!(refused.id, asks.id);
    // The job that asks goes on with the answer of its own binding.
    let job = s.library.within(1).restore(KEY, Some("NOTE/Note/c.note"));
    assert_eq!((job.id, job.state), (asks.id, JobState::Done));
}

#[test]
fn something_without_an_id_is_looked_up_in_the_same_session() {
    let moved = |path: &str| ok(json!({"id": 5, "path": path, "seqs": [30], "removed": []}));
    let s = setup(vec![
        entry(&file(5, PATH, MD5_A)),
        moved("NOTE/Note/c.note"),
        entry(&file(5, PATH, MD5_A)),
        moved("NOTE/Note/a/b.note"),
    ]);
    let here = s.library.within(1);
    let which = at(PATH, EntryKind::File);
    let job = here.rename(&which, "c.note");
    assert_eq!(job.state, JobState::Done);
    assert_eq!(job.result.as_deref(), Some("NOTE/Note/c.note"));
    let job = here.move_to(&which, "NOTE/Note/a");
    assert_eq!(job.result.as_deref(), Some("NOTE/Note/a/b.note"));
    let look = "GET /entries?path=NOTE%2FNote%2Fb.note";
    assert_eq!(requests(&s), [look, "POST /move", look, "POST /move"]);
}

#[test]
fn another_kind_of_thing_at_the_path_is_left_alone() {
    let s = setup(vec![
        entry(&folder(5, PATH)),
        entry(&file(5, PATH, MD5_A)),
        not_found(),
        entry(&folder(5, PATH)),
        entry(&folder(5, PATH)),
    ]);
    let here = s.library.within(1);
    let (is_file, is_folder) = (at(PATH, EntryKind::File), at(PATH, EntryKind::Folder));
    let gone = "This file is not there anymore.";
    let no_file = Some(gone);
    let (job, look) = here.delete(&is_file);
    assert_eq!(
        (job.state, job.text.as_deref()),
        (JobState::Failed, no_file)
    );
    assert!(look.is_none());
    let job = here.rename(&is_folder, "c");
    let no_folder = Some("This folder is not there anymore.");
    assert_eq!(job.text.as_deref(), no_folder);
    let job = here.move_to(&is_file, "NOTE/Note/a");
    assert_eq!(job.text.as_deref(), no_file);
    let answer = here.download(&is_file);
    assert_eq!(answer.unwrap_err(), gone);
    // Only the looks went out.
    assert_eq!(requests(&s).len(), 4);
}

#[test]
fn a_look_finds_the_id_at_a_path() {
    let is_file = EntryKind::File;
    let s = setup(vec![
        entry(&file(5, PATH, MD5_A)),
        not_found(),
        entry(&folder(5, PATH)),
        // Another spelling: then it goes by its path as before.
        entry(&file(5, "NOTE/Note/B.note", MD5_A)),
        answer("500 Internal Server Error", r#"{"error":"internal"}"#),
        entry(&folder(6, "NOTE/Note/a")),
    ]);
    let here = s.library.within(1);
    assert_eq!(here.look_up(PATH, is_file), Ok(Some(5)));
    assert_eq!(here.look_up(PATH, is_file), Ok(None));
    assert_eq!(here.look_up(PATH, is_file), Ok(None));
    assert!(here.look_up(PATH, is_file).is_err());
    assert!(here.look_up(PATH, is_file).is_err());
    let folder = here.look_up("NOTE/Note/a", EntryKind::Folder);
    assert_eq!(folder, Ok(Some(6)));
    let asked = requests(&s);
    assert_eq!(asked[0], "GET /entries?path=NOTE%2FNote%2Fb.note");
    assert_eq!(asked.len(), 6);
    s.library.relogin();
    assert_eq!(here.look_up(PATH, is_file), Err(CHANGED.to_owned()));
    assert_eq!(requests(&s), [""; 0]);
}

/// What the server says to them is news for the whole library, as with every other call.
#[test]
fn a_look_and_empty_tell_how_the_library_is() {
    type Act = fn(&Within<'_>);
    let acts: [(&str, Act); 2] = [
        ("look", |l| {
            let _ = l.look_up(PATH, EntryKind::File);
        }),
        ("empty", |l| {
            l.empty_bin();
        }),
    ];
    let refused = answer("401 Unauthorized", r#"{"error":"token_refused"}"#);
    let silent = answer("503 Service Unavailable", "");
    for (name, act) in acts {
        for (said, state) in [
            (&silent, LibraryState::Unreachable),
            (&refused, LibraryState::Refused),
        ] {
            let s = setup(vec![said.clone()]);
            act(&s.library.within(1));
            assert_eq!(s.library.state().unwrap().state, state, "{name}");
        }
    }
}

/// The user saw a file at a path. Something else there, or the same one elsewhere, is not it.
#[test]
fn what_a_look_found_counts_only_at_its_path() {
    let found = Which::Found {
        id: 5,
        path: PATH.to_owned(),
        kind: EntryKind::File,
    };
    type Act = fn(&Within<'_>, &Which) -> Option<String>;
    let acts: [(&str, Act); 4] = [
        ("rename", |l, which| l.rename(which, "c.note").text),
        ("move", |l, which| l.move_to(which, "NOTE/Note/a").text),
        ("delete", |l, which| l.delete(which).0.text),
        ("download", |l, which| l.download(which).err()),
    ];
    for (name, act) in acts {
        let s = setup(vec![
            entry(&file(5, "NOTE/Note/a/b.note", MD5_A)),
            entry(&folder(5, PATH)),
            not_found(),
        ]);
        let here = s.library.within(1);
        for _ in 0..3 {
            let why = act(&here, &found);
            let gone = "This file is not there anymore.";
            assert_eq!(why.as_deref(), Some(gone), "{name}");
        }
        assert_eq!(requests(&s), ["GET /entries/5"; 3], "{name}");
    }
    let s = setup(vec![
        entry(&file(5, PATH, MD5_A)),
        ok(json!({"id": 5, "path": "NOTE/Note/c.note", "seqs": [30], "removed": []})),
    ]);
    let job = s.library.within(1).rename(&found, "c.note");
    assert_eq!(job.state, JobState::Done);
    assert_eq!(requests(&s), ["GET /entries/5", "POST /move"]);
    assert_eq!(format!("{found:?}"), "Found(..)");
}

#[test]
fn a_delete_says_where_it_was_and_finds_it_in_the_bin() {
    // It was moved since the window listed it, and once more before the delete: the path of the
    // answer counts.
    let now_at = "NOTE/Note/a/b.note";
    let s = setup(vec![
        entry(&file(5, "NOTE/Note/c/b.note", MD5_A)),
        bin(&[item("EXPORT/x.pdf", 3)]),
        deleted(now_at),
        bin(&[item(PATH, 9), item(now_at, 9), item("EXPORT/x.pdf", 3)]),
    ]);
    s.events.0.lock().unwrap().clear();
    let (job, look) = s.library.within(1).delete(&at(PATH, EntryKind::File));
    assert_eq!(job.state, JobState::Done);
    assert_eq!(job.result.as_deref(), Some(now_at));
    let key = look.expect("no look").key();
    assert_eq!(key, Some(format!("9/{now_at}")));
    // Its row is there before the first request.
    let told = job_events(&s);
    assert_eq!(told[0].state, JobState::Running);
    assert_eq!(told[0].label, "Delete");
}

#[test]
fn no_look_into_the_bin_holds_a_delete_back() {
    let broken = || answer("500 Internal Server Error", r#"{"error":"internal"}"#);
    let s = setup(vec![
        entry(&file(5, PATH, MD5_A)),
        broken(),
        deleted(PATH),
        entry(&file(5, PATH, MD5_A)),
        bin(&[]),
        deleted(PATH),
        broken(),
        entry(&file(5, PATH, MD5_A)),
        bin(&[]),
        deleted(PATH),
    ]);
    let here = s.library.within(1);
    let (job, look) = here.delete(&Which::Id(5));
    assert_eq!(job.state, JobState::Done);
    assert!(look.is_none());
    let (job, look) = here.delete(&Which::Id(5));
    assert_eq!(job.state, JobState::Done);
    assert_eq!(look.unwrap().key(), None);
    // The bin of a later binding is not looked at.
    let (_, look) = here.delete(&Which::Id(5));
    requests(&s);
    s.library.relogin();
    assert_eq!(look.unwrap().key(), None);
    assert_eq!(requests(&s), [""; 0]);
}

/// The bin does not answer before the delete goes on.
#[test]
fn the_look_before_a_delete_does_not_wait_long() {
    let answers = vec![entry(&file(5, PATH, MD5_A)), bin(&[]), deleted(PATH)];
    let (go, wait) = channel::<()>();
    let hook = move |n: usize, _: &Request, _: &Library| {
        if n == 1 {
            let _ = wait.recv_timeout(Duration::from_secs(20));
        }
    };
    let watch = move |event: &LibraryEvent, _: &Library| {
        // The job has its name after the look.
        if matches!(event, LibraryEvent::Job { job } if job.label == "Delete b.note") {
            let _ = go.send(());
        }
    };
    let s = setup_limited(answers, hook, watch, Duration::from_millis(20));
    let (job, look) = s.library.within(1).delete(&Which::Id(5));
    assert_eq!(job.state, JobState::Done);
    assert!(look.is_none());
    // A slow bin says nothing about the server.
    assert_eq!(s.library.state().unwrap().state, LibraryState::Ready);
}

#[test]
fn the_other_calls_are_for_one_binding_too() {
    let s = setup(vec![bin(&[item(PATH, 9)])]);
    let paths = || vec![PathBuf::from("/nowhere/a.pdf")];
    let here = s.library.within(1);
    assert_eq!(here.recycle(None).unwrap().items.len(), 1);
    assert_eq!(here.add_files(Vec::new()), Err(NOTHING.to_owned()));
    let drop = here.add_files(paths()).unwrap();
    requests(&s);
    s.library.relogin();
    let changed = || CHANGED.to_owned();
    assert_eq!(here.add_files(paths()), Err(changed()));
    assert_eq!(here.upload(drop, NOTE, false, None), Err(changed()));
    // Also with a drop of the binding that is there now.
    let drop = s.library.within(2).add_files(paths()).unwrap();
    assert_eq!(here.upload(drop, NOTE, false, None), Err(changed()));
    assert!(s.library.within(2).upload(drop, NOTE, false, None).is_ok());
    assert_eq!(here.recycle(None), Err(LibraryError::Changed));
    assert_eq!(here.download(&Which::Id(5)).unwrap_err(), changed());
    assert_eq!(requests(&s), [""; 0]);
}

#[test]
fn a_binding_says_its_number_and_its_account() {
    let s = setup(vec![
        tree(10, &[file(5, PATH, MD5_A)], Some("t1:b")),
        not_found(),
    ]);
    let first = s.library.binding();
    assert_eq!(first.generation, 1);
    let account = first.account.clone().expect("no account");
    assert!(account.ends_with("|jordi"));
    assert!(!format!("{first:?}").contains("jordi"));
    assert_eq!(s.list(NOTE, None).folder.generation, 1);
    assert!(s.library.list("NOTE/Note/x", None, false).is_err());
    s.library.relogin();
    let second = Binding {
        generation: 2,
        account: Some(account),
    };
    assert_eq!(s.library.binding(), second);
    let relist = LibraryEvent::Relist {
        leave: false,
        binding: second,
    };
    let all = s.events.all();
    assert_eq!(all.last(), Some(&relist));
    let folders: Vec<_> = all
        .iter()
        .filter_map(|event| match event {
            LibraryEvent::Folder { folder, .. } => Some(folder.generation),
            _ => None,
        })
        .collect();
    assert_eq!(folders, [1, 1]);
}

/// The bin is not looked through for a window that shows another binding by then.
#[test]
fn a_look_ends_with_its_binding() {
    let answers = vec![
        entry(&file(5, PATH, MD5_A)),
        bin(&[]),
        deleted(PATH),
        bin(&[item(PATH, 9)]),
    ];
    let s = setup(answers);
    let (job, look) = s.library.within(1).delete(&Which::Id(5));
    assert_eq!(job.state, JobState::Done);
    assert_eq!(requests(&s).len(), 3);
    s.library.relogin();
    assert_eq!(look.unwrap().key(), None);
    assert_eq!(requests(&s), [""; 0]);
}

/// Items of the bin with a path and the time of the delete.
fn items(of: &[(&str, i64)]) -> Vec<RecycleItem> {
    let item = |(path, at): &(&str, i64)| serde_json::from_value(item(path, *at)).unwrap();
    of.iter().map(item).collect()
}

#[test]
fn what_was_deleted_is_found_only_when_it_is_sure() {
    let (a, b) = ("INBOX/a.pdf", "INBOX/b.pdf");
    let find = |before: &[(&str, i64)], after: &[(&str, i64)]| {
        found_in_bin(&items(before), &items(after), a)
    };
    let key = Some("9/INBOX/a.pdf".to_owned());
    assert_eq!(find(&[], &[(a, 9)]), key);
    assert_eq!(find(&[(a, 3)], &[(a, 9), (a, 3)]), key);
    assert_eq!(find(&[(b, 3)], &[(b, 10), (a, 9), (b, 3)]), key);
    // At the same time as another one.
    assert_eq!(find(&[(b, 9)], &[(a, 9), (b, 9)]), key);
    // None or two of them.
    assert_eq!(find(&[(a, 3)], &[(a, 3)]), None);
    assert_eq!(find(&[], &[(a, 9), (a, 8)]), None);
    assert_eq!(find(&[], &[("INBOX/a.pdf/x", 9)]), None);
    // Older than what was the newest: it came in from a page that was not looked at.
    assert_eq!(find(&[(b, 9)], &[(b, 9), (a, 3)]), None);
}
