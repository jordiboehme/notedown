//! A note that is renamed, moved or deleted here, while the lists still come from older files. The
//! pipeline writes those later, with a paused OCR after hours.

mod common;

use common::window::{ACCOUNT, SILENT, Window, folder};
use common::{NOW, Utc, dir, file, note, notes_read, places};
use notedown_app_core::notes::{
    NOTES_NOT_READ, NoteSummary, NotesChanged, ReadLists, SOME_NOT_READ,
};
use notedown_app_core::notify::LibraryAt;
use notedown_app_model::actions::Action;
use notedown_app_model::command::Command;
use notedown_app_model::library::{Library, Memory, NameAt};
use notedown_app_model::notes_lists::NotesRead;
use notedown_app_model::place::{At, Change};
use notedown_app_model::rows::{RowId, RowKind};
use notedown_app_model::sort::Column;

fn path_of(name: &str) -> String {
    format!("INBOX/{name}.note")
}

fn change(from: &str, to: Option<&str>) -> Change {
    Change {
        from: from.to_owned(),
        to: to.map(str::to_owned),
    }
}

/// The path of the row of b in the shown list.
fn row_of_b(w: &Window) -> Option<&str> {
    let rows = w.library.rows();
    rows.path(rows.index_of(&RowId::Note("key of b".to_owned()))?)
}

/// The lists are read, and give b at `path` or not at all.
fn lists(w: &mut Window, path: Option<&str>) {
    let at = w.notes.iter().position(|note| note.key == "key of b");
    match (at, path) {
        (Some(at), Some(path)) => w.notes[at].path = path.to_owned(),
        (None, Some(path)) => {
            w.notes.push(note("b", path, NOW));
        }
        (Some(at), None) => {
            w.notes.remove(at);
        }
        (None, None) => {}
    }
    w.act(|l| l.notes_changed(&NotesChanged::default()));
}

enum Step {
    /// Renamed or moved here.
    Here(&'static str),
    DeletedHere,
    /// What the next read of the lists gives.
    Lists(&'static str),
    NotInLists,
}

use Step::{DeletedHere, Here, Lists, NotInLists};

/// Each step with the name that the row has after it.
type Sequence = (&'static str, &'static [(Step, Option<&'static str>)]);

const SEQUENCES: &[Sequence] = &[
    (
        "renamed here",
        &[
            (Here("n"), Some("n")),
            (Lists("b"), Some("n")),
            (Lists("b"), Some("n")),
            (Lists("n"), Some("n")),
            (Lists("s"), Some("s")),
            (Lists("b"), Some("b")),
        ],
    ),
    (
        "renamed on the Supernote",
        &[
            (Lists("b"), Some("b")),
            (Lists("s"), Some("s")),
            (Lists("b"), Some("b")),
        ],
    ),
    (
        "twice here",
        &[
            (Here("m"), Some("m")),
            (Here("z"), Some("z")),
            (Lists("b"), Some("z")),
            (Lists("m"), Some("z")),
            (Lists("z"), Some("z")),
            (Lists("m"), Some("m")),
        ],
    ),
    (
        "twice here, and back to the first name there",
        &[
            (Here("m"), Some("m")),
            (Here("z"), Some("z")),
            (Lists("m"), Some("z")),
            (Lists("b"), Some("b")),
        ],
    ),
    (
        "here three times, and back there to one that the lists had",
        &[
            (Here("m"), Some("m")),
            (Here("n"), Some("n")),
            (Here("z"), Some("z")),
            (Lists("n"), Some("z")),
            (Lists("m"), Some("m")),
        ],
    ),
    (
        "here and then there",
        &[
            (Here("n"), Some("n")),
            (Lists("t"), Some("t")),
            (Lists("n"), Some("n")),
        ],
    ),
    (
        "here and back, then there",
        &[
            (Here("m"), Some("m")),
            (Here("b"), Some("b")),
            (Lists("b"), Some("b")),
            (Lists("m"), Some("m")),
            (Lists("q"), Some("q")),
        ],
    ),
    (
        "here back to a name in the middle",
        &[
            (Here("m"), Some("m")),
            (Here("z"), Some("z")),
            (Here("m"), Some("m")),
            (Lists("z"), Some("m")),
            (Lists("m"), Some("m")),
            (Lists("z"), Some("z")),
        ],
    ),
    (
        "here back to a name in the middle, and the lists miss the one between",
        &[
            (Here("m"), Some("m")),
            (Here("z"), Some("z")),
            (Here("m"), Some("m")),
            (Lists("m"), Some("m")),
            (Lists("z"), Some("z")),
        ],
    ),
    (
        "moved here and deleted here",
        &[
            (Here("a/b"), Some("a/b")),
            (DeletedHere, None),
            (Lists("b"), None),
            (Lists("a/b"), None),
            (NotInLists, None),
            // Another life, for example from the bin of the Supernote.
            (Lists("b"), Some("b")),
        ],
    ),
    (
        "deleted here, and put elsewhere there",
        &[
            (DeletedHere, None),
            (Lists("b"), None),
            (Lists("t"), Some("t")),
        ],
    ),
    (
        "moved here and deleted there",
        &[
            (Here("a/b"), Some("a/b")),
            (NotInLists, None),
            (Lists("b"), Some("b")),
        ],
    ),
];

fn play(name: &str, steps: &[(Step, Option<&'static str>)], at: &At, open: bool) {
    let mut w = Window::ready();
    w.act(|l| l.show(at.clone()));
    if open {
        w.click("b.note");
    }
    let mut now = "b";
    for (number, (step, wanted)) in steps.iter().enumerate() {
        let here = |w: &mut Window, to: Option<&str>| {
            let from = row_of_b(w).unwrap().to_owned();
            w.act(|l| l.follow(&change(&from, to)));
        };
        match step {
            Here(to) => here(&mut w, Some(&path_of(to))),
            DeletedHere => here(&mut w, None),
            Lists(path) => lists(&mut w, Some(&path_of(path))),
            NotInLists => lists(&mut w, None),
        }
        let say = format!("{name}, step {}, open: {open}", number + 1);
        let path = wanted.map(path_of);
        assert_eq!(row_of_b(&w), path.as_deref(), "{say}");
        if let Some(wanted) = wanted {
            now = wanted;
        }
        // The open note is where the row is. Without a row it closes only when it was deleted here.
        let was_deleted = matches!(steps[..=number], [.., (DeletedHere, _)])
            || steps[..number]
                .iter()
                .any(|(step, _)| matches!(step, DeletedHere));
        if open && !was_deleted {
            assert_eq!(w.note(), Some(path_of(now).as_str()), "{say}");
        }
        if open && was_deleted {
            assert_eq!(w.note(), None, "{say}");
        }
        if !open && let Some(path) = path {
            // A click on the row opens it there.
            let id = RowId::Note("key of b".to_owned());
            w.act(|l| l.click(&id));
            assert_eq!(w.note(), Some(path.as_str()), "{say}");
            let opening = w.library.place().note().unwrap().opening;
            w.act(|l| l.click(&id));
            assert_eq!(w.library.place().note().unwrap().opening, opening, "{say}");
            w.act(|l| l.close_note());
        }
    }
}

#[test]
fn the_row_and_the_open_note_have_the_newest_path() {
    for (name, steps) in SEQUENCES {
        for at in [At::New, At::All] {
            for open in [false, true] {
                play(name, steps, &at, open);
            }
        }
    }
}

#[test]
fn a_renamed_row_has_its_new_words_and_place() {
    let mut w = Window::ready();
    w.act(|l| l.show(At::All));
    w.act(|l| l.sort_by(Column::Name));
    assert_eq!(w.names(), ["b.note", "List.note", "Plan.note"]);
    w.act(|l| l.follow(&change("INBOX/b.note", Some("NOTE/Note/Work/Max.note"))));
    assert_eq!(w.names(), ["List.note", "Max.note", "Plan.note"]);
    let rows = w.library.rows_in_view(NOW, &Utc);
    assert_eq!(
        (rows[1].name.as_str(), rows[1].folder.as_str()),
        ("Max", "Note / Work")
    );
    w.act(|l| l.sort_by(Column::Folder));
    assert_eq!(w.names(), ["List.note", "Max.note", "Plan.note"]);
    // The next old read changes nothing.
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(w.names(), ["List.note", "Max.note", "Plan.note"]);
    // The actions of the row take the new path.
    w.act(|l| l.right_click(&RowId::Note("key of b".to_owned())));
    assert_eq!(w.library.place().picked(), Some("NOTE/Note/Work/Max.note"));
    w.act(Library::begin_rename);
    let at = NameAt::Row("NOTE/Note/Work/Max.note".to_owned());
    assert_eq!(w.name_at(), Some(at));
}

#[test]
fn a_folder_takes_its_notes_along() {
    let mut w = Window::ready();
    w.act(|l| l.show(At::All));
    w.act(|l| l.follow(&change("NOTE/Note/Work", Some("NOTE/Note/Old/Job"))));
    w.act(|l| l.follow(&change("NOTE/Note/Old", Some("INBOX/Old"))));
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    let paths = |w: &Window| -> Vec<String> {
        let rows = w.library.rows();
        (0..rows.len())
            .map(|row| rows.path(row).unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        paths(&w),
        [
            "INBOX/Old/Job/Plan.note",
            "INBOX/b.note",
            "NOTE/Note/List.note"
        ]
    );
    w.act(|l| l.follow(&change("INBOX/Old", None)));
    // At once, and after the next old read.
    for _ in 0..2 {
        assert_eq!(paths(&w), ["INBOX/b.note", "NOTE/Note/List.note"]);
        let sidebar = w.library.sidebar();
        assert_eq!(sidebar.all.count.as_deref(), Some("2"));
        assert_eq!(sidebar.new.count.as_deref(), Some("1"));
        w.act(|l| l.notes_changed(&NotesChanged::default()));
    }
}

/// The change comes while the first read runs, or before it.
#[test]
fn a_change_before_the_first_read_is_not_lost() {
    let mut w = Window::ready();
    w.holding = true;
    let (library, first) = Library::new(Memory::default(), Some(ACCOUNT), true);
    w.library = library;
    w.run(first);
    w.act(|l| l.follow(&change("INBOX/b.note", Some("INBOX/n.note"))));
    w.act(|l| l.follow(&change("INBOX/n.note", Some("INBOX/o.note"))));
    w.act(|l| l.follow(&change("NOTE/Note/Work", None)));
    w.release();
    assert_eq!(w.names(), ["o.note"]);
}

#[test]
fn a_name_from_before_the_first_read_is_put_in_order() {
    let mut w = Window::ready();
    w.act(|l| l.show(At::All));
    w.act(|l| l.sort_by(Column::Name));
    w.holding = true;
    w.bind(true);
    w.act(|l| l.follow(&change("INBOX/b.note", Some("INBOX/z.note"))));
    w.release();
    assert_eq!(w.names(), ["List.note", "Plan.note", "z.note"]);
}

/// The pipeline makes the titles. A move does not touch them.
#[test]
fn a_moved_note_keeps_its_title() {
    let mut w = Window::ready();
    w.notes[1].title = "My B".to_owned();
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    for (from, to, name) in [
        ("INBOX/b", "EXPORT/b", "My B"),
        ("EXPORT/b", "EXPORT/c", "c"),
    ] {
        let (from, to) = (format!("{from}.note"), format!("{to}.note"));
        w.act(|l| l.follow(&change(&from, Some(&to))));
        let rows = w.library.rows_in_view(NOW, &Utc);
        assert_eq!(
            (rows[1].name.as_str(), rows[1].folder.as_str()),
            (name, "Export")
        );
    }
}

/// The text of a note is in the store under the path that the lists gave.
#[test]
fn the_card_of_a_renamed_note_keeps_its_first_lines() {
    let mut w = Window::ready();
    w.click("b.note");
    let text = |w: &mut Window| {
        let rows = w.library.rows_in_view(NOW, &Utc);
        let row = rows
            .iter()
            .find(|row| row.id == RowId::Note("key of b".to_owned()));
        row.unwrap()
            .text
            .as_ref()
            .map(|text| text.as_str().to_owned())
    };
    let first = Some("text of INBOX/b.note".to_owned());
    assert_eq!(text(&mut w), first);
    w.asked();
    w.act(|l| l.follow(&change("INBOX/b.note", Some("INBOX/n.note"))));
    assert_eq!(text(&mut w), first);
    // It is read again under that path, and its answer finds the card.
    w.act(|l| {
        l.notes_changed(&NotesChanged {
            paths: vec!["INBOX/b.note".to_owned()],
        })
    });
    let asked = w.asked();
    assert!(
        asked.contains(&"lines INBOX/b.note".to_owned()),
        "{asked:?}"
    );
    assert!(
        !asked.contains(&"lines INBOX/n.note".to_owned()),
        "{asked:?}"
    );
    assert_eq!(text(&mut w), first);
    // The answer comes alone, while the card is drawn already.
    w.holding = true;
    w.act(|l| {
        l.notes_changed(&NotesChanged {
            paths: vec!["INBOX/b.note".to_owned()],
        })
    });
    text(&mut w);
    let is_lines = |command: &Command| matches!(command, Command::FirstLines(_));
    let at = w.held.iter().position(is_lines).unwrap();
    let Command::FirstLines(ask) = w.held.remove(at) else {
        panic!()
    };
    w.act(|l| l.first_lines(ask, Some("another text")));
    assert_eq!(text(&mut w).as_deref(), Some("another text"));
    w.release();
    // The same note in its folder.
    w.folder("INBOX", vec![file("INBOX/n.note"), dir("INBOX/a")]);
    w.show("INBOX");
    let rows = w.library.rows_in_view(NOW, &Utc);
    let row = rows.iter().find(|row| row.path == "INBOX/n.note").unwrap();
    assert_eq!(row.text.as_ref().map(|t| t.as_str().to_owned()), first);
    // Once the lists have the new path, it is the path of the text, too.
    lists(&mut w, Some("INBOX/n.note"));
    w.act(|l| l.show(At::New));
    assert_eq!(text(&mut w).as_deref(), Some("text of INBOX/n.note"));
}

/// On the Supernote another note took the path. The reader finds its key.
#[test]
fn the_reader_knows_the_key_better_than_the_lists() {
    for at in [folder("INBOX"), At::All] {
        the_reader_knows_better(&at);
    }
}

fn the_reader_knows_better(at: &At) {
    let mut w = Window::ready();
    w.notes.push(note("a", "INBOX/a.note", NOW));
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    w.act(|l| l.show(at.clone()));
    w.click("b.note");
    let opening = w.library.place().note().unwrap().opening;
    w.holding = true;
    w.act(|l| l.note_text_shown(opening, "key of a", 1, NOW));
    if *at == At::All {
        // Its row is right before the lists are read again.
        let rows = w.library.rows();
        let row = rows.index_of(&RowId::Note("key of a".to_owned()));
        assert_eq!(rows.path(row.unwrap()), Some("INBOX/b.note"));
    }
    w.release();
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(w.note(), Some("INBOX/b.note"));
    // The lists learn where the old one went. That is not the open one.
    lists(&mut w, Some("INBOX/old.note"));
    assert_eq!(w.note(), Some("INBOX/b.note"));
    let at = w.notes.iter().position(|note| note.key == "key of a");
    w.notes[at.unwrap()].path = "INBOX/c.note".to_owned();
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(w.note(), Some("INBOX/c.note"));
}

/// The window opens with a note, and its second is over before the first read answers. Whether it was
/// new is known only by then, because the mark makes it an old one.
#[test]
fn a_mark_waits_for_the_first_read() {
    for (is_new, fails) in [(true, false), (false, false), (true, true)] {
        let mut w = Window::new();
        let (library, mut first) = Library::new(Memory::default(), None, true);
        w.library = library;
        let path = "INBOX/b.note".to_owned();
        w.act(|l| l.open_at(Some(LibraryAt::Note { path })));
        let opening = w.library.place().note().unwrap().opening;
        w.act(|l| l.note_text_shown(opening, "key of b", 1, NOW));
        w.asked();
        w.act(|l| l.tick(NOW + 1_000));
        assert!(w.asked().is_empty(), "not yet");
        if !is_new {
            w.new.retain(|key| key != "key of b");
        }
        let Some(Command::ReadNotes(ask)) = first.pop() else {
            panic!()
        };
        if fails {
            w.act(|l| l.notes_read(ask, Err(SILENT.to_owned())));
            assert_eq!(w.asked(), ["seen key of b"]);
            // No read runs now, so nothing would wake a mark that waits.
            w.act(|l| l.note_text_shown(opening, "key of b", 2, NOW));
            w.act(|l| l.tick(NOW + 1_000));
            assert_eq!(w.asked(), ["seen key of b"]);
            continue;
        }
        w.act(|l| {
            let b = note("b", "INBOX/b.note", NOW);
            let plan = note("Plan", "INBOX/Plan.note", NOW);
            let new = if is_new { vec![&plan, &b] } else { vec![&plan] };
            l.notes_read(ask, Ok(notes_read(&[plan.clone(), b.clone()], &new)))
        });
        assert!(w.asked().contains(&"seen key of b".to_owned()));
        w.new = vec!["key of Plan".to_owned()];
        w.act(|l| l.notes_changed(&NotesChanged::default()));
        let wanted: &[&str] = if is_new {
            &["Plan.note", "b.note"]
        } else {
            &["Plan.note"]
        };
        assert_eq!(w.names(), wanted);
        assert_eq!(w.library.sidebar().new.count.as_deref(), Some("1"));
    }
}

/// The name of a folder of the old account does not show, whatever the server does.
#[test]
fn a_place_of_another_account_has_no_name() {
    use notedown_app_core::library::LibraryState;
    let mut w = Window::at("INBOX/a");
    w.click("x.note");
    w.holding = true;
    w.state(LibraryState::LoggedOut);
    w.bind(true);
    assert_eq!((w.note(), w.library.place().picked()), (None, None));
    let shown = |w: &Window| (w.library.list().title, w.library.place().path().full);
    let library = ("Library".to_owned(), "Library".to_owned());
    for state in [
        LibraryState::LoggedOut,
        LibraryState::Unreachable,
        LibraryState::Ready,
    ] {
        w.state(state);
        assert_eq!(shown(&w), library);
        assert!(
            w.library
                .place()
                .path()
                .parts
                .iter()
                .all(|part| part.path.is_none())
        );
    }
    // It has the folder, too.
    w.release();
    assert_eq!(w.library.place().at(), &folder("INBOX/a"));
    assert_eq!(shown(&w), ("a".to_owned(), "Inbox / a".to_owned()));
    // The same account keeps the name.
    w.holding = true;
    w.bind(false);
    assert_eq!(shown(&w).0, "a");
}

/// Opened with a note whose second is over before the first read answers.
fn seen_early() -> (Window, Vec<Command>) {
    let mut w = Window::new();
    let (library, first) = Library::new(Memory::default(), Some(ACCOUNT), true);
    w.library = library;
    let path = "INBOX/b.note".to_owned();
    w.act(|l| l.open_at(Some(LibraryAt::Note { path })));
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of b", 1, NOW));
    w.act(|l| l.tick(NOW + 1_000));
    w.asked();
    (w, first)
}

#[test]
fn a_window_that_closes_gives_the_waiting_marks_back() {
    let (w, _) = seen_early();
    let (memory, commands) = w.library.close();
    assert_eq!(memory.note.as_deref(), Some("INBOX/b.note"));
    let key = "key of b".to_owned();
    let path = "INBOX/b.note".to_owned();
    assert_eq!(
        commands,
        [Command::Seen { key }, Command::CloseNote { path }]
    );
    // Nothing waits after the answer, and nothing of another account.
    let (mut w, mut first) = seen_early();
    let next = w.answer(first.pop().unwrap());
    w.run(next);
    assert_eq!(w.library.memory().note.as_deref(), Some("INBOX/b.note"));
    // A later read does not hold a mark back.
    w.click("Plan.note");
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of Plan", 1, NOW));
    w.holding = true;
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    w.asked();
    w.act(|l| l.tick(NOW + 1_000));
    assert_eq!(w.asked(), ["seen key of Plan"]);
    let path = "NOTE/Note/Work/Plan.note".to_owned();
    assert_eq!(w.library.close().1, [Command::CloseNote { path }]);
    let (mut w, _) = seen_early();
    w.bind(true);
    assert!(!w.asked().contains(&"seen key of b".to_owned()));
    assert_eq!(w.library.close().1, []);
}

/// A path from the folder is the one of the server. One from a list can be old.
#[test]
fn a_note_that_was_opened_before_the_first_read() {
    for from_folder in [true, false] {
        let mut w = Window::ready();
        w.folder("INBOX", vec![file("INBOX/n.note")]);
        w.holding = true;
        w.bind(true);
        let reads = std::mem::take(&mut w.held);
        w.holding = false;
        if from_folder {
            w.show("INBOX");
            w.click("n.note");
        } else {
            let path = "INBOX/n.note".to_owned();
            w.act(|l| l.open_at(Some(LibraryAt::Note { path })));
        }
        let opening = w.library.place().note().unwrap().opening;
        w.act(|l| l.note_text_shown(opening, "key of b", 1, NOW));
        for command in reads {
            let next = w.answer(command);
            w.run(next);
        }
        let wanted = if from_folder {
            "INBOX/n.note"
        } else {
            "INBOX/b.note"
        };
        assert_eq!(w.note(), Some(wanted));
        w.act(|l| l.show(At::All));
        assert_eq!(row_of_b(&w), Some(wanted));
        lists(&mut w, Some("INBOX/t.note"));
        assert_eq!(w.note(), Some("INBOX/t.note"));
    }
}

#[test]
fn what_comes_back_from_the_bin_has_its_row_again() {
    for (deleted, from, to, wanted) in [
        (
            "INBOX/b.note",
            "INBOX/b.note",
            "INBOX/b.note",
            Some("INBOX/b.note"),
        ),
        (
            "INBOX/b.note",
            "INBOX/b.note",
            "INBOX/b 2.note",
            Some("INBOX/b 2.note"),
        ),
        (
            "INBOX",
            "INBOX",
            "EXPORT/INBOX",
            Some("EXPORT/INBOX/b.note"),
        ),
        ("INBOX/b.note", "INBOX/x.note", "INBOX/x.note", None),
    ] {
        let mut w = Window::ready();
        w.act(|l| l.follow(&change(deleted, None)));
        assert_eq!(row_of_b(&w), None);
        w.act(|l| l.restored(from, to));
        assert_eq!(row_of_b(&w), wanted);
        w.act(|l| l.notes_changed(&NotesChanged::default()));
        assert_eq!(row_of_b(&w), wanted);
    }
    // Renamed before it was deleted. A note that was not deleted stays where it is.
    let mut w = Window::ready();
    w.act(|l| l.follow(&change("INBOX/b.note", Some("INBOX/n.note"))));
    w.act(|l| l.follow(&change("INBOX/n.note", Some("INBOX/o.note"))));
    w.act(|l| l.restored("INBOX/n.note", "INBOX/n.note"));
    assert_eq!(row_of_b(&w), Some("INBOX/o.note"));
    w.act(|l| l.follow(&change("INBOX/o.note", None)));
    w.act(|l| l.restored("INBOX/o.note", "INBOX/o.note"));
    assert_eq!(row_of_b(&w), Some("INBOX/o.note"));
    // Restored to the place where the lists have it, it has no history.
    w.act(|l| l.follow(&change("INBOX/o.note", None)));
    w.act(|l| l.restored("INBOX/o.note", "INBOX/b.note"));
    assert_eq!(row_of_b(&w), Some("INBOX/b.note"));
    lists(&mut w, Some("INBOX/n.note"));
    assert_eq!(row_of_b(&w), Some("INBOX/n.note"));
}

/// A folder of the store that cannot be read says nothing about the notes.
#[test]
fn a_read_that_failed_forgets_no_change() {
    let mut w = Window::ready();
    w.act(|l| l.follow(&change("INBOX/b.note", None)));
    let read = |w: &mut Window, notes: &[NoteSummary], not_read: Option<&str>| {
        w.holding = true;
        w.act(|l| l.notes_changed(&NotesChanged::default()));
        w.holding = false;
        let Some(Command::ReadNotes(ask)) = w.held.pop() else {
            panic!()
        };
        let lists = ReadLists {
            all: notes.to_vec(),
            new: Ok(Vec::new()),
            not_read: not_read.map(str::to_owned),
        };
        let answer = NotesRead::new(lists, ask.paths(), &places);
        assert_eq!(ask.paths(), [""; 0], "a deleted note has no path");
        w.act(|l| l.notes_read(ask, Ok(answer)));
    };
    w.act(|l| l.show(At::All));
    let all = w.notes.clone();
    read(&mut w, &[], Some(NOTES_NOT_READ));
    read(&mut w, &all, None);
    assert_eq!(row_of_b(&w), None);
    // The core keeps each note that it knew. One that is missing is gone, also when another file
    // can never be read, and then it is back.
    for not_read in [None, Some(SOME_NOT_READ)] {
        w.act(|l| l.follow(&change("INBOX/b.note", None)));
        read(&mut w, &all, not_read);
        assert_eq!(row_of_b(&w), None);
        read(&mut w, &all[..1], not_read);
        read(&mut w, &all, not_read);
        assert_eq!(row_of_b(&w), Some("INBOX/b.note"));
    }
    // It was the last note.
    w.act(|l| l.follow(&change("INBOX/b.note", None)));
    read(&mut w, &[], None);
    read(&mut w, &all, None);
    assert_eq!(row_of_b(&w), Some("INBOX/b.note"));
}

/// Restored on another device, or written anew, and no read of the lists was between.
#[test]
fn a_note_that_was_deleted_here_can_live_again() {
    for at in [At::New, At::All] {
        let mut w = Window::ready();
        w.act(|l| l.show(at.clone()));
        w.act(|l| l.follow(&change("INBOX/b.note", None)));
        // The older file says nothing new.
        for _ in 0..3 {
            w.act(|l| l.notes_changed(&NotesChanged::default()));
            assert_eq!(row_of_b(&w), None);
        }
        w.notes[1].changed_ms += 1;
        w.act(|l| l.notes_changed(&NotesChanged::default()));
        assert_eq!(row_of_b(&w), Some("INBOX/b.note"));
        // The rule is over, not only for this read.
        w.notes[1].changed_ms -= 1;
        w.act(|l| l.notes_changed(&NotesChanged::default()));
        assert_eq!(row_of_b(&w), Some("INBOX/b.note"));
    }
    // A new text does not end a rename.
    let mut w = Window::ready();
    w.act(|l| l.follow(&change("INBOX/b.note", Some("INBOX/n.note"))));
    w.notes[1].changed_ms += 1;
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(row_of_b(&w), Some("INBOX/n.note"));
    // The time at the delete counts, not the one at the rename.
    w.act(|l| l.follow(&change("INBOX/n.note", None)));
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(row_of_b(&w), None);
}

/// The reader knows it before the next read of the lists.
#[test]
fn the_row_of_a_renamed_note_goes_at_once_to_where_the_reader_found_it() {
    let mut w = Window::ready();
    w.act(|l| l.follow(&change("INBOX/b.note", Some("INBOX/n.note"))));
    w.folder("INBOX", vec![file("INBOX/c.note")]);
    w.show("INBOX");
    w.click("c.note");
    let opening = w.library.place().note().unwrap().opening;
    w.holding = true;
    w.act(|l| l.note_text_shown(opening, "key of b", 1, NOW));
    w.act(|l| l.show(At::All));
    assert_eq!(row_of_b(&w), Some("INBOX/c.note"));
}

/// A read that began before the delete answers after it.
#[test]
fn an_older_read_does_not_bring_a_deleted_note_back() {
    let mut w = Window::ready();
    w.holding = true;
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    w.act(|l| l.follow(&change("INBOX/b.note", None)));
    w.release();
    assert_eq!(row_of_b(&w), None);
}

/// The folder shows it, and the reader found its text.
#[test]
fn a_deleted_note_that_is_opened_has_its_row_again() {
    for name in ["b", "c"] {
        let mut w = Window::ready();
        w.act(|l| l.follow(&change("INBOX/b.note", None)));
        w.folder("INBOX", vec![file(&path_of(name))]);
        w.show("INBOX");
        w.click(&format!("{name}.note"));
        let opening = w.library.place().note().unwrap().opening;
        w.act(|l| l.note_text_shown(opening, "key of b", 1, NOW));
        w.act(|l| l.show(At::All));
        assert_eq!(row_of_b(&w), Some(path_of(name).as_str()));
        assert_eq!(w.note(), Some(path_of(name).as_str()));
        w.act(|l| l.notes_changed(&NotesChanged::default()));
        assert_eq!(row_of_b(&w), Some(path_of(name).as_str()));
    }
}

/// The store has another note under this path, which was renamed or deleted here.
#[test]
fn a_new_note_with_an_old_name_does_not_get_the_text_of_the_other() {
    for to in [Some("INBOX/n.note"), None] {
        let mut w = Window::ready();
        w.act(|l| l.follow(&change("INBOX/b.note", to)));
        let mut files = vec![file("INBOX/b.note")];
        files.extend(to.map(file));
        w.folder("INBOX", files);
        w.show("INBOX");
        w.asked();
        w.click("b.note");
        let rows = w.library.rows_in_view(NOW, &Utc);
        // Nobody asks for a text that the store does not have yet, so no card waits for it.
        let mut notes = rows.iter().filter(|row| row.kind == RowKind::Note);
        assert!(notes.all(|row| row.text_is_known));
        let texts = rows.iter().map(|row| row.text.is_some());
        assert_eq!(
            texts.collect::<Vec<_>>(),
            if to.is_some() {
                vec![false, true]
            } else {
                vec![false]
            }
        );
        assert_eq!(w.library.stored_path("INBOX/b.note"), None);
        assert_eq!(w.library.stored_path("INBOX/a.note"), Some("INBOX/a.note"));
        if let Some(to) = to {
            assert_eq!(w.library.stored_path(to), Some("INBOX/b.note"));
        }
    }
}

/// The small window and the notifications have the path of the store.
#[test]
fn a_note_that_was_renamed_here_opens_from_elsewhere() {
    let mut w = Window::ready();
    w.act(|l| l.follow(&change("INBOX/b.note", Some("INBOX/n.note"))));
    let path = "INBOX/b.note".to_owned();
    w.act(|l| l.open_at(Some(LibraryAt::Note { path })));
    assert_eq!(
        (w.note(), w.picked()),
        (Some("INBOX/n.note"), Some("n.note"))
    );
    let note = w.library.place().note().unwrap();
    assert_eq!(note.key.as_deref(), Some("key of b"));
}

/// Renamed here, and then on the Supernote back to the old name before the pipeline wrote it.
#[test]
fn a_note_that_the_server_does_not_have_goes_back_to_the_lists() {
    let mut w = Window::ready();
    w.act(|l| l.follow(&change("INBOX/b.note", Some("INBOX/n.note"))));
    w.click("n.note");
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_is_gone(opening));
    assert_eq!(
        (row_of_b(&w), w.note()),
        (Some("INBOX/b.note"), Some("INBOX/b.note"))
    );
    assert_eq!(w.library.place().note().unwrap().opening, opening);
    // Without a rule there is nothing to look for.
    w.asked();
    w.act(|l| l.note_is_gone(opening));
    assert_eq!(w.asked(), [""; 0]);
    assert_eq!(w.note(), Some("INBOX/b.note"));
    // It is only for this note, and only while it is open.
    w.act(|l| l.show(At::All));
    w.act(|l| l.follow(&change("INBOX/b.note", Some("INBOX/n.note"))));
    w.act(|l| {
        l.follow(&change(
            "NOTE/Note/Work/Plan.note",
            Some("NOTE/Note/Work/p.note"),
        ))
    });
    w.click("p.note");
    w.asked();
    w.act(|l| l.note_is_gone(opening));
    assert_eq!(w.asked(), [""; 0]);
    assert_eq!(w.names(), ["p.note", "n.note", "List.note"]);
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_is_gone(opening));
    assert_eq!(w.names(), ["Plan.note", "n.note", "List.note"]);
}

/// An action by path would take the wrong note.
#[test]
fn two_rows_with_the_same_path_can_only_be_opened() {
    let mut w = Window::ready();
    w.notes.push(note("a", "INBOX/a.note", NOW));
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    w.act(|l| l.show(At::All));
    w.click("b.note");
    let all = [
        Action::Open,
        Action::Info,
        Action::Rename,
        Action::Delete,
        Action::Download,
    ];
    assert_eq!(w.library.can(), all);
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of a", 1, NOW));
    let key = |title: &str| RowId::Note(format!("key of {title}"));
    for title in ["a", "b"] {
        w.act(|l| l.right_click(&key(title)));
        assert_eq!(w.library.can(), [Action::Open]);
        let menu = w.library.row_menu().unwrap();
        let on: Vec<_> = menu
            .items
            .iter()
            .filter(|item| item.enabled)
            .map(|item| item.action)
            .collect();
        assert_eq!(on, [Action::Open]);
        w.act(Library::begin_rename);
        assert_eq!(w.name_at(), None);
    }
    // New does not have the other row, but it is the same path.
    w.act(|l| l.show(At::New));
    w.act(|l| l.right_click(&key("b")));
    assert_eq!(w.library.can(), [Action::Open]);
    w.act(|l| l.right_click(&key("Plan")));
    assert_eq!(w.library.can(), all);
    // The folder has the one file of the server.
    w.show("INBOX");
    let id = w.id("b.note");
    w.act(|l| l.right_click(&id));
    assert!(w.library.can().contains(&Action::Rename));
}

/// The read that runs does not know the new name, so one more puts it in its order.
#[test]
fn a_change_during_a_read_is_put_in_order_after_it() {
    let mut w = Window::ready();
    w.act(|l| l.show(At::All));
    w.act(|l| l.sort_by(Column::Name));
    w.holding = true;
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    w.act(|l| l.follow(&change("INBOX/b.note", Some("INBOX/z.note"))));
    assert_eq!(w.names(), ["z.note", "List.note", "Plan.note"]);
    w.release();
    assert_eq!(w.names(), ["List.note", "Plan.note", "z.note"]);
}

/// The fonts need the letters of a new name, too.
#[test]
fn the_texts_of_a_read_have_the_names_from_here() {
    let paths = ["INBOX/\u{65b0}.note".to_owned()];
    let read = common::notes_read_with(&[], &[], &paths);
    assert!(read.texts().any(|text| text.contains('\u{65b0}')));
}
