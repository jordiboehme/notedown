use notedown_app_core::links::ABOUT_LINKS;
use notedown_app_core::update::UpdateState;
use notedown_app_model::SettingsPage;
use notedown_app_model::settings::about::{FOOTER, MOTTO, update_line};
use notedown_app_model::settings::{Ask, Link};

use super::*;

fn found() -> UpdateState {
    UpdateState::Found {
        version: "0.4.0".to_owned(),
        notes: Some("Faster sync.".to_owned()),
    }
}

fn failed(reason: &str) -> UpdateState {
    UpdateState::Failed {
        reason: reason.to_owned(),
    }
}

fn not_installed(reason: &str) -> UpdateState {
    UpdateState::InstallFailed {
        version: "0.4.0".to_owned(),
        reason: reason.to_owned(),
    }
}

fn installing() -> UpdateState {
    UpdateState::Installing {
        version: "0.4.0".to_owned(),
    }
}

fn loads(done: u64, total: Option<u64>) -> UpdateState {
    UpdateState::Downloading {
        version: "0.4.0".to_owned(),
        done,
        total,
    }
}

fn asks() -> UpdateState {
    UpdateState::Asks {
        version: "0.4.0".to_owned(),
    }
}

fn not_writable() -> UpdateState {
    UpdateState::NotWritable {
        version: "0.4.0".to_owned(),
        reason: "you have no right to change the folder of Notedown".to_owned(),
    }
}

const READY: &str =
    "Notedown 0.4.0 is ready. Install it now? Notedown starts again after the update.";

#[test]
fn the_page_has_the_motto_the_links_and_the_footer() {
    assert_eq!(MOTTO, "Written by hand. Read by machine.");
    let links = [Link::Support, Link::GitHub];
    assert_eq!(links.map(Link::title), ["Support Me", "GitHub"]);
    assert_eq!(links.map(Link::url), ABOUT_LINKS);
    assert_eq!(
        FOOTER,
        [
            "Powered by llama.cpp, Qwen and PaddlePaddle models",
            "Handwriting by Gargot and Ductus by Daniel Yordanov, learned from the IAM database",
            "Created with love by Jordi Böhme, AGPL-3.0",
        ]
    );
}

#[test]
fn each_state_of_an_update_has_its_line() {
    let line = |state: &UpdateState| update_line(state, None).unwrap_or_default();
    assert_eq!(line(&UpdateState::Idle), "");
    assert_eq!(line(&UpdateState::Checking), "Checking for an update...");
    assert_eq!(line(&found()), READY);
    assert_eq!(line(&UpdateState::UpToDate), "Notedown is up to date.");
    let text = "Installing Notedown 0.4.0. Notedown starts again after the update.";
    assert_eq!(line(&installing()), text);
    let text = "Notedown 0.4.0 could not be installed: you have no right to change the folder of \
                Notedown. Download it and move it to the Applications folder.";
    assert_eq!(line(&not_writable()), text);
    // The question has its own words.
    assert_eq!(line(&asks()), "");
}

#[test]
fn a_download_says_how_much_is_there() {
    for (done, total, text) in [
        (0, Some(34_000_000), "Downloading, 0 of 34 MB"),
        (12_900_000, Some(34_000_000), "Downloading, 12 of 34 MB"),
        // Never more than all of it, and never all of it before the end.
        (33_999_999, Some(34_000_001), "Downloading, 33 of 35 MB"),
        (12_000_000, None, "Downloading, 12 MB"),
        (5, Some(0), "Downloading, 0 MB"),
    ] {
        assert_eq!(
            update_line(&loads(done, total), None).as_deref(),
            Some(text)
        );
    }
    let mut settings = open(local(), SettingsPage::About);
    settings.update(loads(1, Some(4)), None);
    assert_eq!(settings.about.progress(), Some(Some(0.25)));
    settings.update(loads(1, None), None);
    assert_eq!(settings.about.progress(), Some(None));
    settings.update(loads(1, Some(0)), None);
    assert_eq!(settings.about.progress(), Some(None));
    settings.update(installing(), None);
    assert_eq!(settings.about.progress(), None);
}

/// Else it would read out each MB.
#[test]
fn voiceover_hears_once_of_a_download() {
    let mut settings = open(local(), SettingsPage::About);
    for done in [0, 1_000_000, 9_000_000] {
        settings.update(loads(done, Some(10_000_000)), None);
        assert_eq!(settings.about.said(), "Downloading Notedown 0.4.0.");
    }
    settings.update(found(), None);
    assert_eq!(settings.about.said(), READY);
}

#[test]
fn a_running_job_asks_before_the_update() {
    let mut settings = open(local(), SettingsPage::About);
    assert_eq!(settings.about.question(), None);
    assert!(settings.answer_update(true).is_empty(), "nobody asked");
    settings.update(asks(), None);
    let question = settings.about.question();
    assert_eq!(question.as_deref(), Some("Install Notedown 0.4.0 now?"));
    assert!(matches!(
        settings.answer_update(true)[..],
        [Ask::AnswerUpdate(true)]
    ));
    assert!(matches!(
        settings.answer_update(false)[..],
        [Ask::AnswerUpdate(false)]
    ));
}

#[test]
fn a_reason_ends_with_one_period_and_is_never_empty() {
    let start = "The update could not be checked: ";
    for (reason, end) in [
        ("the server did not answer", "the server did not answer."),
        ("no answer...", "no answer."),
        (" two\nlines. ", "two lines."),
        ("  ", "no reason given."),
        (".", "no reason given."),
    ] {
        let said = update_line(&failed(reason), None);
        assert_eq!(said, Some(format!("{start}{end}")));
    }
    let said = update_line(&not_installed("the signature does not match."), None);
    let text = "Notedown 0.4.0 could not be installed: the signature does not match.";
    assert_eq!(said.as_deref(), Some(text));
}

#[test]
fn a_version_of_an_earlier_run_is_still_ready() {
    let said = update_line(&UpdateState::Idle, Some("0.4.0"));
    assert_eq!(said.as_deref(), Some(READY));
    // The newer word counts.
    let said = update_line(&UpdateState::UpToDate, Some("0.4.0"));
    assert_eq!(said.as_deref(), Some("Notedown is up to date."));
}

#[test]
fn a_check_waits_for_the_one_that_runs_and_for_an_install() {
    let all = [
        (UpdateState::Idle, true, false),
        (UpdateState::Checking, false, false),
        (found(), true, true),
        (UpdateState::UpToDate, true, false),
        (failed("x"), true, false),
        (installing(), false, false),
        (loads(1, None), false, false),
        // A question that nobody sees does not stop the search.
        (asks(), true, false),
        // The same place would say no again.
        (not_writable(), true, false),
        (not_installed("x"), true, true),
    ];
    for (state, checks, offers) in all {
        let mut settings = open(local(), SettingsPage::About);
        settings.update(state.clone(), None);
        assert_eq!(settings.about.can_check(), checks, "{state:?}");
        assert_eq!(settings.about.can_install(), offers, "{state:?}");
        assert_eq!(settings.check_update().len(), usize::from(checks));
        let installs = settings.install_update();
        assert_eq!(installs.len(), usize::from(offers), "{state:?}");
        assert!(installs.iter().all(|ask| matches!(ask, Ask::InstallUpdate)));
        let text = update_line(&state, None).unwrap_or_default();
        assert!(!text.contains(['\u{2013}', '\u{2014}']), "{text}");
    }
}

#[test]
fn a_found_version_shows_its_notes() {
    let mut settings = open(local(), SettingsPage::About);
    assert_eq!(settings.about.notes(), None);
    settings.update(found(), Some("0.4.0".to_owned()));
    assert_eq!(settings.about.notes(), Some("Faster sync."));
    settings.update(UpdateState::UpToDate, None);
    assert_eq!(settings.about.notes(), None);
}

#[test]
fn the_button_says_what_it_does() {
    for (state, name, is_installing) in [
        (found(), "Install", false),
        (loads(1, None), "Downloading...", true),
        (installing(), "Installing...", true),
        (asks(), "Install", false),
        (not_installed("x"), "Try Again", false),
    ] {
        let mut settings = open(local(), SettingsPage::About);
        settings.update(state.clone(), None);
        assert_eq!(settings.about.install_button(), name);
        assert_eq!(settings.about.is_installing(), is_installing, "{state:?}");
    }
}

/// The way on when Notedown cannot do it itself.
#[test]
fn after_a_failure_the_download_page_is_there() {
    let mut settings = open(local(), SettingsPage::About);
    for (state, offers) in [
        (UpdateState::Idle, false),
        (found(), false),
        (failed("x"), false),
        (installing(), false),
        (not_installed("x"), true),
        (not_writable(), true),
    ] {
        settings.update(state.clone(), Some("0.4.0".to_owned()));
        assert_eq!(settings.about.offers_page(), offers, "{state:?}");
        let is_bad = offers || matches!(state, UpdateState::Failed { .. });
        assert_eq!(settings.about.has_failed(), is_bad, "{state:?}");
    }
    let asks = settings.open_link(Link::Download);
    assert!(matches!(asks[..], [Ask::Open(Link::Download)]));
    assert_eq!(Link::Download.title(), "Open Download Page");
    let page = "https://github.com/jordiboehme/notedown/releases/latest";
    assert_eq!(Link::Download.url(), page);
}
