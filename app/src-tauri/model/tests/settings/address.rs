use notedown_app_core::device_address::{AddressState, Addresses, Found, Kind, Used};
use notedown_app_core::links::allowed_link;
use notedown_app_model::panel::Mark;
use notedown_app_model::settings::address::{Part, Step, lost_at_home};
use notedown_app_model::settings::{Link, Words};

use super::common::address::*;
use super::common::{Utc, status};
use super::*;

fn part(known: &Addresses) -> Part {
    Part::new(Some(known), &local())
}

fn titles(part: &Part) -> Vec<&str> {
    part.steps.iter().map(|step| step.title.as_str()).collect()
}

fn lease(part: &Part) -> &Step {
    let mut steps = part.steps.iter();
    steps
        .find(|step| step.title.contains("same IP address"))
        .unwrap()
}

fn copies(part: &Part) -> Vec<(&str, &str)> {
    let copies = lease(part).copies.iter();
    copies.map(|(name, text)| (*name, text.as_str())).collect()
}

const IN_WIFI: [&str; 4] = [
    "1. Turn Private Wi-Fi Address off",
    "2. Open the settings of your router",
    "3. Give this Mac always the same IP address",
    "4. Turn Wi-Fi off and on again",
];

#[test]
fn a_name_is_the_address_and_the_others_say_what_they_are() {
    let part = part(&named());
    assert_eq!(
        part.url.as_deref(),
        Some("http://garden-mac.fritz.box:19072")
    );
    assert!(part.about.contains("stays"), "{}", part.about);
    let others: Vec<_> = part
        .others
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let vpn = "VPN. The Supernote does not get there.";
    assert_eq!(
        others,
        [
            ("http://192.168.1.20:19072", "IP address in Wi-Fi"),
            ("http://10.8.0.2:19072", vpn),
        ]
    );
    // The hint is always there.
    assert_eq!(titles(&part), IN_WIFI);
    assert_eq!(
        part.awake,
        "The Supernote syncs only while this Mac is on and awake."
    );
}

/// The router knows this Mac by its MAC address, so what changes it comes first.
#[test]
fn a_private_wifi_address_is_the_first_thing_to_do() {
    let open = part(&private());
    assert_eq!(titles(&open), IN_WIFI);
    assert_eq!(open.steps[0].state, Some((Mark::Waits, "On")));
    assert_eq!(open.steps[0].link, Some(Link::WifiSettings));
    assert_eq!(open.keep, "Private Wi-Fi Address is on. Turn it off first.");
    assert_eq!(open.keep_mark, Some(Mark::Waits));
    assert!(lease(&open).note.contains("changes with step 1"));

    let done = part(&wifi());
    assert_eq!(titles(&done), IN_WIFI);
    assert_eq!(done.steps[0].state, Some((Mark::Fine, "Off")));
    assert_eq!(done.steps[0].link, None);
    let keep = "Private Wi-Fi Address is off. Give this Mac a fixed address in your router.";
    assert_eq!((done.keep.as_str(), done.keep_mark), (keep, None));
    assert!(!lease(&done).note.contains("step 1"));
    assert_eq!(
        copies(&done),
        [
            ("Name", "garden-mac"),
            ("MAC address", "00:00:5e:10:00:01"),
            ("IP address", "192.168.1.20"),
        ]
    );
    // Without a MAC address nobody knows whether it is a private one.
    let unknown = part(&known(vec![at("192.168.1.20", Kind::WiFi, None)]));
    assert_eq!(unknown.steps[0].state, None);
    assert_eq!(unknown.steps[0].link, Some(Link::WifiSettings));
    assert!(!unknown.keep.contains(" is o"), "{}", unknown.keep);
}

#[test]
fn a_cable_needs_no_step_for_wifi() {
    let part = part(&cable());
    assert_eq!(
        titles(&part),
        [
            "1. Open the settings of your router",
            "2. Give this Mac always the same IP address",
            "3. Unplug the cable and plug it in again",
        ]
    );
    assert_eq!(part.keep, "Give this Mac a fixed address in your router.");
    assert!(part.about.contains("cable"));
    assert!(part.steps.iter().all(|step| step.link.is_none()));
}

#[test]
fn a_lost_address_says_the_way_out() {
    let found = part(&lost("192.168.1.20", true));
    let alert = found.alert.unwrap();
    assert_eq!(alert.mark, Mark::Problem);
    assert_eq!(
        alert.text,
        "The Supernote looks for this Mac at 192.168.1.20. It is now at 192.168.1.35. Give this Mac \
         its old address back in your router, or log in again on the Supernote with the new address."
    );
    assert_eq!(found.url.as_deref(), Some("http://192.168.1.35:19072"));
    // The router cannot give a name back in the same way.
    let name = part(&lost("old-mac.fritz.box", true)).alert.unwrap().text;
    assert!(
        name.contains("Log in again") && !name.contains("old address"),
        "{name}"
    );
}

/// In a cafe nobody has to change anything: at home all is as before.
#[test]
fn in_another_network_nobody_has_to_do_anything() {
    let away = lost("192.168.7.20", false);
    let alert = part(&away).alert.unwrap();
    assert_eq!(alert.mark, Mark::Off);
    for word in ["Give", "Log in", "log in", "Change", "Turn"] {
        assert!(!alert.text.contains(word), "{}", alert.text);
    }
    assert_eq!(lost_at_home(&away), None);
    assert!(lost_at_home(&lost("192.168.7.20", true)).is_some());
    for found in [Found::Unknown, Found::Here] {
        let mut known = lost("192.168.1.20", true);
        known.used = known.used.map(|used| Used { found, ..used });
        known.state = AddressState::MayChange;
        assert_eq!(part(&known).alert, None, "{found:?}");
        assert_eq!(lost_at_home(&known), None);
    }
}

#[test]
fn without_a_network_there_is_no_address_but_the_steps_are_there() {
    let part = part(&known(Vec::new()));
    assert_eq!((part.url.as_deref(), part.others.len()), (None, 0));
    assert!(part.about.starts_with("No address"), "{}", part.about);
    assert_eq!(part.steps.len(), 4);
    assert!(part.steps[0].note.contains("With a cable"));
    assert_eq!(part.steps[0].state, None);
    assert_eq!(part.steps[3].title, "4. Connect this Mac again");
    assert_eq!(copies(&part), []);
}

/// The Supernote is not in the VPN, so its address is not the one to type.
#[test]
fn a_vpn_alone_gives_no_address_for_the_supernote() {
    let part = part(&known(vec![at("10.8.0.2", Kind::Vpn, None)]));
    assert_eq!(part.url, None);
    assert_eq!(part.others.len(), 1);
    assert!(part.about.starts_with("No address"));
}

#[test]
fn it_says_that_it_still_looks() {
    let nothing = Part::new(None, &local());
    assert_eq!(nothing.about, "Looking for the address...");
    assert_eq!(nothing.url, None);
    let looking = Addresses {
        looking: true,
        ..wifi()
    };
    let part = part(&looking);
    assert_eq!(part.url.as_deref(), Some("http://192.168.1.20:19072"));
    assert!(part.about.contains("looks for a name"), "{}", part.about);
}

#[test]
fn the_hints_for_another_machine_are_about_that_machine() {
    // What this Mac has says nothing about the other machine.
    let part = Part::new(Some(&lost("192.168.1.20", true)), &remote());
    assert_eq!(part.url.as_deref(), Some("http://192.168.1.20:19072"));
    assert_eq!((part.alert.as_ref(), part.others.len()), (None, 0));
    assert_eq!(part.steps.len(), 4);
    for step in &part.steps {
        assert_eq!((step.link, step.copies.len()), (None, 0));
        assert!(!step.title.contains("this Mac") && !step.note.contains("this Mac"));
    }
    assert!(part.awake.contains("the other machine is on"));
}

/// Whether a Supernote finds a name of Bonjour is not known, so it is not offered.
#[test]
fn an_address_that_only_this_mac_can_use_is_not_offered() {
    let at = |url: &str| {
        let config = AppConfig {
            server_url: Some(url.to_owned()),
            ..remote()
        };
        Part::new(None, &config)
    };
    for url in [
        "http://pi.local:19072",
        "http://PI.Local.:19072/",
        "http://localhost:19072",
        "http://127.0.0.1:19072",
        "http://[::1]:19072",
    ] {
        let part = at(url);
        assert_eq!(part.url, None, "{url}");
        assert!(part.about.contains("may not find it"), "{url}");
    }
    for url in [
        "https://notes.example.com",
        "http://[fd00::20]:19072",
        "http://pi.fritz.box:1",
    ] {
        assert_eq!(at(url).url.as_deref(), Some(url));
    }
    let secret = at("https://mia:geheim@notes.example.com");
    assert!(!format!("{secret:?}").contains("geheim"));
    let empty = AppConfig {
        server_url: None,
        ..remote()
    };
    assert_eq!(Part::new(None, &empty).url, None);
}

#[test]
fn the_steps_are_closed_again_on_another_page() {
    let mut settings = open(local(), SettingsPage::Server);
    settings.know_address(private());
    assert_eq!(settings.address.part(), &part(&private()));
    assert!(!settings.address.is_open);
    settings.address.is_open = true;
    settings.show(SettingsPage::Supernote);
    assert!(!settings.address.is_open);
    // Another place of the server is another part.
    settings.know(remote());
    assert_eq!(settings.address.part(), &Part::new(None, &remote()));
}

#[test]
fn only_a_page_with_the_address_of_this_mac_needs_a_look() {
    for page in SettingsPage::ALL {
        let shows = matches!(page, SettingsPage::Server | SettingsPage::Supernote);
        assert_eq!(open(local(), page).needs_address(), shows, "{page:?}");
        assert!(!open(remote(), page).needs_address());
        assert!(!open(AppConfig::default(), page).needs_address());
    }
}

/// The server says its addresses only at its start.
#[test]
fn the_steps_on_the_supernote_have_the_newest_address() {
    let mut now = status();
    now.server.device_urls = vec!["http://192.168.1.10:19072".to_owned()];
    let said = |known: Option<&Addresses>, config: &AppConfig| {
        let words = Words::new(Some(&now), config, NOW, &Utc).at_address(known, config);
        words.connect[1].note.clone().unwrap()
    };
    assert!(said(None, &local()).ends_with("http://192.168.1.10:19072"));
    assert!(said(Some(&wifi()), &local()).ends_with("http://192.168.1.20:19072"));
    assert!(!said(Some(&known(Vec::new())), &local()).contains("http"));
    assert!(!said(Some(&wifi()), &remote()).contains("http"));
}

#[test]
fn the_wifi_settings_open_and_nothing_else_of_them() {
    let url = Link::WifiSettings.url();
    assert!(url.starts_with("x-apple.systempreferences:") && url.contains("wifi"));
    assert!(allowed_link(url, &[]));
    assert!(!allowed_link(&format!("{url}?Advanced"), &[]));
}

/// None of the texts has a long dash.
#[test]
fn the_texts_are_plain() {
    for known in [
        named(),
        private(),
        cable(),
        lost("192.168.1.20", true),
        known(Vec::new()),
    ] {
        for config in [local(), remote()] {
            let text = format!("{:?}", Part::new(Some(&known), &config));
            assert!(!text.contains(['\u{2013}', '\u{2014}']), "{text}");
        }
    }
}
