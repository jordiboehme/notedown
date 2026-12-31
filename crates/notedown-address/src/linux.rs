//! What Linux says about its networks: `/proc/net` and the file of the DNS servers.

use crate::Routes;
use std::collections::HashMap;

/// Flags of a route: it is in use, and it refuses what goes there.
const UP: u32 = 0x1;
const REJECT: u32 = 0x200;

/// The servers and the domains of a `resolv.conf`.
fn resolv_conf(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut servers, mut domains) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let mut words = line
            .split_whitespace()
            .take_while(|w| !w.starts_with(['#', ';']))
            .map(str::to_owned);
        match words.next().as_deref() {
            Some("nameserver") => servers.extend(words.next()),
            Some("search" | "domain") => domains.extend(words),
            _ => {}
        }
    }
    (servers, domains)
}

/// The interfaces with a default route, the one in use first, from `/proc/net/route` and
/// `/proc/net/ipv6_route`.
fn default_routes(v4: &str, v6: &str) -> HashMap<String, Routes> {
    let hex = |text: &str| u32::from_str_radix(text, 16).ok();
    // `None` for every line that is no default route in use, or no route at all.
    let of_v4 = |line: &str| {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (to, flags, mask) = (hex(f.get(1)?)?, hex(f.get(3)?)?, hex(f.get(7)?)?);
        let metric: u32 = f.get(6)?.parse().ok()?;
        (to == 0 && mask == 0 && flags & UP != 0).then(|| (metric, f[0].to_owned()))
    };
    let of_v6 = |line: &str| {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (metric, flags) = (hex(f.get(5)?)?, hex(f.get(8)?)?);
        let name = (*f.get(9)?).to_owned();
        let all = f[0].bytes().all(|b| b == b'0') && f[1] == "00";
        (all && flags & (UP | REJECT) == UP).then_some((metric, name))
    };
    let mut routes: HashMap<String, Routes> = HashMap::new();
    for (place, name) in in_order(v4.lines().filter_map(of_v4)) {
        routes.entry(name).or_default().v4.get_or_insert(place);
    }
    for (place, name) in in_order(v6.lines().filter_map(of_v6)) {
        routes.entry(name).or_default().v6.get_or_insert(place);
    }
    routes
}

/// The interfaces by their metric, each with its place.
fn in_order(routes: impl Iterator<Item = (u32, String)>) -> impl Iterator<Item = (u32, String)> {
    let mut routes: Vec<_> = routes.collect();
    routes.sort();
    (0..).zip(routes.into_iter().map(|(_, name)| name))
}

#[cfg(target_os = "linux")]
pub(crate) fn found() -> crate::Found {
    use crate::Kind;

    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    let routes = default_routes(&read("/proc/net/route"), &read("/proc/net/ipv6_route"));
    let ips = crate::interfaces(|name| {
        let has =
            |what: &str| std::path::Path::new(&format!("/sys/class/net/{name}/{what}")).exists();
        let kind = if has("wireless") {
            Some(Kind::WiFi)
        } else {
            has("device").then_some(Kind::Cable)
        };
        (kind, routes.get(name).copied().unwrap_or_default())
    });
    // With systemd-resolved the usual file names only a server on this machine, and that one
    // knows the name of this machine by itself. The servers of the network are in the other file.
    let (servers, domains) = ["/run/systemd/resolve/resolv.conf", "/etc/resolv.conf"]
        .iter()
        .map(|path| resolv_conf(&read(path)))
        .find(|(servers, _)| !servers.is_empty())
        .unwrap_or_default();
    let unknown = |list: Vec<String>| list.into_iter().map(|text| (None, text)).collect();
    crate::Found {
        ips,
        dns: unknown(servers),
        domains: unknown(domains),
        host_name: Some(read("/proc/sys/kernel/hostname").trim().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resolv_conf_gives_servers_and_domains() {
        let text = "# made by hand\nnameserver 192.168.1.1\n nameserver\tfd00::1 # router\n\
                    ; old\nnameserver\nsearch home.example lan.example\ndomain other.example\n\
                    options edns0\nnameserverx 1.2.3.4\n";
        let (servers, domains) = resolv_conf(text);
        assert_eq!(servers, ["192.168.1.1", "fd00::1"]);
        assert_eq!(domains, ["home.example", "lan.example", "other.example"]);
        assert_eq!(resolv_conf(""), (Vec::new(), Vec::new()));
    }

    #[test]
    fn the_default_route_with_the_lowest_metric_is_the_first() {
        let v4 = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                  wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
                  eth0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
                  tun0\t00000000\t0100080A\t0003\t0\t0\t50\t00000080\t0\t0\t0\n\
                  eth0\t0001A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n\
                  docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0\n\
                  down0\t00000000\t0101A8C0\t0002\t0\t0\t1\t00000000\t0\t0\t0\n\
                  broken\n";
        let zero = "00000000000000000000000000000000";
        let v6 = format!(
            "{zero} 00 {zero} 00 fe800000000000000000000000000001 00000400 00000001 00000000 00000003 eth0\n\
             fd000000000000000000000000000000 40 {zero} 00 {zero} 00000100 00000001 00000000 00000001 wlan0\n\
             {zero} 00 {zero} 00 {zero} 00000001 00000001 00000000 00000201 eth1\n\
             {zero} 00 {zero} 00 {zero} ffffffff 00000001 00000000 00200200 lo\n"
        );
        let routes = default_routes(v4, &v6);
        let of = |name: &str| routes.get(name).copied().unwrap_or_default();
        assert_eq!(
            of("eth0"),
            Routes {
                v4: Some(0),
                v6: Some(0),
                router: None
            }
        );
        assert_eq!(
            of("wlan0"),
            Routes {
                v4: Some(1),
                v6: None,
                router: None
            }
        );
        assert_eq!(of("docker0"), Routes::default());
        // Half of the internet (0.0.0.0/1) is not the default route.
        assert_eq!(of("tun0"), Routes::default());
        // A route that is down, and the one that refuses everything.
        assert_eq!(of("down0"), Routes::default());
        assert_eq!(of("lo"), Routes::default());
        assert!(default_routes("", "").is_empty());
    }
}
