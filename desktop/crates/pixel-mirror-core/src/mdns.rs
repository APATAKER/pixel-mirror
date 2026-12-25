use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent};
use tokio::task::JoinSet;
use tracing::{debug, warn};

use crate::adb::{format_host_port, AdbManager};
use crate::types::{AdbDeviceEntry, DiscoveredService, DiscoveryResult, ServiceKind};

const SERVICE_TLS_CONNECT: &str = "_adb-tls-connect._tcp.local.";
const SERVICE_TLS_PAIRING: &str = "_adb-tls-pairing._tcp.local.";
const MIN_REFRESH_INTERVAL: Duration = Duration::from_millis(1500);
const SERVICE_CACHE_TTL: Duration = Duration::from_secs(45);
const TCP_PROBE_TIMEOUT: Duration = Duration::from_millis(400);

#[derive(Debug, Clone)]
struct CachedService {
    service: DiscoveredService,
    last_seen: Instant,
}

pub struct MdnsWatcher {
    daemon: Option<ServiceDaemon>,
    services: Arc<RwLock<HashMap<String, CachedService>>>,
    last_refresh: StdMutex<Instant>,
}

impl MdnsWatcher {
    pub fn start() -> Self {
        let services: Arc<RwLock<HashMap<String, CachedService>>> =
            Arc::new(RwLock::new(HashMap::new()));

        let daemon = match ServiceDaemon::new() {
            Ok(d) => Some(d),
            Err(err) => {
                warn!("failed to start mDNS daemon (falling back to adb mdns): {err}");
                None
            }
        };

        if let Some(ref d) = daemon {
            spawn_browser(
                d,
                SERVICE_TLS_CONNECT,
                ServiceKind::Connect,
                services.clone(),
            );
            spawn_browser(
                d,
                SERVICE_TLS_PAIRING,
                ServiceKind::Pairing,
                services.clone(),
            );
        }

        Self {
            daemon,
            services,
            last_refresh: StdMutex::new(Instant::now()),
        }
    }

    pub fn prune_stale(&self) {
        if let Ok(mut guard) = self.services.write() {
            prune_stale_from_map(&mut guard, SERVICE_CACHE_TTL, Instant::now());
        }
    }

    pub fn clear_cache(&self) {
        if let Ok(mut guard) = self.services.write() {
            guard.clear();
        }
    }

    pub fn snapshot(&self) -> Vec<DiscoveredService> {
        self.prune_stale();
        let now = Instant::now();
        self.services
            .read()
            .map(|guard| {
                guard
                    .values()
                    .filter(|c| now.saturating_duration_since(c.last_seen) <= SERVICE_CACHE_TTL)
                    .map(|c| c.service.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Removes a stale endpoint (e.g. rotated Wireless Debugging port that refused TCP)
    /// from the in-memory mDNS cache so subsequent scans and auto-connects skip it.
    pub fn evict_endpoint(&self, host: &str, port: u16) {
        if host.is_empty() || port == 0 {
            return;
        }
        if let Ok(mut guard) = self.services.write() {
            evict_endpoint_from_map(&mut guard, host, port);
        }
    }

    fn touch_endpoint(&self, host: &str, port: u16) {
        if host.is_empty() || port == 0 {
            return;
        }
        if let Ok(mut guard) = self.services.write() {
            let now = Instant::now();
            for entry in guard.values_mut() {
                if entry.service.host == host && entry.service.port == port {
                    entry.last_seen = now;
                }
            }
        }
    }

    /// Re-starts mDNS browse queries so `mdns-sd` actively sends fresh PTR queries
    /// instead of waiting on exponential backoff intervals.
    async fn refresh_browsers(&self, force: bool) {
        let Some(ref daemon) = self.daemon else {
            return;
        };
        if !should_refresh_browsers(&self.last_refresh, force, Instant::now()) {
            return;
        }

        let _ = daemon.stop_browse(SERVICE_TLS_CONNECT);
        let _ = daemon.stop_browse(SERVICE_TLS_PAIRING);
        tokio::time::sleep(Duration::from_millis(50)).await;
        if force {
            self.clear_cache();
        }
        spawn_browser(
            daemon,
            SERVICE_TLS_CONNECT,
            ServiceKind::Connect,
            self.services.clone(),
        );
        spawn_browser(
            daemon,
            SERVICE_TLS_PAIRING,
            ServiceKind::Pairing,
            self.services.clone(),
        );
    }

    pub async fn discover(&self, adb: &AdbManager, wait_ms: u64) -> DiscoveryResult {
        self.discover_with_options(adb, wait_ms, true, false).await
    }

    pub async fn discover_with_refresh(
        &self,
        adb: &AdbManager,
        wait_ms: u64,
        allow_refresh: bool,
    ) -> DiscoveryResult {
        self.discover_with_options(adb, wait_ms, allow_refresh, false)
            .await
    }

    pub async fn discover_with_options(
        &self,
        adb: &AdbManager,
        wait_ms: u64,
        allow_refresh: bool,
        force_refresh: bool,
    ) -> DiscoveryResult {
        if force_refresh {
            self.clear_cache();
            self.refresh_browsers(true).await;
        } else if allow_refresh && wait_ms >= 250 {
            self.refresh_browsers(false).await;
        }

        tokio::join!(adb.prune_offline_devices(), async {
            if wait_ms > 0 {
                tokio::time::sleep(Duration::from_millis(wait_ms)).await;
            }
        });

        let cached = self.snapshot();
        let (adb_mdns_res, adb_devices_res) = tokio::join!(adb.mdns_services(), adb.devices());
        let adb_mdns = adb_mdns_res.unwrap_or_default();
        let raw_adb_devices = adb_devices_res.unwrap_or_default();

        if !adb_mdns.is_empty() {
            if let Ok(mut guard) = self.services.write() {
                let now = Instant::now();
                for live in &adb_mdns {
                    for cached_entry in guard.values_mut() {
                        let s = &mut cached_entry.service;
                        if s.kind == live.kind
                            && (s.instance_name == live.instance_name || s.host == live.host)
                            && (s.host != live.host || s.port != live.port)
                        {
                            s.host = live.host.clone();
                            s.port = live.port;
                            cached_entry.last_seen = now;
                        }
                    }
                }
            }
        }

        let merged = merge_discovered_services(cached, adb_mdns);

        let ((reachable_services, unreachable_endpoints), (adb_devices, stale_adb_serials)) = tokio::join!(
            filter_reachable_services(merged, TCP_PROBE_TIMEOUT),
            filter_reachable_adb_devices(raw_adb_devices, TCP_PROBE_TIMEOUT),
        );

        for (host, port) in unreachable_endpoints {
            debug!("evicting unreachable mDNS endpoint {}:{}", host, port);
            self.evict_endpoint(&host, port);
        }
        for svc in &reachable_services {
            self.touch_endpoint(&svc.host, svc.port);
        }

        if !stale_adb_serials.is_empty() {
            for serial in &stale_adb_serials {
                if let Some((host, port)) = parse_tcp_host_port(serial) {
                    self.evict_endpoint(&host, port);
                }
            }
            let mut disconnect_set = JoinSet::new();
            for serial in stale_adb_serials {
                let adb_cloned = adb.clone();
                disconnect_set.spawn(async move {
                    debug!("disconnecting unreachable/offline ADB transport {}", serial);
                    let _ = adb_cloned.disconnect(&serial).await;
                });
            }
            while disconnect_set.join_next().await.is_some() {}
        }

        let mut connect_services = Vec::new();
        let mut pairing_services = Vec::new();
        for svc in reachable_services {
            match svc.kind {
                ServiceKind::Connect => connect_services.push(svc),
                ServiceKind::Pairing => pairing_services.push(svc),
            }
        }
        connect_services.sort_by(|a, b| a.instance_name.cmp(&b.instance_name));
        pairing_services.sort_by(|a, b| a.instance_name.cmp(&b.instance_name));

        DiscoveryResult {
            connect_services,
            pairing_services,
            adb_devices,
        }
    }
}

/// Merges cached `mdns-sd` entries with live `adb mdns services` results,
/// letting `adb mdns services` overwrite stale rotated ports while preserving
/// friendly `device_name` metadata discovered via TXT/mDNS.
pub fn merge_discovered_services(
    mdns_cached: Vec<DiscoveredService>,
    adb_mdns: Vec<DiscoveredService>,
) -> Vec<DiscoveredService> {
    let mut by_instance: HashMap<(u8, String), DiscoveredService> = HashMap::new();

    for svc in mdns_cached {
        by_instance.insert((kind_key(&svc.kind), svc.instance_name.clone()), svc);
    }

    for live in adb_mdns {
        let key = (kind_key(&live.kind), live.instance_name.clone());
        if let Some(existing) = by_instance.get_mut(&key) {
            existing.host = live.host;
            existing.port = live.port;
            if existing.device_name.is_none() {
                existing.device_name = live.device_name;
            }
            continue;
        }

        let same_host_key = by_instance
            .iter()
            .find(|((k, _), s)| *k == key.0 && s.host == live.host)
            .map(|(k, _)| k.clone());

        if let Some(old_key) = same_host_key {
            let prev_name = by_instance.remove(&old_key).and_then(|s| s.device_name);
            let mut updated = live;
            if updated.device_name.is_none() {
                updated.device_name = prev_name;
            }
            by_instance.insert(key, updated);
        } else {
            by_instance.insert(key, live);
        }
    }

    by_instance.into_values().collect()
}

impl Drop for MdnsWatcher {
    fn drop(&mut self) {
        if let Some(daemon) = self.daemon.take() {
            let _ = daemon.stop_browse(SERVICE_TLS_CONNECT);
            let _ = daemon.stop_browse(SERVICE_TLS_PAIRING);
            let _ = daemon.shutdown();
        }
    }
}

fn kind_key(kind: &ServiceKind) -> u8 {
    match kind {
        ServiceKind::Connect => 0,
        ServiceKind::Pairing => 1,
    }
}

fn should_refresh_browsers(last_refresh: &StdMutex<Instant>, force: bool, now: Instant) -> bool {
    match last_refresh.lock() {
        Ok(mut ts) => {
            if force || now.saturating_duration_since(*ts) >= MIN_REFRESH_INTERVAL {
                *ts = now;
                true
            } else {
                false
            }
        }
        Err(_) => false,
    }
}

fn prune_stale_from_map(map: &mut HashMap<String, CachedService>, ttl: Duration, now: Instant) {
    map.retain(|_, entry| now.saturating_duration_since(entry.last_seen) <= ttl);
}

fn evict_endpoint_from_map(map: &mut HashMap<String, CachedService>, host: &str, port: u16) {
    map.retain(|_, entry| !(entry.service.host == host && entry.service.port == port));
}

fn parse_tcp_host_port(serial: &str) -> Option<(String, u16)> {
    let (raw_host, raw_port) = serial.rsplit_once(':')?;
    let port = raw_port.parse::<u16>().ok()?;
    if port == 0 {
        return None;
    }
    let host = raw_host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    if host.is_empty() {
        return None;
    }
    Some((host, port))
}

async fn probe_tcp_endpoint(addr: &str, timeout_dur: Duration) -> bool {
    tokio::time::timeout(timeout_dur, tokio::net::TcpStream::connect(addr))
        .await
        .is_ok_and(|res| res.is_ok())
}

async fn filter_reachable_services(
    services: Vec<DiscoveredService>,
    probe_timeout: Duration,
) -> (Vec<DiscoveredService>, Vec<(String, u16)>) {
    let mut join_set = JoinSet::new();
    for (idx, svc) in services.iter().enumerate() {
        let valid = !svc.host.is_empty() && svc.port > 0;
        let addr = if valid {
            format_host_port(&svc.host, svc.port)
        } else {
            String::new()
        };
        join_set.spawn(async move {
            let reachable = if valid {
                probe_tcp_endpoint(&addr, probe_timeout).await
            } else {
                false
            };
            (idx, reachable)
        });
    }

    let mut reachability = vec![false; services.len()];
    while let Some(res) = join_set.join_next().await {
        if let Ok((idx, reachable)) = res {
            reachability[idx] = reachable;
        }
    }

    let mut live = Vec::with_capacity(services.len());
    let mut dead = Vec::new();
    for (svc, reachable) in services.into_iter().zip(reachability) {
        if reachable {
            live.push(svc);
        } else if !svc.host.is_empty() && svc.port > 0 {
            dead.push((svc.host, svc.port));
        }
    }
    (live, dead)
}

async fn filter_reachable_adb_devices(
    devices: Vec<AdbDeviceEntry>,
    probe_timeout: Duration,
) -> (Vec<AdbDeviceEntry>, Vec<String>) {
    let mut join_set = JoinSet::new();
    let mut keep = vec![false; devices.len()];
    let mut stale_tcp_serials = Vec::new();

    for (idx, dev) in devices.iter().enumerate() {
        if dev.serial.contains(':') {
            if dev.state != "device" {
                stale_tcp_serials.push(dev.serial.clone());
            } else {
                let probe_addr = parse_tcp_host_port(&dev.serial)
                    .map(|(h, p)| format_host_port(&h, p))
                    .unwrap_or_else(|| dev.serial.clone());
                join_set.spawn(async move {
                    let reachable = probe_tcp_endpoint(&probe_addr, probe_timeout).await;
                    (idx, reachable)
                });
            }
        } else if dev.state == "device" {
            keep[idx] = true;
        }
    }

    while let Some(res) = join_set.join_next().await {
        if let Ok((idx, reachable)) = res {
            if reachable {
                keep[idx] = true;
            } else {
                stale_tcp_serials.push(devices[idx].serial.clone());
            }
        }
    }

    let live = devices
        .into_iter()
        .zip(keep)
        .filter_map(|(dev, ok)| ok.then_some(dev))
        .collect();

    (live, stale_tcp_serials)
}

fn spawn_browser(
    daemon: &ServiceDaemon,
    service_type: &'static str,
    kind: ServiceKind,
    services: Arc<RwLock<HashMap<String, CachedService>>>,
) {
    let rx = match daemon.browse(service_type) {
        Ok(rx) => rx,
        Err(err) => {
            warn!("mDNS browse failed for {service_type}: {err}");
            return;
        }
    };

    std::thread::Builder::new()
        .name(format!("mdns-{service_type}"))
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                match event {
                    ServiceEvent::ServiceResolved(info) => {
                        let fullname = info.get_fullname().to_string();
                        let port = info.get_port();
                        let host = info
                            .get_addresses_v4()
                            .iter()
                            .next()
                            .map(|ip| ip.to_string())
                            .or_else(|| {
                                info.get_addresses()
                                    .iter()
                                    .find(|ip| !ip.to_string().starts_with("fe80"))
                                    .map(|ip| ip.to_string())
                            });

                        let Some(host) = host else {
                            continue;
                        };

                        let instance_name = fullname
                            .strip_suffix(&format!(".{service_type}"))
                            .unwrap_or(&fullname)
                            .to_string();

                        let device_name = info
                            .get_property_val_str("name")
                            .map(|s| s.to_string())
                            .filter(|s| !s.is_empty());

                        debug!(
                            "mDNS resolved {:?}: {} -> {}:{}",
                            kind, instance_name, host, port
                        );

                        if let Ok(mut guard) = services.write() {
                            guard.insert(
                                fullname,
                                CachedService {
                                    service: DiscoveredService {
                                        kind: kind.clone(),
                                        instance_name,
                                        host,
                                        port,
                                        device_name,
                                    },
                                    last_seen: Instant::now(),
                                },
                            );
                        }
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        if let Ok(mut guard) = services.write() {
                            guard.remove(&fullname);
                        }
                    }
                    ServiceEvent::SearchStopped(_) => break,
                    _ => {}
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_replaces_stale_mdns_port_with_authoritative_adb_port() {
        let stale = vec![DiscoveredService {
            kind: ServiceKind::Connect,
            instance_name: "adb-58111FDCR0039T-fbVHB1".to_string(),
            host: "192.168.1.8".to_string(),
            port: 44589,
            device_name: Some("Pixel 10".to_string()),
        }];
        let live = vec![DiscoveredService {
            kind: ServiceKind::Connect,
            instance_name: "adb-58111FDCR0039T-fbVHB1".to_string(),
            host: "192.168.1.8".to_string(),
            port: 44205,
            device_name: None,
        }];

        let merged = merge_discovered_services(stale, live);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].port, 44205);
        assert_eq!(merged[0].device_name.as_deref(), Some("Pixel 10"));
    }

    #[test]
    fn evict_endpoint_removes_only_matching_stale_host_port() {
        let mut map = HashMap::new();
        map.insert(
            "old".to_string(),
            CachedService {
                service: DiscoveredService {
                    kind: ServiceKind::Connect,
                    instance_name: "adb-58111FDCR0039T-old".to_string(),
                    host: "192.168.1.8".to_string(),
                    port: 41079,
                    device_name: Some("Pixel 10".to_string()),
                },
                last_seen: Instant::now(),
            },
        );
        map.insert(
            "fresh".to_string(),
            CachedService {
                service: DiscoveredService {
                    kind: ServiceKind::Connect,
                    instance_name: "adb-58111FDCR0039T-fresh".to_string(),
                    host: "192.168.1.8".to_string(),
                    port: 34453,
                    device_name: Some("Pixel 10".to_string()),
                },
                last_seen: Instant::now(),
            },
        );

        evict_endpoint_from_map(&mut map, "192.168.1.8", 41079);
        assert_eq!(map.len(), 1);
        assert_eq!(map["fresh"].service.port, 34453);
    }

    #[test]
    fn merge_preserves_multiple_simultaneous_android_devices() {
        let cached = vec![DiscoveredService {
            kind: ServiceKind::Connect,
            instance_name: "adb-58111FDCR0039T-fbVHB1".to_string(),
            host: "192.168.1.8".to_string(),
            port: 44589,
            device_name: Some("Pixel 10".to_string()),
        }];
        let live = vec![
            DiscoveredService {
                kind: ServiceKind::Connect,
                instance_name: "adb-58111FDCR0039T-fbVHB1".to_string(),
                host: "192.168.1.8".to_string(),
                port: 44205,
                device_name: None,
            },
            DiscoveredService {
                kind: ServiceKind::Connect,
                instance_name: "adb-R5CX123456A-k9L2mN".to_string(),
                host: "192.168.1.55".to_string(),
                port: 39101,
                device_name: Some("Galaxy S25 Ultra".to_string()),
            },
        ];

        let merged = merge_discovered_services(cached, live);
        assert_eq!(merged.len(), 2);
        let pixel = merged
            .iter()
            .find(|s| s.host == "192.168.1.8")
            .expect("pixel should be present");
        let samsung = merged
            .iter()
            .find(|s| s.host == "192.168.1.55")
            .expect("samsung should be present");
        assert_eq!(pixel.port, 44205);
        assert_eq!(pixel.device_name.as_deref(), Some("Pixel 10"));
        assert_eq!(samsung.port, 39101);
        assert_eq!(samsung.device_name.as_deref(), Some("Galaxy S25 Ultra"));
    }

    #[test]
    fn prune_stale_evicts_expired_entries_and_keeps_fresh() {
        let now = Instant::now();
        let mut map = HashMap::new();
        map.insert(
            "stale".to_string(),
            CachedService {
                service: DiscoveredService {
                    kind: ServiceKind::Connect,
                    instance_name: "adb-stale-1".to_string(),
                    host: "192.168.1.8".to_string(),
                    port: 41000,
                    device_name: Some("Pixel Old".to_string()),
                },
                last_seen: now - Duration::from_secs(90),
            },
        );
        map.insert(
            "fresh".to_string(),
            CachedService {
                service: DiscoveredService {
                    kind: ServiceKind::Connect,
                    instance_name: "adb-fresh-1".to_string(),
                    host: "192.168.1.9".to_string(),
                    port: 42000,
                    device_name: Some("Pixel Fresh".to_string()),
                },
                last_seen: now - Duration::from_secs(5),
            },
        );

        prune_stale_from_map(&mut map, Duration::from_secs(45), now);
        assert_eq!(map.len(), 1);
        assert!(map.contains_key("fresh"));
        assert!(!map.contains_key("stale"));
    }

    #[test]
    fn should_refresh_browsers_bypasses_interval_when_forced() {
        let t0 = Instant::now();
        let last_refresh = StdMutex::new(t0);

        // Within MIN_REFRESH_INTERVAL: normal refresh is skipped, force bypasses it.
        assert!(!should_refresh_browsers(
            &last_refresh,
            false,
            t0 + Duration::from_millis(200),
        ));
        assert!(should_refresh_browsers(
            &last_refresh,
            true,
            t0 + Duration::from_millis(200),
        ));

        // After MIN_REFRESH_INTERVAL from the forced refresh, normal refresh is allowed again.
        assert!(!should_refresh_browsers(
            &last_refresh,
            false,
            t0 + Duration::from_millis(500),
        ));
        assert!(should_refresh_browsers(
            &last_refresh,
            false,
            t0 + Duration::from_millis(200) + MIN_REFRESH_INTERVAL,
        ));
    }

    #[test]
    fn parses_tcp_host_port_for_ipv4_ipv6_and_rejects_usb() {
        assert_eq!(
            parse_tcp_host_port("192.168.1.8:41923"),
            Some(("192.168.1.8".to_string(), 41923))
        );
        assert_eq!(
            parse_tcp_host_port("[::1]:41923"),
            Some(("::1".to_string(), 41923))
        );
        assert_eq!(parse_tcp_host_port("58111FDCR0039T"), None);
        assert_eq!(parse_tcp_host_port("192.168.1.8:0"), None);
    }

    #[tokio::test]
    async fn filter_reachable_services_keeps_live_and_reports_dead_for_eviction() {
        let live_connect = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let live_connect_port = live_connect.local_addr().unwrap().port();

        let live_pairing = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let live_pairing_port = live_pairing.local_addr().unwrap().port();

        let dead_connect_port = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap().port()
        };
        let dead_pairing_port = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap().port()
        };

        let services = vec![
            DiscoveredService {
                kind: ServiceKind::Connect,
                instance_name: "adb-live-connect".to_string(),
                host: "127.0.0.1".to_string(),
                port: live_connect_port,
                device_name: Some("Pixel Live".to_string()),
            },
            DiscoveredService {
                kind: ServiceKind::Connect,
                instance_name: "adb-dead-connect".to_string(),
                host: "127.0.0.1".to_string(),
                port: dead_connect_port,
                device_name: Some("Pixel Ghost".to_string()),
            },
            DiscoveredService {
                kind: ServiceKind::Pairing,
                instance_name: "adb-live-pairing".to_string(),
                host: "127.0.0.1".to_string(),
                port: live_pairing_port,
                device_name: None,
            },
            DiscoveredService {
                kind: ServiceKind::Pairing,
                instance_name: "adb-dead-pairing".to_string(),
                host: "127.0.0.1".to_string(),
                port: dead_pairing_port,
                device_name: None,
            },
        ];

        let mut cache = HashMap::new();
        for svc in &services {
            cache.insert(
                svc.instance_name.clone(),
                CachedService {
                    service: svc.clone(),
                    last_seen: Instant::now(),
                },
            );
        }

        let (live, dead) = filter_reachable_services(services, Duration::from_millis(350)).await;

        assert_eq!(live.len(), 2);
        assert!(live.iter().any(|s| s.instance_name == "adb-live-connect"));
        assert!(live.iter().any(|s| s.instance_name == "adb-live-pairing"));

        assert_eq!(dead.len(), 2);
        assert!(dead.contains(&("127.0.0.1".to_string(), dead_connect_port)));
        assert!(dead.contains(&("127.0.0.1".to_string(), dead_pairing_port)));

        for (host, port) in dead {
            evict_endpoint_from_map(&mut cache, &host, port);
        }
        assert_eq!(cache.len(), 2);
        assert!(cache.contains_key("adb-live-connect"));
        assert!(cache.contains_key("adb-live-pairing"));

        drop(live_connect);
        drop(live_pairing);
    }

    #[tokio::test]
    async fn filter_reachable_adb_devices_probes_tcp_and_preserves_online_usb() {
        let live_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let live_serial = live_listener.local_addr().unwrap().to_string();

        let dead_serial = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap().to_string()
        };
        let offline_tcp_serial = "127.0.0.1:59998".to_string();

        let devices = vec![
            AdbDeviceEntry {
                serial: live_serial.clone(),
                state: "device".to_string(),
                model: Some("Pixel 10".to_string()),
                device: Some("komodo".to_string()),
                transport_id: Some("1".to_string()),
            },
            AdbDeviceEntry {
                serial: dead_serial.clone(),
                state: "device".to_string(),
                model: Some("Ghost Phone".to_string()),
                device: None,
                transport_id: Some("2".to_string()),
            },
            AdbDeviceEntry {
                serial: offline_tcp_serial.clone(),
                state: "offline".to_string(),
                model: None,
                device: None,
                transport_id: Some("3".to_string()),
            },
            AdbDeviceEntry {
                serial: "58111FDCR0039T".to_string(),
                state: "device".to_string(),
                model: Some("Pixel USB".to_string()),
                device: Some("komodo".to_string()),
                transport_id: Some("4".to_string()),
            },
            AdbDeviceEntry {
                serial: "R5CX123456A".to_string(),
                state: "offline".to_string(),
                model: None,
                device: None,
                transport_id: Some("5".to_string()),
            },
        ];

        let (live, stale_tcp) =
            filter_reachable_adb_devices(devices, Duration::from_millis(350)).await;

        assert_eq!(live.len(), 2);
        assert!(live.iter().any(|d| d.serial == live_serial));
        assert!(live.iter().any(|d| d.serial == "58111FDCR0039T"));

        assert_eq!(stale_tcp.len(), 2);
        assert!(stale_tcp.contains(&dead_serial));
        assert!(stale_tcp.contains(&offline_tcp_serial));
        assert!(!stale_tcp.contains(&"R5CX123456A".to_string()));

        drop(live_listener);
    }
}
