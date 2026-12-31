//! The host that a device uses for this server, so that the app can say when this machine is no
//! longer there. The `Host` header comes from the client and is not trusted.

use std::net::{IpAddr, Ipv6Addr};

use axum::http::HeaderMap;
use axum::http::header::HOST;

use crate::auth::Authenticated;
use crate::server::AppState;

/// Keeps the host of a request of the device `a`, whose token is good. It writes only when the
/// host is another one than before, and an odd host changes nothing.
///
/// Behind a reverse proxy the host is the one of the proxy, which says nothing about this
/// machine: then none is kept.
pub(crate) fn remember(state: &AppState, a: &Authenticated, headers: &HeaderMap) {
    let config = &state.config;
    let host = if config.external_base_url.is_some() || !config.trusted_proxies.is_empty() {
        None
    } else {
        let mut sent = headers.get_all(HOST).iter();
        let (Some(header), None) = (sent.next(), sent.next()) else {
            return;
        };
        match header.to_str().ok().and_then(checked) {
            Some(host) => Some(host),
            None => return,
        }
    };
    if host == a.last_host {
        return;
    }
    let (slug, serial) = (&a.account.slug, &a.claims.equipment_no);
    // Not the host in the message: it comes from outside.
    if let Err(e) = state
        .auth
        .devices()
        .update(slug, serial, |d| d.last_host = host)
    {
        eprintln!("notedown cloud: the host of a device was not saved: {e}");
    }
}

/// The host and the port of a `Host` header in small letters. `None` for everything that is not
/// surely an address or a name at which a device finds a server.
fn checked(header: &str) -> Option<String> {
    let (host, port) = if let Some(rest) = header.strip_prefix('[') {
        let (ip, rest) = rest.split_once(']')?;
        let ip: Ipv6Addr = ip.parse().ok()?;
        let port = match rest {
            "" => None,
            _ => Some(rest.strip_prefix(':')?),
        };
        (elsewhere(ip.into()).then(|| format!("[{ip}]"))?, port)
    } else {
        let (host, port) = match header.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (header, None),
        };
        let host = match host.parse::<IpAddr>() {
            Ok(ip) => elsewhere(ip).then(|| ip.to_string())?,
            Err(_) => name(host)?,
        };
        (host, port)
    };
    let Some(port) = port else {
        return Some(host);
    };
    let digits = port.bytes().all(|b| b.is_ascii_digit());
    let port: u16 = port.parse().ok().filter(|p| digits && *p != 0)?;
    Some(format!("{host}:{port}"))
}

/// Whether another machine can use `ip` for this one.
fn elsewhere(ip: IpAddr) -> bool {
    let everybody = matches!(ip, IpAddr::V4(ip) if ip.is_broadcast());
    !(ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || everybody)
}

/// A DNS name in small letters, without the dot at its end.
fn name(host: &str) -> Option<String> {
    let host = host.strip_suffix('.').unwrap_or(host);
    let label_ok = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let last = host.rsplit('.').next().unwrap_or_default();
    let good = host.len() <= 253
        && host.split('.').all(label_ok)
        // Half an IP address.
        && !last.bytes().all(|b| b.is_ascii_digit())
        && !last.eq_ignore_ascii_case("localhost");
    good.then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_an_address_or_a_name_with_or_without_a_port() {
        for (header, host) in [
            ("192.168.1.20:19072", "192.168.1.20:19072"),
            ("192.168.1.20", "192.168.1.20"),
            ("Mac.Home.Example:19072", "mac.home.example:19072"),
            ("mac", "mac"),
            ("[FD00::20]:19072", "[fd00::20]:19072"),
            ("[fd00:0:0::20]", "[fd00::20]"),
            ("mac.home.example.:80", "mac.home.example:80"),
        ] {
            assert_eq!(checked(header).as_deref(), Some(host), "{header}");
        }
    }

    #[test]
    fn everything_else_is_no_host() {
        let long = format!("{}.example", "a".repeat(64));
        let longer = vec!["abcdefg"; 33].join(".");
        for header in [
            "",
            " ",
            ":19072",
            "192.168.1.20:",
            "192.168.1.20:0",
            "192.168.1.20:65536",
            "192.168.1.20:+80",
            "192.168.1.20:80:80",
            "192.168.1",
            "1234",
            "fd00::20",
            "[fd00::20",
            "[fd00::20]80",
            "[192.168.1.20]",
            "[fe80::1%en0]:80",
            "user@mac.example",
            "mac.example/path",
            "mac example",
            "mac\n.example",
            "<b>mac</b>",
            "m\u{e4}c.example",
            "-mac.example",
            "mac-.example",
            "mac..example",
            ".example",
            "mac_1.example",
            // This machine alone, or nobody.
            "localhost:19072",
            "127.0.0.1:19072",
            "[::1]:19072",
            "0.0.0.0:80",
            "[::]:80",
            "255.255.255.255",
            "224.0.0.251",
            &long,
            &longer,
        ] {
            assert_eq!(checked(header), None, "{header:?}");
        }
    }
}
