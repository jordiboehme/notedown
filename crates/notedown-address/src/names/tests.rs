use super::*;
use crate::dns::tests::FakeDns;

const LONG: Duration = Duration::from_secs(20);

fn mine(ips: &[&str]) -> Vec<IpAddr> {
    ips.iter().map(|ip| ip.parse().unwrap()).collect()
}

fn found(dns: &FakeDns, ips: &[&str], guesses: &[&str]) -> Vec<String> {
    let guesses: Vec<String> = guesses.iter().map(|g| (*g).to_owned()).collect();
    find_names(&[dns.resolver()], &mine(ips), &guesses, LONG)
}

#[test]
fn a_name_needs_a_domain_and_plain_letters() {
    let label = "a".repeat(63);
    let long = format!("{label}.example");
    for good in [
        "mac.home.example",
        "marias-mac.fritz.box",
        "m4c.home.arpa",
        &long,
    ] {
        assert!(name_ok(good), "{good}");
    }
    let too_long = format!("{label}a.example");
    let whole = vec!["abcdefg"; 32].join(".");
    for bad in [
        "",
        "mac",
        "mac.",
        ".example",
        "mac..example",
        "-mac.example",
        "mac-.example",
        "marias mac.example",
        "m\u{e4}c.example",
        "mac.example/x",
        "mac.example:80",
        "Mac.example",
        // Nobody knows that a Supernote finds these.
        "mac.local",
        "mac.home.local",
        "localhost.localdomain.localhost",
        "20.1.168.192.in-addr.arpa",
        "1.ip6.arpa",
        "192.168.1.20",
        &too_long,
        &whole,
    ] {
        assert!(!name_ok(bad), "{bad}");
    }
}

#[test]
fn the_name_that_the_router_gives_is_checked() {
    let dns = FakeDns::knows(&[
        ("PTR 20.1.168.192.in-addr.arpa", &["mac.home.example"]),
        ("A mac.home.example", &["192.168.1.20"]),
    ]);
    assert_eq!(found(&dns, &["192.168.1.20"], &[]), ["mac.home.example"]);
    assert_eq!(
        dns.asked(),
        ["PTR 20.1.168.192.in-addr.arpa", "A mac.home.example"]
    );
}

#[test]
fn a_name_of_another_machine_does_not_count() {
    // The router still has the name for the machine that had the address before.
    let dns = FakeDns::knows(&[
        ("PTR 20.1.168.192.in-addr.arpa", &["old.home.example"]),
        ("A old.home.example", &["192.168.1.66"]),
        ("A both.home.example", &["192.168.1.20", "192.168.1.66"]),
        ("A public.home.example", &["203.0.113.5"]),
    ]);
    let guesses = [
        "both.home.example",
        "public.home.example",
        "no.home.example",
    ];
    assert!(found(&dns, &["192.168.1.20"], &guesses).is_empty());
}

#[test]
fn the_own_name_with_the_domain_of_the_network_is_tried() {
    let dns = FakeDns::knows(&[("A mac.home.example", &["192.168.1.20", "192.168.1.21"])]);
    assert_eq!(
        found(
            &dns,
            &["192.168.1.20", "192.168.1.21"],
            &["mac.home.example"]
        ),
        ["mac.home.example"]
    );
}

#[test]
fn a_name_is_named_and_asked_for_once() {
    let dns = FakeDns::knows(&[
        ("PTR 20.1.168.192.in-addr.arpa", &["mac.home.example"]),
        ("PTR 21.1.168.192.in-addr.arpa", &["mac.home.example"]),
        ("A mac.home.example", &["192.168.1.20"]),
    ]);
    assert_eq!(
        found(
            &dns,
            &["192.168.1.20", "192.168.1.21"],
            &["mac.home.example"]
        ),
        ["mac.home.example"]
    );
    let asked = dns.asked();
    let times = asked.iter().filter(|q| *q == "A mac.home.example").count();
    assert_eq!(times, 1, "{asked:?}");
}

#[test]
fn a_local_name_is_not_even_asked_for() {
    let dns = FakeDns::knows(&[
        ("PTR 20.1.168.192.in-addr.arpa", &["mac.local"]),
        ("A mac.local", &["192.168.1.20"]),
    ]);
    assert!(found(&dns, &["192.168.1.20"], &["mac.local"]).is_empty());
    assert_eq!(dns.asked(), ["PTR 20.1.168.192.in-addr.arpa"]);
}

#[test]
fn a_machine_with_ipv6_only_gets_a_name_too() {
    let dns = FakeDns::knows(&[
        ("AAAA mac.home.example", &["fd00::20"]),
        ("A four.home.example", &["192.168.1.20"]),
    ]);
    let guesses = ["four.home.example", "mac.home.example"];
    assert_eq!(found(&dns, &["fd00::20"], &guesses), ["mac.home.example"]);
}

#[test]
fn many_names_of_a_hostile_server_make_few_questions() {
    const MANY: &[&str] = &[
        "a.home.example",
        "b.home.example",
        "c.home.example",
        "d.home.example",
        "e.home.example",
        "f.home.example",
        "g.home.example",
        "h.home.example",
        "i.home.example",
        "j.home.example",
    ];
    let dns = FakeDns::knows(&[("PTR 20.1.168.192.in-addr.arpa", MANY)]);
    assert!(found(&dns, &["192.168.1.20"], &[]).is_empty());
    assert!(dns.asked().len() <= 1 + MAX_CANDIDATES, "{:?}", dns.asked());
}

#[test]
fn the_guess_comes_also_after_many_names_of_the_router() {
    const MANY: &[&str] = &[
        "a.home.example",
        "b.home.example",
        "c.home.example",
        "d.home.example",
        "e.home.example",
    ];
    let dns = FakeDns::knows(&[
        ("PTR 20.1.168.192.in-addr.arpa", MANY),
        ("A mac.home.example", &["192.168.1.20"]),
    ]);
    assert_eq!(
        found(&dns, &["192.168.1.20"], &["mac.home.example"]),
        ["mac.home.example"]
    );
}

#[test]
fn a_silent_server_costs_its_share_and_the_next_one_is_asked() {
    let silent = FakeDns::new(|_, _| Vec::new());
    let knows = FakeDns::knows(&[("A mac.home.example", &["192.168.1.20"])]);
    let began = Instant::now();
    let names = find_names(
        &[silent.resolver(), knows.resolver()],
        &mine(&["192.168.1.20"]),
        &["mac.home.example".to_owned()],
        Duration::from_millis(2000),
    );
    assert_eq!(names, ["mac.home.example"]);
    assert!(
        began.elapsed() < Duration::from_millis(1900),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn only_silent_servers_end_within_the_limit() {
    let (one, two) = (
        FakeDns::new(|_, _| Vec::new()),
        FakeDns::new(|_, _| Vec::new()),
    );
    let began = Instant::now();
    let guesses: Vec<String> = (0..5).map(|n| format!("mac{n}.home.example")).collect();
    let names = find_names(
        &[one.resolver(), two.resolver()],
        &mine(&["192.168.1.20", "192.168.1.21"]),
        &guesses,
        Duration::from_millis(600),
    );
    assert!(names.is_empty());
    assert!(
        began.elapsed() < Duration::from_millis(3000),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn without_an_address_or_a_server_nobody_is_asked() {
    let dns = FakeDns::knows(&[("A mac.home.example", &[])]);
    assert!(found(&dns, &[], &["mac.home.example"]).is_empty());
    assert!(dns.asked().is_empty());
    let guess = ["mac.home.example".to_owned()];
    assert!(find_names(&[], &mine(&["192.168.1.20"]), &guess, LONG).is_empty());
}

/// It would not answer the next question either.
#[test]
fn a_server_that_falls_silent_gets_no_further_question() {
    let dns = FakeDns::new(|_, _| Vec::new());
    let guesses = ["a.home.example".to_owned(), "b.home.example".to_owned()];
    let mine = mine(&["192.168.1.20", "192.168.1.21"]);
    let limit = Duration::from_millis(400);
    assert!(find_names(&[dns.resolver()], &mine, &guesses, limit).is_empty());
    let mut asked = dns.asked();
    asked.dedup();
    assert_eq!(asked, ["PTR 20.1.168.192.in-addr.arpa"]);
}
