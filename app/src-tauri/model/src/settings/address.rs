//! The part "Address for the Supernote", which the pages Server, Supernote and Setup share: the address
//! to type into the device, what became of an old one, and how this Mac keeps it.
//!
//! The words of macOS are the ones of System Settings, see [`WIFI_SETTING`].

use std::net::IpAddr;

use notedown_app_core::config::{AppConfig, Mode, without_userinfo};
use notedown_app_core::device_address::{Address as Ip, Addresses, Found, Kind, Moved};

use super::{Link, supernote};
use crate::SettingsPage;
use crate::panel::Mark;
use crate::text::{NAME, one_line};

/// The name of the part.
pub const TITLE: &str = "Address for the Supernote";
pub const OTHERS: &str = "Other addresses";
pub const KEEP: &str = "How to keep this address";
/// The name of the setting in System Settings > Wi-Fi > Details.
pub const WIFI_SETTING: &str = "Private Wi-Fi Address";

/// Something to do so that the address stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// With its number.
    pub title: String,
    pub note: String,
    /// Whether it is done, as far as this Mac can see it.
    pub state: Option<(Mark, &'static str)>,
    pub link: Option<Link>,
    /// What has to be typed there.
    pub copies: Vec<Copy>,
}

/// A value for the router.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub name: &'static str,
    pub text: String,
    /// What it has to do with the Supernote or with the other values.
    pub note: Option<&'static str>,
}

/// What became of the address that the Supernote uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub mark: Mark,
    pub text: String,
}

/// What the part shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub alert: Option<Alert>,
    /// The address to type into the Supernote.
    pub url: Option<String>,
    /// What kind of address it is, or why there is none.
    pub about: String,
    /// The other addresses, and what each is.
    pub others: Vec<(String, String)>,
    /// What the closed steps say.
    pub keep: String,
    pub keep_mark: Option<Mark>,
    /// When the steps have to be done.
    pub before: Option<&'static str>,
    pub steps: Vec<Step>,
    /// When the Supernote can sync.
    pub awake: String,
}

/// The part, and whether its steps are open.
#[derive(Default)]
pub struct Address {
    pub is_open: bool,
    /// Somebody asked for the part, so the page moves to it once.
    pub comes_into_view: bool,
    known: Option<Addresses>,
    part: Part,
}

impl Address {
    pub(super) fn new(config: &AppConfig) -> Self {
        let mut new = Self::default();
        new.make(config);
        new
    }

    pub fn part(&self) -> &Part {
        &self.part
    }

    pub(super) fn is(&mut self, known: Addresses, config: &AppConfig) {
        self.known = Some(known);
        self.make(config);
    }

    pub(super) fn make(&mut self, config: &AppConfig) {
        self.part = Part::new(self.known.as_ref(), config);
    }
}

/// Whether this page has the part. Only then somebody has to look for the address.
pub fn is_on(page: SettingsPage, mode: Mode) -> bool {
    let has_it = matches!(
        page,
        SettingsPage::Server | SettingsPage::Supernote | SettingsPage::Setup
    );
    has_it && mode == Mode::Local
}

/// The old and the new place of a Mac that is perhaps at home, so that somebody may have to do something. The
/// range of addresses and the domain are the same in very many homes, so what is said about it needs the
/// condition [`AT_HOME`]. In a network that is surely another one there is nothing: at home all can be as
/// before.
pub fn moved_at_home(known: &Addresses) -> Option<Moved> {
    let is_home = known.used.as_ref().is_some_and(|used| used.same_network);
    known.moved().filter(|_| is_home)
}

const AT_HOME: &str = "If this is your home network";
const DHCP: &str = "In the DHCP settings or the list of devices, as fixed lease or reservation.";
const ROUTER: &str =
    "In the browser. The address and the password are often on a label on the router.";
const BEFORE: &str = "Do this before you log in on the Supernote.";

impl Part {
    /// `known` is `None` until the first look is through.
    pub fn new(known: Option<&Addresses>, config: &AppConfig) -> Self {
        match config.mode {
            Mode::Remote => Self::elsewhere(config.server_url.as_deref()),
            Mode::Local | Mode::NotSet => {
                let first =
                    config.account.is_none() || known.is_some_and(|known| known.no_supernote);
                Self {
                    before: first.then_some(BEFORE),
                    ..Self::here(known)
                }
            }
        }
    }

    fn here(known: Option<&Addresses>) -> Self {
        let nothing = Addresses::default();
        let all = known.unwrap_or(&nothing);
        let home = all.at_home();
        let urls = all.urls();
        // The names come first. All of them lead to the address at home.
        let first = home.map(|home| match all.names.is_empty() {
            true => all.ips.iter().position(|ip| ip == home).unwrap_or(0),
            false => 0,
        });
        let url = first.and_then(|first| urls.get(first)).cloned();
        let about = match (home, all.names.is_empty()) {
            (Some(_), false) => {
                "A name that your router knows. It stays when the IP address of this Mac changes."
            }
            (Some(ip), true) => match (all.looking, ip.kind) {
                (true, _) => "The IP address of this Mac. Notedown looks for a name too...",
                (_, Kind::WiFi) => {
                    "The IP address of this Mac in Wi-Fi. Your router can change it."
                }
                (_, Kind::Cable) => {
                    "The IP address of this Mac at the cable. Your router can change it."
                }
                _ => "The IP address of this Mac. Your router can change it.",
            },
            (None, _) if known.is_none() => "Looking for the address...",
            (None, _) if all.only_here => {
                "The server is open for this Mac only, so the Supernote does not get there. Its address is \
                 in server.toml."
            }
            (None, _) if all.ips.iter().any(is_gone) => {
                "The server listens at an address that this Mac does not have now."
            }
            (None, _) => {
                "No address: no other device gets to this Mac now. Connect it to your home network with \
                 Wi-Fi or a cable."
            }
        };
        let named = all.names.iter().map(|_| "Name from your router".to_owned());
        let others = urls
            .into_iter()
            .zip(named.chain(all.ips.iter().map(kind_of)));
        let others = others.enumerate().filter(|(n, _)| Some(*n) != first);
        let connections = Connections::of(all);
        let (keep, keep_mark) = match (home, connections.wifi) {
            (Some(_), None) => (FIXED.to_owned(), None),
            (Some(_), Some(ip)) if ip.has_private_mac() => (
                format!("{WIFI_SETTING} is on. Turn it off first."),
                Some(Mark::Waits),
            ),
            (Some(_), Some(ip)) if ip.mac.is_some() => {
                (format!("{WIFI_SETTING} is off. {FIXED}"), None)
            }
            _ => (wifi_first(), None),
        };
        Self {
            alert: alert(all),
            url,
            about: about.to_owned(),
            others: others.map(|(_, other)| other).collect(),
            keep,
            keep_mark,
            before: None,
            steps: steps_here(all, &connections),
            awake: "The Supernote syncs only while this Mac is on and awake.".to_owned(),
        }
    }

    /// The server runs on another machine, and this Mac knows only what somebody typed.
    fn elsewhere(url: Option<&str>) -> Self {
        let url = url.map(without_userinfo).map(|url| one_line(&url, NAME));
        let url = url.filter(|url| !url.is_empty());
        let (url, about) = match url {
            None => (None, "Type the address of the server first.".to_owned()),
            Some(url) if is_for_others(&url) => {
                (Some(url), "The address of the other machine.".to_owned())
            }
            // Whether a Supernote finds such a name is not known.
            Some(url) => {
                let about = format!(
                    "This Mac uses {url}, but the Supernote may not find it there. Enter the IP address of \
                     the other machine, or the name that your router has for it."
                );
                (None, about)
            }
        };
        let steps = [
            (
                "Look for a private Wi-Fi address",
                "Only when the other machine is in Wi-Fi: turn off what changes its MAC address in your home \
                 network. On a Mac this is \"Private Wi-Fi Address\".",
            ),
            ("Open the settings of your router", ROUTER),
            ("Give the other machine always the same IP address", DHCP),
            (
                "Connect the other machine again",
                "Turn its Wi-Fi off and on, or unplug its cable and plug it in again. Only then it takes the \
                 address from the router.",
            ),
        ];
        Self {
            url,
            about,
            keep: "Give the other machine a fixed address in your router.".to_owned(),
            steps: numbered(steps.map(|(title, note)| Step::new(title, note))),
            awake: "The Supernote syncs only while the other machine is on and awake.".to_owned(),
            ..Self::default()
        }
    }
}

/// The server listens at an address that no interface of this Mac has.
fn is_gone(ip: &Ip) -> bool {
    ip.interface.is_empty()
}

/// What stands below one of the other addresses.
fn kind_of(ip: &Ip) -> String {
    let what = match ip.kind {
        _ if is_gone(ip) => return "This Mac does not have it now.".to_owned(),
        Kind::Vpn => return "VPN. The Supernote does not get there.".to_owned(),
        Kind::Container => {
            return "Container or virtual machine. The Supernote does not get there.".to_owned();
        }
        Kind::WiFi => "IP address in Wi-Fi",
        Kind::Cable => "IP address at the cable",
        Kind::Other => "IP address in another network",
    };
    match ip.default_route {
        true => what.to_owned(),
        false => format!("{what}, without a router"),
    }
}

/// How this Mac is in the network at home. Wi-Fi can be on besides a cable.
struct Connections<'a> {
    wifi: Option<&'a Ip>,
    cable: Option<&'a Ip>,
    /// The one with the address for the router: of the Supernote, else the best one. `None` when nobody
    /// knows it.
    own: Option<&'a Ip>,
    /// The IP address that the Supernote uses in this network.
    used: Option<IpAddr>,
}

impl<'a> Connections<'a> {
    fn of(all: &'a Addresses) -> Self {
        let home = || all.ips.iter().filter(|ip| ip.is_at_home());
        let used = all.used.as_ref().filter(|used| used.same_network);
        let used = used.and_then(|used| used.host.parse().ok());
        // An address of a VPN is none for the router, and neither is one that works but is not of this
        // Mac: it belongs to the machine that passes it on.
        let used = used.filter(|ip| match all.ips.iter().find(|own| own.ip == *ip) {
            Some(own) => own.is_at_home(),
            None => all
                .used
                .as_ref()
                .is_some_and(|used| used.found != Found::Works),
        });
        Self {
            wifi: home().find(|ip| ip.kind == Kind::WiFi),
            cable: home().find(|ip| ip.kind != Kind::WiFi),
            own: match used {
                Some(used) => home().find(|ip| ip.ip == used),
                None => home().next(),
            },
            used,
        }
    }
}

const FIXED: &str = "Give this Mac a fixed address in your router.";

fn wifi_first() -> String {
    format!("Turn {WIFI_SETTING} off, then give this Mac a fixed address in your router.")
}

impl Step {
    fn new(title: &str, note: impl Into<String>) -> Self {
        Self {
            title: title.to_owned(),
            note: note.into(),
            state: None,
            link: None,
            copies: Vec::new(),
        }
    }
}

fn numbered(steps: impl IntoIterator<Item = Step>) -> Vec<Step> {
    let steps = steps.into_iter().enumerate();
    let steps = steps.map(|(n, step)| Step {
        title: format!("{}. {}", n + 1, step.title),
        ..step
    });
    steps.collect()
}

/// The order matters: the first step changes the MAC address, by which the router knows this Mac.
fn steps_here(all: &Addresses, connections: &Connections<'_>) -> Vec<Step> {
    let home = all.at_home();
    // Without a network nobody knows which one it will be.
    let is_wifi = home.is_none() || connections.wifi.is_some();
    let is_cable = home.is_none() || connections.cable.is_some();
    let private = connections.wifi.filter(|ip| ip.mac.is_some());
    let private = private.map(Ip::has_private_mac);

    let mut wifi = Step::new(
        &format!("Turn {WIFI_SETTING} off"),
        "In System Settings > Wi-Fi > Details of your home network, choose \"Off\". Other networks keep \
         theirs.",
    );
    if home.is_none() {
        wifi.note += " With a cable you do not need this step.";
    } else if is_cable {
        wifi.note += " The cable does not need this.";
    }
    wifi.state = private.map(|on| match on {
        true => (Mark::Waits, "On"),
        false => (Mark::Fine, "Off"),
    });
    wifi.link = (private != Some(false)).then_some(Link::WifiSettings);

    let mut router = Step::new("Open the settings of your router", ROUTER);
    let of = connections.own.or(home).and_then(|ip| ip.router);
    if let Some((ip, link)) = of.and_then(|ip| Some((ip, Link::router(ip)?))) {
        router.note = format!(
            "In the browser at http://{ip}. The password is often on a label on the router."
        );
        router.link = Some(link);
    }

    let mut lease = Step::new("Give this Mac always the same IP address", DHCP);
    if private == Some(true) {
        lease.note += " The MAC address changes with step 1, so copy it after that.";
    }
    let has_two = connections.wifi.is_some() && connections.cable.is_some();
    if has_two && connections.own.is_none() {
        lease.note += " Take the MAC address of the connection that this Mac always uses.";
    }
    lease.copies = copies(all, connections);

    let again = match (is_wifi, is_cable) {
        (true, false) => Step::new("Turn Wi-Fi off and on again", TAKES),
        (false, _) => Step::new("Unplug the cable and plug it in again", TAKES),
        (true, true) => Step::new("Connect this Mac again", format!("{BOTH} {TAKES}")),
    };
    let wifi = is_wifi.then_some(wifi);
    numbered(wifi.into_iter().chain([router, lease, again]))
}

/// What the router wants to know. Nothing without a network.
fn copies(all: &Addresses, connections: &Connections<'_>) -> Vec<Copy> {
    let Some(home) = all.at_home() else {
        return Vec::new();
    };
    let new = |name, text, note| Copy { name, text, note };
    let name = all.host_name.as_deref();
    let name = name.map(|name| new("Name", one_line(name, NAME), None));
    let has_two = connections.wifi.is_some() && connections.cable.is_some();
    let both = [connections.cable, connections.wifi].into_iter().flatten();
    let macs = both.filter_map(|ip| {
        let name = match ip.kind {
            _ if !has_two => "MAC address",
            Kind::WiFi => "MAC address, Wi-Fi",
            Kind::Cable => "MAC address, cable",
            _ => "MAC address, other network",
        };
        let is_own = |own: &Ip| own.interface == ip.interface;
        let note = has_two && connections.own.is_some_and(is_own);
        let note = note.then_some("belongs to the IP address below");
        Some(new(name, ip.mac?.to_string(), note))
    });
    let ip = match connections.used {
        Some(used) => {
            let note = "the address the Supernote already uses";
            new("IP address", used.to_string(), Some(note))
        }
        None => new("IP address", home.ip.to_string(), None),
    };
    name.into_iter().chain(macs).chain([ip]).collect()
}

const BOTH: &str = "Turn Wi-Fi off and on again, or unplug the cable and plug it in again.";
const TAKES: &str = "Only then this Mac takes the address from the router.";

fn alert(known: &Addresses) -> Option<Alert> {
    let Moved { from, to } = known.moved()?;
    if moved_at_home(known).is_none() {
        return Some(Alert {
            mark: Mark::Off,
            text: format!(
                "If this is not your home network, nothing is wrong: the Supernote looks for this Mac at \
                 {from}, and finds it there again when this Mac is back home."
            ),
        });
    }
    let is_ip = from.parse::<IpAddr>().is_ok();
    // The router can give back an address, but no name and no port. With another port `from` is a URL.
    let way_out = if is_ip {
        "Give this Mac its old address back in your router, or log in again on the Supernote with the new \
         address."
    } else {
        "Log in again on the Supernote with the new address."
    };
    Some(Alert {
        mark: Mark::Waits,
        text: format!(
            "{AT_HOME}: the Supernote still looks for this Mac at {from}, but it is now at {to}. {way_out}"
        ),
    })
}

/// Whether other devices can use this address too. Not known for a name of Bonjour.
fn is_for_others(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match host.strip_prefix('[') {
        Some(ip) => ip.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if let Ok(ip) = host.parse::<IpAddr>() {
        return !ip.is_loopback() && !ip.is_unspecified();
    }
    !host.is_empty() && host != "localhost" && !host.ends_with(".local")
}

impl super::Words {
    /// The steps on the Supernote name the address of the newest look, not the one that the server said
    /// at its start.
    #[must_use]
    pub fn at_address(mut self, known: Option<&Addresses>, config: &AppConfig) -> Self {
        if let Some(known) = known {
            let url = Part::new(Some(known), config).url;
            self.connect = supernote::connect(config.mode, url.as_slice());
        }
        self
    }
}
