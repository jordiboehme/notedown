//! The address under which a Supernote reaches the notedown server on this machine: the IP
//! addresses, the best first, and a name that the DNS server of the home network knows.
//!
//! `notedown serve` prints them, and the app shows them. Nothing here starts a thread or waits
//! for longer than the caller allows.

mod dns;
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod names;

use std::collections::HashSet;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV6};

pub use dns::{Known, Resolver};
#[cfg(target_os = "macos")]
pub use macos::{Watch, watch};
pub use names::{find_names, name_ok};

/// What an address belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    WiFi,
    Cable,
    /// A network that is neither, such as a Thunderbolt bridge.
    Other,
    /// A Supernote at home does not reach it.
    Vpn,
    /// The network of containers or virtual machines on this machine.
    Container,
}

impl Kind {
    /// The kind in plain words.
    pub fn word(self) -> &'static str {
        match self {
            Kind::WiFi => "Wi-Fi",
            Kind::Cable => "cable",
            Kind::Other => "other network",
            Kind::Vpn => "VPN",
            Kind::Container => "container or virtual machine",
        }
    }

    /// A network in which the Supernote can be too.
    pub fn is_local(self) -> bool {
        !matches!(self, Kind::Vpn | Kind::Container)
    }

    /// The kind that the name of an interface tells for sure.
    fn of_name(name: &str) -> Option<Kind> {
        let numbered = |prefix: &str| {
            name.strip_prefix(prefix)
                .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        };
        let starts = |prefixes: &[&str]| prefixes.iter().any(|p| name.starts_with(p));
        // `feth` and `zt` are ZeroTier, on a Mac and on Linux.
        let vpns = ["utun", "tun", "tap", "ppp", "ipsec", "wg", "feth"];
        if vpns.iter().any(|p| numbered(p).is_some()) || starts(&["wg-", "tailscale", "zt"]) {
            return Some(Kind::Vpn);
        }
        // macOS counts the networks of virtual machines from bridge100 on.
        let of_macos = numbered("bridge").is_some_and(|n| n.len() >= 3);
        // Docker names its networks by an id; `br-lan` is the home network of an OpenWrt router.
        let of_docker = name
            .strip_prefix("br-")
            .is_some_and(|id| id.len() == 12 && id.bytes().all(|b| b.is_ascii_hexdigit()));
        // VMware, VirtualBox and Parallels are `vmnet`, `vboxnet` and `vnic`.
        let of_others = starts(&[
            "docker", "veth", "virbr", "vmnet", "vmenet", "vboxnet", "vnic", "cni", "podman",
            "lxcbr", "lxdbr", "flannel", "cali",
        ]);
        (of_macos || of_docker || of_others).then_some(Kind::Container)
    }
}

/// The MAC address of an interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Mac(pub [u8; 6]);

impl Mac {
    /// Whether it is a made-up one ("locally administered"), as macOS uses it for a private
    /// Wi-Fi address, and not the one of the hardware.
    pub fn is_private(self) -> bool {
        self.0[0] & 0x02 != 0
    }
}

impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g] = self.0;
        write!(f, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{g:02x}")
    }
}

/// One address of this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostIp {
    pub ip: IpAddr,
    /// The bits of `ip` that name its network.
    pub prefix: u8,
    pub interface: String,
    pub index: Option<u32>,
    pub kind: Kind,
    pub mac: Option<Mac>,
    /// The place of the default route of the interface among all of them, the one in use first
    /// (0). `None`: it has none.
    pub route: Option<u32>,
    /// The IPv4 address of the router of the interface, where the system tells it (macOS).
    pub router: Option<Ipv4Addr>,
}

impl HostIp {
    /// Whether `ip` is in the network of this address, so that no router is between them.
    pub fn is_near(&self, ip: IpAddr) -> bool {
        // Without a known size the whole internet would be near.
        let same = |a: u128, b: u128, bits: u8| {
            self.prefix > 0 && self.prefix <= bits && (a ^ b) >> (bits - self.prefix) == 0
        };
        match (self.ip, ip) {
            (IpAddr::V4(a), IpAddr::V4(b)) => same(a.to_bits().into(), b.to_bits().into(), 32),
            (IpAddr::V6(a), IpAddr::V6(b)) => same(a.to_bits(), b.to_bits(), 128),
            _ => false,
        }
    }
}

/// What the system says, as it is.
#[derive(Debug, Clone, Default)]
struct Found {
    ips: Vec<HostIp>,
    /// The DNS servers, each with its interface where the system tells it.
    dns: Vec<(Option<String>, String)>,
    /// The search domains, likewise.
    domains: Vec<(Option<String>, String)>,
    host_name: Option<String>,
}

/// The networks of this machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Network {
    /// Every address a Supernote may reach, the best first.
    pub ips: Vec<HostIp>,
    /// The DNS servers in the network of this machine that it uses itself, at most
    /// [`MAX_SERVERS`]. Only these are ever asked.
    pub servers: Vec<SocketAddr>,
    /// The domains of the local networks.
    pub domains: Vec<String>,
    /// The name this machine gives itself, without a domain.
    pub host_name: Option<String>,
}

/// The most DNS servers that are asked.
pub const MAX_SERVERS: usize = 2;

const DNS_PORT: u16 = 53;

impl Network {
    /// The networks as they are now. It asks the system only, never the network.
    pub fn now() -> Network {
        #[cfg(target_os = "macos")]
        let found = macos::found();
        #[cfg(target_os = "linux")]
        let found = linux::found();
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let found = Found {
            ips: interfaces(|_| (None, Routes::default())),
            ..Found::default()
        };
        Network::of(found)
    }

    fn of(found: Found) -> Network {
        let mut ips = found.ips;
        ips.retain(|i| !(i.ip.is_loopback() || i.ip.is_unspecified() || is_link_local(i.ip)));
        ips.sort_by_cached_key(|i| {
            (
                !i.kind.is_local(),
                i.ip.is_ipv6(),
                i.route.unwrap_or(u32::MAX),
                !is_private(i.ip),
                i.interface.clone(),
                i.ip,
            )
        });
        // The same one can be on two interfaces, such as Wi-Fi and a cable.
        let mut there = HashSet::new();
        ips.retain(|i| there.insert(i.ip));

        let mut servers = Vec::new();
        for (interface, server) in &found.dns {
            if let Some(server) = home_server(server, interface.as_deref(), &ips)
                && !servers.contains(&server)
                && servers.len() < MAX_SERVERS
            {
                servers.push(server);
            }
        }
        let at_home = |name: &str| ips.iter().any(|i| i.kind.is_local() && i.interface == name);
        let mut domains = Vec::new();
        for (interface, domain) in &found.domains {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            if interface.as_deref().is_none_or(at_home)
                && names::domain_ok(&domain)
                && !domains.contains(&domain)
            {
                domains.push(domain);
            }
        }
        Network {
            servers,
            domains,
            host_name: found.host_name.filter(|_| !ips.is_empty()),
            ips,
        }
    }

    /// Whether `interface` leads to a router. A network without one can be on this machine alone
    /// (virtual machines), or a cable to another computer.
    pub fn has_default_route(&self, interface: &str) -> bool {
        let mut ips = self.ips.iter();
        ips.any(|i| i.interface == interface && i.route.is_some())
    }

    /// Whether `name` belongs to a domain of this network.
    pub fn has_domain_of(&self, name: &str) -> bool {
        self.domains.iter().any(|domain| {
            name.strip_suffix(domain.as_str())
                .is_some_and(|host| host.ends_with('.'))
        })
    }

    /// The names that this machine may have in its networks, to be checked.
    pub fn guesses(&self) -> Vec<String> {
        let own = self.host_name.as_deref().unwrap_or_default();
        let own = own
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        self.domains
            .iter()
            .map(|domain| format!("{own}.{domain}"))
            .filter(|name| name_ok(name))
            .collect()
    }
}

/// The addresses of the interfaces. `more` adds what only the system knows of an interface: its
/// kind and the place of its default route, for IPv4 and for IPv6.
fn interfaces(more: impl Fn(&str) -> (Option<Kind>, Routes)) -> Vec<HostIp> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|i| {
            let (kind, routes) = more(&i.name);
            let (ip, prefix) = match &i.addr {
                if_addrs::IfAddr::V4(a) => (IpAddr::V4(a.ip), a.prefixlen),
                if_addrs::IfAddr::V6(a) => (IpAddr::V6(a.ip), a.prefixlen),
            };
            HostIp {
                kind: kind_of(&i.name, ip, i.is_p2p(), kind),
                ip,
                prefix,
                index: i.index,
                mac: i
                    .mac_addr()
                    .filter(|m| !m.is_zero())
                    .map(|m| Mac(m.octets())),
                route: if ip.is_ipv4() { routes.v4 } else { routes.v6 },
                router: routes.router,
                interface: i.name,
            }
        })
        .collect()
}

/// The places of the default routes of an interface, and its router.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Routes {
    v4: Option<u32>,
    v6: Option<u32>,
    router: Option<Ipv4Addr>,
}

/// The kind of an address. What its name or the address itself tells comes before `told`, the
/// word of the system.
fn kind_of(name: &str, ip: IpAddr, point_to_point: bool, told: Option<Kind>) -> Kind {
    // 100.64.0.0/10: a provider uses it, or Tailscale.
    let shared =
        matches!(ip, IpAddr::V4(ip) if ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64);
    match Kind::of_name(name) {
        Some(kind) => kind,
        None if shared || point_to_point => Kind::Vpn,
        None => told.unwrap_or(Kind::Other),
    }
}

/// Whether `ip` can only be inside a local network. An address that is not surely one is none:
/// also not 100.64.0.0/10, which belongs to a provider or to a VPN such as Tailscale.
pub fn is_private(ip: IpAddr) -> bool {
    is_link_local(ip)
        || match ip {
            IpAddr::V4(ip) => ip.is_private(),
            IpAddr::V6(ip) => ip.is_unique_local(),
        }
}

fn is_link_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unicast_link_local(),
    }
}

/// An address at which the server answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
    pub ip: IpAddr,
    pub port: u16,
    /// The interface; `None` when the server listens on an address that no interface has.
    pub host: Option<HostIp>,
}

impl Reached {
    /// The address as one types it into the Supernote.
    pub fn url(&self) -> String {
        format!("http://{}", SocketAddr::new(self.ip, self.port))
    }

    fn is_local(&self) -> bool {
        self.host.as_ref().is_none_or(|h| h.kind.is_local())
    }
}

/// Where a Supernote reaches a server that listens on `listen`, the best address first. An
/// address of this machine alone (loopback) is none. IPv6 addresses count only without an IPv4
/// address in a local network, as nobody wants to type them.
pub fn reached(listen: &[SocketAddr], network: &Network) -> Vec<Reached> {
    let mut found: Vec<Reached> = Vec::new();
    let mut add = |ip: IpAddr, port: u16, host: Option<&HostIp>| {
        let host = host.cloned();
        let one = Reached { ip, port, host };
        if !found.contains(&one) {
            found.push(one);
        }
    };
    for at in listen {
        if at.ip().is_loopback() {
            continue;
        }
        if !at.ip().is_unspecified() {
            let host = network.ips.iter().find(|i| i.ip == at.ip());
            add(at.ip(), at.port(), host);
            continue;
        }
        // A socket for every IPv6 address takes IPv4 too, on macOS and on Linux.
        for host in network
            .ips
            .iter()
            .filter(|i| at.is_ipv6() || i.ip.is_ipv4())
        {
            add(host.ip, at.port(), Some(host));
        }
    }
    if found.iter().any(|r| r.ip.is_ipv4() && r.is_local()) {
        found.retain(|r| r.ip.is_ipv4());
    }
    let place = |r: &Reached| network.ips.iter().position(|i| i.ip == r.ip);
    // One that no interface has comes last.
    found.sort_by_key(|r| place(r).unwrap_or(usize::MAX));
    found
}

/// A name of this machine that the DNS server of the network knows, with the port of the server.
pub fn name_url(name: &str, port: u16) -> String {
    format!("http://{name}:{port}")
}

/// The port for a name of this machine: the one of all addresses in local networks. `None` when
/// they have different ones: a name can lead to any of them, so there is no right port for it.
pub fn name_port(reached: &[Reached]) -> Option<u16> {
    let mut ports = reached.iter().filter(|r| r.is_local()).map(|r| r.port);
    let port = ports.next()?;
    ports.all(|p| p == port).then_some(port)
}

/// The addresses that a name of this machine must have: those in local networks at which the
/// server answers.
pub fn local_ips(reached: &[Reached]) -> Vec<IpAddr> {
    let mut ips = Vec::new();
    for r in reached.iter().filter(|r| r.is_local()) {
        if !ips.contains(&r.ip) {
            ips.push(r.ip);
        }
    }
    ips
}

impl Network {
    /// How the DNS servers of the home network are asked.
    pub fn resolvers(&self) -> Vec<Resolver> {
        let from: Vec<IpAddr> = self
            .ips
            .iter()
            .filter(|i| i.kind.is_local())
            .map(|i| i.ip)
            .collect();
        self.servers
            .iter()
            .map(|&server| Resolver::new(server, from.clone()))
            .collect()
    }
}

/// The DNS server `text` (an address, for IPv6 maybe with `%interface`) as one of the network in
/// which this machine is, or `None`. It is one of those that this machine uses itself: on a Mac
/// the system would ask for the Local Network permission for another one (Apple's TN3179).
///
/// This is the one place that decides what the home network is, and a question goes nowhere
/// else. Which home it is nobody can see: in a cafe it is the network of the cafe.
///
/// The server must have a private address (10/8, 172.16/12, 192.168/16), a link-local one
/// (169.254/16, fe80::/10) or an IPv6 unique local one (fc00::/7), and it must be in the same
/// network as a Wi-Fi, cable or other local address of this machine, so that no router, VPN or
/// provider is between them. A company's DNS server behind a VPN is private too, but not near.
/// When this is not sure, nobody is asked. [`Resolver`] looks once more at the way to the server
/// before it sends anything.
fn home_server(text: &str, interface: Option<&str>, ips: &[HostIp]) -> Option<SocketAddr> {
    let (text, interface) = match text.split_once('%') {
        Some((ip, named)) => (ip, Some(named)),
        None => (text, interface),
    };
    let ip: IpAddr = text.parse().ok().filter(|ip| is_private(*ip))?;
    let mut local = ips.iter().filter(|i| i.kind.is_local());
    if let IpAddr::V6(ip) = ip
        && ip.is_unicast_link_local()
    {
        // Every interface has this network: only its own one leads to the server.
        let index = local
            .find(|i| Some(i.interface.as_str()) == interface)?
            .index?;
        return Some(SocketAddrV6::new(ip, DNS_PORT, 0, index).into());
    }
    local
        .any(|i| i.is_near(ip))
        .then(|| SocketAddr::new(ip, DNS_PORT))
}

#[cfg(test)]
mod tests;
