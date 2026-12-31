//! The settings: what each page shows, what a press asks of the core and what an answer changes.

#[path = "settings/about.rs"]
mod about;
#[path = "settings/account.rs"]
mod account;
#[path = "settings/agents.rs"]
mod agents;
mod common;
#[path = "settings/general.rs"]
mod general;
#[path = "settings/notifications.rs"]
mod notifications;
#[path = "settings/pages.rs"]
mod pages;
#[path = "settings/server.rs"]
mod server;
#[path = "settings/supernote.rs"]
mod supernote;

use common::NOW;
use notedown_app_core::config::{AppConfig, Mode};
use notedown_app_model::SettingsPage;
use notedown_app_model::settings::{Ask, Settings};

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
