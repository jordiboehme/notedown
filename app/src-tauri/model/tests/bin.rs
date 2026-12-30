//! The recycle bin: its pages, a restore and Empty.

mod common;

use common::both::Both;
use common::office::*;
use common::window::{SILENT, Window};
use notedown_app_core::library::{JobState, LibraryError, LibraryState, RecycleItem, RecyclePage};
use notedown_app_core::rest::RestError;
use notedown_app_model::actions::Action;
use notedown_app_model::bin::BinPage;
use notedown_app_model::file_command::FileCommand;
use notedown_app_model::jobs::{AskChoice, JobAction};
use notedown_app_model::names::{ANOTHER, OWN_FOLDER};
use notedown_app_model::place::At;
use notedown_app_model::rows::RowId;
use notedown_app_model::sort::Column;
use notedown_app_model::work::Heard;

const NONE: [&str; 0] = [];

/// Items that were deleted at the times `numbers`: "INBOX/12.pdf".
fn items(numbers: impl IntoIterator<Item = i64>) -> Vec<RecycleItem> {
    let path = |n| format!("INBOX/{n}.pdf");
    numbers.into_iter().map(|n| deleted(&path(n), n)).collect()
}

fn key(n: i64) -> String {
    format!("{n}/INBOX/{n}.pdf")
}

fn silent() -> LibraryError {
    LibraryError::Rest(RestError::Failed(SILENT.to_owned()))
}

// The list.

#[test]
fn l76_when_the_bin_is_listed() {
    let mut b = Both::new();
    b.recycle();
    assert_eq!(b.asked(), NONE, "nobody looks at it");
    b.w.act(|l| l.show(At::Bin));
    assert_eq!(b.w.instead().as_deref(), Some("Loading..."));
    b.tell();
    b.tell();
    assert_eq!(b.asked(), ["bin first"]);
    b.page(&items([2, 1]), None);
    assert_eq!(b.w.names(), ["2.pdf", "1.pdf"]);
    b.recycle();
    assert_eq!(b.asked(), ["bin first"]);
    b.page(&items([3, 2, 1]), None);
    assert_eq!(b.w.names(), ["3.pdf", "2.pdf", "1.pdf"]);
    // Away and back.
    b.w.act(|l| l.show(At::All));
    b.recycle();
    assert_eq!(b.asked(), NONE);
    b.w.act(|l| l.show(At::Bin));
    b.tell();
    assert_eq!(
        b.w.names(),
        ["3.pdf", "2.pdf", "1.pdf"],
        "until the page comes"
    );
    assert_eq!(b.asked(), ["bin first"]);
    b.page(&[], None);
    assert_eq!(b.w.instead().as_deref(), Some("The recycle bin is empty."));
}

#[test]
fn it_waits_for_the_library() {
    let mut b = Both {
        w: Window::new(),
        ..Both::new()
    };
    b.w.act(|l| l.show(At::Bin));
    b.tell();
    assert_eq!(b.asked(), NONE);
    b.w.bind(false);
    b.tell();
    assert_eq!(b.asked(), ["bin first"]);
    b.page(&items([1]), None);
    // The server was away: the pages can be old.
    b.w.state(LibraryState::Unreachable);
    b.tell();
    b.w.state(LibraryState::Ready);
    b.tell();
    assert_eq!(b.asked(), ["bin first"]);
}

#[test]
fn l76_the_next_page_comes_near_the_end() {
    let mut b = Both::in_bin();
    b.page(&items((201..=400).rev()), Some("n1"));
    assert_eq!(b.asked(), NONE, "the end is far");
    b.w.scroll(150.0 * 24.0);
    b.tell();
    b.tell();
    assert_eq!(b.asked(), ["bin n1"], "once");
    // Something was deleted meanwhile, so the pages overlap.
    b.page(&items((1..=202).rev()), None);
    let names = b.w.names();
    assert_eq!(names.len(), 400);
    assert_eq!(
        names[198..202],
        ["202.pdf", "201.pdf", "200.pdf", "199.pdf"]
    );
    b.w.scroll(1e9);
    b.tell();
    assert_eq!(b.asked(), NONE);
}

/// Sorted by something else, the whole bin is needed.
#[test]
fn l76_a_click_on_a_head_loads_all_pages() {
    let mut b = Both::in_bin();
    b.page(&items((300..=500).rev()), Some("n1"));
    b.w.act(|l| l.sort_by(Column::Name));
    b.tell();
    assert_eq!(b.asked(), ["bin n1"]);
    b.page(&items((200..300).rev()), Some("n2"));
    assert_eq!(b.asked(), ["bin n2"]);
    b.page(&items((100..200).rev()), None);
    assert_eq!(b.asked(), NONE);
    assert_eq!(b.w.names()[..2], ["100.pdf", "101.pdf"]);
}

#[test]
fn a_page_of_before_is_dropped() {
    let mut b = Both::in_bin();
    let old = b.bin_ask();
    b.recycle();
    b.page(&items([2]), None);
    b.page_for(old, &items([1]), None);
    assert_eq!(b.w.names(), ["2.pdf"]);
    // A next page after the first one was asked for again.
    let mut b = Both::in_bin();
    b.page(&items([3]), Some("n1"));
    assert_eq!(b.asked(), ["bin n1"]);
    let old = b.bin_ask();
    b.recycle();
    b.page(&items([4]), None);
    b.page_for(old, &items([1]), None);
    assert_eq!(b.w.names(), ["4.pdf"]);
}

#[test]
fn l76_an_error_keeps_the_rows_and_asks_nothing_by_itself() {
    let text = silent().to_string();
    let mut b = Both::in_bin();
    b.page_fails(silent());
    assert_eq!(b.w.library.list().error.as_deref(), Some(text.as_str()));
    assert_eq!(b.w.instead(), None);
    b.w.act(|l| l.try_again());
    b.tell();
    assert_eq!(b.asked(), ["bin first"]);
    assert_eq!(b.w.library.list().error, None);
    b.page(&items([3]), Some("n1"));
    assert_eq!(b.asked(), ["bin n1"]);
    b.page_fails(silent());
    b.w.scroll(1.0);
    b.tell();
    assert_eq!(b.asked(), NONE);
    assert_eq!(b.w.names(), ["3.pdf"]);
    assert!(b.w.library.list().error.is_some());
    // A new event is a reason.
    b.recycle();
    assert_eq!(b.asked(), ["bin first"]);
    b.page(&items([3]), None);
    assert_eq!(b.w.library.list().error, None);
    // The library bound again while it ran: a new first page comes with that.
    b.recycle();
    b.page_fails(LibraryError::Changed);
    assert_eq!(b.w.library.list().error, None);
}

#[test]
fn a_new_binding_lists_it_anew() {
    for leave in [false, true] {
        let mut b = Both::with(&items([1]));
        b.recycle();
        b.asked();
        b.relist(leave);
        assert_eq!(b.asked(), ["bin first"]);
        assert_eq!(b.w.names(), NONE);
        // The page of before.
        b.page(&items([1]), None);
        assert_eq!(b.w.names(), NONE);
        b.page(&items([2]), None);
        assert_eq!(b.w.names(), ["2.pdf"]);
    }
}

/// The two hear of it one after the other. In between the window must not get the bin of before.
#[test]
fn another_account_shows_nothing_of_the_old_bin() {
    let mut b = Both::with(&items([1]));
    b.o.act(|w| w.delete(&item("INBOX/a.pdf")));
    b.w.leave_for("somebody else");
    b.answer(done(9, None), None);
    b.tell();
    assert_eq!(b.w.names(), NONE);
    assert_eq!(b.asked(), NONE);
    let asked = b.o.binds(2, true, "somebody else");
    assert_eq!(asked, NONE);
    b.tell();
    assert_eq!(b.asked(), ["bin first"]);
    assert_eq!(b.w.names(), NONE);
}

/// A window that opens again shows what is loaded, and asks anew.
#[test]
fn the_bin_outlives_the_window() {
    let mut b = Both::with(&items([1]));
    let _ = b.o.work.tell(None);
    b.recycle_without_window();
    b.w = Window::ready();
    b.w.act(|l| l.show(At::Bin));
    b.tell();
    assert_eq!(b.w.names(), ["1.pdf"]);
    assert_eq!(b.asked(), ["bin first"]);
}

impl Both {
    fn recycle_without_window(&mut self) {
        let now = self.o.now;
        let asked = self.o.act(|w| w.heard(Heard::Recycle, now));
        assert_eq!(asked, NONE);
    }
}

// Restore.

/// The menu entry of the picked row.
fn can_restore(b: &mut Both, n: i64) -> bool {
    b.w.act(|l| l.right_click(&RowId::Bin(key(n))));
    let menu = b.w.library.row_menu().unwrap();
    assert_eq!(menu.item, None);
    let menu = menu.items;
    assert_eq!((menu.len(), menu[0].action), (1, Action::Restore));
    let can = menu[0].enabled;
    assert_eq!(b.w.library.can().contains(&Action::Restore), can);
    can
}

#[test]
fn l77_a_restore() {
    let mut b = Both::with(&items([2, 1]));
    assert!(can_restore(&mut b, 1));
    b.act(|w| w.restore(&key(1)));
    b.act(|w| w.restore(&key(1)));
    b.act(|w| w.restore("no key"));
    assert_eq!(b.asked(), ["restore 1/INBOX/1.pdf"]);
    assert!(b.o.work.bin.restoring(&key(1)).unwrap().is_busy());
    assert!(!can_restore(&mut b, 1) && can_restore(&mut b, 2));
    // Several at once.
    b.act(|w| w.restore(&key(2)));
    assert_eq!(b.asked(), ["restore 2/INBOX/2.pdf"]);
    b.ends(done(1, Some("INBOX/1.pdf")), None);
    assert!(b.o.work.bin.restoring(&key(1)).is_none());
    assert_eq!(b.asked(), ["bin first"]);
    // It did not work: the bin can be another one.
    b.ends(failed(change(2, JobState::Failed), "gone"), None);
    assert_eq!(b.asked(), ["bin first"]);
    assert!(b.o.work.bin.restoring(&key(2)).is_none());
    // The call did not work.
    b.act(|w| w.restore(&key(2)));
    b.asked();
    let ask = b.o.change();
    let now = b.o.now;
    b.act(|w| w.changed(ask, Err("no".to_owned()), now));
    assert_eq!(b.asked(), ["bin first"]);
    assert_eq!(b.w.library.notice(), Some("no"));
    assert!(can_restore(&mut b, 2));
}

/// The item 1, whose place is taken.
fn asking() -> Both {
    let mut b = Both::with(&items([2, 1]));
    b.act(|w| w.restore(&key(1)));
    b.asked();
    b.ends(taken(), None);
    b
}

fn taken() -> notedown_app_core::library::Job {
    clash(change(1, JobState::Asking), false)
}

fn type_name(b: &mut Both, name: &str) {
    let restoring = b.o.work.bin.restoring(&key(1)).unwrap();
    name.clone_into(&mut restoring.field.as_mut().unwrap().text);
}

fn text(b: &mut Both) -> String {
    b.o.work.bin.restoring(&key(1)).unwrap().text.clone()
}

#[test]
fn l78_a_taken_place_asks_for_a_name() {
    let mut b = asking();
    assert_eq!(b.o.work.bin.asked_by(1), Some(&*key(1)));
    assert!(b.o.row(1).unwrap().asks_name);
    let restoring = b.o.work.bin.restoring(&key(1)).unwrap();
    assert_eq!(restoring.text, "There is already a.pdf here.");
    let field = restoring.field.as_mut().unwrap();
    assert_eq!(field.text, "a.pdf", "the taken name");
    assert_eq!(field.take_selection(), Some(0..1));
    // It lives in the model, so a row that comes back does not take the focus again.
    let field = b.o.work.bin.restoring(&key(1)).unwrap().field.as_mut();
    assert_eq!(field.unwrap().take_selection(), None);
    // Refused without a call.
    b.act(|w| w.name_restored(&key(1)));
    assert_eq!(text(&mut b), ANOTHER);
    type_name(&mut b, "x/y.pdf");
    b.act(|w| w.name_restored(&key(1)));
    assert_eq!(text(&mut b), OWN_FOLDER);
    assert_eq!(b.asked(), NONE);
    // Taken again: what was typed stays.
    type_name(&mut b, " b.pdf ");
    b.act(|w| w.name_restored(&key(1)));
    assert_eq!(b.asked(), ["restore 1/INBOX/1.pdf to INBOX/b.pdf"]);
    assert!(b.o.work.bin.restoring(&key(1)).unwrap().is_busy());
    assert_eq!(b.o.work.bin.asked_by(1), None);
    b.act(|w| w.name_restored(&key(1)));
    assert_eq!(b.asked(), NONE, "a double click");
    b.ends(taken(), None);
    let restoring = b.o.work.bin.restoring(&key(1)).unwrap();
    assert_eq!(restoring.field.as_ref().unwrap().text, " b.pdf ");
    type_name(&mut b, "c.pdf");
    b.act(|w| w.name_restored(&key(1)));
    b.ends(done(1, Some("INBOX/c.pdf")), None);
    assert!(b.o.work.bin.restoring(&key(1)).is_none());
}

#[test]
fn l78_cancel_ends_the_restore() {
    // In the row of the bin.
    let mut b = asking();
    b.act(|w| w.cancel_restore(&key(1)));
    assert_eq!(b.asked(), ["cancel 1"]);
    assert!(b.o.work.bin.restoring(&key(1)).is_none());
    b.act(|w| w.cancel_restore(&key(1)));
    assert_eq!(b.asked(), NONE);
    b.hear(change(1, JobState::Cancelled));
    assert!(can_restore(&mut b, 1));
    // In the row of the job.
    let mut b = asking();
    b.act(|w| w.press(1, JobAction::Cancel, false));
    b.hear(change(1, JobState::Cancelled));
    assert!(b.o.work.bin.restoring(&key(1)).is_none());
    // That end came before the answer that asks.
    let mut b = Both::with(&items([1]));
    b.act(|w| w.restore(&key(1)));
    b.hear(taken());
    b.hear(change(1, JobState::Cancelled));
    b.answer(taken(), None);
    assert!(b.o.work.bin.restoring(&key(1)).is_none());
    assert!(can_restore(&mut b, 1));
}

#[test]
fn a_restore_that_runs_or_asks_does_not_begin_anew() {
    let mut b = asking();
    type_name(&mut b, "b.pdf");
    b.act(|w| w.restore(&key(1)));
    assert_eq!(b.asked(), NONE);
    let field = b.o.work.bin.restoring(&key(1)).unwrap().field.as_ref();
    assert_eq!(field.unwrap().text, "b.pdf");
    // And one that runs cannot be cancelled: the core sent it.
    b.act(|w| w.name_restored(&key(1)));
    b.asked();
    b.act(|w| w.cancel_restore(&key(1)));
    assert_eq!(b.asked(), NONE);
    assert!(b.o.work.bin.restoring(&key(1)).unwrap().is_busy());
}

/// The event says that it asks, and the answer says which item it is.
#[test]
fn a_question_without_its_item_has_no_field_yet() {
    let mut b = Both::with(&items([1]));
    b.act(|w| w.restore(&key(1)));
    b.hear(taken());
    assert_eq!(b.o.work.bin.asked_by(1), None);
    b.answer(taken(), None);
    assert_eq!(b.o.work.bin.asked_by(1), Some(&*key(1)));
}

/// "Undo" is a restore, also when nobody looks at the bin.
#[test]
fn an_undo_can_ask_for_a_name_too() {
    let mut b = Both::new();
    b.act(|w| w.delete(&item("INBOX/1.pdf")));
    b.ends(done(4, None), Some(&key(1)));
    b.act(|w| w.press(4, JobAction::Undo, false));
    assert_eq!(b.asked(), ["delete INBOX/1.pdf", "restore 1/INBOX/1.pdf"]);
    b.ends(taken(), None);
    assert_eq!(b.o.work.bin.asked_by(1), Some(&*key(1)));
    type_name(&mut b, "b.pdf");
    b.act(|w| w.name_restored(&key(1)));
    assert_eq!(b.asked(), ["restore 1/INBOX/1.pdf to INBOX/b.pdf"]);
}

/// The row of the item asks, so the jobs do not ask once more.
#[test]
fn a_restore_asks_in_its_row_or_in_its_job() {
    let mut b = asking();
    let asks = |b: &mut Both| {
        let jobs = &mut b.o.work.jobs;
        let says = jobs.line().is_some();
        assert_eq!(jobs.lines().len(), usize::from(says));
        assert_eq!((jobs.asking().is_some(), jobs.is_open()), (says, says));
        says
    };
    assert!(asks(&mut b));
    assert_eq!(b.o.work.bin.why(), Some("There is already a.pdf here."));
    b.o.work.shows_bin(true);
    assert!(!asks(&mut b));
    let version = b.o.work.jobs.version();
    b.o.work.shows_bin(true);
    assert_eq!(b.o.work.jobs.version(), version, "nothing is built anew");
    b.o.work.shows_bin(false);
    assert!(asks(&mut b));
    // What fails is said, also there.
    b.o.work.shows_bin(true);
    b.hear(failed(change(1, JobState::Failed), "no"));
    assert_eq!(b.o.work.jobs.line().unwrap().text, "no");
}

/// The event of the job comes before the answer that has the name.
#[test]
fn a_restore_asks_nowhere_else_before_its_row_does() {
    let mut b = Both::with(&items([2, 1]));
    b.act(|w| w.restore(&key(1)));
    b.o.work.shows_bin(true);
    b.hear(taken());
    b.o.work.shows_bin(true);
    assert!(b.o.work.jobs.asking().is_none());
}

/// An item that is not in the list has no row that asks.
#[test]
fn a_restore_without_a_row_asks_in_its_job() {
    let mut b = asking();
    b.act(|w| w.restore(&key(2)));
    b.o.work.shows_bin(true);
    assert!(b.o.work.jobs.asking().is_none());
    b.relist(false);
    b.o.work.shows_bin(true);
    assert!(b.o.work.jobs.asking().is_some());
}

#[test]
fn a_restore_outlives_the_bin_but_not_its_account() {
    let mut b = asking();
    type_name(&mut b, "b.pdf");
    b.w.act(|l| l.show(At::All));
    b.tell();
    b.w.act(|l| l.show(At::Bin));
    b.tell();
    let field = b.o.work.bin.restoring(&key(1)).unwrap().field.as_ref();
    assert_eq!(field.unwrap().text, "b.pdf");
    b.act(|w| w.restore(&key(2)));
    let ask = b.o.change();
    b.relist(true);
    assert!(b.o.work.bin.restoring(&key(1)).is_none());
    let (now, job) = (b.o.now, taken());
    let ended = notedown_app_model::file_command::Ended { job, looks: false };
    b.act(|w| w.changed(ask, Ok(ended), now));
    assert!(b.o.work.bin.restoring(&key(2)).is_none());
}

// Empty.

/// The text of the question before Empty.
fn question(b: &Both) -> Option<String> {
    b.question().map(|question| question.text)
}

const ONE: &str = "Delete 1\u{a0}item for good? This cannot be undone.";

#[test]
fn l79_empty_asks_first() {
    let mut b = Both::in_bin();
    b.o.work.ask_empty();
    assert_eq!((question(&b), b.o.work.bin.can_empty()), (None, false));
    b.page(&items([1]), None);
    assert_eq!(question(&b), None, "asked too early");
    b.o.work.ask_empty();
    assert_eq!(question(&b).as_deref(), Some(ONE));
    let many = "Delete 1,200\u{a0}items for good? This cannot be undone.";
    let all = "Delete all items for good? This cannot be undone.";
    for (next, text) in [(None, many), (Some("n1"), all)] {
        b.recycle();
        b.page(&items((1..=1_200).rev()), next);
        b.o.work.ask_empty();
        assert_eq!(question(&b).as_deref(), Some(text));
    }
    let asked = b.question().unwrap();
    assert_eq!(asked.default, AskChoice::Cancel);
    let buttons = [(AskChoice::Yes, "Empty"), (AskChoice::Cancel, "Cancel")];
    assert_eq!(asked.buttons, buttons);
    b.asked();
    for no in [AskChoice::Cancel, AskChoice::No] {
        b.empties(no);
        assert_eq!((b.asked(), question(&b)), (Vec::new(), None));
    }
    b.empties(AskChoice::Yes);
    assert_eq!(b.asked(), ["empty"]);
    // While it runs nothing else can be done with the bin.
    let bin = &b.o.work.bin;
    assert!(bin.is_emptying() && !bin.can_empty());
    b.o.work.ask_empty();
    assert_eq!(question(&b), None);
    assert!(!can_restore(&mut b, 1_200));
    b.act(|w| w.restore(&key(1_200)));
    assert_eq!(b.asked(), NONE);
    b.ends(done(7, None), None);
    assert_eq!(b.asked(), NONE, "the core says that the bin changed");
    assert!(!b.o.work.bin.is_emptying());
}

/// The answer names its question. A click that was on its way when the question ended does nothing.
#[test]
fn an_answer_is_for_the_question_that_was_read() {
    let mut b = Both::with(&items([1]));
    b.o.work.ask_empty();
    let first = b.question().unwrap();
    b.recycle();
    b.page(&items((1..=1_200).rev()), None);
    b.asked();
    b.act(|w| w.answer_empty(&first, AskChoice::Yes));
    b.o.work.ask_empty();
    b.act(|w| w.answer_empty(&first, AskChoice::Yes));
    assert_eq!(b.asked(), NONE);
    assert!(b.question().is_some(), "the one of now is still asked");
    // Twice.
    let now = b.question().unwrap();
    b.act(|w| w.answer_empty(&now, AskChoice::Yes));
    b.act(|w| w.answer_empty(&now, AskChoice::Yes));
    assert_eq!(b.asked(), ["empty"]);
}

#[test]
fn an_empty_that_fails_lists_the_bin_again() {
    for answer in [
        Ok(failed(change(7, JobState::Failed), "no")),
        Ok(change(7, JobState::Cancelled)),
        Err("no".to_owned()),
    ] {
        let mut b = Both::with(&items([1]));
        b.empties(AskChoice::Yes);
        b.asked();
        let (ask, now) = (b.o.change(), b.o.now);
        let ended = |job| notedown_app_model::file_command::Ended { job, looks: false };
        b.act(|w| w.changed(ask, answer.map(ended), now));
        assert_eq!(b.asked(), ["bin first"]);
        assert!(!b.o.work.bin.is_emptying());
    }
}

/// Empty takes all that is in the bin. So it can be asked and answered only while the window shows
/// what that is.
#[test]
fn l79_the_question_goes_when_the_bin_is_another_one() {
    let can = |b: &Both| b.o.work.bin.can_empty();
    let ask = || {
        let mut b = Both::with(&items([1]));
        b.o.work.ask_empty();
        assert!(b.question().is_some());
        b.asked();
        b
    };
    // Something changed. The button is there again with the page.
    let mut b = ask();
    b.recycle();
    assert_eq!((b.question(), can(&b)), (None, false));
    b.page(&items([2, 1]), None);
    assert_eq!((b.question(), can(&b)), (None, true));
    assert_eq!(b.w.library.notice(), None);
    // It changed again, and the page of before comes in the same frame.
    let mut b = ask();
    b.recycle();
    let late = b.bin_ask();
    b.o.act(|w| w.heard(Heard::Recycle, 0));
    let page = RecyclePage {
        items: items([1]),
        next: None,
    };
    let page = BinPage::new(&late, page, &common::places);
    b.o.act(|w| w.bin_listed(late, Ok(page)));
    assert!(!can(&b));
    // The bin is empty, or it cannot be read.
    let mut b = ask();
    b.recycle();
    b.page(&[], None);
    assert!(!can(&b));
    let mut b = ask();
    b.recycle();
    b.page_fails(silent());
    assert!(!can(&b));
    b.recycle();
    b.page(&items([1]), None);
    assert!(can(&b) && b.question().is_none());
    // A later page changes nothing of what the text says, but its failure does.
    let mut b = Both::in_bin();
    b.page(&items([1]), Some("n1"));
    b.o.work.ask_empty();
    b.page_fails(silent());
    assert_eq!((b.question(), can(&b)), (None, false));
    // A new binding.
    for leave in [false, true] {
        let mut b = ask();
        b.relist(leave);
        b.page(&items([1]), None);
        assert_eq!(b.question(), None);
    }
}

/// What is deleted now comes into the bin at a time that nobody knows.
#[test]
fn l79_nothing_is_emptied_while_a_delete_runs() {
    let mut b = Both::with(&items([1]));
    b.o.work.ask_empty();
    b.act(|w| w.delete(&item("INBOX/c.pdf")));
    assert_eq!(b.question(), None);
    b.hear(change(1, JobState::Waiting));
    b.o.work.ask_empty();
    assert_eq!((b.question(), b.o.work.bin.can_empty()), (None, false));
    b.asked();
    // The event about the bin can come late.
    b.ends(done(1, Some("INBOX/c.pdf")), None);
    assert!(!b.o.work.bin.can_empty());
    assert_eq!(b.asked(), ["bin first"]);
    b.page(&items([2, 1]), None);
    assert!(b.o.work.bin.can_empty());
    // One that failed can have come as far as the bin.
    b.act(|w| w.delete(&item("INBOX/c.pdf")));
    b.ends(failed(change(2, JobState::Failed), "no"), None);
    assert!(!b.o.work.bin.can_empty());
    b.page(&items([2, 1]), None);
    assert!(b.o.work.bin.can_empty());
}

/// Without a window nobody lists the bin, so nobody knows whether it is still the same.
#[test]
fn the_question_goes_with_the_bin_on_the_screen() {
    for closes in [true, false] {
        let mut b = Both::with(&items([1]));
        b.o.work.ask_empty();
        if closes {
            let _ = b.o.work.tell(None);
        } else {
            b.w.act(|l| l.show(At::All));
            b.tell();
        }
        assert_eq!((b.question(), b.o.work.bin.can_empty()), (None, false));
    }
}

// Cost and privacy.

#[test]
fn a_frame_with_5_000_items_costs_nothing() {
    let mut b = Both::with(&items((1..=5_000).rev()));
    let read = std::sync::Arc::as_ptr(b.o.work.bin.read().unwrap());
    let start = std::time::Instant::now();
    for _ in 0..1_000 {
        b.tell();
    }
    let most = if cfg!(debug_assertions) { 200 } else { 20 };
    assert!(start.elapsed().as_millis() < most, "{:?}", start.elapsed());
    assert_eq!(std::sync::Arc::as_ptr(b.o.work.bin.read().unwrap()), read);
}

#[test]
fn no_log_has_a_name() {
    let mut b = asking();
    type_name(&mut b, "secret");
    b.act(|w| w.restore(&key(2)));
    b.recycle();
    let is_bin = |command: &FileCommand| matches!(command, FileCommand::ListBin(_));
    assert!(b.o.held.iter().any(is_bin));
    let mut said = format!("{:?} {:?}", b.o.held, b.o.work);
    said += &format!("{:?}", b.o.work.bin);
    said += &format!("{:?}", b.o.work.bin.restoring(&key(1)));
    for word in ["pdf", "INBOX", "secret"] {
        assert!(!said.contains(word), "{word} in {said}");
    }
}

/// While nobody looks at the bin its pages are not asked for, and an old one does not come back.
#[test]
fn a_late_page_of_another_binding_is_not_kept() {
    let mut b = Both::in_bin();
    b.w.act(|l| l.show(At::All));
    b.tell();
    b.relist(false);
    b.page(&items([1]), None);
    assert!(b.o.work.bin.read().is_none());
}

/// A window can open with the bin and be ready at its first frame.
#[test]
fn the_next_window_lists_the_bin_anew() {
    let mut b = Both::with(&items([1]));
    let _ = b.o.work.tell(None);
    b.w = common::window::Window::ready();
    b.w.act(|l| l.show(At::Bin));
    b.tell();
    assert_eq!(b.asked(), ["bin first"]);
    assert_eq!(b.w.names(), ["1.pdf"], "what is known shows meanwhile");
}

/// The core can end a restore that asks, also without an answer.
#[test]
fn a_restore_whose_job_fails_can_begin_again() {
    let mut b = Both::with(&items([1]));
    b.act(|w| w.restore(&key(1)));
    b.asked();
    b.ends(clash(change(7, JobState::Asking), false), None);
    assert!(b.o.work.bin.restoring(&key(1)).is_some());
    b.hear(failed(change(7, JobState::Failed), "The library is away."));
    assert!(b.o.work.bin.restoring(&key(1)).is_none());
    b.act(|w| w.restore(&key(1)));
    assert_eq!(b.asked().len(), 1);
}
