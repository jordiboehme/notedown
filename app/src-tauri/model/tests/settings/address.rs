use notedown_app_core::device_address::{AddressState, Addresses, Found, Kind, Used};
use notedown_app_core::links::allowed_link;
use notedown_app_model::panel::Mark;
use notedown_app_model::settings::address::{Part, Step, moved_at_home};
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
    copies.map(|one| (one.name, one.text.as_str())).collect()
}

/// What stands behind the values for the router.
fn notes(part: &Part) -> Vec<(&'static str, Option<&'static str>)> {
    let copies = lease(part).copies.iter();
    copies.map(|one| (one.name, one.note)).collect()
}

const USED: Option<&str> = Some("the address the Supernote already uses");
const BELONGS: Option<&str> = Some("belongs to the IP address below");

const ROUTER: std::net::Ipv4Addr = std::net::Ipv4Addr::new(192, 168, 1, 1);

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
            ("MAC address", "00:00:5e:00:53:01"),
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
    let links: Vec<_> = part.steps.iter().filter_map(|step| step.link).collect();
    assert_eq!(links, [Link::Router(ROUTER)]);
}

/// The range of addresses and the domain are the same in very many homes, so nobody knows whether this is
/// the own one: the hint begins with the condition, and it is no problem.
#[test]
fn a_lost_address_is_a_hint_with_a_condition_and_says_the_way_out() {
    let found = part(&lost("192.168.1.20", true));
    let alert = found.alert.unwrap();
    assert_eq!(alert.mark, Mark::Waits);
    assert_eq!(
        alert.text,
        "If this is your home network: the Supernote still looks for this Mac at 192.168.1.20, but it is \
         now at 192.168.1.35. Give this Mac its old address back in your router, or log in again on the \
         Supernote with the new address."
    );
    assert_eq!(found.url.as_deref(), Some("http://192.168.1.35:19072"));
    // The router cannot give a name back in the same way.
    let name = part(&lost("old-mac.fritz.box", true)).alert.unwrap().text;
    assert!(name.starts_with("If this is your home network: "), "{name}");
    assert!(
        name.contains("Log in again") && !name.contains("old address"),
        "{name}"
    );
}

/// Who gives the new address a fixed place in the router does not help the Supernote.
#[test]
fn the_router_gets_the_address_that_the_supernote_uses() {
    let ip = |known: &Addresses| {
        let part = part(known);
        let copy = lease(&part).copies.last().unwrap().clone();
        assert_eq!(copy.name, "IP address");
        (copy.text, copy.note)
    };
    let own = |ip: &str, note| (ip.to_owned(), note);
    assert_eq!(ip(&lost("192.168.1.20", true)), own("192.168.1.20", USED));
    assert_eq!(
        ip(&used(wifi(), "192.168.1.20", 19072)),
        own("192.168.1.20", USED)
    );
    // Without one it is the address of now, also with one of another network or with a name.
    assert_eq!(ip(&wifi()), own("192.168.1.20", None));
    assert_eq!(ip(&lost("192.168.7.20", false)), own("192.168.1.35", None));
    assert_eq!(
        ip(&lost("old-mac.fritz.box", true)),
        own("192.168.1.35", None)
    );
    assert_eq!(
        ip(&used(named(), "10.8.0.2", 19072)),
        own("192.168.1.20", None)
    );
}

/// A proxy at 192.168.1.2 passes it on: whoever gives this Mac that address has two machines at one.
#[test]
fn an_address_that_works_is_not_the_one_for_the_router() {
    let works = |host: &str| {
        let mut known = used(wifi(), host, 80);
        known.used.as_mut().unwrap().found = Found::Works;
        part(&known)
    };
    let ip = |part: &Part| lease(part).copies.last().unwrap().clone();
    let proxy = works("192.168.1.2");
    assert_eq!(proxy.alert, None);
    assert_eq!(
        (ip(&proxy).text, ip(&proxy).note),
        ("192.168.1.20".to_owned(), None)
    );
    // Only the port is passed on. The address is still one of this Mac.
    let port = works("192.168.1.20");
    assert_eq!(port.alert, None);
    assert_eq!(
        (ip(&port).text, ip(&port).note),
        ("192.168.1.20".to_owned(), USED)
    );
}

/// Who never did it finds each word in the settings of the Mac and of the router.
#[test]
fn the_steps_say_where_and_how() {
    let choose = "In System Settings > Wi-Fi > Details of your home network, choose \"Off\". Other \
                  networks keep theirs.";
    assert_eq!(part(&private()).steps[0].note, choose);
    let lease_at = "In the DHCP settings or the list of devices, as fixed lease or reservation.";
    assert_eq!(lease(&part(&wifi())).note, lease_at);
    assert_eq!(Part::new(None, &remote()).steps[2].note, lease_at);
    let again = "Turn Wi-Fi off and on again, or unplug the cable and plug it in again. Only then this Mac \
                 takes the address from the router.";
    for known in [both(), known(Vec::new())] {
        let part = part(&known);
        let last = part.steps.last().unwrap();
        assert_eq!(
            (last.title.as_str(), last.note.as_str()),
            ("4. Connect this Mac again", again)
        );
    }
}

/// The Mac is where it was, but the server has another port. The router cannot help with that.
#[test]
fn another_port_is_the_same_hint_with_the_whole_address() {
    let known = used(wifi(), "192.168.1.20", 8080);
    let alert = part(&known).alert.unwrap();
    assert_eq!(alert.mark, Mark::Waits);
    assert_eq!(
        alert.text,
        "If this is your home network: the Supernote still looks for this Mac at \
         http://192.168.1.20:8080, but it is now at http://192.168.1.20:19072. Log in again on the \
         Supernote with the new address."
    );
    assert!(moved_at_home(&known).is_some());
    assert_eq!(part(&used(wifi(), "192.168.1.20", 19072)).alert, None);
}

#[test]
fn wifi_besides_a_cable_keeps_its_step() {
    let both = both();
    let found = part(&both);
    assert_eq!(found.url.as_deref(), Some("http://192.168.1.30:19072"));
    assert_eq!(
        titles(&found),
        [
            "1. Turn Private Wi-Fi Address off",
            "2. Open the settings of your router",
            "3. Give this Mac always the same IP address",
            "4. Connect this Mac again",
        ]
    );
    let state = Some((Mark::Waits, "On"));
    assert_eq!(
        (found.steps[0].state, found.keep_mark),
        (state, Some(Mark::Waits))
    );
    let note = &found.steps[0].note;
    assert!(note.ends_with("The cable does not need this."), "{note}");
    let (wire, air) = ("MAC address, cable", "MAC address, Wi-Fi");
    assert_eq!(
        copies(&found)[1..],
        [
            (wire, "00:00:5e:00:53:02"),
            (air, "02:00:5e:00:53:01"),
            ("IP address", "192.168.1.30"),
        ]
    );
    let of = |known: &Addresses| notes(&part(known))[1..].to_vec();
    assert_eq!(
        of(&both),
        [(wire, BELONGS), (air, None), ("IP address", None)]
    );
    // The one that the Supernote uses comes before the better one.
    let at_wifi = used(both.clone(), "192.168.1.20", 19072);
    assert_eq!(copies(&part(&at_wifi))[3].1, "192.168.1.20");
    assert_eq!(
        of(&at_wifi),
        [(wire, None), (air, BELONGS), ("IP address", USED)]
    );
    let choose = "the connection that this Mac always uses";
    for known in [&both, &at_wifi] {
        assert!(!lease(&part(known)).note.contains(choose));
    }
    // Nobody knows which of the two had the old one.
    let gone = Addresses {
        ips: both.ips,
        ..lost("192.168.1.10", true)
    };
    assert_eq!(of(&gone), [(wire, None), (air, None), ("IP address", USED)]);
    let note = &lease(&part(&gone)).note.clone();
    assert!(note.contains(choose), "{note}");
}

/// An IPv6 address of the same interface has the same MAC address.
#[test]
fn a_connection_has_one_line_for_its_mac_address() {
    let two = known(vec![
        at("192.168.1.20", Kind::WiFi, Some(OWN)),
        at("fd00::20", Kind::WiFi, Some(OWN)),
    ]);
    let names: Vec<_> = notes(&part(&two));
    assert_eq!(
        names,
        [("Name", None), ("MAC address", None), ("IP address", None)]
    );
}

/// The large address is one that this Mac has now, in a network with a router.
#[test]
fn an_address_that_this_mac_does_not_have_is_never_the_one_to_type() {
    let gone = part(&not_here());
    assert_eq!(gone.url, None);
    assert_eq!(
        gone.about,
        "The server listens at an address that this Mac does not have now."
    );
    let other = (
        "http://192.168.1.10:19072".to_owned(),
        "This Mac does not have it now.".to_owned(),
    );
    assert_eq!(gone.others, [other]);
    assert_eq!(copies(&gone), []);

    let mut alone = cable();
    alone.ips[0].default_route = false;
    let found = part(&alone);
    assert_eq!(found.url, None);
    assert!(found.about.starts_with("No address"), "{}", found.about);
    assert_eq!(
        found.others[0].1,
        "IP address at the cable, without a router"
    );
    // The next one is the right one, wherever it stands.
    alone.ips.extend(wifi().ips);
    alone.ips[0].ip = "192.168.56.1".parse().unwrap();
    let found = part(&alone);
    assert_eq!(found.url.as_deref(), Some("http://192.168.1.20:19072"));
    assert_eq!(found.others.len(), 1);
    assert_eq!(found.others[0].0, "http://192.168.56.1:19072");
}

#[test]
fn a_server_for_this_mac_alone_says_so() {
    let found = part(&Addresses {
        only_here: true,
        ..known(Vec::new())
    });
    assert_eq!(found.url, None);
    assert_eq!(
        found.about,
        "The server is open for this Mac only, so the Supernote does not get there. Its address is in \
         server.toml."
    );
}

#[test]
fn the_page_of_the_router_can_be_opened() {
    let found = part(&wifi());
    assert_eq!(found.steps[1].link, Some(Link::Router(ROUTER)));
    assert_eq!(
        found.steps[1].note,
        "In the browser at http://192.168.1.1. The password is often on a label on the router."
    );
    let mut unknown = wifi();
    unknown.ips[0].router = None;
    // What is no address of a home is not opened.
    for ip in [
        [203, 0, 113, 1],
        [127, 0, 0, 1],
        [169, 254, 1, 1],
        [100, 64, 0, 1],
    ] {
        assert_eq!(Link::router(ip.into()), None, "{ip:?}");
    }
    let opens = Link::router(ROUTER).unwrap();
    assert_eq!(
        (opens, opens.url().as_ref()),
        (Link::Router(ROUTER), "http://192.168.1.1")
    );
    let mut far = wifi();
    far.ips[0].router = Some([203, 0, 113, 1].into());
    for known in [unknown, far, known(Vec::new())] {
        let step = &part(&known).steps[1];
        assert_eq!(step.link, None);
        assert!(
            step.note.starts_with("In the browser. The address and"),
            "{}",
            step.note
        );
    }
}

#[test]
fn the_first_supernote_waits_for_the_steps() {
    let before = |known: &Addresses, config: &AppConfig| Part::new(Some(known), config).before;
    let first = Addresses {
        no_supernote: true,
        ..wifi()
    };
    let said = Some("Do this before you log in on the Supernote.");
    assert_eq!(before(&first, &local()), said);
    assert_eq!(before(&wifi(), &local()), None);
    // Without an account no Supernote can be there.
    assert_eq!(before(&wifi(), &AppConfig::default()), said);
}

/// The name of a machine can be anything.
#[test]
fn a_strange_name_of_the_mac_stays_one_line() {
    let odd = Addresses {
        host_name: Some(format!("garden\nmac\u{202e}{}", "x".repeat(5000))),
        ..wifi()
    };
    let part = part(&odd);
    let name = copies(&part)[0].1.to_owned();
    assert!(
        name.starts_with("garden mac") && !name.contains(['\n', '\u{202e}']),
        "{name}"
    );
    assert!(name.chars().count() < 500);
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
    assert_eq!(moved_at_home(&away), None);
    assert!(moved_at_home(&lost("192.168.7.20", true)).is_some());
    for found in [Found::Unknown, Found::Here] {
        let mut known = lost("192.168.1.20", true);
        known.used = known.used.map(|used| Used { found, ..used });
        known.state = AddressState::MayChange;
        assert_eq!(part(&known).alert, None, "{found:?}");
        assert_eq!(moved_at_home(&known), None);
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
        "http://0.0.0.0:19072",
        "http://[::]:19072",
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
        let shows = matches!(
            page,
            SettingsPage::Server | SettingsPage::Supernote | SettingsPage::Setup
        );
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
    let url = url.as_ref();
    assert!(url.starts_with("x-apple.systempreferences:") && url.contains("wifi"));
    assert!(allowed_link(url, &[]));
    assert!(!allowed_link(&format!("{url}?Advanced"), &[]));
}

/// A link that failed says it at its own button.
#[test]
fn it_is_known_which_link_failed() {
    let mut settings = open(local(), SettingsPage::Supernote);
    let asks = settings.open_link(Link::WifiSettings);
    settings.answer(asks[0].lost(), NOW);
    let failed = settings.failed_link().map(|(link, _)| link);
    assert_eq!(failed, Some(Link::WifiSettings));
    let why = "The browser did not open.".to_owned();
    settings.answer(Answer::NotOpened(Link::Router(ROUTER), why.clone()), NOW);
    assert_eq!(
        settings.failed_link(),
        Some((Link::Router(ROUTER), why.as_str()))
    );
    settings.show(SettingsPage::Server);
    assert_eq!(settings.failed_link(), None);
}

/// Another way to the page does not move it.
#[test]
fn the_page_moves_to_the_part_only_when_somebody_asked() {
    let mut settings = open(local(), SettingsPage::Supernote);
    settings.show_address();
    assert!(settings.address.comes_into_view);
    settings.show(SettingsPage::Server);
    assert!(!settings.address.comes_into_view);
    settings.show_address();
    assert_eq!(settings.page(), SettingsPage::Supernote);
    assert!(settings.address.comes_into_view);
}

/// None of the texts has a long dash.
#[test]
fn the_texts_are_plain() {
    for known in [
        named(),
        private(),
        cable(),
        both(),
        not_here(),
        lost("192.168.1.20", true),
        known(Vec::new()),
    ] {
        for config in [local(), remote()] {
            let text = format!("{:?}", Part::new(Some(&known), &config));
            assert!(!text.contains(['\u{2013}', '\u{2014}']), "{text}");
        }
    }
}
