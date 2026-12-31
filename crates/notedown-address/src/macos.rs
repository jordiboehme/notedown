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
    router_v4: bool,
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
    let of_services = |list: fn(&Service) -> &Vec<String>| {
        let one = |s: &Service| -> Vec<_> {
            let named = |t: &String| (Some(s.interface.clone()), t.clone());
            list(s).iter().map(named).collect()
        };
        services.iter().flat_map(one).collect()
    };
    Found {
        ips: crate::interfaces(|name| {
            let routes = routes.get(name).copied().unwrap_or_default();
            (kinds.get(name).copied(), routes)
        }),
        dns: of_services(|s| &s.dns),
        domains: of_services(|s| &s.domains),
        host_name: SCDynamicStore::local_host_name(Some(&store)).map(|n| n.to_string()),
    }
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
        if service.router_v4 {
            of.v4.get_or_insert(place);
        }
        if service.router_v6 {
            of.v6.get_or_insert(place);
        }
    }
    routes
}

/// What each network told this Mac. The DNS servers are the ones that the router gave out, not
/// the ones that the user typed into System Settings for this Mac: the Supernote asks the same
/// ones.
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
            "IPv4" => service.router_v4 = text(&d, "Router").is_some(),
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
    let patterns = [
        "State:/Network/Global/IPv[46]",
        "State:/Network/Interface/[^/]+/IPv[46]",
        "State:/Network/Service/[^/]+/(IPv4|IPv6|DNS)",
        "Setup:/Network/HostNames",
    ]
    .map(CFString::from_static_str);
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

    fn service(id: &str, interface: &str, v4: bool, v6: bool) -> Service {
        Service {
            id: id.into(),
            interface: interface.into(),
            router_v4: v4,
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
                v6: Some(2)
            }
        );
        assert_eq!(routes["bridge0"], Routes::default());
    }
}
