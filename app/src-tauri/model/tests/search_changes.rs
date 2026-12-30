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

// The pipeline catches up

/// Lets the lists be read, but no search is answered.
fn read_lists(w: &mut Window) {
    w.holding = true;
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    let reads = std::mem::take(&mut w.held);
    w.held = Vec::new();
    for command in reads {
        assert!(matches!(command, Command::ReadNotes(_)), "{command:?}");
        let next = w.answer(command);
        w.run(next);
    }
}

fn runs_again(w: &mut Window) {
    assert!(is_busy(w));
    w.asked();
    w.held.clear();
    wait(w);
    let asked = w.asked();
    assert!(
        asked.iter().any(|ask| ask.starts_with("text plan")),
        "{asked:?}"
    );
}

/// The lists do not know the deleted note any more, but what was found is older than that.
#[test]
fn a_deleted_note_stays_away_when_the_lists_know_it() {
    for fails in [false, true] {
        let mut w = window();
        search(&mut w, "plan");
        change(&mut w, "INBOX/b.note", None);
        wait(&mut w);
        w.notes.retain(|note| note.path != "INBOX/b.note");
        w.hits.remove(0);
        read_lists(&mut w);
        assert_eq!(texts_of(&w), ["NOTE/Note/List.note"]);
        runs_again(&mut w);
        assert_eq!(texts_of(&w), ["NOTE/Note/List.note"]);
        if fails {
            let (_, asked_text) = held(&mut w);
            w.act(|l| l.found_text(asked_text.unwrap(), Err("x".to_owned())));
            assert_eq!(texts_of(&w), [""; 0]);
            assert!(error(&w).is_some());
        } else {
            w.release();
            assert_eq!(texts_of(&w), ["NOTE/Note/List.note"]);
        }
    }
}

#[test]
fn a_renamed_note_keeps_its_new_path_when_the_lists_know_it() {
    for scope in Scope::ALL {
        let mut w = window();
        w.act(|l| l.show(At::All));
        w.act(|l| l.set_scope(scope));
        search(&mut w, "plan");
        change(&mut w, "INBOX/b.note", Some("INBOX/new.note"));
        wait(&mut w);
        assert_eq!(texts_of(&w)[0], "INBOX/new.note");
        w.notes[1].path = "INBOX/new.note".to_owned();
        w.hits[0].path = "INBOX/new.note".to_owned();
        read_lists(&mut w);
        assert_eq!(texts_of(&w)[0], "INBOX/new.note");
        runs_again(&mut w);
        assert_eq!(texts_of(&w)[0], "INBOX/new.note");
        w.release();
        assert_eq!(texts_of(&w)[0], "INBOX/new.note");
    }
}

/// The lists know the first of two renames.
#[test]
fn a_note_that_was_renamed_twice_keeps_its_last_path() {
    let mut w = window();
    search(&mut w, "plan");
    change(&mut w, "INBOX/b.note", Some("INBOX/m.note"));
    change(&mut w, "INBOX/m.note", Some("INBOX/z.note"));
    wait(&mut w);
    w.notes[1].path = "INBOX/m.note".to_owned();
    read_lists(&mut w);
    assert_eq!(texts_of(&w)[0], "INBOX/z.note");
    runs_again(&mut w);
    // The next change here still finds it.
    change(&mut w, "INBOX/z.note", None);
    assert_eq!(texts_of(&w), ["NOTE/Note/List.note"]);
}

#[test]
fn a_note_that_came_back_shows_when_the_lists_know_it() {
    // It was written anew, which the lists say.
    let mut w = window();
    search(&mut w, "plan");
    change(&mut w, "INBOX/b.note", None);
    wait(&mut w);
    w.notes[1].changed_ms += 1;
    w.notes[1].path = "INBOX/b2.note".to_owned();
    read_lists(&mut w);
    assert_eq!(texts_of(&w)[0], "INBOX/b2.note");
    runs_again(&mut w);
    // The same at its old path. Its text is another one now.
    let mut w = window();
    search(&mut w, "plan");
    change(&mut w, "INBOX/b.note", None);
    wait(&mut w);
    w.notes[1].changed_ms += 1;
    read_lists(&mut w);
    assert_eq!(texts_of(&w), BOTH);
    runs_again(&mut w);
    // It was restored here, after the lists knew that it was gone.
    let mut w = window();
    search(&mut w, "plan");
    change(&mut w, "INBOX/b.note", None);
    wait(&mut w);
    let (notes, hits) = (w.notes.clone(), w.hits.clone());
    w.notes.remove(1);
    w.hits.remove(0);
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    wait(&mut w);
    assert_eq!(texts_of(&w), ["NOTE/Note/List.note"]);
    (w.notes, w.hits) = (notes, hits);
    w.act(|l| l.restored("INBOX/b.note", "INBOX/b.note"));
    wait(&mut w);
    assert_eq!(texts_of(&w), BOTH);
}

/// The reader looks at the server, so it knows more than the lists.
#[test]
fn a_hit_follows_what_the_reader_found() {
    // The deleted note is there.
    let open = |w: &mut Window, path: &str| {
        w.act(|l| l.open_note(path, None));
        w.library.place().note().unwrap().opening
    };
    let mut w = window();
    search(&mut w, "plan");
    change(&mut w, "INBOX/b.note", None);
    wait(&mut w);
    w.holding = true;
    let opening = open(&mut w, "INBOX/b.note");
    w.act(|l| l.note_text_shown(opening, "key of b", 1, NOW));
    assert_eq!(texts_of(&w), BOTH);
    // The renamed one is not.
    let mut w = window();
    search(&mut w, "plan");
    change(&mut w, "INBOX/b.note", Some("INBOX/new.note"));
    wait(&mut w);
    w.holding = true;
    let opening = open(&mut w, "INBOX/new.note");
    w.act(|l| l.note_is_gone(opening));
    assert_eq!(texts_of(&w), BOTH);
}

/// The reader can be faster than the first read of the lists.
#[test]
fn a_note_that_the_reader_found_before_the_lists_are_there_has_its_path() {
    let mut w = Window::new();
    w.hits = window().hits;
    w.holding = true;
    w.bind(true);
    w.held
        .retain(|command| !matches!(command, Command::ReadNotes(_)));
    w.holding = false;
    w.folder("INBOX", vec![file("INBOX/new.note")]);
    w.show("INBOX");
    w.click("new.note");
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of b", 1, NOW));
    search(&mut w, "plan");
    assert_eq!(texts_of(&w)[0], "INBOX/new.note");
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

/// The names on the worker are of before the rename.
#[test]
fn a_renamed_note_is_found_in_its_list_at_once() {
    let mut w = window();
    w.act(|l| l.show(At::All));
    w.act(|l| l.set_scope(Scope::Here));
    w.holding = true;
    change(&mut w, "INBOX/b.note", Some("INBOX/quer.note"));
    type_text(&mut w, "quer");
    assert_eq!(names_of(&w), ["INBOX/quer.note"]);
}

/// The hits of the narrow scope are there with the click, before any answer.
#[test]
fn the_narrow_scope_leaves_other_hits_out_at_once() {
    let mut w = window();
    w.show("INBOX");
    search(&mut w, "plan");
    assert_eq!(texts_of(&w), BOTH);
    w.holding = true;
    w.act(|l| l.set_scope(Scope::Here));
    assert_eq!(texts_of(&w), ["INBOX/b.note"]);
}

#[test]
fn failed_names_do_not_say_that_the_server_has_more() {
    let mut w = window();
    w.more_names = true;
    search(&mut w, "plan");
    w.holding = true;
    search(&mut w, "plans");
    let (asked_names, _) = held(&mut w);
    let silent = LibraryError::NotReady(LibraryState::Unreachable);
    w.act(|l| l.found_names(asked_names.unwrap(), Err(silent)));
    assert!(error(&w).is_some());
    assert!(!shown(&w).iter().any(|row| row.starts_with("More than")));
}

/// Two files change their names within one run: the new run has another file under the old name.
#[test]
fn the_picked_file_stays_picked_after_two_renames() {
    let (a, b, c) = ("INBOX/plan a.pdf", "INBOX/plan b.pdf", "INBOX/plan c.pdf");
    let mut w = window();
    w.folder("INBOX", vec![file(a), file(b)]);
    search(&mut w, "plan");
    let id = w.library.rows().id(0).unwrap();
    w.act(|l| l.click(&id));
    change(&mut w, a, Some(c));
    change(&mut w, b, Some(a));
    assert_eq!(w.picked(), Some("plan c.pdf"));
    w.folder("INBOX", vec![file(a), file(c)]);
    wait(&mut w);
    assert_eq!(names_of(&w)[..2], [a, c]);
    assert_eq!(w.picked(), Some("plan c.pdf"));
    // It is gone, and the other one is not it.
    change(&mut w, c, Some("INBOX/x.pdf"));
    w.folder("INBOX", vec![file(a), file("INBOX/x.pdf")]);
    wait(&mut w);
    assert_eq!(w.picked(), None);
}

/// As above, with nothing picked: what holds the list in its place is the first row in view.
#[test]
fn the_list_does_not_jump_to_the_file_that_took_an_old_name() {
    let path = |n: usize| format!("INBOX/plan {n}.pdf");
    let (seen, other) = (path(140), path(105));
    let renamed = "INBOX/plan 140 b.pdf".to_owned();
    let mut paths: Vec<_> = (100..160).map(path).collect();
    let mut w = window();
    w.folder("INBOX", paths.iter().map(|path| file(path)).collect());
    search(&mut w, "plan");
    let top = w.library.rows().offset(40);
    w.scroll(top);
    assert_eq!(w.library.rows().path(40), Some(&*seen));
    change(&mut w, &seen, Some(&renamed));
    change(&mut w, &other, Some(&seen));
    paths[40].clone_from(&renamed);
    paths[5].clone_from(&seen);
    w.folder("INBOX", paths.iter().map(|path| file(path)).collect());
    wait(&mut w);
    assert_eq!(w.picked(), None);
    assert_eq!(w.library.rows().path(5), Some(&*seen));
    assert_eq!(w.library.rows().path(40), Some(&*renamed));
    let to = w.library.take_jump().unwrap_or(top);
    assert_eq!(to, w.library.rows().offset(40));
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
