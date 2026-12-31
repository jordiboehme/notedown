//! The host that a device uses for this server, so that the app can say when this machine is no
//! longer there. The `Host` header comes from the client and is not trusted.

use std::net::{IpAddr, Ipv6Addr};
use std::sync::atomic::{AtomicBool, Ordering};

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
    let devices = state.auth.devices();
    let saved = devices.update(slug, serial, |d| d.last_host = host);
    if let Some(line) = to_log(&state.host_unsaved, saved) {
        eprintln!("notedown cloud: {line}");
    }
}

/// The line for the log after a try to save the host. Only the first of several failures gives
/// one: with a full disk each request of the device fails. `failed` is kept between the tries.
fn to_log<T>(failed: &AtomicBool, saved: crate::Result<T>) -> Option<String> {
    let known = failed.swap(saved.is_err(), Ordering::Relaxed);
    let e = saved.err().filter(|_| !known)?;
    // Not the host: it comes from outside.
    Some(format!("the host of a device was not saved: {e}"))
}

/// The host and the port of a `Host` header in small letters. `None` for everything that is not
/// surely an address or a name at which a device finds a server.
fn checked(header: &str) -> Option<String> {
    let (host, port) = split(header)?;
    let host = match host {
        Host::Ip(ip) if !elsewhere(ip) => return None,
        Host::Ip(IpAddr::V6(ip)) => format!("[{ip}]"),
        Host::Ip(ip) => ip.to_string(),
        Host::Name(name) if name.rsplit('.').next() == Some("localhost") => return None,
        Host::Name(name) => name,
    };
    Some(match port {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

/// Whether a `Host` header is an address or a name with an optional port and nothing else, so
/// that it is safe in a URL. This machine itself (`localhost`) is one too.
pub(crate) fn is_host(header: &str) -> bool {
    split(header).is_some()
}

enum Host {
    Ip(IpAddr),
    /// In small letters, without the dot at its end.
    Name(String),
}

fn split(header: &str) -> Option<(Host, Option<u16>)> {
    let (host, port) = if let Some(rest) = header.strip_prefix('[') {
        let (ip, rest) = rest.split_once(']')?;
        let ip: Ipv6Addr = ip.parse().ok()?;
        let port = match rest {
            "" => None,
            _ => Some(rest.strip_prefix(':')?),
        };
        (Host::Ip(ip.into()), port)
    } else {
        let (host, port) = match header.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (header, None),
        };
        let host = match host.parse() {
            Ok(ip) => Host::Ip(ip),
            Err(_) => Host::Name(name(host)?),
        };
        (host, port)
    };
    let Some(port) = port else {
        return Some((host, None));
    };
    let digits = port.bytes().all(|b| b.is_ascii_digit());
    let port: u16 = port.parse().ok().filter(|p| digits && *p != 0)?;
    Some((host, Some(port)))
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
        && !last.bytes().all(|b| b.is_ascii_digit());
    good.then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With a full disk every request of the device fails to save it.
    #[test]
    fn a_host_that_is_not_saved_is_logged_once_until_a_save_works_again() {
        let failed = AtomicBool::default();
        let bad = || Err::<(), _>(crate::Error::NoAccount("jordi".into()));
        assert!(to_log(&failed, bad()).is_some());
        assert!(to_log(&failed, bad()).is_none());
        assert!(to_log(&failed, bad()).is_none());
        assert!(to_log(&failed, Ok(())).is_none());
        assert!(to_log(&failed, bad()).is_some());
    }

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
            "mac.LOCALHOST",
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

    #[test]
    fn a_url_takes_a_host_and_nothing_that_ends_it() {
        for good in ["localhost:19072", "127.0.0.1", "[::1]:80", "Mac.Example"] {
            assert!(is_host(good), "{good}");
        }
        for bad in [
            "",
            "evil.example/x?y",
            "a@b",
            "mac:99999",
            "a b",
            "mac\r\nx: y",
        ] {
            assert!(!is_host(bad), "{bad:?}");
        }
    }
}
