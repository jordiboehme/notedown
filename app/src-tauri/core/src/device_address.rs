//! The address under which a Supernote finds this Mac: a name that the home network knows, else an
//! IP address, and whether the Supernote still uses an old one.
//!
//! One thread looks ([`follow`]). It sleeps until something happens: the network changed, the Mac
//! woke, the server or the config changed, the Supernote used another host, or a page wants to
//! know ([`AppCore::look_at_address`](crate::app::AppCore::look_at_address)). No timer wakes it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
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
    /// The name that this Mac gives itself, as the router may show it in its list.
    pub host_name: Option<String>,
    /// The server listens for this Mac alone, so no other device gets to it.
    pub only_here: bool,
    /// The server answered, and no Supernote belongs to the account yet.
    pub no_supernote: bool,
}

/// Where the Supernote looks for this Mac, and where it is now: two hosts, or two URLs when the port is
/// another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub from: String,
    pub to: String,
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
    /// The interface leads to a router ([`Network::has_default_route`]). Without this the
    /// address is never named as the new place of this Mac.
    pub default_route: bool,
    /// The router of the interface.
    pub router: Option<Ipv4Addr>,
}

impl Address {
    /// What the user types into the Supernote.
    pub fn url(&self) -> String {
        format!("http://{}", SocketAddr::new(self.ip, self.port))
    }

    /// This Mac has it now, in a network of the home with a router.
    pub fn is_at_home(&self) -> bool {
        self.kind.is_local() && self.default_route
    }

    /// The MAC address is a private one, which can change: the private Wi-Fi address is on.
    pub fn has_private_mac(&self) -> bool {
        self.mac.is_some_and(Mac::is_private)
    }
}

impl Address {
    fn new(reached: Reached, network: &Network) -> Self {
        let (kind, interface, mac, router) = match reached.host {
            Some(host) => (host.kind, host.interface, host.mac, host.router),
            None => (Kind::Other, String::new(), None, None),
        };
        Self {
            ip: reached.ip,
            port: reached.port,
            default_route: network.has_default_route(&interface),
            kind,
            interface,
            mac,
            router,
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
    /// Not to an address of this Mac, or to another port, but a sync or a login that ended since then
    /// proves that it works. Another machine can pass it on, such as a proxy.
    Works,
    Gone,
    /// Nobody can say from here, such as for an address in the internet or in a VPN that is off.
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
    /// The Supernote looks for this Mac where it is not any more ([`Addresses::moved`]).
    Lost,
}

impl Addresses {
    /// All addresses as the user types them into the Supernote, best first.
    pub fn urls(&self) -> Vec<String> {
        // A name leads to the addresses of the home network, and the first one is the best.
        // There is no name when their ports differ.
        let port = self.ips.first().map(|a| a.port);
        let named = port.map(|port| self.names.iter().map(move |n| name_url(n, port)));
        let named = named.into_iter().flatten();
        named.chain(self.ips.iter().map(Address::url)).collect()
    }

    /// The address for the Supernote; `None` without a network.
    pub fn best(&self) -> Option<String> {
        self.urls().into_iter().next()
    }

    /// That the Supernote looks for this Mac at another place ([`AddressState::Lost`]). It is right also
    /// when the Mac is only in another network for a while: look at [`Used::same_network`] before you tell
    /// the user to change something on the Supernote or in the router.
    pub fn moved(&self) -> Option<Moved> {
        let used = self.used.as_ref()?;
        let now = self.at_home()?;
        // An unknown port is no other one. A server can have several.
        let is_there = |port: &u16| self.ips.iter().any(|a| a.port == *port);
        let other_port = used.port.filter(|port| !is_there(port));
        let to = match used.found {
            Found::Gone => self.names.first().cloned(),
            Found::Here if other_port.is_some() => Some(used.host.clone()),
            Found::Here | Found::Works | Found::Unknown => return None,
        };
        let to = to.unwrap_or_else(|| now.ip.to_string());
        Some(match other_port {
            Some(port) => Moved {
                from: url_of(&used.host, port),
                to: url_of(&to, now.port),
            },
            None => Moved {
                from: used.host.clone(),
                to,
            },
        })
    }

    /// The address at which the Supernote can find this Mac, but only when the Mac is in a network with a
    /// router. A network of virtual machines is not its new place.
    pub fn at_home(&self) -> Option<&Address> {
        self.ips.iter().find(|a| a.is_at_home())
    }
}

fn url_of(host: &str, port: u16) -> String {
    match host.parse::<IpAddr>() {
        Ok(ip) => format!("http://{}", SocketAddr::new(ip, port)),
        Err(_) => name_url(host, port),
    }
}

/// What the thread works with; read again for each look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Inputs {
    /// Where the server listens; `None` when it is on another machine.
    pub(crate) listen: Option<Vec<SocketAddr>>,
    /// The host and the port that the Supernote used in its last request.
    pub(crate) used: Option<String>,
    /// When its last sync or its last login ended, whichever is newer.
    pub(crate) seen_ms: Option<u64>,
    /// See [`Addresses::no_supernote`].
    pub(crate) no_supernote: bool,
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
    /// The clock of this Mac. The server that notes the syncs has the same one.
    fn now_ms(&self) -> u64 {
        crate::supervisor::system_clock()()
    }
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

    /// The last look found that the Supernote looks at another place.
    pub(crate) fn has_moved(&self) -> bool {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.as_ref().is_some_and(|a| a.moved().is_some())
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
    // Many events change nothing here: the look compares, and asks only a new network.
    let _watch = look.watch(shared.wake.waker());
    let mut known: Option<Answers> = None;
    let mut seen: Vec<IpAddr> = Vec::new();
    let mut change: Option<Change> = None;
    loop {
        shared.wake.clear();
        if ended() {
            return;
        }
        let fresh = shared.fresh.swap(false, Ordering::SeqCst);
        let Inputs {
            listen,
            used,
            seen_ms,
            no_supernote,
        } = inputs();
        let Some(listen) = listen else {
            known = None;
            publish(Addresses::default());
            shared.wake.wait(None);
            continue;
        };
        let only_here = !listen.is_empty() && listen.iter().all(|at| at.ip().is_loopback());
        let mut publish = |mut addresses: Addresses| {
            Change::look_at(&mut change, &mut addresses, seen_ms, look.now_ms());
            publish(Addresses {
                only_here,
                no_supernote,
                ..addresses
            });
        };
        let network = look.network();
        let reached = notedown_address::reached(&listen, &network);
        let mine = notedown_address::local_ips(&reached);
        remember(&mut seen, &network);
        let host = used.as_deref().map(|used| split_host(used).0);
        let names = |known: &Option<Answers>| known.as_ref().map(|k| k.names.clone());
        let is_new = known.as_ref().is_none_or(|k| k.network != network);
        // With different ports nobody could say which one belongs to a name.
        let port = notedown_address::name_port(&reached);
        known = known.filter(|k| k.is_of(&network, &mine) && k.port == port);
        if fresh || is_new || known.is_none() {
            // The IP addresses do not wait for a DNS server. The old answers stay while the same
            // servers are asked again about the same addresses.
            let old = names(&known).unwrap_or_default();
            let said = known.as_ref().and_then(|k| k.about(host.as_deref()));
            let used = used.as_deref();
            let mut first = judge(&network, reached.clone(), old, used, said, &seen);
            first.looking = !mine.is_empty();
            publish(first);
            known = Some(Answers {
                names: if port.is_some() {
                    look.names(&network, &mine)
                } else {
                    Vec::new()
                },
                network: network.clone(),
                mine: mine.clone(),
                port,
                used: None,
            });
            if ended() {
                return;
            }
        }
        let names = names(&known).unwrap_or_default();
        if let Some(known) = &mut known {
            // Nobody has to be asked about a name that is a known one of this Mac.
            let host = host
                .clone()
                .filter(|h| name_ok(h) && !names.contains(h) && !mine.is_empty());
            if host.as_ref() != known.used.as_ref().map(|(host, _)| host) {
                let v6 = mine.iter().all(IpAddr::is_ipv6);
                known.used = host.map(|h| {
                    let said = look.resolve(&network, &h, v6);
                    (h, said)
                });
            }
        }
        let said = known.as_ref().and_then(|k| k.about(host.as_deref()));
        let addresses = judge(&network, reached, names, used.as_deref(), said, &seen);
        publish(addresses);
        shared.wake.wait(None);
    }
}

/// Since when the Supernote looks at another place than the one of this Mac.
struct Change {
    used: (String, Option<u16>),
    /// Where the server is at home. A VPN that comes or goes changes nothing for the Supernote.
    home: Vec<SocketAddr>,
    since_ms: u64,
}

impl Change {
    /// A sync or a login that ended since the change (`seen_ms`) proves that the address of the Supernote
    /// works: another machine passes it on, or the router knew the name too late.
    fn look_at(known: &mut Option<Self>, all: &mut Addresses, seen_ms: Option<u64>, now_ms: u64) {
        let has_moved = all.moved().is_some();
        let home = all.ips.iter().filter(|ip| ip.is_at_home());
        let home: Vec<_> = home.map(|ip| SocketAddr::new(ip.ip, ip.port)).collect();
        let Some(used) = &mut all.used else {
            *known = None;
            return;
        };
        if !has_moved {
            // It was right again. Without a network nobody knows, and it can go on as before.
            if used.found == Found::Here {
                *known = None;
            }
            return;
        }
        let at = (used.host.clone(), used.port);
        let same = known.take().filter(|k| k.used == at && k.home == home);
        // The clock can have been put back.
        let since_ms = same.map_or(now_ms, |k| k.since_ms.min(now_ms));
        *known = Some(Self {
            used: at,
            home,
            since_ms,
        });
        if seen_ms.is_some_and(|seen| seen > since_ms && seen <= now_ms) {
            used.found = Found::Works;
            all.state = state_of(all);
        }
    }
}

/// The most addresses that [`remember`] keeps.
const MAX_SEEN: usize = 64;

/// Adds the addresses that this Mac has in networks with a router now. An address that was one
/// of them and is gone is surely an old one of this Mac at home, and not the one of a VPN.
fn remember(seen: &mut Vec<IpAddr>, network: &Network) {
    for i in &network.ips {
        let at_home = i.kind.is_local() && network.has_default_route(&i.interface);
        if at_home && !seen.contains(&i.ip) {
            if seen.len() >= MAX_SEEN {
                seen.remove(0);
            }
            seen.push(i.ip);
        }
    }
}

/// What a network said, for as long as it is the same one.
struct Answers {
    network: Network,
    mine: Vec<IpAddr>,
    /// The port of the names, `None` when there can be no name.
    port: Option<u16>,
    names: Vec<String>,
    /// The name that the Supernote used, and what the network says about it.
    used: Option<(String, Known<IpAddr>)>,
}

impl Answers {
    /// Whether they came from the DNS servers of `network` and are about `mine`.
    fn is_of(&self, network: &Network, mine: &[IpAddr]) -> bool {
        self.mine == mine
            && self.network.servers == network.servers
            && self.network.domains == network.domains
    }

    /// What the network said about `host`.
    fn about(&self, host: Option<&str>) -> Option<&Known<IpAddr>> {
        let (name, said) = self.used.as_ref()?;
        (Some(name.as_str()) == host).then_some(said)
    }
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
/// that the Supernote used, and `seen` are the addresses that this Mac had at home before.
fn judge(
    network: &Network,
    reached: Vec<Reached>,
    names: Vec<String>,
    used: Option<&str>,
    resolved: Option<&Known<IpAddr>>,
    seen: &[IpAddr],
) -> Addresses {
    let mut addresses = Addresses {
        names,
        ips: reached
            .into_iter()
            .map(|r| Address::new(r, network))
            .collect(),
        host_name: network.host_name.clone(),
        ..Addresses::default()
    };
    // Only where the Supernote can be too, an address can be the wrong one.
    let at_home = addresses.at_home().is_some();
    let is_mine = |ip: &IpAddr| network.ips.iter().any(|i| i.ip == *ip);
    let near = |ip: IpAddr| {
        let mut local = network.ips.iter().filter(|i| i.kind.is_local());
        local.any(|i| i.is_near(ip))
    };
    // A private address alone tells nothing: a VPN that is off had one too. So it must be of the
    // network in which this Mac is, or one that it had at home.
    let was_mine = |ip: IpAddr| near(ip) || seen.contains(&ip);
    let of_ip = |ip: IpAddr| match is_mine(&ip) {
        true => Found::Here,
        false if at_home && notedown_address::is_private(ip) && was_mine(ip) => Found::Gone,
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
        Used {
            // A name that is gone was one of this network.
            same_network: old_ip.map_or(found == Found::Gone, near),
            host,
            port,
            found,
        }
    });
    addresses.state = state_of(&addresses);
    addresses
}

fn state_of(addresses: &Addresses) -> AddressState {
    let by_name = |used: &Used| used.host.parse::<IpAddr>().is_err();
    let is_right = |used: &Used| matches!(used.found, Found::Here | Found::Works);
    match &addresses.used {
        _ if addresses.moved().is_some() => AddressState::Lost,
        Some(used) if is_right(used) && by_name(used) => AddressState::Stable,
        None if !addresses.names.is_empty() => AddressState::Stable,
        _ => AddressState::MayChange,
    }
}

#[cfg(test)]
pub(crate) mod tests;
