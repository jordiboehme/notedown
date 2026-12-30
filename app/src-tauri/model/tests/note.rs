//! The open note: when it is read, what its lines say, and what an answer changes that comes late.
//! The first part has the cases of `review.test.ts`.

mod common;

use common::window::{ACCOUNT, Window, note_view, pending};
use common::{MINUTE, NOW, note};
use notedown_app_core::library::LibraryState;
use notedown_app_core::notes::{NOTE_GONE, NotesChanged};
use notedown_app_core::review::{BlockView, NoteView, PageState, REVIEW_CLOSED};
use notedown_app_model::command::Command;
use notedown_app_model::library::{Library, Memory};
use notedown_app_model::markdown::LONGEST;
use notedown_app_model::note::{Note, NoteRead, page_name};
use notedown_app_model::note_scroll::Step;
use notedown_app_model::page_images::{Look, Sight, Size};
use notedown_app_model::place::{At, Block, Change};

const PLAN: &str = "NOTE/Note/Work/Plan.note";
const LIST: &str = "NOTE/Note/List.note";
const CUT: &str = "The connection to the server was cut.";

/// All notes with the first one open, and its read waits.
fn opening() -> Window {
    let mut w = Window::ready();
    w.act(|l| l.show(At::All));
    w.holding_note = true;
    w.click("Plan.note");
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    w
}

/// The same with `view` there.
fn open(view: NoteView) -> Window {
    let mut w = opening();
    w.reads(Ok(view));
    w
}

fn plan(texts: &[&str]) -> NoteView {
    note_view(PLAN, texts)
}

fn many(count: usize) -> NoteView {
    plan(&vec!["text"; count])
}

fn shown(w: &Window) -> &Note {
    w.library.note().expect("an open note")
}

fn texts(w: &Window) -> Vec<String> {
    let read = shown(w).text().expect("its text");
    let of_page = |page: &notedown_app_model::note::PageText| {
        let blocks = page.blocks().map(|(_, text)| text.to_owned());
        blocks.collect::<Vec<_>>().join("|")
    };
    read.pages().iter().map(of_page).collect()
}

/// A frame with these pages in view.
fn see(w: &mut Window, pages: std::ops::RangeInclusive<usize>, now: u64) {
    while w.library.take_picture().is_some() {}
    let sight = Sight {
        pages,
        size: Size::Wide(70),
        limit: 16_384,
    };
    w.act(|l| l.pages_in_view(Some(sight), now));
}

/// Frames until all that is near is there.
fn settle(w: &mut Window, page: usize) {
    w.holding_note = false;
    for command in std::mem::take(&mut w.held_note) {
        w.run(vec![command]);
    }
    for _ in 0..10 {
        see(w, page..=page, NOW);
    }
    w.holding_note = true;
    w.of_note();
}

fn changed(path: &str) -> NotesChanged {
    NotesChanged {
        paths: vec![path.to_owned()],
    }
}

fn reload(w: &mut Window) {
    w.act(|l| l.notes_changed(&changed(PLAN)));
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
}

#[test]
fn the_text_of_a_note() {
    let mut view = plan(&["# One", " \n", "", "cut", ""]);
    view.pages[0].blocks.push(BlockView {
        id: "blank".to_owned(),
        text: " \n ".to_owned(),
    });
    view.pages[2].state = PageState::Pending;
    view.pages[3].state = PageState::Truncated;
    view.pages[4].state = PageState::Failed;
    let read = NoteRead::new(view);
    let lines: Vec<_> = read.pages().iter().map(|page| page.line()).collect();
    assert_eq!(
        lines,
        [
            None,
            Some("No text on this page."),
            Some("Waiting for the OCR."),
            Some("The text of this page was cut short."),
            Some("Notedown could not read this page."),
        ]
    );
    let blocks = |page: usize| read.pages()[page].blocks().collect::<Vec<_>>();
    // A blank block is left out, and the text of a page that was cut shows too.
    assert_eq!(blocks(0), [("b0", "# One")]);
    assert_eq!(blocks(1), []);
    assert_eq!(blocks(3), [("b3", "cut")]);
    assert_eq!(page_name(1, 5), "Page 2 of 5");
    assert_eq!(read.texts().collect::<Vec<_>>(), ["# One", "cut"]);
}

#[test]
fn a_page_has_the_shape_of_its_picture_or_the_one_of_a_supernote() {
    let mut view = many(3);
    view.pages[2].landscape = true;
    let mut w = open(view);
    let portrait = 1404.0 / 1872.0;
    assert_eq!(
        [0, 1, 2].map(|page| shown(&w).shape(page)),
        [portrait, portrait, 1.0 / portrait]
    );
    w.page_size = |_| [1920, 1000];
    settle(&mut w, 0);
    assert_eq!(shown(&w).shape(0), 1.92);
}

#[test]
fn it_opens_and_shows_its_text() {
    let mut w = opening();
    assert!(shown(&w).is_opening());
    assert!(shown(&w).text().is_none());
    w.reads(Ok(plan(&["One", "Two"])));
    assert!(!shown(&w).is_opening());
    assert_eq!(texts(&w), ["One", "Two"]);
    assert_eq!(shown(&w).line(None), None);
    assert_eq!(w.of_note(), [""; 0]);
}

#[test]
fn it_says_while_the_ocr_is_not_done() {
    let w = open(pending(many(1)));
    let line = |pause| shown(&w).line(pause);
    assert_eq!(
        line(None).as_deref(),
        Some("Notedown is still reading this note.")
    );
    assert_eq!(
        line(Some("OCR paused until 14:32")).as_deref(),
        Some("OCR paused until 14:32")
    );
    let w = open(many(1));
    assert_eq!(shown(&w).line(Some("OCR paused until 14:32")), None);
}

#[test]
fn a_note_that_cannot_be_read_says_why_and_is_tried_again() {
    let mut w = opening();
    w.reads(Err(CUT));
    assert_eq!(shown(&w).error(), Some(CUT));
    assert!(!shown(&w).is_opening());
    // The button.
    w.act(|l| l.read_note_again());
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    assert!(shown(&w).is_opening() && shown(&w).error().is_none());
    w.reads(Err(CUT));
    // The window comes to the front, once for each time.
    w.act(|l| l.window_focused());
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    w.reads(Err(CUT));
    assert_eq!(w.of_note(), [""; 0]);
    w.act(|l| l.window_focused());
    w.reads(Ok(many(1)));
    assert_eq!(shown(&w).error(), None);
    w.of_note();
    w.act(|l| l.window_focused());
    assert_eq!(w.of_note(), [""; 0], "it is up to date");
}

/// A window that opens with a note asks before the library is there.
#[test]
fn a_note_is_read_again_when_the_library_is_there() {
    let memory = Memory {
        account: Some(ACCOUNT.to_owned()),
        note: Some(PLAN.to_owned()),
        ..Memory::default()
    };
    let mut w = Window::with(memory);
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    w.holding_note = true;
    w.act(|l| l.read_note_again());
    w.reads(Err("The library is not ready."));
    w.of_note();
    w.state(LibraryState::Ready);
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    // And after a new binding of the same account, because the core ended its calls.
    w.reads(Ok(many(1)));
    w.relist(false);
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    assert!(shown(&w).text().is_some());
}

#[test]
fn it_is_read_again_only_when_it_changed() {
    let mut w = open(many(1));
    for other in [changed(LIST), NotesChanged::default()] {
        w.act(|l| l.notes_changed(&other));
        assert_eq!(w.of_note(), [""; 0]);
    }
    let both = NotesChanged {
        paths: vec![LIST.to_owned(), PLAN.to_owned()],
    };
    w.act(|l| l.notes_changed(&both));
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
}

#[test]
fn one_read_runs_and_one_more_follows() {
    let mut w = open(many(1));
    reload(&mut w);
    for _ in 0..3 {
        w.act(|l| l.notes_changed(&changed(PLAN)));
    }
    assert_eq!(w.of_note(), [""; 0]);
    w.reads(Ok(plan(&["second"])));
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    w.reads(Ok(plan(&["third"])));
    assert_eq!(w.of_note(), [""; 0]);
    assert_eq!(texts(&w), ["third"]);
}

#[test]
fn a_read_that_fails_later_keeps_the_text_and_says_so() {
    let mut w = open(many(12));
    settle(&mut w, 0);
    reload(&mut w);
    w.reads(Err(CUT));
    let line = shown(&w).line(None).unwrap();
    assert_eq!(line, format!("This view is not up to date. {CUT}"));
    assert_eq!((shown(&w).error(), texts(&w).len()), (None, 12));
    // A page could be of another file than the text.
    see(&mut w, 9..=9, NOW);
    assert_eq!(w.of_note(), [""; 0]);
    w.act(|l| l.window_focused());
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    w.reads(Ok(many(12)));
    assert_eq!(shown(&w).line(None), None);
    see(&mut w, 9..=9, NOW);
    assert_eq!(w.of_note().len(), 4);
}

/// The window is back and in front at once.
#[test]
fn a_window_that_comes_back_tries_once() {
    let mut w = opening();
    w.reads(Err(CUT));
    let comes_back = |w: &mut Window| {
        w.act(|l| l.visible(false, NOW));
        w.act(|l| l.visible(true, NOW));
        w.act(|l| l.window_focused());
    };
    comes_back(&mut w);
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    w.reads(Err(CUT));
    assert_eq!(w.of_note(), [""; 0]);
    comes_back(&mut w);
    w.of_note();
    // Another reason to read is one more read.
    w.act(|l| l.notes_changed(&changed(PLAN)));
    w.act(|l| l.window_focused());
    w.reads(Ok(many(1)));
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    w.reads(Err(CUT));
    // The library can come back while it is read.
    w.act(|l| l.window_focused());
    w.of_note();
    w.state(LibraryState::Unreachable);
    w.state(LibraryState::Ready);
    w.reads(Err(CUT));
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
}

/// The core ends all calls when the window is hidden.
#[test]
fn a_call_that_the_window_ended_is_no_failure() {
    let mut w = opening();
    w.reads(Err(REVIEW_CLOSED));
    assert!(shown(&w).is_opening());
    assert_eq!(w.of_note(), [""; 0], "it does not ask again and again");
    w.act(|l| l.visible(false, NOW));
    w.act(|l| l.visible(true, NOW));
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    // The window was back before the answer came.
    w.act(|l| l.visible(false, NOW));
    w.act(|l| l.visible(true, NOW));
    w.reads(Err(REVIEW_CLOSED));
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    w.reads(Ok(many(1)));
    reload(&mut w);
    w.reads(Err(REVIEW_CLOSED));
    assert_eq!(shown(&w).line(None), None);
    // Its pages are asked for again too.
    see(&mut w, 0..=0, NOW);
    w.of_note();
    let Command::PageFile(ask) = w.take_held("page") else {
        unreachable!()
    };
    w.act(|l| l.page_file(ask, Err(REVIEW_CLOSED.to_owned())));
    see(&mut w, 0..=0, NOW);
    assert_eq!(w.of_note(), [""; 0]);
    w.act(|l| l.visible(true, NOW));
    see(&mut w, 0..=0, NOW);
    let page = format!("page 0 of {PLAN}");
    assert!(w.of_note().contains(&page));
}

// Its pages after another read

#[test]
fn the_pictures_of_the_same_file_stay() {
    let mut w = open(many(4));
    settle(&mut w, 0);
    reload(&mut w);
    // The OCR read more, and there is another page in the place of the third one.
    let mut next = many(5);
    next.pages[2].page_id = "PX".to_owned();
    w.reads(Ok(next));
    let looks = |w: &Window| [0, 1, 2].map(|page| format!("{:?}", shown(w).images().look(page)));
    assert_eq!(looks(&w), ["Shown", "Shown", "Empty"]);
    see(&mut w, 0..=0, NOW);
    assert_eq!(w.of_note(), [format!("page 2 of {PLAN}")]);
    // Another version of the file: there can be more strokes on each page.
    reload(&mut w);
    let next = NoteView {
        md5: Some("m2".to_owned()),
        ..many(4)
    };
    w.reads(Ok(next));
    assert_eq!(looks(&w), ["Empty"; 3]);
}

/// What is not up to date asks for no page, so nothing is on its way.
#[test]
fn a_page_that_is_not_asked_for_says_nothing() {
    let mut w = open(many(12));
    settle(&mut w, 0);
    let look = |w: &Window, page: usize| format!("{:?}", shown(w).images().look(page));
    assert_eq!(look(&w, 9), "Empty");
    see(&mut w, 9..=9, NOW);
    assert_eq!(look(&w, 9), "Waits");
    see(&mut w, 0..=0, NOW);
    w.of_note();
    reload(&mut w);
    w.reads(Err(NOTE_GONE));
    see(&mut w, 9..=9, NOW);
    assert_eq!(look(&w, 9), "Empty");
}

/// Beside a text of before no page is asked for, so the button reads the note first.
#[test]
fn a_failed_page_beside_an_old_text_is_tried_again_with_the_note() {
    let mut w = open(many(2));
    w.page = |_| Some(Err(CUT));
    settle(&mut w, 0);
    let is_failed = |w: &Window| matches!(shown(w).images().look(0), Look::Failed(CUT));
    assert!(is_failed(&w));
    reload(&mut w);
    w.reads(Err(CUT));
    assert!(shown(&w).stale().is_some());
    w.act(|l| l.try_page_again(0));
    assert_eq!(w.of_note(), [format!("open {PLAN}")]);
    see(&mut w, 0..=0, NOW);
    assert!(is_failed(&w), "its reason and its button stay");
    w.reads(Err(CUT));
    see(&mut w, 0..=0, NOW);
    assert!(is_failed(&w));
    assert_eq!(w.of_note(), [""; 0]);
    w.act(|l| l.try_page_again(0));
    w.of_note();
    w.reads(Ok(many(2)));
    see(&mut w, 0..=0, NOW);
    assert_eq!(w.of_note(), [format!("page 0 of {PLAN}")]);
    // Beside a text of now only the page is asked for.
    settle(&mut w, 0);
    w.act(|l| l.try_page_again(0));
    see(&mut w, 0..=0, NOW);
    assert_eq!(w.of_note(), [format!("page 0 of {PLAN}")]);
    // The button counts once: the next read does not try the page again.
    settle(&mut w, 0);
    assert!(is_failed(&w));
    reload(&mut w);
    w.reads(Ok(many(2)));
    see(&mut w, 0..=0, NOW);
    assert!(is_failed(&w));
    assert_eq!(w.of_note(), [""; 0]);
}

/// The lines of the pages stand below their text and need room too.
#[test]
fn another_line_below_a_text_is_another_layout() {
    let mut w = open(many(3));
    let of = |w: &Window| (shown(w).revision(), shown(w).layout());
    let before = of(&w);
    reload(&mut w);
    w.reads(Ok(many(3)));
    assert_eq!(of(&w), before);
    let mut cut = many(3);
    cut.pages[0].state = PageState::Truncated;
    reload(&mut w);
    w.reads(Ok(cut));
    // It is seen already.
    assert_eq!(shown(&w).revision(), before.0);
    assert_ne!(shown(&w).layout(), before.1);
    let line = of(&w);
    reload(&mut w);
    w.reads(Ok(plan(&["text", "more", "text"])));
    assert!(of(&w).0 != line.0 && of(&w).1 != line.1);
}

/// Nothing else wakes the window when the zoom rests.
#[test]
fn the_library_wakes_up_for_the_sharp_picture() {
    let mut w = open(many(1));
    settle(&mut w, 0);
    assert_eq!(w.library.next_change_ms(), None);
    w.holding_note = false;
    let mut see = |now: u64| {
        let sight = Sight {
            pages: 0..=0,
            size: Size::Wide(140),
            limit: 16_384,
        };
        w.act(|l| l.pages_in_view(Some(sight), now));
        w.library.next_change_ms()
    };
    assert_eq!(see(NOW), Some(NOW + 150));
    assert_eq!(see(NOW + 150), None);
}

#[test]
fn a_page_shown_alone_stays_in_the_note() {
    let mut w = open(many(12));
    assert_eq!(shown(&w).alone(), None);
    w.library.show_alone(8);
    assert_eq!(shown(&w).alone(), Some(8));
    w.library.step_alone(Step::Next);
    assert_eq!(shown(&w).alone(), Some(9));
    w.library.show_alone(40);
    assert_eq!(shown(&w).alone(), Some(11));
    reload(&mut w);
    w.reads(Ok(many(3)));
    assert_eq!(shown(&w).alone(), Some(2));
    w.library.step_alone(Step::Previous);
    assert_eq!(shown(&w).alone(), Some(1));
    reload(&mut w);
    w.reads(Ok(many(0)));
    assert_eq!(shown(&w).alone(), None);
    w.library.show_alone(0);
    assert_eq!(shown(&w).alone(), None, "there is no page");
}

#[test]
fn the_large_view_ends_with_its_note() {
    let mut w = open(many(3));
    w.library.show_alone(1);
    w.library.end_alone();
    assert_eq!(shown(&w).alone(), None);
    w.library.show_alone(1);
    w.click("List.note");
    assert_eq!(shown(&w).alone(), None);
}

// Seen

/// The notes that were marked since the last look.
fn marked(w: &mut Window) -> Vec<String> {
    let mut asked = w.asked();
    asked.retain(|line| line.starts_with("seen"));
    asked
}

#[test]
fn its_text_counts_as_seen_after_a_second_on_the_screen() {
    let mut w = open(plan(&["One"]));
    w.act(|l| l.note_on_screen(true, NOW));
    w.act(|l| l.tick(NOW + 999));
    assert_eq!(marked(&mut w), [""; 0]);
    assert_eq!(w.library.next_change_ms(), Some(NOW + 1_000));
    w.act(|l| l.tick(NOW + 1_000));
    assert_eq!(marked(&mut w), ["seen k1"]);
    // The same text again, and then more of it.
    let later = NOW + MINUTE;
    for (texts, seen) in [(["One"].as_slice(), 0), (&["One", "Two"], 1)] {
        reload(&mut w);
        w.reads(Ok(plan(texts)));
        w.act(|l| l.note_on_screen(true, later));
        w.act(|l| l.tick(later + 1_000));
        assert_eq!(marked(&mut w).len(), seen, "{texts:?}");
    }
}

/// Its pages are still drawn, and there is no room for the text.
#[test]
fn the_second_waits_while_nothing_of_the_note_is_on_the_screen() {
    let mut w = open(plan(&["One"]));
    w.act(|l| l.note_on_screen(false, NOW));
    assert_eq!(w.library.next_change_ms(), None);
    w.act(|l| l.note_on_screen(true, NOW));
    w.act(|l| l.note_on_screen(false, NOW + 600));
    assert_eq!(w.library.next_change_ms(), None);
    w.act(|l| l.tick(NOW + 5_000));
    assert_eq!(marked(&mut w), [""; 0]);
    w.act(|l| l.note_on_screen(true, NOW + 5_000));
    assert_eq!(w.library.next_change_ms(), Some(NOW + 5_400));
    // A frame can be drawn while the window is hidden.
    w.act(|l| l.visible(false, NOW + 5_000));
    w.act(|l| l.note_on_screen(true, NOW + 5_050));
    w.act(|l| l.visible(true, NOW + 5_100));
    assert_eq!(w.library.next_change_ms(), Some(NOW + 5_500));
    // A window that comes back does not start it while the note is hidden.
    w.act(|l| l.note_on_screen(false, NOW + 5_100));
    w.act(|l| l.visible(false, NOW + 5_100));
    w.act(|l| l.visible(true, NOW + 5_200));
    assert_eq!(w.library.next_change_ms(), None);
}

#[test]
fn a_note_that_the_store_does_not_know_is_not_seen() {
    let mut view = pending(many(1));
    view.key = None;
    let mut w = open(view);
    w.act(|l| l.note_on_screen(true, NOW));
    w.act(|l| l.tick(NOW + MINUTE));
    assert_eq!(marked(&mut w), [""; 0]);
    // It has the same text, but the store knows it now.
    reload(&mut w);
    w.reads(Ok(pending(many(1))));
    w.act(|l| l.note_on_screen(true, NOW + MINUTE));
    w.act(|l| l.tick(NOW + MINUTE + 1_000));
    assert!(marked(&mut w) == ["seen k1"]);
}

// The end of a note

#[test]
fn a_note_that_is_closed_takes_everything_with_it() {
    let mut w = open(many(3));
    see(&mut w, 0..=0, NOW);
    reload_waits(&mut w);
    w.act(|l| l.close_note());
    assert_eq!(w.of_note(), [format!("close {PLAN}")]);
    assert!(w.library.note().is_none());
    w.reads(Ok(plan(&["late"])));
    while let Some(command) = w.held_note.pop() {
        let next = w.answer(command);
        w.run(next);
    }
    assert!(w.library.note().is_none());
    assert!(w.library.take_picture().is_none());
    assert_eq!(w.of_note(), [""; 0]);
    assert_eq!(w.asked(), [""; 0]);
}

/// Without a look at what was asked for.
fn reload_waits(w: &mut Window) {
    w.of_note();
    w.act(|l| l.notes_changed(&changed(PLAN)));
    w.of_note();
    w.asked();
}

#[test]
fn the_note_before_is_closed_first() {
    let mut w = open(many(3));
    w.click("List.note");
    assert_eq!(
        w.of_note(),
        [format!("close {PLAN}"), format!("open {LIST}")]
    );
    w.reads(Ok(note_view(LIST, &["Milk"])));
    assert_eq!(texts(&w), ["Milk"]);
}

/// The answer for the opening of before has nothing to do with the new one, also of the same note.
#[test]
fn a_late_answer_does_not_get_into_the_next_opening() {
    for next in [LIST, PLAN] {
        let mut w = opening();
        w.act(|l| l.open_note(next, None));
        assert_eq!(
            w.of_note(),
            [format!("close {PLAN}"), format!("open {next}")]
        );
        w.reads(Ok(plan(&["late"])));
        assert!(shown(&w).is_opening(), "{next}");
        w.reads(Ok(note_view(next, &["now"])));
        assert_eq!(texts(&w), ["now"], "{next}");
    }
}

#[test]
fn a_late_page_does_not_get_into_the_next_note() {
    let mut w = open(many(3));
    see(&mut w, 0..=0, NOW);
    w.click("List.note");
    let late = std::mem::take(&mut w.held_note);
    let (reads, pages): (Vec<_>, Vec<_>) = late
        .into_iter()
        .partition(|command| matches!(command, Command::OpenNote(_)));
    w.held_note = reads;
    w.reads(Ok(note_view(LIST, &["Milk", "Bread", "Salt"])));
    see(&mut w, 0..=0, NOW);
    w.held_note.clear();
    for command in pages {
        let next = w.answer(command);
        w.run(next);
    }
    see(&mut w, 0..=0, NOW);
    assert!(matches!(shown(&w).images().look(0), Look::Waits));
    assert!(w.held_note.is_empty(), "nothing is made of it");
}

#[test]
fn another_account_closes_it_at_once() {
    let mut w = open(many(3));
    settle(&mut w, 0);
    w.act(|l| l.notes_changed(&changed(PLAN)));
    w.of_note();
    w.leave_for("somebody else");
    assert!(w.library.note().is_none());
    assert_eq!(w.of_note(), [format!("close {PLAN}")]);
    w.reads(Ok(many(3)));
    assert!(w.library.note().is_none());
}

#[test]
fn a_window_that_closes_closes_its_note() {
    let w = open(many(3));
    let (_, commands) = w.library.close();
    let closes = |command: &Command| matches!(command, Command::CloseNote { path } if path == PLAN);
    assert_eq!(commands.iter().filter(|one| closes(one)).count(), 1);
}

// A rename

const NEXT: &str = "NOTE/Note/Work/Next.note";

fn rename(w: &mut Window) {
    let change = Change {
        from: PLAN.to_owned(),
        to: Some(NEXT.to_owned()),
    };
    w.act(|l| l.follow(&change));
}

#[test]
fn a_renamed_note_stays_as_it_is() {
    let mut w = open(many(12));
    settle(&mut w, 0);
    w.library.show_alone(1);
    rename(&mut w);
    assert_eq!(w.of_note(), [""; 0], "it is read already");
    assert_eq!(texts(&w).len(), 12);
    assert_eq!(shown(&w).alone(), Some(1));
    assert!(matches!(shown(&w).images().look(0), Look::Shown(_)));
    // The server has its pages at the new path.
    see(&mut w, 9..=9, NOW);
    assert_eq!(w.of_note()[1], format!("page 9 of {NEXT}"));
    // The text is still where it was, until the store has it at the new path.
    w.act(|l| l.notes_changed(&changed(PLAN)));
    assert_eq!(w.of_note(), [format!("open {NEXT} stored at {PLAN}")]);
    w.reads(Ok(many(12)));
    w.notes[0] = note("Plan", NEXT, NOW - MINUTE);
    w.act(|l| l.notes_changed(&changed(NEXT)));
    assert_eq!(w.of_note(), [format!("open {NEXT} stored at {PLAN}")]);
    assert_eq!(closing(&mut w), both());
}

/// What the core is told when the note closes.
fn closing(w: &mut Window) -> Vec<String> {
    w.of_note();
    w.act(|l| l.close_note());
    let mut closed = w.of_note();
    closed.sort();
    closed
}

/// The core has a review for each path that it was asked for.
fn both() -> [String; 2] {
    [format!("close {NEXT}"), format!("close {PLAN}")]
}

/// It is not read at its new path before it closes, but its pages are asked for there.
#[test]
fn the_pages_of_a_renamed_note_end_with_it() {
    let mut w = open(many(12));
    settle(&mut w, 0);
    rename(&mut w);
    // All that is near is there already.
    see(&mut w, 0..=0, NOW);
    assert_eq!(w.of_note(), [""; 0]);
    see(&mut w, 9..=9, NOW);
    let asked = w.of_note();
    // The core hears first that it is the same note.
    assert_eq!(asked[0], format!("renamed {PLAN} to {NEXT}"));
    assert_eq!(asked[1], format!("page 9 of {NEXT}"));
    see(&mut w, 2..=2, NOW);
    let asked = w.of_note();
    assert!(asked.iter().all(|line| !line.starts_with("renamed")));
    assert_eq!(closing(&mut w), both());
}

/// The core has the count of before at the old path, and says that there is no page after it.
#[test]
fn a_note_that_is_renamed_back_takes_its_page_count_along() {
    let mut w = open(many(12));
    settle(&mut w, 0);
    rename(&mut w);
    w.act(|l| l.notes_changed(&changed(PLAN)));
    w.reads(Ok(note_view(NEXT, &["text"; 13])));
    see(&mut w, 12..=12, NOW);
    let asked = w.of_note();
    assert!(asked.contains(&format!("page 12 of {NEXT}")));
    assert!(asked.iter().all(|line| !line.starts_with("renamed")));
    w.act(|l| {
        l.follow(&Change {
            from: NEXT.to_owned(),
            to: Some(PLAN.to_owned()),
        })
    });
    see(&mut w, 6..=6, NOW);
    let asked = w.of_note();
    assert_eq!(asked[0], format!("renamed {NEXT} to {PLAN}"));
    see(&mut w, 2..=2, NOW);
    let asked = w.of_note();
    assert!(asked.iter().all(|line| !line.starts_with("renamed")));
    assert_eq!(closing(&mut w), both());
}

#[test]
fn a_note_that_was_renamed_while_it_was_read_is_read_at_its_new_path() {
    let mut w = opening();
    rename(&mut w);
    w.reads(Err(NOTE_GONE));
    assert!(shown(&w).is_opening());
    assert_eq!(w.of_note(), [format!("open {NEXT} stored at {PLAN}")]);
    assert_eq!(w.note(), Some(NEXT), "the new name counts");
    w.reads(Ok(note_view(NEXT, &["One"])));
    assert_eq!(texts(&w), ["One"]);
}

/// It was renamed here and on the Supernote.
#[test]
fn a_name_from_here_that_the_server_does_not_know_goes() {
    let mut w = open(many(1));
    rename(&mut w);
    w.act(|l| l.notes_changed(&changed(NEXT)));
    w.of_note();
    w.notes[0] = note("Plan", "NOTE/Note/Work/Third.note", NOW - MINUTE);
    w.reads(Err(NOTE_GONE));
    // The lists were asked, and they know where it is.
    assert_eq!(w.note(), Some("NOTE/Note/Work/Third.note"));
    assert_eq!(w.of_note(), ["open NOTE/Note/Work/Third.note"]);
    w.reads(Err(NOTE_GONE));
    assert_eq!(w.of_note(), [""; 0], "it does not ask again and again");
}

#[test]
fn a_note_that_is_gone_stays_and_says_so() {
    let mut w = open(many(1));
    reload(&mut w);
    w.reads(Err(NOTE_GONE));
    assert_eq!(texts(&w), ["text"]);
    let line = shown(&w).line(None).unwrap();
    assert_eq!(line, format!("This view is not up to date. {NOTE_GONE}"));
    assert_eq!(w.of_note(), [""; 0]);
}

// Its place, its title and saving

#[test]
fn a_hit_is_shown_once() {
    let hit = |page: &str, block: &str| Block {
        page: page.to_owned(),
        block: block.to_owned(),
    };
    let cases = [
        (hit("P1", "b1"), Some((1, Some(0)))),
        (hit("P1", "gone"), Some((1, None))),
        (hit("P7", "b1"), None),
    ];
    for (hit, wanted) in cases {
        let mut w = Window::ready();
        w.holding_note = true;
        w.act(|l| l.open_note(PLAN, Some(hit)));
        w.reads(Err(CUT));
        assert_eq!(w.library.take_target(), None);
        w.act(|l| l.read_note_again());
        w.reads(Ok(plan(&["One", "Two"])));
        let target = w.library.take_target();
        assert_eq!(target.map(|target| (target.page, target.block)), wanted);
        assert_eq!(w.library.take_target(), None);
        reload_waits(&mut w);
        w.reads(Ok(plan(&["One", "Two"])));
        assert_eq!(w.library.take_target(), None);
    }
}

#[test]
fn its_title_is_the_one_of_the_store_until_it_is_renamed() {
    let mut w = opening();
    assert_eq!(w.library.note_title().as_deref(), Some("Plan"));
    let mut view = many(1);
    view.title = "The big\nplan".to_owned();
    w.reads(Ok(view));
    assert_eq!(w.library.note_title().as_deref(), Some("The big plan"));
    rename(&mut w);
    assert_eq!(w.library.note_title().as_deref(), Some("Next"));
}

#[test]
fn a_note_with_text_can_be_saved() {
    let mut w = opening();
    let saves = |w: &Window| w.library.note_to_save().map(|item| item.path);
    assert_eq!(saves(&w), None);
    w.reads(Ok(pending(many(2))));
    assert_eq!(saves(&w), None);
    reload(&mut w);
    w.reads(Ok(plan(&["  \n ", ""])));
    assert_eq!(saves(&w), None);
    reload(&mut w);
    w.reads(Ok(plan(&["", "Two"])));
    assert_eq!(saves(&w).as_deref(), Some(PLAN));
    // It is on with the large view, off while a save runs, and for a note without a text.
    w.library.show_alone(0);
    assert!(saves(&w).is_some());
    w.library.saves(true);
    assert_eq!(saves(&w), None);
    w.library.saves(false);
    rename(&mut w);
    assert_eq!(saves(&w).as_deref(), Some(NEXT));
    w.act(|l| l.close_note());
    assert_eq!(saves(&w), None);
}

#[test]
fn nothing_of_a_note_is_in_debug() {
    let mut w = open(plan(&["Dear diary"]));
    see(&mut w, 0..=0, NOW);
    let read = NoteRead::new(plan(&["Dear diary"]));
    let held = &w.held_note;
    let all = format!(
        "{:?} {read:?} {:?} {:?} {held:?}",
        w.library,
        read.pages(),
        shown(&w)
    );
    for private in ["Dear", "diary"] {
        assert!(!all.contains(private), "{private}");
    }
}

/// The lists say where the store has the text, and they come after the rename.
#[test]
fn a_note_that_was_renamed_before_the_lists_were_read() {
    let mut w = Window::new();
    let (library, first) = Library::new(Memory::default(), Some(ACCOUNT), true);
    w.library = library;
    w.holding_note = true;
    w.act(|l| l.open_note(PLAN, None));
    rename(&mut w);
    w.reads(Ok(plan(&["One"])));
    w.of_note();
    w.act(|l| l.notes_changed(&changed(PLAN)));
    let wanted = format!("open {NEXT} stored at {PLAN}");
    assert_eq!(w.of_note(), [&*wanted]);
    // The lists know it too.
    w.run(first);
    assert_eq!(w.note(), Some(NEXT));
    w.reads(Ok(plan(&["One"])));
    w.act(|l| l.notes_changed(&changed(PLAN)));
    assert_eq!(w.of_note(), [wanted]);
}

// Its text to read, and what a search found in it

#[test]
fn the_blocks_of_a_page_are_one_text() {
    let mut view = many(1);
    let id = |id: &str, text: &str| BlockView {
        id: id.to_owned(),
        text: text.to_owned(),
    };
    view.pages[0].blocks = vec![id("a", "# One"), id("b", " \n"), id("c", "Two **beds**")];
    let read = NoteRead::new(view);
    let page = &read.pages()[0];
    assert_eq!(page.doc(false).text(), "One\n\nTwo beds");
    assert_eq!(page.doc(true).text(), "# One\n\nTwo **beds**");
    let blocks: Vec<_> = page.blocks().collect();
    assert_eq!(blocks, [("a", "# One"), ("c", "Two **beds**")]);
}

#[test]
fn a_very_long_page_shows_its_start_and_says_so() {
    let long = "\u{fc}ber ".repeat(LONGEST / 5);
    let read = NoteRead::new(plan(&[&long, "short"]));
    let [page, short] = read.pages() else {
        panic!("two pages");
    };
    assert_eq!(
        page.line(),
        Some("This page is very long. Only its start is shown here.")
    );
    let shown = page.doc(true).text().len();
    assert!(shown <= LONGEST && shown > LONGEST - 4);
    assert_eq!(page.blocks().count(), 1);
    assert_eq!(short.line(), None);
    // What the OCR did not read is said first.
    let mut view = plan(&[&long]);
    view.pages[0].state = PageState::Truncated;
    let read = NoteRead::new(view);
    assert_eq!(
        read.pages()[0].line(),
        Some("The text of this page was cut short.")
    );
}

/// The pieces and the words that are marked in the text to read or in the Markdown.
fn found(w: &Window, raw: bool) -> (Vec<String>, Vec<String>) {
    let note = shown(w);
    let found = note.found().expect("something found");
    let doc = note.text().unwrap().pages()[found.page].doc(raw);
    let marked = found.marked(raw);
    let text = |at: &std::ops::Range<usize>| doc.text()[at.clone()].to_owned();
    let pieces = marked
        .pieces
        .iter()
        .map(|piece| text(&doc.pieces()[*piece].text));
    (pieces.collect(), marked.words.iter().map(text).collect())
}

/// Opens the first page at its only block, after a search.
fn open_hit(query: &str, text: &str) -> Window {
    let mut w = Window::ready();
    w.library.search_for(query);
    w.holding_note = true;
    let hit = Block {
        page: "P0".to_owned(),
        block: "b0".to_owned(),
    };
    w.act(|l| l.open_note(PLAN, Some(hit)));
    w.reads(Ok(plan(&[text])));
    w.of_note();
    w
}

#[test]
fn a_hit_marks_its_part_of_the_text() {
    const TABLE: &str = "|Bed|Plant|\n|-|-|\n|North|Beans|\n|South|Tomatoes|\n|Fence|beans, bean|";
    for (query, text, pieces, words) in [
        (
            "BEANS x",
            TABLE,
            vec!["North\tBeans", "Fence\tbeans, bean"],
            vec!["Beans", "beans"],
        ),
        ("two", "- one\n- **two**\n- three", vec!["two"], vec!["two"]),
        (
            "two",
            "```\none\nlet two;\n```",
            vec!["let two;"],
            vec!["two"],
        ),
        // The words of a paragraph can stand in another one of its block.
        ("two", "# One\n\ntwo", vec!["One", "two"], vec!["two"]),
        ("two", "a one\\\ntwo", vec!["a one\ntwo"], vec!["two"]),
        // A word over two styles is one word.
        (
            "gem\u{fc}se",
            "- Ge**mu\u{308}se**\n- b",
            vec!["Gemu\u{308}se"],
            vec!["Gemu\u{308}se"],
        ),
        // The words are not there any more.
        ("four", "- one\n- two", vec!["one", "two"], vec![]),
    ] {
        let w = open_hit(query, text);
        assert_eq!(
            found(&w, false),
            (
                pieces.iter().map(|one| (*one).to_owned()).collect(),
                words.iter().map(|one| (*one).to_owned()).collect()
            ),
            "{query} in {text}"
        );
        let (_, raw_words) = found(&w, true);
        assert_eq!(
            raw_words.is_empty(),
            words.is_empty() || text.contains("Ge**"),
            "{text}"
        );
    }
    let w = open_hit("beans", TABLE);
    assert_eq!(found(&w, true).0, ["|North|Beans|", "|Fence|beans, bean|"]);
}

#[test]
fn a_mark_stays_with_another_text_until_a_click() {
    let mut w = open_hit("beans", "- one\n- beans");
    reload(&mut w);
    w.reads(Ok(plan(&["- beans\n- one\n- beans"])));
    assert_eq!(found(&w, false).0, ["beans", "beans"]);
    // The block is gone, and is there again.
    reload(&mut w);
    w.reads(Ok(plan(&[""])));
    assert!(shown(&w).found().is_none());
    reload(&mut w);
    w.reads(Ok(plan(&["beans"])));
    assert_eq!(found(&w, false).0, ["beans"]);
    w.library.forget_found();
    assert!(shown(&w).found().is_none());
    reload(&mut w);
    w.reads(Ok(plan(&["beans and more"])));
    assert!(shown(&w).found().is_none());
}

#[test]
fn a_note_that_was_not_found_by_its_text_has_no_mark() {
    let mut w = Window::ready();
    w.library.search_for("text");
    w.act(|l| l.open_note(PLAN, None));
    assert!(shown(&w).found().is_none());
}

/// The search for the marks runs where the window is drawn.
#[test]
fn a_hit_in_a_very_long_block_is_found_at_once() {
    let long = format!("- {}", "one two\n- ".repeat(LONGEST / 12));
    let w = open_hit("two", &long);
    let (pieces, words) = found(&w, false);
    assert!(pieces.len() == words.len() && pieces.len() > 1_000 && pieces.len() < 20_000);
}
