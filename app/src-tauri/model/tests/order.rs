//! What is done with one file after the other, and in which binding of the library.

mod common;

use common::both::Both;
use common::office::*;
use common::window::{ACCOUNT, folder};
use notedown_app_core::library::{JobKind, JobState, Which};
use notedown_app_model::actions::{FolderAt, Item};
use notedown_app_model::file_command::{CHANGED, Doing, FileCommand};
use notedown_app_model::jobs::{
    AskChoice, CLEAR_AFTER_MS, DOWNLOAD_CLEAR_AFTER_MS, JobAction, Tone,
};
use notedown_app_model::rows::RowKind;

const NONE: [&str; 0] = [];
const GONE: &str = "This is not there anymore.";

/// Another file than the one of [`item`].
fn other(path: &str, id: u64) -> Item {
    Item {
        id: Some(id),
        ..item(path)
    }
}

/// The texts of the rows, with the buttons.
fn texts(o: &mut Office) -> Vec<String> {
    let rows = o.rows().into_iter();
    rows.map(|row| {
        let buttons: Vec<_> = row.actions.iter().map(|action| action.text()).collect();
        format!("{}: {} {}", row.label, row.text, buttons.join(" "))
            .trim_end()
            .to_owned()
    })
    .collect()
}

// One change at a time.

#[test]
fn the_second_change_of_a_file_waits_for_the_first() {
    let mut b = Both::new();
    b.w.show("INBOX/a");
    let a = item("INBOX/a");
    b.act(|w| w.rename(&a, "b"));
    b.act(|w| w.rename(&a, "c"));
    b.act(|w| w.rename(&a, "c"));
    b.act(|w| w.move_to(&a, "EXPORT"));
    assert_eq!(b.asked(), ["rename INBOX/a to b"]);
    assert_eq!(
        texts(&mut b.o),
        [
            "Rename a to c: Waiting to start. Cancel",
            "Move a to EXPORT: Waiting to start. Cancel"
        ]
    );
    assert_eq!(b.o.rows()[0].tone, Tone::Running);
    // The next one takes it where it is by then.
    b.ends(done(1, Some("INBOX/b")), None);
    assert_eq!(b.asked(), ["rename INBOX/b to c"]);
    assert_eq!(b.w.library.place().at(), &folder("INBOX/b"));
    assert_eq!(
        b.o.rows().len(),
        2,
        "the core tells the row of the one that runs"
    );
    b.ends(done(2, Some("INBOX/c")), None);
    assert_eq!(b.asked(), ["move INBOX/c to EXPORT"]);
    b.ends(done(3, Some("EXPORT/c")), None);
    assert_eq!(b.asked(), NONE);
    assert_eq!(b.w.library.place().at(), &folder("EXPORT/c"));
}

#[test]
fn which_changes_wait_for_each_other() {
    let dir = |path: &str, id| Item {
        kind: RowKind::Folder,
        ..other(path, id)
    };
    let new = |path: &str| Doing::NewFolder {
        parent: path.to_owned(),
        name: "n".to_owned(),
    };
    let rename = |item: Item| Doing::Rename {
        item,
        name: "n".to_owned(),
    };
    let to = |item: Item, to: &str| Doing::Move {
        item,
        to: to.to_owned(),
    };
    let delete = |item: Item| Doing::Delete { item };
    let start = |o: &mut Office, what: &Doing| match what.clone() {
        Doing::NewFolder { parent, name } => o.act(|w| w.new_folder(&into(&parent), &name)),
        Doing::Rename { item, name } => o.act(|w| w.rename(&item, &name)),
        Doing::Move { item, to } => o.act(|w| w.move_to(&item, &to)),
        Doing::Delete { item } => o.act(|w| w.delete(&item)),
        Doing::Restore { .. } | Doing::EmptyBin => unreachable!(),
    };
    let by_path = |path: &str| Item {
        id: None,
        ..item(path)
    };
    for (one, two, waits) in [
        // The same file, also when only one place knows its number, and a file by two paths.
        (
            rename(other("INBOX/a", 1)),
            delete(other("INBOX/a", 1)),
            true,
        ),
        (
            rename(other("INBOX/a", 1)),
            delete(by_path("INBOX/a")),
            true,
        ),
        (
            rename(other("INBOX/a", 1)),
            delete(other("EXPORT/x", 1)),
            true,
        ),
        // A folder above it.
        (
            rename(dir("INBOX/a", 1)),
            delete(other("INBOX/a/x", 2)),
            true,
        ),
        // Something goes into a folder that changes.
        (rename(dir("INBOX/a", 1)), new("INBOX/a/b"), true),
        (
            delete(dir("INBOX/a", 1)),
            to(other("INBOX/x", 2), "INBOX/a"),
            true,
        ),
        // These have nothing to do with each other.
        (
            rename(other("INBOX/a", 1)),
            delete(other("INBOX/b", 2)),
            false,
        ),
        (
            rename(dir("INBOX/a", 1)),
            delete(other("INBOX/ab", 2)),
            false,
        ),
        (
            delete(by_path("INBOX/a")),
            delete(by_path("INBOX/b")),
            false,
        ),
        (new("INBOX/a"), new("INBOX/a/b"), false),
        (new("INBOX"), rename(dir("INBOX/a", 1)), false),
        (
            to(other("INBOX/x", 1), "EXPORT"),
            to(other("INBOX/y", 2), "EXPORT"),
            false,
        ),
    ] {
        for (first, then) in [(&one, &two), (&two, &one)] {
            let mut o = Office::new();
            assert_eq!(start(&mut o, first).len(), 1);
            let asked = start(&mut o, then).len();
            let what = (said_of(first), said_of(then));
            assert_eq!(
                (asked, o.rows().len()),
                if waits { (0, 1) } else { (1, 0) },
                "{what:?}"
            );
        }
    }
}

fn said_of(what: &Doing) -> &str {
    match what {
        Doing::NewFolder { parent, .. } => parent,
        Doing::Rename { item, .. } | Doing::Move { item, .. } | Doing::Delete { item } => {
            &item.path
        }
        Doing::Restore { key, .. } => key,
        Doing::EmptyBin => "",
    }
}

/// The third one has to do with the second, and only the second waits for the first.
#[test]
fn nothing_overtakes_what_waits() {
    let mut o = Office::new();
    let (a, x) = (other("INBOX/a", 1), other("INBOX/x", 2));
    o.act(|w| w.rename(&a, "b"));
    assert_eq!(o.act(|w| w.move_to(&x, "INBOX/a")), NONE);
    assert_eq!(o.act(|w| w.delete(&x)), NONE);
    let next = o.ends(done(1, Some("INBOX/b")), None);
    assert_eq!(next, ["move INBOX/x to INBOX/b"]);
    let next = o.ends(done(2, Some("INBOX/b/x")), None);
    assert_eq!(next, ["delete INBOX/b/x"]);
}

#[test]
fn what_waits_goes_on_after_a_change_that_failed() {
    for fails in [true, false] {
        let mut o = Office::new();
        let a = item("INBOX/a.pdf");
        o.act(|w| w.rename(&a, "b.pdf"));
        o.act(|w| w.delete(&a));
        let next = if fails {
            o.ends(failed(change(1, JobState::Failed), "no"), None)
        } else {
            let (ask, now) = (o.change(), o.now);
            o.act(|w| w.changed(ask, Err("no".to_owned()), now))
        };
        assert_eq!(next, ["delete INBOX/a.pdf"]);
    }
}

#[test]
fn what_waits_in_a_deleted_folder_says_that_it_is_gone() {
    let mut o = Office::new();
    let a = item("INBOX/a");
    o.act(|w| w.delete(&a));
    o.act(|w| w.rename(&a, "b"));
    o.act(|w| w.new_folder(&into("INBOX/a"), "n"));
    assert_eq!(o.ends(done(1, Some("INBOX/a")), None), NONE);
    let gone = |label: &str| format!("{label}: {GONE} Clear");
    let rows = texts(&mut o);
    assert_eq!(rows[1..], [gone("Rename a to b"), gone("New folder n")]);
}

#[test]
fn what_waits_can_be_cancelled() {
    let mut o = Office::new();
    let (a, x) = (other("INBOX/a", 1), other("INBOX/x", 2));
    o.act(|w| w.rename(&a, "b"));
    o.act(|w| w.move_to(&x, "INBOX/a"));
    o.act(|w| w.delete(&x));
    let ids = o.ids();
    // The core does not know it. What waited only for it starts.
    assert_eq!(o.press(ids[0], JobAction::Cancel), ["delete INBOX/x"]);
    assert_eq!(texts(&mut o), ["Move x to a: Cancelled."]);
    assert_eq!(o.press(ids[0], JobAction::Cancel), NONE);
    o.after(CLEAR_AFTER_MS);
    assert_eq!(o.ids(), [0; 0]);
    assert_eq!(o.ends(done(1, Some("INBOX/b")), None), NONE);
}

#[test]
fn a_restore_waits_too() {
    let key = "1/INBOX/a/x.pdf";
    let with = || Both::with(&[deleted("INBOX/a/x.pdf", 1)]);
    // Its folder is renamed.
    let mut b = with();
    b.act(|w| w.rename(&item("INBOX/a"), "b"));
    b.act(|w| w.restore(key));
    assert_eq!(b.asked(), ["rename INBOX/a to b"]);
    assert!(b.o.work.bin.restoring(key).unwrap().is_busy());
    // Cancelled, it can begin again.
    let row = b.o.ids()[0];
    b.act(|w| w.press(row, JobAction::Cancel, false));
    assert!(b.o.work.bin.restoring(key).is_none());
    b.act(|w| w.restore(key));
    b.ends(done(1, Some("INBOX/b")), None);
    assert_eq!(b.asked(), [format!("restore {key}")]);
}

/// Empty would delete for good what the question did not name. So it is off while something can
/// change the bin, it never waits, and a question that is open ends.
#[test]
fn nothing_is_emptied_while_the_bin_changes() {
    let (x, y) = (deleted("INBOX/x.pdf", 1), deleted("INBOX/y.pdf", 2));
    let undo = |b: &mut Both| {
        b.act(|w| w.delete(&other("INBOX/z.pdf", 9)));
        b.ends(done(1, None), Some("3/INBOX/z.pdf"));
        b.page(
            &[deleted("INBOX/z.pdf", 3), deleted("INBOX/x.pdf", 1)],
            None,
        );
        b.asked();
    };
    type Act = fn(&mut Both);
    // The change that is done before, and the one that changes the bin.
    let changes: [(&str, Act, Act); 5] = [
        (
            "a restore",
            |_| {},
            |b| b.act(|w| w.restore("1/INBOX/x.pdf")),
        ),
        (
            "a restore that waits",
            |b| b.act(|w| w.rename(&other("INBOX", 3), "IN")),
            |b| b.act(|w| w.restore("1/INBOX/x.pdf")),
        ),
        (
            "a delete",
            |_| {},
            |b| {
                b.act(|w| w.delete(&other("INBOX/a.pdf", 4)));
            },
        ),
        (
            "a delete that waits",
            |b| b.act(|w| w.rename(&other("INBOX/a.pdf", 4), "b.pdf")),
            |b| b.act(|w| w.delete(&other("INBOX/a.pdf", 4))),
        ),
        (
            "an undo",
            |_| {},
            |b| {
                b.act(|w| w.press(1, JobAction::Undo, false));
            },
        ),
    ];
    for (name, before, change) in changes {
        let mut b = Both::with(&[y.clone(), x.clone()]);
        if name == "an undo" {
            undo(&mut b);
        }
        before(&mut b);
        assert!(b.o.work.bin.can_empty(), "{name}");
        b.o.work.ask_empty();
        let question = b.question().expect(name);
        change(&mut b);
        assert_eq!(b.question(), None, "{name}");
        assert!(!b.o.work.bin.can_empty(), "{name}");
        b.o.work.ask_empty();
        assert_eq!(b.question(), None, "{name}");
        b.asked();
        // An answer that was on its way.
        b.act(|w| w.answer_empty(&question, AskChoice::Yes));
        assert!(!b.o.work.bin.is_emptying(), "{name}");
        // A list that comes meanwhile does not bring it back.
        b.recycle();
        b.page(&[deleted("INBOX/new.pdf", 8), y.clone(), x.clone()], None);
        assert!(!b.o.work.bin.can_empty(), "{name}");
        assert!(!b.asked().contains(&"empty".to_owned()), "{name}");
    }
}

/// The list is the one of before until it came anew, also when the core says nothing of its own.
#[test]
fn empty_is_on_again_with_the_list_after_the_change() {
    let (x, y) = (deleted("INBOX/x.pdf", 1), deleted("INBOX/y.pdf", 2));
    let lost = |b: &mut Both| {
        let (ask, now) = (b.o.change(), b.o.now);
        b.act(|w| w.changed(ask, Err("no".to_owned()), now));
    };
    type Act = Box<dyn Fn(&mut Both)>;
    let restore = || -> Act { Box::new(|b| b.act(|w| w.restore("1/INBOX/x.pdf"))) };
    let delete = || -> Act { Box::new(|b| b.act(|w| w.delete(&other("INBOX/a.pdf", 4)))) };
    let ways: [(&str, Act, Act); 5] = [
        (
            "restored",
            restore(),
            Box::new(|b| b.ends(done(1, Some("INBOX/x.pdf")), None)),
        ),
        ("a restore without an answer", restore(), Box::new(lost)),
        (
            "deleted",
            delete(),
            Box::new(|b| b.ends(done(1, None), None)),
        ),
        ("a delete without an answer", delete(), Box::new(lost)),
        (
            "a delete that failed",
            delete(),
            Box::new(|b| b.ends(failed(change(1, JobState::Failed), "no"), None)),
        ),
    ];
    for (name, begin, end) in ways {
        let mut b = Both::with(&[y.clone(), x.clone()]);
        begin(&mut b);
        b.asked();
        end(&mut b);
        assert!(!b.o.work.bin.can_empty(), "{name}");
        assert_eq!(b.asked(), ["bin first"], "{name}");
        b.page(&[deleted("INBOX/new.pdf", 8), y.clone()], None);
        b.o.work.ask_empty();
        let text = b.question().expect(name).text;
        assert_eq!(text, "Delete 2\u{a0}items for good? This cannot be undone.");
    }
}

/// A restore that asks for a name does nothing until the user goes on.
#[test]
fn a_restore_that_asks_does_not_hold_empty_back() {
    let key = "1/INBOX/x.pdf";
    let mut b = Both::with(&[deleted("INBOX/x.pdf", 1)]);
    b.act(|w| w.restore(key));
    let asks = notedown_app_core::library::Job {
        state: JobState::Asking,
        ..change(1, JobState::Running)
    };
    b.ends(asks, None);
    assert!(b.o.work.bin.restoring(key).unwrap().field.is_some());
    b.o.work.ask_empty();
    assert!(b.question().is_some());
    b.o.work
        .bin
        .restoring(key)
        .unwrap()
        .field
        .as_mut()
        .unwrap()
        .text = "z.pdf".to_owned();
    b.act(|w| w.name_restored(key));
    assert_eq!(b.question(), None);
    assert!(!b.o.work.bin.can_empty());
}

/// A delete that waits for Empty comes into the bin after it.
#[test]
fn a_delete_waits_for_empty() {
    let mut b = Both::with(&[deleted("INBOX/x.pdf", 1)]);
    b.empties(AskChoice::Yes);
    b.act(|w| w.delete(&item("INBOX/c.pdf")));
    // A new folder has nothing to do with the bin.
    b.act(|w| w.new_folder(&into("INBOX"), "n"));
    assert_eq!(b.asked(), ["empty", "new folder n in INBOX"]);
    b.ends(done(1, None), None);
    assert!(b.asked().contains(&"delete INBOX/c.pdf".to_owned()));
}

// The delete and its Undo.

#[test]
fn a_delete_shows_at_once_and_its_undo_as_soon_as_it_is_known() {
    let mut b = Both::new();
    b.w.show("INBOX");
    b.w.click("b.note");
    b.act(|w| w.delete(&item("INBOX/b.note")));
    let ask = b.o.change();
    let job = done(1, Some("INBOX/b.note"));
    let look = ask.look(&job);
    b.hear(job.clone());
    let ended = notedown_app_model::file_command::Ended { job, looks: true };
    let now = b.o.now;
    b.act(|w| w.changed(ask, Ok(ended), now));
    // The note closed, and the row is there.
    assert_eq!(b.w.note(), None);
    assert_eq!(texts(&mut b.o), ["file 1.pdf: Done."]);
    // It stays while the bin is looked through. After that it has its whole time.
    b.o.after(20 * CLEAR_AFTER_MS);
    assert_eq!(b.o.ids(), [1]);
    assert_eq!(b.o.work.next_change_ms(), None);
    let now = b.o.now;
    b.act(|w| w.looked(look, Some("5/INBOX/b.note".to_owned()), now));
    b.o.after(CLEAR_AFTER_MS - 1);
    assert_eq!(b.o.row(1).unwrap().actions, [JobAction::Undo]);
    b.asked();
    b.act(|w| w.press(1, JobAction::Undo, false));
    assert_eq!(b.asked(), ["restore 5/INBOX/b.note"]);
    b.o.after(1);
    assert_eq!(b.o.ids(), [0; 0]);
}

#[test]
fn a_delete_that_is_not_found_in_the_bin_has_no_undo() {
    let mut o = Office::new();
    o.act(|w| w.delete(&item("INBOX/b.note")));
    let ask = o.change();
    let job = done(1, Some("INBOX/b.note"));
    let look = ask.look(&job);
    let (now, looks) = (o.now, true);
    let ended = notedown_app_model::file_command::Ended { job, looks };
    o.act(|w| w.changed(ask, Ok(ended), now));
    o.after(CLEAR_AFTER_MS + 1);
    assert_eq!(o.ids(), [1]);
    let now = o.now;
    o.act(|w| w.looked(look, None, now));
    // It was there for long enough.
    o.after(0);
    assert_eq!(o.ids(), [0; 0]);
}

// Bindings.

/// The window showed it before the library bound again. The core would do nothing, too.
#[test]
fn nothing_of_an_earlier_binding_is_done() {
    type Act = fn(&mut Office, u64) -> Vec<String>;
    let acts: [(&str, Act); 6] = [
        ("new folder", |o, generation| {
            let path = "INBOX".to_owned();
            o.act(|w| w.new_folder(&FolderAt { path, generation }, "n"))
        }),
        ("rename", |o, generation| {
            o.act(|w| {
                w.rename(
                    &Item {
                        generation,
                        ..item("INBOX/a")
                    },
                    "b",
                )
            })
        }),
        ("move", |o, generation| {
            o.act(|w| {
                w.move_to(
                    &Item {
                        generation,
                        ..item("INBOX/a")
                    },
                    "EXPORT",
                )
            })
        }),
        ("delete", |o, generation| {
            o.act(|w| {
                w.delete(&Item {
                    generation,
                    ..item("INBOX/a")
                })
            })
        }),
        ("download", |o, generation| {
            o.act(|w| {
                w.download(&Item {
                    generation,
                    ..item("INBOX/a")
                })
            })
        }),
        ("upload", |o, generation| {
            let path = "INBOX".to_owned();
            let folder = FolderAt { path, generation };
            o.act(|w| w.add_files(vec!["/tmp/a".into()], Some(&folder)))
        }),
    ];
    for leave in [false, true] {
        for (what, act) in &acts {
            let mut o = Office::new();
            o.relist(leave);
            assert_eq!(act(&mut o, 1), NONE, "{what}");
            assert_eq!(o.work.notice(), Some(CHANGED), "{what}");
            assert!(o.rows().is_empty());
            // The one of now goes, with its number.
            assert_eq!(act(&mut o, 2).len(), 1, "{what}");
            let generation = match &o.held[0] {
                FileCommand::Change(ask) => ask.generation(),
                FileCommand::Download(ask) => ask.generation(),
                FileCommand::Upload(ask) => ask.generation(),
                _ => unreachable!(),
            };
            assert_eq!(generation, 2, "{what}");
        }
    }
}

/// The window hears of a binding before the jobs do.
#[test]
fn an_item_of_a_newer_binding_can_come_first() {
    let mut o = Office::new();
    let mine = Item {
        generation: 2,
        ..item("INBOX/a")
    };
    assert_eq!(o.act(|w| w.delete(&mine)), ["delete INBOX/a"]);
    o.act(|w| w.rename(&mine, "b"));
    o.act(|w| w.delete(&other("INBOX/old", 9)));
    // Another account. What is of it stays, and all else goes.
    o.relist(true);
    assert_eq!(texts(&mut o), ["Rename a to b: Waiting to start. Cancel"]);
    let next = o.answer(failed(change(4, JobState::Failed), "no"), None);
    assert_eq!(next, ["rename INBOX/a to b"]);
    // The answer for the old one says nothing.
    let old = o
        .held
        .iter()
        .position(|command| matches!(command, FileCommand::Change(ask) if ask.generation() == 1));
    let FileCommand::Change(ask) = o.held.remove(old.unwrap()) else {
        panic!()
    };
    let now = o.now;
    o.act(|w| w.changed(ask, Err("INBOX/old".to_owned()), now));
    assert_eq!(o.work.notice(), None);
}

#[test]
fn what_waits_is_not_done_in_the_next_binding() {
    let start = || {
        let mut o = Office::new();
        o.act(|w| w.rename(&item("INBOX/a"), "b"));
        o.act(|w| w.delete(&item("INBOX/a")));
        o
    };
    let mut o = start();
    assert_eq!(o.relist(false), NONE);
    assert_eq!(texts(&mut o), [format!("Delete a: {CHANGED}")]);
    assert_eq!(o.ends(done(1, Some("INBOX/b")), None), NONE);
    let mut o = start();
    o.relist(true);
    assert!(o.rows().is_empty());
    assert_eq!(o.answer(done(1, Some("INBOX/b")), None), NONE);
}

/// After a binding that failed the core does not know that the account is another one.
#[test]
fn another_account_is_seen_without_a_word_from_the_core() {
    let mut b = Both::with(&[deleted("INBOX/x", 1)]);
    b.w.show("INBOX");
    b.w.click("b.note");
    b.hear(failed(change(1, JobState::Failed), "x"));
    b.binds(false, "somebody else");
    assert!(b.o.rows().is_empty() && b.o.work.bin.read().is_none());
    assert_eq!(b.w.note(), None);
}

#[test]
fn an_earlier_binding_that_is_told_late_changes_nothing() {
    let mut b = Both::with(&[deleted("INBOX/x", 1)]);
    b.relist(false);
    b.hear(failed(change(1, JobState::Failed), "x"));
    b.w.show("INBOX");
    b.w.click("b.note");
    b.w.hears(1, true, "somebody else");
    b.o.binds(1, true, "somebody else");
    b.tell();
    assert_eq!((b.w.note(), b.o.ids()), (Some("INBOX/b.note"), vec![1]));
    b.act(|w| w.new_folder(&into("INBOX"), "n"));
    assert_eq!(
        b.w.library.notice(),
        Some(CHANGED),
        "the later one still counts"
    );
    // The binding of the first look can be older than the event before it, or newer.
    let first = |b: &mut Both, generation, account| {
        let binding = common::window::binding(generation, account);
        b.w.act(|l| l.first_state(None, &binding));
        b.w.library.folder("INBOX").generation
    };
    let mut b = Both::new();
    assert_eq!(first(&mut b, 0, ACCOUNT), 1);
    assert_eq!(first(&mut b, 5, "somebody else"), 1);
    assert_eq!(first(&mut b, 5, ACCOUNT), 5);
}

/// The items of the window have the number of the listing that they stand in.
#[test]
fn an_item_has_the_binding_of_its_row() {
    use notedown_app_model::actions::Action;
    let mut b = Both::new();
    b.w.show("INBOX");
    b.relist(false);
    b.w.click("c.pdf");
    let item = b.w.library.item_for(Action::Delete).unwrap();
    assert_eq!(item.generation, 2);
    assert!(matches!(item.which(), Which::Id(id) if Some(id) == item.id));
    // The listing of now, while the binding is told already.
    b.w.holding = true;
    b.w.generation = 3;
    b.w.hears(3, false, ACCOUNT);
    assert_eq!(b.w.library.folder_at(None).map(|at| at.generation), Some(3));
    // Of a list without numbers: the path and what is there.
    use notedown_app_core::library::EntryKind;
    for (kind, wanted) in [
        (RowKind::Note, EntryKind::File),
        (RowKind::File, EntryKind::File),
        (RowKind::Folder, EntryKind::Folder),
    ] {
        let item = Item {
            id: None,
            kind,
            ..item.clone()
        };
        let which = item.which();
        assert!(matches!(which, Which::At { path, kind } if kind == wanted && path == item.path));
    }
}

/// The question of a drop belongs to the binding that its files were taken for.
#[test]
fn a_bin_page_and_a_button_carry_their_binding() {
    let mut b = Both::new();
    b.relist(false);
    b.w.act(|l| l.show(notedown_app_model::place::At::Bin));
    b.tell();
    assert_eq!(b.bin_ask().generation(), 2);
}

// Downloads.

#[test]
fn a_double_click_loads_once() {
    let a = item("INBOX/a.pdf");
    let load = |o: &mut Office| o.act(|w| w.download(&a)).len();
    let answers = |o: &mut Office, answer: Result<u64, String>| {
        let Some(FileCommand::Download(ask)) = o.held.pop() else {
            panic!()
        };
        o.act(|w| w.downloaded(ask, answer));
    };
    let mut o = Office::new();
    assert_eq!((load(&mut o), load(&mut o)), (1, 0));
    // Another file at the same time.
    assert_eq!(o.act(|w| w.download(&other("INBOX/b.pdf", 9))).len(), 1);
    o.held.pop();
    answers(&mut o, Ok(4));
    assert_eq!(load(&mut o), 0, "its row is still to come");
    o.hear(job(4, JobKind::Download, JobState::Running));
    assert_eq!(load(&mut o), 0);
    // A small file is there before the second click.
    o.hear(job(4, JobKind::Download, JobState::Done));
    o.after(999);
    assert_eq!(load(&mut o), 0);
    o.after(1);
    assert_eq!(load(&mut o), 1);
    // It can be loaded again after a failure, and when its row is gone.
    answers(&mut o, Err("no".to_owned()));
    assert_eq!(load(&mut o), 1);
    answers(&mut o, Ok(5));
    o.hear(job(5, JobKind::Download, JobState::Failed));
    assert_eq!(load(&mut o), 1);
    answers(&mut o, Ok(6));
    o.hear(job(6, JobKind::Download, JobState::Cancelled));
    o.after(DOWNLOAD_CLEAR_AFTER_MS);
    assert_eq!(load(&mut o), 1);
}

// The clock.

#[test]
fn an_event_after_the_clock_was_set_back_does_not_hide_it() {
    let mut o = Office::new();
    o.hear(change(1, JobState::Done));
    o.now -= 3_600_000;
    o.hear(change(2, JobState::Running));
    o.after(0);
    o.after(CLEAR_AFTER_MS);
    assert_eq!(o.ids(), [2]);
}

/// Without a window the app asks only this, again and again.
#[test]
fn the_time_of_the_next_change_costs_nothing() {
    let mut o = Office::new();
    for id in 1..=2_000 {
        o.hear(upload(id, JobState::Running));
    }
    // Each step of an upload is an event. The rows would be built for each of them.
    let start = std::time::Instant::now();
    for _ in 0..500 {
        o.hear(upload(1, JobState::Running));
        assert_eq!(o.work.next_change_ms(), None);
    }
    println!("{:?}", start.elapsed());
    let most = if cfg!(debug_assertions) { 500 } else { 50 };
    assert!(start.elapsed().as_millis() < most, "{:?}", start.elapsed());
    o.hear(upload(1, JobState::Done));
    assert_eq!(o.work.next_change_ms(), Some(o.now + CLEAR_AFTER_MS));
}
