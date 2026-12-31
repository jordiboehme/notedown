//! The page OCR.

use notedown_app_core::model::{LicenceFile, ModelEvent, ModelState, Progress};
use notedown_app_core::pause::PauseChoice;
use notedown_app_core::status::{InWork, LastError};
use notedown_app_core::supervisor::ChildState;
use notedown_app_model::settings::model_files::{ModelAnswer, ModelAsk, Question};
use notedown_app_model::settings::ocr::{OcrAnswer, OcrAsk};

use super::*;

const MODELS: [(&str, &str, &str); 3] = [
    ("Qwen3.5-4B", "Qwen/Qwen3.5-4B", "Qwen team"),
    (
        "PP-DocLayoutV3",
        "PaddlePaddle/PP-DocLayoutV3",
        "PaddlePaddle Authors",
    ),
    (
        "PP-OCRv6",
        "PaddlePaddle/PP-OCRv6_small_det",
        "PaddlePaddle Authors",
    ),
];

fn licences() -> Vec<LicenceFile> {
    let files = MODELS.map(|(model, page, licensor)| LicenceFile {
        model: model.to_owned(),
        page: format!("https://huggingface.co/{page}"),
        licence: "Apache-2.0".to_owned(),
        licensor: licensor.to_owned(),
    });
    files.into()
}

pub fn missing() -> ModelState {
    ModelState {
        installed: false,
        size_bytes: 0,
        folder: Some("/Users/mia/Library/Application Support/notedown/models".to_owned()),
        files: Vec::new(),
        pulling: false,
        progress: None,
        problem: None,
        old_files: false,
        old_bytes: 0,
    }
}

pub fn installed() -> ModelState {
    let files = [
        "Qwen3.5-4B-Q4_K_M.gguf",
        "mmproj-F16.gguf",
        "PP-DocLayoutV3.onnx",
        "PP-OCRv6_small_det.onnx",
    ];
    ModelState {
        installed: true,
        size_bytes: 3_600_000_000,
        files: files.map(str::to_owned).into(),
        ..missing()
    }
}

fn progress() -> Progress {
    Progress {
        file: "Qwen3.5-4B-Q4_K_M.gguf".to_owned(),
        done: 1_300_000_000,
        total: 3_600_000_000,
    }
}

/// What the core answers when all is there.
pub fn well(ask: &ModelAsk) -> ModelAnswer {
    match ask {
        ModelAsk::Read(number) => ModelAnswer::Read(*number, Some(installed())),
        ModelAsk::Licences => ModelAnswer::Licences(Ok(licences())),
        ModelAsk::Download => ModelAnswer::Started(Ok(())),
        ModelAsk::Pause => ModelAnswer::Is(Ok(missing())),
        ModelAsk::Remove | ModelAsk::CleanOld => ModelAnswer::Is(Ok(missing())),
    }
}

fn config() -> AppConfig {
    AppConfig {
        markdown_dirs: [("mia".to_owned(), "/Users/mia/Documents/Markdown".into())].into(),
        ..super::config()
    }
}

/// The page with this state of the model.
fn page_with(state: ModelState) -> Settings {
    answered(&state, &Ok(licences()))
}

fn answered(state: &ModelState, licences: &Result<Vec<LicenceFile>, String>) -> Settings {
    let mut settings = Settings::new(config(), PROGRAM.to_owned());
    for ask in settings.open(SettingsPage::Ocr) {
        let answer = match &ask {
            Ask::Model(ModelAsk::Read(number)) => ModelAnswer::Read(*number, Some(state.clone())),
            Ask::Model(ModelAsk::Licences) => ModelAnswer::Licences(licences.clone()),
            _ => panic!("the page asks for something else"),
        };
        settings.answer(Answer::Model(answer), NOW);
    }
    settings
}

fn page() -> Settings {
    page_with(installed())
}

fn shown_with(settings: Settings, status: &Status) -> Shown {
    Shown::new(
        Theme::Light,
        whole(1000.0),
        settings,
        Some(status),
        &config(),
    )
}

fn shown(state: ModelState) -> Shown {
    shown_with(page_with(state), &super::well())
}

fn paused() -> Status {
    let mut now = super::well();
    facts::paused(&mut now, "OCR paused until 14:32");
    now
}

fn refused() -> Status {
    let mut now = super::well();
    now.ocr.token_refused = true;
    now.existing.pipeline = true;
    now.ocr.line = "The server no longer accepts the OCR's login. Connect again in Notedown \
                    Settings > OCR."
        .to_owned();
    now
}

#[test]
fn pictures_of_the_page() {
    let mut results = SnapshotResults::new();
    let config = config();
    let well = super::well();
    both_sizes(&mut results, "ocr", &config, Some(&well), page);
    let mut picture = |name: &str, height: f32, status: &Status, make: &dyn Fn() -> Settings| {
        let size = whole(height);
        pictures(&mut results, name, size, &config, Some(status), make);
    };
    let mut busy = super::well();
    busy.ocr.line = "12 pages waiting".to_owned();
    busy.ocr.in_work = Some(InWork {
        note: "Garden plan".to_owned(),
        path: "NOTE/Note/Garden plan.note".to_owned(),
        started_ms: NOW,
        page: 2,
        pages: 5,
    });
    busy.ocr.last_error = Some(LastError {
        text: "The model did not answer in time.".to_owned(),
        code: None,
        at_ms: NOW - 5 * facts::MINUTE,
    });
    picture("ocr-whole", 1200.0, &busy, &|| {
        page_with(ModelState {
            old_files: true,
            old_bytes: 2_700_000_000,
            ..installed()
        })
    });
    picture("ocr-missing", 900.0, &well, &|| page_with(missing()));
    picture("ocr-licences", 900.0, &well, &|| {
        let why = "The licences are not known: notedown did not answer.";
        answered(&missing(), &Err(why.to_owned()))
    });
    picture("ocr-loads", 900.0, &well, &|| {
        page_with(ModelState {
            pulling: true,
            size_bytes: 1_300_000_000,
            progress: Some(progress()),
            ..missing()
        })
    });
    picture("ocr-partly", 900.0, &well, &|| {
        page_with(ModelState {
            size_bytes: 1_300_000_000,
            ..missing()
        })
    });
    picture("ocr-error", 900.0, &well, &|| {
        let mut settings = page_with(missing());
        settings.download_model();
        let why = "The download stopped: the disk is full.";
        settings.answer(
            Answer::Model(ModelAnswer::Started(Err(why.to_owned()))),
            NOW,
        );
        settings
    });
    picture("ocr-paused", 500.0, &paused(), &page);
    let mut folder = super::well();
    folder.pipeline.state = ChildState::Backoff {
        until_ms: NOW + 4_000,
        last_error: "error: invalid --markdown-dir: /Volumes/Stick is not there".to_owned(),
    };
    picture("ocr-markdown-error", 500.0, &folder, &page);
    picture("ocr-remove", 1100.0, &well, &|| {
        let mut settings = page();
        settings.ask_model(Question::Remove);
        settings
    });
    let remote = AppConfig {
        markdown_dirs: config.markdown_dirs.clone(),
        ..remote()
    };
    let size = whole(600.0);
    pictures(
        &mut results,
        "ocr-connect",
        size,
        &remote,
        Some(&refused()),
        page,
    );
}

#[test]
fn the_menu_pauses_and_resume_takes_its_focus() {
    let mut shown = shown(installed());
    shown.tab_to("Pause OCR");
    press(&mut shown.window, Key::Enter);
    press(&mut shown.window, Key::ArrowDown);
    press(&mut shown.window, Key::ArrowDown);
    press(&mut shown.window, Key::Enter);
    let asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    assert!(matches!(
        asked[..],
        [Action::Ask(Ask::Ocr(OcrAsk::Pause(PauseChoice::OneHour)))]
    ));
    assert_eq!(shown.focused().as_deref(), Some("Pause OCR"));
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty(), "one at a time");
    shown.answer(Answer::Ocr(OcrAnswer::Paused(Ok(()))));
    shown.status(&paused(), &config());
    assert!(heard(&shown).contains("OCR paused until 14:32"));
    assert_eq!(shown.focused().as_deref(), Some("Resume OCR Now"));
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["Resume"]);
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    shown.answer(Answer::Ocr(OcrAnswer::Resumed(Ok(()))));
    shown.status(&super::well(), &config());
    assert_eq!(shown.focused().as_deref(), Some("Pause OCR"));
}

#[test]
fn the_queue_says_what_it_does_and_what_failed() {
    let mut shown = shown(installed());
    assert!(heard(&shown).contains("Caught up"));
    let mut busy = super::well();
    busy.ocr.line = "12 pages waiting".to_owned();
    busy.ocr.last_error = Some(LastError {
        text: "The model did not answer in time.".to_owned(),
        code: None,
        at_ms: NOW - 5 * facts::MINUTE,
    });
    shown.status(&busy, &config());
    let heard = heard(&shown);
    for text in [
        "12 pages waiting",
        "Last error",
        "The model did not answer in time.",
        "5\u{a0}min ago",
    ] {
        assert!(heard.contains(text), "{text}");
    }
}

/// Without a set up OCR there is nothing to pause. When something else is missing, the button says what.
#[test]
fn pause_is_off_with_its_reason_or_not_there() {
    let mut shown = shown(installed());
    assert!(shown.has("Pause OCR"));
    let mut now = super::well();
    now.pipeline.state = ChildState::NotConnected;
    shown.status(&now, &config());
    let why = "The OCR is not connected yet";
    let button = shown
        .window
        .get_by_role_and_label(Role::Button, "Pause OCR");
    assert!(button.accesskit_node().is_disabled());
    assert_eq!(button.accesskit_node().description().as_deref(), Some(why));
}

#[test]
fn the_markdown_folder_is_chosen_and_shown() {
    let mut shown = shown(installed());
    shown.click("Choose...");
    shown.click("Show in Finder");
    assert_eq!(shown.asked(), ["ChooseMarkdown", "ShowFolder"]);
    assert!(heard(&shown).contains("/Users/mia/Documents/Markdown"));
    shown.answer(Answer::MarkdownFolder("/Users/mia/Notes".into()));
    // Nothing else while it is saved. The button that was pressed keeps the focus.
    shown.asked();
    shown.click("Choose...");
    assert!(shown.asked().is_empty() && !shown.has("Show in Finder"));
    let why = "Choose a folder outside the Notedown data folder.";
    shown.answer(Answer::Ocr(OcrAnswer::FolderSet(Err(why.to_owned()))));
    assert!(shown.has("Choose...") && shown.has("Show in Finder"));
    assert_eq!(read_out(&shown), [why]);
}

/// Nobody downloads before the licences are on the screen.
#[test]
fn download_waits_for_the_licences() {
    let mut settings = Settings::new(config(), PROGRAM.to_owned());
    let asks = settings.open(SettingsPage::Ocr);
    let Some(Ask::Model(ModelAsk::Read(number))) = asks.first() else {
        panic!()
    };
    let read = ModelAnswer::Read(*number, Some(missing()));
    settings.answer(Answer::Model(read), NOW);
    let mut shown = shown_with(settings, &super::well());
    assert!(heard(&shown).contains("Reading the licences..."));
    assert!(!shown.has("Download"));
    let why = "The licences are not known: no answer.";
    shown.answer(Answer::Model(ModelAnswer::Licences(Err(why.to_owned()))));
    assert!(heard(&shown).contains(why) && !shown.has("Download"));
    shown.tab_to("Retry");
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["Licences"]);
    shown.answer(Answer::Model(ModelAnswer::Licences(Ok(licences()))));
    let line = "Licences: Qwen3.5-4B (Qwen team): Apache-2.0; PP-DocLayoutV3 and PP-OCRv6 \
                (PaddlePaddle Authors): Apache-2.0";
    assert!(heard(&shown).contains(line));
    assert!(shown.has("Download"));
    // The button is gone. What can be done now has the focus.
    assert_eq!(shown.focused().as_deref(), Some("Download"));
}

#[test]
fn each_model_opens_its_page() {
    let mut shown = shown(installed());
    for (name, page, _) in MODELS {
        shown.tab_to(name);
        press(&mut shown.window, Key::Enter);
        let asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
        let [Action::Ask(Ask::OpenPage(opened))] = &asked[..] else {
            panic!("{name}")
        };
        assert_eq!(*opened, format!("https://huggingface.co/{page}"));
    }
    // The mouse does the same, and only on the words of the link.
    let place = shown
        .window
        .get_by_role_and_label(Role::Link, "PP-OCRv6")
        .rect();
    shown.window.hover_at(place.center());
    shown.window.run();
    shown.window.drag_at(place.center());
    shown.window.drop_at(place.center());
    shown.window.run();
    assert_eq!(shown.asked(), ["OpenPage"]);
    shown.answer(Answer::PageNotOpened(
        "The browser did not open.".to_owned(),
    ));
    assert_eq!(read_out(&shown), ["The browser did not open."]);
}

/// A link that goes on in the next line can be pressed in both.
#[test]
fn a_link_over_two_lines_works_in_each() {
    let mut files = licences();
    files.truncate(1);
    files[0].model = ["Garden"; 14].join(" ");
    let mut shown = shown_with(answered(&installed(), &Ok(files)), &super::well());
    let words = shown.place("Qwen3.5-4B reads your notes on your Mac.");
    let link = shown.window.get_by_role(Role::Link).rect();
    assert!(link.width() < 600.0);
    for below in [32.0, 49.0] {
        let at = egui::pos2(words.left() + 80.0, words.bottom() + below);
        shown.window.drag_at(at);
        shown.window.drop_at(at);
        shown.window.run();
        assert_eq!(shown.asked(), ["OpenPage"], "{below}");
    }
}

#[test]
fn the_download_starts_pauses_and_goes_on() {
    let mut shown = shown(missing());
    shown.tab_to("Download");
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["Download"]);
    assert_eq!(shown.focused().as_deref(), Some("Pause"));
    assert!(heard(&shown).contains("Starting..."));
    shown.answer(Answer::Model(ModelAnswer::Started(Ok(()))));
    let news = ModelEvent::Progress(progress());
    shown.settings.borrow_mut().hear_model(news);
    shown.window.run();
    assert!(heard(&shown).contains("1.3\u{a0}GB of 3.6\u{a0}GB"));
    let bar = Role::ProgressIndicator;
    let bar = shown
        .window
        .get_by_role_and_label(bar, "Download of the model");
    assert_eq!(bar.accesskit_node().numeric_value(), Some(36.0));
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["PauseDownload"]);
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    let partly = ModelState {
        size_bytes: 1_300_000_000,
        ..missing()
    };
    shown.answer(Answer::Model(ModelAnswer::Is(Ok(partly))));
    assert!(heard(&shown).contains("Partly downloaded"));
    assert_eq!(shown.focused().as_deref(), Some("Download"));
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["Download"]);
}

/// Who watched the download with the focus on "Pause" goes on with a control that deletes nothing.
#[test]
fn after_the_download_the_focus_is_on_nothing_that_deletes() {
    let mut shown = shown(missing());
    shown.tab_to("Download");
    press(&mut shown.window, Key::Enter);
    shown.answer(Answer::Model(ModelAnswer::Started(Ok(()))));
    let news = ModelEvent::Ready(installed());
    shown.settings.borrow_mut().hear_model(news);
    shown.window.run();
    assert!(heard(&shown).contains("Downloaded"));
    assert_eq!(shown.focused().as_deref(), Some("Free memory after"));
}

#[test]
fn remove_asks_and_return_keeps_the_model() {
    let mut shown = shown(installed());
    shown.tab_to("Remove...");
    press(&mut shown.window, Key::Enter);
    assert!(heard(&shown).contains("Remove the OCR model?"));
    assert_eq!(shown.focused().as_deref(), Some("Cancel"));
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    assert_eq!(shown.focused().as_deref(), Some("Remove..."));
    press(&mut shown.window, Key::Enter);
    press(&mut shown.window, Key::Escape);
    assert!(shown.settings.borrow().model.asks().is_none());
    press(&mut shown.window, Key::Enter);
    shown.click("Remove");
    assert_eq!(shown.asked(), ["Remove"]);
    assert_eq!(shown.focused().as_deref(), Some("Remove..."));
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    shown.answer(Answer::Model(ModelAnswer::Is(Ok(missing()))));
    assert!(heard(&shown).contains("Not downloaded"));
    assert_eq!(shown.focused().as_deref(), Some("Download"));
}

#[test]
fn the_old_files_are_deleted_after_yes() {
    let old = ModelState {
        old_files: true,
        old_bytes: 2_700_000_000,
        ..installed()
    };
    let mut shown = shown(old);
    shown.tab_to("Remove the old model files (2.7\u{a0}GB)");
    press(&mut shown.window, Key::Enter);
    let said = heard(&shown);
    assert!(said.contains("Delete the old model files of Notedown 0.1?"));
    assert!(said.contains("This frees 2.7\u{a0}GB. The new model stays."));
    shown.tab_to("Delete");
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["CleanOld"]);
    shown.answer(Answer::Model(ModelAnswer::Is(Ok(installed()))));
    assert!(!heard(&shown).contains("old model files"));
    assert_eq!(shown.focused().as_deref(), Some("Free memory after"));
}

#[test]
fn the_memory_is_free_after_the_chosen_time() {
    let mut shown = shown(installed());
    let value = |shown: &Shown| {
        let node = shown
            .window
            .get_by_role_and_label(Role::ComboBox, "Free memory after");
        node.accesskit_node().value()
    };
    assert_eq!(value(&shown).as_deref(), Some("5 min"));
    shown.tab_to("Free memory after");
    press(&mut shown.window, Key::Enter);
    press(&mut shown.window, Key::ArrowDown);
    press(&mut shown.window, Key::Enter);
    let asked = shown.asked.borrow_mut().pop();
    assert!(matches!(
        asked,
        Some(Action::Ask(Ask::Ocr(OcrAsk::SetIdle(15))))
    ));
    assert_eq!(value(&shown).as_deref(), Some("15 min"));
    let why = "The settings were not saved: the disk is full.";
    shown.answer(Answer::Ocr(OcrAnswer::Idle(Err(why.to_owned()))));
    assert_eq!(value(&shown).as_deref(), Some("5 min"));
    assert_eq!(read_out(&shown), [why]);
}

#[test]
fn the_ocr_connects_again_with_the_password() {
    let config = AppConfig {
        markdown_dirs: config().markdown_dirs,
        ..remote()
    };
    let mut shown = Shown::new(
        Theme::Light,
        whole(1000.0),
        page(),
        Some(&refused()),
        &config,
    );
    assert!(heard(&shown).contains("Enter the password to connect again."));
    assert!(!shown.has("Connect again"), "without a password");
    type_into(&mut shown, "Password", "korrekt-pferd");
    assert!(!heard(&shown).contains("korrekt"));
    press(&mut shown.window, Key::Enter);
    let asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    let [Action::Ask(Ask::Ocr(OcrAsk::Connect(password)))] = &asked[..] else {
        panic!()
    };
    assert_eq!(password.one_line(), Ok("korrekt-pferd"));
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    shown.answer(Answer::Ocr(OcrAnswer::Connected(Err(
        WRONG_LOGIN.to_owned()
    ))));
    assert_eq!(read_out(&shown), [WRONG_LOGIN]);
    assert_eq!(shown.focused().as_deref(), Some("Password"));
    type_into(&mut shown, "Password", "second");
    shown.click("Connect again");
    assert_eq!(shown.asked(), ["Connect"]);
    assert_eq!(shown.focused().as_deref(), Some("Password"));
    shown.answer(Answer::Ocr(OcrAnswer::Connected(Ok(()))));
    shown.status(&super::well(), &config);
    let done = "The OCR on this Mac is connected to the server.";
    assert_eq!(read_out(&shown), [done]);
    assert!(!shown.has("Connect again"));
}

/// A download can take an hour.
#[test]
fn a_download_that_runs_draws_nothing_between_two_numbers() {
    let mut shown = shown(missing());
    shown.settings.borrow_mut().download_model();
    shown.window.run();
    assert_eq!(next_frame(&shown), std::time::Duration::MAX);
    let news = ModelEvent::Progress(progress());
    shown.settings.borrow_mut().hear_model(news);
    shown.window.step();
    assert_eq!(next_frame(&shown), std::time::Duration::MAX);
}
