//! The address under which a Supernote finds this Mac: a name that the home network knows, else an
//! IP address, and whether the Supernote still uses an old one.
//!
//! One thread looks ([`follow`]). It sleeps until something happens: the network changed, the Mac
//! woke, the server or the config changed, the Supernote used another host, or a page wants to
//! know ([`AppCore::look_at_address`](crate::app::AppCore::look_at_address)). No timer wakes it.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub use notedown_address::{Kind, Mac};
use notedown_address::{Known, Network, Reached, name_ok, name_url};

use crate::wake::Wake;

/// How long one look asks for the names of this Mac, and how long for the host that the Supernote
/// used. Only a DNS server that does not answer takes this long.
const NAME_WAIT: Duration = Duration::from_secs(3);

/// Everything about the address of this Mac, best first. Empty when the server runs on another
/// machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Addresses {
    /// Names that the DNS server of the home network has for this Mac. They stay when the IP
    /// address changes.
    pub names: Vec<String>,
    /// The IP addresses under which the server is there. VPN and container networks are last.
    pub ips: Vec<Address>,
    /// What the Supernote used in its last request; `None` until the server knows it.
    pub used: Option<Used>,
    pub state: AddressState,
    /// The names are being looked up: a name can still come.
    pub looking: bool,
}

/// One IP address of this Mac with the port of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub ip: IpAddr,
    pub port: u16,
    /// Wi-Fi, cable, VPN and so on; [`Kind::word`] is the word for it.
    pub kind: Kind,
    /// The name of the interface, such as `en0`. Empty when no interface has the address now.
    pub interface: String,
    /// The MAC address in use, for the fixed address in the router.
    pub mac: Option<Mac>,
}

impl Address {
    /// What the user types into the Supernote.
    pub fn url(&self) -> String {
        format!("http://{}", SocketAddr::new(self.ip, self.port))
    }

    /// The MAC address is a private one, which can change: the private Wi-Fi address is on.
    pub fn has_private_mac(&self) -> bool {
        self.mac.is_some_and(Mac::is_private)
    }
}

impl From<Reached> for Address {
    fn from(reached: Reached) -> Self {
        let (kind, interface, mac) = match reached.host {
            Some(host) => (host.kind, host.interface, host.mac),
            None => (Kind::Other, String::new(), None),
        };
        Self {
            ip: reached.ip,
            port: reached.port,
            kind,
            interface,
            mac,
        }
    }
}

/// The host that the Supernote used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    /// An IP address or a name, without the port.
    pub host: String,
    pub port: Option<u16>,
    pub found: Found,
    /// The old IP address belongs to the network in which this Mac is now, so the router gave
    /// this Mac another one. Without this the Mac may only be in another network for a while,
    /// and nothing has to change on the Supernote.
    pub same_network: bool,
}

/// Whether the host leads to this Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    Here,
    Gone,
    /// Nobody can say from here, such as for an address in the internet.
    Unknown,
}

/// What the user can expect of the address.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AddressState {
    /// The Supernote uses a name that the home network knows, or can use one.
    Stable,
    /// An IP address: the router may give this Mac another one. This also when the router has a
    /// fixed one for it, as nobody can see that from here.
    #[default]
    MayChange,
    /// The Supernote looks for this Mac where it is not any more ([`Addresses::lost`]).
    Lost,
}

impl Addresses {
    /// All addresses as the user types them into the Supernote, best first.
    pub fn urls(&self) -> Vec<String> {
        // A name leads to the addresses of the home network, and the first one is the best.
        let port = self.ips.first().map(|a| a.port);
        let named = port.map(|port| self.names.iter().map(move |n| name_url(n, port)));
        let named = named.into_iter().flatten();
        named.chain(self.ips.iter().map(Address::url)).collect()
    }

    /// The address for the Supernote; `None` without a network.
    pub fn best(&self) -> Option<String> {
        self.urls().into_iter().next()
    }

    /// The sentence for [`AddressState::Lost`].
    pub fn lost(&self) -> Option<String> {
        let used = self.used.as_ref().filter(|u| u.found == Found::Gone)?;
        let now = self.now_at()?;
        Some(format!(
            "The Supernote looks for this Mac at {}. It is now at {now}.",
            used.host
        ))
    }

    /// Where the Supernote can find this Mac: a name, else an address of a home network that an
    /// interface really has.
    fn now_at(&self) -> Option<String> {
        let ip = || {
            let at_home = |a: &&Address| a.kind.is_local() && !a.interface.is_empty();
            self.ips.iter().find(at_home).map(|a| a.ip.to_string())
        };
        self.names.first().cloned().or_else(ip)
    }
}

/// What the thread works with; read again for each look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Inputs {
    /// Where the server listens; `None` when it is on another machine.
    pub(crate) listen: Option<Vec<SocketAddr>>,
    /// The host and the port that the Supernote used in its last request.
    pub(crate) used: Option<String>,
}

/// What the thread asks of the system and of the network.
pub(crate) trait Look: Send + 'static {
    /// Something that calls `changed` when the network changes, until it is dropped.
    type Watch;
    fn watch(&self, changed: impl Fn() + Send + Sync + 'static) -> Self::Watch;
    fn network(&self) -> Network;
    /// The names that the home network has for `mine`.
    fn names(&self, network: &Network, mine: &[IpAddr]) -> Vec<String>;
    /// The addresses that the home network has for `name`.
    fn resolve(&self, network: &Network, name: &str, v6: bool) -> Known<IpAddr>;
}

/// The real network.
pub(crate) struct System;

impl Look for System {
    type Watch = Option<notedown_address::Watch>;

    fn watch(&self, changed: impl Fn() + Send + Sync + 'static) -> Self::Watch {
        notedown_address::watch(changed)
    }

    fn network(&self) -> Network {
        Network::now()
    }

    fn names(&self, network: &Network, mine: &[IpAddr]) -> Vec<String> {
        notedown_address::find_names(&network.resolvers(), mine, &network.guesses(), NAME_WAIT)
    }

    fn resolve(&self, network: &Network, name: &str, v6: bool) -> Known<IpAddr> {
        let until = Instant::now() + NAME_WAIT;
        network
            .resolvers()
            .first()
            .map_or(Known::Silent, |server| server.addresses(name, v6, until))
    }
}

/// What others share with the thread. It holds nothing of the core.
pub(crate) struct Shared {
    /// The sleep of the thread.
    pub(crate) wake: Arc<Wake>,
    /// The thread was started.
    pub(crate) begun: AtomicBool,
    /// The next look asks the network again, also when nothing looks new.
    fresh: Arc<AtomicBool>,
    last: Mutex<Option<Addresses>>,
}

impl Shared {
    pub(crate) fn new(wake: Arc<Wake>) -> Self {
        Self {
            wake,
            begun: AtomicBool::new(false),
            fresh: Arc::default(),
            last: Mutex::default(),
        }
    }

    pub(crate) fn last(&self) -> Option<Addresses> {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// A callback for a look that asks the network again. It never blocks.
    pub(crate) fn look_again(&self) -> impl Fn() + Send + Sync + 'static + use<> {
        let (fresh, wake) = (self.fresh.clone(), self.wake.clone());
        move || {
            fresh.store(true, Ordering::SeqCst);
            wake.wake();
        }
    }
}

/// Looks after each wake until `ended`. `tell` gets the addresses when they changed.
pub(crate) fn follow<L: Look>(
    shared: &Shared,
    look: &L,
    ended: impl Fn() -> bool,
    inputs: impl Fn() -> Inputs,
    tell: impl Fn(&Addresses),
) {
    let publish = |addresses: Addresses| {
        let mut last = shared.last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.as_ref() != Some(&addresses) {
            *last = Some(addresses.clone());
            drop(last);
            tell(&addresses);
        }
    };
    let _watch = look.watch(shared.look_again());
    let mut known: Option<Answers> = None;
    loop {
        shared.wake.clear();
        if ended() {
            return;
        }
        let fresh = shared.fresh.swap(false, Ordering::SeqCst);
        let Inputs { listen, used } = inputs();
        let Some(listen) = listen else {
            known = None;
            publish(Addresses::default());
            shared.wake.wait(None);
            continue;
        };
        let network = look.network();
        let reached = notedown_address::reached(&listen, &network);
        let mine = notedown_address::local_ips(&reached);
        let names = |known: &Option<Answers>| known.as_ref().map(|k| k.names.clone());
        known = known.filter(|k| k.network == network && k.mine == mine);
        if fresh || known.is_none() {
            // The IP addresses do not wait for a DNS server. The old names stay while they are
            // asked for again, but not in another network.
            let old = names(&known).unwrap_or_default();
            let mut first = judge(&network, reached.clone(), old, used.as_deref(), None);
            first.looking = !mine.is_empty();
            publish(first);
            known = Some(Answers {
                names: if mine.is_empty() {
                    Vec::new()
                } else {
                    look.names(&network, &mine)
                },
                network: network.clone(),
                mine: mine.clone(),
                used: None,
            });
            if ended() {
                return;
            }
        }
        let names = names(&known).unwrap_or_default();
        if let Some(known) = &mut known {
            let host = used.as_deref().map(|u| split_host(u).0);
            // Nobody has to be asked about a name that is a known one of this Mac.
            let host = host.filter(|h| name_ok(h) && !names.contains(h) && !mine.is_empty());
            if host.as_ref() != known.used.as_ref().map(|(host, _)| host) {
                let v6 = mine.iter().all(IpAddr::is_ipv6);
                known.used = host.map(|h| {
                    let said = look.resolve(&network, &h, v6);
                    (h, said)
                });
            }
        }
        let resolved = known.as_ref().and_then(|k| k.used.as_ref());
        let resolved = resolved.map(|(_, said)| said);
        publish(judge(&network, reached, names, used.as_deref(), resolved));
        shared.wake.wait(None);
    }
}

/// What a network said, for as long as it is the same one.
struct Answers {
    network: Network,
    mine: Vec<IpAddr>,
    names: Vec<String>,
    /// The name that the Supernote used, and what the network says about it.
    used: Option<(String, Known<IpAddr>)>,
}

/// The host and the port of a `host` that the server remembered.
fn split_host(host: &str) -> (String, Option<u16>) {
    if let Ok(at) = host.parse::<SocketAddr>() {
        return (at.ip().to_string(), Some(at.port()));
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if bare.parse::<IpAddr>().is_ok() {
        return (bare.to_owned(), None);
    }
    match host.rsplit_once(':') {
        Some((name, port)) => (name.to_owned(), port.parse().ok()),
        None => (host.to_owned(), None),
    }
}

/// The addresses as one look found them. `resolved` is what the home network says about a name
/// that the Supernote used.
fn judge(
    network: &Network,
    reached: Vec<Reached>,
    names: Vec<String>,
    used: Option<&str>,
    resolved: Option<&Known<IpAddr>>,
) -> Addresses {
    let mut addresses = Addresses {
        names,
        ips: reached.into_iter().map(Address::from).collect(),
        ..Addresses::default()
    };
    // Only where the Supernote can be too, an address can be the wrong one.
    let at_home = addresses.now_at().is_some();
    let is_mine = |ip: &IpAddr| network.ips.iter().any(|i| i.ip == *ip);
    let of_ip = |ip: IpAddr| match is_mine(&ip) {
        true => Found::Here,
        false if at_home && notedown_address::is_private(ip) => Found::Gone,
        false => Found::Unknown,
    };
    addresses.used = used.map(split_host).map(|(host, port)| {
        let old_ip = host.parse::<IpAddr>().ok();
        let found = match (old_ip, resolved) {
            (Some(ip), _) => of_ip(ip),
            _ if addresses.names.contains(&host) => Found::Here,
            (None, Some(Known::As(ips))) => match ips.iter().any(is_mine) {
                true => Found::Here,
                false => ips.first().map_or(Found::Unknown, |ip| of_ip(*ip)),
            },
            // Another network does not know the names of the home network.
            (None, Some(Known::No)) if at_home && network.has_domain_of(&host) => Found::Gone,
            _ => Found::Unknown,
        };
        let near = |ip| {
            let mut local = network.ips.iter().filter(|i| i.kind.is_local());
            local.any(|i| i.is_near(ip))
        };
        Used {
            // A name that is gone was one of this network.
            same_network: old_ip.map_or(found == Found::Gone, near),
            host,
            port,
            found,
        }
    });
    let by_name = |used: &Used| used.host.parse::<IpAddr>().is_err();
    addresses.state = match &addresses.used {
        Some(used) if used.found == Found::Gone => AddressState::Lost,
        Some(used) if used.found == Found::Here && by_name(used) => AddressState::Stable,
        None if !addresses.names.is_empty() => AddressState::Stable,
        _ => AddressState::MayChange,
    };
    addresses
}

#[cfg(test)]
pub(crate) mod tests;
