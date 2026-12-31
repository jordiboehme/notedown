//! The part "Address for the Supernote", which the pages Server, Supernote and Setup share: the address
//! to type into the device, what became of an old one, and how this Mac keeps it.
//!
//! The words of macOS are the ones of System Settings, see [`WIFI_SETTING`].

use notedown_app_core::config::{AppConfig, Mode, without_userinfo};
use notedown_app_core::device_address::{Address as Ip, Addresses, Found, Kind};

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
    /// What has to be typed there: its name and its text.
    pub copies: Vec<(&'static str, String)>,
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
    pub steps: Vec<Step>,
    /// When the Supernote can sync.
    pub awake: String,
}

/// The part, and whether its steps are open.
#[derive(Default)]
pub struct Address {
    pub is_open: bool,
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
    matches!(page, SettingsPage::Server | SettingsPage::Supernote) && mode == Mode::Local
}

/// The sentence for a Mac that has another address at home now, so that somebody has to do something.
/// In another network there is none: at home all can be as before.
pub fn lost_at_home(known: &Addresses) -> Option<String> {
    let is_home = known.used.as_ref().is_some_and(|used| used.same_network);
    known.lost().filter(|_| is_home)
}

const DHCP: &str = "It is in the DHCP settings, as fixed lease, DHCP reservation or static DHCP.";
const ROUTER: &str =
    "In the browser. The address and the password are often on a label on the router.";

impl Part {
    /// `known` is `None` until the first look is through.
    pub fn new(known: Option<&Addresses>, config: &AppConfig) -> Self {
        match config.mode {
            Mode::Remote => Self::elsewhere(config.server_url.as_deref()),
            Mode::Local | Mode::NotSet => Self::here(known),
        }
    }

    fn here(known: Option<&Addresses>) -> Self {
        let nothing = Addresses::default();
        let all = known.unwrap_or(&nothing);
        // The Supernote does not get to a VPN or to a virtual machine.
        let has_home = |ip: &&Ip| ip.kind.is_local();
        let home = all.ips.iter().find(has_home);
        let urls = all.urls();
        let url = urls.first().filter(|_| home.is_some()).cloned();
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
            (None, _) => {
                "No address: no other device gets to this Mac now. Connect it to your home network with \
                 Wi-Fi or a cable."
            }
        };
        let first = usize::from(url.is_some());
        let named = all.names.iter().map(|_| "Name from your router".to_owned());
        let kinds = all.ips.iter().map(|ip| match ip.kind {
            Kind::WiFi => "IP address in Wi-Fi".to_owned(),
            Kind::Cable => "IP address at the cable".to_owned(),
            Kind::Other => "IP address in another network".to_owned(),
            Kind::Vpn => "VPN. The Supernote does not get there.".to_owned(),
            Kind::Container => {
                "Container or virtual machine. The Supernote does not get there.".to_owned()
            }
        });
        let others = urls.iter().cloned().zip(named.chain(kinds));
        let (keep, keep_mark) = match home {
            Some(ip) if ip.kind != Kind::WiFi => (FIXED.to_owned(), None),
            Some(ip) if ip.mac.is_none() => (wifi_first(), None),
            Some(ip) if ip.has_private_mac() => (
                format!("{WIFI_SETTING} is on. Turn it off first."),
                Some(Mark::Waits),
            ),
            Some(_) => (format!("{WIFI_SETTING} is off. {FIXED}"), None),
            None => (wifi_first(), None),
        };
        Self {
            alert: alert(all),
            url,
            about: about.to_owned(),
            others: others.skip(first).collect(),
            keep,
            keep_mark,
            steps: steps_here(home, all.host_name.as_deref()),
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
fn steps_here(home: Option<&Ip>, name: Option<&str>) -> Vec<Step> {
    // Without a network nobody knows which one it will be.
    let is_wifi = home.is_none_or(|ip| ip.kind == Kind::WiFi);
    let is_cable = home.is_none_or(|ip| ip.kind != Kind::WiFi);
    let private = home.filter(|ip| ip.mac.is_some()).map(Ip::has_private_mac);
    let is_open = is_wifi && private == Some(true);

    let mut wifi = Step::new(
        &format!("Turn {WIFI_SETTING} off"),
        format!(
            "In System Settings > Wi-Fi > Details of your home network. Other networks keep theirs.{}",
            if is_cable {
                " With a cable you do not need this step."
            } else {
                ""
            }
        ),
    );
    wifi.state = private.map(|on| match on {
        true => (Mark::Waits, "On"),
        false => (Mark::Fine, "Off"),
    });
    wifi.link = (private != Some(false)).then_some(Link::WifiSettings);

    let mut lease = Step::new("Give this Mac always the same IP address", DHCP);
    if is_open {
        lease.note += " The MAC address changes with step 1, so copy it after that.";
    }
    let copies = home.map(|ip| {
        [
            ("Name", name.map(|name| one_line(name, NAME))),
            ("MAC address", ip.mac.map(|mac| mac.to_string())),
            ("IP address", Some(ip.ip.to_string())),
        ]
    });
    let copies = copies.into_iter().flatten();
    lease.copies = copies
        .filter_map(|(what, text)| Some((what, text?)))
        .collect();

    let again = match (is_wifi, is_cable) {
        (true, false) => Step::new("Turn Wi-Fi off and on again", TAKES),
        (false, _) => Step::new("Unplug the cable and plug it in again", TAKES),
        (true, true) => Step::new("Connect this Mac again", TAKES),
    };
    let router = Step::new("Open the settings of your router", ROUTER);
    let wifi = is_wifi.then_some(wifi);
    numbered(wifi.into_iter().chain([router, lease, again]))
}

const TAKES: &str = "Only then this Mac takes the address from the router.";

fn alert(known: &Addresses) -> Option<Alert> {
    let lost = known.lost()?;
    let used = known.used.as_ref()?;
    debug_assert_eq!(used.found, Found::Gone);
    if lost_at_home(known).is_none() {
        return Some(Alert {
            mark: Mark::Off,
            text: format!(
                "{lost} This can be another network. Then the Supernote finds this Mac again when it is back."
            ),
        });
    }
    let is_ip = used.host.parse::<std::net::IpAddr>().is_ok();
    let way_out = if is_ip {
        "Give this Mac its old address back in your router, or log in again on the Supernote with the new \
         address."
    } else {
        "Log in again on the Supernote with the new address."
    };
    Some(Alert {
        mark: Mark::Problem,
        text: format!("{lost} {way_out}"),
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
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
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
