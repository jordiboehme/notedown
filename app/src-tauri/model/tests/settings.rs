//! The settings: what each page shows, what a press asks of the core and what an answer changes.

#[path = "settings/about.rs"]
mod about;
#[path = "settings/account.rs"]
mod account;
#[path = "settings/address.rs"]
mod address;
#[path = "settings/agents.rs"]
mod agents;
#[path = "settings/checklist.rs"]
mod checklist;
mod common;
#[path = "settings/general.rs"]
mod general;
#[path = "settings/hand.rs"]
mod hand;
#[path = "settings/import_flow.rs"]
mod import_flow;
#[path = "settings/import_random.rs"]
mod import_random;
#[path = "settings/model_files.rs"]
mod model_files;
#[path = "settings/notifications.rs"]
mod notifications;
#[path = "settings/ocr.rs"]
mod ocr;
#[path = "settings/pages.rs"]
mod pages;
#[path = "settings/server.rs"]
mod server;
#[path = "settings/setup.rs"]
mod setup;
#[path = "settings/supernote.rs"]
mod supernote;

use common::NOW;
use notedown_app_core::config::{AppConfig, Mode};
use notedown_app_model::SettingsPage;
use notedown_app_model::settings::notifications::Choice;
use notedown_app_model::settings::server::Run;
use notedown_app_model::settings::{Answer, Ask, Link, Settings, Tone};

const PROGRAM: &str = "/Applications/Notedown.app/Contents/MacOS/notedown";

/// On this Mac, and somebody is logged in.
fn local() -> AppConfig {
    AppConfig {
        mode: Mode::Local,
        data_dir: "/Users/mia/notedown-data".into(),
        account: Some("mia".to_owned()),
        email: Some("mia@example.com".to_owned()),
        ..AppConfig::default()
    }
}

/// On another machine, and somebody is logged in.
fn remote() -> AppConfig {
    AppConfig {
        mode: Mode::Remote,
        server_url: Some("http://192.168.1.20:19072".to_owned()),
        ..local()
    }
}

fn nobody(config: AppConfig) -> AppConfig {
    AppConfig {
        account: None,
        email: None,
        ..config
    }
}

/// The window, open at `page`.
fn open(config: AppConfig, page: SettingsPage) -> Settings {
    let mut settings = Settings::new(config, PROGRAM.to_owned());
    settings.open(page);
    settings
}

/// What was asked, in words.
fn said(asks: &[Ask]) -> Vec<String> {
    asks.iter().map(|ask| format!("{ask:?}")).collect()
}

const NOTHING: [&str; 0] = [];

/// Whatever goes wrong while the app does something: the page is free again, and says so.
#[test]
fn what_gets_lost_leaves_no_page_busy() {
    let lost = |settings: &mut Settings, asks: Vec<Ask>| {
        assert_eq!(asks.len(), 1);
        settings.answer(asks[0].lost(), NOW);
    };
    let mut settings = open(local(), SettingsPage::General);
    settings.answer(Answer::AtLogin(0, false), NOW);
    let asks = settings.set_at_login(true);
    lost(&mut settings, asks);
    assert_eq!(settings.general.at_login(), (false, true));
    assert_eq!(settings.general.note().1, Tone::Bad);
    assert_eq!(settings.set_at_login(true).len(), 1);

    let asks = settings.set_notification(Choice::Show, true);
    lost(&mut settings, asks);
    assert_eq!(settings.notification(Choice::Show), (false, true));
    assert!(settings.notifications.problem().is_some());

    settings.open(SettingsPage::Server);
    let asks = vec![Ask::Logs];
    lost(&mut settings, asks);
    assert!(
        settings.next_ms(NOW, &common::Utc).is_some(),
        "it reads them again"
    );
    let asks = settings.run(Run::Start);
    lost(&mut settings, asks);
    assert!(settings.server.can_run() && settings.server.run_note().is_some());
    settings.server.form.folder = "/Users/mia/other".to_owned();
    settings.save_place();
    let asks = settings.leave_server();
    lost(&mut settings, asks);
    assert!(!settings.server.saves());
    assert_eq!(settings.server.save_note().1, Tone::Bad);

    let password = notedown_app_core::login::Password::new("x");
    let asks = settings.log_in(password);
    lost(&mut settings, asks);
    assert!(!settings.account.logs_in());
    assert_eq!(settings.login_note().1, Tone::Bad);
    settings.log_out();
    let asks = settings.leave_account();
    lost(&mut settings, asks);
    assert!(!settings.account.logs_out());
    assert_eq!(settings.logout_note().1, Tone::Bad);

    let asks = settings.open_link(Link::GitHub);
    lost(&mut settings, asks);
    assert!(settings.not_opened().is_some());
}
