//! Escape, the second until a note counts as seen, and the first lines of the cards.

use notedown_app_model::command::{Command, LinesAsk};
use notedown_app_model::escape::{Ends, On, escape};
use notedown_app_model::first_lines::{ASKED_AT_ONCE, FirstLines};
use notedown_app_model::seen::SeenTimer;

#[test]
fn escape_ends_one_thing_at_a_time() {
    let mut on = On {
        dragging: true,
        naming: true,
        menu: true,
        large_view: true,
        typed: true,
        in_note: true,
        note: true,
        searching: true,
    };
    let mut ended = Vec::new();
    while let Some(ends) = escape(&on) {
        ended.push(ends);
        match ends {
            Ends::Drag => on.dragging = false,
            Ends::NameField => on.naming = false,
            Ends::Menu => on.menu = false,
            Ends::LargeView => on.large_view = false,
            Ends::SearchText => on.typed = false,
            Ends::NoteFocus => on.in_note = false,
            Ends::Note => on.note = false,
            Ends::Search => on.searching = false,
        }
    }
    assert_eq!(
        ended,
        [
            Ends::Drag,
            Ends::NameField,
            Ends::Menu,
            Ends::LargeView,
            Ends::SearchText,
            Ends::NoteFocus,
            Ends::Note,
            Ends::Search,
        ]
    );
    assert_eq!(escape(&On::default()), None);
}

#[test]
fn a_note_is_seen_after_a_second_with_its_text() {
    let mut timer = SeenTimer::default();
    timer.visible(true, 0);
    assert_eq!(timer.due_ms(), None);
    timer.text_shown("a", 1, 10_000);
    assert_eq!(timer.due_ms(), Some(11_000));
    assert_eq!(timer.tick(10_999), None);
    assert_eq!(timer.tick(11_000).as_deref(), Some("a"));
    // Once.
    assert_eq!(timer.due_ms(), None);
    assert_eq!(timer.tick(20_000), None);
    // New text waits a second again.
    timer.text_shown("a", 2, 30_000);
    assert_eq!(timer.tick(30_500), None);
    timer.text_shown("a", 3, 30_600);
    assert_eq!(timer.tick(31_100), None);
    assert_eq!(timer.tick(31_600).as_deref(), Some("a"));
}

#[test]
fn the_second_runs_only_while_the_window_is_visible() {
    let mut timer = SeenTimer::default();
    timer.text_shown("a", 1, 0);
    assert_eq!(timer.due_ms(), None);
    timer.visible(true, 10_000);
    timer.visible(true, 10_300);
    timer.visible(false, 10_600);
    assert_eq!(timer.due_ms(), None);
    assert_eq!(timer.tick(60_000), None);
    timer.visible(true, 60_000);
    assert_eq!(timer.due_ms(), Some(60_400));
    assert_eq!(timer.tick(60_400).as_deref(), Some("a"));
}

#[test]
fn a_closed_note_is_not_seen() {
    let mut timer = SeenTimer::default();
    timer.visible(true, 0);
    timer.text_shown("a", 1, 0);
    timer.stop();
    assert_eq!(timer.tick(5_000), None);
}

#[test]
fn a_clock_that_is_set_back_does_not_stop_the_second() {
    let mut timer = SeenTimer::default();
    timer.visible(true, 9_000_000);
    timer.text_shown("a", 1, 9_000_000);
    assert_eq!(timer.tick(1_000), None);
    assert_eq!(timer.due_ms(), Some(2_000));
    assert_eq!(timer.tick(2_000).as_deref(), Some("a"));
}

fn asks(commands: Vec<Command>) -> Vec<LinesAsk> {
    let ask = |command| match command {
        Command::FirstLines(ask) => ask,
        other => panic!("{other:?}"),
    };
    commands.into_iter().map(ask).collect()
}

fn text(lines: &FirstLines, path: &str) -> Option<String> {
    lines.get(path).map(|text| text.as_str().to_owned())
}

#[test]
fn the_first_lines_are_read_for_the_cards_in_view() {
    let mut lines = FirstLines::default();
    let mut first = asks(lines.want([("a", 1), ("b", 1)].into_iter()));
    assert_eq!(
        first.iter().map(LinesAsk::path).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(lines.want([("a", 1), ("b", 1)].into_iter()).is_empty());
    let b = first.pop().unwrap();
    assert!(lines.answered(
        first.pop().unwrap(),
        Some("Two  raised\u{7} beds\nby the fence")
    ));
    // A note without text is not asked again.
    lines.answered(b, None);
    assert_eq!(text(&lines, "a").unwrap(), "Two raised beds\nby the fence");
    assert_eq!(text(&lines, "b"), None);
    assert!(lines.want([("a", 1), ("b", 1)].into_iter()).is_empty());

    // With another time of change it is read again, and the old text stays until then.
    let again = asks(lines.want([("a", 2)].into_iter()));
    assert!(text(&lines, "a").is_some());
    // The store of the note changed while it was read.
    lines.changed(&["a".to_owned()]);
    let newest = asks(lines.want([("a", 2)].into_iter())).pop().unwrap();
    for old in again {
        assert!(!lines.answered(old, Some("old")));
    }
    lines.answered(newest, Some("new"));
    assert_eq!(text(&lines, "a").unwrap(), "new");
    lines.forget();
    assert_eq!(text(&lines, "a"), None);
}

#[test]
fn a_fast_scroll_does_not_ask_for_every_card() {
    let mut lines = FirstLines::default();
    let names: Vec<String> = (0..2_000).map(|i| i.to_string()).collect();
    let mut asked = Vec::new();
    for ten in names.chunks(10) {
        asked.extend(asks(lines.want(ten.iter().map(|n| (n.as_str(), 1)))));
    }
    assert_eq!(asked.len(), ASKED_AT_ONCE);
    // And what was read long ago goes.
    for ask in asked {
        lines.answered(ask, Some("x"));
    }
    for ten in names.chunks(10) {
        for _ in 0..10 {
            for ask in asks(lines.want(ten.iter().map(|n| (n.as_str(), 1)))) {
                lines.answered(ask, Some("x"));
            }
        }
        assert!(ten.iter().all(|n| lines.get(n).is_some()));
    }
    assert!(lines.len() < 500, "{}", lines.len());
}

#[test]
fn handwriting_is_never_in_a_log() {
    let mut lines = FirstLines::default();
    let ask = asks(lines.want([("a", 1)].into_iter())).pop().unwrap();
    lines.answered(ask, Some("a secret"));
    assert!(!format!("{lines:?}").contains("secret"));
}

#[test]
fn another_note_with_the_same_revision_counts_anew() {
    let mut timer = SeenTimer::default();
    timer.visible(true, 0);
    timer.text_shown("a", 1, 0);
    timer.text_shown("b", 1, 600);
    assert_eq!(timer.tick(1_000), None);
    assert_eq!(timer.tick(1_600).as_deref(), Some("b"));
}

#[test]
fn two_cards_with_the_same_path_ask_once() {
    let mut lines = FirstLines::default();
    let cards = || [("a", 1), ("a", 2)].into_iter();
    let first = asks(lines.want(cards())).pop().unwrap();
    assert!(lines.want(cards()).is_empty());
    assert!(lines.answered(first, Some("text")));
    assert!(lines.want(cards()).is_empty());
}
