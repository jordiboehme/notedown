//! The settings window: a picture of each page, and what the mouse, the keyboard and VoiceOver do in it.

mod common;
#[path = "../../model/tests/common/mod.rs"]
mod facts;
#[path = "settings/handwriting.rs"]
mod handwriting;
#[path = "settings/ocr.rs"]
mod ocr;
#[path = "settings/setup.rs"]
mod setup;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use common::{THEMES, cmd, focused, press, window};
use egui::accesskit::{Live, Role};
use egui::{Key, Theme, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable, by};
use egui_kittest::{Harness, SnapshotResults};
use facts::{NOW, Utc, backoff, status};
use notedown_app_core::actions::{LoggedIn, ProcessLogs};
use notedown_app_core::config::{AppConfig, Mode, NotificationChoices};
use notedown_app_core::notify::deliver::Authorization;
use notedown_app_core::state::NEEDS_ADDRESS;
use notedown_app_core::status::{AgentStatus, ImportState, Status};
use notedown_app_core::update::UpdateState;
use notedown_app_model::SettingsPage;
use notedown_app_model::memory::OpensWith;
use notedown_app_model::settings::notifications::Choice;
use notedown_app_model::settings::server::{Run, Where};
use notedown_app_model::settings::{Answer, Ask, Link, Settings, Words};
use notedown_gui::metrics::{SETTINGS_MIN, SETTINGS_SIZE};
use notedown_gui::settings::{Action, Around, Window};

/// What the core says after a wrong password.
const WRONG_LOGIN: &str = "Wrong e-mail or password, or the account is locked for now.";
const PROGRAM: &str = "/Applications/Notedown.app/Contents/MacOS/notedown";

fn config() -> AppConfig {
    AppConfig {
        mode: Mode::Local,
        data_dir: "/Users/mia/notedown-data".into(),
        account: Some("mia".to_owned()),
        email: Some("mia@example.com".to_owned()),
        notifications: NotificationChoices {
            enabled: true,
            ..NotificationChoices::default()
        },
        ..AppConfig::default()
    }
}

fn remote() -> AppConfig {
    AppConfig {
        mode: Mode::Remote,
        server_url: Some("http://192.168.1.20:19072".to_owned()),
        ..config()
    }
}

fn nobody(config: AppConfig) -> AppConfig {
    AppConfig {
        account: None,
        email: None,
        ..config
    }
}

/// All is well, and there is something on every page.
fn well() -> Status {
    let mut now = status();
    now.server.device_urls = vec!["http://192.168.1.20:19072".to_owned()];
    now.account = Some(ImportState {
        imported: Some(true),
        app_data_imported: Some(true),
    });
    now.agents = vec![
        agent("Claude", Some(NOW - 5 * facts::MINUTE), "Up to date"),
        agent("Codex", None, "40+ notes behind"),
    ];
    now
}

fn agent(name: &str, read: Option<u64>, behind: &str) -> AgentStatus {
    AgentStatus {
        name: name.to_owned(),
        seq: 1,
        read_at_ms: read,
        acked_at_ms: read,
        notes_behind: 0,
        more: false,
        behind: behind.to_owned(),
    }
}

/// The window with all that it needs, and what it asked for.
struct Shown {
    settings: Rc<RefCell<Settings>>,
    asked: Rc<RefCell<Vec<Action>>>,
    words: Rc<RefCell<Words>>,
    window: Harness<'static>,
}

impl Shown {
    fn new(
        theme: Theme,
        size: Vec2,
        settings: Settings,
        status: Option<&Status>,
        config: &AppConfig,
    ) -> Self {
        let words = Words::new(status, config, NOW, &Utc);
        let words = Rc::new(RefCell::new(words));
        let settings = Rc::new(RefCell::new(settings));
        let asked = Rc::new(RefCell::new(Vec::new()));
        let (own, asks, says) = (settings.clone(), asked.clone(), words.clone());
        let mut open = Window::default();
        let opens_with = Cell::new(OpensWith::Last);
        let window = window(theme, size, move |ui| {
            let around = Around {
                words: &says.borrow(),
                opens_with: opens_with.get(),
                now_ms: NOW,
                local: &Utc,
            };
            for action in open.show(ui, &mut own.borrow_mut(), &around) {
                if let Action::OpensWith(one) = action {
                    opens_with.set(one);
                }
                asks.borrow_mut().push(action);
            }
        });
        Self {
            settings,
            asked,
            words,
            window,
        }
    }

    fn at(settings: Settings, config: &AppConfig) -> Self {
        Self::new(Theme::Light, SETTINGS_SIZE, settings, Some(&well()), config)
    }

    /// What the window asked for since the last time, in words.
    fn asked(&self) -> Vec<String> {
        let asked = self.asked.borrow_mut().drain(..).collect::<Vec<_>>();
        let words = |action: &Action| match action {
            Action::Ask(ask) => format!("{ask:?}"),
            Action::OpensWith(one) => format!("OpensWith({one:?})"),
            Action::OpenBin => "OpenBin".to_owned(),
        };
        asked.iter().map(words).collect()
    }

    fn click(&mut self, name: &str) {
        self.window
            .get_by_role_and_label(Role::Button, name)
            .click();
        self.window.run();
    }

    fn choose(&mut self, name: &str) {
        let part = self.window.get_by_role_and_label(Role::RadioButton, name);
        part.click();
        self.window.run();
    }

    /// Goes with Tab to the control with this name.
    fn tab_to(&mut self, name: &str) {
        for _ in 0..60 {
            if focused(&self.window).as_deref() == Some(name) {
                return;
            }
            press(&mut self.window, Key::Tab);
        }
        panic!("Tab does not get to {name}");
    }

    fn answer(&mut self, answer: Answer) {
        self.settings.borrow_mut().answer(answer, NOW);
        self.window.run();
    }

    /// Another status comes.
    fn status(&mut self, status: &Status, config: &AppConfig) {
        *self.words.borrow_mut() = Words::new(Some(status), config, NOW, &Utc);
        self.window.run();
    }

    fn focused(&self) -> Option<String> {
        focused(&self.window)
    }

    /// Whether there is a button with this name that can be pressed.
    fn has(&self, name: &str) -> bool {
        let mut all = self.window.query_all_by(|node| {
            node.role() == Role::Button && node.label().as_deref() == Some(name)
        });
        all.any(|node| !node.accesskit_node().is_disabled())
    }

    /// Where a text stands.
    fn place(&self, text: &str) -> egui::Rect {
        let shown = self.window.query_by_label(text);
        let shown = shown.or_else(|| self.window.query_by_value(text));
        shown.expect("a text on the page").rect()
    }
}

/// The settings, open at `page` with the answers of a Mac where all is well.
fn open(config: &AppConfig, page: SettingsPage) -> Settings {
    let mut settings = Settings::new(config.clone(), PROGRAM.to_owned());
    settings.know_address(facts::address::wifi());
    let asks = settings.open(page);
    for ask in asks {
        settings.answer(well_done(&ask, config), NOW);
    }
    settings
}

fn well_done(ask: &Ask, config: &AppConfig) -> Answer {
    match ask {
        Ask::AtLogin(number) => Answer::AtLogin(*number, true),
        Ask::Permission(number) => Answer::Permission(*number, Authorization::Allowed),
        Ask::HasLogin(number) => Answer::HasLogin(*number, config.account.is_some()),
        Ask::Logs => Answer::Logs(ProcessLogs {
            server: vec![
                "listening on 0.0.0.0:19072".to_owned(),
                "the device connected".to_owned(),
            ],
            pipeline: vec!["the store is up to date".to_owned()],
        }),
        Ask::Model(ask) => Answer::Model(ocr::well(ask)),
        Ask::Hand(place, ask) => Answer::Hand(*place, handwriting::well(ask)),
        _ => ask.lost(),
    }
}

/// Pictures in light and dark, at this size. `make` gives the settings anew for each.
fn pictures(
    results: &mut SnapshotResults,
    name: &str,
    size: Vec2,
    config: &AppConfig,
    status: Option<&Status>,
    make: impl Fn() -> Settings,
) {
    for (theme, ending) in THEMES {
        let mut shown = Shown::new(theme, size, make(), status, config);
        shown.window.snapshot(format!("settings-{name}-{ending}"));
        results.extend_harness(&mut shown.window);
    }
}

fn both_sizes(
    results: &mut SnapshotResults,
    name: &str,
    config: &AppConfig,
    status: Option<&Status>,
    make: impl Fn() -> Settings,
) {
    pictures(results, name, SETTINGS_SIZE, config, status, &make);
    pictures(
        results,
        &format!("{name}-small"),
        SETTINGS_MIN,
        config,
        status,
        &make,
    );
}

#[test]
fn general() {
    let mut results = SnapshotResults::new();
    let config = config();
    both_sizes(&mut results, "general", &config, None, || {
        open(&config, SettingsPage::General)
    });
    pictures(
        &mut results,
        "general-error",
        SETTINGS_SIZE,
        &config,
        None,
        || {
            let mut settings = open(&config, SettingsPage::General);
            settings.answer(Answer::AtLogin(0, false), NOW);
            settings.set_at_login(true);
            let why = "Move Notedown to the Applications folder first.";
            settings.answer(Answer::AtLoginSet(false, Some(why.to_owned())), NOW);
            settings
        },
    );
}

#[test]
fn notifications() {
    let mut results = SnapshotResults::new();
    let config = config();
    let page = || open(&config, SettingsPage::Notifications);
    both_sizes(&mut results, "notifications", &config, None, page);
    pictures(
        &mut results,
        "notifications-denied",
        SETTINGS_SIZE,
        &config,
        None,
        || {
            let mut settings = page();
            let asks = settings.front();
            let [Ask::Permission(number)] = asks[..] else {
                panic!()
            };
            settings.answer(Answer::Permission(number, Authorization::Denied), NOW);
            settings
        },
    );
    let off = AppConfig {
        notifications: NotificationChoices::default(),
        ..config.clone()
    };
    pictures(
        &mut results,
        "notifications-error",
        SETTINGS_SIZE,
        &off,
        None,
        || {
            let mut settings = open(&off, SettingsPage::Notifications);
            settings.set_notification(Choice::Show, true);
            let why = "The settings were not saved: the disk is full.";
            settings.answer(Answer::Notifications(Err(why.to_owned())), NOW);
            settings
        },
    );
}

/// High enough for all of a page, so that what stands below shows too.
fn whole(height: f32) -> Vec2 {
    vec2(SETTINGS_SIZE.x, height)
}

#[test]
fn supernote() {
    let mut results = SnapshotResults::new();
    let config = config();
    let page = || open(&config, SettingsPage::Supernote);
    both_sizes(&mut results, "supernote", &config, Some(&well()), page);
    pictures(
        &mut results,
        "supernote-whole",
        whole(1060.0),
        &config,
        Some(&well()),
        page,
    );
    pictures(
        &mut results,
        "supernote-loading",
        SETTINGS_SIZE,
        &config,
        None,
        page,
    );
    let mut away = well();
    away.device.line = Some("The server does not answer.".to_owned());
    pictures(
        &mut results,
        "supernote-away",
        SETTINGS_SIZE,
        &config,
        Some(&away),
        page,
    );
}

#[test]
fn agents() {
    let mut results = SnapshotResults::new();
    let config = config();
    let page = || open(&config, SettingsPage::Agents);
    both_sizes(&mut results, "agents", &config, Some(&well()), page);
    let whole = whole(720.0);
    pictures(
        &mut results,
        "agents-whole",
        whole,
        &config,
        Some(&well()),
        page,
    );
    pictures(
        &mut results,
        "agents-none",
        SETTINGS_SIZE,
        &config,
        None,
        || {
            let program = "/Users/mia/Downloads/Notedown.app/Contents/MacOS/notedown";
            let mut settings = Settings::new(config.clone(), program.to_owned());
            settings.open(SettingsPage::Agents);
            settings.copy_mcp();
            settings
        },
    );
}

#[test]
fn server() {
    let mut results = SnapshotResults::new();
    let config = config();
    let page = || open(&config, SettingsPage::Server);
    both_sizes(&mut results, "server", &config, Some(&well()), page);
    pictures(
        &mut results,
        "server-whole",
        whole(1080.0),
        &config,
        Some(&well()),
        page,
    );
    pictures(
        &mut results,
        "server-question",
        whole(760.0),
        &config,
        Some(&well()),
        || {
            let mut settings = page();
            settings.server.form.folder = "/Users/mia/Documents/Other notes".to_owned();
            settings.save_place();
            settings
        },
    );
    let remote = remote();
    let mut away = well();
    away.server.state = None;
    away.server.line = "The server does not answer: connection refused".to_owned();
    away.pipeline.state = backoff();
    away.pipeline.line = "Starts again in 30 s".to_owned();
    pictures(
        &mut results,
        "server-remote",
        whole(900.0),
        &remote,
        Some(&away),
        || {
            let mut settings = open(&remote, SettingsPage::Server);
            settings.server.form.address = "pi.local".to_owned();
            settings.save_place();
            let why = NEEDS_ADDRESS;
            settings.answer(Answer::Place(Err(why.to_owned())), NOW);
            settings
        },
    );
    // The folder of the default is the one of this Mac.
    let new = AppConfig {
        data_dir: config.data_dir.clone(),
        ..AppConfig::default()
    };
    pictures(
        &mut results,
        "server-new",
        SETTINGS_SIZE,
        &new,
        Some(&status()),
        || open(&new, SettingsPage::Server),
    );
}

#[test]
fn account() {
    let mut results = SnapshotResults::new();
    let config = config();
    let page = || open(&config, SettingsPage::Account);
    both_sizes(&mut results, "account", &config, None, page);
    pictures(
        &mut results,
        "account-whole",
        whole(760.0),
        &config,
        None,
        page,
    );
    let nobody = nobody(remote());
    pictures(
        &mut results,
        "account-error",
        whole(700.0),
        &nobody,
        None,
        || {
            let mut settings = open(&nobody, SettingsPage::Account);
            settings.account.email = "mia@example.com".to_owned();
            settings.log_in(notedown_app_core::login::Password::new("x"));
            let why = WRONG_LOGIN;
            settings.answer(Answer::LoggedIn(Err(why.to_owned())), NOW);
            settings
        },
    );
    pictures(
        &mut results,
        "account-question",
        whole(860.0),
        &config,
        None,
        || {
            let mut settings = page();
            settings.log_out();
            settings
        },
    );
}

#[test]
fn about() {
    let mut results = SnapshotResults::new();
    let config = config();
    let page = || open(&config, SettingsPage::About);
    both_sizes(&mut results, "about", &config, None, page);
    pictures(
        &mut results,
        "about-update",
        whole(640.0),
        &config,
        None,
        || {
            let mut settings = page();
            let notes = "The search finds words with an accent.\n\nPages open faster.";
            let found = UpdateState::Found {
                version: "9.0.0".to_owned(),
                notes: Some(notes.to_owned()),
            };
            settings.update(found, Some("9.0.0".to_owned()));
            settings
        },
    );
    pictures(
        &mut results,
        "about-error",
        SETTINGS_SIZE,
        &config,
        None,
        || {
            let mut settings = page();
            let failed = UpdateState::Failed {
                reason: "the server did not answer".to_owned(),
            };
            settings.update(failed, None);
            settings
        },
    );
    let version = || "9.0.0".to_owned();
    for (name, state) in [
        ("about-loading", loads(12_400_000)),
        (
            "about-installing",
            UpdateState::Installing { version: version() },
        ),
        ("about-question", UpdateState::Asks { version: version() }),
        (
            "about-not-installed",
            UpdateState::InstallFailed {
                version: version(),
                reason: "the server did not answer in time".to_owned(),
            },
        ),
        (
            "about-not-writable",
            UpdateState::NotWritable {
                version: version(),
                reason: "you have no right to change the folder of Notedown".to_owned(),
            },
        ),
    ] {
        pictures(&mut results, name, SETTINGS_SIZE, &config, None, || {
            let mut settings = page();
            settings.update(state.clone(), Some(version()));
            settings
        });
    }
}

fn loads(done: u64) -> UpdateState {
    UpdateState::Downloading {
        version: "9.0.0".to_owned(),
        done,
        total: Some(34_000_000),
    }
}

// What the mouse and the keyboard do.

/// Types into the field with this name.
fn type_into(shown: &mut Shown, name: &str, text: &str) {
    let role = match name {
        "Password" | "Repeat the password" => Role::PasswordInput,
        _ => Role::TextInput,
    };
    let field = shown.window.get_by_role_and_label(role, name);
    field.focus();
    shown.window.run();
    shown
        .window
        .get_by_role_and_label(role, name)
        .type_text(text);
    shown.window.run();
}

/// Everything that VoiceOver can read.
fn heard(shown: &Shown) -> String {
    let nodes = shown.window.query_all(by());
    let words = nodes.flat_map(|node| {
        let node = node.accesskit_node();
        [node.label(), node.value()]
    });
    words.flatten().collect::<Vec<_>>().join("\n")
}

#[test]
fn a_click_and_the_keyboard_go_to_each_page() {
    let config = config();
    let mut shown = Shown::at(open(&config, SettingsPage::General), &config);
    for page in SettingsPage::ALL.into_iter().skip(1) {
        shown.tab_to(page.title());
        press(&mut shown.window, Key::Enter);
        assert_eq!(shown.settings.borrow().page(), page);
        let name = focused(&shown.window);
        assert_eq!(name.as_deref(), Some(page.title()), "it keeps the focus");
    }
    shown.click("Account");
    shown.asked();
    shown.click("Notifications");
    assert_eq!(shown.asked(), ["Permission"]);
    // The open one again asks nothing.
    shown.click("Notifications");
    assert!(shown.asked().is_empty());
}

/// All controls of a page are stops for Tab, and each has a name.
#[test]
fn every_control_has_a_name_and_a_stop_for_tab() {
    let config = config();
    for (page, controls) in [
        (SettingsPage::General, vec!["Start at login", "Last folder"]),
        (
            SettingsPage::Notifications,
            vec![
                "Show notifications",
                "The Supernote synced",
                "OCR is done",
                "An agent read new notes",
                "Something needs attention",
            ],
        ),
        (
            SettingsPage::Supernote,
            vec![
                "Open Setup",
                "Address for the Supernote",
                "Copy address",
                "Show Steps",
            ],
        ),
        (
            SettingsPage::Agents,
            vec!["Copy MCP config", "Text of the MCP config", "Copy"],
        ),
        (
            SettingsPage::Server,
            vec![
                "This Mac",
                "Data folder",
                "Choose...",
                "Stop",
                "Start",
                "Address for the Supernote",
                "Copy address",
                "Show Steps",
                "Last output, Server",
                "Copy",
                "Last output, OCR",
                "Copy",
            ],
        ),
        (
            SettingsPage::Ocr,
            vec![
                "Pause OCR",
                "Choose...",
                "Show in Finder",
                "Qwen3.5-4B",
                "PP-DocLayoutV3",
                "PP-OCRv6",
                "Remove...",
                "Free memory after",
            ],
        ),
        (
            SettingsPage::Handwriting,
            vec![
                "Look for Lines",
                "Text of the line",
                "Skip",
                "Leave Out",
                "Right",
                "Show Sentences",
                "Learn My Handwriting",
                "Text to write in your handwriting",
                "Write",
                "Export...",
                "Get FlatCraft",
                "Use the One Before",
                "Delete...",
            ],
        ),
        (SettingsPage::Account, vec!["E-mail", "Password", "Log out"]),
        (
            SettingsPage::About,
            vec!["Support Me", "GitHub", "Check for Updates"],
        ),
    ] {
        let mut shown = Shown::at(open(&config, page), &config);
        let mut stops = Vec::new();
        for _ in 0..SettingsPage::ALL.len() + controls.len() {
            press(&mut shown.window, Key::Tab);
            stops.push(focused(&shown.window).expect("a name"));
        }
        assert_eq!(stops[SettingsPage::ALL.len()..], controls, "{page:?}");
    }
}

#[test]
fn a_switch_works_with_space_and_keeps_the_focus() {
    let config = config();
    let mut shown = Shown::at(open(&config, SettingsPage::General), &config);
    shown.tab_to("Start at login");
    press(&mut shown.window, Key::Space);
    assert_eq!(shown.asked(), ["SetAtLogin(false)"]);
    // While it runs nothing more happens.
    press(&mut shown.window, Key::Space);
    assert!(shown.asked().is_empty());
    let why = "The disk is full.".to_owned();
    shown.answer(Answer::AtLoginSet(true, Some(why.clone())));
    assert_eq!(focused(&shown.window).as_deref(), Some("Start at login"));
    assert!(heard(&shown).contains(&why));
    shown.choose("New");
    assert_eq!(shown.asked(), ["OpensWith(New)"]);
}

#[test]
fn a_notice_is_turned_off_with_a_click() {
    let config = config();
    let mut shown = Shown::at(open(&config, SettingsPage::Notifications), &config);
    shown
        .window
        .get_by_role_and_label(Role::Switch, "OCR is done")
        .click();
    shown.window.run();
    assert_eq!(shown.asked(), ["SetNotifications"]);
}

#[test]
fn return_in_the_form_logs_in_and_the_password_is_gone() {
    let config = nobody(config());
    let mut shown = Shown::at(open(&config, SettingsPage::Account), &config);
    type_into(&mut shown, "E-mail", "mia@example.com");
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty(), "there is no password yet");
    type_into(&mut shown, "Password", "korrekt-pferd");
    assert!(!heard(&shown).contains("korrekt"));
    press(&mut shown.window, Key::Enter);
    let asked: Vec<_> = shown.asked.borrow_mut().drain(..).collect();
    let [Action::Ask(Ask::LogIn { email, password })] = &asked[..] else {
        panic!()
    };
    assert_eq!(email, "mia@example.com");
    assert_eq!(password.one_line(), Ok("korrekt-pferd"));
    let button = |shown: &Shown, name: &str| {
        shown
            .window
            .query_by_role_and_label(Role::Button, name)
            .is_some()
    };
    assert!(button(&shown, "Logging in..."));
    // A second Return sends nothing.
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    let why = WRONG_LOGIN;
    shown.answer(Answer::LoggedIn(Err(why.to_owned())));
    assert!(heard(&shown).contains(why));
    // It is empty, and the next one can be typed at once.
    assert_eq!(focused(&shown.window).as_deref(), Some("Password"));
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    type_into(&mut shown, "Password", "second");
    // The button does the same, and the focus goes to the field again.
    shown.tab_to("Log in");
    press(&mut shown.window, Key::Space);
    assert_eq!(focused(&shown.window).as_deref(), Some("Password"));
    let asked = shown.asked.borrow_mut().pop();
    let Some(Action::Ask(Ask::LogIn { password, .. })) = asked else {
        panic!()
    };
    assert_eq!(password.one_line(), Ok("second"));
    let done = LoggedIn {
        config: self::config(),
        keychain: None,
        not_connected: None,
    };
    shown.settings.borrow_mut().know(self::config());
    shown.answer(Answer::LoggedIn(Ok(Box::new(done))));
    assert!(heard(&shown).contains("Logged in as mia."));
}

/// Somebody typed it and went away.
#[test]
fn a_password_does_not_wait_on_another_page() {
    let config = config();
    let mut shown = Shown::at(open(&config, SettingsPage::Account), &config);
    type_into(&mut shown, "Password", "korrekt-pferd");
    shown.click("General");
    shown.click("Account");
    let field = shown
        .window
        .get_by_role_and_label(Role::PasswordInput, "Password");
    field.focus();
    shown.window.run();
    press(&mut shown.window, Key::Enter);
    let logs_in = shown.asked().iter().any(|ask| ask == "LogIn");
    assert!(!logs_in);
}

#[test]
fn log_out_asks_and_cancel_has_the_focus() {
    let config = config();
    let settings = open(&config, SettingsPage::Account);
    let mut shown = Shown::new(Theme::Light, whole(900.0), settings, None, &config);
    shown.tab_to("Log out");
    press(&mut shown.window, Key::Enter);
    assert_eq!(focused(&shown.window).as_deref(), Some("Cancel"));
    press(&mut shown.window, Key::Enter);
    assert!(!shown.settings.borrow().account.asks());
    assert_eq!(focused(&shown.window).as_deref(), Some("Log out"));
    press(&mut shown.window, Key::Enter);
    press(&mut shown.window, Key::Escape);
    assert!(!shown.settings.borrow().account.asks());
    assert!(shown.asked().is_empty());
    press(&mut shown.window, Key::Enter);
    press(&mut shown.window, Key::Tab);
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["LogOut"]);
}

#[test]
fn a_new_server_is_saved_only_after_yes() {
    let config = config();
    let settings = open(&config, SettingsPage::Server);
    let mut shown = Shown::new(
        Theme::Light,
        whole(1100.0),
        settings,
        Some(&well()),
        &config,
    );
    shown.choose("Another machine");
    assert_eq!(shown.settings.borrow().server.form.runs, Where::Elsewhere);
    type_into(&mut shown, "Address", "http://192.168.1.30");
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    assert_eq!(focused(&shown.window).as_deref(), Some("Cancel"));
    press(&mut shown.window, Key::Enter);
    assert!(!shown.settings.borrow().server.asks());
    assert_eq!(
        shown.settings.borrow().server.form.address,
        "http://192.168.1.30"
    );
    shown.click("Save");
    shown.click("Use This Server");
    assert_eq!(shown.asked(), ["SetPlace"]);
    // Start and Stop wait for it.
    shown.click("Stop");
    assert!(shown.asked().is_empty());
}

#[test]
fn stop_and_the_folder_ask_the_app() {
    let config = config();
    let settings = open(&config, SettingsPage::Server);
    let mut shown = Shown::new(
        Theme::Light,
        whole(1100.0),
        settings,
        Some(&well()),
        &config,
    );
    shown.click("Choose...");
    assert_eq!(shown.asked(), ["ChooseFolder"]);
    shown.click("Stop");
    assert_eq!(shown.asked(), ["Run(Stop)"]);
    shown.click("Stopping...");
    shown.click("Start");
    assert!(shown.asked().is_empty());
}

/// Nothing runs, so there is nothing to stop.
#[test]
fn stop_is_off_when_nothing_runs() {
    let config = config();
    let mut now = well();
    now.server.state = Some(notedown_app_core::supervisor::ChildState::Stopped);
    now.pipeline.state = notedown_app_core::supervisor::ChildState::Stopped;
    let settings = open(&config, SettingsPage::Server);
    let mut shown = Shown::new(Theme::Light, whole(1100.0), settings, Some(&now), &config);
    shown.click("Stop");
    assert!(shown.asked().is_empty());
    shown.click("Start");
    assert_eq!(shown.asked(), ["Run(Start)"]);
}

#[test]
fn the_config_goes_to_the_clipboard() {
    let config = config();
    let mut shown = Shown::at(open(&config, SettingsPage::Agents), &config);
    let button = shown
        .window
        .get_by_role_and_label(Role::Button, "Copy MCP config");
    button.click();
    shown.window.step();
    let commands = shown.window.output().platform_output.commands.clone();
    let copied = commands.iter().find_map(|command| match command {
        egui::OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    });
    let copied = copied.expect("a text");
    assert!(copied.contains(PROGRAM) && copied.contains("/Users/mia/notedown-data"));
    shown.window.run();
    assert!(heard(&shown).contains("Copied. Paste it"));
}

#[test]
fn the_links_and_the_buttons_of_the_updates() {
    let config = config();
    let mut shown = Shown::at(open(&config, SettingsPage::About), &config);
    shown.click("Support Me");
    shown.click("GitHub");
    assert_eq!(shown.asked(), ["Open(Support)", "Open(GitHub)"]);
    shown.answer(Answer::NotOpened(
        Link::GitHub,
        "The browser did not open.".to_owned(),
    ));
    assert!(heard(&shown).contains("The browser did not open."));
    shown.tab_to("Check for Updates");
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["CheckUpdate"]);
    shown
        .settings
        .borrow_mut()
        .update(UpdateState::Checking, None);
    shown.window.run();
    let name = focused(&shown.window);
    assert_eq!(name.as_deref(), Some("Check for Updates"), "it stays");
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty());
    let found = UpdateState::Found {
        version: "9.0.0".to_owned(),
        notes: None,
    };
    shown.settings.borrow_mut().update(found, None);
    shown.window.run();
    shown.tab_to("Install");
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["InstallUpdate"]);
}

/// The focus stays at the button, whatever it says meanwhile.
#[test]
fn an_update_loads_installs_and_fails() {
    let config = config();
    let mut shown = Shown::at(open(&config, SettingsPage::About), &config);
    let version = || "9.0.0".to_owned();
    let say = |shown: &mut Shown, state: UpdateState| {
        shown.settings.borrow_mut().update(state, Some(version()));
        shown.window.run();
    };
    say(&mut shown, UpdateState::Idle);
    shown.tab_to("Install");
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["InstallUpdate"]);
    say(&mut shown, loads(3_400_000));
    let bar = shown
        .window
        .get_by_role_and_label(Role::ProgressIndicator, "Download of the update");
    assert_eq!(bar.accesskit_node().numeric_value(), Some(10.0));
    assert!(heard(&shown).contains("Downloading, 3 of 34 MB"));
    // Not each MB.
    assert_eq!(read_out(&shown), ["Downloading Notedown 9.0.0."]);
    let install = |shown: &Shown| focused(&shown.window);
    assert_eq!(install(&shown).as_deref(), Some("Downloading..."));
    press(&mut shown.window, Key::Enter);
    say(&mut shown, UpdateState::Installing { version: version() });
    assert_eq!(install(&shown).as_deref(), Some("Installing..."));
    press(&mut shown.window, Key::Enter);
    assert!(shown.asked().is_empty(), "it runs already");
    let line = "Installing Notedown 9.0.0. Notedown starts again after the update.";
    assert_eq!(read_out(&shown), [line]);
    let reason = || "the server did not answer in time".to_owned();
    let failed = UpdateState::InstallFailed {
        version: version(),
        reason: reason(),
    };
    say(&mut shown, failed);
    assert_eq!(install(&shown).as_deref(), Some("Try Again"));
    shown.click("Open Download Page");
    shown.click("Try Again");
    assert_eq!(shown.asked(), ["Open(Download)", "InstallUpdate"]);
    let closed = UpdateState::NotWritable {
        version: version(),
        reason: reason(),
    };
    say(&mut shown, closed);
    shown.tab_to("Open Download Page");
    press(&mut shown.window, Key::Enter);
    assert_eq!(shown.asked(), ["Open(Download)"]);
    let has = |name: &str| shown.window.query_by_label(name).is_some();
    let others = ["Install", "Try Again", "Downloading...", "Installing..."];
    assert!(!others.into_iter().any(has));
}

#[test]
fn a_running_job_asks_about_the_update() {
    let config = config();
    let asks = || UpdateState::Asks {
        version: "9.0.0".to_owned(),
    };
    for (key, answer) in [
        (Key::Enter, "AnswerUpdate(false)"),
        (Key::Escape, "AnswerUpdate(false)"),
    ] {
        let mut shown = Shown::at(open(&config, SettingsPage::About), &config);
        shown.settings.borrow_mut().update(asks(), None);
        shown.window.run();
        assert!(heard(&shown).contains("Install Notedown 9.0.0 now?"));
        // The safe one has the focus.
        assert_eq!(focused(&shown.window).as_deref(), Some("Not Now"));
        press(&mut shown.window, key);
        assert_eq!(shown.asked(), [answer], "{key:?}");
    }
    let mut shown = Shown::at(open(&config, SettingsPage::About), &config);
    shown
        .settings
        .borrow_mut()
        .update(UpdateState::Idle, Some("9.0.0".to_owned()));
    shown.window.run();
    shown.tab_to("Install");
    shown.settings.borrow_mut().update(asks(), None);
    shown.window.run();
    assert_eq!(focused(&shown.window).as_deref(), Some("Not Now"));
    shown.click("Install");
    assert_eq!(shown.asked(), ["AnswerUpdate(true)"]);
    // After the question the focus is where it was.
    shown.settings.borrow_mut().update(loads(1), None);
    shown.window.run();
    shown.window.run();
    let name = focused(&shown.window);
    assert_eq!(name.as_deref(), Some("Downloading..."));
}

#[test]
fn the_import_leads_to_the_setup() {
    let config = config();
    let settings = open(&config, SettingsPage::Supernote);
    let mut shown = Shown::new(
        Theme::Light,
        whole(1000.0),
        settings,
        Some(&well()),
        &config,
    );
    shown.click("Open Setup");
    assert_eq!(shown.settings.borrow().page(), SettingsPage::Setup);
}

/// Long words from outside in the smallest window: nothing is wider than the page.
#[test]
fn nothing_goes_over_the_right_edge() {
    let long = "a-name-without-an-end-".repeat(12);
    let config = AppConfig {
        account: Some(long.clone()),
        email: Some(format!("{long}@example.com")),
        server_url: Some(format!("http://{long}.example.com")),
        data_dir: format!("/{long}").into(),
        ..remote()
    };
    let mut now = well();
    now.device.name = Some(long.clone());
    now.server.line = format!("The server does not answer: {long}");
    now.pipeline.line = long.clone();
    now.agents = vec![agent(&long, None, &long)];
    now.server.device_urls = vec![format!("http://{long}")];
    for page in SettingsPage::ALL {
        let size = vec2(SETTINGS_MIN.x, 1600.0);
        let shown = Shown::new(Theme::Light, size, open(&config, page), Some(&now), &config);
        for node in shown.window.query_all(by()) {
            // What has no place is nothing to see.
            if node.accesskit_node().bounding_box().is_none() {
                continue;
            }
            // A field scrolls the text in it.
            let parent = node.accesskit_node().parent();
            if parent.is_some_and(|parent| parent.role() == Role::TextInput) {
                continue;
            }
            let place = node.rect();
            let name = node.accesskit_node().label();
            let is_inside = place.right() <= size.x + 1.0;
            assert!(is_inside, "{page:?}: {name:?} at {place:?}");
        }
    }
}

/// `run` ends only when no frame asks for another one, so each page draws nothing while it rests. Here
/// also while something runs, which can take minutes.
#[test]
fn a_page_that_waits_draws_nothing() {
    let config = config();
    let mut settings = open(&config, SettingsPage::Account);
    settings.account.email = "mia@example.com".to_owned();
    settings.log_in(notedown_app_core::login::Password::new("x"));
    let mut shown = Shown::at(settings, &config);
    shown.window.run();
    assert_eq!(next_frame(&shown), std::time::Duration::MAX);
}

/// How long until egui wants the next frame.
fn next_frame(shown: &Shown) -> std::time::Duration {
    let windows = shown.window.output().viewport_output.values();
    let waits = windows.map(|one| one.repaint_delay);
    waits.min().expect("a window")
}

/// What VoiceOver reads out by itself when it changes.
fn read_out(shown: &Shown) -> Vec<String> {
    let nodes = shown.window.query_all(by());
    let live = nodes.filter(|node| node.accesskit_node().live() == Live::Polite);
    let words = live.filter_map(|node| node.accesskit_node().value());
    words.filter(|text| !text.is_empty()).collect()
}

#[test]
fn voiceover_hears_what_came_of_each_press() {
    let config = config();
    let why = "The disk is full.";
    let no = || why.to_owned();
    type Press = fn(&mut Settings);
    let all: [(SettingsPage, Press, Answer); 7] = [
        (
            SettingsPage::General,
            |all| drop(all.set_at_login(false)),
            Answer::AtLoginSet(true, Some(no())),
        ),
        (
            SettingsPage::Notifications,
            |all| drop(all.set_notification(Choice::Ocr, false)),
            Answer::Notifications(Err(no())),
        ),
        (
            SettingsPage::Server,
            |all| {
                all.server.form.folder = "/other".to_owned();
                all.save_place();
                all.leave_server();
            },
            Answer::Place(Err(no())),
        ),
        (
            SettingsPage::Server,
            |all| drop(all.run(Run::Start)),
            Answer::Ran(Err(no())),
        ),
        (
            SettingsPage::Account,
            |all| drop(all.log_in(notedown_app_core::login::Password::new("x"))),
            Answer::LoggedIn(Err(no())),
        ),
        (
            SettingsPage::Account,
            |all| {
                all.log_out();
                all.leave_account();
            },
            Answer::LoggedOut(Err(no())),
        ),
        (
            SettingsPage::About,
            |all| drop(all.open_link(Link::GitHub)),
            Answer::NotOpened(Link::GitHub, no()),
        ),
    ];
    for (page, press, answer) in all {
        let settings = open(&config, page);
        let mut shown = Shown::new(
            Theme::Light,
            whole(1300.0),
            settings,
            Some(&well()),
            &config,
        );
        assert!(
            read_out(&shown).is_empty(),
            "{page:?}: nothing happened yet"
        );
        press(&mut shown.settings.borrow_mut());
        shown.answer(answer);
        assert_eq!(read_out(&shown), [why], "{page:?}");
    }
    let mut shown = Shown::at(open(&config, SettingsPage::Agents), &config);
    shown.click("Copy MCP config");
    let copied = "Copied. Paste it into the MCP settings of the agent.";
    assert_eq!(read_out(&shown), [copied]);
}

/// The rows of the agents are as high as all others.
#[test]
fn the_rows_of_the_agents_have_no_gap() {
    let config = config();
    let mut now = well();
    now.agents.push(agent("Cursor", None, "2 notes behind"));
    let settings = open(&config, SettingsPage::Agents);
    let shown = Shown::new(Theme::Light, whole(900.0), settings, Some(&now), &config);
    let top = |name: &str| shown.window.get_by_label(name).rect().top();
    let agents = top("Codex") - top("Claude");
    let shown = Shown::new(
        Theme::Light,
        whole(900.0),
        open(&config, SettingsPage::Notifications),
        Some(&now),
        &config,
    );
    let top = |name: &str| {
        let labels = shown.window.query_all_by_label(name);
        labels.map(|one| one.rect().top()).fold(f32::MAX, f32::min)
    };
    let line = |from: &str, to: &str| top(to) - top(from);
    let others = line(
        "How many files changed.",
        "How many notes are ready to read.",
    );
    assert_eq!(agents, others);
}

/// The whole config stands on the page, to read it and to copy a part.
#[test]
fn the_config_can_be_read_and_a_part_of_it_copied() {
    let config = config();
    let settings = open(&config, SettingsPage::Agents);
    let mut shown = Shown::new(Theme::Light, whole(900.0), settings, Some(&well()), &config);
    let said = heard(&shown);
    assert!(said.contains(PROGRAM) && said.contains("/Users/mia/notedown-data"));
    // Its own button copies too. Only the one above says where to paste it.
    shown.click("Copy");
    let paste = "Copied. Paste it";
    assert!(!heard(&shown).contains(paste));
}

/// "Log in" is below the edge at the normal size. A thin bar says that the page goes on.
#[test]
fn a_page_that_goes_on_has_a_bar_at_rest() {
    let config = config();
    let bars = |page: SettingsPage, size: Vec2| {
        let mut shown = Shown::new(
            Theme::Light,
            size,
            open(&config, page),
            Some(&well()),
            &config,
        );
        let picture = shown.window.render().unwrap();
        // The last points before the right edge have one colour, except where the bar is.
        let ground = *picture.get_pixel(picture.width() - 2, 4);
        let edge = picture.width() - 24..picture.width();
        let is_other = |x: &u32| (0..picture.height()).any(|y| *picture.get_pixel(*x, y) != ground);
        edge.filter(is_other).count()
    };
    assert!(bars(SettingsPage::Account, SETTINGS_SIZE) > 0);
    assert!(bars(SettingsPage::Server, SETTINGS_MIN) > 0);
    // Neither for a page that fits, nor for a few points of empty ground.
    assert_eq!(bars(SettingsPage::General, SETTINGS_SIZE), 0);
    assert_eq!(bars(SettingsPage::Notifications, SETTINGS_SIZE), 0);
}

/// The page scrolls to the end of the config. The box does not get small to fit into the window, or there
/// would be two bars side by side.
#[test]
fn the_config_is_whole_in_every_window() {
    let config = config();
    let height = |size: Vec2| {
        let program = "/Users/mia/Downloads/Notedown.app/Contents/MacOS/notedown";
        let mut settings = Settings::new(config.clone(), program.to_owned());
        settings.open(SettingsPage::Agents);
        let warning = settings.path_warning().expect("the warning");
        let shown = Shown::new(Theme::Light, size, settings, Some(&well()), &config);
        let top = |name: &str| shown.window.get_by_label(name).rect().top();
        // The warning stands right below the box.
        top(warning) - top("Copy")
    };
    assert_eq!(height(SETTINGS_SIZE), height(whole(1000.0)));
}
