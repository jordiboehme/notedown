//! The part "Address for the Supernote" of the settings: a picture of each state, and what the mouse, the
//! keyboard and VoiceOver do in it. All addresses are made up.

mod common;
#[path = "../../model/tests/common/mod.rs"]
mod facts;

use std::cell::RefCell;
use std::rc::Rc;

use common::{THEMES, focused, press, window};
use egui::accesskit::{Live, Role};
use egui::{Key, OutputCommand, Theme, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable, by};
use egui_kittest::{Harness, SnapshotResults};
use facts::address::{at, cable, known, lost, named, private, wifi};
use facts::{NOW, Utc, status};
use notedown_app_core::config::{AppConfig, Mode};
use notedown_app_core::device_address::{Addresses, Kind};
use notedown_app_model::SettingsPage;
use notedown_app_model::memory::OpensWith;
use notedown_app_model::settings::address::Part;
use notedown_app_model::settings::{Settings, Words};
use notedown_gui::metrics::{SETTINGS_MIN, SETTINGS_SIZE};
use notedown_gui::settings::{Action, Around, Window, address};
use notedown_gui::widgets::name_clashes;

fn local() -> AppConfig {
    AppConfig {
        mode: Mode::Local,
        data_dir: "/Users/mia/notedown-data".into(),
        account: Some("mia".to_owned()),
        email: Some("mia@example.com".to_owned()),
        ..AppConfig::default()
    }
}

fn remote(url: &str) -> AppConfig {
    AppConfig {
        mode: Mode::Remote,
        server_url: Some(url.to_owned()),
        ..local()
    }
}

/// A window at a page with the address, and what it asked for.
struct Shown {
    settings: Rc<RefCell<Settings>>,
    asked: Rc<RefCell<Vec<String>>>,
    window: Harness<'static>,
}

impl Shown {
    fn new(
        theme: Theme,
        size: Vec2,
        page: SettingsPage,
        config: &AppConfig,
        address: Option<Addresses>,
        is_open: bool,
    ) -> Self {
        let words = Words::new(Some(&status()), config, NOW, &Utc);
        let words = words.at_address(address.as_ref(), config);
        let mut settings = Settings::new(config.clone(), "/notedown".to_owned());
        settings.open(page);
        if let Some(address) = address {
            settings.know_address(address);
        }
        settings.address.is_open = is_open;
        let settings = Rc::new(RefCell::new(settings));
        let asked = Rc::new(RefCell::new(Vec::new()));
        let (own, asks) = (settings.clone(), asked.clone());
        let mut open = Window::default();
        let window = window(theme, size, move |ui| {
            let around = Around {
                words: &words,
                opens_with: OpensWith::Last,
            };
            for action in open.show(ui, &mut own.borrow_mut(), &around) {
                if let Action::Ask(ask) = action {
                    asks.borrow_mut().push(format!("{ask:?}"));
                }
            }
        });
        Self {
            settings,
            asked,
            window,
        }
    }

    fn at(address: Addresses, is_open: bool) -> Self {
        let page = SettingsPage::Supernote;
        Self::new(Theme::Light, WHOLE, page, &local(), Some(address), is_open)
    }

    fn click(&mut self, name: &str) {
        let button = self.window.get_by_role_and_label(Role::Button, name);
        button.click();
        self.window.run();
    }

    fn copied(&mut self, name: &str) -> String {
        let button = self.window.get_by_role_and_label(Role::Button, name);
        button.click();
        // The button says it only for a moment, so not until nothing moves.
        self.window.step();
        let commands = &self.window.output().platform_output.commands;
        let text = commands.iter().find_map(|command| match command {
            OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        });
        self.window.run();
        text.unwrap_or_default()
    }

    /// Everything that VoiceOver can read.
    fn heard(&self) -> String {
        let nodes = self.window.query_all(by());
        let words = nodes.flat_map(|node| {
            let node = node.accesskit_node();
            [node.label(), node.value()]
        });
        words.flatten().collect::<Vec<_>>().join("\n")
    }
}

/// High enough for all of a page with its steps.
const WHOLE: Vec2 = vec2(SETTINGS_SIZE.x, 1700.0);
/// The same without the steps.
const FOLDED: Vec2 = vec2(SETTINGS_SIZE.x, 1100.0);

fn picture(
    results: &mut SnapshotResults,
    name: &str,
    size: Vec2,
    (page, config): (SettingsPage, &AppConfig),
    address: Option<Addresses>,
    is_open: bool,
) {
    for (theme, ending) in THEMES {
        let mut shown = Shown::new(theme, size, page, config, address.clone(), is_open);
        shown.window.snapshot(format!("address-{name}-{ending}"));
        results.extend_harness(&mut shown.window);
    }
}

#[test]
fn a_name_and_an_ip_address() {
    let mut results = SnapshotResults::new();
    let config = local();
    let page = (SettingsPage::Supernote, &config);
    picture(&mut results, "name", FOLDED, page, Some(named()), false);
    picture(
        &mut results,
        "wifi-on",
        FOLDED,
        page,
        Some(private()),
        false,
    );
    picture(
        &mut results,
        "wifi-on-steps",
        WHOLE,
        page,
        Some(private()),
        true,
    );
    picture(
        &mut results,
        "wifi-off-steps",
        WHOLE,
        page,
        Some(wifi()),
        true,
    );
    picture(
        &mut results,
        "cable-steps",
        WHOLE,
        page,
        Some(cable()),
        true,
    );
}

#[test]
fn what_is_wrong_with_it() {
    let mut results = SnapshotResults::new();
    let config = local();
    let page = (SettingsPage::Supernote, &config);
    let size = SETTINGS_SIZE;
    let gone = lost("192.168.1.10", true);
    picture(
        &mut results,
        "lost",
        FOLDED,
        page,
        Some(gone.clone()),
        false,
    );
    picture(&mut results, "lost-window", size, page, Some(gone), false);
    let away = lost("192.168.7.20", false);
    picture(&mut results, "away", FOLDED, page, Some(away), false);
    let none = known(Vec::new());
    picture(
        &mut results,
        "no-network-steps",
        WHOLE,
        page,
        Some(none),
        true,
    );
    picture(&mut results, "looking", FOLDED, page, None, false);
    let vpn = known(vec![at("10.8.0.2", Kind::Vpn, None)]);
    picture(&mut results, "vpn", FOLDED, page, Some(vpn), false);
}

#[test]
fn the_page_server_and_a_small_window() {
    let mut results = SnapshotResults::new();
    let config = local();
    let server = (SettingsPage::Server, &config);
    picture(
        &mut results,
        "server-steps",
        WHOLE,
        server,
        Some(private()),
        true,
    );
    let small = vec2(SETTINGS_MIN.x, 1800.0);
    picture(
        &mut results,
        "narrow-steps",
        small,
        server,
        Some(private()),
        true,
    );
    let page = (SettingsPage::Supernote, &config);
    let gone = lost("192.168.1.10", true);
    picture(&mut results, "small", SETTINGS_MIN, page, Some(gone), false);
    let other = remote("http://192.168.1.20:19072");
    let server = (SettingsPage::Server, &other);
    picture(&mut results, "remote-steps", WHOLE, server, None, true);
    let bonjour = remote("http://pi.local:19072");
    let server = (SettingsPage::Server, &bonjour);
    picture(&mut results, "remote-local", FOLDED, server, None, false);
}

/// The setup shows the part with its steps, without a button for them.
#[test]
fn the_part_alone_has_its_steps_open() {
    let mut results = SnapshotResults::new();
    for (theme, ending) in THEMES {
        let part = Part::new(Some(&private()), &AppConfig::default());
        let mut window = window(theme, vec2(580.0, 720.0), move |ui| {
            let ground = notedown_gui::theme::palette(ui).background;
            ui.painter().rect_filled(ui.max_rect(), 0.0, ground);
            address::alert(ui, &part);
            address::show(ui, &part, None);
        });
        assert!(window.query_by_label("Show Steps").is_none());
        window.get_by_label("Open Wi-Fi Settings");
        window.snapshot(format!("address-part-{ending}"));
        results.extend_harness(&mut window);
    }
}

#[test]
fn the_steps_open_and_close_and_keep_the_focus() {
    let mut shown = Shown::at(private(), false);
    assert!(!shown.heard().contains("Open the settings of your router"));
    let is_expanded = |shown: &Shown, name: &str| {
        let button = shown.window.get_by_label(name);
        button.accesskit_node().data().is_expanded()
    };
    assert_eq!(is_expanded(&shown, "Show Steps"), Some(false));
    shown.click("Show Steps");
    assert_eq!(is_expanded(&shown, "Hide Steps"), Some(true));
    assert!(
        shown
            .heard()
            .contains("2. Open the settings of your router")
    );
    assert!(shown.settings.borrow().address.is_open);
    for _ in 0..60 {
        if focused(&shown.window).as_deref() == Some("Hide Steps") {
            break;
        }
        press(&mut shown.window, Key::Tab);
    }
    press(&mut shown.window, Key::Space);
    assert_eq!(focused(&shown.window).as_deref(), Some("Show Steps"));
    assert!(!shown.settings.borrow().address.is_open);
}

#[test]
fn the_button_asks_for_the_wifi_settings() {
    let mut shown = Shown::at(private(), true);
    shown.click("Open Wi-Fi Settings");
    assert_eq!(
        shown.asked.borrow_mut().split_off(0),
        ["Open(WifiSettings)"]
    );
    for done in [wifi(), cable()] {
        let shown = Shown::at(done, true);
        assert!(shown.window.query_by_label("Open Wi-Fi Settings").is_none());
    }
}

#[test]
fn each_copy_button_copies_its_own_text() {
    let mut shown = Shown::at(named(), true);
    for (name, text) in [
        ("Copy address", "http://garden-mac.fritz.box:19072"),
        (
            "Copy http://192.168.1.20:19072",
            "http://192.168.1.20:19072",
        ),
        ("Copy Name", "garden-mac"),
        ("Copy MAC address", "00:00:5e:10:00:01"),
        ("Copy IP address", "192.168.1.20"),
    ] {
        assert_eq!(shown.copied(name), text, "{name}");
    }
}

/// The large address is a text of its own: Cmd+A and Cmd+C take all of it and nothing else.
#[test]
fn the_large_address_can_be_selected() {
    let mut shown = Shown::at(wifi(), false);
    let role = Role::MultilineTextInput;
    let name = "Address for the Supernote";
    let field = shown.window.get_by_role_and_label(role, name);
    field.focus();
    shown.window.run();
    common::cmd(&mut shown.window, Key::A);
    shown.window.event(egui::Event::Copy);
    shown.window.step();
    let commands = &shown.window.output().platform_output.commands;
    let all = OutputCommand::CopyText("http://192.168.1.20:19072".to_owned());
    assert!(commands.contains(&all), "{commands:?}");
}

/// VoiceOver reads out a lost address when it comes, and nothing goes on at rest.
#[test]
fn news_are_read_out_and_nothing_moves() {
    let mut shown = Shown::at(wifi(), false);
    assert!(!shown.heard().contains("looks for this Mac"));
    let gone = lost("192.168.1.10", true);
    shown.settings.borrow_mut().know_address(gone);
    shown.window.run();
    let nodes = shown.window.query_all(by());
    let live = nodes.filter(|node| node.accesskit_node().live() == Live::Polite);
    let words = live.filter_map(|node| {
        let node = node.accesskit_node();
        node.label().or(node.value())
    });
    let words: Vec<_> = words.collect();
    let news = "looks for this Mac at 192.168.1.10";
    assert!(words.iter().any(|text| text.contains(news)), "{words:?}");
    let wait = shown.window.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert_eq!(wait, std::time::Duration::MAX);
}

/// The longest name that a machine can have, in the smallest window.
#[test]
fn a_long_name_stays_in_the_window() {
    let long = "garden-mac-".repeat(6)[..63].to_owned();
    let mut address = private();
    address.names = vec![format!("{long}.fritz.box")];
    address.host_name = Some(long);
    let size = vec2(SETTINGS_MIN.x, 1900.0);
    let page = SettingsPage::Supernote;
    let shown = Shown::new(Theme::Light, size, page, &local(), Some(address), true);
    let mut copies = 0;
    for node in shown.window.query_all(by().role(Role::Button)) {
        let place = node.rect();
        assert!(
            place.right() <= size.x && place.bottom() <= size.y,
            "{node:?}"
        );
        let name = node.accesskit_node().label().unwrap_or_default();
        copies += usize::from(name.starts_with("Copy "));
    }
    assert_eq!(copies, 5);
    let name = shown.window.get_by_label("Name").rect();
    let button = shown.window.get_by_label("Copy Name").rect();
    assert!(button.top() < name.bottom(), "it is in the same line");
}

/// No two controls of a page have the same place in the memory of egui, and Tab stops at each.
#[test]
fn tab_goes_through_the_steps_in_their_order() {
    let mut shown = Shown::at(private(), true);
    let mut stops = Vec::new();
    for _ in 0..SettingsPage::ALL.len() + 8 {
        press(&mut shown.window, Key::Tab);
        stops.push(focused(&shown.window).expect("a name"));
    }
    let own = &stops[SettingsPage::ALL.len()..];
    let expected = [
        "Open Setup",
        "Address for the Supernote",
        "Copy address",
        "Hide Steps",
        "Open Wi-Fi Settings",
        "Copy Name",
        "Copy MAC address",
        "Copy IP address",
    ];
    assert_eq!(own, expected);
    assert_eq!(name_clashes(&shown.window.ctx), [""; 0]);
}
