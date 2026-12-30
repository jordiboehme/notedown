//! The look for the id of a file that a list shows without one: for a menu, a field or a dialog.

mod common;

use common::both::Both;
use common::office::*;
use common::window::{ACCOUNT, Window};
use notedown_app_core::library::{EntryKind, JobState, Which};
use notedown_app_model::actions::{Action, Item};
use notedown_app_model::file_command::{EntryAsk, FileCommand};
use notedown_app_model::jobs::JobAction;
use notedown_app_model::library::{Library, NameAt};
use notedown_app_model::names::End;
use notedown_app_model::place::At;

const NONE: [&str; 0] = [];
const NO_FILE: &str = "This file is not there anymore.";
const NO_FOLDER: &str = "This folder is not there anymore.";
const B: &str = "INBOX/b.note";

/// All notes, whose rows have no id.
fn all() -> Both {
    let mut b = Both::new();
    b.w.act(|l| l.show(At::All));
    b.tell();
    b.asked();
    b
}

/// The item of the menu of this row.
fn menu(w: &mut Window, name: &str) -> Item {
    let id = w.id(name);
    w.act(|l| l.right_click(&id));
    let item = w.library.row_menu().unwrap().item.unwrap();
    assert_eq!(item.id, None);
    item
}

fn held(o: &mut Office) -> EntryAsk {
    let is_look = |command: &FileCommand| matches!(command, FileCommand::LookUp(_));
    let at = o.held.iter().position(is_look).expect("a look");
    match o.held.remove(at) {
        FileCommand::LookUp(ask) => ask,
        _ => unreachable!(),
    }
}

/// A menu whose look is asked for.
fn looks(b: &mut Both, name: &str) -> (Item, EntryAsk) {
    let mut item = menu(&mut b.w, name);
    b.act(|w| w.look_up(&mut item));
    let ask = held(&mut b.o);
    b.asked();
    (item, ask)
}

/// What the core is asked for now, and for which file.
fn which(b: &mut Both) -> Which {
    let which = match b.o.held.pop() {
        Some(FileCommand::Change(ask)) => {
            use notedown_app_model::file_command::Doing::*;
            match ask.what() {
                Rename { item, .. } | Move { item, .. } | Delete { item } => item.which(),
                _ => panic!(),
            }
        }
        Some(FileCommand::Download(ask)) => ask.item().which(),
        _ => panic!("nothing"),
    };
    b.asked();
    which
}

fn is_found(which: &Which, wanted: u64, at: &str) -> bool {
    matches!(which, Which::Found { id, path, kind: EntryKind::File } if *id == wanted && path == at)
}

fn is_at(which: &Which, at: &str) -> bool {
    matches!(which, Which::At { path, kind: EntryKind::File } if path == at)
}

type Act = fn(&mut Both, &Item);
const ACTS: [(&str, Act); 4] = [
    ("rename", |b, item| b.act(|w| w.rename(item, "n.note"))),
    ("move", |b, item| b.act(|w| w.move_to(item, "EXPORT"))),
    ("delete", |b, item| b.act(|w| w.delete(item))),
    ("download", |b, item| b.act(|w| w.download(item))),
];

#[test]
fn a_menu_looks_once_and_its_actions_go_by_the_id() {
    for (name, act) in ACTS {
        let mut b = all();
        let mut item = menu(&mut b.w, "b.note");
        b.act(|w| w.look_up(&mut item));
        b.act(|w| w.look_up(&mut item));
        assert_eq!(b.asked(), ["look up INBOX/b.note"], "{name}");
        let ask = held(&mut b.o);
        assert_eq!((ask.path(), ask.kind()), (B, EntryKind::File));
        assert_eq!(ask.generation(), 1);
        b.act(|w| w.looked_up(ask, Ok(Some(5))));
        act(&mut b, &item);
        assert!(is_found(&which(&mut b), 5, B), "{name}");
    }
    // A row that has its id needs no look.
    let mut b = Both::new();
    b.w.show("INBOX");
    b.w.click("b.note");
    let mut item = b.w.library.item_for(Action::Delete).unwrap();
    b.act(|w| w.look_up(&mut item));
    assert_eq!(b.asked(), NONE);
}

#[test]
fn without_an_answer_it_goes_by_its_path() {
    for (name, act) in ACTS {
        for fails in [false, true] {
            let mut b = all();
            let (item, ask) = looks(&mut b, "b.note");
            if fails {
                b.act(|w| w.looked_up(ask, Err("no".to_owned())));
                assert_eq!(b.w.library.notice(), None, "{name}");
            }
            act(&mut b, &item);
            assert!(is_at(&which(&mut b), B), "{name}");
        }
    }
}

#[test]
fn what_the_look_does_not_find_is_left_alone() {
    for (name, act) in ACTS {
        let mut b = all();
        let (item, ask) = looks(&mut b, "b.note");
        b.act(|w| w.looked_up(ask, Ok(None)));
        // The menu is still open, and nothing is said before the user does something.
        assert_eq!(b.w.library.notice(), None);
        act(&mut b, &item);
        assert_eq!(b.asked(), NONE, "{name}");
        assert_eq!(b.w.library.notice(), Some(NO_FILE), "{name}");
        assert!(b.o.rows().is_empty(), "{name}");
    }
    // No field opens for it either.
    let mut b = all();
    let (item, ask) = looks(&mut b, "b.note");
    b.act(|w| w.looked_up(ask, Ok(None)));
    b.w.act(|l| l.begin_rename_of(&item));
    assert_eq!((b.w.name_at(), b.w.library.notice()), (None, Some(NO_FILE)));
    // A folder of the tree that is not listed.
    for begins in [
        |l: &mut Library, item: &Item| l.begin_rename_in_tree(item),
        |l: &mut Library, item: &Item| l.begin_new_folder_in(item),
    ] {
        let mut b = Both::new();
        let mut item = b.w.library.tree_menu("INBOX/gone").item.unwrap();
        b.act(|w| w.look_up(&mut item));
        let ask = held(&mut b.o);
        assert_eq!(ask.kind(), EntryKind::Folder);
        b.act(|w| w.looked_up(ask, Ok(None)));
        b.w.act(|l| begins(l, &item));
        let said = b.w.library.notice();
        assert_eq!(said, Some(NO_FOLDER));
        assert_eq!(b.w.name_at(), None);
    }
}

#[test]
fn an_answer_is_only_for_its_item_and_its_binding() {
    // Another menu.
    let mut b = all();
    let (first, late) = looks(&mut b, "b.note");
    let (second, ask) = looks(&mut b, "List.note");
    b.act(|w| w.looked_up(ask, Ok(Some(6))));
    b.act(|w| w.delete(&first));
    assert!(is_at(&which(&mut b), B));
    b.act(|w| w.looked_up(late, Ok(None)));
    b.act(|w| w.delete(&second));
    assert!(is_found(&which(&mut b), 6, "NOTE/Note/List.note"));
    // The same row again is another look: the file can be another one.
    let mut b = all();
    let (_, late) = looks(&mut b, "b.note");
    let (again, _ask) = looks(&mut b, "b.note");
    b.act(|w| w.looked_up(late, Ok(Some(5))));
    b.act(|w| w.delete(&again));
    assert!(is_at(&which(&mut b), B));
    // Another binding: neither the item nor the answer counts.
    let mut b = all();
    let (mut item, late) = looks(&mut b, "b.note");
    b.relist(false);
    b.asked();
    b.act(|w| w.looked_up(late, Ok(Some(5))));
    assert!(is_at(&item.which(), B));
    b.act(|w| w.look_up(&mut item));
    let mut other = menu(&mut b.w, "b.note");
    other.generation = 1;
    b.act(|w| w.look_up(&mut other));
    assert_eq!(b.asked(), NONE);
}

// The field.

/// A field for a note, as F2 opens it.
fn field() -> Both {
    let mut b = all();
    b.w.click("b.note");
    b.w.act(Library::begin_rename);
    b.tell();
    b
}

fn name(b: &mut Both) -> Which {
    b.w.types("n.note");
    b.w.library.end_name(End::Return);
    b.tell();
    which(b)
}

#[test]
fn a_field_looks_by_itself() {
    let mut b = field();
    b.tell();
    assert_eq!(b.asked(), ["look up INBOX/b.note"]);
    let ask = held(&mut b.o);
    b.act(|w| w.looked_up(ask, Ok(Some(5))));
    assert!(is_found(&name(&mut b), 5, B));
    // Not there: the name goes nowhere, and that is said.
    let mut b = field();
    b.asked();
    let ask = held(&mut b.o);
    b.act(|w| w.looked_up(ask, Ok(None)));
    b.w.types("n.note");
    b.w.library.end_name(End::Return);
    b.tell();
    assert_eq!(b.asked(), NONE);
    assert_eq!(b.w.library.notice(), Some(NO_FILE));
}

/// The file of the menu is the one that was clicked, so its field does not look again.
#[test]
fn a_field_from_the_menu_has_the_look_of_the_menu() {
    let mut b = all();
    let (item, ask) = looks(&mut b, "b.note");
    b.w.act(|l| l.begin_rename_of(&item));
    b.tell();
    assert_eq!(b.asked(), NONE);
    b.act(|w| w.looked_up(ask, Ok(Some(5))));
    assert!(is_found(&name(&mut b), 5, B));
}

#[test]
fn a_field_looks_again_after_a_new_binding() {
    let mut b = field();
    let late = held(&mut b.o);
    b.asked();
    b.relist(false);
    let asked = b.asked();
    let look = "look up INBOX/b.note".to_owned();
    assert_eq!(asked.iter().filter(|one| **one == look).count(), 1);
    let ask = held(&mut b.o);
    assert_eq!(ask.generation(), 2);
    b.act(|w| w.looked_up(late, Ok(Some(9))));
    b.act(|w| w.looked_up(ask, Ok(Some(5))));
    assert!(is_found(&name(&mut b), 5, B));
    // What was found stays: it is the same account.
    let mut b = field();
    let ask = held(&mut b.o);
    b.act(|w| w.looked_up(ask, Ok(Some(5))));
    b.asked();
    b.relist(false);
    assert!(!b.asked().contains(&look));
    assert!(is_found(&name(&mut b), 5, B));
    // The window can hear of the binding first.
    let mut b = field();
    b.asked();
    b.w.generation = 2;
    b.w.hears(2, false, ACCOUNT);
    b.tell();
    assert_eq!(b.asked(), [look]);
}

/// The answer for the old path says nothing about the new one.
#[test]
fn a_look_follows_a_change_of_its_path() {
    let moved = "INBOX/2/b.note";
    let renames = |b: &mut Both| {
        b.act(|w| {
            w.rename(
                &Item {
                    id: Some(3),
                    ..item("INBOX")
                },
                "2",
            )
        });
        b.asked();
    };
    let ends = |b: &mut Both| b.ends(done(1, Some("INBOX/2")), None);
    let mut b = field();
    let late = held(&mut b.o);
    renames(&mut b);
    ends(&mut b);
    assert_eq!(b.w.name_at(), Some(NameAt::Row(moved.to_owned())));
    assert!(b.asked().contains(&format!("look up {moved}")));
    b.act(|w| w.looked_up(late, Ok(None)));
    let ask = held(&mut b.o);
    b.act(|w| w.looked_up(ask, Ok(Some(5))));
    assert!(is_found(&name(&mut b), 5, moved));
    // What was found is still the same file.
    let mut b = field();
    let ask = held(&mut b.o);
    b.act(|w| w.looked_up(ask, Ok(Some(5))));
    renames(&mut b);
    ends(&mut b);
    assert!(is_found(&name(&mut b), 5, moved));
}

/// "Not there" was said of the old path or in the old binding. It can be there now.
#[test]
fn what_was_not_found_is_looked_for_again() {
    let look = |path: &str| format!("look up {path}");
    let not_found = || {
        let mut b = field();
        let ask = held(&mut b.o);
        b.act(|w| w.looked_up(ask, Ok(None)));
        b.asked();
        b
    };
    let found = |b: &mut Both, at: &str| {
        assert!(b.asked().contains(&look(at)), "{at}");
        let ask = held(&mut b.o);
        b.act(|w| w.looked_up(ask, Ok(Some(5))));
        assert!(is_found(&name(b), 5, at));
    };
    let mut b = not_found();
    b.relist(false);
    found(&mut b, B);

    let mut b = not_found();
    let inbox = Item {
        id: Some(3),
        ..item("INBOX")
    };
    b.act(|w| w.rename(&inbox, "2"));
    b.ends(done(1, Some("INBOX/2")), None);
    found(&mut b, "INBOX/2/b.note");
}

#[test]
fn a_change_of_another_file_leaves_a_look_alone() {
    let mut b = field();
    let ask = held(&mut b.o);
    b.act(|w| w.rename(&item("EXPORT/z.pdf"), "y.pdf"));
    b.asked();
    b.ends(done(1, Some("EXPORT/y.pdf")), None);
    assert_eq!(b.asked(), NONE);
    b.act(|w| w.looked_up(ask, Ok(Some(5))));
    assert!(is_found(&name(&mut b), 5, B));
}

/// The look for a second name can come after the first name is on the server and before anybody here
/// knows it. Then nothing is at the old path, and that is our own doing.
#[test]
fn a_look_that_sees_the_own_rename_loses_no_name() {
    let mut b = field();
    let _first = held(&mut b.o);
    b.w.types("n.note");
    b.w.library.end_name(End::Return);
    b.tell();
    b.w.act(Library::begin_rename);
    b.tell();
    let second = held(&mut b.o);
    b.act(|w| w.looked_up(second, Ok(None)));
    b.w.types("o.note");
    b.w.library.end_name(End::Return);
    b.tell();
    assert_eq!(b.w.library.notice(), None);
    b.asked();
    b.ends(done(1, Some("INBOX/n.note")), None);
    let asked = b.asked();
    let rename = "rename INBOX/n.note to o.note".to_owned();
    assert!(asked.contains(&rename), "{asked:?}");
}

/// The name is on its way to the jobs, in the same frame.
#[test]
fn a_name_that_ended_goes_on_as_its_field_would() {
    let ended = |b: &mut Both| {
        b.asked();
        b.w.types("n.note");
        b.w.library.end_name(End::Return);
    };
    let mut b = field();
    let late = held(&mut b.o);
    ended(&mut b);
    b.w.generation = 2;
    b.w.hears(2, false, ACCOUNT);
    b.o.act(|w| w.looked_up(late, Ok(Some(9))));
    b.tell();
    assert!(is_at(&which(&mut b), B));
    // Its folder has another name by then.
    let mut b = field();
    let ask = held(&mut b.o);
    b.act(|w| w.looked_up(ask, Ok(Some(5))));
    let inbox = Item {
        id: Some(3),
        ..item("INBOX")
    };
    b.act(|w| w.rename(&inbox, "2"));
    b.o.ends(done(1, Some("INBOX/2")), None);
    ended(&mut b);
    b.tell();
    assert!(is_found(&which(&mut b), 5, "INBOX/2/b.note"));
}

/// The list knows the id by now, and it is not the one that the look found.
#[test]
fn a_menu_of_another_file_at_the_path_opens_no_field() {
    let known = Window::at("INBOX").library;
    let id = {
        let rows = known.rows();
        let row = rows.index_of_path(B).unwrap();
        rows.entry(row).unwrap().id
    };
    for (found, opens) in [(id, true), (id + 1, false)] {
        let mut b = all();
        let (item, ask) = looks(&mut b, "b.note");
        b.act(|w| w.looked_up(ask, Ok(Some(found))));
        b.w.show("INBOX");
        b.w.act(|l| l.begin_rename_of(&item));
        assert_eq!(b.w.name_at().is_some(), opens);
        assert_eq!(b.w.library.notice(), (!opens).then_some(NO_FILE));
    }
    // The same in the tree.
    let mut b = Both::new();
    let tree = |w: &Window| w.library.tree_menu("INBOX/a").item.unwrap();
    let mut early = tree(&b.w);
    assert_eq!(early.id, None);
    b.act(|w| w.look_up(&mut early));
    let ask = held(&mut b.o);
    b.w.act(|l| l.toggle("INBOX"));
    let id = tree(&b.w).id.unwrap();
    b.act(|w| w.looked_up(ask, Ok(Some(id + 1))));
    b.w.act(|l| l.begin_rename_in_tree(&early));
    assert_eq!(
        (b.w.name_at(), b.w.library.notice()),
        (None, Some(NO_FOLDER))
    );
}

// A change that waits.

#[test]
fn a_change_that_waits_takes_the_answer_that_comes_meanwhile() {
    let start = || {
        let mut b = all();
        let (item, ask) = looks(&mut b, "b.note");
        b.act(|w| w.rename(&item, "n.note"));
        b.act(|w| w.move_to(&item, "EXPORT"));
        assert_eq!(b.asked(), ["rename INBOX/b.note to n.note"]);
        (b, ask)
    };
    // The one before it did nothing, so it is still about this path.
    let no = || failed(change(1, JobState::Failed), "no");
    let (mut b, ask) = start();
    b.act(|w| w.looked_up(ask, Ok(Some(5))));
    b.ends(no(), None);
    assert!(is_found(&which(&mut b), 5, B));
    let (mut b, ask) = start();
    b.act(|w| w.looked_up(ask, Ok(None)));
    b.ends(no(), None);
    assert_eq!(b.asked(), NONE);
    let row = b.o.rows().pop().unwrap();
    assert_eq!(
        (row.text.as_str(), &row.actions[..]),
        (NO_FILE, &[JobAction::Clear][..])
    );
    // The one before it renamed the file.
    let (mut b, ask) = start();
    b.act(|w| w.looked_up(ask, Ok(Some(5))));
    b.ends(done(1, Some("INBOX/n.note")), None);
    assert!(is_found(&which(&mut b), 5, "INBOX/n.note"));
    let (mut b, late) = start();
    b.ends(done(1, Some("INBOX/n.note")), None);
    b.act(|w| w.looked_up(late, Ok(None)));
    assert!(is_at(&which(&mut b), "INBOX/n.note"));
}

#[test]
fn no_log_has_the_path_of_a_look() {
    let mut b = all();
    let (item, ask) = looks(&mut b, "b.note");
    let said = format!("{item:?} {ask:?}");
    assert!(!said.contains("INBOX"), "{said}");
    let command = FileCommand::LookUp(ask);
    assert_eq!(format!("{command:?}"), "LookUp(..)");
}
