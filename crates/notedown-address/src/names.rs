//! A name of this machine that stays when its IP address changes.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use crate::dns::{Known, Resolver};

/// The most names that one server is asked for.
const MAX_CANDIDATES: usize = 4;

/// The most addresses whose name is asked for.
const MAX_ADDRESSES: usize = 2;

/// Whether `name` can be the name of this machine on a Supernote: letters, digits and hyphens,
/// with a domain. Never one that ends with `.local`: those names come from mDNS, and it is not
/// known that a Supernote finds them.
pub fn name_ok(name: &str) -> bool {
    name.contains('.') && domain_ok(name)
}

/// Whether `domain` can be the domain of a home network: [`name_ok`], but one label is enough.
pub(crate) fn domain_ok(domain: &str) -> bool {
    let label_ok = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let last = domain.rsplit('.').next().unwrap_or_default();
    domain.len() <= 253
        && domain.split('.').all(label_ok)
        && !["local", "localhost"].contains(&last)
        // The names of addresses. `home.arpa` is a domain for homes.
        && !domain.ends_with("in-addr.arpa")
        && !domain.ends_with("ip6.arpa")
        // An IPv4 address is no name.
        && !last.bytes().all(|b| b.is_ascii_digit())
}

/// The names under which the DNS server of the network finds this machine, the best first. Each
/// was asked for, and every address in the answer is one of `mine`: those at which the server
/// answers, the best first.
///
/// The candidates are the name that the DNS server gives to an address of `mine`, then
/// `guesses`. It returns within `limit`, whatever the servers do. A server that does not answer
/// gives no name, and the next one is asked.
pub fn find_names(
    servers: &[Resolver],
    mine: &[IpAddr],
    guesses: &[String],
    limit: Duration,
) -> Vec<String> {
    if mine.is_empty() || servers.is_empty() {
        return Vec::new();
    }
    let share = limit / u32::try_from(servers.len()).unwrap_or(u32::MAX);
    servers
        .iter()
        .map(|server| names_from(server, mine, guesses, Instant::now() + share))
        .find(|names| !names.is_empty())
        .unwrap_or_default()
}

fn names_from(
    server: &Resolver,
    mine: &[IpAddr],
    guesses: &[String],
    until: Instant,
) -> Vec<String> {
    let half = MAX_CANDIDATES / 2;
    let mut candidates: Vec<String> = Vec::new();
    for &ip in mine.iter().take(MAX_ADDRESSES) {
        match server.names_of(ip, until) {
            Known::As(names) => candidates.extend(names.into_iter().filter(|n| name_ok(n))),
            Known::No | Known::Unclear => {}
            // It would not answer the next question either.
            Known::Silent => return Vec::new(),
        }
    }
    candidates.truncate(half);
    candidates.extend(guesses.iter().filter(|g| name_ok(g)).take(half).cloned());

    // The Supernote takes IPv4 where there is one.
    let v6 = mine.iter().all(IpAddr::is_ipv6);
    let mut names: Vec<String> = Vec::new();
    for (n, name) in candidates.iter().enumerate() {
        if candidates[..n].contains(name) {
            continue;
        }
        match server.addresses(name, v6, until) {
            // With one address of another machine among them the Supernote may take that one.
            Known::As(ips) if ips.iter().all(|ip| mine.contains(ip)) => names.push(name.clone()),
            Known::As(_) | Known::No | Known::Unclear => {}
            Known::Silent => break,
        }
    }
    names
}

#[cfg(test)]
mod tests;
