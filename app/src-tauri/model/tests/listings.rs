//! How the listed folders follow the answers and the events of the core.

mod common;

use std::slice::from_ref as only;

use common::{dir, file, folder_read};
use notedown_app_core::library::{Key, LibraryError, LibraryState};
use notedown_app_model::command::{Command, ListAsk};
use notedown_app_model::listings::Listings;

fn list(path: &str) -> Key {
    Key::new(path, false)
}

fn tree(path: &str) -> Key {
    Key::new(path, true)
}

/// Listings where `keys` are shown.
fn showing(keys: &[Key]) -> Listings {
    let mut listings = Listings::default();
    show(&mut listings, keys);
    listings
}

fn show(listings: &mut Listings, keys: &[Key]) -> Option<Command> {
    listings.show(keys.iter().cloned().collect(), false)
}

fn ask(command: Option<Command>) -> ListAsk {
    match command {
        Some(Command::List(ask)) => ask,
        other => panic!("{other:?} lists nothing"),
    }
}

fn names(listings: &Listings, key: &Key) -> Vec<String> {
    let folder = listings.folder(key).map(|read| read.folder());
    let entries = folder.into_iter().flat_map(|folder| &folder.entries);
    entries.map(|entry| entry.name.clone()).collect()
}

fn files(names: &[&str]) -> Vec<notedown_app_core::library::Entry> {
    names
        .iter()
        .map(|name| file(&format!("INBOX/{name}")))
        .collect()
}

fn unreachable() -> LibraryError {
    LibraryError::NotReady(LibraryState::Unreachable)
}

const SILENT: &str = "The server does not answer.";

#[test]
fn the_tree_and_the_list_have_their_own_listing_of_a_path() {
    let mut l = showing(&[list("INBOX"), tree("INBOX")]);
    assert!(l.changed(false, folder_read("INBOX", files(&["a"]), None, 0)));
    assert!(l.changed(true, folder_read("INBOX", vec![], None, 0)));
    assert_eq!(names(&l, &list("INBOX")), ["a"]);
    assert!(names(&l, &tree("INBOX")).is_empty());
}

#[test]
fn the_folder_of_the_higher_revision_stays() {
    let inbox = list("INBOX");
    let mut l = showing(only(&inbox));
    // An answer that comes after a newer event.
    let late = ask(l.list(&inbox));
    l.changed(false, folder_read("INBOX", files(&["a", "b"]), None, 8));
    assert!(!l.listed(
        late,
        Ok(folder_read("INBOX", files(&["a"]), Some("t1:a"), 7))
    ));
    assert_eq!(names(&l, &inbox), ["a", "b"]);
    assert!(!l.has_more(&inbox));
    assert!(!l.changed(false, folder_read("INBOX", vec![], None, 6)));
    assert_eq!(names(&l, &inbox), ["a", "b"]);
    // One as new as the kept folder is taken.
    let again = ask(l.list(&inbox));
    assert!(l.listed(again, Ok(folder_read("INBOX", files(&["c"]), None, 8))));
    assert_eq!(names(&l, &inbox), ["c"]);
    // A new binding and a folder that was closed forget their revision.
    l.relist();
    show(&mut l, only(&inbox));
    l.changed(false, folder_read("INBOX", files(&["d"]), None, 2));
    assert_eq!(names(&l, &inbox), ["d"]);
    show(&mut l, &[]);
    show(&mut l, only(&inbox));
    l.changed(false, folder_read("INBOX", files(&["e"]), None, 1));
    assert_eq!(names(&l, &inbox), ["e"]);
}

#[test]
fn paging_goes_on_from_the_newest_cursor() {
    let inbox = list("INBOX");
    let mut l = showing(only(&inbox));
    let first = ask(l.list(&inbox));
    l.listed(
        first,
        Ok(folder_read("INBOX", files(&["a"]), Some("t1:a"), 0)),
    );
    assert!(l.has_more(&inbox));
    // An event completes the folder.
    l.changed(false, folder_read("INBOX", files(&["a", "b"]), None, 0));
    assert!(!l.has_more(&inbox));
    assert_eq!(l.next(&inbox), None);
    // After a gap the core listed page 1 again by itself.
    l.changed(false, folder_read("INBOX", files(&["a"]), Some("t2:a"), 0));
    assert_eq!(ask(l.next(&inbox)).cursor(), Some("t2:a"));
}

#[test]
fn a_folder_is_listed_page_by_page_with_one_call_at_a_time() {
    let inbox = list("INBOX");
    let mut l = showing(only(&inbox));
    let first = ask(l.list(&inbox));
    assert_eq!((first.key(), first.cursor()), (&inbox, None));
    assert_eq!(l.list(&inbox), None);
    assert!(l.is_busy(&inbox));
    l.listed(
        first,
        Ok(folder_read("INBOX", files(&["a"]), Some("t1:a"), 0)),
    );
    assert!(!l.is_busy(&inbox));

    let second = ask(l.next(&inbox));
    assert_eq!(second.cursor(), Some("t1:a"));
    assert_eq!(l.next(&inbox), None);
    assert_eq!(l.list(&inbox), None);
    l.listed(
        second,
        Ok(folder_read("INBOX", files(&["a", "b"]), None, 0)),
    );
    assert_eq!(names(&l, &inbox), ["a", "b"]);
    assert_eq!(l.next(&inbox), None);
}

#[test]
fn an_answer_from_before_a_new_binding_is_dropped() {
    let export = tree("EXPORT");
    let mut l = showing(only(&export));
    let old = ask(l.list(&export));
    l.relist();
    assert!(!l.is_busy(&export));
    show(&mut l, only(&export));
    let new = ask(l.list(&export));
    assert!(!l.listed(
        old,
        Ok(folder_read("EXPORT", vec![dir("EXPORT/old")], None, 9))
    ));
    assert!(names(&l, &export).is_empty());
    // The new call still runs.
    assert_eq!(l.list(&export), None);
    assert!(l.listed(
        new,
        Ok(folder_read("EXPORT", vec![dir("EXPORT/new")], None, 1))
    ));
    assert_eq!(names(&l, &export), ["new"]);

    // Its error too.
    let old = ask(l.list(&export));
    l.relist();
    show(&mut l, only(&export));
    assert!(!l.listed(old, Err(unreachable())));
    assert_eq!(l.error(&export), None);
}

/// A window that opens again starts with a new model. A call of the one before may still run.
#[test]
fn an_answer_for_another_window_is_dropped() {
    let inbox = list("INBOX");
    let old = ask(showing(only(&inbox)).list(&inbox));
    let mut l = showing(only(&inbox));
    let new = ask(l.list(&inbox));
    assert_ne!(old, new);
    assert!(!l.listed(old, Ok(folder_read("INBOX", files(&["old"]), None, 9))));
    assert!(l.is_busy(&inbox));
}

#[test]
fn a_folder_that_cannot_be_listed_says_why() {
    let inbox = list("INBOX");
    let mut l = showing(only(&inbox));
    let failing = ask(l.list(&inbox));
    assert!(l.listed(failing, Err(unreachable())));
    assert_eq!(l.error(&inbox), Some(SILENT));
    assert!(!l.is_busy(&inbox));
    assert!(!l.is_missing(&inbox));
    // Tried again, and then it is there.
    assert!(l.try_failed_again());
    assert_eq!(l.error(&inbox), None);
    let again = ask(l.list(&inbox));
    l.listed(
        again,
        Ok(folder_read("INBOX", files(&["a"]), Some("t1:a"), 3)),
    );

    // A next page that fails keeps the rows, the cursor and the revision.
    let next = ask(l.next(&inbox));
    l.listed(next, Err(unreachable()));
    assert_eq!(l.error(&inbox), Some(SILENT));
    assert_eq!(names(&l, &inbox), ["a"]);
    assert!(!l.changed(false, folder_read("INBOX", vec![], None, 2)));
    let next = ask(l.next(&inbox));
    assert_eq!(next.cursor(), Some("t1:a"));
    // The next event takes the error away.
    l.changed(false, folder_read("INBOX", files(&["a", "b"]), None, 4));
    assert_eq!(l.error(&inbox), None);
}

/// "The library changed" is never shown: a new binding follows. Until then nothing asks again.
#[test]
fn a_call_that_crossed_a_binding_waits_for_the_next() {
    let inbox = list("INBOX");
    let mut l = showing(only(&inbox));
    let crossed = ask(l.list(&inbox));
    assert!(!l.listed(crossed, Err(LibraryError::Changed)));
    assert_eq!(l.error(&inbox), None);
    assert_eq!(l.list(&inbox), None);
    l.relist();
    show(&mut l, only(&inbox));
    let _ = ask(l.list(&inbox));
}

#[test]
fn an_error_of_the_core_is_shown_with_the_rows() {
    let inbox = list("INBOX");
    let mut l = showing(only(&inbox));
    let mut gone = common::listed("INBOX", files(&["a"]), Some("t1:a"), 3);
    gone.folder.error = Some("This folder is not there anymore.".to_owned());
    l.changed(
        false,
        notedown_app_model::listings::FolderRead::new(gone, &common::places),
    );
    assert_eq!(l.error(&inbox), Some("This folder is not there anymore."));
    assert_eq!(names(&l, &inbox), ["a"]);
}

#[test]
fn only_shown_listings_are_kept() {
    let export = tree("EXPORT");
    let read = |revision| folder_read("EXPORT", vec![dir("EXPORT/a")], None, revision);
    let mut l = Listings::default();
    // Nothing is shown yet, and an event that was on its way when the folder closed.
    assert!(!l.changed(true, read(0)));
    show(&mut l, &[]);
    assert!(!l.changed(true, read(0)));
    assert_eq!(l.list(&export), None);
    show(&mut l, only(&export));
    assert!(l.is_missing(&export));

    // An answer that comes after the folder closed, and after it opened again: the core forgot the
    // folder in between and does not follow it.
    let late = ask(l.list(&export));
    show(&mut l, &[]);
    show(&mut l, only(&export));
    let fresh = ask(l.list(&export));
    assert!(!l.listed(late, Ok(read(0))));
    assert!(l.is_missing(&export));
    assert!(l.listed(fresh, Ok(read(1))));
    // So does its error.
    show(&mut l, &[]);
    assert!(l.is_missing(&export));
    show(&mut l, only(&export));
    let failing = ask(l.list(&export));
    show(&mut l, &[]);
    assert!(!l.listed(failing, Err(unreachable())));
    assert_eq!(l.error(&export), None);
}

#[test]
fn the_core_hears_what_is_shown_only_when_it_changes() {
    let said = |command: Option<Command>| match command {
        Some(Command::Shown { listings, bin }) => {
            let listings = listings.into_iter().map(|l| (l.path, l.folders_only));
            (listings.collect::<Vec<_>>(), bin)
        }
        other => panic!("{other:?}"),
    };
    let both = [list("INBOX"), tree("NOTE/Note"), tree("INBOX")];
    let mut l = Listings::default();
    assert_eq!(
        said(show(&mut l, &both)),
        (
            // By path, and the listing of the tree first.
            vec![
                ("INBOX".to_owned(), true),
                ("INBOX".to_owned(), false),
                ("NOTE/Note".to_owned(), true)
            ],
            false
        )
    );
    assert_eq!(show(&mut l, &both), None);
    // What is not shown any more is forgotten, the rest stays with its cursor.
    l.changed(true, folder_read("NOTE/Note", vec![], None, 0));
    l.changed(false, folder_read("INBOX", files(&["a"]), Some("t1:a"), 0));
    said(show(&mut l, &both[..1]));
    assert!(l.is_missing(&tree("NOTE/Note")));
    assert!(l.has_more(&list("INBOX")));
    // The core forgets it with a new binding.
    l.relist();
    said(show(&mut l, &both[..1]));
    assert_eq!(show(&mut l, &both[..1]), None);
    // The bin counts too.
    let keys = || both[..1].iter().cloned().collect();
    assert!(said(l.show(keys(), true)).1);
    assert_eq!(l.show(keys(), true), None);
}
