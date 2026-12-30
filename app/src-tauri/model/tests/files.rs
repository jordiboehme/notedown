//! What the window does with files: the menus, the names, a drag, and how the view follows a change.

mod common;

use common::both::Both;
use common::office::{change, deleted, done, failed, item};
use common::search::{search, window as searching};
use common::window::{ACCOUNT, Window, folder};
use common::{dir, file};
use notedown_app_core::library::{JobState, LibraryState};
use notedown_app_model::actions::{Action, Item, MenuItem};
use notedown_app_model::library::{Library, NameAt, Named, News};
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
    words(&w.library.row_menu())
}

// The menus.

#[test]
fn l43_a_folder_of_the_device_only_takes_files() {
    let mut w = Window::at("INBOX");
    w.act(|l| l.toggle("INBOX"));
    let tree = |path: &str| words(&w.library.tree_menu(path));
    assert_eq!(tree("INBOX"), "New Folder, Add Files...");
    assert_eq!(tree("NOTE/Note"), "New Folder, Add Files...");
    assert_eq!(
        tree("INBOX/a"),
        "Open, New Folder, Add Files..., Rename, Delete"
    );
    // A folder that the tree does not have any more.
    assert_eq!(
        tree("INBOX/gone"),
        "Open, New Folder, Add Files..., (Rename), (Delete)"
    );
    assert_eq!(w.library.tree_item_for("INBOX", Action::Rename), None);
    assert_eq!(w.library.tree_item_for("INBOX/a", Action::Delete), {
        let a = dir("INBOX/a");
        Some(Item {
            id: Some(a.id),
            path: a.path,
            kind: RowKind::Folder,
            writable: true,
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
        "Rename, Download, Delete, Show in Folder"
    );
    assert_eq!(
        w.library.can(),
        [
            Action::Rename,
            Action::Delete,
            Action::Download,
            Action::ShowInFolder
        ]
    );
    // One by its text.
    assert_eq!(
        hit_menu(&mut w, "INBOX/b.note"),
        "Open, Save Markdown..., Rename, Download, Delete, Show in Folder"
    );
    // The folder behind the results takes nothing now.
    assert!(w.library.list_menu().is_empty());
    w.state(LibraryState::Unreachable);
    let off = "Open, Save Markdown..., (Rename), (Download), (Delete), (Show in Folder)";
    assert_eq!(hit_menu(&mut w, "INBOX/b.note"), off);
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
        ("INBOX/plan.pdf", RowKind::File, None)
    );
    w.act(|l| l.end_search());
    assert_eq!(delete(&w).unwrap().path, "NOTE/Note/Work/Plan.note");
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

fn name_at(w: &mut Window) -> Option<NameAt> {
    w.library.name_field().map(|(at, _)| at)
}

fn type_name(w: &mut Window, name: &str) {
    let (_, field) = w.library.name_field().expect("a field");
    name.clone_into(&mut field.text);
}

#[test]
fn l65_rename_of_the_picked_row() {
    let mut w = Window::at("INBOX");
    w.act(Library::begin_rename);
    assert_eq!(name_at(&mut w), None, "nothing is picked");
    w.click("b.note");
    w.act(Library::begin_rename);
    let (at, field) = w.library.name_field().unwrap();
    assert_eq!(at, NameAt::Row("INBOX/b.note".to_owned()));
    assert_eq!(field.text, "b.note");
    assert_eq!(field.take_selection(), Some(0..1));
    type_name(&mut w, "n.note");
    let Some(Named::Rename { item, name }) = w.library.end_name(End::Return) else {
        panic!()
    };
    assert_eq!(
        (item.path.as_str(), name.as_str()),
        ("INBOX/b.note", "n.note")
    );
    assert_eq!(item.id, Some(file("INBOX/b.note").id));
    // The focus goes with Return.
    assert_eq!(w.library.end_name(End::Left), None);
    assert_eq!(name_at(&mut w), None);
    // Nothing new, or given up.
    for (name, how) in [
        ("b.note", End::Return),
        ("n.note", End::Escape),
        ("", End::Left),
    ] {
        w.act(Library::begin_rename);
        type_name(&mut w, name);
        assert_eq!(w.library.end_name(how), None);
        assert_eq!(name_at(&mut w), None);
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
    w.act(|l| l.begin_rename_in_tree("INBOX"));
    assert_eq!(name_at(&mut w), None);
    w.act(|l| l.begin_rename_in_tree("INBOX/a"));
    // The list has a row with this path too.
    let at = NameAt::TreeRow("INBOX/a".to_owned());
    assert_eq!(name_at(&mut w), Some(at.clone()));
    assert_eq!(w.library.place().renaming(), None);
    // Something changes in the list.
    w.folder("INBOX", vec![dir("INBOX/a"), file("INBOX/new.pdf")]);
    w.act(|l| l.notes_changed(&Default::default()));
    assert_eq!(name_at(&mut w), Some(at));
    type_name(&mut w, "z");
    let Some(Named::Rename { item, name }) = w.library.end_name(End::Left) else {
        panic!()
    };
    assert_eq!((item.path.as_str(), name.as_str()), ("INBOX/a", "z"));
    assert_eq!(item.id, Some(dir("INBOX/a").id));
    // Its row is gone.
    w.act(|l| l.begin_rename_in_tree("INBOX/a"));
    w.act(|l| l.toggle("INBOX"));
    assert_eq!(name_at(&mut w), None);
}

#[test]
fn a_name_ends_with_its_row() {
    // Another row.
    let mut w = Window::at("INBOX");
    w.click("b.note");
    w.act(Library::begin_rename);
    w.click("b.note");
    assert!(name_at(&mut w).is_some(), "a click on the same row");
    w.click("c.pdf");
    assert_eq!(name_at(&mut w), None);
    // A search and its end.
    w.act(Library::begin_rename);
    search(&mut w, "c");
    assert_eq!(name_at(&mut w), None);
    let id = hit(&w, "INBOX/c.pdf");
    w.act(|l| l.right_click(&id));
    w.act(Library::begin_rename);
    assert_eq!(name_at(&mut w), Some(NameAt::Row("INBOX/c.pdf".to_owned())));
    w.act(|l| l.end_search());
    assert_eq!(name_at(&mut w), None);
    // A result that is gone.
    search(&mut w, "c");
    w.act(|l| l.right_click(&id));
    w.act(Library::begin_rename);
    w.act(|l| {
        l.follow(&Change {
            from: "INBOX/c.pdf".to_owned(),
            to: None,
        })
    });
    assert_eq!(name_at(&mut w), None);
    // The server is away, so there are no rows.
    let mut w = Window::at("INBOX");
    w.click("b.note");
    w.act(Library::begin_rename);
    w.state(LibraryState::Unreachable);
    assert_eq!(name_at(&mut w), None);
}

#[test]
fn l64_a_new_folder_in_the_shown_one() {
    let mut w = Window::at("INBOX");
    w.act(Library::begin_new_folder);
    assert_eq!(name_at(&mut w), Some(NameAt::NewFolder));
    let named = w.library.end_name(End::Return);
    let wanted = Named::NewFolder {
        parent: "INBOX".to_owned(),
        name: "untitled folder".to_owned(),
    };
    assert_eq!(named, Some(wanted));
    // Not where no folder is shown.
    w.act(|l| l.show(At::All));
    w.act(Library::begin_new_folder);
    assert_eq!(name_at(&mut w), None);
}

#[test]
fn l64_a_folder_that_is_not_shown_is_shown_first() {
    let mut w = Window::at("INBOX");
    w.act(|l| l.begin_new_folder_in("INBOX/a"));
    assert_eq!(w.library.place().at(), &folder("INBOX/a"));
    assert_eq!(w.names(), ["x.note"]);
    let named = w.library.end_name(End::Return);
    assert!(matches!(named, Some(Named::NewFolder { parent, .. }) if parent == "INBOX/a"));
    // In the shown one everything stays as it is.
    w.click("x.note");
    w.act(|l| l.begin_new_folder_in("INBOX/a"));
    assert_eq!(w.picked(), Some("x.note"));
    assert_eq!(name_at(&mut w), Some(NameAt::NewFolder));
    // From a search.
    let mut w = searching();
    search(&mut w, "plan");
    w.act(|l| l.begin_new_folder_in("NOTE/Note/Work"));
    assert!(!w.library.is_searching());
    assert_eq!(name_at(&mut w), Some(NameAt::NewFolder));
    // One that takes no files stays where it is.
    w.act(|l| l.begin_new_folder_in("INBOX/.hidden"));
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
    w.library.end_name(End::Escape);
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
    let over = |w: &Window, id: Option<&RowId>| w.library.folder_at(id);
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

impl Window {
    /// The core tells the folder anew, for the list and for the tree.
    fn show_again(&mut self, path: &str) {
        for folders_only in [false, true] {
            self.revision += 100;
            let entries = self.folders[path].clone();
            let kind = notedown_app_core::library::EntryKind::Folder;
            let entries = entries
                .into_iter()
                .filter(|e| !folders_only || e.kind == kind);
            let read = common::folder_read(path, entries.collect(), None, self.revision);
            self.act(|l| l.news(News::Folder { folders_only, read }));
        }
    }
}

#[test]
fn l64_the_new_folder_is_picked_when_it_is_there() {
    let mut b = Both::new();
    b.w.show("INBOX");
    b.w.click("c.pdf");
    b.act(|w| w.new_folder("INBOX", "z"));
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
    b.act(|w| w.new_folder("INBOX", "a"));
    b.ends(done(2, Some("INBOX/a")), None);
    assert_eq!(b.w.picked(), Some("a"));
}

#[test]
fn l64_a_new_folder_takes_nothing_away_from_the_user() {
    let with_z = || vec![dir("INBOX/z"), file("INBOX/b.note"), file("INBOX/c.pdf")];
    let made = || {
        let mut b = Both::new();
        b.w.show("INBOX");
        b.act(|w| w.new_folder("INBOX", "z"));
        b
    };
    // Something else was picked meanwhile.
    let mut b = made();
    b.ends(done(1, Some("INBOX/z")), None);
    b.w.click("c.pdf");
    listed(&mut b, with_z());
    assert_eq!(b.w.picked(), Some("c.pdf"));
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
    type_name(&mut b.w, "n.note");
    let named = b.w.library.end_name(End::Return).unwrap();
    b.act(|w| w.name(named));
    b.w.act(Library::begin_new_folder);
    let named = b.w.library.end_name(End::Return).unwrap();
    b.act(|w| w.name(named));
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
    b.w.act(|l| {
        l.news(News::Relist {
            leave: true,
            account: Some(ACCOUNT.to_owned()),
        })
    });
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
    type_name(&mut w, "secret");
    let mut said = format!("{item:?} {:?}", w.library.name_field());
    said += &format!("{:?}", w.library.place());
    said += &format!("{:?}", w.library.end_name(End::Return));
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
    b.act(|w| w.new_folder("INBOX", "z"));
    b.w.click("c.pdf");
    b.ends(done(1, Some("INBOX/z")), None);
    b.w.act(Library::begin_rename);
    type_name(&mut b.w, "typed");
    listed(&mut b, vec![dir("INBOX/z"), file("INBOX/c.pdf")]);
    assert_eq!(b.w.library.name_field().unwrap().1.text, "typed");
    // The other way round.
    b.w.library.end_name(End::Escape);
    b.w.act(Library::begin_rename);
    type_name(&mut b.w, "typed");
    b.act(|w| w.new_folder("INBOX", "y"));
    b.ends(done(2, Some("INBOX/y")), None);
    listed(&mut b, vec![dir("INBOX/y"), file("INBOX/c.pdf")]);
    assert_eq!(b.w.library.name_field().unwrap().1.text, "typed");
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
    b.act(|w| w.new_folder("INBOX", "z"));
    b.ends(done(1, Some("INBOX/z")), None);
    assert_eq!(b.w.picked(), Some("z"));
}

#[test]
fn a_folder_of_another_account_takes_nothing() {
    let mut b = Both::new();
    b.w.show("INBOX/a");
    b.act(|w| w.new_folder("INBOX/a", "z"));
    b.ends(done(1, Some("INBOX/a/z")), None);
    // The server does not list it, so nobody knows whether the new account has it.
    b.w.folders.remove("INBOX/a");
    b.w.act(|l| {
        l.news(News::Relist {
            leave: true,
            account: Some("bob".to_owned()),
        })
    });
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
