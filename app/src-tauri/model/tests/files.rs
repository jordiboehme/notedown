//! What the window does with files: the menus, the names, a drag, and how the view follows a change.

mod common;

use common::both::Both;
use common::office::{change, deleted, done, failed, into, item};
use common::search::{search, window as searching};
use common::window::{ACCOUNT, Window, folder};
use common::{dir, file};
use notedown_app_core::library::{JobState, LibraryState, Which};
use notedown_app_model::actions::{Action, Item, MenuItem};
use notedown_app_model::file_command::CHANGED;
use notedown_app_model::library::{Library, NameAt, Named, News};
use notedown_app_model::listings::FolderRead;
use notedown_app_model::names::End;
use notedown_app_model::place::{At, Change};
use notedown_app_model::rows::{RowId, RowKind};

fn words(items: &[MenuItem]) -> String {
    let word = |item: &MenuItem| {
        if item.enabled {
            item.text.to_owned()
        } else {
            format!("({})", item.text)
        }
    };
    items.iter().map(word).collect::<Vec<_>>().join(", ")
}

/// The row of the results with this path.
fn hit(w: &Window, path: &str) -> RowId {
    let rows = w.library.rows();
    rows.id(rows.index_of_path(path).expect(path)).unwrap()
}

/// Picks a result and gives its menu.
fn hit_menu(w: &mut Window, path: &str) -> String {
    let id = hit(w, path);
    w.act(|l| l.right_click(&id));
    words(&w.library.row_menu().unwrap().items)
}

// The menus.

#[test]
fn l43_a_folder_of_the_device_only_takes_files() {
    let mut w = Window::at("INBOX");
    w.act(|l| l.toggle("INBOX"));
    let tree = |path: &str| words(&w.library.tree_menu(path).items);
    assert_eq!(tree("INBOX"), "New Folder, Add Files...");
    assert_eq!(tree("NOTE/Note"), "New Folder, Add Files...");
    assert_eq!(
        tree("INBOX/a"),
        "Open, New Folder, Add Files..., Rename, Info, Delete"
    );
    // A folder that the tree does not have any more.
    assert_eq!(
        tree("INBOX/gone"),
        "Open, New Folder, Add Files..., (Rename), Info, (Delete)"
    );
    // The actions of a menu are for the folder that it was opened for.
    assert_eq!(w.library.tree_menu("INBOX/a").item, {
        let a = dir("INBOX/a");
        Some(Item {
            id: Some(a.id),
            path: a.path,
            kind: RowKind::Folder,
            writable: true,
            generation: 1,
            look: Default::default(),
        })
    });
}

#[test]
fn l43_the_menu_of_a_hit() {
    let mut w = searching();
    w.folder("INBOX", vec![file("INBOX/plan.pdf"), file("INBOX/b.note")]);
    search(&mut w, "plan");
    assert_eq!(
        hit_menu(&mut w, "INBOX/plan.pdf"),
        "Rename, Download, Info, Show in Folder, Delete"
    );
    assert_eq!(
        w.library.can(),
        [
            Action::Info,
            Action::Rename,
            Action::Delete,
            Action::Download,
            Action::ShowInFolder
        ]
    );
    // One by its text.
    assert_eq!(
        hit_menu(&mut w, "INBOX/b.note"),
        "Open, Save Markdown..., Save as PDF..., Rename, Download, Info, Show in Folder, Delete"
    );
    // The folder behind the results takes nothing now.
    assert!(w.library.list_menu().is_empty());
    w.state(LibraryState::Unreachable);
    let off = "Open, Save Markdown..., (Save as PDF...), (Rename), (Download), Info, (Show in Folder), (Delete)";
    assert_eq!(hit_menu(&mut w, "INBOX/b.note"), off);
}

/// Also when it was found by a page of its text.
#[test]
fn info_of_a_hit_is_the_one_of_its_note() {
    let mut w = searching();
    search(&mut w, "plan");
    hit_menu(&mut w, "INBOX/b.note");
    let item = w.library.row_menu().unwrap().item.unwrap();
    w.act(|l| l.show_info(&item, common::NOW));
    let info = w.library.info().unwrap();
    assert_eq!(info.title(), "b");
    let lines = info.lines(&common::Utc);
    let is_there = |word: &str| lines.iter().any(|line| line.word == word);
    assert!(is_there("Pages") && is_there("Folder"));
}

/// A key acts on what the user sees.
#[test]
fn an_action_takes_the_picked_hit_and_not_the_row_behind_it() {
    let mut w = searching();
    w.folder("INBOX", vec![file("INBOX/plan.pdf")]);
    w.click("Plan.note");
    let delete = |w: &Window| w.library.item_for(Action::Delete);
    assert_eq!(delete(&w).unwrap().path, "NOTE/Note/Work/Plan.note");
    search(&mut w, "plan");
    assert_eq!(delete(&w), None);
    hit_menu(&mut w, "INBOX/plan.pdf");
    let item = delete(&w).unwrap();
    assert_eq!(
        (item.path.as_str(), item.kind, item.id),
        (
            "INBOX/plan.pdf",
            RowKind::File,
            Some(file("INBOX/plan.pdf").id)
        )
    );
    w.act(|l| l.end_search());
    assert_eq!(delete(&w).unwrap().path, "NOTE/Note/Work/Plan.note");
}

/// The server says the id of what it finds by name, so nothing else can be taken for it.
#[test]
fn a_hit_by_its_name_goes_by_its_id() {
    let mut w = searching();
    let mut plan = file("INBOX/plan.pdf");
    plan.id = 71;
    w.folder("INBOX", vec![plan, file("INBOX/b.note")]);
    search(&mut w, "plan");
    hit_menu(&mut w, "INBOX/plan.pdf");
    let item = w.library.row_menu().unwrap().item.unwrap();
    assert!(matches!(item.which(), Which::Id(71)));
    for action in [Action::Rename, Action::Delete, Action::Download] {
        assert_eq!(w.library.item_for(action).unwrap().id, Some(71));
    }
    // Its name is typed in its row, also from the menu, when another one is picked by then.
    hit_menu(&mut w, "INBOX/b.note");
    w.act(|l| l.begin_rename_of(&item));
    assert_eq!(w.picked(), Some("plan.pdf"));
    assert_eq!(w.name_at(), Some(NameAt::Row("INBOX/plan.pdf".to_owned())));
    w.types("new.pdf");
    let Some(Named::Rename { item, .. }) = w.ends(End::Return) else {
        panic!()
    };
    assert!(matches!(item.which(), Which::Id(71)));
    // Another file has the path now.
    let mut b = file("INBOX/plan.pdf");
    b.id = 72;
    w.folder("INBOX", vec![b]);
    w.relist(false);
    search(&mut w, "pla");
    assert_eq!(
        w.library.item_for(Action::Delete).and_then(|now| now.id),
        None
    );
    w.act(|l| l.begin_rename_of(&item));
    assert_eq!(w.name_at(), None);
    let gone = Some("This file is not there anymore.");
    assert_eq!(w.library.notice(), gone);
    // One by its text has none.
    w.library.dismiss_notice();
    hit_menu(&mut w, "NOTE/Note/List.note");
    assert_eq!(w.library.item_for(Action::Delete).unwrap().id, None);
}

#[test]
fn an_item_is_there_only_for_an_action_that_is_on() {
    let mut w = Window::at("INBOX");
    let mut fixed = file("INBOX/c.pdf");
    fixed.writable = false;
    w.folder("INBOX", vec![fixed.clone(), dir("INBOX/a")]);
    w.bind(false);
    w.click("c.pdf");
    assert_eq!(w.library.item_for(Action::Delete), None);
    let item = w.library.item_for(Action::Download).unwrap();
    assert_eq!((item.id, item.writable), (Some(fixed.id), false));
    w.click("a");
    assert_eq!(w.library.item_for(Action::Download), None);
    // A note of the lists: its path counts.
    w.act(|l| l.show(At::All));
    assert_eq!(w.library.item_for(Action::Delete), None);
    w.click("b.note");
    let item = w.library.item_for(Action::Delete).unwrap();
    assert_eq!((item.id, item.path.as_str()), (None, "INBOX/b.note"));
    assert!(item.writable);
}

// Names.

/// The menu of this folder of the tree, and "Rename" in it.
fn rename_in_tree(w: &mut Window, path: &str) {
    w.act(|l| l.open_in_tree("INBOX"));
    let item = w.library.tree_menu(path).item.unwrap();
    w.act(|l| l.begin_rename_in_tree(&item));
}

fn new_folder_in(w: &mut Window, path: &str) {
    let item = w.library.tree_menu(path).item.unwrap();
    w.act(|l| l.begin_new_folder_in(&item));
}

fn row(path: &str) -> Option<NameAt> {
    Some(NameAt::Row(path.to_owned()))
}

#[test]
fn l65_rename_of_the_picked_row() {
    let mut w = Window::at("INBOX");
    w.act(Library::begin_rename);
    assert_eq!(w.name_at(), None, "nothing is picked");
    w.click("b.note");
    w.act(Library::begin_rename);
    let (at, field) = w.library.name_field().unwrap();
    assert_eq!(at, NameAt::Row("INBOX/b.note".to_owned()));
    assert_eq!(field.text, "b.note");
    assert_eq!(field.take_selection(), Some(0..1));
    w.types("n.note");
    let Some(Named::Rename { item, name }) = w.ends(End::Return) else {
        panic!()
    };
    assert_eq!(
        (item.path.as_str(), name.as_str()),
        ("INBOX/b.note", "n.note")
    );
    assert_eq!(item.id, Some(file("INBOX/b.note").id));
    // The focus goes with Return.
    assert_eq!(w.ends(End::Left), None);
    assert_eq!(w.name_at(), None);
    // Nothing new, or given up.
    for (name, how) in [
        ("b.note", End::Return),
        ("n.note", End::Escape),
        ("", End::Left),
    ] {
        w.act(Library::begin_rename);
        w.types(name);
        assert_eq!(w.ends(how), None);
        assert_eq!(w.name_at(), None);
    }
}

#[test]
fn l65_a_note_of_the_lists_can_be_renamed_too() {
    let mut w = Window::ready();
    w.click("b.note");
    w.act(Library::begin_rename);
    let (_, field) = w.library.name_field().unwrap();
    // Its title has no ending, its name has one.
    assert_eq!(field.text, "b.note");
}

#[test]
fn a_folder_of_the_tree_gets_its_name_in_the_tree() {
    let mut w = Window::at("INBOX");
    w.act(|l| l.toggle("INBOX"));
    rename_in_tree(&mut w, "INBOX");
    assert_eq!(w.name_at(), None);
    rename_in_tree(&mut w, "INBOX/a");
    // The list has a row with this path too.
    let at = NameAt::TreeRow("INBOX/a".to_owned());
    assert_eq!(w.name_at(), Some(at.clone()));
    // Something changes in the list.
    w.folder("INBOX", vec![dir("INBOX/a"), file("INBOX/new.pdf")]);
    w.act(|l| l.notes_changed(&Default::default()));
    assert_eq!(w.name_at(), Some(at));
    w.types("z");
    let Some(Named::Rename { item, name }) = w.ends(End::Left) else {
        panic!()
    };
    assert_eq!((item.path.as_str(), name.as_str()), ("INBOX/a", "z"));
    assert_eq!(item.id, Some(dir("INBOX/a").id));
    // The folder above it closes. That is like a click elsewhere.
    rename_in_tree(&mut w, "INBOX/a");
    w.types("y");
    w.act(|l| l.toggle("INBOX"));
    assert_eq!(w.name_at(), None);
    assert!(matches!(w.named(), Some(Named::Rename { name, .. }) if name == "y"));
}

/// A name in the field of c.pdf in the inbox.
fn typed() -> Both {
    let mut b = Both::new();
    b.w.show("INBOX");
    b.w.click("c.pdf");
    b.w.act(Library::begin_rename);
    b.w.types("typed.pdf");
    b
}

/// The field ended as with a click elsewhere, and the name goes to the jobs by itself.
#[test]
fn whatever_the_user_goes_on_with_takes_the_name() {
    type Act = fn(&mut Window);
    let acts: [(&str, Act); 9] = [
        ("another row", |w| w.click("b.note")),
        ("a place", |w| w.show("INBOX/a")),
        ("the same place", |w| w.show("INBOX")),
        ("a folder of the path", |w| w.act(|l| l.open_part("INBOX"))),
        ("a search", |w| w.act(|l| l.search_for("x"))),
        ("the end of a search", |w| w.act(Library::end_search)),
        ("a note from elsewhere", |w| {
            let path = "NOTE/Note/Work/Plan.note".to_owned();
            let at = notedown_app_core::notify::LibraryAt::Note { path };
            w.act(|l| l.open_at(Some(at)));
        }),
        ("a new folder", |w| w.act(Library::begin_new_folder)),
        ("a name in the tree", |w| rename_in_tree(w, "INBOX/a")),
    ];
    for (what, act) in acts {
        let mut b = typed();
        act(&mut b.w);
        assert_ne!(b.w.name_at(), row("INBOX/c.pdf"), "{what}");
        b.tell();
        assert_eq!(b.asked(), ["rename INBOX/c.pdf to typed.pdf"], "{what}");
        // The focus goes after that.
        if b.w.name_at().is_none() {
            assert_eq!(b.w.ends(End::Left), None, "{what}");
        }
    }
}

#[test]
fn a_name_that_is_typed_stays_while_its_place_is_the_same() {
    let mut b = typed();
    let stays = |b: &mut Both, what: &str| {
        assert_eq!(b.w.typed().as_deref(), Some("typed.pdf"), "{what}");
        b.tell();
        assert_eq!(b.asked(), Vec::<String>::new(), "{what}");
    };
    b.w.click("c.pdf");
    stays(&mut b, "a click on the same row");
    b.w.act(Library::begin_rename);
    stays(&mut b, "F2 in the open field");
    b.w.state(LibraryState::Unreachable);
    stays(&mut b, "a server that is silent");
    b.w.state(LibraryState::Ready);
    stays(&mut b, "and back");
    b.w.holding = true;
    b.relist(false);
    stays(&mut b, "a new binding that lists");
    b.w.release();
    stays(&mut b, "a new binding");
    // Its name goes to the binding of now.
    b.w.library.end_name(End::Return);
    b.tell();
    assert_eq!(b.asked(), ["rename INBOX/c.pdf to typed.pdf"]);
    assert_eq!(b.o.change().generation(), b.o.generation);
    // The same for a new folder and in the tree.
    let begins: [fn(&mut Window); 2] = [
        |w| w.act(Library::begin_new_folder),
        |w| rename_in_tree(w, "INBOX/a"),
    ];
    for begin in begins {
        let mut b = Both::new();
        b.w.show("INBOX");
        begin(&mut b.w);
        b.w.types("typed.pdf");
        begin(&mut b.w);
        b.w.state(LibraryState::Unreachable);
        b.w.state(LibraryState::Ready);
        b.relist(false);
        stays(&mut b, "not a row of the list");
    }
}

/// The two hear of the binding one after the other, and the name was typed in between.
#[test]
fn a_name_waits_until_both_know_the_binding() {
    let mut b = typed();
    b.w.library.end_name(End::Return);
    b.o.relist(false);
    b.tell();
    assert_eq!(b.asked(), Vec::<String>::new());
    b.w.relist(false);
    b.tell();
    assert_eq!(b.asked(), ["rename INBOX/c.pdf to typed.pdf"]);
    // One of another account never comes.
    let mut b = typed();
    b.w.library.end_name(End::Return);
    b.binds(true, ACCOUNT);
    assert_eq!(b.asked(), Vec::<String>::new());
    let mut b = typed();
    b.binds(true, ACCOUNT);
    assert_eq!(b.w.name_at(), None);
    b.w.library.end_name(End::Left);
    b.tell();
    assert_eq!(b.asked(), Vec::<String>::new());
    assert_eq!(b.w.library.notice(), None);
}

#[test]
fn a_name_ends_with_what_it_is_for() {
    let gone = Some("This file is not there anymore.");
    let mut b = typed();
    listed(&mut b, vec![dir("INBOX/a"), file("INBOX/b.note")]);
    assert_eq!((b.w.name_at(), b.w.library.notice()), (None, gone));
    // Another file has its path now.
    let mut b = typed();
    let mut other = file("INBOX/c.pdf");
    other.id = 999;
    listed(&mut b, vec![other]);
    assert_eq!((b.w.name_at(), b.w.library.notice()), (None, gone));
    // Nothing was typed, so nothing is lost.
    let mut b = typed();
    b.w.types("c.pdf");
    listed(&mut b, vec![dir("INBOX/a")]);
    assert_eq!((b.w.name_at(), b.w.library.notice()), (None, None));
    // Renamed elsewhere: it is the same file.
    let mut b = typed();
    let mut moved = file("INBOX/d.pdf");
    moved.id = file("INBOX/c.pdf").id;
    listed(&mut b, vec![moved]);
    assert_eq!(b.w.name_at(), row("INBOX/d.pdf"));
    b.w.library.end_name(End::Return);
    b.tell();
    assert_eq!(b.asked(), ["rename INBOX/d.pdf to typed.pdf"]);
    // A folder of the tree, and the one that gets a new one.
    let mut b = Both::new();
    b.w.show("INBOX");
    rename_in_tree(&mut b.w, "INBOX/a");
    b.w.types("typed");
    listed(&mut b, vec![file("INBOX/c.pdf")]);
    let gone = Some("This folder is not there anymore.");
    assert_eq!((b.w.name_at(), b.w.library.notice()), (None, gone));
    let mut b = Both::new();
    b.w.show("INBOX");
    b.w.act(Library::begin_new_folder);
    b.w.types("typed");
    let mut read = common::listed("INBOX", Vec::new(), None, 9_000);
    read.folder.complete = false;
    let read = FolderRead::new(read, &common::places);
    b.w.act(|l| {
        l.news(News::Folder {
            folders_only: false,
            read,
        })
    });
    assert_eq!((b.w.name_at(), b.w.library.notice()), (None, gone));
    // Deleted here.
    let mut b = typed();
    b.act(|w| w.delete(&item("INBOX/c.pdf")));
    b.ends(done(1, Some("INBOX/c.pdf")), None);
    assert_eq!(b.w.name_at(), None);
    assert!(b.w.library.notice().is_some());
}

#[test]
fn a_name_in_the_results() {
    let mut w = Window::at("INBOX");
    search(&mut w, "c");
    let id = hit(&w, "INBOX/c.pdf");
    w.act(|l| l.right_click(&id));
    w.act(Library::begin_rename);
    assert_eq!(w.name_at(), row("INBOX/c.pdf"));
    w.act(|l| {
        l.follow(&Change {
            from: "INBOX/c.pdf".to_owned(),
            to: None,
        })
    });
    assert_eq!(w.name_at(), None);
}

// What was picked or had its menu open can be another file by now.

/// The inbox, where another file has the path of c.pdf.
fn another_c(b: &mut Both) {
    let mut other = file("INBOX/c.pdf");
    other.id = 999;
    listed(b, vec![dir("INBOX/a"), other]);
}

#[test]
fn a_pick_does_not_go_to_another_file_with_the_same_path() {
    for is_anew in [false, true] {
        let mut b = Both::new();
        b.w.show("INBOX");
        b.w.click("c.pdf");
        if is_anew {
            // All listings are dropped first, so there is no row for a while.
            b.w.state(LibraryState::Unreachable);
            let mut other = file("INBOX/c.pdf");
            other.id = 999;
            b.w.folder("INBOX", vec![other]);
            b.w.bind(false);
        } else {
            another_c(&mut b);
        }
        assert!(b.w.names().contains(&"c.pdf".to_owned()));
        assert_eq!(b.w.library.item_for(Action::Delete), None, "{is_anew}");
    }
}

#[test]
fn a_menu_is_for_the_file_that_it_was_opened_for() {
    let mut b = Both::new();
    b.w.show("INBOX");
    let id = b.w.id("c.pdf");
    b.w.act(|l| l.right_click(&id));
    let item = b.w.library.row_menu().unwrap().item.unwrap();
    // Another row is picked, and it is still for this one.
    b.w.click("b.note");
    b.w.act(|l| l.begin_rename_of(&item));
    assert_eq!(b.w.name_at(), row("INBOX/c.pdf"));
    assert_eq!(b.w.picked(), Some("c.pdf"));
    assert_eq!(b.w.ends(End::Escape), None);
    another_c(&mut b);
    b.act(|w| w.delete(&item));
    let which = match b.o.change().what() {
        notedown_app_model::file_command::Doing::Delete { item } => item.which(),
        _ => panic!(),
    };
    let c = file("INBOX/c.pdf").id;
    assert!(matches!(which, notedown_app_core::library::Which::Id(id) if id == c));
    // A name cannot be typed for it.
    b.w.act(|l| l.begin_rename_of(&item));
    assert_eq!(b.w.name_at(), None);
    let gone = "This file is not there anymore.";
    assert_eq!(b.w.library.notice(), Some(gone));
}

#[test]
fn a_menu_of_the_tree_is_for_its_folder() {
    let mut b = Both::new();
    b.w.show("INBOX");
    b.w.act(|l| l.toggle("INBOX"));
    let item = b.w.library.tree_menu("INBOX/a").item.unwrap();
    let mut other = dir("INBOX/a");
    other.id = 999;
    listed(&mut b, vec![other]);
    let gone = Some("This folder is not there anymore.");
    b.w.act(|l| l.begin_rename_in_tree(&item));
    assert_eq!((b.w.name_at(), b.w.library.notice()), (None, gone));
    b.w.library.dismiss_notice();
    b.w.act(|l| l.begin_new_folder_in(&item));
    assert_eq!((b.w.name_at(), b.w.library.notice()), (None, gone));
    // Of another account.
    let item = b.w.library.tree_menu("INBOX/a").item.unwrap();
    b.binds(true, ACCOUNT);
    for new_folder in [false, true] {
        b.w.library.dismiss_notice();
        b.w.act(|l| match new_folder {
            true => l.begin_new_folder_in(&item),
            false => l.begin_rename_in_tree(&item),
        });
        assert_eq!((b.w.name_at(), b.w.library.notice()), (None, Some(CHANGED)));
    }
}

#[test]
fn l64_a_new_folder_in_the_shown_one() {
    let mut w = Window::at("INBOX");
    w.act(Library::begin_new_folder);
    assert_eq!(w.name_at(), Some(NameAt::NewFolder));
    let named = w.ends(End::Return);
    let wanted = Named::NewFolder {
        parent: into("INBOX"),
        name: "untitled folder".to_owned(),
    };
    assert_eq!(named, Some(wanted));
    // Not where no folder is shown.
    w.act(|l| l.show(At::All));
    w.act(Library::begin_new_folder);
    assert_eq!(w.name_at(), None);
}

#[test]
fn l64_a_folder_that_is_not_shown_is_shown_first() {
    let mut w = Window::at("INBOX");
    new_folder_in(&mut w, "INBOX/a");
    assert_eq!(w.library.place().at(), &folder("INBOX/a"));
    assert_eq!(w.names(), ["x.note"]);
    let named = w.ends(End::Return);
    assert!(matches!(named, Some(Named::NewFolder { parent, .. }) if parent.path == "INBOX/a"));
    // In the shown one everything stays as it is.
    w.click("x.note");
    new_folder_in(&mut w, "INBOX/a");
    assert_eq!(w.picked(), Some("x.note"));
    assert_eq!(w.name_at(), Some(NameAt::NewFolder));
    // From a search.
    let mut w = searching();
    search(&mut w, "plan");
    new_folder_in(&mut w, "NOTE/Note/Work");
    assert!(!w.library.is_searching());
    assert_eq!(w.name_at(), Some(NameAt::NewFolder));
    // One that takes no files stays where it is.
    new_folder_in(&mut w, "INBOX/.hidden");
    assert_eq!(w.library.place().at(), &folder("NOTE/Note/Work"));
}

/// The text in the place of the rows would stand where the field is.
#[test]
fn an_empty_folder_makes_room_for_the_field() {
    let mut w = Window::ready();
    w.folder("INBOX/a", Vec::new());
    w.show("INBOX/a");
    assert_eq!(w.instead().as_deref(), Some("This folder is empty."));
    w.act(Library::begin_new_folder);
    assert_eq!(w.instead(), None);
    assert_eq!(w.ends(End::Escape), None);
    assert_eq!(w.instead().as_deref(), Some("This folder is empty."));
}

// Dragging.

#[test]
fn l63_what_can_be_dragged() {
    let drag = |w: &Window, id: &RowId| w.library.drag_item(id).map(|item| item.path);
    let mut w = Window::at("INBOX");
    let mut fixed = file("INBOX/c.pdf");
    fixed.writable = false;
    w.folder("INBOX", vec![fixed, dir("INBOX/a"), file("INBOX/b.note")]);
    w.bind(false);
    assert_eq!(drag(&w, &w.id("a")).as_deref(), Some("INBOX/a"));
    assert_eq!(drag(&w, &w.id("c.pdf")), None);
    // A card.
    w.click("b.note");
    let b = w.id("b.note");
    assert_eq!(drag(&w, &b).as_deref(), Some("INBOX/b.note"));
    assert_eq!(drag(&w, &RowId::Entry(1)), None);
    // Not in the lists of notes, nor in the results.
    search(&mut w, "b");
    assert_eq!(drag(&w, &hit(&w, "INBOX/b.note")), None);
    assert_eq!(drag(&w, &b), None);
    w.act(|l| l.show(At::All));
    assert_eq!(drag(&w, &w.id("b.note")), None);
}

#[test]
fn l58_the_folder_below_the_pointer() {
    let mut w = Window::at("INBOX");
    let over = |w: &Window, id: Option<&RowId>| w.library.folder_at(id).map(|folder| folder.path);
    let (a, c) = (w.id("a"), w.id("c.pdf"));
    assert_eq!(over(&w, Some(&a)).as_deref(), Some("INBOX/a"));
    assert_eq!(over(&w, Some(&c)).as_deref(), Some("INBOX"));
    assert_eq!(over(&w, None).as_deref(), Some("INBOX"));
    // The narrow list too.
    w.click("b.note");
    assert_eq!(over(&w, None).as_deref(), Some("INBOX"));
    search(&mut w, "c");
    assert_eq!(over(&w, None), None);
    for at in [At::New, At::All, At::Bin] {
        w.act(|l| l.show(at));
        assert_eq!(over(&w, None), None);
    }
}

#[test]
fn a_folder_that_a_drag_rests_on_opens_and_never_closes() {
    let is_open = |w: &Window| w.library.tree().opened().any(|path| path == "INBOX");
    let mut w = Window::ready();
    for _ in 0..2 {
        w.act(|l| l.open_in_tree("INBOX"));
        assert!(is_open(&w));
    }
}

// The view follows a change.

/// The core has the folder INBOX as `entries` now, and tells it.
fn listed(b: &mut Both, entries: Vec<notedown_app_core::library::Entry>) {
    b.w.folder("INBOX", entries);
    b.w.act(|l| {
        l.news(News::State(notedown_app_core::library::StateView::of(
            LibraryState::Ready,
        )))
    });
    b.w.show_again("INBOX");
}

#[test]
fn l64_the_new_folder_is_picked_when_it_is_there() {
    let mut b = Both::new();
    b.w.show("INBOX");
    b.w.click("c.pdf");
    b.makes("z");
    b.ends(done(1, Some("INBOX/z")), None);
    assert_eq!(
        b.w.picked(),
        Some("c.pdf"),
        "the folder does not have it yet"
    );
    let all = || {
        vec![
            dir("INBOX/a"),
            dir("INBOX/z"),
            file("INBOX/b.note"),
            file("INBOX/c.pdf"),
        ]
    };
    listed(&mut b, all());
    assert_eq!(b.w.picked(), Some("z"));
    // Once.
    b.w.click("c.pdf");
    listed(&mut b, all());
    assert_eq!(b.w.picked(), Some("c.pdf"));
    // The event came first.
    b.makes("a");
    b.ends(done(2, Some("INBOX/a")), None);
    assert_eq!(b.w.picked(), Some("a"));
}

#[test]
fn l64_a_new_folder_takes_nothing_away_from_the_user() {
    let with_z = || vec![dir("INBOX/z"), file("INBOX/b.note"), file("INBOX/c.pdf")];
    let made = || {
        let mut b = Both::new();
        b.w.show("INBOX");
        b.makes("z");
        b
    };
    // Something else was picked meanwhile.
    let mut b = made();
    b.ends(done(1, Some("INBOX/z")), None);
    b.w.click("c.pdf");
    listed(&mut b, with_z());
    assert_eq!(b.w.picked(), Some("c.pdf"));
    // Before the core made it, and it is there at once.
    let mut b = made();
    b.w.click("c.pdf");
    listed(&mut b, with_z());
    b.ends(done(1, Some("INBOX/z")), None);
    assert_eq!(b.w.picked(), Some("c.pdf"));
    // Another folder is shown, which has one of this name too.
    let mut b = made();
    b.w.show("INBOX/a");
    b.w.show("INBOX");
    b.ends(done(1, Some("INBOX/z")), None);
    listed(&mut b, with_z());
    assert_eq!(b.w.picked(), None);
    // Another place is shown.
    let mut b = made();
    b.w.act(|l| l.show(At::All));
    b.ends(done(1, Some("INBOX/z")), None);
    assert_eq!((b.w.library.place().at(), b.w.picked()), (&At::All, None));
    // It did not work.
    let mut b = made();
    b.ends(
        failed(change(1, JobState::Failed), "There is already z here."),
        None,
    );
    listed(&mut b, with_z());
    assert_eq!(b.w.picked(), None);
}

#[test]
fn l67_only_a_change_that_is_done_is_followed() {
    let here = |ended: notedown_app_core::library::Job| {
        let mut b = Both::new();
        b.w.show("INBOX/a");
        b.act(|w| w.rename(&item("INBOX/a"), "z"));
        b.ends(ended, None);
        b.w.library.place().at().clone()
    };
    assert_eq!(here(done(1, Some("INBOX/z"))), folder("INBOX/z"));
    assert_eq!(
        here(failed(change(1, JobState::Failed), "no")),
        folder("INBOX/a")
    );
    assert_eq!(here(change(1, JobState::Cancelled)), folder("INBOX/a"));
    // Deleted: the one above it.
    let mut b = Both::new();
    b.w.show("INBOX/a");
    b.act(|w| w.delete(&item("INBOX/a")));
    b.ends(done(1, None), None);
    assert_eq!(b.w.library.place().at(), &folder("INBOX"));
    // Moved.
    let mut b = Both::new();
    b.w.show("INBOX/a");
    b.act(|w| w.move_to(&item("INBOX/a"), "EXPORT"));
    b.ends(done(1, Some("EXPORT/a")), None);
    assert_eq!(b.w.library.place().at(), &folder("EXPORT/a"));
}

/// The tree still lists the old name until the event of the core comes.
#[test]
fn l67_an_open_folder_of_the_tree_stays_open() {
    let opened =
        |b: &Both| -> Vec<String> { b.w.library.tree().opened().map(str::to_owned).collect() };
    let start = || {
        let mut b = Both::new();
        b.w.folder("INBOX/z", vec![dir("INBOX/z/deep")]);
        b.w.act(|l| l.toggle("INBOX"));
        b.w.act(|l| l.toggle("INBOX/a"));
        assert_eq!(opened(&b), ["INBOX", "INBOX/a"]);
        b.act(|w| w.rename(&item("INBOX/a"), "z"));
        b
    };
    let mut b = start();
    b.ends(done(1, Some("INBOX/z")), None);
    assert_eq!(opened(&b), ["INBOX", "INBOX/z"]);
    b.w.act(|l| l.toggle("EXPORT"));
    assert_eq!(opened(&b), ["EXPORT", "INBOX", "INBOX/z"]);
    listed(&mut b, vec![dir("INBOX/z")]);
    let rows = b.w.library.tree().rows();
    assert!(rows.iter().any(|row| row.path == "INBOX/z/deep"));
    // Now it is one like all others: gone from the listing, it closes.
    listed(&mut b, vec![dir("INBOX/other")]);
    assert_eq!(opened(&b), ["EXPORT", "INBOX"]);
    // The event came first, and it closed the folder of before.
    let mut b = start();
    listed(&mut b, vec![dir("INBOX/z")]);
    assert_eq!(opened(&b), ["INBOX"]);
    b.ends(done(1, Some("INBOX/z")), None);
    assert_eq!(opened(&b), ["INBOX", "INBOX/z"]);
}

#[test]
fn l68_an_undo_brings_the_note_back_into_the_lists() {
    let mut b = Both::new();
    b.w.act(|l| l.show(At::All));
    b.w.click("b.note");
    let item = b.w.library.item_for(Action::Delete).unwrap();
    b.act(|w| w.delete(&item));
    b.ends(done(1, None), Some(&deleted("INBOX/b.note", 5).key));
    assert_eq!(
        (b.w.note(), b.w.names()),
        (None, vec!["Plan.note".to_owned(), "List.note".to_owned()])
    );
    b.act(|w| w.press(1, notedown_app_model::jobs::JobAction::Undo, false));
    b.ends(done(2, Some("INBOX/b.note")), None);
    assert!(b.w.names().contains(&"b.note".to_owned()));
}

#[test]
fn a_name_goes_to_the_core() {
    let mut b = Both::new();
    b.w.show("INBOX");
    b.w.click("b.note");
    b.w.act(Library::begin_rename);
    b.w.types("n.note");
    b.w.library.end_name(End::Return);
    b.tell();
    b.w.act(Library::begin_new_folder);
    b.w.library.end_name(End::Return);
    b.tell();
    assert_eq!(
        b.asked(),
        [
            "rename INBOX/b.note to n.note",
            "new folder untitled folder in INBOX"
        ]
    );
}

// The notice.

#[test]
fn a_notice_goes_with_its_account() {
    let mut b = Both::new();
    b.act(|w| w.add_files(vec!["/tmp/a".into()], None));
    assert_eq!(b.w.library.notice(), Some("Drop the files on a folder."));
    assert_eq!(b.o.work.notice(), None, "the window has it");
    b.relist(false);
    assert!(b.w.library.notice().is_some());
    b.w.relist(true);
    assert_eq!(b.w.library.notice(), None);
}

/// Without a window it waits for the next one.
#[test]
fn a_notice_is_not_lost_with_the_window() {
    let mut b = Both::new();
    b.o.act(|w| w.add_files(vec!["/tmp/a".into()], None));
    let _ = b.o.work.tell(None);
    assert!(b.o.work.notice().is_some());
    b.w = Window::ready();
    b.tell();
    assert!(b.w.library.notice().is_some());
}

#[test]
fn no_log_has_a_name() {
    let mut w = Window::at("INBOX");
    w.click("b.note");
    let item = w.library.item_for(Action::Delete);
    w.act(Library::begin_rename);
    w.types("secret");
    let mut said = format!("{item:?} {:?}", w.library.name_field());
    said += &format!("{:?}", w.library.place());
    said += &format!("{:?}", w.ends(End::Return));
    for word in ["INBOX", "b.note", "secret"] {
        assert!(!said.contains(word), "{word} in {said}");
    }
}

// What comes late, and what is of another account.

/// The news of a change that nobody told the window yet.
fn renamed_in_silence(b: &mut Both) {
    b.w.show("INBOX/a");
    b.act(|w| w.rename(&item("INBOX/a"), "z"));
    b.o.ends(done(1, Some("INBOX/z")), None);
}

#[test]
fn news_goes_with_its_account_and_its_window() {
    let mut b = Both::new();
    renamed_in_silence(&mut b);
    b.o.relist(true);
    b.w.bind(true);
    // The same place in the library of now.
    b.w.show("INBOX/a");
    b.tell();
    assert_eq!(b.w.library.place().at(), &folder("INBOX/a"));
    // The window closed. The next one reads what there is.
    let mut b = Both::new();
    renamed_in_silence(&mut b);
    let _ = b.o.work.tell(None);
    b.tell();
    assert_eq!(b.w.library.place().at(), &folder("INBOX/a"));
}

#[test]
fn something_restored_elsewhere_is_there_and_not_where_it_was() {
    let mut b = Both::new();
    b.w.act(|l| l.show(At::All));
    b.w.click("b.note");
    let item = b.w.library.item_for(Action::Delete).unwrap();
    b.act(|w| w.delete(&item));
    b.ends(done(1, None), Some(&deleted("INBOX/b.note", 5).key));
    b.act(|w| w.press(1, notedown_app_model::jobs::JobAction::Undo, false));
    // Another note has its old place now.
    b.ends(done(2, Some("INBOX/c.note")), None);
    assert!(!b.w.names().contains(&"b.note".to_owned()));
}

/// F2 on the row that is picked already picks nothing anew.
#[test]
fn a_new_folder_takes_no_name_away_that_is_typed() {
    let mut b = Both::new();
    b.w.show("INBOX");
    b.makes("z");
    b.w.click("c.pdf");
    b.ends(done(1, Some("INBOX/z")), None);
    b.w.act(Library::begin_rename);
    b.w.types("typed");
    listed(&mut b, vec![dir("INBOX/z"), file("INBOX/c.pdf")]);
    assert_eq!(b.w.library.name_field().unwrap().1.text, "typed");
    // The user types in the row that was picked before it.
    let mut b = Both::new();
    b.w.show("INBOX");
    b.w.click("c.pdf");
    b.makes("z");
    b.w.act(Library::begin_rename);
    b.w.types("typed");
    b.ends(done(1, Some("INBOX/z")), None);
    listed(&mut b, vec![dir("INBOX/z"), file("INBOX/c.pdf")]);
    assert_eq!(b.w.typed().as_deref(), Some("typed"));
    assert_eq!(b.w.picked(), Some("c.pdf"));
    // The other way round.
    b.w.ends(End::Escape);
    b.w.act(Library::begin_rename);
    b.w.types("typed");
    b.act(|w| w.new_folder(&into("INBOX"), "y"));
    b.ends(done(2, Some("INBOX/y")), None);
    listed(&mut b, vec![dir("INBOX/y"), file("INBOX/c.pdf")]);
    assert_eq!(b.w.library.name_field().unwrap().1.text, "typed");
}

/// The second one is typed before the core made the first.
#[test]
fn of_two_new_folders_the_last_is_picked() {
    let mut b = Both::new();
    b.w.show("INBOX");
    b.w.click("c.pdf");
    b.makes("y");
    b.makes("z");
    b.ends(done(1, Some("INBOX/y")), None);
    listed(&mut b, vec![dir("INBOX/y"), file("INBOX/c.pdf")]);
    assert_eq!(b.w.picked(), Some("y"));
    b.ends(done(2, Some("INBOX/z")), None);
    listed(&mut b, vec![dir("INBOX/y"), dir("INBOX/z")]);
    assert_eq!(b.w.picked(), Some("z"));
}

/// One that is made elsewhere has no row here, so not all pages are loaded for it.
#[test]
fn a_folder_that_is_made_in_another_one_is_not_looked_for() {
    let mut b = Both::new();
    let all = (0..250).map(|n| dir(&format!("INBOX/{n:03}")));
    b.w.folder("INBOX", all.collect());
    b.w.bind(false);
    b.w.show("INBOX");
    b.act(|w| w.new_folder(&into("INBOX/000"), "z"));
    b.makes("y");
    b.ends(done(1, Some("INBOX/000/z")), None);
    assert_eq!(b.w.names().len(), 100);
}

#[test]
fn a_new_folder_is_found_on_a_later_page() {
    let mut b = Both::new();
    let name = |n: usize| dir(&format!("INBOX/{n:03}"));
    let mut all: Vec<_> = (0..250).map(name).collect();
    all.push(dir("INBOX/z"));
    b.w.folder("INBOX", all);
    b.w.bind(false);
    b.w.show("INBOX");
    assert_eq!(b.w.names().len(), 100);
    b.makes("z");
    b.ends(done(1, Some("INBOX/z")), None);
    assert_eq!(b.w.picked(), Some("z"));
}

#[test]
fn a_folder_of_another_account_takes_nothing() {
    let mut b = Both::new();
    b.w.show("INBOX/a");
    b.makes("z");
    b.ends(done(1, Some("INBOX/a/z")), None);
    // The server does not list it, so nobody knows whether the new account has it.
    b.w.folders.remove("INBOX/a");
    b.w.leave_for("bob");
    assert!(b.w.library.place().is_of_other_account());
    assert_eq!(b.w.library.folder_at(None), None);
    assert!(!b.w.library.can().contains(&Action::NewFolder));
    assert!(b.w.library.list_menu().iter().all(|item| !item.enabled));
    // Nor is the new folder of before picked in the library of now.
    b.w.folder("INBOX/a", vec![dir("INBOX/a/z")]);
    b.w.show_again("INBOX/a");
    assert_eq!(b.w.picked(), None);
}

/// A new binding lists all anew, so nothing waits for the listing any more.
#[test]
fn a_moved_folder_that_never_comes_closes() {
    let mut b = Both::new();
    b.w.act(|l| l.toggle("INBOX"));
    b.w.act(|l| l.toggle("INBOX/a"));
    b.act(|w| w.rename(&item("INBOX/a"), "z"));
    b.ends(done(1, Some("INBOX/z")), None);
    b.relist(false);
    listed(&mut b, vec![dir("INBOX/other")]);
    let opened: Vec<_> = b.w.library.tree().opened().collect();
    assert_eq!(opened, ["INBOX"]);
}
