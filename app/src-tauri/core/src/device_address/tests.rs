use std::sync::mpsc::{self, Receiver, Sender};

use notedown_address::HostIp;

use super::*;
use crate::processes::tests::wait_until;

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

fn host(text: &str, interface: &str, kind: Kind) -> HostIp {
    HostIp {
        ip: ip(text),
        prefix: 24,
        interface: interface.into(),
        index: None,
        kind,
        mac: Some(Mac([0x02, 0, 0x5e, 0, 0x53, 1])),
        route: (kind == Kind::WiFi).then_some(0),
        router: (kind == Kind::WiFi).then_some([192, 168, 1, 1].into()),
    }
}

pub(crate) fn wifi(text: &str) -> Network {
    Network {
        ips: vec![host(text, "en0", Kind::WiFi)],
        domains: vec!["home.example".into()],
        ..Network::default()
    }
}

fn everywhere() -> Vec<SocketAddr> {
    vec!["0.0.0.0:19072".parse().unwrap()]
}

fn judged(
    network: &Network,
    names: &[&str],
    used: Option<&str>,
    said: Option<Known<IpAddr>>,
) -> Addresses {
    judged_after(network, names, used, said, &[])
}

/// With the addresses that this Mac had at home before.
fn judged_after(
    network: &Network,
    names: &[&str],
    used: Option<&str>,
    said: Option<Known<IpAddr>>,
    seen: &[IpAddr],
) -> Addresses {
    let reached = notedown_address::reached(&everywhere(), network);
    let names = names.iter().map(|n| (*n).to_owned()).collect();
    judge(network, reached, names, used, said.as_ref(), seen)
}

fn moved(from: &str, to: &str) -> Option<Moved> {
    Some(Moved {
        from: from.to_owned(),
        to: to.to_owned(),
    })
}

fn found(a: &Addresses) -> Found {
    a.used.as_ref().unwrap().found
}

#[test]
fn a_name_is_the_best_address_and_the_others_follow() {
    let mut network = wifi("192.168.1.20");
    network.ips.push(host("10.8.0.2", "utun4", Kind::Vpn));
    network.host_name = Some("garden-mac".into());
    let a = judged(&network, &["mac.home.example"], None, None);
    assert_eq!(a.host_name.as_deref(), Some("garden-mac"));
    assert_eq!(a.best().as_deref(), Some("http://mac.home.example:19072"));
    assert_eq!(
        a.urls(),
        [
            "http://mac.home.example:19072",
            "http://192.168.1.20:19072",
            "http://10.8.0.2:19072"
        ]
    );
    assert_eq!(a.state, AddressState::Stable);
    assert_eq!(a.ips[0].kind, Kind::WiFi);
    assert_eq!(a.ips[0].interface, "en0");
    assert!(a.ips[0].has_private_mac());
    assert_eq!(a.ips[0].router, Some([192, 168, 1, 1].into()));
    assert_eq!(a.ips[1].kind, Kind::Vpn);
    assert_eq!(a.moved(), None);
}

#[test]
fn an_ip_address_alone_may_change() {
    let network = wifi("192.168.1.20");
    let a = judged(&network, &[], None, None);
    assert_eq!(a.state, AddressState::MayChange);
    // Also when there is a name, but the Supernote uses the IP address.
    let a = judged(
        &network,
        &["mac.home.example"],
        Some("192.168.1.20:19072"),
        None,
    );
    assert_eq!(a.state, AddressState::MayChange);
    assert_eq!(found(&a), Found::Here);
    assert_eq!(a.used.as_ref().unwrap().port, Some(19072));
}

#[test]
fn an_old_ip_address_is_lost_and_both_are_named() {
    let a = judged(&wifi("192.168.1.35"), &[], Some("192.168.1.20:19072"), None);
    assert_eq!(a.state, AddressState::Lost);
    assert_eq!(found(&a), Found::Gone);
    assert!(a.used.as_ref().unwrap().same_network);
    assert_eq!(a.moved(), moved("192.168.1.20", "192.168.1.35"));
}

#[test]
fn an_address_of_another_network_is_lost_but_says_so() {
    let (now, used) = (wifi("10.1.1.7"), Some("192.168.1.20:19072"));
    let a = judged_after(&now, &[], used, None, &[ip("192.168.1.20")]);
    assert_eq!(a.state, AddressState::Lost);
    assert!(!a.used.unwrap().same_network);
}

/// It can be the one of a VPN that is off now, or of any other place.
#[test]
fn an_address_of_another_network_that_was_never_at_home_here_is_unknown() {
    let network = wifi("192.168.1.35");
    for used in ["10.8.0.2:19072", "[fd00:8::2]:19072"] {
        let a = judged_after(&network, &[], Some(used), None, &[ip("192.168.1.20")]);
        assert_eq!(found(&a), Found::Unknown, "{used}");
        assert_eq!(
            (a.state, a.moved()),
            (AddressState::MayChange, None),
            "{used}"
        );
    }
}

/// Wi-Fi is off: what is left leads to no router, so nothing is said about the Supernote.
#[test]
fn a_network_without_a_default_route_is_not_where_the_mac_is_now() {
    let only_here = Network {
        ips: vec![
            host("192.168.56.1", "en9", Kind::Cable),
            host("10.2.2.1", "bridge0", Kind::Other),
        ],
        domains: vec!["home.example".into()],
        ..Network::default()
    };
    let seen = [ip("192.168.1.20")];
    for (used, said) in [
        ("192.168.1.20:19072", None),
        ("192.168.56.7:19072", None),
        ("mac.home.example:19072", Some(Known::No)),
    ] {
        let a = judged_after(&only_here, &[], Some(used), said, &seen);
        assert_eq!(
            (a.state, a.moved()),
            (AddressState::MayChange, None),
            "{used}"
        );
        assert!(a.ips.iter().all(|i| !i.default_route));
    }
    // With Wi-Fi on again its address is the new place, wherever it is in the list.
    let mut both = only_here;
    both.ips.push(host("192.168.1.35", "en0", Kind::WiFi));
    let a = judged_after(&both, &[], Some("192.168.1.20:19072"), None, &seen);
    assert_eq!(a.moved(), moved("192.168.1.20", "192.168.1.35"));
}

/// The router can be one for IPv6 only.
#[test]
fn a_default_route_of_either_kind_counts_for_the_interface() {
    let mut network = wifi("192.168.1.35");
    network.ips[0].route = None;
    network.ips.push(HostIp {
        route: Some(0),
        ..host("fd00::35", "en0", Kind::WiFi)
    });
    let a = judged(&network, &[], Some("192.168.1.20:19072"), None);
    assert!(a.ips[0].default_route);
    assert_eq!(a.state, AddressState::Lost);
}

#[test]
fn nothing_is_claimed_about_an_address_that_nobody_can_check_here() {
    let network = wifi("192.168.1.35");
    for used in ["203.0.113.9:443", "100.101.102.103:19072", "[2001:db8::7]"] {
        let a = judged(&network, &[], Some(used), None);
        assert_eq!(found(&a), Found::Unknown, "{used}");
        assert_eq!(a.state, AddressState::MayChange, "{used}");
        assert_eq!(a.moved(), None, "{used}");
    }
}

#[test]
fn without_a_network_nothing_is_lost() {
    let a = judged(&Network::default(), &[], Some("192.168.1.20:19072"), None);
    assert_eq!(a.state, AddressState::MayChange);
    assert_eq!(found(&a), Found::Unknown);
    assert_eq!((a.best(), a.moved()), (None, None));
    // A VPN alone is no place where the Supernote finds this Mac.
    let vpn = Network {
        ips: vec![host("10.8.0.2", "utun4", Kind::Vpn)],
        ..Network::default()
    };
    let a = judged(&vpn, &[], Some("192.168.1.20:19072"), None);
    assert_eq!(a.state, AddressState::MayChange);
}

/// `listen` names an address that this Mac does not have now.
#[test]
fn an_address_that_no_interface_has_is_not_where_the_mac_is_now() {
    let network = wifi("192.168.1.35");
    let listen = ["192.168.1.20:19072".parse().unwrap()];
    let reached = notedown_address::reached(&listen, &network);
    let a = judge(
        &network,
        reached,
        Vec::new(),
        Some("192.168.1.20:19072"),
        None,
        &[],
    );
    assert_eq!(a.ips[0].interface, "");
    assert_eq!((a.state, a.moved()), (AddressState::MayChange, None));
}

#[test]
fn an_address_of_a_vpn_that_is_used_is_here() {
    let mut network = wifi("192.168.1.20");
    network.ips.push(host("10.8.0.2", "utun4", Kind::Vpn));
    let a = judged(&network, &[], Some("10.8.0.2:19072"), None);
    assert_eq!(found(&a), Found::Here);
}

#[test]
fn a_used_name_is_judged_by_what_the_home_network_says() {
    let network = wifi("192.168.1.35");
    let name = "mac.home.example:19072";
    let case = |names: &[&str], said| {
        let a = judged(&network, names, Some(name), said);
        (found(&a), a.state)
    };
    use AddressState::{Lost, MayChange, Stable};
    assert_eq!(case(&["mac.home.example"], None), (Found::Here, Stable));
    let mine = Known::As(vec![ip("192.168.1.35")]);
    assert_eq!(case(&[], Some(mine)), (Found::Here, Stable));
    let other = Known::As(vec![ip("192.168.1.20")]);
    assert_eq!(case(&[], Some(other)), (Found::Gone, Lost));
    assert_eq!(case(&[], Some(Known::No)), (Found::Gone, Lost));
    // Not a home address: something forwards it.
    let far = Known::As(vec![ip("203.0.113.9")]);
    assert_eq!(case(&[], Some(far)), (Found::Unknown, MayChange));
    for said in [None, Some(Known::Unclear), Some(Known::Silent)] {
        assert_eq!(case(&[], said), (Found::Unknown, MayChange));
    }
    let a = judged(&network, &[], Some(name), Some(Known::No));
    assert_eq!(a.moved(), moved("mac.home.example", "192.168.1.35"));
}

/// In another network its DNS server knows nothing about the names at home.
#[test]
fn a_name_of_another_network_is_not_lost() {
    let a = judged(
        &wifi("192.168.1.35"),
        &[],
        Some("mac.other.example:19072"),
        Some(Known::No),
    );
    assert_eq!(found(&a), Found::Unknown);
}

#[test]
fn a_host_is_split_from_its_port() {
    for (text, host, port) in [
        ("192.168.1.20:19072", "192.168.1.20", Some(19072)),
        ("192.168.1.20", "192.168.1.20", None),
        ("mac.home.example:80", "mac.home.example", Some(80)),
        ("mac.home.example", "mac.home.example", None),
        ("[fd00::20]:19072", "fd00::20", Some(19072)),
        ("[fd00::20]", "fd00::20", None),
    ] {
        assert_eq!(split_host(text), (host.to_owned(), port), "{text}");
    }
}

/// A made-up network that notes what it is asked.
#[derive(Clone)]
pub(crate) struct Fake(pub(crate) Arc<Mutex<World>>);

#[derive(Default)]
pub(crate) struct World {
    pub(crate) network: Network,
    names: Vec<String>,
    pub(crate) names_asked: usize,
    resolved: Vec<String>,
    /// The last one was a question for an IPv6 address.
    resolved_v6: bool,
    /// How often somebody looked at the network.
    pub(crate) looks: usize,
    /// The clock, else the real one.
    pub(crate) now_ms: Option<u64>,
    changed: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Each question for the names waits for one word of this.
    slow: Option<Receiver<()>>,
}

impl Fake {
    pub(crate) fn at(network: Network) -> Self {
        Self(Arc::new(Mutex::new(World {
            network,
            ..World::default()
        })))
    }
}

impl Look for Fake {
    type Watch = ();

    fn watch(&self, changed: impl Fn() + Send + Sync + 'static) {
        self.0.lock().unwrap().changed = Some(Arc::new(changed));
    }

    fn network(&self) -> Network {
        let mut world = self.0.lock().unwrap();
        world.looks += 1;
        world.network.clone()
    }

    fn now_ms(&self) -> u64 {
        let now = self.0.lock().unwrap().now_ms;
        now.unwrap_or_else(|| crate::supervisor::system_clock()())
    }

    fn names(&self, _: &Network, _: &[IpAddr]) -> Vec<String> {
        let slow = self.0.lock().unwrap().slow.take();
        if let Some(slow) = slow {
            // Not for ever: a test that fails joins this thread.
            let _ = slow.recv_timeout(Duration::from_secs(20));
            self.0.lock().unwrap().slow = Some(slow);
        }
        let mut world = self.0.lock().unwrap();
        world.names_asked += 1;
        world.names.clone()
    }

    fn resolve(&self, _: &Network, name: &str, v6: bool) -> Known<IpAddr> {
        let mut world = self.0.lock().unwrap();
        world.resolved.push(name.to_owned());
        world.resolved_v6 = v6;
        Known::No
    }
}

struct Following {
    world: Fake,
    shared: Arc<Shared>,
    inputs: Arc<Mutex<Inputs>>,
    ended: Arc<AtomicBool>,
    told: Receiver<Addresses>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Following {
    fn new(network: Network, names: &[&str], used: Option<&str>) -> Self {
        Self::slow(network, names, used, None)
    }

    fn slow(
        network: Network,
        names: &[&str],
        used: Option<&str>,
        slow: Option<Receiver<()>>,
    ) -> Self {
        let world = World {
            network,
            names: names.iter().map(|n| (*n).to_owned()).collect(),
            slow,
            ..World::default()
        };
        let inputs = Inputs {
            listen: Some(everywhere()),
            used: used.map(str::to_owned),
            seen_ms: None,
            no_supernote: false,
        };
        Self::with(world, inputs)
    }

    fn with(world: World, inputs: Inputs) -> Self {
        let world = Fake(Arc::new(Mutex::new(world)));
        let shared = Arc::new(Shared::new(Arc::default()));
        let inputs = Arc::new(Mutex::new(inputs));
        let ended = Arc::new(AtomicBool::new(false));
        let (tell, told): (Sender<Addresses>, _) = mpsc::channel();
        let thread = {
            let (world, shared) = (world.clone(), shared.clone());
            let (inputs, ended) = (inputs.clone(), ended.clone());
            std::thread::spawn(move || {
                follow(
                    &shared,
                    &world,
                    || ended.load(Ordering::SeqCst),
                    || inputs.lock().unwrap().clone(),
                    |a| {
                        let _ = tell.send(a.clone());
                    },
                );
            })
        };
        Self {
            world,
            shared,
            inputs,
            ended,
            told,
            thread: Some(thread),
        }
    }

    fn next(&self) -> Addresses {
        self.told.recv_timeout(Duration::from_secs(20)).unwrap()
    }

    /// The next one of a look that is through.
    fn settled(&self) -> Addresses {
        loop {
            let a = self.next();
            if !a.looking {
                return a;
            }
        }
    }

    fn sleeps(&self) {
        assert!(wait_until(|| self.shared.wake.sleeps() == Some(None)));
    }

    fn change(&self, change: impl FnOnce(&mut World)) {
        let changed = {
            let mut world = self.world.0.lock().unwrap();
            change(&mut world);
            world.changed.clone().unwrap()
        };
        changed();
    }

    fn asked(&self) -> usize {
        self.world.0.lock().unwrap().names_asked
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::SeqCst);
        self.shared.wake.wake();
        let ended = self.thread.take().unwrap().join();
        assert!(ended.is_ok() || std::thread::panicking());
    }
}

#[test]
fn the_ip_addresses_come_at_once_and_the_name_later() {
    let (go, slow) = mpsc::channel();
    let f = Following::slow(
        wifi("192.168.1.20"),
        &["mac.home.example"],
        None,
        Some(slow),
    );
    let first = f.next();
    assert!(first.looking && first.names.is_empty());
    assert_eq!(first.best().as_deref(), Some("http://192.168.1.20:19072"));
    go.send(()).unwrap();
    let then = f.next();
    assert!(!then.looking);
    assert_eq!(then.names, ["mac.home.example"]);
    assert_eq!(f.shared.last(), Some(then));
}

#[test]
fn a_change_of_the_network_is_told_and_no_time_ends_the_sleep() {
    let f = Following::new(
        wifi("192.168.1.20"),
        &["mac.home.example"],
        Some("192.168.1.20:19072"),
    );
    assert_eq!(f.settled().state, AddressState::MayChange);
    f.sleeps();
    f.change(|w| {
        w.network = wifi("192.168.1.35");
        w.names.clear();
    });
    // The old name does not go with the new address, also not while the look runs.
    let first = f.next();
    assert_eq!(first.state, AddressState::Lost);
    assert!(first.names.is_empty() && first.looking);
    assert!(!f.settled().looking);
    f.sleeps();
    assert_eq!(f.asked(), 2);
}

#[test]
fn a_wake_without_news_asks_nobody_and_tells_nothing() {
    let f = Following::new(wifi("192.168.1.20"), &["mac.home.example"], None);
    f.settled();
    f.sleeps();
    f.shared.wake.wake();
    f.sleeps();
    assert_eq!(f.asked(), 1);
    assert!(f.told.try_recv().is_err());
}

/// The router may know the name of this Mac later than its address.
#[test]
fn a_look_that_is_asked_for_asks_the_network_again() {
    let f = Following::new(wifi("192.168.1.20"), &[], None);
    f.settled();
    f.sleeps();
    f.world.0.lock().unwrap().names = vec!["mac.home.example".into()];
    f.shared.look_again()();
    assert_eq!(f.settled().names, ["mac.home.example"]);
    assert_eq!(f.asked(), 2);
}

#[test]
fn another_host_of_the_supernote_is_judged_without_a_new_question_for_the_names() {
    let f = Following::new(wifi("192.168.1.35"), &[], None);
    f.settled();
    f.sleeps();
    f.inputs.lock().unwrap().used = Some("192.168.1.20:19072".into());
    f.shared.wake.wake();
    assert_eq!(f.settled().state, AddressState::Lost);
    f.inputs.lock().unwrap().used = Some("mac.home.example:19072".into());
    f.shared.wake.wake();
    let a = f.settled();
    assert_eq!((found(&a), a.state), (Found::Gone, AddressState::Lost));
    f.sleeps();
    assert_eq!(f.asked(), 1);
    f.shared.wake.wake();
    f.sleeps();
    let world = f.world.0.lock().unwrap();
    assert_eq!(world.resolved, ["mac.home.example"], "asked once");
}

/// A name that is no name in a DNS is asked of nobody, and neither is one that is known.
#[test]
fn only_a_real_name_is_asked_for() {
    for used in ["mac.local:19072", "mac:19072", "mac.home.example:19072"] {
        let f = Following::new(wifi("192.168.1.20"), &["mac.home.example"], Some(used));
        f.settled();
        f.sleeps();
        assert!(f.world.0.lock().unwrap().resolved.is_empty(), "{used}");
    }
}

#[test]
fn a_server_on_another_machine_has_no_address_here_and_nobody_is_asked() {
    let f = Following::new(wifi("192.168.1.20"), &["mac.home.example"], None);
    f.settled();
    f.inputs.lock().unwrap().listen = None;
    f.shared.wake.wake();
    assert_eq!(f.next(), Addresses::default());
    f.sleeps();
    f.shared.look_again()();
    f.sleeps();
    assert_eq!(f.asked(), 1);
    // And back.
    f.inputs.lock().unwrap().listen = Some(everywhere());
    f.shared.wake.wake();
    assert_eq!(f.settled().names, ["mac.home.example"]);
}

#[test]
fn a_server_for_this_mac_alone_asks_nobody() {
    let f = Following::new(wifi("192.168.1.20"), &["mac.home.example"], None);
    f.settled();
    f.inputs.lock().unwrap().listen = Some(vec!["127.0.0.1:19072".parse().unwrap()]);
    f.shared.wake.wake();
    let a = f.settled();
    assert!(a.urls().is_empty());
    f.sleeps();
    assert_eq!(f.asked(), 1);
}

/// Such as an interface that comes and goes without an address for the Supernote.
#[test]
fn a_network_event_without_a_change_asks_nobody_and_tells_nothing() {
    let f = Following::new(wifi("192.168.1.35"), &[], Some("mac.home.example:19072"));
    f.settled();
    f.sleeps();
    f.change(|_| ());
    f.sleeps();
    assert_eq!(f.asked(), 1);
    assert_eq!(f.world.0.lock().unwrap().resolved.len(), 1);
    assert!(f.told.try_recv().is_err());
    // Another DNS server can know other names, also at the same address.
    f.change(|w| {
        w.network.servers = vec!["192.168.1.2:53".parse().unwrap()];
        w.names = vec!["mac.home.example".into()];
    });
    assert_eq!(f.settled().names, ["mac.home.example"]);
    f.sleeps();
    assert_eq!(f.asked(), 2);
}

/// What was known stays while the same network is asked again.
#[test]
fn nothing_blinks_while_the_network_is_asked_again() {
    let (go, slow) = mpsc::channel();
    let used = Some("mac.home.example:19072");
    let f = Following::slow(
        wifi("192.168.1.35"),
        &["other.home.example"],
        used,
        Some(slow),
    );
    go.send(()).unwrap();
    let before = f.settled();
    assert_eq!(before.state, AddressState::Lost);
    assert_eq!(before.names, ["other.home.example"]);
    f.sleeps();
    f.shared.look_again()();
    let during = f.next();
    let want = Addresses {
        looking: true,
        ..before.clone()
    };
    assert_eq!(during, want);
    go.send(()).unwrap();
    assert_eq!(f.next(), before);
}

/// The names belong to the addresses at which the server answers.
#[test]
fn another_listen_address_asks_for_the_names_again() {
    let mut network = wifi("192.168.1.20");
    network.ips.push(HostIp {
        ip: ip("192.168.2.5"),
        ..host("192.168.1.20", "en5", Kind::WiFi)
    });
    let f = Following::new(network, &["mac.home.example"], None);
    f.settled();
    f.sleeps();
    f.world.0.lock().unwrap().names.clear();
    f.inputs.lock().unwrap().listen = Some(vec!["192.168.2.5:19072".parse().unwrap()]);
    f.shared.wake.wake();
    let first = f.next();
    assert!(first.looking && first.names.is_empty());
    assert!(f.settled().names.is_empty());
    assert_eq!(f.asked(), 2);
    // Two ports: no name, as nobody knows which one is right for it.
    f.sleeps();
    f.world.0.lock().unwrap().names = vec!["mac.home.example".into()];
    let two = ["192.168.1.20:80", "192.168.2.5:19072"].map(|a| a.parse().unwrap());
    f.inputs.lock().unwrap().listen = Some(two.to_vec());
    f.shared.wake.wake();
    let a = f.settled();
    assert_eq!(
        a.urls(),
        ["http://192.168.1.20:80", "http://192.168.2.5:19072"]
    );
    f.sleeps();
    assert_eq!(f.asked(), 2);
}

#[test]
fn a_used_name_is_asked_for_with_the_kind_of_address_that_this_mac_has() {
    for (at, v6) in [("192.168.1.35", false), ("fd00::35", true)] {
        let f = Following::new(wifi(at), &[], Some("mac.home.example:19072"));
        f.inputs.lock().unwrap().listen = Some(vec!["[::]:19072".parse().unwrap()]);
        f.shared.wake.wake();
        assert!(wait_until(|| {
            let world = f.world.0.lock().unwrap();
            !world.resolved.is_empty() && world.resolved_v6 == v6
        }));
    }
}

/// The Mac leaves home while the app runs, and comes back.
#[test]
fn a_home_address_is_known_after_the_network_is_gone() {
    let used = Some("192.168.1.20:19072");
    let f = Following::new(wifi("192.168.1.20"), &[], used);
    assert_eq!(f.settled().state, AddressState::MayChange);
    f.sleeps();
    f.change(|w| w.network = Network::default());
    assert_eq!(f.settled().state, AddressState::MayChange);
    f.sleeps();
    f.change(|w| w.network = wifi("10.1.1.7"));
    let away = f.settled();
    assert_eq!(away.state, AddressState::Lost);
    assert!(!away.used.unwrap().same_network);
    f.sleeps();
    f.change(|w| w.network = wifi("192.168.1.20"));
    assert_eq!(f.settled().used.unwrap().found, Found::Here);
}

/// The address of a VPN, or of virtual machines, was never one at home.
#[test]
fn an_address_that_was_not_at_home_is_unknown_after_it_is_gone() {
    for (at, name, kind) in [
        ("10.8.0.2", "utun4", Kind::Vpn),
        ("172.17.0.1", "docker0", Kind::Container),
        ("192.168.56.1", "en9", Kind::Cable),
    ] {
        let mut both = wifi("192.168.1.20");
        both.ips.push(host(at, name, kind));
        let used = format!("{at}:19072");
        let f = Following::new(both, &[], Some(&used));
        assert_eq!(f.settled().used.unwrap().found, Found::Here, "{at}");
        f.sleeps();
        f.change(|w| w.network = wifi("192.168.1.20"));
        let a = f.settled();
        assert_eq!(a.state, AddressState::MayChange, "{at}");
        assert_eq!(a.used.unwrap().found, Found::Unknown, "{at}");
    }
}

/// Only the same servers can be expected to say the same again.
#[test]
fn old_names_do_not_stay_with_other_dns_servers_or_domains() {
    let f = Following::new(wifi("192.168.1.35"), &["mac.home.example"], None);
    f.settled();
    f.sleeps();
    let first_after = |change: &dyn Fn(&mut Network)| {
        f.change(|w| change(&mut w.network));
        let first = f.next();
        assert!(first.looking);
        assert_eq!(f.settled().names, ["mac.home.example"]);
        f.sleeps();
        first.names
    };
    let server = |n: &mut Network| n.servers = vec!["192.168.1.2:53".parse().unwrap()];
    assert!(first_after(&server).is_empty());
    let domain = |n: &mut Network| n.domains = vec!["other.example".into()];
    assert!(first_after(&domain).is_empty());
    // A VPN that comes up is a change too, but the names of home stay in sight.
    let vpn = |n: &mut Network| n.ips.push(host("10.8.0.2", "utun4", Kind::Vpn));
    assert_eq!(first_after(&vpn), ["mac.home.example"]);
    assert_eq!(f.asked(), 4);
}

#[test]
fn what_is_known_of_one_name_says_nothing_about_another() {
    let used = Some("mac.home.example:19072");
    let f = Following::new(wifi("192.168.1.35"), &[], used);
    assert_eq!(f.settled().state, AddressState::Lost);
    f.sleeps();
    f.inputs.lock().unwrap().used = Some("other.home.example:19072".into());
    f.shared.look_again()();
    let first = f.next();
    assert!(first.looking);
    assert_eq!(first.used.unwrap().found, Found::Unknown);
}

#[test]
fn only_the_last_addresses_at_home_are_kept() {
    let mut seen = Vec::new();
    for i in 0..=MAX_SEEN {
        remember(&mut seen, &wifi(&format!("192.168.1.{}", i + 1)));
    }
    assert_eq!(seen.len(), MAX_SEEN);
    assert_eq!(seen[0], ip("192.168.1.2"));
}

/// The IP addresses are the same, so only the port tells that the old name is wrong.
#[test]
fn a_name_does_not_stay_with_the_port_of_before() {
    let mut network = wifi("192.168.1.20");
    network.ips.push(host("192.168.2.5", "en5", Kind::WiFi));
    let f = Following::new(network, &["mac.home.example"], None);
    let listen = |at: [&str; 2]| {
        f.sleeps();
        let at = at.map(|a| a.parse().unwrap()).to_vec();
        f.inputs.lock().unwrap().listen = Some(at);
        f.shared.wake.wake();
        f.settled()
    };
    assert_eq!(f.settled().names, ["mac.home.example"]);
    let two = listen(["192.168.1.20:80", "192.168.2.5:19072"]);
    assert_eq!(two.names, [""; 0]);
    let one = listen(["192.168.1.20:80", "192.168.2.5:80"]);
    assert_eq!(one.best().as_deref(), Some("http://mac.home.example:80"));
}

/// The Supernote finds the Mac, but not the server. Then both are whole addresses.
#[test]
fn another_port_is_another_place() {
    let network = wifi("192.168.1.20");
    let said = |used, names: &[&str], network: &Network| judged(network, names, Some(used), None);
    let a = said("192.168.1.20:8080", &[], &network);
    let (old, new) = ("http://192.168.1.20:8080", "http://192.168.1.20:19072");
    assert_eq!((found(&a), a.moved()), (Found::Here, moved(old, new)));
    assert_eq!(a.state, AddressState::Lost);
    let a = said("mac.home.example:8080", &["mac.home.example"], &network);
    let name = "http://mac.home.example";
    let both = moved(&format!("{name}:8080"), &format!("{name}:19072"));
    assert_eq!((a.moved(), a.state), (both, AddressState::Lost));
    let a = said("192.168.1.20:8080", &[], &wifi("192.168.1.35"));
    assert_eq!(a.moved(), moved(old, "http://192.168.1.35:19072"));
    // Without a port nobody knows it, and a proxy can have its own.
    assert_eq!(said("192.168.1.20", &[], &network).moved(), None);
    assert_eq!(said("203.0.113.9:443", &[], &network).moved(), None);
    // In no network with a router there is no new place.
    let mut alone = network;
    alone.ips[0].route = None;
    assert_eq!(said("192.168.1.20:8080", &[], &alone).moved(), None);
}

/// The server can have more than one port.
#[test]
fn a_port_that_the_server_has_too_is_no_other_place() {
    let network = wifi("192.168.1.20");
    let listen = ["0.0.0.0:19072", "0.0.0.0:8080"].map(|at| at.parse().unwrap());
    let reached = notedown_address::reached(&listen, &network);
    let used = Some("192.168.1.20:8080");
    let a = judge(&network, reached, Vec::new(), used, None, &[]);
    assert_eq!(a.moved(), None);
}

#[test]
fn it_says_that_only_this_mac_gets_to_the_server_and_that_no_supernote_is_there() {
    let rig = Following::new(wifi("192.168.1.20"), &[], None);
    let first = rig.settled();
    assert_eq!((first.only_here, first.no_supernote), (false, false));
    let change = |to: fn(&mut Inputs)| {
        to(&mut rig.inputs.lock().unwrap());
        rig.shared.wake.wake();
        rig.settled()
    };
    assert!(change(|inputs| inputs.no_supernote = true).no_supernote);
    let local = change(|inputs| {
        inputs.listen = Some(vec!["127.0.0.1:19072".parse().unwrap()]);
    });
    assert!(local.only_here && local.ips.is_empty());
    let both = change(|inputs| {
        let listen = ["127.0.0.1:19072", "192.168.1.20:19072"];
        inputs.listen = Some(listen.map(|at| at.parse().unwrap()).to_vec());
    });
    assert!(!both.only_here);
    // Nothing is known of a server that listens nowhere.
    assert!(!change(|inputs| inputs.listen = Some(Vec::new())).only_here);
}

// A sync that ended since then proves that the address works.

const T: u64 = 1_800_000_000_000;

impl Following {
    /// A Supernote that synced long ago, and a Mac at 192.168.1.35 since `T`.
    fn since(used: &str) -> Self {
        let world = World {
            network: wifi("192.168.1.35"),
            now_ms: Some(T),
            ..World::default()
        };
        let inputs = Inputs {
            listen: Some(everywhere()),
            used: Some(used.to_owned()),
            seen_ms: Some(T - 1),
            no_supernote: false,
        };
        Self::with(world, inputs)
    }

    /// What a look says at `now` when the Supernote synced at `seen`.
    fn synced(&self, seen: u64, now: u64) -> Addresses {
        self.sleeps();
        self.world.0.lock().unwrap().now_ms = Some(now);
        self.inputs.lock().unwrap().seen_ms = Some(seen);
        self.shared.wake.wake();
        self.sleeps();
        self.shared.last().unwrap()
    }
}

/// A name that the router knew too late, a proxy on another machine, and a port that is passed on.
#[test]
fn a_sync_after_the_change_proves_the_address() {
    let cases = [
        "mac.home.example:19072",
        "192.168.1.2:19072",
        "192.168.1.35:80",
        "192.168.1.35:8080",
    ];
    for used in cases {
        let f = Following::since(used);
        assert!(f.settled().moved().is_some(), "{used}");
        let a = f.synced(T - 1, T + 60);
        assert_eq!(
            a.state,
            AddressState::Lost,
            "a sync before the change: {used}"
        );
        // One that ended in the same moment can have been before it.
        assert!(f.synced(T, T + 60).moved().is_some(), "{used}");
        let a = f.synced(T + 50, T + 60);
        assert_eq!((found(&a), a.moved()), (Found::Works, None), "{used}");
        assert_ne!(a.state, AddressState::Lost, "{used}");
        // It stays so, also when the network is asked again, and nobody was asked for it.
        assert_eq!(f.asked(), 1);
        f.shared.look_again()();
        assert_eq!(found(&f.settled()), Found::Works, "{used}");
    }
}

/// A login counts as well: the poller gives the newer one of both.
#[test]
fn another_change_needs_another_proof() {
    let f = Following::since("192.168.1.2:19072");
    assert_eq!(found(&f.synced(T + 50, T + 60)), Found::Works);
    let to = |network: Network, now: u64| {
        f.sleeps();
        f.change(|w| {
            w.network = network;
            w.now_ms = Some(now);
        });
        f.sleeps();
        f.shared.last().unwrap()
    };
    // Without a network for a while nothing is another one.
    assert_eq!(to(Network::default(), T + 70).moved(), None);
    assert_eq!(found(&to(wifi("192.168.1.35"), T + 80)), Found::Works);
    // The proxy may still pass it on to the old address.
    assert!(to(wifi("192.168.1.36"), T + 90).moved().is_some());
    assert_eq!(found(&f.synced(T + 95, T + 99)), Found::Works);
    // The Supernote was right in between, so an old proof does not count any more.
    assert_eq!(found(&to(wifi("192.168.1.2"), T + 100)), Found::Here);
    f.synced(T + 105, T + 110);
    assert!(to(wifi("192.168.1.36"), T + 120).moved().is_some());
}

/// A VPN that comes or goes changes nothing for the Supernote.
#[test]
fn a_vpn_takes_no_proof_away() {
    let f = Following::since("192.168.1.2:19072");
    f.synced(T + 50, T + 60);
    f.change(|w| w.network.ips.push(host("10.8.0.2", "utun4", Kind::Vpn)));
    f.sleeps();
    let last = f.shared.last().unwrap();
    assert_eq!((last.ips.len(), found(&last)), (2, Found::Works));
}

/// The user or macOS can put the clock back.
#[test]
fn a_clock_that_jumps_back_keeps_no_hint_for_long() {
    let f = Following::since("192.168.1.2:19072");
    f.settled();
    // A sync of a time that is still to come proves nothing.
    assert!(f.synced(T - 10, T - 1000).moved().is_some());
    assert_eq!(found(&f.synced(T - 900, T - 800)), Found::Works);
}
