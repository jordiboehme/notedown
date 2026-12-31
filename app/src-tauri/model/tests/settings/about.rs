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

const READY: &str = "Notedown 0.4.0 is ready. Update opens the page where you can download it.";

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
        (not_installed("x"), true, true),
    ];
    for (state, checks, offers) in all {
        let mut settings = open(local(), SettingsPage::About);
        settings.update(state.clone(), None);
        assert_eq!(settings.about.can_check(), checks, "{state:?}");
        assert_eq!(settings.about.offers_update(), offers, "{state:?}");
        assert_eq!(settings.check_update().len(), usize::from(checks));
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

/// Until Notedown installs it itself, the page of the newest release opens.
#[test]
fn update_opens_the_download_page() {
    let mut settings = open(local(), SettingsPage::About);
    settings.update(UpdateState::Idle, Some("0.4.0".to_owned()));
    assert!(settings.about.offers_update());
    let asks = settings.open_link(Link::Download);
    assert!(matches!(asks[..], [Ask::Open(Link::Download)]));
    let page = "https://github.com/jordiboehme/notedown/releases/latest";
    assert_eq!(Link::Download.url(), page);
}
