//! The folders in the sidebar.

mod common;

use common::{dir, file, folder_read};
use notedown_app_core::library::{Entry, Key};
use notedown_app_model::listings::Listings;
use notedown_app_model::tree::{Tree, TreeRow};

struct Fixture {
    listings: Listings,
    tree: Tree,
}

impl Fixture {
    /// The tree with `open` folders, of which `listed` are there: path, folders, next page.
    fn new(open: &[&str], listed: &[(&str, Vec<Entry>, Option<&str>)]) -> Self {
        let mut listings = Listings::default();
        let keys = open.iter().map(|path| Key::new(path, true));
        listings.show(keys.collect(), false);
        for (path, entries, next) in listed {
            listings.changed(true, folder_read(path, entries.clone(), *next, 1));
        }
        let mut tree = Tree::default();
        for path in open {
            tree.toggle(path);
        }
        let mut fixture = Self { listings, tree };
        fixture.build(None);
        fixture
    }

    fn build(&mut self, selected: Option<&str>) {
        self.tree.build(&self.listings, selected);
    }

    fn row(&self, path: &str) -> &TreeRow {
        self.tree
            .rows()
            .iter()
            .find(|row| row.path == path)
            .unwrap()
    }

    fn paths(&self) -> Vec<&str> {
        self.tree
            .rows()
            .iter()
            .map(|row| row.path.as_str())
            .collect()
    }

    fn missing(&self) -> Vec<&str> {
        self.tree
            .missing()
            .iter()
            .map(|key| key.path.as_str())
            .collect()
    }

    fn more(&self) -> Vec<&str> {
        self.tree
            .more()
            .iter()
            .map(|key| key.path.as_str())
            .collect()
    }
}

#[test]
fn it_starts_with_the_six_folders_closed() {
    let f = Fixture::new(&[], &[]);
    let rows: Vec<_> = f
        .tree
        .rows()
        .iter()
        .map(|r| (r.name.as_str(), r.path.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Note", "NOTE/Note"),
            ("Document", "DOCUMENT/Document"),
            ("Inbox", "INBOX"),
            ("Export", "EXPORT"),
            ("Screenshot", "SCREENSHOT"),
            ("MyStyle", "NOTE/MyStyle"),
        ]
    );
    assert!(
        f.tree
            .rows()
            .iter()
            .all(|r| r.depth == 0 && !r.open && !r.writable)
    );
    assert!(f.missing().is_empty());
}

/// The window keeps what it measured of the rows until they are other ones.
#[test]
fn each_build_can_be_told_from_the_others() {
    let mut fixture = Fixture::new(&[], &[]);
    let (first, same) = (fixture.tree.built(), fixture.tree.clone().built());
    assert!(first.is_some());
    assert_eq!(first, same);
    fixture.build(None);
    assert_ne!(fixture.tree.built(), first);
    assert_ne!(Fixture::new(&[], &[]).tree.built(), first);
}

#[test]
fn a_folder_is_listed_only_when_it_is_open() {
    let f = Fixture::new(&["NOTE/Note"], &[]);
    assert_eq!(f.missing(), ["NOTE/Note"]);
    assert!(f.row("NOTE/Note").open && f.row("NOTE/Note").loading);

    let f = Fixture::new(
        &["NOTE/Note"],
        &[("NOTE/Note", vec![dir("NOTE/Note/Work")], None)],
    );
    assert!(f.missing().is_empty());
    assert_eq!(
        f.paths()[..3],
        ["NOTE/Note", "NOTE/Note/Work", "DOCUMENT/Document"]
    );
    let work = f.row("NOTE/Note/Work");
    assert_eq!(
        (work.depth, work.open, work.loading, work.writable),
        (1, false, false, true)
    );
}

#[test]
fn it_shows_folders_only_in_the_order_of_names() {
    let entries = vec![file("INBOX/b.pdf"), dir("INBOX/Box 10"), dir("INBOX/box 9")];
    let mut f = Fixture::new(&["INBOX"], &[("INBOX", entries.clone(), None)]);
    f.build(Some("INBOX/Box 10"));
    assert_eq!(f.paths()[2..5], ["INBOX", "INBOX/box 9", "INBOX/Box 10"]);
    assert!(f.row("INBOX/Box 10").selected && !f.row("INBOX/box 9").selected);
    // While it loads the order of the server stays, so that no row jumps.
    let f = Fixture::new(&["INBOX"], &[("INBOX", entries, Some("t1:x"))]);
    assert_eq!(f.paths()[2..5], ["INBOX", "INBOX/Box 10", "INBOX/box 9"]);
}

#[test]
fn it_says_when_a_folder_has_no_folders_or_failed() {
    let mut f = Fixture::new(
        &["EXPORT", "INBOX"],
        &[
            ("EXPORT", vec![], None),
            ("INBOX", vec![dir("INBOX/a")], Some("t1:a")),
        ],
    );
    let gone = common::listed("INBOX", vec![dir("INBOX/a")], Some("t1:a"), 2);
    let mut gone = gone;
    gone.folder.error = Some("This folder is not there\nanymore.".to_owned());
    let gone = notedown_app_model::listings::FolderRead::new(gone, &common::places);
    f.listings.changed(true, gone);
    f.build(None);
    assert!(f.row("EXPORT").empty);
    assert!(!f.row("INBOX").empty);
    let inbox = f.row("INBOX");
    assert_eq!(
        inbox.error.as_deref(),
        Some("This folder is not there anymore.")
    );
    // What came before stays, and nothing more is asked.
    assert!(!inbox.loading);
    assert!(f.paths().contains(&"INBOX/a"));
    assert!(f.more().is_empty() && f.missing().is_empty());
}

#[test]
fn the_listing_of_the_list_is_not_its_own() {
    let mut f = Fixture::new(&["EXPORT"], &[]);
    let keys = [Key::new("EXPORT", true), Key::new("EXPORT", false)];
    f.listings.show(keys.into(), false);
    f.listings.changed(
        false,
        folder_read("EXPORT", vec![dir("EXPORT/old")], None, 1),
    );
    f.build(None);
    assert_eq!(f.missing(), ["EXPORT"]);
    assert!(!f.paths().contains(&"EXPORT/old"));
}

#[test]
fn an_open_folder_with_more_pages_goes_on_loading() {
    let f = Fixture::new(
        &["NOTE/Note"],
        &[("NOTE/Note", vec![dir("NOTE/Note/a")], Some("t1:a"))],
    );
    assert_eq!(f.more(), ["NOTE/Note"]);
    assert!(f.row("NOTE/Note").loading);
}

fn deep() -> Fixture {
    Fixture::new(
        &["INBOX", "INBOX/a", "INBOX/a/b"],
        &[
            ("INBOX", vec![dir("INBOX/a"), dir("INBOX/ab")], None),
            ("INBOX/a", vec![dir("INBOX/a/b")], None),
            ("INBOX/a/b", vec![dir("INBOX/a/b/c")], None),
        ],
    )
}

#[test]
fn closing_a_folder_closes_those_below_it() {
    let mut f = deep();
    f.tree.toggle("INBOX/ab");
    f.tree.show_once("INBOX/a/b/c");
    f.tree.toggle("INBOX/a");
    f.build(None);
    assert_eq!(f.tree.opened().collect::<Vec<_>>(), ["INBOX", "INBOX/ab"]);
    // It takes back the scroll to a folder below it.
    f.tree.toggle("INBOX/a");
    f.tree.toggle("INBOX/a/b");
    f.build(None);
    assert_eq!(f.tree.take_scroll(), None);
}

#[test]
fn it_scrolls_to_a_folder_once_when_its_row_is_there() {
    let mut f = Fixture::new(&["INBOX"], &[]);
    f.tree.show_once("INBOX/a");
    assert_eq!(f.tree.take_scroll(), None);
    f.listings
        .changed(true, folder_read("INBOX", vec![dir("INBOX/a")], None, 1));
    f.build(None);
    assert_eq!(f.tree.take_scroll(), Some(3));
    assert_eq!(f.tree.take_scroll(), None);
}

#[test]
fn a_folder_that_is_gone_does_not_stay_open() {
    let mut f = deep();
    f.listings.changed(
        true,
        folder_read("INBOX", vec![dir("INBOX/ab")], Some("t1:x"), 2),
    );
    f.build(None);
    // It can come with the next page.
    assert_eq!(f.tree.opened().count(), 3);
    f.listings
        .changed(true, folder_read("INBOX", vec![dir("INBOX/ab")], None, 3));
    f.build(None);
    assert_eq!(f.tree.opened().collect::<Vec<_>>(), ["INBOX"]);
}

#[test]
fn open_folders_follow_a_rename() {
    let mut f = deep();
    f.tree.follow("INBOX/a", Some("INBOX/z"));
    assert_eq!(
        f.tree.opened().collect::<Vec<_>>(),
        ["INBOX", "INBOX/z", "INBOX/z/b"]
    );
    f.tree.follow("INBOX/z", None);
    assert_eq!(f.tree.opened().collect::<Vec<_>>(), ["INBOX"]);
}

#[test]
fn the_folders_above_a_folder_open() {
    let mut tree = Tree::default();
    tree.open_above("NOTE/Note/Work/2026");
    assert_eq!(
        tree.opened().collect::<Vec<_>>(),
        ["NOTE/Note", "NOTE/Note/Work"]
    );
    // One that the tree does not have opens nothing.
    let mut tree = Tree::default();
    tree.open_above("OTHER/a/b");
    tree.open_above("INBOX");
    assert_eq!(tree.opened().count(), 0);
}

#[test]
fn what_was_open_is_checked() {
    let open = [
        "INBOX/a/b",
        "INBOX",
        "INBOX/a",
        "EXPORT/x",
        "OTHER",
        "NOTE",
        "INBOX/a//b",
        "",
    ];
    let tree = Tree::with_open(open.map(str::to_owned));
    // One below a closed folder would never show, but the core would follow it.
    assert_eq!(
        tree.opened().collect::<Vec<_>>(),
        ["INBOX", "INBOX/a", "INBOX/a/b"]
    );
}

/// A listing that names itself or a folder elsewhere must not lead the tree in a circle.
#[test]
fn a_folder_with_a_wrong_path_is_left_out() {
    let mut inside = dir("INBOX/a");
    inside.path = "INBOX".to_owned();
    let mut elsewhere = dir("INBOX/b");
    elsewhere.path = "EXPORT/b".to_owned();
    let f = Fixture::new(
        &["INBOX"],
        &[("INBOX", vec![inside, elsewhere, dir("INBOX/c")], None)],
    );
    assert_eq!(f.paths()[2..5], ["INBOX", "INBOX/c", "EXPORT"]);
}

#[test]
fn a_name_from_outside_is_one_line() {
    let f = Fixture::new(
        &["INBOX"],
        &[("INBOX", vec![dir("INBOX/a\n\u{202e}b")], None)],
    );
    assert_eq!(f.tree.rows()[3].name, "a b");
    assert_eq!(f.tree.rows()[3].path, "INBOX/a\n\u{202e}b");
}
