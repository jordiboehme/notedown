//! The search while something changes: a rename, a delete, the state of the library, the lists.

mod common;

use common::search::*;
use common::window::*;
use common::{MINUTE, NOW, Utc, file, note};
use notedown_app_core::library::{LibraryError, LibraryState};
use notedown_app_core::notes::NotesChanged;
use notedown_app_core::notify::LibraryAt;
use notedown_app_model::command::Command;
use notedown_app_model::library::OPEN_AFTER_MS;
use notedown_app_model::place::{At, Change};
use notedown_app_model::rows::{Move, RowKind};
use notedown_app_model::search::{Scope, WAIT_MS};

fn change(w: &mut Window, from: &str, to: Option<&str>) {
    let change = Change {
        from: from.to_owned(),
        to: to.map(str::to_owned),
    };
    w.act(|l| l.follow(&change));
}

fn texts_of(w: &Window) -> Vec<String> {
    let all = shown(w).into_iter();
    all.filter_map(|row| row.strip_prefix("text ").map(str::to_owned))
        .collect()
}

fn names_of(w: &Window) -> Vec<String> {
    let all = shown(w).into_iter();
    all.filter_map(|row| row.strip_prefix("name ").map(str::to_owned))
        .collect()
}

const BOTH: [&str; 2] = ["INBOX/b.note", "NOTE/Note/List.note"];

// Deleted here

#[test]
fn a_note_that_was_deleted_here_goes_at_once_and_stays_away() {
    let mut w = window();
    search(&mut w, "plan");
    assert_eq!(texts_of(&w), BOTH);
    w.holding = true;
    change(&mut w, "INBOX/b.note", None);
    assert_eq!(texts_of(&w), ["NOTE/Note/List.note"]);
    // The store has it until the pipeline writes the note again.
    w.release();
    wait(&mut w);
    assert!(!is_busy(&w));
    assert_eq!(texts_of(&w), ["NOTE/Note/List.note"]);
    // Also in a new search, and with its folder.
    change(&mut w, "NOTE/Note", None);
    search(&mut w, "other");
    assert_eq!(texts_of(&w), [""; 0]);
    assert!(shown(&w).contains(&"No text matches.".to_owned()));
}

#[test]
fn a_note_that_was_deleted_before_the_lists_are_there_does_not_show() {
    let mut w = Window::new();
    w.hits = window().hits;
    w.holding = true;
    w.bind(true);
    w.held
        .retain(|command| !matches!(command, Command::ReadNotes(_)));
    change(&mut w, "INBOX/b.note", None);
    change(&mut w, "NOTE/Note", Some("NOTE/Other"));
    w.holding = false;
    search(&mut w, "plan");
    assert_eq!(texts_of(&w), ["NOTE/Other/List.note"]);
}

/// The rules of `here.rs`: it is alive when it was restored, or when the lists give it anew.
#[test]
fn a_note_that_came_back_shows_again() {
    let deleted = || {
        let mut w = window();
        search(&mut w, "plan");
        change(&mut w, "INBOX/b.note", None);
        wait(&mut w);
        assert_eq!(texts_of(&w), ["NOTE/Note/List.note"]);
        w
    };
    let mut w = deleted();
    w.act(|l| l.restored("INBOX/b.note", "INBOX/b.note"));
    assert_eq!(texts_of(&w), BOTH);
    let mut w = deleted();
    w.act(|l| l.restored("INBOX/b.note", "INBOX/b (1).note"));
    assert_eq!(texts_of(&w)[0], "INBOX/b (1).note");
    // A file, too. Only the server knows that it is there.
    let mut w = window();
    w.folder("INBOX", vec![file("INBOX/plan.pdf")]);
    search(&mut w, "plan");
    change(&mut w, "INBOX/plan.pdf", None);
    wait(&mut w);
    w.asked();
    w.act(|l| l.restored("INBOX/plan.pdf", "INBOX/plan.pdf"));
    wait(&mut w);
    assert_eq!(w.asked(), ["names plan", "text plan"]);
    // Written anew on the Supernote.
    let mut w = deleted();
    w.notes[1].changed_ms += 1;
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(texts_of(&w), BOTH);
}

// Renamed here

#[test]
fn what_was_found_follows_a_rename_at_once() {
    let mut w = window();
    w.folder(
        "INBOX",
        vec![file("INBOX/plan.pdf"), file("INBOX/plan b.pdf")],
    );
    search(&mut w, "plan");
    let id = w.library.rows().id(0).unwrap();
    w.act(|l| l.click(&id));
    assert_eq!(w.picked(), Some("plan.pdf"));
    w.asked();
    w.holding = true;
    change(&mut w, "INBOX", Some("INBOX/x"));
    change(&mut w, "INBOX/x/plan b.pdf", None);
    let work = "NOTE/Note/Work/Plan.note";
    assert_eq!(names_of(&w), ["INBOX/x/plan.pdf", work]);
    assert_eq!(texts_of(&w), ["INBOX/x/b.note", "NOTE/Note/List.note"]);
    let rows = w.library.rows_in_view(NOW, &Utc);
    assert_eq!(
        (&*rows[0].folder, &*rows[2].folder),
        ("Inbox / x", "Inbox / x")
    );
    assert_eq!(w.picked(), Some("plan.pdf"));
    // Then the server is asked, and the picked row is still the same file.
    w.folder("INBOX/x", vec![file("INBOX/x/plan.pdf")]);
    w.folders.remove("INBOX");
    wait(&mut w);
    let asked = w.asked();
    assert!(
        asked.ends_with(&["names plan".to_owned(), "text plan".to_owned()]),
        "{asked:?}"
    );
    w.release();
    assert_eq!(names_of(&w), ["INBOX/x/plan.pdf", work]);
    assert_eq!(w.picked(), Some("plan.pdf"));
    // The new path is the one that opens.
    let id = w.library.rows().id(2).unwrap();
    w.act(|l| l.click(&id));
    assert_eq!(w.note(), Some("INBOX/x/b.note"));
}

/// A note that was moved out of the folder is not in it, whatever the store says.
#[test]
fn a_note_that_was_moved_out_of_the_folder_is_not_found_in_it() {
    let mut w = window();
    w.show("INBOX");
    w.act(|l| l.set_scope(Scope::Here));
    w.hits.truncate(1);
    search(&mut w, "plan");
    assert_eq!(texts_of(&w), ["INBOX/b.note"]);
    change(&mut w, "INBOX/b.note", Some("NOTE/Note/b.note"));
    assert_eq!(texts_of(&w), [""; 0]);
}

// The state of the library

/// A refused token ends the call of the names, and no new binding comes that would ask again.
#[test]
fn a_library_that_is_not_ready_ends_the_wait_for_the_names() {
    for state_first in [false, true] {
        let mut w = window();
        w.holding = true;
        search(&mut w, "plan");
        let (asked_names, asked_text) = held(&mut w);
        w.act(|l| l.found_text(asked_text.unwrap(), texts(&[])));
        let mut asked_names = asked_names;
        if state_first {
            w.state(LibraryState::Refused);
        }
        w.act(|l| l.found_names(asked_names.take().unwrap(), Err(LibraryError::Changed)));
        if !state_first {
            assert!(is_busy(&w));
            w.state(LibraryState::Refused);
        }
        assert!(!is_busy(&w));
        assert_eq!(error(&w).as_deref(), LibraryState::Refused.text());
        // It is asked again when the library is there.
        w.holding = false;
        w.asked();
        w.bind(false);
        wait(&mut w);
        assert!(w.asked().contains(&"names plan".to_owned()));
        assert_eq!((error(&w), is_busy(&w)), (None, false));
    }
}

/// The state was known before the search began.
#[test]
fn a_search_without_the_library_has_an_end() {
    let mut w = window();
    w.state(LibraryState::Refused);
    w.holding = true;
    search(&mut w, "plan");
    let (asked_names, asked_text) = held(&mut w);
    w.act(|l| l.found_text(asked_text.unwrap(), texts(&[])));
    w.act(|l| l.found_names(asked_names.unwrap(), Err(LibraryError::Changed)));
    assert!(!is_busy(&w));
    assert_eq!(error(&w).as_deref(), LibraryState::Refused.text());
}

fn fail(w: &mut Window) {
    w.holding = true;
    search(w, "plan");
    let (asked_names, asked_text) = held(w);
    let silent = LibraryError::NotReady(LibraryState::Unreachable);
    w.act(|l| l.found_names(asked_names.unwrap(), Err(silent)));
    w.act(|l| l.found_text(asked_text.unwrap(), texts(&[])));
    assert!(error(w).is_some() && !is_busy(w));
    w.holding = false;
    w.asked();
}

#[test]
fn what_failed_runs_again_by_itself() {
    // When the library is ready again.
    let mut w = window();
    w.state(LibraryState::Unreachable);
    fail(&mut w);
    w.state(LibraryState::Ready);
    wait(&mut w);
    assert!(w.asked().contains(&"names plan".to_owned()));
    assert_eq!(error(&w), None);
    // When the window comes to the front.
    let mut w = window();
    fail(&mut w);
    w.act(|l| l.window_focused());
    wait(&mut w);
    assert_eq!(w.asked(), ["names plan", "text plan"]);
    assert_eq!(error(&w), None);
    // What did not fail does not run again.
    w.act(|l| l.window_focused());
    wait(&mut w);
    assert_eq!(w.asked(), [""; 0]);
}

/// The error of before goes when the new run begins.
#[test]
fn a_new_run_begins_without_the_error_of_before() {
    let mut w = window();
    fail(&mut w);
    w.holding = true;
    search(&mut w, "plans");
    assert_eq!((error(&w), is_busy(&w)), (None, true));
}

#[test]
fn an_error_is_one_short_line() {
    let mut w = window();
    w.holding = true;
    search(&mut w, "plan");
    let (asked_names, _) = held(&mut w);
    let long = format!("It\nfailed {}", "x".repeat(2_000));
    let why = LibraryError::Rest(notedown_app_core::rest::RestError::Failed(long));
    w.act(|l| l.found_names(asked_names.unwrap(), Err(why)));
    let said = error(&w).unwrap();
    assert!(
        !said.contains('\n') && said.chars().count() <= 403,
        "{said}"
    );
}

#[test]
fn a_failed_text_search_leaves_no_old_hits() {
    let mut w = window();
    search(&mut w, "plan");
    w.holding = true;
    search(&mut w, "plans");
    assert_eq!(texts_of(&w), BOTH);
    let (asked_names, asked_text) = held(&mut w);
    w.act(|l| l.found_text(asked_text.unwrap(), Err("x".to_owned())));
    assert_eq!(texts_of(&w), [""; 0]);
    let silent = LibraryError::NotReady(LibraryState::Unreachable);
    assert!(!names_of(&w).is_empty());
    w.act(|l| l.found_names(asked_names.unwrap(), Err(silent)));
    assert_eq!(names_of(&w), [""; 0]);
}

// Another question

#[test]
fn one_character_has_no_old_hits_of_the_text() {
    let short = "Type 2 characters or more to search the text.".to_owned();
    let mut w = window();
    search(&mut w, "plan");
    type_text(&mut w, "p");
    assert_eq!(texts_of(&w), [""; 0]);
    assert!(shown(&w).contains(&short));
    wait(&mut w);
    assert_eq!(texts_of(&w), [""; 0]);
    // Two signs that are no word find nothing, too.
    search(&mut w, "plan");
    search(&mut w, "--");
    assert_eq!(texts_of(&w), [""; 0]);
    assert!(!shown(&w).contains(&short));
}

#[test]
fn a_list_does_not_say_that_the_server_has_more() {
    let more = "More than 200 names. Type more to narrow the list.".to_owned();
    let mut w = window();
    w.act(|l| l.show(At::All));
    w.more_names = true;
    search(&mut w, "plan");
    assert!(shown(&w).contains(&more));
    w.act(|l| l.set_scope(Scope::Here));
    assert!(!shown(&w).contains(&more));
}

/// A renamed note has the same key, but its name can match now.
#[test]
fn a_new_name_in_the_list_runs_the_search_again() {
    let mut w = window();
    w.act(|l| l.show(At::All));
    w.act(|l| l.set_scope(Scope::Here));
    search(&mut w, "garden");
    assert_eq!(names_of(&w), [""; 0]);
    w.notes[2] = note("List", "NOTE/Note/Garden.note", NOW - 3 * MINUTE);
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(names_of(&w), ["NOTE/Note/Garden.note"]);
    assert!(is_busy(&w));
}

#[test]
fn a_place_from_outside_ends_the_search() {
    let mut w = window();
    search(&mut w, "plan");
    let path = "INBOX/b.note".to_owned();
    w.act(|l| l.open_at(Some(LibraryAt::Note { path })));
    assert_eq!(
        (w.library.search().is_on, w.note()),
        (false, Some("INBOX/b.note"))
    );
    // Without a place the window only comes to the front.
    search(&mut w, "plan");
    w.act(|l| l.open_at(None));
    assert!(w.library.search().is_on);
}

// The open note

#[test]
fn a_hit_in_the_open_note_goes_to_its_place() {
    for keys in [false, true] {
        let mut w = window();
        w.act(|l| l.open_note("INBOX/b.note", None));
        search(&mut w, "plan");
        w.act(|l| l.key(Move::Down, NOW));
        w.act(|l| l.key(Move::Down, NOW));
        assert_eq!(w.library.place().note().unwrap().block, None);
        if keys {
            w.act(|l| l.enter());
        } else {
            w.act(|l| l.tick(NOW + OPEN_AFTER_MS));
        }
        let open = w.library.place().note().unwrap().clone();
        assert_eq!(open.block.unwrap().block, "B7");
        // It is there, so it does not go there again.
        w.act(|l| l.enter());
        assert_eq!(w.library.place().note().unwrap().opening, open.opening);
    }
}

/// An arrow key opens its note after a rest, but not when other rows are there by then.
#[test]
fn other_rows_end_the_rest_after_an_arrow() {
    // A search begins.
    let mut w = window();
    w.act(|l| l.show(At::All));
    w.click("Plan.note");
    w.act(|l| l.key(Move::Down, NOW));
    assert_eq!(w.library.next_change_ms(), Some(NOW + OPEN_AFTER_MS));
    type_text(&mut w, "plan");
    w.act(|l| l.tick(NOW));
    // No frame is asked for it any more.
    assert_eq!(w.library.next_change_ms(), Some(NOW + WAIT_MS));
    w.act(|l| l.tick(NOW + OPEN_AFTER_MS));
    assert_eq!(w.note(), Some("NOTE/Note/Work/Plan.note"));
    // Its results come.
    let mut w = window();
    w.act(|l| l.open_note("NOTE/Note/Work/Plan.note", None));
    search(&mut w, "plan");
    w.holding = true;
    search(&mut w, "pla");
    let (asked_names, _) = held(&mut w);
    let rested = Some(NOW + OPEN_AFTER_MS);
    w.act(|l| l.key(Move::End, NOW));
    assert_eq!(w.library.next_change_ms(), rested);
    w.act(|l| l.found_names(asked_names.unwrap(), names(&["INBOX/pla.note"])));
    assert_ne!(w.library.next_change_ms(), rested);
    w.act(|l| l.tick(NOW + OPEN_AFTER_MS));
    assert_eq!(w.note(), Some("NOTE/Note/Work/Plan.note"));
}

/// The path of a note that was found by its name is the one of the server. In a list it is the one of
/// the list.
#[test]
fn a_name_knows_where_its_path_is_from() {
    let mut w = window();
    w.act(|l| l.show(At::All));
    search(&mut w, "plan");
    assert_eq!(w.library.rows().kind(0), Some(RowKind::Note));
    assert!(w.library.rows().is_from_server(0));
    assert!(!w.library.rows().is_from_server(1));
    w.act(|l| l.set_scope(Scope::Here));
    assert!(!w.library.rows().is_from_server(0));
}
