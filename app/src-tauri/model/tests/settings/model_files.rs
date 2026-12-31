use notedown_app_core::model::{LicenceFile, ModelEvent, ModelState, Progress};
use notedown_app_model::settings::model_files::{
    Licences, ModelAnswer, ModelAsk, NOTE, Question, Step, licence_groups, size_line,
};
use notedown_app_model::settings::{Answer, Ask};

use super::*;

const LINE: &str = "Licences: Qwen3.5-4B (Qwen team): Apache-2.0; PP-DocLayoutV3 and PP-OCRv6 \
                    (PaddlePaddle Authors): Apache-2.0";

fn file(model: &str, page: &str, licensor: &str) -> LicenceFile {
    LicenceFile {
        model: model.to_owned(),
        page: page.to_owned(),
        licence: "Apache-2.0".to_owned(),
        licensor: licensor.to_owned(),
    }
}

const PAGES: [&str; 3] = [
    "https://huggingface.co/Qwen/Qwen3.5-4B",
    "https://huggingface.co/PaddlePaddle/PP-DocLayoutV3",
    "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_det",
];

/// The four files as the program names them: two of them are one model.
fn files() -> Vec<LicenceFile> {
    let qwen = file("Qwen3.5-4B", PAGES[0], "Qwen team");
    let paddle = "PaddlePaddle Authors";
    vec![
        qwen.clone(),
        qwen,
        file("PP-DocLayoutV3", PAGES[1], paddle),
        file("PP-OCRv6", PAGES[2], paddle),
    ]
}

fn state() -> ModelState {
    ModelState {
        installed: false,
        size_bytes: 0,
        folder: Some("/Users/mia/models".to_owned()),
        files: Vec::new(),
        pulling: false,
        progress: None,
        problem: None,
        old_files: false,
        old_bytes: 0,
    }
}

fn installed() -> ModelState {
    ModelState {
        installed: true,
        size_bytes: 3_600_000_000,
        files: vec!["a.gguf".to_owned(), "b.onnx".to_owned()],
        ..state()
    }
}

fn answer(page: &mut Settings, answer: ModelAnswer) {
    let asks = page.answer(Answer::Model(answer), NOW);
    assert_eq!(said(&asks), NOTHING);
}

/// The page before any answer, with the number of its read.
fn unread() -> (Settings, u64) {
    let mut page = Settings::new(local(), PROGRAM.to_owned());
    let asks = page.open(SettingsPage::Ocr);
    match asks[..] {
        [
            Ask::Model(ModelAsk::Read(number)),
            Ask::Model(ModelAsk::Licences),
        ] => (page, number),
        _ => panic!("{asks:?}"),
    }
}

/// The page with this model, and with its licences.
fn page(model: ModelState) -> Settings {
    let (mut page, number) = unread();
    answer(&mut page, ModelAnswer::Read(number, Some(model)));
    answer(&mut page, ModelAnswer::Licences(Ok(files())));
    page
}

fn progress(done: u64, total: u64) -> Progress {
    Progress {
        file: "a.gguf".to_owned(),
        done,
        total,
    }
}

fn loads(page: &Settings) -> (Option<f32>, String) {
    match page.model.step() {
        Step::Loads { share, text } => (share, text),
        step => panic!("{step:?}"),
    }
}

fn line(page: &Settings) -> String {
    match page.model.licences() {
        Licences::Known(parts) => parts.iter().map(|part| part.text.as_str()).collect(),
        Licences::Reading(text) | Licences::Failed(text) => text.to_owned(),
    }
}

// The licences.

#[test]
fn the_files_are_grouped_by_licence_with_each_model_once() {
    let groups = licence_groups(&files());
    let names = |n: usize| {
        let models = groups[n].models.iter();
        models.map(|(name, _)| name.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(groups.len(), 2);
    assert_eq!(names(0), ["Qwen3.5-4B"]);
    assert_eq!(names(1), ["PP-DocLayoutV3", "PP-OCRv6"]);
    assert_eq!(groups[1].licensor, "PaddlePaddle Authors");
    assert_eq!(line(&page(state())), LINE);
}

#[test]
fn only_a_model_page_is_a_link() {
    let page = page(state());
    let Licences::Known(parts) = page.model.licences() else {
        panic!()
    };
    let links = parts.iter().filter_map(|part| part.page.as_deref());
    assert_eq!(links.collect::<Vec<_>>(), PAGES);
    for other in [
        "https://example.org/x",
        "http://huggingface.co/a/b",
        "https://huggingface.co/a/..",
        "https://huggingface.co/a/b/c",
    ] {
        let groups = licence_groups(&[file("Other", other, "Someone")]);
        assert_eq!(groups[0].models, [("Other".to_owned(), None)], "{other}");
    }
}

#[test]
fn three_names_have_a_comma_and_an_and() {
    let mut page = page(state());
    let three = ["A", "B", "C"].map(|name| file(name, "", "D"));
    answer(&mut page, ModelAnswer::Licences(Ok(three.to_vec())));
    assert_eq!(line(&page), "Licences: A, B and C (D): Apache-2.0");
}

#[test]
fn a_download_waits_for_the_licences() {
    let (mut page, number) = unread();
    answer(&mut page, ModelAnswer::Read(number, Some(state())));
    assert_eq!(line(&page), "Reading the licences...");
    assert!(!page.model.can_download());
    assert_eq!(said(&page.download_model()), NOTHING);
    answer(&mut page, ModelAnswer::Licences(Ok(Vec::new())));
    assert!(!page.model.can_download(), "nobody knows them");
    assert!(matches!(page.model.licences(), Licences::Failed(_)));
    answer(&mut page, ModelAnswer::Licences(Ok(files())));
    assert!(page.model.can_download());
}

#[test]
fn licences_that_cannot_be_read_are_asked_for_again() {
    let (mut page, _) = unread();
    let why = "The licences are not known: it did not answer in time";
    assert_eq!(said(&page.open(SettingsPage::Ocr)), ["ReadModel"]);
    answer(&mut page, ModelAnswer::Licences(Err(why.to_owned())));
    assert!(matches!(page.model.licences(), Licences::Failed(text) if text == why));
    assert!(!page.model.can_download());
    assert_eq!(said(&page.retry_licences()), ["Licences"]);
    assert_eq!(said(&page.retry_licences()), NOTHING, "one at a time");
    assert_eq!(line(&page), "Reading the licences...");
    answer(&mut page, ModelAnswer::Licences(Err(why.to_owned())));
    assert_eq!(
        said(&page.open(SettingsPage::Ocr)),
        ["ReadModel", "Licences"]
    );
    answer(&mut page, ModelAnswer::Licences(Ok(files())));
    assert_eq!(line(&page), LINE);
    // They do not change while the app runs.
    assert_eq!(said(&page.open(SettingsPage::Ocr)), ["ReadModel"]);
}

// The state of the model.

#[test]
fn it_says_how_much_of_the_model_is_there() {
    assert_eq!(NOTE, "Qwen3.5-4B reads your notes on your Mac.");
    assert_eq!(size_line(), "About 3.6 GB");
    let (unread, _) = unread();
    assert_eq!(unread.model.step(), Step::Checking);
    assert!(unread.model.size().is_none());
    assert_eq!(page(state()).model.step(), Step::Missing);
    let part = ModelState {
        size_bytes: 12_000_000,
        ..state()
    };
    assert_eq!(page(part).model.step(), Step::Partly);
    assert_eq!(page(state()).model.files(), None);
    let page = page(installed());
    assert_eq!(page.model.step(), Step::Installed);
    assert_eq!(page.model.size().as_deref(), Some("3.6\u{a0}GB"));
    assert_eq!(page.model.folder(), Some("/Users/mia/models"));
    assert_eq!(page.model.files().as_deref(), Some("a.gguf, b.onnx"));
    assert!(!page.model.can_download());
}

#[test]
fn an_error_of_a_button_shows_before_a_problem_of_the_state() {
    let problem = "The model could not be checked: x";
    let mut page = page(ModelState {
        problem: Some(problem.to_owned()),
        ..state()
    });
    assert_eq!(page.model.problem(), Some(problem));
    page.download_model();
    answer(&mut page, ModelAnswer::Started(Err("No.".to_owned())));
    assert_eq!(page.model.problem(), Some("No."));
    assert_eq!(page.model.step(), Step::Missing, "it does not run");
    page.open(SettingsPage::Ocr);
    assert_eq!(page.model.problem(), Some(problem));
}

#[test]
fn a_download_shows_how_far_it_is() {
    let mut page = page(state());
    assert_eq!(said(&page.download_model()), ["Download"]);
    assert_eq!(said(&page.download_model()), NOTHING);
    assert_eq!(loads(&page), (None, "Starting...".to_owned()));
    answer(&mut page, ModelAnswer::Started(Ok(())));
    page.hear_model(ModelEvent::Progress(progress(900_000_000, 3_600_000_000)));
    let text = "900\u{a0}MB of 3.6\u{a0}GB".to_owned();
    assert_eq!(loads(&page), (Some(0.25), text));
    for (done, total, share) in [(5, 0, 0.0), (9, 3, 1.0)] {
        page.hear_model(ModelEvent::Progress(progress(done, total)));
        assert_eq!(loads(&page).0, Some(share));
    }
    let asks = page.hear_model(ModelEvent::Ready(installed()));
    assert_eq!(said(&asks), NOTHING);
    assert_eq!(page.model.step(), Step::Installed);
}

#[test]
fn a_download_that_goes_on_shows_when_the_page_opens() {
    let mut page = page(ModelState {
        pulling: true,
        progress: Some(progress(1, 2)),
        ..state()
    });
    assert_eq!(loads(&page).0, Some(0.5));
    page.open(SettingsPage::General);
    page.hear_model(ModelEvent::Progress(progress(3, 4)));
    page.open(SettingsPage::Ocr);
    assert_eq!(loads(&page).0, Some(0.75));
}

#[test]
fn a_pause_keeps_what_was_loaded() {
    let mut page = page(state());
    assert_eq!(said(&page.pause_download()), NOTHING, "nothing runs");
    page.download_model();
    answer(&mut page, ModelAnswer::Started(Ok(())));
    page.hear_model(ModelEvent::Progress(progress(1, 2)));
    assert_eq!(said(&page.pause_download()), ["PauseDownload"]);
    assert_eq!(said(&page.pause_download()), NOTHING);
    let part = ModelState {
        size_bytes: 5,
        ..state()
    };
    answer(&mut page, ModelAnswer::Is(Ok(part)));
    assert_eq!(page.model.step(), Step::Partly);
    assert!(page.model.can_download());
}

#[test]
fn a_download_that_fails_says_why_also_when_nobody_looked() {
    let mut page = page(state());
    page.download_model();
    page.open(SettingsPage::General);
    let failed = || ModelEvent::Failed {
        text: "The connection ended.".to_owned(),
    };
    // Nobody sees the state, so nobody reads it.
    assert_eq!(said(&page.hear_model(failed())), NOTHING);
    assert_eq!(said(&page.open(SettingsPage::Ocr)), ["ReadModel"]);
    assert_eq!(page.model.problem(), Some("The connection ended."));
    assert_eq!(page.model.step(), Step::Missing);
    page.download_model();
    assert_eq!(page.model.problem(), None);
    // On the page the state is read again.
    assert_eq!(said(&page.hear_model(failed())), ["ReadModel"]);
    page.hear_model(ModelEvent::Ready(installed()));
    assert_eq!(page.model.problem(), None);
}

#[test]
fn an_old_read_changes_nothing() {
    let mut page = page(state());
    let asks = page.open(SettingsPage::Ocr);
    let [Ask::Model(ModelAsk::Read(number))] = asks[..] else {
        panic!("{asks:?}")
    };
    page.download_model();
    answer(&mut page, ModelAnswer::Read(number, Some(state())));
    assert_eq!(loads(&page).0, None, "the download still runs");
    page.hear_model(ModelEvent::Ready(installed()));
    answer(&mut page, ModelAnswer::Read(number, Some(state())));
    assert_eq!(page.model.step(), Step::Installed);
}

// What deletes something.

#[test]
fn the_model_goes_only_after_a_question() {
    let mut page = page(installed());
    assert_eq!(said(&page.do_with_model()), NOTHING);
    page.ask_model(Question::Remove);
    let words = page.model.question().unwrap();
    assert_eq!(
        format!("{} {}", words.text, words.line),
        "Remove the OCR model? Notedown deletes it from your Mac. An OCR that runs now keeps the \
         model it loaded until it starts again. After that, OCR waits until you download the \
         model again."
    );
    assert_eq!(words.yes, "Remove");
    page.keep_model();
    assert!(page.model.question().is_none());
    page.ask_model(Question::Remove);
    page.open(SettingsPage::Ocr);
    assert!(page.model.question().is_none(), "the page is a new one");
    page.ask_model(Question::Remove);
    assert_eq!(said(&page.do_with_model()), ["Remove"]);
    assert!(page.model.question().is_none());
    assert_eq!(page.model.is_busy_with(), Some(Question::Remove));
    page.ask_model(Question::Remove);
    assert!(page.model.question().is_none(), "it goes already");
    answer(&mut page, ModelAnswer::Is(Ok(state())));
    assert_eq!(page.model.step(), Step::Missing);
    // Nothing is left to remove.
    page.ask_model(Question::Remove);
    assert!(page.model.question().is_none());
}

/// Newer files can be loaded while the ones before are in use.
#[test]
fn nothing_is_removed_while_it_is_loaded() {
    let mut page = page(ModelState {
        pulling: true,
        ..installed()
    });
    assert!(!page.model.can_delete(Question::Remove));
    page.ask_model(Question::Remove);
    assert!(page.model.question().is_none());
}

#[test]
fn the_old_files_name_their_size() {
    let old = |old_bytes: u64| {
        page(ModelState {
            old_files: true,
            old_bytes,
            ..installed()
        })
    };
    let button = |bytes| old(bytes).model.old_files().unwrap();
    let with_size = "Remove the old model files (3.4\u{a0}GB)";
    assert_eq!(button(3_433_278_000), with_size);
    let with_size = "Remove the old model files (12\u{a0}MB)";
    assert_eq!(button(12_000_000), with_size);
    // Only empty leftovers: no size.
    assert_eq!(button(0), "Remove the old model files");
    assert_eq!(page(installed()).model.old_files(), None);
    let question = |bytes| {
        let mut page = old(bytes);
        page.ask_model(Question::CleanOld);
        let words = page.model.question().unwrap();
        assert_eq!(words.yes, "Delete");
        assert_eq!(said(&page.do_with_model()), ["CleanOld"]);
        format!("{} {}", words.text, words.line)
    };
    assert_eq!(
        question(3_433_278_000),
        "Delete the old model files of Notedown 0.1? This frees 3.4\u{a0}GB. The new model stays."
    );
    assert_eq!(
        question(0),
        "Delete the old model files of Notedown 0.1? The new model stays."
    );
    let mut page = page(installed());
    page.ask_model(Question::CleanOld);
    assert!(page.model.question().is_none());
}

#[test]
fn what_gets_lost_leaves_the_model_free() {
    let mut page = page(state());
    let asks = page.download_model();
    page.answer(asks[0].lost(), NOW);
    assert_eq!(page.model.step(), Step::Missing);
    assert!(page.model.problem().is_some() && page.model.can_download());
    page.download_model();
    answer(&mut page, ModelAnswer::Started(Ok(())));
    let asks = page.pause_download();
    page.answer(asks[0].lost(), NOW);
    assert_eq!(said(&page.pause_download()), ["PauseDownload"]);
    let (mut page, _) = unread();
    for ask in page.open(SettingsPage::Ocr) {
        page.answer(ask.lost(), NOW);
    }
    let asks = page.model.licences();
    assert!(matches!(asks, Licences::Reading(_)));
    assert!(page.model.problem().is_some(), "it does not check for ever");
}

#[test]
fn a_model_page_opens_or_says_why_not() {
    let mut page = page(state());
    let asks = page.open_model_page(PAGES[0]);
    assert!(matches!(&asks[..], [Ask::OpenPage(page)] if page == PAGES[0]));
    page.answer(asks[0].lost(), NOW);
    assert!(page.not_opened().is_some());
}
