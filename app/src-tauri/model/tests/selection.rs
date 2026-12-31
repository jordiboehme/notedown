//! What the user marks in the text of a note, and what a copy gives.

mod common;

use common::window::note_view;
use notedown_app_model::note::NoteRead;
use notedown_app_model::selection::{Selection, Spot, paragraph_at, word_at};

const LIST: &str = "Before\n\n- one\n- two *beds*\n  1. three\n\n|a|b|\n|-|-|\n|c|door|";

fn read(pages: &[&str]) -> NoteRead {
    NoteRead::new(note_view("Plan.note", pages))
}

/// Where these words stand in a page.
fn at(read: &NoteRead, page: usize, words: &str) -> std::ops::Range<usize> {
    let start = read.pages()[page].doc(false).text().find(words).unwrap();
    start..start + words.len()
}

/// A copy from the start of one word to the end of another one.
fn copied(read: &NoteRead, from: (usize, &str), to: (usize, &str)) -> String {
    let mut marked = Selection::new(from.0, at(read, from.0, from.1));
    marked.extend(to.0, at(read, to.0, to.1));
    marked.text(read, false)
}

#[test]
fn a_copy_over_pages_lists_and_tables() {
    let read = read(&[LIST, "", "Last page"]);
    let copied = |from, to| copied(&read, from, to);
    assert_eq!(copied((0, "wo"), (0, "bed")), "wo bed");
    // A list from its first letter has its mark, but one word of it has none.
    assert_eq!(copied((0, "one"), (0, "one")), "one");
    assert_eq!(copied((0, "one"), (0, "two")), "- one\n- two");
    assert_eq!(copied((0, "ne"), (0, "two")), "ne\n- two");
    assert_eq!(copied((0, "three"), (0, "a")), "  1. three\n\na");
    assert_eq!(copied((0, "b\nc"), (0, "door")), "b\nc\tdoor");
    assert_eq!(copied((0, "door"), (2, "Last")), "door\n\nLast");
    // From the bottom to the top.
    assert_eq!(copied((2, "Last"), (0, "door")), "door\n\nLast");
}

#[test]
fn a_copy_has_a_line_end_for_a_br_and_a_space_in_a_cell() {
    let read = read(&["a<br>b\n\n|c<br>d|e|\n|-|-|\n|f<br>g|h|\n\ni<br>j"]);
    let all = Selection::all(&read, false).unwrap();
    assert_eq!(all.text(&read, false), "a\nb\n\nc d\te\nf g\th\n\ni\nj");
    assert_eq!(copied(&read, (0, "d"), (0, "f")), "d\te\nf");
    assert_eq!(copied(&read, (0, "f"), (0, "g")), "f g");
    let all = Selection::all(&read, true).unwrap();
    assert!(all.text(&read, true).starts_with("a<br>b\n\n|c<br>d|e|\n"));
}

#[test]
fn a_mark_grows_by_whole_parts() {
    let read = read(&["one two three four"]);
    let part = |words| at(&read, 0, words);
    let mut marked = Selection::new(0, part("two"));
    assert_eq!(marked.text(&read, false), "two");
    marked.extend(0, part("four"));
    assert_eq!(marked.text(&read, false), "two three four");
    marked.extend(0, part("one"));
    assert_eq!(marked.text(&read, false), "one two");
    let start = Spot { page: 0, at: 0 };
    assert_eq!(marked.range(), start..Spot { page: 0, at: 7 });
    assert!(!marked.is_empty() && Selection::new(3, 5..5).is_empty());
}

#[test]
fn what_of_a_part_is_marked() {
    let mut marked = Selection::new(1, 5..5);
    marked.extend(3, 2..2);
    assert_eq!(marked.part(0, &(0..9)), None);
    assert_eq!(marked.part(1, &(0..5)), None);
    assert_eq!(marked.part(1, &(3..9)), Some(5..9));
    // An empty line between two marked ones is marked too.
    assert_eq!(marked.part(1, &(7..7)), Some(7..7));
    assert_eq!(marked.part(2, &(0..9)), Some(0..9));
    assert_eq!(marked.part(3, &(0..9)), Some(0..2));
    assert_eq!(marked.part(3, &(2..9)), None);
    assert_eq!(marked.part(4, &(0..9)), None);
}

#[test]
fn everything_is_marked() {
    let read = read(&["", "# One", "", "Two"]);
    assert_eq!(
        Selection::all(&read, false).unwrap().text(&read, false),
        "One\n\nTwo"
    );
    assert_eq!(
        Selection::all(&read, true).unwrap().text(&read, true),
        "# One\n\nTwo"
    );
    let list = self::read(&["- a"]);
    assert_eq!(
        Selection::all(&list, false).unwrap().text(&list, false),
        "- a"
    );
    assert!(Selection::all(&self::read(&["", " "]), false).is_none());
    // Another text came, and what is marked is longer than it.
    let marked = Selection::all(&read, false).unwrap();
    assert_eq!(marked.text(&self::read(&["", "\u{fc}"]), false), "\u{fc}");
    assert_eq!(
        Selection::new(1, 1..9).text(&self::read(&["", "\u{fc}"]), false),
        "\u{fc}"
    );
}

#[test]
fn a_word_and_a_paragraph() {
    let read = read(&["one Gemu\u{308}se-Beet 3.5 don't\n\nlast"]);
    let doc = read.pages()[0].doc(false);
    let piece = &doc.pieces()[0];
    let word = |start: &str| &doc.text()[word_at(doc, piece, doc.text().find(start).unwrap())];
    assert_eq!(word("one"), "one");
    assert_eq!(word("se-"), "Gemu\u{308}se");
    assert_eq!(word("5 "), "3.5");
    assert_eq!(word("'t"), "don't");
    assert_eq!(word(" Gem"), " ");
    // Behind the last letter is the last word.
    assert_eq!(&doc.text()[word_at(doc, piece, piece.text.end)], "don't");
    let last = &doc.pieces()[1];
    assert_eq!(&doc.text()[word_at(doc, last, last.text.start)], "last");

    let long = "word ".repeat(2_000);
    let read = self::read(&[&format!("a\n\n{long}\n\nb")]);
    let doc = read.pages()[0].doc(false);
    assert!(doc.pieces().len() > 4);
    for piece in 1..doc.pieces().len() - 1 {
        assert_eq!(&doc.text()[paragraph_at(doc, piece)], long.trim_end());
    }
    assert_eq!(&doc.text()[paragraph_at(doc, 0)], "a");
}
