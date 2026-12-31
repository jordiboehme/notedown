//! What macOS says about its networks: the dynamic store of SystemConfiguration, where `scutil`
//! reads too. Reading needs no permission and sends nothing.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;

use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2_core_foundation::{CFArray, CFDictionary, CFRetained, CFString, CFType};
use objc2_system_configuration::{
    SCDynamicStore, SCDynamicStoreContext, SCNetworkInterface, kSCNetworkInterfaceTypeEthernet,
    kSCNetworkInterfaceTypeIEEE80211,
};

use crate::{Found, Kind, Routes};

/// The place of a default route that is in no order: after all others.
const NO_ORDER: u32 = 1000;

/// One of the services in the store, such as "Wi-Fi": what the network told it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Service {
    id: String,
    interface: String,
    /// The address of the router.
    router_v4: Option<String>,
    router_v6: bool,
    dns: Vec<String>,
    domains: Vec<String>,
}

pub(crate) fn found() -> Found {
    let kinds = interface_kinds();
    let Some(store) = open(None, std::ptr::null_mut()) else {
        return Found {
            ips: crate::interfaces(|name| (kinds.get(name).copied(), Routes::default())),
            ..Found::default()
        };
    };
    let global = |family: &str| dictionary(&store, &format!("State:/Network/Global/{family}"));
    let primary = |family: &str| global(family).and_then(|d| text(&d, "PrimaryInterface"));
    let order = dictionary(&store, "Setup:/Network/Global/IPv4")
        .map(|d| texts(&d, "ServiceOrder"))
        .unwrap_or_default();
    let services = in_order(services(&store), &order);
    let routes = routes(
        &services,
        primary("IPv4").as_deref(),
        primary("IPv6").as_deref(),
    );
    let used = global("DNS").map(|d| texts(&d, "ServerAddresses"));
    let (dns, domains) = dns_and_domains(&services, &used.unwrap_or_default());
    Found {
        ips: crate::interfaces(|name| {
            let routes = routes.get(name).copied().unwrap_or_default();
            (kinds.get(name).copied(), routes)
        }),
        dns,
        domains,
        host_name: SCDynamicStore::local_host_name(Some(&store)).map(|n| n.to_string()),
    }
}

/// A DNS server or a domain, with its interface.
type Named = (Option<String>, String);

/// The DNS servers that may be asked ([`in_use`]) and the domains of all networks.
fn dns_and_domains(services: &[Service], used: &[String]) -> (Vec<Named>, Vec<Named>) {
    let all = |list: fn(&Service) -> &Vec<String>| -> Vec<Named> {
        let one = |s: &Service| -> Vec<Named> {
            let named = |t: &String| (Some(s.interface.clone()), t.clone());
            list(s).iter().map(named).collect()
        };
        services.iter().flat_map(one).collect()
    };
    (in_use(used, &all(|s| &s.dns)), all(|s| &s.domains))
}

/// The DNS servers that may be asked, each with its interface: only those that this Mac uses
/// itself (`used`). `given` are the ones that each network gave out, with their interface.
///
/// macOS lets an app ask its own DNS server. For another one in the local network it shows the
/// question for the Local Network permission, and already the choice of the way to it does
/// (Apple's TN3179). So with a DNS server of the user or of a VPN the one of the router is not
/// asked, and this Mac has no name.
fn in_use(used: &[String], given: &[Named]) -> Vec<Named> {
    let bare = |server: &str| server.split('%').next().unwrap_or_default().to_owned();
    let interface = |server: &String| {
        let mut given = given.iter();
        let found = given.find(|(_, g)| bare(g) == bare(server));
        found.and_then(|(interface, _)| interface.clone())
    };
    used.iter().map(|s| (interface(s), s.clone())).collect()
}

/// The services in the order of the user (`order`, their ids), others last.
fn in_order(mut services: Vec<Service>, order: &[String]) -> Vec<Service> {
    let place = |s: &Service| order.iter().position(|id| *id == s.id);
    services.sort_by_cached_key(|s| (place(s).unwrap_or(usize::MAX), s.id.clone()));
    services
}

/// The places of the default routes. The interface in use (`v4`, `v6`) is the first; after it
/// the others that have a router, in the order of `services`. So the home network keeps its place
/// before the others while a VPN is in use.
fn routes(services: &[Service], v4: Option<&str>, v6: Option<&str>) -> HashMap<String, Routes> {
    let mut routes: HashMap<String, Routes> = HashMap::new();
    if let Some(name) = v4 {
        routes.entry(name.to_owned()).or_default().v4 = Some(0);
    }
    if let Some(name) = v6 {
        routes.entry(name.to_owned()).or_default().v6 = Some(0);
    }
    for (place, service) in (1..NO_ORDER).zip(services) {
        let of = routes.entry(service.interface.clone()).or_default();
        if let Some(router) = &service.router_v4 {
            of.v4.get_or_insert(place);
            of.router = of.router.or(router.parse().ok());
        }
        if service.router_v6 {
            of.v6.get_or_insert(place);
        }
    }
    routes
}

/// What each network told this Mac. Its DNS servers are the ones that the router gave out, not
/// the ones that the user typed into System Settings.
fn services(store: &SCDynamicStore) -> Vec<Service> {
    const ALL: &str = "State:/Network/Service/";
    let pattern = CFString::from_str(&format!("{ALL}[^/]+/(IPv4|IPv6|DNS)"));
    let Some(keys) = SCDynamicStore::key_list(Some(store), &pattern) else {
        return Vec::new();
    };
    let mut services: HashMap<String, Service> = HashMap::new();
    for key in strings(&keys) {
        let Some((id, what)) = key.strip_prefix(ALL).and_then(|k| k.split_once('/')) else {
            continue;
        };
        let Some(d) = dictionary(store, &key) else {
            continue;
        };
        let service = services.entry(id.to_owned()).or_default();
        service.id = id.to_owned();
        if let Some(name) = text(&d, "InterfaceName") {
            service.interface = name;
        }
        match what {
            "IPv4" => service.router_v4 = text(&d, "Router"),
            "IPv6" => service.router_v6 = text(&d, "Router").is_some(),
            _ => {
                service.dns = texts(&d, "ServerAddresses");
                service.domains = text(&d, "DomainName").into_iter().collect();
                service.domains.extend(texts(&d, "SearchDomains"));
            }
        }
    }
    services.into_values().collect()
}

/// The interfaces that are Wi-Fi or a cable.
fn interface_kinds() -> HashMap<String, Kind> {
    // SAFETY: two constants of the framework.
    let (wifi, cable) = unsafe {
        (
            kSCNetworkInterfaceTypeIEEE80211.to_string(),
            kSCNetworkInterfaceTypeEthernet.to_string(),
        )
    };
    let all = SCNetworkInterface::all();
    let mut kinds = HashMap::new();
    for interface in objects(&all) {
        let Some(interface) = interface.downcast_ref::<SCNetworkInterface>() else {
            continue;
        };
        let kind = match interface.interface_type().map(|t| t.to_string()) {
            Some(t) if t == wifi => Kind::WiFi,
            Some(t) if t == cable => Kind::Cable,
            _ => continue,
        };
        if let Some(name) = interface.bsd_name() {
            kinds.insert(name.to_string(), kind);
        }
    }
    kinds
}

fn open(
    callback: objc2_system_configuration::SCDynamicStoreCallBack,
    context: *mut SCDynamicStoreContext,
) -> Option<CFRetained<SCDynamicStore>> {
    let name = CFString::from_static_str("notedown");
    // SAFETY: `callback` and `context` are both empty, or those of `watch`, which match.
    unsafe { SCDynamicStore::new(None, &name, callback, context) }
}

type Dictionary = CFRetained<CFDictionary<CFString, CFType>>;

/// The dictionary under `key` of the store.
fn dictionary(store: &SCDynamicStore, key: &str) -> Option<Dictionary> {
    let value = SCDynamicStore::value(Some(store), &CFString::from_str(key))?;
    let any = value.downcast::<CFDictionary>().ok()?;
    // SAFETY: the keys of a property list are strings, and its values are CoreFoundation objects,
    // whose type is looked at before they are used.
    Some(unsafe { CFRetained::cast_unchecked(any) })
}

fn text(d: &Dictionary, key: &str) -> Option<String> {
    let value = d.get(&CFString::from_str(key))?;
    value.downcast_ref::<CFString>().map(ToString::to_string)
}

fn texts(d: &Dictionary, key: &str) -> Vec<String> {
    d.get(&CFString::from_str(key))
        .and_then(|value| value.downcast::<CFArray>().ok())
        .map(|list| strings(&list))
        .unwrap_or_default()
}

fn strings(list: &CFRetained<CFArray>) -> Vec<String> {
    let text = |o: &CFRetained<CFType>| o.downcast_ref::<CFString>().map(ToString::to_string);
    objects(list).iter().filter_map(text).collect()
}

fn objects(list: &CFRetained<CFArray>) -> Vec<CFRetained<CFType>> {
    // SAFETY: SystemConfiguration puts only CoreFoundation objects into its lists.
    let list: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(list.clone()) };
    list.to_vec()
}

/// The keys of the store that change with the address of this Mac or with its name.
const WATCHED: [&str; 4] = [
    "State:/Network/Global/(IPv4|IPv6|DNS)",
    "State:/Network/Interface/[^/]+/IPv[46]",
    "State:/Network/Service/[^/]+/(IPv4|IPv6|DNS)",
    "Setup:/Network/HostNames",
];

type Changed = Box<dyn Fn() + Send + Sync>;

/// Tells that the networks changed until it is dropped. It costs nothing while nothing changes:
/// the system calls.
pub struct Watch {
    store: CFRetained<SCDynamicStore>,
    queue: DispatchRetained<DispatchQueue>,
    /// What the system calls. The store points to it, so it goes last.
    _changed: Box<Changed>,
}

/// Calls `changed` whenever an address, a default route, a DNS server or the name of this Mac
/// changed: on a thread of the system, several times for one change. `changed` must not block and
/// must not drop the [`Watch`]. `None` when the system gives no watch.
pub fn watch(changed: impl Fn() + Send + Sync + 'static) -> Option<Watch> {
    let changed: Box<Changed> = Box::new(Box::new(changed));
    let mut context = SCDynamicStoreContext {
        version: 0,
        info: std::ptr::from_ref::<Changed>(&changed).cast_mut().cast(),
        retain: None,
        release: None,
        copyDescription: None,
    };
    let store = open(Some(on_change), &mut context)?;
    let patterns = WATCHED.map(CFString::from_static_str);
    let patterns = CFArray::from_retained_objects(&patterns);
    let queue = DispatchQueue::new("notedown.network", DispatchQueueAttr::SERIAL);
    // SAFETY: the patterns are strings, as asked for. The queue is a serial one of our own, and
    // `Watch` ends the calls before it lets go of what they use.
    let watches = unsafe {
        store.set_notification_keys(None, Some(patterns.as_opaque()))
            && store.set_dispatch_queue(Some(&queue))
    };
    watches.then(|| Watch {
        store,
        queue,
        _changed: changed,
    })
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: no queue is always allowed; it ends the calls.
        unsafe { self.store.set_dispatch_queue(None) };
        // One that runs already ends before this does.
        self.queue.exec_sync(|| {});
    }
}

unsafe extern "C-unwind" fn on_change(
    _: NonNull<SCDynamicStore>,
    _: NonNull<CFArray>,
    changed: *mut c_void,
) {
    // SAFETY: the pointer that `watch` gave to the store: `Watch` keeps it until no call runs.
    let changed = unsafe { &*changed.cast::<Changed>() };
    // A panic must not go through the code of the system.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(changed));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_watch_begins_and_ends_and_lets_go_of_its_callback() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let watch = watch(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        assert!(watch.is_some());
        drop(watch);
        assert_eq!(Arc::strong_count(&calls), 1);
    }

    /// The patterns against the keys that this Mac has now. Loopback is there without a network
    /// too. Only the names of the keys are read.
    #[test]
    fn the_watch_hears_of_each_key_that_matters() {
        let store = open(None, std::ptr::null_mut()).unwrap();
        let keys = |pattern: &str| {
            let list = SCDynamicStore::key_list(Some(&store), &CFString::from_str(pattern));
            let mut keys = list.map(|l| strings(&l)).unwrap_or_default();
            keys.sort();
            keys
        };
        let matters = |key: &String| {
            let parts: Vec<&str> = key.split('/').collect();
            match parts[..] {
                ["State:", "Network", "Global", what]
                | ["State:", "Network", "Service", _, what] => {
                    ["IPv4", "IPv6", "DNS"].contains(&what)
                }
                ["State:", "Network", "Interface", _, what] => ["IPv4", "IPv6"].contains(&what),
                ["Setup:", "Network", "HostNames"] => true,
                _ => false,
            }
        };
        let mut want = keys("(State|Setup):/Network/.*");
        want.retain(matters);
        let mut heard: Vec<String> = WATCHED.iter().flat_map(|p| keys(p)).collect();
        heard.sort();
        // Not the keys themselves: a failed test would print them.
        assert!(heard == want, "{} of {} keys", heard.len(), want.len());
        assert!(!keys(WATCHED[1]).is_empty(), "not even loopback");
    }

    /// With the servers of this Mac. Nobody is asked, and a failed test prints none of them.
    #[test]
    fn what_is_found_has_the_dns_servers_that_this_mac_uses_and_no_other() {
        let store = open(None, std::ptr::null_mut()).unwrap();
        let used = dictionary(&store, "State:/Network/Global/DNS")
            .map(|d| texts(&d, "ServerAddresses"))
            .unwrap_or_default();
        let found: Vec<String> = found().dns.into_iter().map(|(_, server)| server).collect();
        assert!(found == used, "{} of {}", found.len(), used.len());
    }

    #[test]
    fn the_servers_of_a_network_count_only_when_this_mac_uses_them() {
        let mut home = service("a", "en0", true, false);
        home.dns = vec!["192.168.1.1".into(), "192.168.1.2".into()];
        home.domains = vec!["home.example".into()];
        let of_home = |text: &str| (Some("en0".to_owned()), text.to_owned());
        let used = |servers: &[&str]| {
            let servers: Vec<String> = servers.iter().map(|s| (*s).to_owned()).collect();
            dns_and_domains(std::slice::from_ref(&home), &servers)
        };
        let domains = vec![of_home("home.example")];
        assert_eq!(
            used(&["192.168.1.2"]),
            (vec![of_home("192.168.1.2")], domains.clone())
        );
        assert_eq!(used(&[]), (Vec::new(), domains));
    }

    #[test]
    fn only_a_dns_server_that_this_mac_uses_may_be_asked() {
        let of = |name: &str, server: &str| (Some(name.to_owned()), server.to_owned());
        let list =
            |servers: &[&str]| -> Vec<String> { servers.iter().map(|s| (*s).to_owned()).collect() };
        let given = vec![
            of("en0", "192.168.1.1"),
            of("en0", "fe80::1"),
            of("utun4", "10.8.0.1"),
        ];
        // The usual home: the Mac uses what the router gave out.
        assert_eq!(
            in_use(&list(&["192.168.1.1", "fe80::1%en0"]), &given),
            [of("en0", "192.168.1.1"), of("en0", "fe80::1%en0")]
        );
        // The user typed another one into System Settings, or a VPN set its own.
        assert_eq!(
            in_use(&list(&["1.1.1.1"]), &given),
            [(None, "1.1.1.1".to_owned())]
        );
        assert_eq!(
            in_use(&list(&["10.8.0.1"]), &given),
            [of("utun4", "10.8.0.1")]
        );
        assert!(in_use(&[], &given).is_empty());
    }

    fn service(id: &str, interface: &str, v4: bool, v6: bool) -> Service {
        Service {
            id: id.into(),
            interface: interface.into(),
            router_v4: v4.then(|| "192.168.1.1".into()),
            router_v6: v6,
            ..Service::default()
        }
    }

    #[test]
    fn the_home_network_keeps_its_place_while_a_vpn_is_in_use() {
        let services = in_order(
            vec![
                service("vpn", "utun4", true, false),
                service("wifi", "en0", true, true),
                service("bridge", "bridge0", false, false),
                service("cable", "en5", true, false),
            ],
            &["cable".into(), "wifi".into()],
        );
        let names: Vec<&str> = services.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(names, ["cable", "wifi", "bridge", "vpn"]);
        let routes = routes(&services, Some("utun4"), None);
        assert_eq!(routes["utun4"].v4, Some(0));
        assert_eq!(routes["en5"].v4, Some(1));
        assert_eq!(
            routes["en0"],
            Routes {
                v4: Some(2),
                v6: Some(2),
                router: Some([192, 168, 1, 1].into()),
            }
        );
        assert_eq!(routes["bridge0"], Routes::default());
        // What is no address is no router to show.
        let odd = Service {
            router_v4: Some("home".into()),
            ..service("odd", "en7", true, false)
        };
        let routes = super::routes(&[odd], None, None);
        assert_eq!((routes["en7"].v4, routes["en7"].router), (Some(1), None));
    }
}
