//! "Info": which lines there are, what is asked of the core, and which answers count.

mod common;

use common::window::{Window, note_view};
use common::{DAY, HOUR, MINUTE, NOW, Utc, dir, file, note};
use notedown_app_core::info::Info as Found;
use notedown_app_core::library::Entry;
use notedown_app_model::command::Command;
use notedown_app_model::place::{At, Change};

/// 5 October 2026, 22:53:33: the id of tests/fixtures/notes/test1.note.
const ID: &str = "F20261005225333089589QOPqpMYT9WQV";
const MADE: &str = "the whole day 20731 of the Supernote, 22:53";
const PATH_KEY: &str = "path:0123456789abcdef0123456789abcdef";
const PLAN: &str = "NOTE/Note/Work/Plan.note";
const X: &str = "INBOX/a/x.note";
/// A time that a file of the tests changed at, and how it is said.
const CHANGED: u64 = 20_790 * DAY + 9 * HOUR + 12 * MINUTE;
const CHANGED_TEXT: &str = "the whole day 20790, 09:12";

fn lines(w: &Window) -> Vec<String> {
    let info = w.library.info().expect("an open panel");
    let lines = info.lines(&Utc).into_iter().map(|line| {
        let value = line.value.unwrap_or_else(|| "...".to_owned());
        format!("{}: {}", line.word, value.replace('\u{a0}', " "))
    });
    lines.collect()
}

fn title(w: &Window) -> &str {
    w.library.info().expect("an open panel").title()
}

/// "Info" in the menu of a row.
fn info_of(w: &mut Window, name: &str) {
    let id = w.id(name);
    w.act(|l| l.right_click(&id));
    let item = w.library.row_menu().unwrap().item.unwrap();
    w.asked();
    w.act(|l| l.show_info(&item, NOW));
}

fn changed(entry: Entry) -> Entry {
    Entry {
        size: entry.size.map(|_| 4_200_000),
        mtime_ms: CHANGED as i64,
        ..entry
    }
}

/// All that the core can say.
fn found() -> Found {
    Found {
        size: Some(4_200_000),
        changed_ms: Some(CHANGED),
        pages: Some(5),
        file_id: Some(ID.to_owned()),
    }
}

/// The folder Work with files that have a size and a time.
fn at_work() -> Window {
    let mut w = Window::ready();
    let files =
        ["Plan.note", "Seeds.pdf"].map(|name| changed(file(&format!("NOTE/Note/Work/{name}"))));
    let mut all = vec![changed(dir("NOTE/Note/Work/Old"))];
    all.extend(files);
    w.folder("NOTE/Note/Work", all);
    w.folder(
        "NOTE/Note/Work/Old",
        vec![file("NOTE/Note/Work/Old/a.pdf"); 2],
    );
    w.notes[0].key = ID.to_owned();
    w.act(|l| l.notes_changed(&Default::default()));
    w.show("NOTE/Note/Work");
    w
}

#[test]
fn a_note_that_is_known_asks_for_nothing() {
    let mut w = at_work();
    info_of(&mut w, "Plan.note");
    assert_eq!(w.asked(), [""; 0]);
    assert_eq!(title(&w), "Plan");
    let all = [
        format!("Created: {MADE}"),
        format!("Changed: {CHANGED_TEXT}"),
        "Size: 4.2 MB".to_owned(),
        "Pages: 3".to_owned(),
        "Folder: Note / Work".to_owned(),
    ];
    assert_eq!(lines(&w), all);
    w.act(|l| {
        l.end_info();
        Vec::new()
    });
    assert!(w.library.info().is_none());
}

#[test]
fn an_id_without_a_date_has_no_line() {
    let mut w = at_work();
    w.notes[0].key = "F20260231225333089589QOPqpMYT9WQV".to_owned();
    w.act(|l| l.notes_changed(&Default::default()));
    info_of(&mut w, "Plan.note");
    assert_eq!(w.asked(), [""; 0]);
    assert_eq!(lines(&w)[0], format!("Changed: {CHANGED_TEXT}"));
}

#[test]
fn a_file_and_a_folder_have_the_lines_that_they_can_have() {
    let mut w = at_work();
    info_of(&mut w, "Seeds.pdf");
    assert_eq!(title(&w), "Seeds.pdf");
    let of_file = [
        format!("Changed: {CHANGED_TEXT}"),
        "Size: 4.2 MB".to_owned(),
        "Folder: Note / Work".to_owned(),
    ];
    assert_eq!(lines(&w), of_file);
    info_of(&mut w, "Old");
    assert_eq!(title(&w), "Old");
    let of_folder = [of_file[0].clone(), of_file[2].clone()];
    assert_eq!(lines(&w), of_folder);
    // The tree. This folder is shown, so it is known what is in it.
    let item = w.library.tree_menu("NOTE/Note/Work").item.unwrap();
    w.act(|l| l.show_info(&item, NOW));
    assert_eq!(
        lines(&w),
        [
            "Changed: the whole day 0, 00:00",
            "Contents: 3 items",
            "Folder: Note"
        ]
    );
    assert_eq!(w.asked(), [""; 0]);
}

/// The server says 0 when it does not know the time.
#[test]
fn a_time_that_nobody_knows_has_no_line() {
    let mut w = Window::ready();
    let mut plan = file(PLAN);
    plan.mtime_ms = 0;
    w.folder("NOTE/Note/Work", vec![plan]);
    w.show("NOTE/Note/Work");
    info_of(&mut w, "Plan.note");
    assert_eq!(lines(&w)[0], "Size: 100 bytes");
    // The same in an answer.
    w.act(|l| l.show(At::All));
    let nothing = Found {
        changed_ms: Some(0),
        ..found()
    };
    w.infos.insert(PLAN.to_owned(), nothing);
    info_of(&mut w, "Plan.note");
    assert!(lines(&w).iter().all(|line| !line.starts_with("Changed")));
}

#[test]
fn a_folder_that_is_not_listed_to_its_end_does_not_say_what_is_in_it() {
    let mut w = Window::ready();
    let files = (0..150).map(|at| file(&format!("NOTE/Note/Work/{at}.pdf")));
    w.folder("NOTE/Note/Work", files.collect());
    w.show("NOTE/Note/Work");
    let item = w.library.tree_menu("NOTE/Note/Work").item.unwrap();
    w.act(|l| l.show_info(&item, NOW));
    assert_eq!(lines(&w).len(), 2, "{:?}", lines(&w));
}

#[test]
fn what_is_not_known_has_its_line_and_comes_later() {
    let mut w = at_work();
    w.act(|l| l.show(At::All));
    w.notes[0].key = PATH_KEY.to_owned();
    w.act(|l| l.notes_changed(&Default::default()));
    w.infos.insert(PLAN.to_owned(), found());
    w.holding = true;
    info_of(&mut w, "Plan.note");
    let asked = format!("info {PLAN} on the server stored at {PLAN}");
    assert_eq!(w.asked(), [asked]);
    let first = lines(&w);
    assert_eq!(
        first,
        [
            "Created: ...",
            "Changed: ...",
            "Size: ...",
            "Pages: 3",
            "Folder: Note / Work"
        ]
    );
    w.release();
    let all = lines(&w);
    assert_eq!(all.len(), first.len(), "no line moves");
    assert_eq!(all[0], format!("Created: {MADE}"));
    assert_eq!(all[1], format!("Changed: {CHANGED_TEXT}"));
    // The list said the pages already.
    assert_eq!(all[2..4], ["Size: 4.2 MB", "Pages: 3"]);
}

/// The lists have only notes with text.
#[test]
fn a_note_without_text_is_looked_up_in_the_store() {
    let mut w = Window::at("INBOX/a");
    w.infos.insert(X.to_owned(), found());
    info_of(&mut w, "x.note");
    assert_eq!(w.asked(), [format!("info {X} stored at {X}")]);
    let all = lines(&w);
    assert_eq!(all[0], format!("Created: {MADE}"));
    assert_eq!(all[2..4], ["Size: 100 bytes", "Pages: 5"]);
    // One that the store does not have either.
    w.infos.clear();
    info_of(&mut w, "x.note");
    let words: Vec<_> = lines(&w).iter().map(|line| line[..4].to_owned()).collect();
    assert_eq!(words, ["Chan", "Size", "Fold"]);
}

/// The note that the store has at this path is another one.
#[test]
fn the_store_is_not_asked_for_a_note_that_it_has_elsewhere() {
    let mut w = Window::ready();
    let next = "NOTE/Note/Work/Next.note";
    w.act(|l| {
        l.follow(&Change {
            from: PLAN.to_owned(),
            to: Some(next.to_owned()),
        })
    });
    w.folder("NOTE/Note/Work", vec![file(PLAN), file(next)]);
    w.show("NOTE/Note/Work");
    info_of(&mut w, "Plan.note");
    assert_eq!(w.asked(), [""; 0]);
    assert_eq!(lines(&w).len(), 3, "{:?}", lines(&w));
    // This one is known at its new place.
    w.infos.insert(next.to_owned(), found());
    info_of(&mut w, "Next.note");
    assert_eq!(title(&w), "Next");
    assert!(lines(&w).contains(&"Pages: 3".to_owned()));
}

#[test]
fn an_answer_for_another_panel_does_nothing() {
    let mut w = at_work();
    w.act(|l| l.show(At::All));
    w.infos.insert(PLAN.to_owned(), found());
    w.holding = true;
    info_of(&mut w, "Plan.note");
    info_of(&mut w, "b.note");
    let mut held = std::mem::take(&mut w.held).into_iter();
    let mut answer = |w: &mut Window| {
        let ask = held.next().expect("it waits");
        assert!(matches!(ask, Command::ReadInfo(_)));
        w.answer(ask);
    };
    answer(&mut w);
    assert_eq!(title(&w), "b");
    assert!(lines(&w).contains(&"Size: ...".to_owned()));
    answer(&mut w);
    let words = ["Pages: 3", "Folder: Inbox"];
    assert_eq!(lines(&w), words, "nothing was found");
}

#[test]
fn another_account_closes_the_panel_and_takes_no_answer() {
    let mut w = at_work();
    w.act(|l| l.show(At::All));
    w.infos.insert(PLAN.to_owned(), found());
    w.holding = true;
    info_of(&mut w, "Plan.note");
    let is_info = |command: &Command| matches!(command, Command::ReadInfo(_));
    let at = w.held.iter().position(is_info).unwrap();
    let ask = w.held.remove(at);
    // The same account goes on.
    w.relist(false);
    assert!(w.library.info().is_some());
    w.leave_for("somebody else");
    assert!(w.library.info().is_none());
    w.answer(ask);
    assert!(w.library.info().is_none());
}

#[test]
fn the_open_note_counts_its_own_pages() {
    let mut w = at_work();
    w.views
        .insert(PLAN.to_owned(), Ok(note_view(PLAN, &["One"; 12])));
    w.click("Plan.note");
    w.asked();
    w.act(|l| l.show_note_info(NOW));
    assert_eq!(w.asked(), [""; 0]);
    assert_eq!(title(&w), "Plan");
    let all = lines(&w);
    assert_eq!(all[0], format!("Created: {MADE}"));
    assert!(all.contains(&"Pages: 12".to_owned()));
    // Its name is the one in its head.
    let mut view = note_view(PLAN, &["One"]);
    view.title = "Plan of the year".to_owned();
    w.views.insert(PLAN.to_owned(), Ok(view));
    w.act(|l| l.close_note());
    w.click("Plan.note");
    w.act(|l| l.show_note_info(NOW));
    let head = w.library.note_title();
    assert_eq!(head.as_deref(), Some("Plan of the year"));
    assert_eq!(title(&w), "Plan of the year");
    // Without a note there is nothing to say.
    w.act(|l| l.close_note());
    w.act(|l| {
        l.end_info();
        l.show_note_info(NOW)
    });
    assert!(w.library.info().is_none());
}

fn follow(w: &mut Window, from: &str, to: Option<&str>) {
    let change = Change {
        from: from.to_owned(),
        to: to.map(str::to_owned),
    };
    w.act(|l| l.follow(&change));
}

fn folder_line(w: &Window) -> String {
    lines(w).pop().expect("a line")
}

#[test]
fn the_panel_goes_along_with_a_rename() {
    let next = "NOTE/Note/Home/Next.note";
    for is_open in [false, true] {
        let mut w = at_work();
        w.views
            .insert(PLAN.to_owned(), Ok(note_view(PLAN, &["One"])));
        if is_open {
            w.click("Plan.note");
            w.act(|l| l.show_note_info(NOW));
        } else {
            info_of(&mut w, "Plan.note");
        }
        // Another file.
        follow(&mut w, "NOTE/Note/Work/Seeds.pdf", None);
        assert_eq!(
            (title(&w), folder_line(&w).as_str()),
            ("Plan", "Folder: Note / Work")
        );
        let before = lines(&w);
        follow(&mut w, PLAN, Some(next));
        assert_eq!(
            (title(&w), folder_line(&w).as_str()),
            ("Next", "Folder: Note / Home")
        );
        let same = before.len() - 1;
        assert_eq!(lines(&w)[..same], before[..same]);
        // Its folder has another name.
        follow(&mut w, "NOTE/Note/Home", Some("NOTE/Note/House"));
        assert_eq!(folder_line(&w), "Folder: Note / House");
        follow(&mut w, "NOTE/Note/House", None);
        assert!(w.library.info().is_none(), "it is deleted");
    }
}

/// Only the name of a note is without its ending.
#[test]
fn a_folder_that_ends_like_a_note_keeps_its_ending() {
    let mut w = at_work();
    info_of(&mut w, "Old");
    follow(
        &mut w,
        "NOTE/Note/Work/Old",
        Some("NOTE/Note/Work/Old.note"),
    );
    assert_eq!(title(&w), "Old.note");
}

/// The panel is about the row and not about the note that is open beside it.
#[test]
fn the_panel_of_another_row_does_not_follow_the_open_note() {
    let mut w = at_work();
    let view = note_view(PLAN, &["One"]);
    w.views.insert(PLAN.to_owned(), Ok(view));
    w.click("Plan.note");
    info_of(&mut w, "Seeds.pdf");
    let before = lines(&w);
    w.act(|l| l.notes_changed(&Default::default()));
    assert_eq!((title(&w), lines(&w)), ("Seeds.pdf", before));
    // Also when the note goes to another folder.
    follow(&mut w, PLAN, Some("NOTE/Note/Home/Next.note"));
    w.act(|l| l.notes_changed(&Default::default()));
    assert_eq!(title(&w), "Seeds.pdf");
    assert_eq!(folder_line(&w), "Folder: Note / Work");
}

/// The Supernote renamed it. The lists say so, and the text comes with its title.
#[test]
fn the_panel_of_the_open_note_follows_the_lists() {
    let mut w = at_work();
    w.views
        .insert(PLAN.to_owned(), Ok(note_view(PLAN, &["One"])));
    w.click("Plan.note");
    w.act(|l| l.show_note_info(NOW));
    let next = "NOTE/Note/Home/Next.note";
    let mut view = note_view(next, &["One"]);
    view.title = "Next year".to_owned();
    w.views.insert(next.to_owned(), Ok(view));
    w.notes[0].path = next.to_owned();
    w.act(|l| l.notes_changed(&Default::default()));
    assert_eq!(w.note(), Some(next));
    assert_eq!(folder_line(&w), "Folder: Note / Home");
    assert_eq!(Some(title(&w)), w.library.note_title().as_deref());
    // The text is read again, with another title.
    let paths = vec![next.to_owned()];
    w.act(|l| l.notes_changed(&notedown_app_core::notes::NotesChanged { paths }));
    assert_eq!(title(&w), "Next year");
    assert_eq!(Some(title(&w)), w.library.note_title().as_deref());
}

/// For a while the lists can have two notes at one path.
#[test]
fn the_open_note_is_known_by_its_key() {
    let mut w = Window::ready();
    w.act(|l| l.show(At::All));
    let second = "F20250102030405089589QOPqpMYT9WQV";
    w.notes[0].key = ID.to_owned();
    let mut other = note("Plan", PLAN, NOW - 9 * MINUTE);
    other.key = second.to_owned();
    w.notes.push(other);
    w.views.insert(PLAN.to_owned(), {
        let mut view = note_view(PLAN, &["One"]);
        view.key = Some(second.to_owned());
        Ok(view)
    });
    w.act(|l| l.notes_changed(&Default::default()));
    let row = notedown_app_model::rows::RowId::Note(second.to_owned());
    w.act(|l| l.click(&row));
    w.act(|l| l.show_note_info(NOW));
    let made = &lines(&w)[0];
    assert!(
        made.starts_with("Created: ") && made.ends_with("03:04"),
        "{made}"
    );
}

#[test]
fn nothing_of_it_is_in_debug() {
    let mut w = at_work();
    info_of(&mut w, "Plan.note");
    let info = w.library.info().unwrap();
    let text = format!("{info:?} {:?}", info.lines(&Utc));
    assert!(!text.contains("Plan") && !text.contains("Work"), "{text}");
}
