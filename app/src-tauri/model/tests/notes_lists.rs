//! New and All notes.

mod common;

use common::{note, notes_read, places};
use notedown_app_core::notes::{
    NOTES_NOT_READ, NoteSummary, ReadLists, SEEN_NOT_READ, SOME_NOT_READ,
};
use notedown_app_model::command::{Command, NotesAsk, SeenAllAsk};
use notedown_app_model::notes_lists::{List, NotesLists, NotesRead};

fn ask(command: Option<Command>) -> NotesAsk {
    match command {
        Some(Command::ReadNotes(ask)) => ask,
        other => panic!("{other:?} reads nothing"),
    }
}

fn ask_all(command: Option<Command>) -> SeenAllAsk {
    match command {
        Some(Command::SeenAll(ask)) => ask,
        other => panic!("{other:?}"),
    }
}

fn abc() -> [NoteSummary; 3] {
    ["a", "b", "c"].map(|t| note(t, &format!("NOTE/Note/{t}.note"), 0))
}

fn key(title: &str) -> String {
    format!("key of {title}")
}

/// The titles in a list, with a "*" for each new one.
fn titles(lists: &NotesLists, list: List) -> String {
    let Some(read) = lists.notes() else {
        return "none".to_owned();
    };
    let rows = lists.rows(list).into_iter();
    let titles = rows.map(|i| {
        let note = &read.notes()[i as usize];
        let new = if lists.is_new(note) { "*" } else { "" };
        format!("{}{new}", note.summary().title)
    });
    titles.collect::<Vec<_>>().join(" ")
}

/// Asks and answers at once.
fn read(lists: &mut NotesLists, answer: NotesRead) {
    let ask = ask(lists.read());
    assert_eq!(lists.answered(ask, Ok(answer)), (true, None));
}

/// a, b and c are new, and New is shown.
fn in_new() -> NotesLists {
    let mut lists = NotesLists::default();
    lists.enter(true);
    let [a, b, c] = &abc();
    read(&mut lists, notes_read(&abc(), &[a, b, c]));
    lists
}

#[test]
fn both_lists_come_from_one_read() {
    let [a, _, _] = &abc();
    let mut lists = NotesLists::default();
    assert_eq!(
        (lists.count(List::New), lists.count(List::All)),
        (None, None)
    );
    read(&mut lists, notes_read(&abc(), &[a]));
    assert_eq!(titles(&lists, List::New), "a*");
    assert_eq!(titles(&lists, List::All), "a* b c");
    assert_eq!(
        (lists.count(List::New), lists.count(List::All)),
        (Some(1), Some(3))
    );
}

#[test]
fn a_failed_read_says_so() {
    let mut lists = NotesLists::default();
    let first = ask(lists.read());
    assert!(lists.is_reading());
    assert!(lists.answered(first, Err(NOTES_NOT_READ.to_owned())).0);
    for list in [List::New, List::All] {
        assert_eq!(lists.error(list), Some(NOTES_NOT_READ));
        assert_eq!(lists.count(list), None);
    }
    // Try Again: no error meanwhile.
    let again = ask(lists.try_again());
    assert_eq!(lists.error(List::New), None);
    lists.answered(again, Ok(notes_read(&[], &[])));
    assert_eq!(lists.count(List::All), Some(0));

    // An error without words, and one that is longer than a line.
    let empty = ask(lists.read());
    lists.answered(empty, Err(" \n".to_owned()));
    assert_eq!(lists.error(List::All), Some(NOTES_NOT_READ));
}

#[test]
fn a_later_failure_keeps_the_notes_and_is_told() {
    let mut lists = in_new();
    let failing = ask(lists.read());
    lists.answered(failing, Err(NOTES_NOT_READ.to_owned()));
    assert_eq!(titles(&lists, List::New), "a* b* c*");
    assert_eq!(lists.error(List::New), Some(NOTES_NOT_READ));
    read(&mut lists, notes_read(&abc(), &[]));
    assert_eq!(lists.error(List::New), None);
}

/// Without the markers nobody knows what is new, but All notes is fine.
#[test]
fn markers_that_cannot_be_read_are_a_matter_of_new() {
    let without = |not_read: Option<&str>| {
        let lists = ReadLists {
            all: abc()[..2].to_vec(),
            new: Err(SEEN_NOT_READ.to_owned()),
            not_read: not_read.map(str::to_owned),
        };
        NotesRead::new(lists, &[], &places)
    };
    let mut lists = NotesLists::default();
    read(&mut lists, without(None));
    assert_eq!(lists.error(List::New), Some(SEEN_NOT_READ));
    assert_eq!(lists.error(List::All), None);
    assert_eq!(
        (lists.count(List::New), lists.count(List::All)),
        (None, Some(2))
    );
    // The ones that were new before stay new.
    let mut lists = in_new();
    read(&mut lists, without(None));
    assert_eq!(titles(&lists, List::New), "a* b*");
    assert_eq!(lists.count(List::New), Some(2));
    // A note that is missing is a matter of both.
    let mut lists = NotesLists::default();
    read(&mut lists, without(Some(SOME_NOT_READ)));
    assert_eq!(lists.error(List::New), Some(SEEN_NOT_READ));
    assert_eq!(lists.error(List::All), Some(SOME_NOT_READ));
}

#[test]
fn one_read_at_a_time_and_one_more_after_it() {
    let [a, b, _] = &abc();
    let mut lists = NotesLists::default();
    let first = ask(lists.read());
    // Three events while it runs.
    for _ in 0..3 {
        assert_eq!(lists.read(), None);
    }
    let (changed, next) = lists.answered(first, Ok(notes_read(&abc(), &[a])));
    assert!(changed);
    let second = ask(next);
    assert_eq!(
        lists.answered(second, Ok(notes_read(&abc(), &[b]))),
        (true, None)
    );
    assert_eq!(titles(&lists, List::New), "b*");
}

#[test]
fn a_read_of_another_account_is_dropped() {
    let mut lists = in_new();
    lists.mark_seen(key("a"));
    let old = ask(lists.read());
    lists.forget();
    assert_eq!(titles(&lists, List::All), "none");
    let new = ask(lists.read());
    assert_eq!(
        lists.answered(old, Ok(notes_read(&abc(), &[]))),
        (false, None)
    );
    assert_eq!(lists.count(List::All), None);
    assert!(lists.is_reading());
    lists.answered(new, Ok(notes_read(&abc(), &[])));
    // It kept nothing for the other account either.
    assert_eq!(titles(&lists, List::New), "");
    // But New is still shown, so what is seen now stays in it.
    let [a, _, _] = &abc();
    read(&mut lists, notes_read(&abc(), &[a]));
    lists.mark_seen(key("a"));
    read(&mut lists, notes_read(&abc(), &[]));
    assert_eq!(titles(&lists, List::New), "a");
}

#[test]
fn a_note_you_just_saw_stays_until_you_leave() {
    let [a, b, c] = &abc();
    let mut lists = in_new();
    lists.mark_seen(key("b"));
    read(&mut lists, notes_read(&abc(), &[a, c]));
    assert_eq!(titles(&lists, List::New), "a* b c*");
    // The number counts only the new ones.
    assert_eq!(lists.count(List::New), Some(2));
    // It follows a rename and goes when it is deleted.
    let mut renamed = b.clone();
    renamed.title = "z".to_owned();
    read(
        &mut lists,
        notes_read(&[a.clone(), renamed, c.clone()], &[a, c]),
    );
    assert_eq!(titles(&lists, List::New), "a* z c*");
    read(&mut lists, notes_read(&[a.clone(), c.clone()], &[a, c]));
    assert_eq!(titles(&lists, List::New), "a* c*");

    // Another place is leaving, New again is not.
    read(&mut lists, notes_read(&abc(), &[a, c]));
    lists.enter(true);
    assert_eq!(titles(&lists, List::New), "a* b c*");
    lists.enter(false);
    lists.enter(true);
    assert_eq!(titles(&lists, List::New), "a* c*");
}

#[test]
fn only_what_stands_in_new_is_kept_there() {
    let [a, _, _] = &abc();
    let mut lists = NotesLists::default();
    read(&mut lists, notes_read(&abc(), &[a]));
    // Seen in All notes, before New opened.
    lists.mark_seen(key("a"));
    lists.enter(true);
    // Not new.
    lists.mark_seen(key("b"));
    read(&mut lists, notes_read(&abc(), &[]));
    assert_eq!(titles(&lists, List::New), "");
}

#[test]
fn mark_all_as_seen_empties_the_list_at_once() {
    let [a, _, _] = &abc();
    let mut lists = in_new();
    lists.mark_seen(key("b"));
    let old_read = ask(lists.read());
    let all = ask_all(lists.mark_all());
    assert_eq!(titles(&lists, List::New), "");
    assert_eq!(lists.count(List::New), Some(0));
    assert_eq!(titles(&lists, List::All), "a b c");
    assert_eq!(lists.mark_all(), None, "nothing is left to mark");
    // A read from before the marks still calls them new.
    let every = notes_read(&abc(), &abc().each_ref());
    assert_eq!(lists.answered(old_read, Ok(every.clone())), (true, None));
    assert_eq!(titles(&lists, List::New), "");
    // A note that is open keeps its place nowhere.
    lists.mark_seen(key("a"));
    let after = ask(lists.marked_all(all, true));
    assert_eq!(titles(&lists, List::New), "");
    // The read after it knows. "a" got new text in between.
    lists.answered(after, Ok(notes_read(&abc(), &[a])));
    assert_eq!(titles(&lists, List::New), "a*");
}

#[test]
fn a_read_that_ran_while_all_were_marked_is_not_the_last() {
    let mut lists = in_new();
    let all = ask_all(lists.mark_all());
    let during = ask(lists.read());
    assert_eq!(lists.marked_all(all, true), None);
    let every = notes_read(&abc(), &abc().each_ref());
    let (_, next) = lists.answered(during, Ok(every));
    assert_eq!(titles(&lists, List::New), "");
    lists.answered(ask(next), Ok(notes_read(&abc(), &[])));
    assert_eq!(titles(&lists, List::New), "");
}

#[test]
fn when_the_marks_fail_the_notes_are_back() {
    let mut lists = in_new();
    let all = ask_all(lists.mark_all());
    lists.marked_all(all, false);
    assert_eq!(titles(&lists, List::New), "a* b* c*");
    // One of another account changes nothing.
    let mut lists = in_new();
    let all = ask_all(lists.mark_all());
    lists.forget();
    let [a, _, _] = &abc();
    read(&mut lists, notes_read(&abc(), &[a]));
    assert_eq!(lists.marked_all(all, false), None);
    assert_eq!(titles(&lists, List::New), "a*");
}

#[test]
fn the_button_waits_for_the_list_and_the_menu_does_not() {
    let mut lists = NotesLists::default();
    assert!(!lists.can_mark_all());
    let _ = ask_all(lists.mark_all());
    let mut lists = NotesLists::default();
    read(&mut lists, notes_read(&abc(), &[]));
    assert!(!lists.can_mark_all());
    assert_eq!(lists.mark_all(), None);
    assert!(in_new().can_mark_all());
}

#[test]
fn what_the_lists_know_is_not_read_again() {
    let mut lists = in_new();
    assert_eq!(lists.found(&key("a"), "NOTE/Note/a.note"), None);
    assert!(lists.found(&key("a"), "NOTE/Note/z.note").is_some());
}
