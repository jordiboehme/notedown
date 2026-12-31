use notedown_app_core::config::NotificationChoices;
use notedown_app_core::links::NOTIFICATIONS_PANE;
use notedown_app_core::notify::deliver::Authorization;
use notedown_app_model::SettingsPage;
use notedown_app_model::settings::notifications::{Choice, FOOTER};
use notedown_app_model::settings::{Answer, Ask, Link, Tone};

use super::*;

const ALLOWED: &str = "Notedown may show notifications.";

fn choices(enabled: bool) -> NotificationChoices {
    NotificationChoices {
        enabled,
        sync: true,
        ocr: true,
        agent: false,
        problems: true,
    }
}

fn page(enabled: bool) -> Settings {
    let config = AppConfig {
        notifications: choices(enabled),
        ..local()
    };
    open(config, SettingsPage::Notifications)
}

/// The number of the read that was asked for.
fn number(asks: &[Ask]) -> u64 {
    match asks {
        [Ask::Permission(number)] => *number,
        _ => panic!("{asks:?}"),
    }
}

fn permission(settings: &Settings) -> Option<(&str, Tone, bool)> {
    let note = settings.notifications.permission()?;
    Some((note.text, note.tone, note.opens_settings))
}

#[test]
fn the_page_has_the_switch_and_one_row_per_event() {
    let settings = page(true);
    let rows = Choice::ALL.map(|choice| {
        let (on, can) = settings.notification(choice);
        (choice.title(), choice.note(), on, can)
    });
    let needs = "The server does not answer, the OCR stopped or the Supernote has not synced for \
                 7 days.";
    let ready = "How many notes are ready to read.";
    assert_eq!(
        rows,
        [
            ("Show notifications", "", true, true),
            (
                "The Supernote synced",
                "How many files changed.",
                true,
                true
            ),
            ("OCR is done", ready, true, true),
            (
                "An agent read new notes",
                "Which agent read them.",
                false,
                true
            ),
            ("Something needs attention", needs, true, true),
        ]
    );
    let foot = "The dot on the menu bar icon shows problems also with notifications off.";
    assert_eq!(FOOTER, foot);
}

#[test]
fn the_events_are_off_while_the_switch_is_off_and_keep_their_choice() {
    let settings = page(false);
    let rows = Choice::ALL.map(|choice| settings.notification(choice));
    assert_eq!(
        rows,
        [
            (false, true),
            (true, false),
            (true, false),
            (false, false),
            (true, false)
        ]
    );
}

#[test]
fn it_says_what_macos_allows() {
    let mut settings = page(true);
    assert_eq!(permission(&settings), None);
    let denied = "Turned off in System Settings. Open System Settings to allow Notedown.";
    let unknown = "Notedown asks when you turn this on.";
    let unavailable = "Notifications need the installed app.";
    for (allowed, text, tone, opens) in [
        (Authorization::Allowed, ALLOWED, Tone::Plain, false),
        (Authorization::Denied, denied, Tone::Bad, true),
        (Authorization::Unknown, unknown, Tone::Plain, false),
        (Authorization::Unavailable, unavailable, Tone::Plain, false),
    ] {
        let asked = number(&settings.front());
        settings.answer(Answer::Permission(asked, allowed), NOW);
        assert_eq!(permission(&settings), Some((text, tone, opens)));
    }
    assert_eq!(Link::NotificationSettings.url(), NOTIFICATIONS_PANE);
}

#[test]
fn a_change_sends_all_five_and_shows_at_once() {
    let mut settings = page(true);
    let asks = settings.set_notification(Choice::Agent, true);
    let all = NotificationChoices {
        agent: true,
        ..choices(true)
    };
    assert!(matches!(asks[..], [Ask::SetNotifications(sent)] if sent == all));
    assert_eq!(settings.notification(Choice::Agent), (true, true));
    // Nothing else can be changed while it saves. The one that saves keeps the focus.
    for choice in Choice::ALL {
        assert_eq!(settings.notification(choice).1, choice == Choice::Agent);
        assert_eq!(said(&settings.set_notification(choice, false)), NOTHING);
    }
    settings.know(AppConfig {
        notifications: all,
        ..local()
    });
    settings.answer(Answer::Notifications(Ok(Authorization::Allowed)), NOW);
    assert_eq!(settings.notification(Choice::Agent), (true, true));
    assert_eq!(permission(&settings), Some((ALLOWED, Tone::Plain, false)));
}

#[test]
fn a_change_that_fails_goes_back_and_says_why() {
    let mut settings = page(false);
    settings.set_notification(Choice::Show, true);
    assert_eq!(settings.notification(Choice::Show), (true, true));
    let why = "the config was not saved: the disk is full";
    settings.answer(Answer::Notifications(Err(why.to_owned())), NOW);
    assert_eq!(settings.notification(Choice::Show), (false, true));
    assert_eq!(settings.notifications.problem(), Some(why));
    settings.set_notification(Choice::Show, true);
    assert_eq!(settings.notifications.problem(), None);
}

#[test]
fn an_event_needs_the_switch() {
    let mut settings = page(false);
    let asks = settings.set_notification(Choice::Sync, false);
    assert_eq!(said(&asks), NOTHING);
}

#[test]
fn a_read_that_a_change_overtook_is_old() {
    let mut settings = page(true);
    let old = number(&settings.front());
    settings.set_notification(Choice::Sync, false);
    settings.answer(Answer::Permission(old, Authorization::Denied), NOW);
    assert_eq!(permission(&settings), None);
    // Nothing is read while the change runs.
    assert_eq!(said(&settings.front()), NOTHING);
    settings.answer(Answer::Notifications(Ok(Authorization::Allowed)), NOW);
    settings.answer(Answer::Permission(old, Authorization::Denied), NOW);
    assert_eq!(permission(&settings), Some((ALLOWED, Tone::Plain, false)));
}
