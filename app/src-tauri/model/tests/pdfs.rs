//! "Save as PDF..." from the entry of the menu to its end, with the app and its window.

mod common;

use common::both::Both;
use common::office::done;
use common::window::{ACCOUNT, Window, note_view, pending};
use notedown_app_core::library::LibraryState;
use notedown_app_core::page_image::SAVE_OPEN;
use notedown_app_core::review::pdf::NO_PAGES;
use notedown_app_core::save_markdown::NO_TEXT;
use notedown_app_model::actions::{Action, Item, MenuItem, TWO_NOTES};
use notedown_app_model::file_command::{CHANGED, FileCommand, PdfAsk};
use notedown_app_model::pdfs::{PdfPlace, SAVES};
use notedown_app_model::place::At;

const PLAN: &str = "NOTE/Note/Work/Plan.note";
const TARGET: &str = "/Users/me/Documents/Plan.pdf";
const NEXT: &str = "NOTE/Note/Work/Next.note";

/// The entry in the menu of the row with this name.
fn entry(w: &mut Window, name: &str, action: Action) -> MenuItem {
    let id = w.id(name);
    w.act(|l| l.right_click(&id));
    let menu = w.library.row_menu().unwrap();
    let entry = menu.items.into_iter().find(|item| item.action == action);
    entry.unwrap()
}

fn entry_item(both: &mut Both, name: &str) -> Item {
    let id = both.w.id(name);
    both.w.act(|l| l.right_click(&id));
    both.w.library.row_menu().unwrap().item.unwrap()
}

fn in_all() -> Both {
    let mut both = Both::new();
    both.w.act(|l| l.show(At::All));
    both.w.click("Plan.note");
    both.tell();
    both
}

/// The dialog opens, when it may.
fn asks(both: &mut Both, item: Item) -> Option<PdfPlace> {
    let mut files = Vec::new();
    let place = both.o.work.ask_pdf(item, &mut files);
    both.act(|_| files);
    place
}

fn opens(both: &mut Both) -> PdfPlace {
    let item = both.w.library.note_for_pdf().expect("it is on");
    asks(both, item).expect("it opens")
}

/// The dialog has a place.
fn picks(both: &mut Both, place: PdfPlace) -> Option<PdfAsk> {
    let mut commands = both.o.work.save_pdf(place, TARGET.into());
    both.tell();
    assert!(commands.len() < 2);
    commands.pop().map(|command| match command {
        FileCommand::SavePdf(ask) => ask,
        other => panic!("{other:?}"),
    })
}

fn begins(both: &mut Both) -> PdfAsk {
    let place = opens(both);
    picks(both, place).expect("it begins")
}

fn ends(both: &mut Both, ask: PdfAsk, answer: Result<(), &str>) -> Option<String> {
    both.act(|w| w.pdf_saved(ask, answer.map_err(str::to_owned)));
    says(both)
}

/// What the window says, until it is closed.
fn says(both: &mut Both) -> Option<String> {
    let said = both.w.library.notice().map(str::to_owned);
    both.w.library.dismiss_notice();
    said
}

fn both_entries(both: &mut Both) -> [(bool, Option<&'static str>); 2] {
    [Action::SaveMarkdown, Action::SavePdf].map(|action| {
        let entry = entry(&mut both.w, "Plan.note", action);
        (entry.enabled, entry.why_off)
    })
}

/// The other one saves a text, this one the pages.
#[test]
fn a_note_without_text_can_be_saved_as_a_pdf() {
    let mut both = Both::new();
    let view = pending(note_view(PLAN, &["", ""]));
    both.w.views.insert(PLAN.to_owned(), Ok(view));
    both.w.notes[0].pages_with_text = 0;
    both.w.act(|l| l.notes_changed(&Default::default()));
    both.w.act(|l| l.show(At::All));
    assert_eq!(
        both_entries(&mut both),
        [(false, Some(NO_TEXT)), (true, None)]
    );
    assert!(both.w.library.note_for_pdf().is_none(), "no note is open");
    both.w.click("Plan.note");
    let library = &both.w.library;
    assert!(library.note_to_save().is_none());
    assert_eq!(library.why_not_saved(), Some(NO_TEXT));
    assert_eq!(library.note_for_pdf().unwrap().path, PLAN);
    assert_eq!(library.why_no_pdf(), None);
}

#[test]
fn it_does_not_wait_for_the_text() {
    let mut both = Both::new();
    both.w.act(|l| l.show(At::All));
    both.w.holding_note = true;
    both.w.click("Plan.note");
    assert!(both.w.library.note_for_pdf().is_some());
    // Nobody knows yet whether it has a text.
    let why = both.w.library.why_not_saved();
    assert_eq!(why, Some("The note is not open yet."));
}

#[test]
fn a_note_without_pages_has_nothing_to_save() {
    let mut both = Both::new();
    let view = note_view(PLAN, &[]);
    both.w.views.insert(PLAN.to_owned(), Ok(view));
    both.w.act(|l| l.show(At::All));
    both.w.click("Plan.note");
    assert!(both.w.library.note_for_pdf().is_none());
    assert_eq!(both.w.library.why_no_pdf(), Some(NO_PAGES));
}

#[test]
fn a_note_is_saved_once_at_a_time() {
    let mut both = in_all();
    let item = both.w.library.note_for_pdf().unwrap();
    let save = begins(&mut both);
    assert_eq!(save.item().path, PLAN);
    assert_eq!(save.target(), std::path::Path::new(TARGET));
    assert!(both.w.library.note_for_pdf().is_none());
    assert_eq!(both.w.library.why_no_pdf(), Some(SAVES));
    assert_eq!(
        both_entries(&mut both),
        [(true, None), (false, Some(SAVES))]
    );
    // Another note is free.
    let other = entry(&mut both.w, "b.note", Action::SavePdf);
    assert!(other.enabled && other.why_off.is_none());
    // A menu that was open when it began.
    assert!(asks(&mut both, item).is_none());
    assert_eq!(both.w.library.notice(), Some(SAVES));
    both.w.library.dismiss_notice();
    assert_eq!(ends(&mut both, save, Ok(())), None, "it is quiet");
    assert!(both_entries(&mut both)[1].0);
}

/// Another note at its path is not taken for it.
#[test]
fn a_note_that_is_gone_is_not_saved() {
    let mut both = in_all();
    let mut item = both.w.library.note_for_pdf().unwrap();
    let mut looks = both.o.work.look_up(&mut item);
    let Some(FileCommand::LookUp(ask)) = looks.pop() else {
        panic!("a look");
    };
    let _ = both.o.work.looked_up(ask, Ok(None));
    assert!(asks(&mut both, item).is_none());
    let gone = Some("This file is not there anymore.");
    assert_eq!(says(&mut both).as_deref(), gone);
    // The answer can come while the dialog is open.
    both.o.held.clear();
    let place = opens(&mut both);
    let Some(FileCommand::LookUp(ask)) = both.o.held.pop() else {
        panic!("a look");
    };
    both.act(|w| w.looked_up(ask, Ok(None)));
    assert!(picks(&mut both, place).is_none());
    assert_eq!(says(&mut both).as_deref(), gone);
    assert_eq!(both.w.library.why_no_pdf(), None);
}

#[test]
fn a_failure_says_which_note_and_why() {
    let mut both = in_all();
    let save = begins(&mut both);
    let said = ends(&mut both, save, Err("There is not enough free space."));
    let wanted = "\"Plan\" was not saved as a PDF. There is not enough free space.";
    assert_eq!(said.as_deref(), Some(wanted));
    both.w.click("Plan.note");
    assert!(
        both.w.library.note_for_pdf().is_some(),
        "and can be tried again"
    );
}

/// A long PDF goes on without the window.
#[test]
fn a_window_that_opens_again_knows_what_is_saved() {
    let mut both = in_all();
    let save = begins(&mut both);
    both.w = Window::ready();
    let _ = both.o.work.tell(None);
    both.tell();
    both.w.act(|l| l.show(At::All));
    assert!(!entry(&mut both.w, "Plan.note", Action::SavePdf).enabled);
    let _ = both.o.work.tell(None);
    let _ = both.o.work.pdf_saved(save, Err("No.".to_owned()));
    let said = "\"Plan\" was not saved as a PDF. No.";
    assert_eq!(both.o.work.notice(), Some(said));
    both.w = Window::ready();
    both.tell();
    let said = both.w.library.notice();
    assert_eq!(said, Some("\"Plan\" was not saved as a PDF. No."));
}

#[test]
fn it_follows_a_rename() {
    let mut both = in_all();
    let save = begins(&mut both);
    let item = entry_item(&mut both, "Plan.note");
    both.act(|w| w.rename(&item, "Next.note"));
    both.ends(done(1, Some(NEXT)), None);
    assert_eq!(both.w.note(), Some(NEXT));
    assert!(both.w.library.note_for_pdf().is_none());
    // The name is the one of now.
    let said = ends(&mut both, save, Err("No."));
    assert_eq!(said.unwrap(), "\"Next\" was not saved as a PDF. No.");
    assert_eq!(both.w.library.note_for_pdf().unwrap().path, NEXT);
}

#[test]
fn a_note_that_is_deleted_here_still_says_how_it_ended() {
    let mut both = in_all();
    let save = begins(&mut both);
    let item = entry_item(&mut both, "Plan.note");
    both.act(|w| w.delete(&item));
    both.ends(done(1, None), None);
    let said = ends(&mut both, save, Err("No."));
    assert_eq!(said.unwrap(), "\"Plan\" was not saved as a PDF. No.");
}

#[test]
fn another_account_hears_nothing_of_it() {
    let mut both = in_all();
    let item = both.w.library.note_for_pdf().unwrap();
    let save = begins(&mut both);
    // The same account at another address: it goes on.
    both.relist(false);
    both.w.act(|l| l.show(At::All));
    assert!(!entry(&mut both.w, "Plan.note", Action::SavePdf).enabled);
    both.binds(true, "another");
    both.w.act(|l| l.show(At::All));
    assert!(entry(&mut both.w, "Plan.note", Action::SavePdf).enabled);
    assert_eq!(ends(&mut both, save, Err("No.")), None);
    // A menu that was open while the account changed, and then the dialog.
    assert!(asks(&mut both, item).is_none());
    assert_eq!(says(&mut both).as_deref(), Some(CHANGED));
    let item = entry_item(&mut both, "Plan.note");
    let place = asks(&mut both, item).unwrap();
    both.binds(true, ACCOUNT);
    assert!(picks(&mut both, place).is_none());
    assert_eq!(says(&mut both).as_deref(), Some(CHANGED));
}

/// One call for the app: it cannot forget what belongs to it.
#[test]
fn the_question_for_the_place_has_all_that_the_dialog_needs() {
    let mut both = in_all();
    both.asked();
    assert_eq!(opens(&mut both).file_name(), "Plan.pdf");
    // Another note can come to this path while the dialog is open.
    assert_eq!(both.asked(), [format!("look up {PLAN}")]);
    both.tell();
    // The whole name, and not the one that a line shows.
    let mut item = both.w.library.note_for_pdf().unwrap();
    let long = "w".repeat(240);
    item.path = format!("NOTE/Note/{long}.note");
    let place = asks(&mut both, item).unwrap();
    assert_eq!(place.file_name(), format!("{long}.pdf"));
    assert!(!format!("{place:?}").contains("www"));
}

#[test]
fn one_dialog_is_open_at_a_time() {
    let mut both = in_all();
    let item = both.w.library.note_for_pdf().unwrap();
    let place = opens(&mut both);
    let off = (false, Some(SAVE_OPEN));
    assert_eq!(both_entries(&mut both), [off, off]);
    assert_eq!(both.w.library.why_no_pdf(), Some(SAVE_OPEN));
    assert!(both.w.library.note_to_save().is_none());
    // The File menu can come before the window knows of it.
    assert!(asks(&mut both, item.clone()).is_none());
    assert_eq!(says(&mut both).as_deref(), Some(SAVE_OPEN));
    // Cancel needs nothing.
    drop(place);
    both.tell();
    assert_eq!(both_entries(&mut both), [(true, None); 2]);
    drop(asks(&mut both, item.clone()).unwrap());
    // At once, too.
    let place = asks(&mut both, item).unwrap();
    // The dialog of the text is free again as soon as this one has its place.
    let _ask = picks(&mut both, place).unwrap();
    assert_eq!(
        both_entries(&mut both),
        [(true, None), (false, Some(SAVES))]
    );
}

#[test]
fn a_dialog_that_is_open_follows_its_note() {
    let mut both = in_all();
    let place = opens(&mut both);
    let item = entry_item(&mut both, "Plan.note");
    both.act(|w| w.rename(&item, "Next.note"));
    both.ends(done(1, Some(NEXT)), None);
    both.relist(false);
    let ask = picks(&mut both, place).unwrap();
    assert_eq!(ask.item().path, NEXT);
    assert_eq!(ask.generation(), both.o.generation);
}

/// Two saves run, and the second ends first.
#[test]
fn a_failure_is_the_one_of_its_note() {
    let mut both = in_all();
    let first = begins(&mut both);
    let item = entry_item(&mut both, "b.note");
    let place = asks(&mut both, item).unwrap();
    let second = picks(&mut both, place).unwrap();
    let said = ends(&mut both, second, Err("No."));
    assert_eq!(said.unwrap(), "\"b\" was not saved as a PDF. No.");
    assert!(entry(&mut both.w, "b.note", Action::SavePdf).enabled);
    assert_eq!(both_entries(&mut both)[1], (false, Some(SAVES)));
    assert_eq!(ends(&mut both, first, Ok(())), None);
}

/// Both began with a click, and both have to be tried again.
#[test]
fn of_two_failures_both_are_said() {
    let mut both = in_all();
    let one = "\"Plan\" was not saved as a PDF. One.";
    let two = "\"b\" was not saved as a PDF. Two.";
    for in_one_frame in [false, true] {
        let first = begins(&mut both);
        let item = entry_item(&mut both, "b.note");
        let place = asks(&mut both, item).unwrap();
        let second = picks(&mut both, place).unwrap();
        let _ = both.o.work.pdf_saved(first, Err("One.".to_owned()));
        if !in_one_frame {
            both.tell();
        }
        let _ = both.o.work.pdf_saved(second, Err("Two.".to_owned()));
        for wanted in [Some(one), Some(two), None] {
            // It stays until the user closes it.
            both.tell();
            both.tell();
            assert_eq!(says(&mut both).as_deref(), wanted);
        }
        both.w.click("Plan.note");
    }
    // Another account does not hear of them.
    for _ in 0..2 {
        let ask = begins(&mut both);
        both.act(|w| w.pdf_saved(ask, Err("No.".to_owned())));
    }
    both.binds(true, "another");
    for _ in 0..2 {
        assert_eq!(says(&mut both), None);
        both.tell();
    }
}

#[test]
fn a_dialog_that_is_open_comes_first() {
    let mut both = in_all();
    both.w.library.saves(true);
    assert!(both.w.library.note_for_pdf().is_none());
    assert_eq!(both.w.library.why_no_pdf(), Some(SAVE_OPEN));
    assert_eq!(both.w.library.why_not_saved(), Some(SAVE_OPEN));
    let off = (false, Some(SAVE_OPEN));
    assert_eq!(both_entries(&mut both), [off, off]);
}

/// The pages are on the server.
#[test]
fn without_the_server_it_is_off() {
    let mut both = in_all();
    both.w.state(LibraryState::Unreachable);
    let why = LibraryState::Unreachable.text();
    assert!(both.w.library.note_for_pdf().is_none());
    assert_eq!(both.w.library.why_no_pdf(), why);
    assert_eq!(both_entries(&mut both), [(true, None), (false, why)]);
}

/// They go by the path, and could take the wrong one.
#[test]
fn one_of_two_notes_at_a_path_is_not_saved_from_the_lists() {
    let mut both = Both::new();
    let mut twin = both.w.notes[0].clone();
    twin.key = "the other key".to_owned();
    both.w.notes.push(twin);
    both.w.act(|l| l.notes_changed(&Default::default()));
    both.w.act(|l| l.show(At::All));
    assert_eq!(both_entries(&mut both), [(false, Some(TWO_NOTES)); 2]);
}

#[test]
fn a_save_is_silent_in_debug() {
    let mut both = in_all();
    let save = begins(&mut both);
    let command = FileCommand::SavePdf(save);
    assert_eq!(format!("{command:?}"), "SavePdf(..)");
    let FileCommand::SavePdf(save) = command else {
        unreachable!()
    };
    assert!(!format!("{save:?}").contains("Plan"));
    assert_eq!(ends(&mut both, save, Ok(())), None);
}

#[test]
fn quit_waits_for_a_pdf_and_not_for_its_dialog() {
    let mut both = in_all();
    let place = opens(&mut both);
    assert!(!both.o.work.is_busy());
    let ask = picks(&mut both, place).expect("it begins");
    assert!(both.o.work.is_busy());
    ends(&mut both, ask, Ok(()));
    assert!(!both.o.work.is_busy());
}
