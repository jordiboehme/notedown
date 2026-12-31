use super::*;

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

/// An address of `interface`; the kind comes from the name, else it is Wi-Fi.
fn host(interface: &str, address: &str, prefix: u8, route: Option<u32>) -> HostIp {
    HostIp {
        ip: ip(address),
        prefix,
        interface: interface.to_owned(),
        index: Some(4),
        kind: kind_of(interface, ip(address), false, Some(Kind::WiFi)),
        mac: Some(Mac([0, 0, 0x5e, 0, 0x53, 1])),
        route,
        router: None,
    }
}

fn network(ips: Vec<HostIp>) -> Network {
    Network::of(Found {
        ips,
        ..Found::default()
    })
}

fn shown(network: &Network) -> Vec<String> {
    network.ips.iter().map(|i| i.ip.to_string()).collect()
}

fn listen(addresses: &[&str]) -> Vec<SocketAddr> {
    addresses.iter().map(|a| a.parse().unwrap()).collect()
}

fn urls(addresses: &[&str], network: &Network) -> Vec<String> {
    reached(&listen(addresses), network)
        .iter()
        .map(Reached::url)
        .collect()
}

#[test]
fn the_name_of_an_interface_tells_a_vpn_and_a_container_network() {
    for (name, kind) in [
        ("utun4", Some(Kind::Vpn)),
        ("tun0", Some(Kind::Vpn)),
        ("tap1", Some(Kind::Vpn)),
        ("ppp0", Some(Kind::Vpn)),
        ("ipsec0", Some(Kind::Vpn)),
        ("wg0", Some(Kind::Vpn)),
        ("tailscale0", Some(Kind::Vpn)),
        ("ztabcdef12", Some(Kind::Vpn)),
        ("feth1234", Some(Kind::Vpn)),
        ("docker0", Some(Kind::Container)),
        ("br-0a1b2c3d4e5f", Some(Kind::Container)),
        ("veth12ab", Some(Kind::Container)),
        ("virbr0", Some(Kind::Container)),
        ("vmnet8", Some(Kind::Container)),
        ("vmenet0", Some(Kind::Container)),
        ("vboxnet0", Some(Kind::Container)),
        ("vnic1", Some(Kind::Container)),
        ("cni0", Some(Kind::Container)),
        ("podman0", Some(Kind::Container)),
        // The networks macOS makes for virtual machines count from 100 on.
        ("bridge100", Some(Kind::Container)),
        ("bridge0", None),
        // The home network of an OpenWrt router has this name.
        ("br-lan", None),
        ("br-0a1b2c3d4e5", None),
        ("br-0a1b2c3d4e5g", None),
        ("br0", None),
        ("en0", None),
        ("eth0", None),
        ("wlan0", None),
        ("enp3s0", None),
        ("tunnel-lan", None),
    ] {
        assert_eq!(Kind::of_name(name), kind, "{name}");
    }
}

#[test]
fn the_kind_comes_from_the_name_the_address_and_the_system() {
    let lan = ip("192.168.1.20");
    assert_eq!(kind_of("en0", lan, false, Some(Kind::WiFi)), Kind::WiFi);
    assert_eq!(kind_of("en7", lan, false, Some(Kind::Cable)), Kind::Cable);
    assert_eq!(kind_of("bridge0", lan, false, None), Kind::Other);
    assert_eq!(kind_of("utun3", lan, true, Some(Kind::Cable)), Kind::Vpn);
    // A connection between two points is no home network, whatever its name.
    assert_eq!(kind_of("xyz0", lan, true, None), Kind::Vpn);
    // The addresses of Tailscale and of providers.
    let shared = ip("100.101.102.103");
    assert_eq!(kind_of("en0", shared, false, Some(Kind::WiFi)), Kind::Vpn);
    assert_eq!(kind_of("en0", ip("100.128.0.1"), false, None), Kind::Other);
    assert!(Kind::WiFi.is_local() && Kind::Cable.is_local() && Kind::Other.is_local());
    assert!(!Kind::Vpn.is_local() && !Kind::Container.is_local());
}

#[test]
fn a_private_mac_address_has_the_locally_administered_bit() {
    // From the range for documentation, 00:00:5e:00:53:xx, and the same with the bit.
    assert!(Mac([0x02, 0, 0x5e, 0, 0x53, 1]).is_private());
    assert!(Mac([0xf6, 0, 0x5e, 0, 0x53, 1]).is_private());
    assert!(!Mac([0, 0, 0x5e, 0, 0x53, 1]).is_private());
    let shown = Mac([0, 0, 0x5e, 0, 0x53, 0x0a]).to_string();
    assert_eq!(shown, "00:00:5e:00:53:0a");
}

#[test]
fn the_address_with_the_default_route_comes_first_and_vpn_and_containers_last() {
    let network = network(vec![
        host("bridge100", "192.168.64.1", 24, None),
        host("utun4", "10.8.0.2", 24, Some(0)),
        host("lo0", "127.0.0.1", 8, None),
        host("en5", "10.0.0.5", 24, None),
        host("en1", "192.168.1.21", 24, Some(3)),
        host("en0", "192.168.1.20", 24, Some(1)),
        host("en0", "169.254.7.7", 16, None),
    ]);
    // Also with a VPN that took the default route.
    assert_eq!(
        shown(&network),
        [
            "192.168.1.20",
            "192.168.1.21",
            "10.0.0.5",
            "10.8.0.2",
            "192.168.64.1"
        ]
    );
}

#[test]
fn ipv4_comes_before_ipv6_and_a_unique_local_address_before_a_public_one() {
    let network = network(vec![
        host("en0", "2001:db8::20", 64, Some(0)),
        host("en0", "fd00::20", 64, Some(0)),
        host("en0", "fe80::1", 64, None),
        host("lo0", "::1", 128, None),
        host("en0", "192.168.1.20", 24, Some(0)),
        host("en0", "192.168.1.20", 24, Some(0)),
    ]);
    assert_eq!(
        shown(&network),
        ["192.168.1.20", "fd00::20", "2001:db8::20"]
    );
}

#[test]
fn an_address_on_two_interfaces_is_there_once() {
    let network = network(vec![
        host("en0", "192.168.1.20", 24, Some(0)),
        host("en0", "192.168.1.21", 24, Some(0)),
        host("en5", "192.168.1.20", 24, Some(1)),
    ]);
    assert_eq!(shown(&network), ["192.168.1.20", "192.168.1.21"]);
    assert_eq!(network.ips[0].interface, "en0");
}

/// With two ports nobody can say which one belongs to a name.
#[test]
fn a_name_has_a_port_when_all_local_addresses_have_the_same() {
    let lan = network(vec![
        host("en0", "192.168.1.20", 24, Some(0)),
        host("en5", "192.168.2.5", 24, Some(1)),
        host("utun4", "10.8.0.2", 24, None),
    ]);
    let port = |addresses: &[&str]| name_port(&reached(&listen(addresses), &lan));
    assert_eq!(port(&["0.0.0.0:19072"]), Some(19072));
    assert_eq!(port(&["192.168.1.20:80", "192.168.2.5:80"]), Some(80));
    assert_eq!(port(&["192.168.1.20:80", "192.168.2.5:19072"]), None);
    // The Supernote does not come through the VPN.
    assert_eq!(port(&["192.168.1.20:80", "10.8.0.2:19072"]), Some(80));
    assert_eq!(port(&["10.8.0.2:19072"]), None);
    assert_eq!(port(&["127.0.0.1:19072"]), None);
}

#[test]
fn a_server_is_reached_at_every_address_or_at_the_one_it_listens_on() {
    let lan = network(vec![
        host("en5", "10.0.0.5", 24, None),
        host("en0", "192.168.1.20", 24, Some(0)),
        host("en0", "fd00::20", 64, Some(0)),
    ]);
    let both = ["http://192.168.1.20:19072", "http://10.0.0.5:19072"];
    assert_eq!(urls(&["0.0.0.0:19072"], &lan), both);
    // A socket for every IPv6 address takes IPv4 too.
    assert_eq!(urls(&["[::]:19072"], &lan), both);
    assert_eq!(urls(&["0.0.0.0:19072", "[::]:19072"], &lan), both);
    assert!(urls(&["127.0.0.1:19072", "[::1]:19072"], &lan).is_empty());
    assert_eq!(urls(&["10.0.0.5:80"], &lan), ["http://10.0.0.5:80"]);
    // An address that no interface has is still the one of the server.
    assert_eq!(urls(&["192.168.1.7:80"], &lan), ["http://192.168.1.7:80"]);
    // The best first, not the first in the file.
    assert_eq!(
        urls(&["10.0.0.5:80", "192.168.1.20:80"], &lan),
        ["http://192.168.1.20:80", "http://10.0.0.5:80"]
    );
}

#[test]
fn ipv6_addresses_count_when_there_is_no_ipv4_address_at_home() {
    let six = network(vec![
        host("en0", "2001:db8::20", 64, Some(0)),
        host("en0", "fd00::20", 64, Some(0)),
        host("utun4", "10.8.0.2", 24, Some(0)),
    ]);
    assert_eq!(
        urls(&["[::]:19072"], &six),
        [
            "http://[fd00::20]:19072",
            "http://[2001:db8::20]:19072",
            "http://10.8.0.2:19072"
        ]
    );
    // This server takes no IPv6.
    assert_eq!(urls(&["0.0.0.0:19072"], &six), ["http://10.8.0.2:19072"]);
}

#[test]
fn without_a_network_there_is_no_address() {
    let none = network(vec![host("lo0", "127.0.0.1", 8, None)]);
    assert_eq!(none, Network::default());
    assert!(urls(&["0.0.0.0:19072"], &none).is_empty());
    assert!(none.resolvers().is_empty() && none.guesses().is_empty());
}

#[test]
fn a_name_must_have_the_addresses_in_local_networks() {
    let mixed = network(vec![
        host("utun4", "10.8.0.2", 24, Some(0)),
        host("en0", "192.168.1.20", 24, Some(1)),
        host("docker0", "172.17.0.1", 16, None),
    ]);
    let all = reached(&listen(&["0.0.0.0:19072", "0.0.0.0:80"]), &mixed);
    assert_eq!(all.len(), 6);
    assert_eq!(local_ips(&all), [ip("192.168.1.20")]);
}

#[test]
fn only_a_private_address_is_surely_at_home() {
    for private in [
        "10.1.2.3",
        "172.16.0.1",
        "172.31.255.1",
        "192.168.178.1",
        "169.254.1.1",
        "fe80::1",
        "fd12:3456::1",
        "fc00::1",
    ] {
        assert!(is_private(ip(private)), "{private}");
    }
    for public in [
        "8.8.8.8",
        "1.1.1.1",
        "172.32.0.1",
        "172.15.0.1",
        "192.169.0.1",
        "100.100.100.100",
        "127.0.0.1",
        "0.0.0.0",
        "224.0.0.251",
        "255.255.255.255",
        "2001:4860:4860::8888",
        "::1",
        "::",
        "ff02::fb",
        // An IPv4 address inside an IPv6 one is not looked at.
        "::ffff:192.168.1.1",
    ] {
        assert!(!is_private(ip(public)), "{public}");
    }
}

#[test]
fn only_a_dns_server_in_the_home_network_is_asked() {
    let ips = [
        host("en0", "192.168.1.20", 24, Some(1)),
        host("en0", "fd00::20", 64, Some(1)),
        host("utun4", "10.8.0.2", 24, Some(0)),
        host("docker0", "172.17.0.1", 16, None),
    ];
    let server = |text: &str| home_server(text, None, &ips).map(|s| s.to_string());
    assert_eq!(server("192.168.1.1").unwrap(), "192.168.1.1:53");
    assert_eq!(server("fd00::1").unwrap(), "[fd00::1]:53");
    for elsewhere in [
        // Public, also when the router gave it out.
        "8.8.8.8",
        "2001:4860:4860::8888",
        // Private, but behind a router or a VPN.
        "192.168.2.1",
        "10.8.0.1",
        "10.0.0.1",
        "172.17.0.2",
        "fd00:1::1",
        // This machine itself.
        "127.0.0.53",
        "::1",
        "",
        "router",
        "192.168.1.1:5353",
    ] {
        assert_eq!(server(elsewhere), None, "{elsewhere}");
    }
    // A machine with a public address: its neighbours are strangers.
    let ips = [host("eth0", "203.0.113.7", 24, Some(0))];
    assert_eq!(home_server("203.0.113.1", None, &ips), None);
}

#[test]
fn a_link_local_dns_server_is_asked_through_its_own_interface() {
    let ips = [
        host("en0", "192.168.1.20", 24, Some(0)),
        host("utun4", "10.8.0.2", 24, None),
    ];
    let server = |text: &str, interface: Option<&str>| {
        home_server(text, interface, &ips).map(|s| s.to_string())
    };
    assert_eq!(server("fe80::1%en0", None).unwrap(), "[fe80::1%4]:53");
    assert_eq!(server("fe80::1", Some("en0")).unwrap(), "[fe80::1%4]:53");
    assert_eq!(server("fe80::1", None), None);
    assert_eq!(server("fe80::1%utun4", None), None);
    assert_eq!(server("fe80::1%en9", Some("en0")), None);
}

#[test]
fn a_network_without_a_known_size_is_not_near() {
    // A netmask that the system did not tell would take in every address.
    let ips = [
        host("en0", "192.168.1.20", 0, Some(0)),
        host("en0", "fd00::20", 0, Some(0)),
    ];
    assert_eq!(home_server("10.0.0.1", None, &ips), None);
    assert_eq!(home_server("fd00::1", None, &ips), None);
    let near = host("en0", "192.168.1.20", 25, None);
    assert!(near.is_near(ip("192.168.1.127")));
    assert!(!near.is_near(ip("192.168.1.128")));
    assert!(!near.is_near(ip("fd00::1")));
    let one = host("en0", "192.168.1.20", 32, None);
    assert!(one.is_near(ip("192.168.1.20")) && !one.is_near(ip("192.168.1.21")));
}

#[test]
fn the_network_keeps_the_servers_and_domains_of_home_only() {
    let found = Found {
        ips: vec![
            host("en0", "192.168.1.20", 24, Some(1)),
            host("utun4", "10.8.0.2", 24, Some(0)),
        ],
        dns: vec![
            (Some("utun4".into()), "10.8.0.1".into()),
            (Some("en0".into()), "9.9.9.9".into()),
            (Some("en0".into()), "192.168.1.1".into()),
            (Some("en0".into()), "192.168.1.1".into()),
            (None, "192.168.1.2".into()),
            (None, "192.168.1.3".into()),
        ],
        domains: vec![
            (Some("utun4".into()), "corp.example".into()),
            (Some("en0".into()), "Home.Example.".into()),
            (Some("en0".into()), "home.example".into()),
            (Some("en0".into()), "local".into()),
            (Some("en0".into()), "not a domain".into()),
        ],
        host_name: Some("Marias-Mac".into()),
    };
    let network = Network::of(found);
    let servers: Vec<String> = network.servers.iter().map(ToString::to_string).collect();
    assert_eq!(servers, ["192.168.1.1:53", "192.168.1.2:53"]);
    assert_eq!(network.domains, ["home.example"]);
    assert_eq!(network.guesses(), ["marias-mac.home.example"]);
}

#[test]
fn a_host_name_with_a_domain_gives_its_first_part_to_the_guess() {
    let mut network = Network {
        domains: vec!["home.arpa".into(), "lan.example".into()],
        host_name: Some("mac.local".into()),
        ..Network::default()
    };
    assert_eq!(network.guesses(), ["mac.home.arpa", "mac.lan.example"]);
    for nothing in ["", "Marias Mac", "mäc", ".local"] {
        network.host_name = Some(nothing.into());
        assert!(network.guesses().is_empty(), "{nothing}");
    }
}

/// This machine as it is: nothing is printed, and nothing is sent.
#[test]
fn the_networks_of_this_machine_can_be_read() {
    let network = Network::now();
    for host in &network.ips {
        assert!(!host.ip.is_loopback() && !host.ip.is_unspecified());
        assert!(!host.interface.is_empty());
    }
    assert!(network.servers.len() <= MAX_SERVERS);
    for server in &network.servers {
        assert!(is_private(server.ip()));
    }
}

#[test]
fn a_name_belongs_to_a_domain_as_a_whole() {
    let network = Network {
        domains: vec!["home.example".into()],
        ..Network::default()
    };
    assert!(network.has_domain_of("mac.home.example"));
    for other in ["home.example", "mac.myhome.example", "mac.example", ""] {
        assert!(!network.has_domain_of(other), "{other}");
    }
}

#[test]
fn a_default_route_belongs_to_one_interface() {
    let network = network(vec![
        host("en0", "192.168.1.20", 24, None),
        host("en0", "fd00::20", 64, Some(0)),
        host("vboxnet0", "192.168.56.1", 24, None),
    ]);
    assert!(network.has_default_route("en0"));
    assert!(!network.has_default_route("vboxnet0"));
    assert!(!network.has_default_route("en7"));
}
