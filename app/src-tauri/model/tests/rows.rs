//! The rows of a list: which are in view, where they stand and what they say.

mod common;

use std::sync::Arc;

use common::{DAY, MINUTE, NOW, Utc, dir, file, folder_read, note, notes_read, places};
use notedown_app_core::library::{EntryKind, RecycleItem};
use notedown_app_model::rows::{
    BinRead, Form, Heights, Move, RowId, RowKind, RowView, Rows, Source,
};
use notedown_app_model::sort::{Column, ListKind, Sort};
use notedown_app_model::text::Handwriting;

const HEIGHTS: Heights = Heights {
    row: 24.0,
    card: 96.0,
    line: 36.0,
    double: 44.0,
    hit: 56.0,
    problem: 76.0,
};

fn by_name() -> Sort {
    ListKind::Folder.first_sort()
}

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("INBOX/{i}.pdf")).collect()
}

fn folder(paths: &[String], next: Option<&str>) -> Source {
    let entries = paths.iter().map(|path| {
        if path.ends_with('/') {
            dir(path.trim_end_matches('/'))
        } else {
            file(path)
        }
    });
    Source::Folder(Arc::new(folder_read("INBOX", entries.collect(), next, 0)))
}

/// A table of `n` files, in a view of `height`, scrolled to `top`.
fn table(n: usize, top: f32, height: f32) -> Rows {
    let mut rows = Rows::default();
    rows.set_heights(HEIGHTS);
    rows.set(folder(&names(n), None), by_name());
    rows.scrolled(top, height);
    rows
}

fn views(rows: &mut Rows) -> Vec<RowView> {
    rows.views(NOW, &Utc, &|_| None).to_vec()
}

#[test]
fn only_the_rows_in_view_are_built() {
    let mut rows = table(10_000, 24.0 * 1_000.0, 240.0);
    let seen = rows.visible();
    // Eight more on each side.
    assert_eq!(seen.rows, 992..1_018);
    assert_eq!(seen.above, 992.0 * 24.0);
    // The scroll bar has the full length.
    let shown = seen.rows.len() as f32 * 24.0;
    assert_eq!(seen.above + shown + seen.below, 10_000.0 * 24.0);
    assert_eq!(views(&mut rows).len(), 26);
    assert_eq!(views(&mut rows)[0].name, "992.pdf");

    let end = table(10_000, 24.0 * 9_999.0, 240.0).visible();
    assert_eq!((end.rows.end, end.below), (10_000, 0.0));
    let none = Rows::default().visible();
    assert_eq!((none.rows, none.above, none.below), (0..0, 0.0, 0.0));
    // A row that is half in view counts.
    assert_eq!(table(100, 12.0 + 24.0 * 20.0, 24.0).visible().rows, 12..30);
}

/// VoiceOver names the picked row also when it scrolled away.
#[test]
fn a_picked_row_out_of_view_has_its_words() {
    let mut rows = table(200, 0.0, 240.0);
    let away = |rows: &Rows| {
        let away = rows.picked_out_of_view(NOW, &Utc, &|_| None);
        away.map(|(index, row)| (index, row.top, row.name))
    };
    assert_eq!(away(&rows), None);
    rows.pick(Some(3), false);
    // It is one of the rows in view, which have their words already.
    assert_eq!(away(&rows), None);
    rows.scrolled(2_400.0, 240.0);
    assert_eq!(away(&rows), Some((3, 72.0, "3.pdf".to_owned())));
    // Before the first frame nothing is in view.
    let mut new = Rows::default();
    new.set(folder(&names(20), None), by_name());
    new.pick(Some(3), false);
    assert_eq!(away(&new), None);
}

/// Cards and lines have different heights.
fn mixed() -> Rows {
    let paths: Vec<String> = (0..300)
        .map(|i| match i {
            0..100 => format!("INBOX/{i}/"),
            _ if i % 2 == 0 => format!("INBOX/{i}.note"),
            _ => format!("INBOX/{i}.pdf"),
        })
        .collect();
    let mut rows = Rows::default();
    rows.set_heights(HEIGHTS);
    rows.set(folder(&paths, None), by_name());
    rows.scrolled(0.0, 400.0);
    rows
}

#[test]
fn rows_of_different_height() {
    let mut rows = mixed();
    rows.set_form(Form::Cards);
    assert_eq!(rows.height(), 100.0 * 36.0 + 100.0 * 96.0 + 100.0 * 36.0);
    // Row 100 is the first card, then lines and cards take turns.
    rows.scrolled(3_600.0 + 96.0, 100.0);
    let seen = rows.visible();
    assert_eq!(seen.rows, (101 - 8)..(103 + 8));
    assert_eq!(seen.above, 93.0 * 36.0);
    let tall: f32 = rows
        .views(NOW, &Utc, &|_| None)
        .iter()
        .map(|row| row.height)
        .sum();
    assert_eq!(seen.above + tall + seen.below, rows.height());
}

#[test]
fn a_row_comes_into_view_by_the_shortest_way() {
    for (index, top, wanted) in [
        (3, 0.0, None),
        (50, 0.0, Some(50.0 * 24.0 + 24.0 - 240.0)),
        (2, 1_000.0, Some(48.0)),
        // Half in view.
        (0, 12.0, Some(0.0)),
    ] {
        let mut rows = table(200, top, 240.0);
        rows.pick(Some(index), true);
        assert_eq!(rows.take_jump(), wanted, "{index}");
        // Once: then the user scrolls.
        assert_eq!(rows.take_jump(), None);
        rows.scrolled(2_000.0, 240.0);
        assert_eq!(rows.take_jump(), None);
    }
    let mut rows = table(200, 300.0, 240.0);
    rows.pick(None, true);
    assert_eq!(rows.take_jump(), None);
}

/// The first frame tells the height, so a row that is picked before it waits.
#[test]
fn a_picked_row_waits_for_the_window() {
    let mut rows = Rows::default();
    rows.set_heights(HEIGHTS);
    rows.set(folder(&names(200), None), by_name());
    rows.pick(Some(50), true);
    assert_eq!(rows.take_jump(), None);
    rows.scrolled(0.0, 240.0);
    assert_eq!(rows.take_jump(), Some(50.0 * 24.0 + 24.0 - 240.0));
    // The rows in view are the ones at the new place already.
    assert!(rows.visible().rows.contains(&50));
}

#[test]
fn another_list_starts_at_the_top() {
    let mut rows = table(200, 1_000.0, 240.0);
    rows.open();
    assert_eq!(rows.take_jump(), Some(0.0));
    rows.set(folder(&names(100), None), by_name());
    assert_eq!(rows.take_jump(), None);
    assert_eq!(rows.visible().rows.start, 0);
}

fn id_at(rows: &Rows, index: usize) -> RowId {
    rows.id(index).unwrap()
}

#[test]
fn the_place_is_kept_by_row_when_the_form_changes() {
    // The picked row stands where it stood.
    let mut rows = mixed();
    rows.scrolled(24.0 * 150.0, 400.0);
    rows.pick(Some(155), false);
    rows.set_form(Form::Cards);
    let above: f32 = (100..155)
        .map(|i| if i % 2 == 0 { 96.0 } else { 36.0 })
        .sum();
    assert_eq!(rows.take_jump(), Some(3_600.0 + above - 5.0 * 24.0));
    // And back.
    rows.set_form(Form::Table);
    assert_eq!(rows.take_jump(), Some(24.0 * 150.0));

    // Without one in view the first row stays the first.
    rows.pick(Some(3), false);
    rows.set_form(Form::Cards);
    let above: f32 = (100..150)
        .map(|i| if i % 2 == 0 { 96.0 } else { 36.0 })
        .sum();
    assert_eq!(rows.take_jump(), Some(3_600.0 + above));
    assert!(rows.visible().rows.contains(&150));

    // The top stays the top, but the picked row stays in view.
    let mut rows = mixed();
    rows.set_form(Form::Cards);
    assert_eq!(rows.take_jump(), None);
    rows.set_form(Form::Table);
    rows.pick(Some(12), false);
    rows.set_form(Form::Cards);
    let top = rows.take_jump().unwrap();
    assert!(top <= 12.0 * 36.0 && 13.0 * 36.0 <= top + 400.0, "{top}");
}

#[test]
fn new_rows_do_not_move_what_you_read() {
    let mut paths = names(200);
    let mut rows = table(200, 24.0 * 100.0 + 5.0, 240.0);
    let first = id_at(&rows, 100);
    paths.push("INBOX/0 a.pdf".to_owned());
    rows.set(folder(&paths, None), by_name());
    assert_eq!(rows.take_jump(), Some(24.0 * 101.0 + 5.0));
    assert_eq!(id_at(&rows, 101), first);
    // The first row in view goes: the next one takes its place.
    let next = id_at(&rows, 102);
    paths.retain(|path| path != "INBOX/100.pdf");
    rows.set(folder(&paths, None), by_name());
    assert_eq!(id_at(&rows, 101), next);
    let top = rows.take_jump().unwrap();
    assert!(
        (24.0 * 101.0 - 24.0..=24.0 * 101.0 + 5.0).contains(&top),
        "{top}"
    );

    // At the top a new row is seen.
    let mut rows = table(200, 0.0, 240.0);
    rows.set(folder(&paths, None), by_name());
    assert_eq!(rows.take_jump(), None);
    // Another sort starts at the top, unless the picked row was in view.
    let turned = |picked| {
        let mut rows = table(200, 24.0 * 50.0, 240.0);
        rows.pick(Some(picked), false);
        let sort = Sort {
            ascending: false,
            ..by_name()
        };
        rows.set(folder(&names(200), None), sort);
        rows.take_jump()
    };
    assert_eq!(turned(3), Some(0.0));
    assert_eq!(turned(52), Some(24.0 * 145.0));
    // A list that got short has no empty view.
    let mut rows = table(200, 24.0 * 190.0, 240.0);
    rows.set(folder(&names(12), None), by_name());
    assert_eq!(rows.take_jump(), Some(2.0 * 24.0));
}

#[test]
fn the_next_page_is_asked_near_the_end() {
    let near = |n, top| table(n, top, 600.0).near_end();
    assert!(!near(200, 0.0));
    assert!(near(200, 24.0 * 150.0));
    // A page that fills less than the view.
    assert!(near(10, 0.0));
    assert!(near(0, 0.0));
    // 25 rows in view and 8 more are 50 before the end at 83 rows.
    assert!(near(83, 0.0));
    assert!(!near(84, 0.0));
}

#[test]
fn keys_move_the_picked_row() {
    let step = |from: Option<usize>, by| {
        let mut rows = table(100, 0.0, 240.0);
        rows.pick(from, false);
        rows.step(by)
    };
    assert_eq!(step(None, Move::Down), Some(0));
    assert_eq!(step(None, Move::Up), Some(99));
    assert_eq!(step(Some(5), Move::Down), Some(6));
    assert_eq!(step(Some(5), Move::Up), Some(4));
    assert_eq!(step(Some(0), Move::Up), Some(0));
    assert_eq!(step(Some(99), Move::Down), Some(99));
    assert_eq!(step(Some(5), Move::Home), Some(0));
    assert_eq!(step(Some(5), Move::End), Some(99));
    // Ten rows fit, and one of them stays in view.
    assert_eq!(step(Some(5), Move::PageDown), Some(14));
    assert_eq!(step(Some(50), Move::PageUp), Some(41));
    assert_eq!(step(Some(95), Move::PageDown), Some(99));
    assert_eq!(step(Some(3), Move::PageUp), Some(0));
    assert_eq!(Rows::default().step(Move::Down), None);
    // A view lower than a row still moves.
    let mut rows = table(100, 0.0, 10.0);
    rows.pick(Some(5), false);
    assert_eq!(rows.step(Move::PageDown), Some(6));
    assert_eq!(rows.step(Move::PageUp), Some(4));
}

#[test]
fn a_page_by_keys_counts_heights() {
    let mut rows = mixed();
    rows.set_form(Form::Cards);
    rows.scrolled(3_600.0, 400.0);
    rows.pick(Some(100), false);
    // 96 + 36 + 96 + 36 + 96 = 360, and the next has 36.
    assert_eq!(rows.step(Move::PageDown), Some(105));
}

fn one(source: Source, form: Form) -> RowView {
    let mut rows = Rows::default();
    rows.set_heights(HEIGHTS);
    rows.set(source, by_name());
    rows.set_form(form);
    rows.scrolled(0.0, 400.0);
    let lines = |path: &str| Some(Some(Handwriting::of_lines(&format!("text of {path}"))));
    rows.views(NOW, &Utc, &lines)[0].clone()
}

#[test]
fn a_file_as_a_line_and_a_note_as_a_card() {
    let mut entry = file("NOTE/Note/Work/Plan.note");
    entry.size = Some(4_200_000);
    entry.mtime_ms = (NOW - 4 * MINUTE) as i64;
    let read = Arc::new(folder_read("NOTE/Note/Work", vec![entry.clone()], None, 0));
    let row = one(Source::Folder(read.clone()), Form::Table);
    assert_eq!(row.id, RowId::Entry(entry.id));
    assert_eq!((row.name.as_str(), row.kind), ("Plan.note", RowKind::Note));
    assert_eq!(
        (row.size.as_str(), row.when.as_str()),
        ("4.2\u{a0}MB", "14:02")
    );
    assert_eq!(row.place, "Note / Work / Plan.note");
    assert_eq!((row.height, row.text), (24.0, None));

    let card = one(Source::Folder(read), Form::Cards);
    assert_eq!(card.name, "Plan");
    assert_eq!(card.folder, "Work");
    assert_eq!(card.height, 96.0);
    assert_eq!(
        card.text.unwrap().as_str(),
        "text of NOTE/Note/Work/Plan.note"
    );

    for (entry, kind) in [
        (dir("INBOX/a"), RowKind::Folder),
        (file("INBOX/a.pdf"), RowKind::File),
    ] {
        let read = Arc::new(folder_read("INBOX", vec![entry], None, 0));
        let row = one(Source::Folder(read), Form::Cards);
        assert_eq!((row.kind, row.height, row.text), (kind, 36.0, None));
        assert_eq!(row.size.is_empty(), kind == RowKind::Folder);
    }
    // The ending in any case.
    let read = Arc::new(folder_read("INBOX", vec![file("INBOX/A.NOTE")], None, 0));
    assert_eq!(one(Source::Folder(read), Form::Table).kind, RowKind::Note);
}

#[test]
fn a_note_of_the_lists() {
    let mut plan = note("Plan", "NOTE/Note/Work/Plan.note", NOW - DAY);
    plan.pages = 1_204;
    let read = Arc::new(notes_read(&[plan.clone()], &[&plan]));
    let source = |new| Source::Notes {
        read: read.clone(),
        which: vec![(0, new)],
    };
    let row = one(source(true), Form::Table);
    assert_eq!(row.id, RowId::Note("key of Plan".to_owned()));
    assert_eq!(
        (row.name.as_str(), row.folder.as_str()),
        ("Plan", "Note / Work")
    );
    assert_eq!(
        (row.pages.as_str(), row.when.as_str()),
        ("1,204", "Yesterday, 14:06")
    );
    assert_eq!(row.place, "Note / Work / Plan");
    assert!(row.new);
    let card = one(source(false), Form::Cards);
    // As in the small window: short, and without the folder of all notes.
    assert_eq!(
        (card.folder.as_str(), card.when.as_str()),
        ("Work", "Yesterday")
    );
    assert!(!card.new);
}

#[test]
fn an_item_of_the_bin() {
    let item = |kind, files| RecycleItem {
        key: "k".to_owned(),
        path: "NOTE/Note/Work/Plan".to_owned(),
        name: "Plan".to_owned(),
        kind,
        deleted_at: (NOW - 2 * DAY) as i64,
        size: 4_200_000,
        files,
    };
    let row = |kind, files| {
        let read = BinRead::new(vec![item(kind, files)], true, &places);
        one(Source::Bin(Arc::new(read)), Form::Table)
    };
    let file = row(EntryKind::File, None);
    assert_eq!(file.id, RowId::Bin("k".to_owned()));
    assert_eq!(
        (file.folder.as_str(), file.size.as_str()),
        ("Note / Work", "4.2\u{a0}MB")
    );
    assert_eq!(file.when, "2\u{a0}days ago");
    assert_eq!(row(EntryKind::Folder, Some(3)).size, "3\u{a0}files");
    assert_eq!(row(EntryKind::Folder, Some(1)).size, "1\u{a0}file");
    assert_eq!(row(EntryKind::Folder, None).size, "");
}

#[test]
fn names_from_outside_are_one_line_and_short() {
    let long = "x".repeat(10_000);
    for (name, shown) in [
        ("a\n\u{202e}b\u{7}.pdf", "a b.pdf".to_owned()),
        (&long, format!("{}...", "x".repeat(200))),
    ] {
        let mut entry = file("INBOX/a");
        entry.path = format!("INBOX/{name}");
        entry.name = name.to_owned();
        let read = Arc::new(folder_read("INBOX", vec![entry], None, 0));
        let row = one(Source::Folder(read), Form::Table);
        assert_eq!(row.name, shown);
        assert!(row.place.chars().count() <= 203);
        assert_eq!(row.path, format!("INBOX/{name}"));
    }
}

/// A frame in which nothing changed builds no text, and one after a scroll only the new rows.
#[test]
fn rows_are_built_once() {
    use std::cell::Cell;
    let built = Cell::new(0);
    struct Counting<'a>(&'a Cell<u32>);
    impl notedown_app_model::time::LocalTime for Counting<'_> {
        fn clock(&self, ms: u64) -> String {
            self.0.set(self.0.get() + 1);
            Utc.clock(ms)
        }
        fn date(&self, ms: u64) -> String {
            Utc.date(ms)
        }
        fn short_date(&self, ms: u64, year: bool) -> String {
            Utc.short_date(ms, year)
        }
        fn long_date(&self, ms: u64, clock: notedown_app_model::time::Clock) -> String {
            Utc.long_date(ms, clock)
        }
        fn midnight(&self, ms: u64, days: i32) -> u64 {
            Utc.midnight(ms, days)
        }
    }
    let count = |rows: &mut Rows, now| {
        built.set(0);
        let views = rows.views(now, &Counting(&built), &|_| None).to_vec();
        let wanted = rows.visible().rows;
        assert_eq!(views.len(), wanted.len());
        for (view, index) in views.iter().zip(wanted) {
            assert_eq!(view.name, format!("{index}.pdf"));
        }
        built.get()
    };
    let mut rows = table(1_000, 24.0 * 100.0, 240.0);
    assert_eq!(count(&mut rows, NOW), 26);
    assert_eq!(count(&mut rows, NOW), 0);
    rows.scrolled(24.0 * 103.0, 240.0);
    assert_eq!(count(&mut rows, NOW), 3);
    rows.scrolled(24.0 * 101.0, 240.0);
    assert_eq!(count(&mut rows, NOW), 2);
    rows.scrolled(24.0 * 500.0, 240.0);
    assert_eq!(count(&mut rows, NOW), 26);
    // The files are 300 days old at some time.
    let until = rows.next_change_ms();
    assert_eq!(until, None, "a date of 1970 stays");
    rows.words_changed();
    assert_eq!(count(&mut rows, NOW), 26);
}

#[test]
fn it_says_when_its_words_change() {
    let mut entry = file("INBOX/a.pdf");
    entry.mtime_ms = NOW as i64;
    let mut rows = Rows::default();
    rows.set(
        Source::Folder(Arc::new(folder_read("INBOX", vec![entry], None, 0))),
        by_name(),
    );
    rows.scrolled(0.0, 240.0);
    assert_eq!(views(&mut rows)[0].when, "14:06");
    let midnight = 20_801 * DAY;
    assert_eq!(rows.next_change_ms(), Some(midnight));
    assert_eq!(
        rows.views(midnight, &Utc, &|_| None)[0].when,
        "Yesterday, 14:06"
    );
    assert_eq!(rows.next_change_ms(), Some(midnight + DAY));
    // The clock of the Mac was set back.
    assert_eq!(rows.views(NOW, &Utc, &|_| None)[0].when, "14:06");
}

/// The number of the plan: 10,000 rows are sorted in under 50 ms. A debug build on a busy machine
/// only proves that the time does not grow with the square of the rows.
#[test]
fn ten_thousand_rows_are_sorted_fast() {
    let paths: Vec<String> = (0..10_000)
        .map(|i| format!("INBOX/{}.pdf", i * 7_919 % 10_000))
        .collect();
    let source = folder(&paths, None);
    for by in [Column::Size, Column::Name, Column::Changed] {
        let time = |ascending| {
            let mut rows = Rows::default();
            let start = std::time::Instant::now();
            rows.set(source.clone(), Sort { by, ascending });
            assert_eq!(rows.len(), 10_000);
            start.elapsed()
        };
        // Other programs run too, so the best of a few.
        let best = [true, false, true, false]
            .map(time)
            .into_iter()
            .min()
            .unwrap();
        println!("10,000 rows by {by:?} in {best:?}");
        let most = if cfg!(debug_assertions) { 1_000 } else { 50 };
        assert!(best.as_millis() < most, "{best:?}");
    }
}
