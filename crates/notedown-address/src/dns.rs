//! One question to one DNS server, over UDP. The answer comes from the network, so nothing in it
//! is trusted.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

const A: u16 = 1;
const PTR: u16 = 12;
const AAAA: u16 = 28;
const CLASS_IN: u16 = 1;

/// The length of the head of a packet.
const HEAD: usize = 12;

/// An answer is smaller than this: it has at most 512 bytes, as the question asks for no more.
const BUFFER: usize = 4096;

/// The most records that are looked at.
const MAX_RECORDS: u16 = 64;

/// The most packets that are read for one question: the right answer is among the first, or
/// somebody sends rubbish.
const MAX_PACKETS: usize = 64;

/// The time after which the question is sent again: a packet can get lost.
const AGAIN: Duration = Duration::from_millis(150);

/// What a DNS server says about a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known<T> {
    /// At least one.
    As(Vec<T>),
    /// It says that there is no such name.
    No,
    /// An answer that says nothing of use.
    Unclear,
    /// No answer in time, or no way to the server.
    Silent,
}

/// The data of one record that is of use here.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Data {
    Ip(IpAddr),
    Name(String),
}

/// One question as it is sent.
struct Question {
    id: u16,
    kind: u16,
    /// The name, its type and its class, as they stand in the packet.
    text: Vec<u8>,
}

impl Question {
    /// `None`: `name` fits in no question.
    fn new(name: &str, kind: u16) -> Option<Question> {
        let mut text = Vec::with_capacity(name.len() + 6);
        for label in name.split('.') {
            let length = u8::try_from(label.len()).ok()?;
            if !(1..=63).contains(&length) {
                return None;
            }
            text.push(length);
            text.extend(label.as_bytes());
        }
        text.push(0);
        if text.len() > 255 {
            return None;
        }
        text.extend(kind.to_be_bytes());
        text.extend(CLASS_IN.to_be_bytes());
        // Random, as the keys of the hash maps: nobody guesses the answer before the server.
        let random = RandomState::new().build_hasher().finish();
        Some(Question {
            id: (random & 0xffff) as u16,
            kind,
            text,
        })
    }

    fn packet(&self) -> Vec<u8> {
        let mut packet = self.id.to_be_bytes().to_vec();
        // One question, and the server may ask others for the answer.
        packet.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        packet.extend(&self.text);
        packet
    }

    /// What `packet` says. `None`: it is not the answer to this question.
    fn read(&self, packet: &[u8]) -> Option<Known<Data>> {
        let is_answer = number(packet, 0)? == self.id && packet.get(2)? & 0xf8 == 0x80;
        let records_at = HEAD + self.text.len();
        let repeats = number(packet, 4)? == 1
            && packet
                .get(HEAD..records_at)?
                .eq_ignore_ascii_case(&self.text);
        if !is_answer || !repeats {
            return None;
        }
        let cut_off = packet[2] & 0x02 != 0;
        Some(match packet[3] & 0x0f {
            3 => Known::No,
            0 if !cut_off => match self.records(packet, records_at) {
                Some(data) if !data.is_empty() => Known::As(data),
                _ => Known::Unclear,
            },
            _ => Known::Unclear,
        })
    }

    /// The data of the records about the name in the question. `None`: the packet is broken.
    fn records(&self, packet: &[u8], mut at: usize) -> Option<Vec<Data>> {
        let count = number(packet, 6)?;
        if count > MAX_RECORDS {
            return None;
        }
        let (asked, _) = name_at(packet, HEAD)?;
        let mut found = Vec::new();
        for _ in 0..count {
            let (owner, end) = name_at(packet, at)?;
            let kind = number(packet, end)?;
            let class = number(packet, end + 2)?;
            let start = end + 10;
            at = start + usize::from(number(packet, end + 8)?);
            let data = packet.get(start..at)?;
            if owner.is_none() || owner != asked || kind != self.kind || class != CLASS_IN {
                continue;
            }
            match kind {
                A => found.push(Data::Ip(<[u8; 4]>::try_from(data).ok()?.into())),
                AAAA => found.push(Data::Ip(<[u8; 16]>::try_from(data).ok()?.into())),
                _ => found.extend(name_at(packet, start)?.0.map(Data::Name)),
            }
        }
        Some(found)
    }
}

fn number(packet: &[u8], at: usize) -> Option<u16> {
    let bytes = packet.get(at..at + 2)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

/// The name at `start` in small letters, and where it ends. No name when it has letters that no
/// host has. `None`: the packet is broken.
fn name_at(packet: &[u8], start: usize) -> Option<(Option<String>, usize)> {
    let mut name = String::new();
    let mut plain = true;
    let mut end = None;
    let mut at = start;
    // A name can go on at an earlier place of the packet, and only at an earlier one: so it ends.
    let mut before = start;
    loop {
        let length = usize::from(*packet.get(at)?);
        match length {
            0 => break,
            1..=63 => {
                let label = packet.get(at + 1..at + 1 + length)?;
                plain &= label
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
                if !name.is_empty() {
                    name.push('.');
                }
                name.extend(label.iter().map(|b| char::from(b.to_ascii_lowercase())));
                if name.len() > 255 {
                    return None;
                }
                at += 1 + length;
            }
            0xc0.. => {
                end = end.or(Some(at + 2));
                at = usize::from(number(packet, at)? & 0x3fff);
                if at >= before {
                    return None;
                }
                before = at;
            }
            _ => return None,
        }
    }
    let usable = plain && !name.is_empty();
    Some((usable.then_some(name), end.unwrap_or(at + 1)))
}

/// Asks one DNS server.
#[derive(Debug, Clone)]
pub struct Resolver {
    server: SocketAddr,
    /// The own addresses in local networks: a question leaves from one of them or not at all.
    from: Vec<IpAddr>,
}

impl Resolver {
    pub(crate) fn new(server: SocketAddr, from: Vec<IpAddr>) -> Resolver {
        Resolver { server, from }
    }

    /// The addresses of `name`, IPv6 ones with `v6`. It returns at `until` at the latest.
    pub fn addresses(&self, name: &str, v6: bool, until: Instant) -> Known<IpAddr> {
        let kind = if v6 { AAAA } else { A };
        self.ask(name, kind, until, |data| match data {
            Data::Ip(ip) => Some(ip),
            Data::Name(_) => None,
        })
    }

    /// The names that the server gives to `ip`, likewise.
    pub(crate) fn names_of(&self, ip: IpAddr, until: Instant) -> Known<String> {
        let name = match ip {
            IpAddr::V4(ip) => {
                let [a, b, c, d] = ip.octets();
                format!("{d}.{c}.{b}.{a}.in-addr.arpa")
            }
            IpAddr::V6(ip) => {
                let digits = format!("{:032x}", ip.to_bits());
                let turned: Vec<String> = digits.chars().rev().map(String::from).collect();
                format!("{}.ip6.arpa", turned.join("."))
            }
        };
        self.ask(&name, PTR, until, |data| match data {
            Data::Name(name) => Some(name),
            Data::Ip(_) => None,
        })
    }

    fn ask<T>(
        &self,
        name: &str,
        kind: u16,
        until: Instant,
        take: impl Fn(Data) -> Option<T>,
    ) -> Known<T> {
        let Some(question) = Question::new(name, kind) else {
            return Known::Unclear;
        };
        match self.exchange(&question, until) {
            Known::As(data) => Known::As(data.into_iter().filter_map(take).collect()),
            Known::No => Known::No,
            Known::Unclear => Known::Unclear,
            Known::Silent => Known::Silent,
        }
    }

    fn exchange(&self, question: &Question, until: Instant) -> Known<Data> {
        let Some(socket) = self.socket() else {
            return Known::Silent;
        };
        let packet = question.packet();
        let mut buffer = [0; BUFFER];
        let mut read = 0;
        while Instant::now() < until {
            if socket.send(&packet).is_err() {
                return Known::Silent;
            }
            let again = (Instant::now() + AGAIN).min(until);
            loop {
                let left = again.saturating_duration_since(Instant::now());
                // A time of zero would wait without an end.
                if left.is_zero() || socket.set_read_timeout(Some(left)).is_err() {
                    break;
                }
                match socket.recv(&mut buffer) {
                    Ok(BUFFER) => return Known::Unclear,
                    Ok(length) => {
                        if let Some(said) = question.read(&buffer[..length]) {
                            return said;
                        }
                        read += 1;
                        if read >= MAX_PACKETS {
                            return Known::Unclear;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                        break;
                    }
                    // Nobody listens there.
                    Err(_) => return Known::Silent,
                }
            }
        }
        Known::Silent
    }

    /// A socket to the server, when the way there leaves from a local address. `connect` sends
    /// nothing for UDP: it only chooses the way, and with it the own address. With a VPN that
    /// takes everything this is the address of the VPN, and nobody is asked.
    fn socket(&self) -> Option<UdpSocket> {
        let any: IpAddr = if self.server.is_ipv4() {
            Ipv4Addr::UNSPECIFIED.into()
        } else {
            Ipv6Addr::UNSPECIFIED.into()
        };
        let socket = UdpSocket::bind((any, 0)).ok()?;
        socket.connect(self.server).ok()?;
        let own = socket.local_addr().ok()?.ip();
        // The address of a link-local server names its interface already.
        let by_interface = self.server.is_ipv6() && crate::is_link_local(self.server.ip());
        (by_interface || self.from.contains(&own)).then_some(socket)
    }
}

#[cfg(test)]
pub(crate) mod tests;
