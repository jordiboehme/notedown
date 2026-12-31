//! With a made-up DNS server on this machine. No question leaves it.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

const CNAME: u16 = 5;

/// A DNS server that answers as the test says: each question gives the packets to send.
pub(crate) struct FakeDns {
    pub(crate) address: SocketAddr,
    /// The questions, as `A mac.home.example`.
    asked: Arc<Mutex<Vec<String>>>,
    ends: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeDns {
    pub(crate) fn new(answer: impl Fn(&[u8], &str) -> Vec<Vec<u8>> + Send + 'static) -> FakeDns {
        FakeDns::on("127.0.0.1:0", answer)
    }

    fn on(at: &str, answer: impl Fn(&[u8], &str) -> Vec<Vec<u8>> + Send + 'static) -> FakeDns {
        let socket = UdpSocket::bind(at).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let address = socket.local_addr().unwrap();
        let (asked, ends) = (
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(AtomicBool::new(false)),
        );
        let (list, end) = (asked.clone(), ends.clone());
        let thread = std::thread::spawn(move || {
            let mut buffer = [0; 1500];
            while !end.load(Ordering::SeqCst) {
                let Ok((n, from)) = socket.recv_from(&mut buffer) else {
                    continue;
                };
                let query = &buffer[..n];
                let question = question_of(query);
                list.lock().unwrap().push(question.clone());
                for packet in answer(query, &question) {
                    let _ = socket.send_to(&packet, from);
                }
            }
        });
        FakeDns {
            address,
            asked,
            ends,
            thread: Some(thread),
        }
    }

    /// One that knows `records`: the question and what it gives. Everything else does not exist.
    pub(crate) fn knows(records: &'static [(&'static str, &'static [&'static str])]) -> FakeDns {
        FakeDns::new(move |query, question| {
            let Some((_, values)) = records.iter().find(|(q, _)| *q == question) else {
                return vec![refusal(query, 3)];
            };
            let kind = kind_in(query);
            let list: Vec<_> = values.iter().map(|v| (kind, data(kind, v))).collect();
            vec![answer(query, &list)]
        })
    }

    pub(crate) fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    pub(crate) fn resolver(&self) -> Resolver {
        Resolver::new(self.address, vec![IpAddr::V4(Ipv4Addr::LOCALHOST)])
    }
}

impl Drop for FakeDns {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The labels of `name` as they stand in a packet.
fn labels(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for label in name.split('.') {
        out.push(u8::try_from(label.len()).unwrap());
        out.extend(label.as_bytes());
    }
    out.push(0);
    out
}

fn data(kind: u16, value: &str) -> Vec<u8> {
    match kind {
        A | AAAA => match value.parse().unwrap() {
            IpAddr::V4(ip) => ip.octets().to_vec(),
            IpAddr::V6(ip) => ip.octets().to_vec(),
        },
        _ => labels(value),
    }
}

/// The end of the question in a query: after the name, its type and its class.
fn question_end(query: &[u8]) -> usize {
    let mut at = 12;
    while query[at] != 0 {
        at += 1 + usize::from(query[at]);
    }
    at + 5
}

fn kind_in(query: &[u8]) -> u16 {
    let end = question_end(query);
    u16::from_be_bytes([query[end - 4], query[end - 3]])
}

fn question_of(query: &[u8]) -> String {
    let mut name = Vec::new();
    let mut at = 12;
    while query[at] != 0 {
        let n = usize::from(query[at]);
        name.push(String::from_utf8(query[at + 1..at + 1 + n].to_vec()).unwrap());
        at += 1 + n;
    }
    let kind = match kind_in(query) {
        A => "A",
        PTR => "PTR",
        AAAA => "AAAA",
        _ => "?",
    };
    format!("{kind} {}", name.join("."))
}

/// The head of an answer to `query` with its question, `flags` and the number of records.
fn head(query: &[u8], flags: u16, records: u16) -> Vec<u8> {
    let mut out = query[..2].to_vec();
    out.extend(flags.to_be_bytes());
    out.extend([0, 1]);
    out.extend(records.to_be_bytes());
    out.extend([0; 4]);
    out.extend(&query[12..question_end(query)]);
    out
}

fn refusal(query: &[u8], code: u16) -> Vec<u8> {
    head(query, 0x8180 | code, 0)
}

/// One record of the name in the question (a pointer to it).
fn record(kind: u16, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0xc0, 12];
    out.extend(kind.to_be_bytes());
    out.extend([0, 1, 0, 0, 0, 60]);
    out.extend(u16::try_from(data.len()).unwrap().to_be_bytes());
    out.extend(data);
    out
}

pub(crate) fn answer(query: &[u8], records: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = head(query, 0x8180, u16::try_from(records.len()).unwrap());
    for (kind, data) in records {
        out.extend(record(*kind, data));
    }
    out
}

fn soon() -> Instant {
    Instant::now() + Duration::from_millis(400)
}

fn later() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

/// What a server that answers with `packets` says about `mac.home.example`.
fn said(packets: impl Fn(&[u8]) -> Vec<Vec<u8>> + Send + 'static, until: Instant) -> Known<IpAddr> {
    let dns = FakeDns::new(move |query, _| packets(query));
    dns.resolver().addresses("mac.home.example", false, until)
}

const HOME: [u8; 4] = [192, 168, 1, 20];

fn good(query: &[u8]) -> Vec<u8> {
    answer(query, &[(A, HOME.to_vec())])
}

#[test]
fn a_name_gives_its_addresses() {
    let dns = FakeDns::knows(&[
        ("A mac.home.example", &["192.168.1.20", "192.168.1.21"]),
        ("AAAA mac.home.example", &["fd00::20"]),
    ]);
    let asks = dns.resolver();
    assert_eq!(
        asks.addresses("mac.home.example", false, later()),
        Known::As(vec![ip("192.168.1.20"), ip("192.168.1.21")])
    );
    assert_eq!(
        asks.addresses("mac.home.example", true, later()),
        Known::As(vec![ip("fd00::20")])
    );
    assert_eq!(asks.addresses("tv.home.example", false, later()), Known::No);
    assert_eq!(
        dns.asked(),
        [
            "A mac.home.example",
            "AAAA mac.home.example",
            "A tv.home.example"
        ]
    );
}

#[test]
fn an_address_gives_its_names() {
    let dns = FakeDns::knows(&[
        ("PTR 20.1.168.192.in-addr.arpa", &["Mac.Home.Example"]),
        (
            "PTR 0.2.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.d.f.ip6.arpa",
            &["mac.six.example"],
        ),
    ]);
    let asks = dns.resolver();
    assert_eq!(
        asks.names_of(ip("192.168.1.20"), later()),
        Known::As(vec!["mac.home.example".to_owned()])
    );
    assert_eq!(
        asks.names_of(ip("fd00::20"), later()),
        Known::As(vec!["mac.six.example".to_owned()])
    );
}

#[test]
fn a_server_that_says_nothing_of_use_gives_nothing() {
    // SERVFAIL and REFUSED, no records, and records of another kind.
    assert_eq!(said(|q| vec![refusal(q, 2)], later()), Known::Unclear);
    assert_eq!(said(|q| vec![refusal(q, 5)], later()), Known::Unclear);
    assert_eq!(said(|q| vec![answer(q, &[])], later()), Known::Unclear);
    assert_eq!(
        said(
            |q| vec![answer(q, &[(CNAME, labels("tv.example"))])],
            later()
        ),
        Known::Unclear
    );
    // An address with a wrong length.
    assert_eq!(
        said(|q| vec![answer(q, &[(A, vec![192, 168, 1])])], later()),
        Known::Unclear
    );
    // An answer that was cut off says so.
    assert_eq!(
        said(
            |q| {
                let mut packet = good(q);
                packet[2] |= 0x02;
                vec![packet]
            },
            later()
        ),
        Known::Unclear
    );
}

#[test]
fn a_record_of_another_name_or_class_does_not_count() {
    let other = |q: &[u8]| {
        let mut packet = head(q, 0x8180, 2);
        let mut foreign = labels("tv.home.example");
        foreign.extend([0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 168, 1, 66]);
        packet.extend(foreign);
        packet.extend(record(A, &HOME));
        vec![packet]
    };
    assert_eq!(said(other, later()), Known::As(vec![ip("192.168.1.20")]));
    let chaos = |q: &[u8]| {
        let mut packet = good(q);
        let class = question_end(q) + 5;
        packet[class] = 3;
        vec![packet]
    };
    assert_eq!(said(chaos, later()), Known::Unclear);
}

#[test]
fn an_answer_to_another_question_is_passed_over() {
    let packets = |q: &[u8]| {
        let mut wrong_id = answer(q, &[(A, vec![10, 0, 0, 66])]);
        wrong_id[0] ^= 0xff;
        let mut wrong_name = answer(q, &[(A, vec![10, 0, 0, 66])]);
        wrong_name[13] = b'x';
        let mut a_query = answer(q, &[(A, vec![10, 0, 0, 66])]);
        a_query[2] &= 0x7f;
        vec![
            wrong_id,
            wrong_name,
            a_query,
            Vec::new(),
            vec![0; 3],
            good(q),
        ]
    };
    assert_eq!(said(packets, later()), Known::As(vec![ip("192.168.1.20")]));
    // The letters of the question may come back in another size.
    let louder = |q: &[u8]| {
        let mut packet = good(q);
        packet[13] = packet[13].to_ascii_uppercase();
        vec![packet]
    };
    assert_eq!(said(louder, later()), Known::As(vec![ip("192.168.1.20")]));
}

#[test]
fn a_broken_packet_gives_nothing_and_no_panic() {
    // Every length of a good answer, and every byte of it changed.
    let query = {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let keep = seen.clone();
        let dns = FakeDns::new(move |q, _| {
            *keep.lock().unwrap() = q.to_vec();
            vec![good(q)]
        });
        dns.resolver().addresses("mac.home.example", false, later());
        seen.lock().unwrap().clone()
    };
    let whole = good(&query);
    let ask = Question::new("mac.home.example", A).unwrap();
    let ask = Question {
        id: u16::from_be_bytes([query[0], query[1]]),
        ..ask
    };
    for end in 0..whole.len() {
        assert_ne!(
            ask.read(&whole[..end]),
            Some(Known::As(vec![Data::Ip(ip("192.168.1.20"))])),
            "{end}"
        );
    }
    for at in 0..whole.len() {
        for value in [0, 1, 0x3f, 0x40, 0x80, 0xc0, 0xff] {
            let mut packet = whole.clone();
            packet[at] = value;
            let _ = ask.read(&packet);
        }
    }
    let more = Question { kind: PTR, ..ask };
    for at in 0..whole.len() {
        let mut packet = whole.clone();
        packet[at] = 0xc0;
        let _ = more.read(&packet);
    }
}

#[test]
fn a_name_that_points_to_itself_ends() {
    let dns = FakeDns::new(|q, _| {
        let start = question_end(q) + 12;
        let to = u8::try_from(start).unwrap();
        // The name in the record is a pointer to itself, then one label and back to its start.
        vec![answer(q, &[(PTR, vec![0xc0, to])])]
    });
    assert_eq!(
        dns.resolver().names_of(ip("192.168.1.20"), later()),
        Known::Unclear
    );
    let dns = FakeDns::new(|q, _| {
        let to = u8::try_from(question_end(q) + 12).unwrap();
        vec![answer(q, &[(PTR, vec![1, b'a', 0xc0, to])])]
    });
    assert_eq!(
        dns.resolver().names_of(ip("192.168.1.20"), later()),
        Known::Unclear
    );
}

#[test]
fn a_name_with_odd_letters_is_not_taken() {
    for odd in [
        b"\x03a b\x04home\x00".as_slice(),
        b"\x03a\nb\x04home\x00",
        b"\x03a.b\x04home\x00",
        b"\x03\xc3\xa4b\x04home\x00",
        b"\x00",
    ] {
        let dns = FakeDns::new(move |q, _| vec![answer(q, &[(PTR, odd.to_vec())])]);
        let said = dns.resolver().names_of(ip("192.168.1.20"), later());
        assert_eq!(said, Known::Unclear, "{odd:?}");
    }
}

#[test]
fn a_very_large_answer_is_not_read_to_its_end() {
    let large = |q: &[u8]| {
        let many: Vec<_> = (0..500).map(|_| (A, HOME.to_vec())).collect();
        vec![answer(q, &many)]
    };
    assert_eq!(said(large, later()), Known::Unclear);
    // One that lies about the number of its records.
    let lies = |q: &[u8]| {
        let mut packet = good(q);
        packet[6..8].copy_from_slice(&u16::MAX.to_be_bytes());
        vec![packet]
    };
    assert_eq!(said(lies, later()), Known::Unclear);
    // Whole and right, but no home router says so much.
    let many = |q: &[u8]| {
        let list: Vec<_> = (0..65).map(|_| (A, HOME.to_vec())).collect();
        vec![answer(q, &list)]
    };
    assert_eq!(said(many, later()), Known::Unclear);
    // Its begin is right, and what does not fit is cut off.
    let padded = |q: &[u8]| {
        let mut packet = good(q);
        packet.resize(5000, 0);
        vec![packet]
    };
    assert_eq!(said(padded, later()), Known::Unclear);
}

#[test]
fn a_silent_server_holds_nothing_up() {
    let dns = FakeDns::new(|_, _| Vec::new());
    let began = Instant::now();
    let said = dns.resolver().addresses("mac.home.example", false, soon());
    assert_eq!(said, Known::Silent);
    let took = began.elapsed();
    assert!(took >= Duration::from_millis(390), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
    // A packet can get lost: the question was sent again.
    assert!(dns.asked().len() >= 2, "{:?}", dns.asked());
}

#[test]
fn a_server_that_never_ends_its_wrong_answers_holds_nothing_up() {
    let dns = FakeDns::new(|q, _| {
        let mut wrong = good(q);
        wrong[0] ^= 0xff;
        vec![wrong; 500]
    });
    let began = Instant::now();
    // It ends by the number of the packets, long before its time.
    let said = dns.resolver().addresses("mac.home.example", false, later());
    assert_eq!(said, Known::Unclear);
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_question_leaves_only_from_a_local_address() {
    let dns = FakeDns::new(|q, _| vec![good(q)]);
    // The way to the server is not one through the home network, as with a VPN.
    let asks = Resolver::new(dns.address, vec![ip("192.168.1.20")]);
    let began = Instant::now();
    assert_eq!(
        asks.addresses("mac.home.example", false, later()),
        Known::Silent
    );
    assert!(began.elapsed() < Duration::from_secs(5));
    std::thread::sleep(Duration::from_millis(50));
    assert!(dns.asked().is_empty());
}

/// Only a link-local server names its interface; the way to every other one is looked at.
#[test]
fn a_question_to_an_ipv6_server_leaves_only_from_a_local_address_too() {
    let dns = FakeDns::on("[::1]:0", |q, _| vec![good(q)]);
    let asks = |from: &str| {
        let resolver = Resolver::new(dns.address, vec![ip(from)]);
        resolver.addresses("mac.home.example", false, later())
    };
    assert_eq!(asks("fd00::20"), Known::Silent);
    std::thread::sleep(Duration::from_millis(50));
    assert!(dns.asked().is_empty());
    assert!(matches!(asks("::1"), Known::As(_)));
}

#[test]
fn a_name_that_does_not_fit_is_not_asked_for() {
    let dns = FakeDns::new(|q, _| vec![good(q)]);
    let long = format!("{}.example", "a".repeat(64));
    let longer = vec!["abcdefgh"; 40].join(".");
    for name in ["", ".", "a..example", long.as_str(), longer.as_str()] {
        let said = dns.resolver().addresses(name, false, later());
        assert_eq!(said, Known::Unclear, "{name}");
    }
    assert!(dns.asked().is_empty());
}
