use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent};
use tracing::{debug, warn};

use crate::adb::AdbManager;
use crate::types::{DiscoveredService, DiscoveryResult, ServiceKind};

const SERVICE_TLS_CONNECT: &str = "_adb-tls-connect._tcp.local.";
const SERVICE_TLS_PAIRING: &str = "_adb-tls-pairing._tcp.local.";
const MIN_REFRESH_INTERVAL: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone)]
struct CachedService {
    service: DiscoveredService,
    #[allow(dead_code)]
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

    pub fn snapshot(&self) -> Vec<DiscoveredService> {
        self.services
            .read()
            .map(|guard| guard.values().map(|c| c.service.clone()).collect())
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

    /// Re-starts mDNS browse queries so `mdns-sd` actively sends fresh PTR queries
    /// instead of waiting on exponential backoff intervals.
    async fn refresh_browsers_if_due(&self) {
        let Some(ref daemon) = self.daemon else {
            return;
        };
        let should_refresh = match self.last_refresh.lock() {
            Ok(mut ts) => {
                if ts.elapsed() >= MIN_REFRESH_INTERVAL {
                    *ts = Instant::now();
                    true
                } else {
                    false
                }
            }
            Err(_) => false,
        };
        if !should_refresh {
            return;
        }

        let _ = daemon.stop_browse(SERVICE_TLS_CONNECT);
        let _ = daemon.stop_browse(SERVICE_TLS_PAIRING);
        tokio::time::sleep(Duration::from_millis(50)).await;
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
        self.discover_with_refresh(adb, wait_ms, true).await
    }

    pub async fn discover_with_refresh(
        &self,
        adb: &AdbManager,
        wait_ms: u64,
        allow_refresh: bool,
    ) -> DiscoveryResult {
        if allow_refresh && wait_ms >= 250 {
            self.refresh_browsers_if_due().await;
        }
        if wait_ms > 0 {
            tokio::time::sleep(Duration::from_millis(wait_ms)).await;
        }

        let cached = self.snapshot();
        let adb_mdns = adb.mdns_services().await.unwrap_or_default();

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
        let adb_devices = adb.devices().await.unwrap_or_default();
        let mut connect_services = Vec::new();
        let mut pairing_services = Vec::new();
        for svc in merged {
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

fn evict_endpoint_from_map(map: &mut HashMap<String, CachedService>, host: &str, port: u16) {
    map.retain(|_, entry| !(entry.service.host == host && entry.service.port == port));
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
}
