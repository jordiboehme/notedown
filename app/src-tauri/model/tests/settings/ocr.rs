use notedown_app_core::login::Password;
use notedown_app_core::pause::PauseChoice;
use notedown_app_core::status::{InWork, LastError, Status};
use notedown_app_core::supervisor::ChildState;
use notedown_app_model::panel::{Mark, Pause};
use notedown_app_model::settings::ocr::{
    IDLE_NOTE, OcrAnswer, OcrAsk, Queue, idle_options, pauses,
};
use notedown_app_model::settings::{Answer, Ask, Tone, Words};

use super::common::{self, MINUTE, Utc, status};
use super::*;

const FOLDER: &str = "/Users/mia/Documents/Markdown";
const EXPLAINS: &str = "Notedown writes the Markdown of your notes here.";

fn with_folder(config: AppConfig) -> AppConfig {
    AppConfig {
        markdown_dirs: [("mia".to_owned(), FOLDER.into())].into(),
        ..config
    }
}

fn page() -> Settings {
    open(with_folder(local()), SettingsPage::Ocr)
}

fn queue_of(status: &Status, config: &AppConfig) -> Queue {
    Words::new(Some(status), config, NOW, &Utc).ocr.unwrap()
}

fn queue(status: &Status) -> Queue {
    queue_of(status, &local())
}

fn owned((text, tone): (&str, Tone)) -> (String, Tone) {
    (text.to_owned(), tone)
}

fn plain(text: &str) -> (String, Tone) {
    (text.to_owned(), Tone::Plain)
}

fn bad(text: &str) -> (String, Tone) {
    (text.to_owned(), Tone::Bad)
}

fn answer(page: &mut Settings, answer: OcrAnswer) {
    let asks = page.answer(Answer::Ocr(answer), NOW);
    assert_eq!(said(&asks), NOTHING);
}

fn no(why: &str) -> Result<(), String> {
    Err(why.to_owned())
}

// The queue and its pause.

#[test]
fn it_says_what_the_queue_does() {
    let page = page();
    let looking = plain("Looking at the status...");
    assert_eq!(owned(page.ocr_status(None)), looking);
    let queue = queue(&status());
    assert_eq!(owned(page.ocr_status(Some(&queue))), plain("Caught up"));
    assert_eq!(queue.pause, Pause::Offered);
    assert!(!queue.is_paused);
    assert!(queue.in_work.is_none() && queue.last_error.is_none());
}

#[test]
fn the_pause_line_and_resume_show_only_while_paused() {
    for line in ["OCR paused until 14:32", "OCR paused"] {
        let mut now = status();
        common::paused(&mut now, line);
        let queue = queue(&now);
        assert_eq!(owned(page().ocr_status(Some(&queue))), plain(line));
        assert!(queue.is_paused);
        assert_eq!(queue.pause, Pause::Hidden);
    }
}

#[test]
fn a_pause_has_the_four_choices_of_the_other_menus() {
    let expected = [
        ("For 1 Minute", PauseChoice::OneMinute),
        ("For 5 Minutes", PauseChoice::FiveMinutes),
        ("For 1 Hour", PauseChoice::OneHour),
        ("Until I Resume", PauseChoice::UntilResumed),
    ];
    let expected = expected.map(|(text, choice)| (text.to_owned(), choice));
    assert_eq!(pauses(), expected);
    let mut page = page();
    let asks = page.pause_ocr(PauseChoice::OneHour);
    assert!(matches!(
        asks[..],
        [Ask::Ocr(OcrAsk::Pause(PauseChoice::OneHour))]
    ));
    // One at a time.
    assert!(page.ocr.is_pausing());
    assert_eq!(said(&page.pause_ocr(PauseChoice::OneHour)), NOTHING);
    assert_eq!(said(&page.resume_ocr()), NOTHING);
    answer(&mut page, OcrAnswer::Paused(Ok(())));
    assert!(!page.ocr.is_pausing());
    assert_eq!(said(&page.resume_ocr()), ["Resume"]);
}

#[test]
fn a_pause_that_failed_says_why_until_it_is_there() {
    let (free, mut paused) = (status(), status());
    common::paused(&mut paused, "OCR paused");
    let (free, paused) = (queue(&free), queue(&paused));
    let mut page = page();
    page.pause_ocr(PauseChoice::OneMinute);
    answer(&mut page, OcrAnswer::Paused(no("The disk is full.")));
    let why = bad("The disk is full.");
    assert_eq!(owned(page.ocr_status(Some(&free))), why);
    // The menu bar paused it.
    assert_eq!(owned(page.ocr_status(Some(&paused))), plain("OCR paused"));
    page.resume_ocr();
    answer(&mut page, OcrAnswer::Resumed(no("No.")));
    assert_eq!(owned(page.ocr_status(Some(&paused))), bad("No."));
    assert_eq!(owned(page.ocr_status(Some(&free))), plain("Caught up"));
    page.resume_ocr();
    assert_eq!(owned(page.ocr_status(Some(&paused))), plain("OCR paused"));
    answer(&mut page, OcrAnswer::Resumed(no("No.")));
    page.open(SettingsPage::Ocr);
    assert_eq!(owned(page.ocr_status(Some(&paused))), plain("OCR paused"));
}

#[test]
fn it_names_the_page_in_work_and_the_last_error() {
    let mut now = status();
    now.ocr.in_work = Some(InWork {
        note: "Plan".to_owned(),
        path: "INBOX/Garden/Plan.note".to_owned(),
        page: 2,
        pages: 5,
        ..InWork::default()
    });
    common::ocr_error(&mut now);
    let words = Words::new(Some(&now), &local(), NOW, &Utc);
    let queue = words.ocr.as_ref().unwrap();
    let work = queue.in_work.as_ref().unwrap();
    assert_eq!(work.title, "Page in work");
    assert_eq!(work.note.as_deref(), Some("INBOX/Garden/Plan.note"));
    assert_eq!(work.value.as_deref(), Some("Page 2 of 5"));
    let last = queue.last_error.as_ref().unwrap();
    assert_eq!(last.title, "Last error");
    assert_eq!(last.note.as_deref(), Some("no model"));
    assert_eq!(last.value.as_deref(), Some("3\u{a0}min ago"));
    assert_eq!((last.mark, work.mark), (Some(Mark::Problem), None));
    // The words change with the time alone.
    assert_eq!(words.next_change_ms, Some(NOW + MINUTE));
    let texts: Vec<_> = words.texts().collect();
    for text in ["INBOX/Garden/Plan.note", "no model"] {
        assert!(texts.contains(&text), "{text}");
    }
}

// Connect again.

/// The server does not take the login of the OCR any more.
fn refused() -> Status {
    let mut now = status();
    now.existing.pipeline = true;
    now.ocr.token_refused = true;
    now.ocr.last_error = Some(LastError {
        text: "the server refused the token of mia; run notedown connect again".to_owned(),
        at_ms: NOW,
        code: Some("token_refused".to_owned()),
    });
    now
}

#[test]
fn a_refused_login_can_connect_again() {
    let queue = queue_of(&refused(), &remote());
    // No command of the terminal: the page does it.
    let text = "The server no longer accepts the OCR's login.";
    assert_eq!(queue.last_error.unwrap().note.as_deref(), Some(text));
    assert!(queue.reconnects);
    // Not on this Mac, not without a connection and not while all is well.
    assert!(!queue_of(&refused(), &local()).reconnects);
    let mut never = refused();
    never.existing.pipeline = false;
    assert!(!queue_of(&never, &remote()).reconnects);
    let mut well = refused();
    well.ocr.token_refused = false;
    assert!(!queue_of(&well, &remote()).reconnects);
}

#[test]
fn what_came_of_the_password_stays_after_the_row() {
    let password = || Password::new("korrekt-pferd");
    let mut page = open(remote(), SettingsPage::Ocr);
    let explains = "The server no longer accepts the OCR's login. This happens after a password \
                    change. Enter the password to connect again.";
    let on = queue_of(&refused(), &remote());
    let off = queue_of(&status(), &remote());
    let note = |page: &Settings, queue: &Queue| page.connect_note(Some(queue)).map(owned);
    assert_eq!(note(&page, &on), Some(plain(explains)));
    assert_eq!(note(&page, &off), None);
    assert!(page.connect_note(None).is_none());
    assert_eq!(said(&page.connect_ocr(password())), ["Connect"]);
    assert!(page.ocr.connects());
    assert_eq!(said(&page.connect_ocr(password())), NOTHING);
    answer(&mut page, OcrAnswer::Connected(no("Wrong password.")));
    assert!(!page.ocr.connects());
    assert_eq!(note(&page, &on), Some(bad("Wrong password.")));
    // Somebody else connected it: there is nothing to do any more.
    assert_eq!(note(&page, &off), None);
    page.connect_ocr(password());
    answer(&mut page, OcrAnswer::Connected(Ok(())));
    let done = "The OCR on this Mac is connected to the server.".to_owned();
    let done = Some((done, Tone::Fine));
    assert_eq!(note(&page, &on), done);
    assert_eq!(note(&page, &off), done);
    page.open(SettingsPage::Ocr);
    assert_eq!(note(&page, &off), None);
}

// The Markdown folder.

#[test]
fn the_folder_shows_with_its_buttons() {
    let page = page();
    let folder = page.markdown(Some(&queue(&status())));
    assert_eq!(folder.path.as_deref(), Some(FOLDER));
    assert_eq!(folder.note, plain(EXPLAINS));
    assert!(folder.is_on);
    assert_eq!(page.markdown(None).note, plain(EXPLAINS));
    let words = Words::new(None, &with_folder(local()), NOW, &Utc);
    assert!(words.texts().any(|text| text == FOLDER));
}

#[test]
fn the_folder_belongs_to_the_account() {
    let mut page = open(nobody(local()), SettingsPage::Ocr);
    let folder = page.markdown(None);
    assert_eq!(folder.path, None);
    assert_eq!(folder.note, plain("Log in to choose the Markdown folder."));
    assert!(!folder.is_on);
    assert_eq!(said(&page.choose_markdown()), NOTHING);
    assert_eq!(said(&page.show_markdown()), NOTHING);
    // Somebody logs in: it is there at once.
    page.know(with_folder(local()));
    assert_eq!(page.markdown(None).path.as_deref(), Some(FOLDER));
}

#[test]
fn a_choice_is_saved_or_says_why_not() {
    let mut page = page();
    let asks = page.choose_markdown();
    assert!(matches!(&asks[..], [Ask::ChooseMarkdown(from)] if from == FOLDER));
    let asks = page.answer(Answer::MarkdownFolder("/Users/mia/md".into()), NOW);
    let [Ask::Ocr(OcrAsk::SetFolder(folder))] = &asks[..] else {
        panic!("{asks:?}")
    };
    assert_eq!(folder.to_str(), Some("/Users/mia/md"));
    assert!(page.ocr.saves_folder());
    assert!(!page.markdown(None).is_on);
    assert_eq!(said(&page.choose_markdown()), NOTHING);
    assert_eq!(said(&page.show_markdown()), NOTHING);
    let why = "Choose a folder outside the Notedown data folder.";
    answer(&mut page, OcrAnswer::FolderSet(no(why)));
    let folder = page.markdown(None);
    assert_eq!(folder.note, bad(why));
    // The one from before stays.
    assert_eq!(folder.path.as_deref(), Some(FOLDER));
    assert!(folder.is_on);
    page.choose_markdown();
    assert_eq!(page.markdown(None).note, plain(EXPLAINS));
    let why = "The Finder did not open.";
    assert_eq!(said(&page.show_markdown()), ["ShowFolder"]);
    answer(&mut page, OcrAnswer::FolderShown(no(why)));
    assert_eq!(page.markdown(None).note, bad(why));
    page.show_markdown();
    assert_eq!(page.markdown(None).note, plain(EXPLAINS));
    answer(&mut page, OcrAnswer::FolderShown(Ok(())));
    assert_eq!(page.markdown(None).note, plain(EXPLAINS));
}

#[test]
fn an_error_of_the_account_before_goes_with_it() {
    let mut page = page();
    page.show_markdown();
    answer(&mut page, OcrAnswer::FolderShown(no("No.")));
    page.know(with_folder(local()));
    assert_eq!(page.markdown(None).note, bad("No."), "it is the same one");
    page.know(AppConfig {
        account: Some("ole".to_owned()),
        ..local()
    });
    assert_eq!(page.markdown(None).note, plain(EXPLAINS));
}

#[test]
fn the_pipeline_can_refuse_the_folder() {
    let note = |error: &str, page: &Settings| {
        let mut now = status();
        now.pipeline.state = ChildState::Backoff {
            until_ms: 5,
            last_error: error.to_owned(),
        };
        let folder = page.markdown(Some(&queue(&now)));
        assert!(folder.is_on);
        folder.note
    };
    let shown = page();
    let inside = "the Markdown folder /d/md is inside the server's data folder /d; pick a folder \
                  outside it";
    assert_eq!(
        note(&format!("error: invalid --markdown-dir: {inside}"), &shown),
        bad(&format!("The pipeline refused this folder: {inside}"))
    );
    let own = "The pipeline refused a Markdown folder of its own config:";
    assert_eq!(
        note(&format!("error: invalid markdown_dirs: {inside}"), &shown),
        bad(&format!("{own} {inside}"))
    );
    let name = "/d/server.toml: markdown_dirs: \"a/b\": not a valid account name";
    assert_eq!(
        note(&format!("error: {name}"), &shown),
        bad(&format!("{own} {name}"))
    );
    // Another error is not about the folder.
    let other = "error: the OCR model is missing";
    assert_eq!(note(other, &shown), plain(EXPLAINS));
    // Our own refusal comes first.
    let mut page = page();
    page.show_markdown();
    answer(&mut page, OcrAnswer::FolderShown(no("Not saved.")));
    let refused = "error: invalid --markdown-dir: x";
    assert_eq!(note(refused, &page), bad("Not saved."));
}

// How long the model stays in memory.

#[test]
fn the_memory_is_free_after_one_of_four_times() {
    assert_eq!(idle_options(), ["1 min", "5 min", "15 min", "1 hour"]);
    let saves = |minutes| AppConfig {
        model_idle_minutes: minutes,
        ..local()
    };
    let mut page = page();
    assert_eq!(page.ocr.idle_note(), (IDLE_NOTE, Tone::Plain));
    assert_eq!(
        IDLE_NOTE,
        "Notedown unloads the OCR model after this long without new pages. It loads again for \
         the next page."
    );
    assert_eq!(page.idle(), 1, "5 minutes are the default");
    let asks = page.set_idle(3);
    assert!(matches!(asks[..], [Ask::Ocr(OcrAsk::SetIdle(60))]));
    assert_eq!(page.idle(), 3, "it shows what was chosen at once");
    assert_eq!(said(&page.set_idle(0)), NOTHING);
    page.know(saves(60));
    answer(&mut page, OcrAnswer::Idle(Ok(())));
    assert_eq!(page.idle(), 3);
    page.set_idle(0);
    answer(&mut page, OcrAnswer::Idle(no("The disk is full.")));
    assert_eq!(page.idle(), 3, "it shows what is saved");
    assert_eq!(page.ocr.idle_note(), ("The disk is full.", Tone::Bad));
    assert_eq!(said(&page.set_idle(3)), NOTHING, "it is that already");
    assert_eq!(said(&page.set_idle(9)), NOTHING);
    for (at, minutes) in [1, 5, 15, 60].into_iter().enumerate() {
        page.know(saves(minutes));
        assert_eq!(page.idle(), at, "{minutes}");
    }
    // A value of another version is none of them.
    page.know(saves(7));
    assert_eq!(page.idle(), 4);
}

#[test]
fn what_gets_lost_leaves_the_ocr_page_free() {
    let presses: [fn(&mut Settings) -> Vec<Ask>; 6] = [
        |page| page.pause_ocr(PauseChoice::OneMinute),
        Settings::resume_ocr,
        |page| page.connect_ocr(Password::new("x")),
        |page| page.answer(Answer::MarkdownFolder("/x".into()), NOW),
        Settings::show_markdown,
        |page| page.set_idle(3),
    ];
    for press in presses {
        let mut page = page();
        let asks = press(&mut page);
        assert_eq!(asks.len(), 1);
        page.answer(asks[0].lost(), NOW);
        assert_eq!(
            said(&press(&mut page)),
            said(&asks),
            "it can be pressed again"
        );
    }
}
