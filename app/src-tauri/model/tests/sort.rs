//! The order of the lists.

mod common;

use common::{dir, file, folder_read, note, notes_read, places};
use notedown_app_core::library::{EntryKind, RecycleItem};
use notedown_app_core::notes::NoteSummary;
use notedown_app_model::rows::BinRead;
use notedown_app_model::sort::{Column, ListKind, Sort, Sorts, head_name, sort_menu};
use notedown_app_model::sort::{order_bin, order_folder, order_notes};

const fn up(by: Column) -> Sort {
    Sort {
        by,
        ascending: true,
    }
}

const fn down(by: Column) -> Sort {
    Sort {
        by,
        ascending: false,
    }
}

#[test]
fn a_click_on_a_head_sorts_up_and_a_second_one_down() {
    use Column::{Changed, Name, Pages, Size};
    assert_eq!(up(Name).click(Size), up(Size));
    assert_eq!(down(Changed).click(Pages), up(Pages));
    assert_eq!(up(Size).click(Size), down(Size));
    assert_eq!(down(Size).click(Size), up(Size));
}

#[test]
fn each_kind_of_list_has_its_own_order() {
    let mut sorts = Sorts::default();
    assert_eq!(sorts.get(ListKind::Notes), down(Column::Changed));
    assert_eq!(sorts.get(ListKind::Folder), up(Column::Name));
    assert_eq!(sorts.get(ListKind::Bin), down(Column::Deleted));
    sorts.set(ListKind::Notes, up(Column::Pages));
    sorts.set(ListKind::Bin, down(Column::Size));
    assert_eq!(sorts.get(ListKind::Notes), up(Column::Pages));
    assert_eq!(sorts.get(ListKind::Folder), up(Column::Name));
    assert_eq!(sorts.get(ListKind::Bin), down(Column::Size));
    // A folder has no pages.
    sorts.set(ListKind::Folder, up(Column::Pages));
    assert_eq!(sorts.get(ListKind::Folder), up(Column::Name));
}

#[test]
fn what_was_saved_is_checked() {
    for kind in [ListKind::Notes, ListKind::Folder, ListKind::Bin] {
        for column in kind.columns() {
            assert_eq!(Sort::saved(kind, column.id(), false), Some(down(*column)));
        }
        assert!(kind.columns().contains(&kind.first_sort().by));
        assert_eq!(Sort::saved(kind, "nonsense", true), None);
    }
    assert_eq!(Sort::saved(ListKind::Folder, "pages", true), None);
    // The names of the released app.
    let ids = |kind: ListKind| kind.columns().iter().map(|c| c.id()).collect::<Vec<_>>();
    assert_eq!(ids(ListKind::Notes), ["name", "folder", "pages", "date"]);
    assert_eq!(ids(ListKind::Folder), ["name", "date", "size"]);
    assert_eq!(ids(ListKind::Bin), ["name", "folder", "deleted", "size"]);
}

#[test]
fn heads_and_the_menu_say_the_order() {
    let title = |kind: ListKind| {
        kind.columns()
            .iter()
            .map(|c| c.title(kind))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        title(ListKind::Notes),
        ["Name", "Folder", "Pages", "Changed"]
    );
    assert_eq!(title(ListKind::Folder), ["Name", "Changed", "Size"]);
    assert_eq!(title(ListKind::Bin), ["Name", "Was in", "Deleted", "Size"]);
    let name = |by, sort| head_name(ListKind::Folder, by, sort);
    assert_eq!(name(Column::Size, up(Column::Name)), "Sort by Size");
    assert_eq!(
        name(Column::Size, up(Column::Size)),
        "Size, sorted ascending"
    );
    assert_eq!(
        name(Column::Size, down(Column::Size)),
        "Size, sorted descending"
    );

    let menu = sort_menu(ListKind::Folder, down(Column::Size));
    let lines: Vec<_> = menu.iter().map(|e| (e.text, e.ticked, e.sort)).collect();
    assert_eq!(
        lines,
        [
            ("Name", false, up(Column::Name)),
            ("Changed", false, up(Column::Changed)),
            ("Size", true, down(Column::Size)),
            ("Ascending", false, up(Column::Size)),
            ("Descending", true, down(Column::Size)),
        ]
    );
}

fn titles(sort: Sort) -> Vec<String> {
    let make = |title: &str, folder: &str, pages, changed| NoteSummary {
        pages,
        ..note(title, &format!("NOTE/Note/{folder}/{title}.note"), changed)
    };
    let notes = [
        make("Note 10", "b", 2, 3),
        make("note 2", "a", 2, 1),
        make("Alpha", "b", 5, 2),
    ];
    let read = notes_read(&notes, &[]);
    let which: Vec<u32> = vec![0, 1, 2];
    let order = order_notes(&read, &which, sort);
    order
        .iter()
        .map(|i| read.notes()[*i as usize].summary().title.clone())
        .collect()
}

#[test]
fn notes_by_name_folder_pages_and_date() {
    assert_eq!(titles(up(Column::Name)), ["Alpha", "note 2", "Note 10"]);
    assert_eq!(titles(down(Column::Name)), ["Note 10", "note 2", "Alpha"]);
    // Equal values by name, always from A to Z.
    assert_eq!(titles(up(Column::Folder)), ["note 2", "Alpha", "Note 10"]);
    assert_eq!(titles(down(Column::Folder)), ["Alpha", "Note 10", "note 2"]);
    assert_eq!(titles(up(Column::Pages)), ["note 2", "Note 10", "Alpha"]);
    assert_eq!(titles(down(Column::Pages)), ["Alpha", "note 2", "Note 10"]);
    assert_eq!(
        titles(down(Column::Changed)),
        ["Note 10", "Alpha", "note 2"]
    );
}

#[test]
fn notes_with_the_same_name_stay_as_they_came() {
    let same = |n: u64| note("Plan", &format!("NOTE/Note/{n}/Plan.note"), 5);
    let read = notes_read(&[same(3), same(1), same(2)], &[]);
    for sort in [up(Column::Name), down(Column::Name), down(Column::Changed)] {
        assert_eq!(order_notes(&read, &[0, 1, 2], sort), [0, 1, 2]);
    }
}

fn entries(sort: Sort, next: Option<&str>) -> Vec<String> {
    let with = |mut entry: notedown_app_core::library::Entry, size, changed| {
        entry.size = size;
        entry.mtime_ms = changed;
        entry
    };
    let entries = vec![
        with(file("INBOX/file 10.pdf"), Some(300), 3),
        with(dir("INBOX/Zeta"), None, 9),
        with(file("INBOX/File 9.pdf"), Some(100), 1),
        with(dir("INBOX/alpha"), None, 2),
        with(file("INBOX/b.epub"), Some(200), 7),
    ];
    let read = folder_read("INBOX", entries, next, 0);
    let order = order_folder(&read, sort);
    order
        .iter()
        .map(|i| read.folder().entries[*i as usize].name.clone())
        .collect()
}

#[test]
fn a_folder_keeps_the_order_of_the_server_while_it_loads() {
    for by in [Column::Name, Column::Size, Column::Changed] {
        assert_eq!(
            entries(up(by), Some("t1:x")),
            ["file 10.pdf", "Zeta", "File 9.pdf", "alpha", "b.epub"]
        );
    }
}

#[test]
fn folders_come_first() {
    assert_eq!(
        entries(up(Column::Name), None),
        ["alpha", "Zeta", "b.epub", "File 9.pdf", "file 10.pdf"]
    );
    assert_eq!(
        entries(down(Column::Name), None),
        ["Zeta", "alpha", "file 10.pdf", "File 9.pdf", "b.epub"]
    );
    assert_eq!(
        entries(up(Column::Size), None),
        ["alpha", "Zeta", "File 9.pdf", "b.epub", "file 10.pdf"]
    );
    // A folder has no size, so the names decide, and always from A to Z.
    assert_eq!(
        entries(down(Column::Size), None),
        ["alpha", "Zeta", "file 10.pdf", "b.epub", "File 9.pdf"]
    );
    assert_eq!(
        entries(down(Column::Changed), None),
        ["Zeta", "alpha", "b.epub", "file 10.pdf", "File 9.pdf"]
    );
}

#[test]
fn names_that_differ_only_in_case_go_by_their_number() {
    let with_id = |path: &str, id| {
        let mut entry = file(path);
        entry.id = id;
        entry
    };
    let both = vec![with_id("INBOX/A.pdf", 2), with_id("INBOX/a.pdf", 1)];
    let read = folder_read("INBOX", both, None, 0);
    assert_eq!(order_folder(&read, up(Column::Name)), [1, 0]);
    assert_eq!(order_folder(&read, down(Column::Name)), [0, 1]);
    assert_eq!(order_folder(&read, down(Column::Size)), [1, 0]);
}

pub fn item(path: &str, kind: EntryKind, deleted_at: i64, size: u64) -> RecycleItem {
    RecycleItem {
        key: path.to_owned(),
        path: path.to_owned(),
        name: path.rsplit('/').next().unwrap().to_owned(),
        kind,
        deleted_at,
        size,
        files: None,
    }
}

#[test]
fn the_bin_by_each_column() {
    let items = vec![
        item("NOTE/Note/x/b.note", EntryKind::File, 3, 50),
        // The server gives a folder the size of its files.
        item("NOTE/Note/Work", EntryKind::Folder, 1, 900),
        item("INBOX/a.note", EntryKind::File, 2, 5),
    ];
    let names = |sort, complete| {
        let read = BinRead::new(items.clone(), complete, &places);
        let order = order_bin(&read, sort);
        order
            .iter()
            .map(|i| items[*i as usize].name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(up(Column::Name), true), ["a.note", "b.note", "Work"]);
    assert_eq!(
        names(up(Column::Folder), true),
        ["a.note", "Work", "b.note"]
    );
    assert_eq!(
        names(down(Column::Deleted), true),
        ["b.note", "a.note", "Work"]
    );
    assert_eq!(
        names(up(Column::Deleted), true),
        ["Work", "a.note", "b.note"]
    );
    assert_eq!(names(up(Column::Size), true), ["Work", "a.note", "b.note"]);
    assert_eq!(
        names(down(Column::Size), true),
        ["b.note", "a.note", "Work"]
    );
    // The order of the server until the last page came.
    assert_eq!(names(up(Column::Size), false), ["b.note", "Work", "a.note"]);
}
