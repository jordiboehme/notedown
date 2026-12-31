//! Made-up addresses of a Mac that runs the server for the Supernote.

use notedown_app_core::device_address::{Address, AddressState, Addresses, Found, Kind, Mac, Used};

pub const OWN: Mac = Mac([0x00, 0x00, 0x5e, 0x00, 0x53, 0x01]);
/// As macOS makes one up for a network: the range for documentation with the bit of a private one.
pub const PRIVATE: Mac = Mac([0x02, 0x00, 0x5e, 0x00, 0x53, 0x01]);

pub fn at(ip: &str, kind: Kind, mac: Option<Mac>) -> Address {
    Address {
        ip: ip.parse().unwrap(),
        port: 19072,
        kind,
        interface: "en0".to_owned(),
        mac,
        default_route: kind.is_local(),
        router: kind.is_local().then_some([192, 168, 1, 1].into()),
    }
}

pub fn known(ips: Vec<Address>) -> Addresses {
    Addresses {
        ips,
        host_name: Some("garden-mac".to_owned()),
        ..Addresses::default()
    }
}

/// In Wi-Fi with its own MAC address.
pub fn wifi() -> Addresses {
    known(vec![at("192.168.1.20", Kind::WiFi, Some(OWN))])
}

pub fn private() -> Addresses {
    known(vec![at("192.168.1.20", Kind::WiFi, Some(PRIVATE))])
}

pub fn cable() -> Addresses {
    known(vec![at("192.168.1.20", Kind::Cable, Some(OWN))])
}

/// Cable and Wi-Fi with a private MAC address. The cable is the better one.
pub fn both() -> Addresses {
    let cable = Address {
        interface: "en5".to_owned(),
        ..at(
            "192.168.1.30",
            Kind::Cable,
            Some(Mac([0x00, 0x00, 0x5e, 0x00, 0x53, 0x02])),
        )
    };
    known(vec![cable, at("192.168.1.20", Kind::WiFi, Some(PRIVATE))])
}

/// The same with a Supernote that uses this address of the Mac, at this port.
pub fn used(known: Addresses, host: &str, port: u16) -> Addresses {
    Addresses {
        used: Some(Used {
            host: host.to_owned(),
            port: Some(port),
            found: Found::Here,
            same_network: true,
        }),
        ..known
    }
}

/// The server listens at an address that the Mac had before.
pub fn not_here() -> Addresses {
    known(vec![Address {
        interface: String::new(),
        default_route: false,
        router: None,
        ..at("192.168.1.10", Kind::Other, None)
    }])
}

/// With a name of the router, and with a VPN.
pub fn named() -> Addresses {
    Addresses {
        names: vec!["garden-mac.fritz.box".to_owned()],
        ips: vec![
            at("192.168.1.20", Kind::WiFi, Some(OWN)),
            at("10.8.0.2", Kind::Vpn, None),
        ],
        state: AddressState::Stable,
        ..wifi()
    }
}

/// The Supernote looks at `host`, and this Mac is at 192.168.1.35 now.
pub fn lost(host: &str, same_network: bool) -> Addresses {
    Addresses {
        ips: vec![at("192.168.1.35", Kind::WiFi, Some(OWN))],
        used: Some(Used {
            host: host.to_owned(),
            port: Some(19072),
            found: Found::Gone,
            same_network,
        }),
        state: AddressState::Lost,
        ..wifi()
    }
}
