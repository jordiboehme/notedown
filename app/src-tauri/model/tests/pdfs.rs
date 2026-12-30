//! "Save as PDF..." from the entry of the menu to its end, with the app and its window.

mod common;

use common::both::Both;
use common::office::done;
use common::window::{Window, note_view, pending};
use notedown_app_core::library::LibraryState;
use notedown_app_core::page_image::SAVE_OPEN;
use notedown_app_core::review::pdf::NO_PAGES;
use notedown_app_core::save_markdown::NO_TEXT;
use notedown_app_model::actions::{Action, MenuItem};
use notedown_app_model::file_command::{CHANGED, FileCommand};
use notedown_app_model::pdfs::{PdfSave, SAVES};
use notedown_app_model::place::At;

const PLAN: &str = "NOTE/Note/Work/Plan.note";
const NEXT: &str = "NOTE/Note/Work/Next.note";

/// The entry in the menu of the row with this name.
fn entry(w: &mut Window, name: &str, action: Action) -> MenuItem {
    let id = w.id(name);
    w.act(|l| l.right_click(&id));
    let menu = w.library.row_menu().unwrap();
    let entry = menu.items.into_iter().find(|item| item.action == action);
    entry.unwrap()
}

fn entry_item(both: &mut Both, name: &str) -> notedown_app_model::actions::Item {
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

fn begins(both: &mut Both) -> PdfSave {
    let item = both.w.library.note_for_pdf().expect("it is on");
    let save = both.o.work.save_pdf(&item).expect("it begins");
    both.tell();
    save
}

fn ends(both: &mut Both, save: PdfSave, answer: Result<(), &str>) -> Option<String> {
    both.o.work.pdf_saved(save, answer.map_err(str::to_owned));
    both.tell();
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
    assert_eq!(save.item.path, PLAN);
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
    assert!(both.o.work.save_pdf(&item).is_none());
    both.tell();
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
    assert!(both.o.work.save_pdf(&item).is_none());
    both.tell();
    let said = both.w.library.notice();
    assert_eq!(said, Some("This file is not there anymore."));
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
    both.o.work.pdf_saved(save, Err("No.".to_owned()));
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
    // The dialog was open while the account changed.
    assert!(both.o.work.save_pdf(&item).is_none());
    both.tell();
    assert_eq!(both.w.library.notice(), Some(CHANGED));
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
    let off = both_entries(&mut both).map(|(is_on, _)| !is_on);
    assert_eq!(off, [true, true]);
}

#[test]
fn a_save_is_silent_in_debug() {
    let mut both = in_all();
    let save = begins(&mut both);
    assert!(!format!("{save:?}").contains("Plan"));
    assert_eq!(ends(&mut both, save, Ok(())), None);
}
