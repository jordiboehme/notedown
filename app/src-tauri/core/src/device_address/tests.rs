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
        mac: Some(Mac([0x02, 0, 0, 0, 0, 1])),
        route: None,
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
    let reached = notedown_address::reached(&everywhere(), network);
    let names = names.iter().map(|n| (*n).to_owned()).collect();
    judge(network, reached, names, used, said.as_ref())
}

fn found(a: &Addresses) -> Found {
    a.used.as_ref().unwrap().found
}

#[test]
fn a_name_is_the_best_address_and_the_others_follow() {
    let mut network = wifi("192.168.1.20");
    network.ips.push(host("10.8.0.2", "utun4", Kind::Vpn));
    let a = judged(&network, &["mac.home.example"], None, None);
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
    assert_eq!(a.ips[1].kind, Kind::Vpn);
    assert_eq!(a.lost(), None);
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
    assert_eq!(
        a.lost().as_deref(),
        Some("The Supernote looks for this Mac at 192.168.1.20. It is now at 192.168.1.35.")
    );
}

#[test]
fn an_address_of_another_network_is_lost_but_says_so() {
    let a = judged(&wifi("10.1.1.7"), &[], Some("192.168.1.20:19072"), None);
    assert_eq!(a.state, AddressState::Lost);
    assert!(!a.used.unwrap().same_network);
}

#[test]
fn nothing_is_claimed_about_an_address_that_nobody_can_check_here() {
    let network = wifi("192.168.1.35");
    for used in ["203.0.113.9:443", "100.101.102.103:19072", "[2001:db8::7]"] {
        let a = judged(&network, &[], Some(used), None);
        assert_eq!(found(&a), Found::Unknown, "{used}");
        assert_eq!(a.state, AddressState::MayChange, "{used}");
        assert_eq!(a.lost(), None, "{used}");
    }
}

#[test]
fn without_a_network_nothing_is_lost() {
    let a = judged(&Network::default(), &[], Some("192.168.1.20:19072"), None);
    assert_eq!(a.state, AddressState::MayChange);
    assert_eq!(found(&a), Found::Unknown);
    assert_eq!((a.best(), a.lost()), (None, None));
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
    );
    assert_eq!(a.ips[0].interface, "");
    assert_eq!((a.state, a.lost()), (AddressState::MayChange, None));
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
    assert_eq!(
        a.lost().as_deref(),
        Some("The Supernote looks for this Mac at mac.home.example. It is now at 192.168.1.35.")
    );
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
        self.0.lock().unwrap().network.clone()
    }

    fn names(&self, _: &Network, _: &[IpAddr]) -> Vec<String> {
        let slow = self.0.lock().unwrap().slow.take();
        if let Some(slow) = slow {
            let _ = slow.recv();
            self.0.lock().unwrap().slow = Some(slow);
        }
        let mut world = self.0.lock().unwrap();
        world.names_asked += 1;
        world.names.clone()
    }

    fn resolve(&self, _: &Network, name: &str, _: bool) -> Known<IpAddr> {
        self.0.lock().unwrap().resolved.push(name.to_owned());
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
        let world = Fake(Arc::new(Mutex::new(World {
            network,
            names: names.iter().map(|n| (*n).to_owned()).collect(),
            slow,
            ..World::default()
        })));
        let shared = Arc::new(Shared::new(Arc::default()));
        let inputs = Arc::new(Mutex::new(Inputs {
            listen: Some(everywhere()),
            used: used.map(str::to_owned),
        }));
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
