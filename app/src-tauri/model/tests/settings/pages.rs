use notedown_app_core::login::Password;
use notedown_app_model::SettingsPage;
use notedown_app_model::settings::pages::GROUPS;
use notedown_app_model::settings::{Answer, Ask, Link};

use super::*;

#[test]
fn the_pages_are_in_the_decided_order_and_groups() {
    let titles = SettingsPage::ALL.map(SettingsPage::title);
    assert_eq!(
        titles,
        [
            "General",
            "Notifications",
            "Supernote",
            "Agents",
            "OCR",
            "Handwriting",
            "Server",
            "Account",
            "Setup",
            "About",
        ]
    );
    let groups = GROUPS.map(|(name, pages)| {
        let ids: Vec<_> = pages.iter().map(|page| page.id()).collect();
        (name, ids.join(" "))
    });
    let notes = "supernote agents ocr handwriting".to_owned();
    assert_eq!(
        groups,
        [
            (None, "general notifications".to_owned()),
            (Some("Your notes"), notes),
            (Some("Connection"), "server account".to_owned()),
            (None, "setup about".to_owned()),
        ]
    );
    let all = GROUPS.iter().flat_map(|(_, pages)| *pages);
    assert!(all.eq(&SettingsPage::ALL));
}

/// What the page shows is read when it comes, and what somebody typed is gone with it.
#[test]
fn a_page_is_new_each_time() {
    let mut settings = Settings::new(local(), PROGRAM.to_owned());
    let asks = |settings: &mut Settings, page| said(&settings.open(page));
    assert_eq!(asks(&mut settings, SettingsPage::General), ["AtLogin"]);
    let asked = asks(&mut settings, SettingsPage::Notifications);
    assert_eq!(asked, ["Permission"]);
    assert_eq!(asks(&mut settings, SettingsPage::Server), ["Logs"]);
    settings.server.form.address = "http://typed".to_owned();
    settings.server.form.folder = "/typed".to_owned();
    assert_eq!(asks(&mut settings, SettingsPage::Account), ["HasLogin"]);
    settings.account.email = "typed".to_owned();
    for page in [
        SettingsPage::Supernote,
        SettingsPage::Agents,
        SettingsPage::About,
    ] {
        assert_eq!(asks(&mut settings, page), NOTHING);
        assert_eq!(settings.page(), page);
    }
    asks(&mut settings, SettingsPage::Server);
    assert_eq!(settings.server.form.address, "");
    assert_eq!(settings.server.form.folder, "/Users/mia/notedown-data");
    asks(&mut settings, SettingsPage::Account);
    assert_eq!(settings.account.email, "mia@example.com");
}

/// The page that is open is asked for again: a notice was clicked, or the window came to the front.
#[test]
fn what_is_typed_stays_while_the_page_stays() {
    let mut settings = open(local(), SettingsPage::Server);
    settings.server.form.folder = "/typed".to_owned();
    settings.show(SettingsPage::Server);
    settings.front();
    settings.know(remote());
    assert_eq!(settings.server.form.folder, "/typed");
}

#[test]
fn the_front_reads_what_macos_can_have_changed() {
    for (page, asks) in [
        (SettingsPage::General, "AtLogin"),
        (SettingsPage::Notifications, "Permission"),
    ] {
        let mut settings = open(local(), page);
        assert_eq!(said(&settings.front()), [asks]);
    }
    let mut settings = open(local(), SettingsPage::About);
    assert_eq!(said(&settings.front()), NOTHING);
}

/// The app before this one has the same links, but no page of a router.
#[test]
fn every_link_is_one_that_the_core_opens() {
    for link in Link::ALL {
        let url = link.url();
        let allows = notedown_app_core::links::allowed_link(&url, &[]);
        assert_eq!(allows, !matches!(link, Link::Router(_)), "{url}");
    }
    let flatcraft = Link::ALL
        .into_iter()
        .find(|link| link.title() == "Get FlatCraft");
    let url = flatcraft.map(Link::url);
    assert_eq!(url.as_deref(), Some("https://flatcraft.diy/"));
}

#[test]
fn a_link_that_does_not_open_says_so_until_the_next_try() {
    let mut settings = open(local(), SettingsPage::About);
    let asked = settings.open_link(Link::GitHub);
    assert!(matches!(asked[..], [Ask::Open(Link::GitHub)]));
    let why = "The browser did not open.";
    settings.answer(Answer::NotOpened(Link::GitHub, why.to_owned()), NOW);
    assert_eq!(settings.not_opened(), Some(why));
    settings.open_link(Link::Support);
    assert_eq!(settings.not_opened(), None);
    settings.answer(Answer::NotOpened(Link::Support, why.to_owned()), NOW);
    settings.show(SettingsPage::General);
    assert_eq!(settings.not_opened(), None);
}

/// No name, no path and no password gets into a log.
#[test]
fn nothing_of_the_user_is_in_debug() {
    let mut settings = open(local(), SettingsPage::Account);
    let asks = settings.log_in(Password::new("korrekt-pferd"));
    assert_eq!(asks.len(), 1);
    let text = format!("{settings:?} {asks:?}");
    for word in ["mia", "korrekt", "notedown-data"] {
        assert!(!text.contains(word), "{word} in {text}");
    }
}
