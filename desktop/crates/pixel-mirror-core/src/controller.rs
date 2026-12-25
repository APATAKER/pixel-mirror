use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context};
use tokio::sync::{broadcast, mpsc, Mutex, RwLock};
use tracing::{info, warn};

use crate::adb::{format_host_port, parse_pair_guid, AdbManager};
use crate::config::{
    clear_paired_device_at, default_config_path, load_config_from, remove_paired_device_at,
    save_config_to, AppConfig,
};
use crate::mdns::MdnsWatcher;
use crate::scrcpy::control::{
    encode_back_or_screen_on, encode_inject_keycode, encode_inject_scroll, encode_inject_text,
    encode_inject_touch, encode_set_clipboard, encode_set_display_power, keycode_from_name,
    split_utf8_chunks, AKEY_EVENT_ACTION_DOWN, AKEY_EVENT_ACTION_UP, AMOTION_EVENT_ACTION_DOWN,
    AMOTION_EVENT_ACTION_MOVE, AMOTION_EVENT_ACTION_UP, AMOTION_EVENT_BUTTON_PRIMARY,
    INJECT_TEXT_MAX_BYTES, KEYCODE_ENTER, POINTER_ID_GENERIC_FINGER, POINTER_ID_VIRTUAL_FINGER,
};
use crate::scrcpy::session::{ScrcpySession, SessionStartConfig, StatusEvent, StreamHub};
use crate::types::{
    ConnectionState, DeviceInfo, DiscoveryResult, Orientation, PairRequest, PairedDevice,
    PinchRequest, ScrollRequest, SettingsUpdateRequest, StatusResponse, StreamSettings,
    SwipeRequest, TapRequest, TextRequest, UiNode,
};
use crate::ui_tree::parse_ui_tree;

pub type AppScreenshotFn = Arc<dyn Fn() -> anyhow::Result<Vec<u8>> + Send + Sync>;

struct ControllerState {
    connection_state: ConnectionState,
    device: Option<DeviceInfo>,
    stream: StreamSettings,
    config: AppConfig,
    last_error: Option<String>,
    session: Option<ScrcpySession>,
    active_session_id: u64,
    last_paired_hint: Option<(String, Option<String>)>,
}

pub struct CoreController {
    adb: AdbManager,
    mdns: MdnsWatcher,
    config_path: PathBuf,
    stream_hub: Arc<StreamHub>,
    clipboard_sync_flag: Arc<AtomicBool>,
    state: Arc<RwLock<ControllerState>>,
    session_op_lock: Mutex<()>,
    status_tx: broadcast::Sender<StatusResponse>,
    clipboard_seq: std::sync::atomic::AtomicU64,
    next_session_id: std::sync::atomic::AtomicU64,
    app_screenshot_handler: std::sync::RwLock<Option<AppScreenshotFn>>,
}

impl CoreController {
    pub fn new(resource_dir_hint: Option<PathBuf>) -> anyhow::Result<Arc<Self>> {
        let adb = AdbManager::new(resource_dir_hint)?;
        let config_path = default_config_path();
        let config = load_config_from(&config_path).unwrap_or_else(|e| {
            warn!("failed to load config {}: {e}", config_path.display());
            AppConfig::default()
        });
        let stream = StreamSettings::from(&config.settings);
        let clipboard_sync_flag = Arc::new(AtomicBool::new(stream.clipboard_sync));
        let mdns = MdnsWatcher::start();
        let (status_tx, _) = broadcast::channel(64);

        let state = Arc::new(RwLock::new(ControllerState {
            connection_state: ConnectionState::Disconnected,
            device: None,
            stream,
            config,
            last_error: None,
            session: None,
            active_session_id: 0,
            last_paired_hint: None,
        }));

        Ok(Arc::new(Self {
            adb,
            mdns,
            config_path,
            stream_hub: Arc::new(StreamHub::new()),
            clipboard_sync_flag,
            state,
            session_op_lock: Mutex::new(()),
            status_tx,
            clipboard_seq: std::sync::atomic::AtomicU64::new(1),
            next_session_id: std::sync::atomic::AtomicU64::new(1),
            app_screenshot_handler: std::sync::RwLock::new(None),
        }))
    }

    pub fn set_app_screenshot_handler(&self, handler: AppScreenshotFn) {
        if let Ok(mut guard) = self.app_screenshot_handler.write() {
            *guard = Some(handler);
        }
    }

    pub async fn app_screenshot_png(&self) -> anyhow::Result<Vec<u8>> {
        let handler = self
            .app_screenshot_handler
            .read()
            .map_err(|_| anyhow!("app screenshot lock poisoned"))?
            .clone()
            .ok_or_else(|| anyhow!("desktop window screenshot handler is not available"))?;

        let bytes = tokio::task::spawn_blocking(move || handler())
            .await
            .context("app screenshot capture task panicked")??;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            bail!("app screenshot handler returned invalid PNG bytes");
        }
        Ok(bytes)
    }

    pub fn stream_hub(&self) -> Arc<StreamHub> {
        self.stream_hub.clone()
    }

    pub fn subscribe_status(&self) -> broadcast::Receiver<StatusResponse> {
        self.status_tx.subscribe()
    }

    pub async fn status(&self) -> StatusResponse {
        let guard = self.state.read().await;
        snapshot_status(&guard)
    }

    async fn emit_status(&self) {
        let snap = self.status().await;
        let _ = self.status_tx.send(snap);
    }

    pub async fn discover(&self, wait_ms: u64) -> DiscoveryResult {
        self.discover_with_refresh(wait_ms, false).await
    }

    pub async fn discover_with_refresh(
        &self,
        wait_ms: u64,
        force_refresh: bool,
    ) -> DiscoveryResult {
        let mut res = self
            .mdns
            .discover_with_options(&self.adb, wait_ms, true, force_refresh)
            .await;
        let paired_devices = {
            let guard = self.state.read().await;
            guard.config.paired_devices.clone()
        };
        for svc in &mut res.connect_services {
            if svc.device_name.is_none() {
                if let Some(saved) = paired_devices.iter().find(|p| {
                    p.mdns_instance_prefix
                        .as_deref()
                        .is_some_and(|pref| svc.instance_name.starts_with(pref))
                        || (!p.last_host.is_empty() && p.last_host == svc.host)
                }) {
                    svc.device_name = Some(saved.name.clone());
                } else {
                    let ep = format_host_port(&svc.host, svc.port);
                    if let Some(model) = res
                        .adb_devices
                        .iter()
                        .find(|d| d.serial == ep)
                        .and_then(|d| d.model.clone())
                    {
                        svc.device_name = Some(model);
                    }
                }
            }
        }
        res
    }

    pub async fn pair(self: &Arc<Self>, req: PairRequest) -> anyhow::Result<String> {
        let msg = self.adb.pair(&req.host, req.port, &req.code).await?;
        info!("Paired with {}:{} -> {}", req.host, req.port, msg);
        let prefix = parse_pair_guid(&msg)
            .as_deref()
            .and_then(extract_adb_prefix);
        {
            let mut guard = self.state.write().await;
            guard.last_paired_hint = Some((req.host.trim().to_string(), prefix));
        }
        // Allow Android's Wireless Debugging daemon a brief moment to settle after pairing
        // without restarting the mDNS browser and missing unsolicited connect broadcasts.
        let _ = self.mdns.discover_with_refresh(&self.adb, 350, false).await;
        Ok(msg)
    }

    pub async fn connect(
        self: &Arc<Self>,
        serial_override: Option<String>,
    ) -> anyhow::Result<StatusResponse> {
        let _op = self.session_op_lock.lock().await;
        self.connect_inner(serial_override, false).await
    }

    pub async fn auto_connect_if_paired(self: &Arc<Self>) -> anyhow::Result<StatusResponse> {
        let has_paired = {
            let guard = self.state.read().await;
            !guard.config.paired_devices.is_empty() || guard.config.paired_device.is_some()
        };
        if !has_paired {
            return Ok(self.status().await);
        }
        self.connect(None).await
    }

    async fn connect_inner(
        self: &Arc<Self>,
        serial_override: Option<String>,
        keep_tcp_transport: bool,
    ) -> anyhow::Result<StatusResponse> {
        // Stop any existing session first and disconnect its TCP transport when switching devices.
        self.stop_session_locked(!keep_tcp_transport).await;

        let my_session_id = self.next_session_id.fetch_add(1, Ordering::SeqCst);
        {
            let mut guard = self.state.write().await;
            guard.active_session_id = my_session_id;
            guard.connection_state = ConnectionState::Connecting;
            guard.last_error = None;
        }
        self.emit_status().await;

        // Clean up any stale offline TCP transports left behind after Wi-Fi drops or port rotations.
        self.adb.prune_offline_devices().await;

        let start_cfg = {
            let guard = self.state.read().await;
            SessionStartConfig::from(&guard.stream)
        };

        let mut attempt = 0u8;
        let (target, session, mut event_rx) = loop {
            attempt += 1;
            let target = match self.resolve_connect_target(serial_override.clone()).await {
                Ok(t) => t,
                Err(e) => {
                    let mut guard = self.state.write().await;
                    guard.connection_state = ConnectionState::Error;
                    guard.last_error = Some(e.to_string());
                    drop(guard);
                    self.emit_status().await;
                    return Err(e);
                }
            };

            let (event_tx, event_rx) = mpsc::unbounded_channel::<StatusEvent>();
            match ScrcpySession::start(
                self.adb.clone(),
                target.serial.clone(),
                start_cfg.clone(),
                self.stream_hub.clone(),
                self.clipboard_sync_flag.clone(),
                event_tx,
            )
            .await
            {
                Ok(s) => break (target, s, event_rx),
                Err(e) if attempt == 1 => {
                    warn!(
                        "scrcpy startup failed on '{}' ({e}); disconnecting stale transport and retrying once",
                        target.serial
                    );
                    let (h, p) = parse_host_port_from_serial(&target.serial);
                    if !h.is_empty() && p > 0 {
                        self.mdns.evict_endpoint(&h, p);
                    }
                    let _ = self.adb.disconnect(&target.serial).await;
                    self.adb.prune_offline_devices().await;
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                Err(e) => {
                    let mut guard = self.state.write().await;
                    guard.connection_state = ConnectionState::Error;
                    guard.last_error = Some(e.to_string());
                    drop(guard);
                    self.emit_status().await;
                    return Err(e);
                }
            }
        };

        let serial = target.serial;
        let (
            device_name_setting,
            marketname_prop,
            vendor_marketname_prop,
            model_prop,
            manufacturer_prop,
            android_version_prop,
            hw_serial_prop,
        ) = tokio::join!(
            self.adb.get_setting(&serial, "global", "device_name"),
            self.adb.get_prop(&serial, "ro.product.marketname"),
            self.adb.get_prop(&serial, "ro.product.vendor.marketname"),
            self.adb.get_prop(&serial, "ro.product.model"),
            self.adb.get_prop(&serial, "ro.product.manufacturer"),
            self.adb.get_prop(&serial, "ro.build.version.release"),
            self.adb.get_prop(&serial, "ro.serialno"),
        );

        let display_name = select_friendly_device_name(
            device_name_setting.ok().as_deref(),
            marketname_prop.ok().as_deref(),
            vendor_marketname_prop.ok().as_deref(),
            model_prop.ok().as_deref(),
            session.device_name(),
        );
        let manufacturer = manufacturer_prop
            .ok()
            .and_then(|s| normalize_manufacturer(&s));
        let android_version = android_version_prop
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Unknown".to_string());
        let hw_serial = hw_serial_prop
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| serial.clone());

        let (width, height) = session.initial_dimensions();
        let orientation = Orientation::from_dimensions(width, height);

        let (parsed_host, parsed_port) = parse_host_port_from_serial(&serial);
        let mdns_prefix = target.instance_prefix.or_else(|| {
            if !hw_serial.is_empty() && !hw_serial.contains(':') {
                Some(format!("adb-{hw_serial}"))
            } else {
                None
            }
        });

        {
            let mut guard = self.state.write().await;
            let previous = guard
                .config
                .paired_devices
                .iter()
                .find(|p| p.serial_id == hw_serial);
            let (host_str, port_num) =
                resolve_last_host_port(&parsed_host, parsed_port, &hw_serial, previous);
            let paired = PairedDevice {
                name: display_name.clone(),
                serial_id: hw_serial.clone(),
                last_host: host_str,
                last_port: port_num,
                mdns_instance_prefix: mdns_prefix,
                android_version: android_version.clone(),
                manufacturer: manufacturer.clone(),
            };
            guard.active_session_id = my_session_id;
            guard.last_paired_hint = None;
            guard.connection_state = ConnectionState::Connected;
            guard.last_error = None;
            guard.stream.physical_screen_on = true;
            guard.device = Some(DeviceInfo {
                name: display_name,
                serial: serial.clone(),
                serial_id: Some(hw_serial),
                manufacturer,
                android_version,
                width,
                height,
                orientation,
            });
            guard.config.upsert_paired_device(paired);
            guard.session = Some(session);
            if let Err(e) = save_config_to(&self.config_path, &guard.config) {
                warn!("failed to persist config: {e}");
            }
        }
        self.emit_status().await;

        let ctrl_weak = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(ev) = event_rx.recv().await {
                let Some(ctrl) = ctrl_weak.upgrade() else {
                    break;
                };
                match ev {
                    StatusEvent::VideoDimensionsChanged {
                        width,
                        height,
                        orientation,
                    } => {
                        let mut guard = ctrl.state.write().await;
                        if guard.active_session_id != my_session_id {
                            break;
                        }
                        if let Some(dev) = guard.device.as_mut() {
                            dev.width = width;
                            dev.height = height;
                            dev.orientation = orientation;
                        }
                        drop(guard);
                        ctrl.emit_status().await;
                    }
                    StatusEvent::Warning { message } => {
                        let mut guard = ctrl.state.write().await;
                        if guard.active_session_id != my_session_id {
                            break;
                        }
                        guard.last_error = Some(message);
                        drop(guard);
                        ctrl.emit_status().await;
                    }
                    StatusEvent::SessionEnded { reason } => {
                        let mut guard = ctrl.state.write().await;
                        if guard.active_session_id != my_session_id {
                            break;
                        }
                        if guard.connection_state == ConnectionState::Connected {
                            let dropped_serial = guard.device.as_ref().map(|d| d.serial.clone());
                            guard.connection_state = ConnectionState::Disconnected;
                            guard.device = None;
                            guard.session = None;
                            guard.stream.physical_screen_on = true;
                            if let Some(r) = reason {
                                guard.last_error = Some(r);
                            }
                            drop(guard);
                            if let Some(serial) = dropped_serial {
                                let (h, p) = parse_host_port_from_serial(&serial);
                                if !h.is_empty() && p > 0 {
                                    ctrl.mdns.evict_endpoint(&h, p);
                                    let _ = ctrl.adb.disconnect(&serial).await;
                                } else if serial.contains(':') {
                                    let _ = ctrl.adb.disconnect(&serial).await;
                                }
                            }
                            ctrl.emit_status().await;
                        }
                        break;
                    }
                }
            }
        });

        Ok(self.status().await)
    }

    async fn resolve_connect_target(
        &self,
        serial_override: Option<String>,
    ) -> anyhow::Result<ResolvedTarget> {
        if let Some(serial) = serial_override.filter(|s| !s.trim().is_empty()) {
            match classify_serial_override(&serial) {
                SerialOverrideKind::BareHost(host) => {
                    let paired_prefix = {
                        let guard = self.state.read().await;
                        guard
                            .last_paired_hint
                            .as_ref()
                            .filter(|(h, _)| h == &host)
                            .and_then(|(_, p)| p.clone())
                    };
                    let mut last_err: Option<anyhow::Error> = None;
                    for attempt in 0..10u8 {
                        let allow_refresh = attempt == 4 || attempt == 7;
                        let discovery = self
                            .mdns
                            .discover_with_refresh(&self.adb, 500, allow_refresh)
                            .await;
                        for svc in discovery.connect_services.iter().filter(|s| {
                            s.host == host
                                || paired_prefix
                                    .as_deref()
                                    .is_some_and(|pref| s.instance_name.starts_with(pref))
                        }) {
                            let ep = format_host_port(&svc.host, svc.port);
                            match self.adb.connect(&ep).await {
                                Ok(_) => {
                                    return Ok(ResolvedTarget {
                                        serial: ep,
                                        instance_prefix: extract_adb_prefix(&svc.instance_name),
                                    });
                                }
                                Err(e) => {
                                    warn!("adb connect candidate {ep} failed: {e}");
                                    if !e.to_string().contains("Pairing required") {
                                        self.mdns.evict_endpoint(&svc.host, svc.port);
                                    }
                                    last_err = Some(e);
                                }
                            }
                        }
                        if let Some(dev) = discovery.adb_devices.iter().find(|d| {
                            d.state == "device"
                                && (serial_matches_host(&d.serial, &host)
                                    || paired_prefix
                                        .as_deref()
                                        .is_some_and(|pref| d.serial.starts_with(pref)))
                        }) {
                            return Ok(ResolvedTarget {
                                serial: dev.serial.clone(),
                                instance_prefix: paired_prefix,
                            });
                        }
                    }
                    if let Some(err) = last_err {
                        return Err(err);
                    }
                    bail!("Paired with {host}, but no Wireless Debugging connect broadcast arrived over mDNS. Toggle Wireless Debugging OFF and ON on your device, or enter the port shown under 'IP address & Port' in Direct Connect below.");
                }
                SerialOverrideKind::HostPort { raw, host, port } => {
                    let devs = self.adb.devices().await.unwrap_or_default();
                    let already_online =
                        devs.iter().any(|d| d.serial == raw && d.state == "device");
                    if already_online {
                        return Ok(ResolvedTarget {
                            serial: raw,
                            instance_prefix: None,
                        });
                    }

                    let first_err = match self.adb.connect(&raw).await {
                        Ok(_) => {
                            return Ok(ResolvedTarget {
                                serial: raw,
                                instance_prefix: None,
                            });
                        }
                        Err(e) => e,
                    };

                    // If Wireless Debugging rotated ports on the same host, evict stale port, probe fresh mDNS and retry.
                    if !first_err.to_string().contains("Pairing required") {
                        self.mdns.evict_endpoint(&host, port);
                    }
                    let discovery = self.mdns.discover(&self.adb, 500).await;
                    for svc in discovery.connect_services.iter().filter(|s| s.host == host) {
                        let fresh_ep = format_host_port(&svc.host, svc.port);
                        if fresh_ep != raw && self.adb.connect(&fresh_ep).await.is_ok() {
                            return Ok(ResolvedTarget {
                                serial: fresh_ep,
                                instance_prefix: extract_adb_prefix(&svc.instance_name),
                            });
                        }
                    }
                    if let Some(dev) = discovery
                        .adb_devices
                        .iter()
                        .find(|d| d.state == "device" && serial_matches_host(&d.serial, &host))
                    {
                        return Ok(ResolvedTarget {
                            serial: dev.serial.clone(),
                            instance_prefix: None,
                        });
                    }

                    return Err(first_err);
                }
                SerialOverrideKind::SerialOrSaved(id) => {
                    let devs = self.adb.devices().await.unwrap_or_default();
                    if devs.iter().any(|d| d.serial == id && d.state == "device") {
                        return Ok(ResolvedTarget {
                            serial: id,
                            instance_prefix: None,
                        });
                    }

                    let saved_match = {
                        let guard = self.state.read().await;
                        guard
                            .config
                            .paired_devices
                            .iter()
                            .find(|p| {
                                p.serial_id == id
                                    || p.mdns_instance_prefix.as_deref() == Some(id.as_str())
                            })
                            .cloned()
                    };

                    if let Some(p) = saved_match {
                        let discovery = self.mdns.discover(&self.adb, 900).await;
                        let mut candidates: Vec<(String, bool, Option<String>)> = Vec::new();
                        let mut push_candidate =
                            |ep: String, needs_connect: bool, prefix: Option<String>| {
                                if !candidates.iter().any(|(s, _, _)| s == &ep) {
                                    candidates.push((ep, needs_connect, prefix));
                                }
                            };

                        for svc in discovery.connect_services.iter().filter(|s| {
                            p.mdns_instance_prefix
                                .as_deref()
                                .is_some_and(|pref| s.instance_name.starts_with(pref))
                        }) {
                            push_candidate(
                                format_host_port(&svc.host, svc.port),
                                true,
                                extract_adb_prefix(&svc.instance_name),
                            );
                        }
                        for svc in discovery
                            .connect_services
                            .iter()
                            .filter(|s| !p.last_host.is_empty() && s.host == p.last_host)
                        {
                            push_candidate(
                                format_host_port(&svc.host, svc.port),
                                true,
                                extract_adb_prefix(&svc.instance_name),
                            );
                        }
                        for dev in discovery.adb_devices.iter().filter(|d| {
                            d.state == "device"
                                && (d.serial == p.serial_id
                                    || serial_matches_host(&d.serial, &p.last_host)
                                    || p.mdns_instance_prefix
                                        .as_deref()
                                        .is_some_and(|pref| d.serial.starts_with(pref)))
                        }) {
                            push_candidate(
                                dev.serial.clone(),
                                false,
                                p.mdns_instance_prefix.clone(),
                            );
                        }
                        if !p.last_host.is_empty() && p.last_port > 0 {
                            push_candidate(
                                format_host_port(&p.last_host, p.last_port),
                                true,
                                p.mdns_instance_prefix.clone(),
                            );
                        }

                        if let Some(target) = self.try_connect_candidates(candidates).await? {
                            return Ok(target);
                        }
                        bail!("Saved device '{}' is not reachable over Wireless Debugging. Ensure Wireless Debugging is ON and on the same Wi-Fi network.", p.name);
                    }

                    return Ok(ResolvedTarget {
                        serial: id,
                        instance_prefix: None,
                    });
                }
            }
        }

        let paired_devices = {
            let guard = self.state.read().await;
            guard.config.paired_devices.clone()
        };

        let discovery = self.mdns.discover(&self.adb, 900).await;
        let mut candidates: Vec<(String, bool, Option<String>)> = Vec::new();
        let mut push_candidate = |serial: String, needs_connect: bool, prefix: Option<String>| {
            if !candidates.iter().any(|(s, _, _)| s == &serial) {
                candidates.push((serial, needs_connect, prefix));
            }
        };

        for p in &paired_devices {
            for svc in discovery.connect_services.iter().filter(|s| {
                p.mdns_instance_prefix
                    .as_deref()
                    .is_some_and(|pref| s.instance_name.starts_with(pref))
                    || (!p.last_host.is_empty() && s.host == p.last_host)
            }) {
                push_candidate(
                    format_host_port(&svc.host, svc.port),
                    true,
                    extract_adb_prefix(&svc.instance_name),
                );
            }

            for dev in discovery.adb_devices.iter().filter(|d| {
                d.state == "device"
                    && (d.serial == p.serial_id
                        || serial_matches_host(&d.serial, &p.last_host)
                        || p.mdns_instance_prefix
                            .as_deref()
                            .is_some_and(|pref| d.serial.starts_with(pref)))
            }) {
                push_candidate(dev.serial.clone(), false, p.mdns_instance_prefix.clone());
            }
        }

        for svc in &discovery.connect_services {
            push_candidate(
                format_host_port(&svc.host, svc.port),
                true,
                extract_adb_prefix(&svc.instance_name),
            );
        }

        for dev in discovery.adb_devices.iter().filter(|d| d.state == "device") {
            push_candidate(dev.serial.clone(), false, None);
        }

        for p in &paired_devices {
            if !p.last_host.is_empty() && p.last_port > 0 {
                push_candidate(
                    format_host_port(&p.last_host, p.last_port),
                    true,
                    p.mdns_instance_prefix.clone(),
                );
            }
        }

        if let Some(target) = self.try_connect_candidates(candidates).await? {
            return Ok(target);
        }

        bail!("No Android Wireless Debugging device found. Ensure Wireless Debugging is ON in Developer Options on your Android device (Android 11+) and connected to the same Wi-Fi network.")
    }

    async fn try_connect_candidates(
        &self,
        candidates: Vec<(String, bool, Option<String>)>,
    ) -> anyhow::Result<Option<ResolvedTarget>> {
        let mut last_err: Option<anyhow::Error> = None;
        for (endpoint, needs_connect, prefix) in candidates {
            if !needs_connect {
                return Ok(Some(ResolvedTarget {
                    serial: endpoint,
                    instance_prefix: prefix,
                }));
            }
            match self.adb.connect(&endpoint).await {
                Ok(_) => {
                    return Ok(Some(ResolvedTarget {
                        serial: endpoint,
                        instance_prefix: prefix,
                    }));
                }
                Err(e) => {
                    warn!("adb connect candidate {endpoint} failed: {e}");
                    let (h, p) = parse_host_port_from_serial(&endpoint);
                    if !h.is_empty() && p > 0 && !e.to_string().contains("Pairing required") {
                        self.mdns.evict_endpoint(&h, p);
                    }
                    last_err = Some(e);
                }
            }
        }
        if let Some(err) = last_err {
            return Err(err);
        }
        Ok(None)
    }

    pub async fn disconnect(self: &Arc<Self>) -> anyhow::Result<StatusResponse> {
        let _op = self.session_op_lock.lock().await;
        self.stop_session_locked(true).await;
        {
            let mut guard = self.state.write().await;
            guard.connection_state = ConnectionState::Disconnected;
            guard.device = None;
            guard.last_error = None;
            guard.stream.physical_screen_on = true;
        }
        self.emit_status().await;
        Ok(self.status().await)
    }

    pub async fn unpair(
        self: &Arc<Self>,
        serial_id: Option<String>,
    ) -> anyhow::Result<StatusResponse> {
        let _op = self.session_op_lock.lock().await;
        let requested = serial_id.and_then(|s| {
            let trimmed = s.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });

        let (active_serial, active_serial_id, saved_endpoints) = {
            let guard = self.state.read().await;
            let active_s = guard.device.as_ref().map(|d| d.serial.clone());
            let active_id = guard.device.as_ref().and_then(|d| d.serial_id.clone());
            let eps: Vec<String> = guard
                .config
                .paired_devices
                .iter()
                .filter(|p| !p.last_host.is_empty() && p.last_port > 0)
                .map(|p| format_host_port(&p.last_host, p.last_port))
                .collect();
            (active_s, active_id, eps)
        };

        let effective_target =
            requested.or_else(|| active_serial_id.clone().or_else(|| active_serial.clone()));

        if let Some(target) = effective_target {
            let disconnects_active = active_serial.as_deref() == Some(target.as_str())
                || active_serial_id.as_deref() == Some(target.as_str());
            if disconnects_active {
                self.stop_session_locked(true).await;
            }
            let (cfg, removed) = remove_paired_device_at(&self.config_path, &target)?;
            for dev in removed {
                if !dev.last_host.is_empty() && dev.last_port > 0 {
                    let ep = format_host_port(&dev.last_host, dev.last_port);
                    let _ = self.adb.disconnect(&ep).await;
                }
            }
            {
                let mut guard = self.state.write().await;
                if disconnects_active {
                    guard.connection_state = ConnectionState::Disconnected;
                    guard.device = None;
                    guard.stream.physical_screen_on = true;
                }
                guard.last_error = None;
                guard.config = cfg;
            }
        } else {
            self.stop_session_locked(true).await;
            for ep in saved_endpoints {
                let _ = self.adb.disconnect(&ep).await;
            }
            let cfg = clear_paired_device_at(&self.config_path)?;
            {
                let mut guard = self.state.write().await;
                guard.connection_state = ConnectionState::Disconnected;
                guard.device = None;
                guard.last_error = None;
                guard.stream.physical_screen_on = true;
                guard.config = cfg;
            }
        }

        self.emit_status().await;
        Ok(self.status().await)
    }

    async fn stop_session_locked(&self, disconnect_tcp_transport: bool) {
        let (session_opt, restore_power, prev_serial) = {
            let mut guard = self.state.write().await;
            guard.active_session_id = self.next_session_id.fetch_add(1, Ordering::SeqCst);
            let restore = !guard.stream.physical_screen_on;
            let prev_serial = guard.device.as_ref().map(|d| d.serial.clone());
            guard.stream.physical_screen_on = true;
            (guard.session.take(), restore, prev_serial)
        };
        if let Some(session) = session_opt {
            session.stop(restore_power).await;
        }
        self.stream_hub.clear_cache();
        if disconnect_tcp_transport {
            if let Some(serial) = prev_serial.filter(|s| s.contains(':')) {
                let _ = self.adb.disconnect(&serial).await;
            }
        }
    }

    pub async fn shutdown(self: &Arc<Self>) {
        let _ = self.disconnect().await;
        self.adb.stop_bundled_server_if_running().await;
    }

    async fn active_device_dims(&self) -> anyhow::Result<(u16, u16)> {
        let guard = self.state.read().await;
        let dev = guard
            .device
            .as_ref()
            .ok_or_else(|| anyhow!("no device connected"))?;
        Ok((dev.width as u16, dev.height as u16))
    }

    async fn active_serial(&self) -> anyhow::Result<String> {
        let guard = self.state.read().await;
        guard
            .device
            .as_ref()
            .map(|d| d.serial.clone())
            .ok_or_else(|| anyhow!("no device connected"))
    }

    async fn send_control(&self, bytes: Vec<u8>) -> anyhow::Result<()> {
        let guard = self.state.read().await;
        let session = guard
            .session
            .as_ref()
            .ok_or_else(|| anyhow!("no active mirroring session"))?;
        session.send_control(bytes)
    }

    pub async fn screenshot_png(&self) -> anyhow::Result<Vec<u8>> {
        let serial = self.active_serial().await?;
        self.adb.screencap_png(&serial).await
    }

    pub async fn ui_tree(&self, include_invisible: bool) -> anyhow::Result<Vec<UiNode>> {
        let serial = self.active_serial().await?;
        let xml = self.adb.dump_ui_xml(&serial).await?;
        parse_ui_tree(&xml, include_invisible)
    }

    pub async fn tap(&self, req: TapRequest) -> anyhow::Result<()> {
        let (w, h) = self.active_device_dims().await?;
        let (x, y) = resolve_coords(req.x, req.y, req.normalized, w, h);
        self.send_control(encode_inject_touch(
            AMOTION_EVENT_ACTION_DOWN,
            POINTER_ID_GENERIC_FINGER,
            x,
            y,
            w,
            h,
            1.0,
            AMOTION_EVENT_BUTTON_PRIMARY,
            AMOTION_EVENT_BUTTON_PRIMARY,
        ))
        .await?;
        tokio::time::sleep(Duration::from_millis(25)).await;
        self.send_control(encode_inject_touch(
            AMOTION_EVENT_ACTION_UP,
            POINTER_ID_GENERIC_FINGER,
            x,
            y,
            w,
            h,
            0.0,
            AMOTION_EVENT_BUTTON_PRIMARY,
            0,
        ))
        .await
    }

    pub async fn long_press(&self, req: crate::types::LongPressRequest) -> anyhow::Result<()> {
        let (w, h) = self.active_device_dims().await?;
        let (x, y) = resolve_coords(req.x, req.y, req.normalized, w, h);
        self.send_control(encode_inject_touch(
            AMOTION_EVENT_ACTION_DOWN,
            POINTER_ID_GENERIC_FINGER,
            x,
            y,
            w,
            h,
            1.0,
            AMOTION_EVENT_BUTTON_PRIMARY,
            AMOTION_EVENT_BUTTON_PRIMARY,
        ))
        .await?;
        tokio::time::sleep(Duration::from_millis(req.duration_ms.clamp(100, 5000))).await;
        self.send_control(encode_inject_touch(
            AMOTION_EVENT_ACTION_UP,
            POINTER_ID_GENERIC_FINGER,
            x,
            y,
            w,
            h,
            0.0,
            AMOTION_EVENT_BUTTON_PRIMARY,
            0,
        ))
        .await
    }

    pub async fn swipe(&self, req: SwipeRequest) -> anyhow::Result<()> {
        let (w, h) = self.active_device_dims().await?;
        let (x1, y1) = resolve_coords(req.x1, req.y1, req.normalized, w, h);
        let (x2, y2) = resolve_coords(req.x2, req.y2, req.normalized, w, h);
        let duration = req.duration_ms.clamp(40, 3000);
        let steps = ((duration / 12) as usize).clamp(4, 60);
        let step_delay = Duration::from_millis(duration / steps as u64);

        self.send_control(encode_inject_touch(
            AMOTION_EVENT_ACTION_DOWN,
            POINTER_ID_GENERIC_FINGER,
            x1,
            y1,
            w,
            h,
            1.0,
            AMOTION_EVENT_BUTTON_PRIMARY,
            AMOTION_EVENT_BUTTON_PRIMARY,
        ))
        .await?;

        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            let xi = (x1 as f64 + (x2 - x1) as f64 * t).round() as i32;
            let yi = (y1 as f64 + (y2 - y1) as f64 * t).round() as i32;
            tokio::time::sleep(step_delay).await;
            self.send_control(encode_inject_touch(
                AMOTION_EVENT_ACTION_MOVE,
                POINTER_ID_GENERIC_FINGER,
                xi,
                yi,
                w,
                h,
                1.0,
                0,
                AMOTION_EVENT_BUTTON_PRIMARY,
            ))
            .await?;
        }

        self.send_control(encode_inject_touch(
            AMOTION_EVENT_ACTION_UP,
            POINTER_ID_GENERIC_FINGER,
            x2,
            y2,
            w,
            h,
            0.0,
            AMOTION_EVENT_BUTTON_PRIMARY,
            0,
        ))
        .await
    }

    pub async fn scroll(&self, req: ScrollRequest) -> anyhow::Result<()> {
        let (w, h) = self.active_device_dims().await?;
        let (x, y) = resolve_coords(req.x, req.y, req.normalized, w, h);
        self.send_control(encode_inject_scroll(x, y, w, h, req.dx, req.dy, 0))
            .await
    }

    pub async fn pinch(&self, req: PinchRequest) -> anyhow::Result<()> {
        let (w, h) = self.active_device_dims().await?;
        let (cx, cy) = resolve_coords(req.x, req.y, req.normalized, w, h);
        let scale = req.scale.clamp(0.2, 4.0);
        let min_dim = (w.min(h) as f64) * 0.22;
        let start_half = if scale >= 1.0 {
            min_dim * 0.45
        } else {
            min_dim * 1.15
        };
        let end_half = (start_half * scale).clamp(24.0, min_dim * 1.8);
        let steps = ((req.duration_ms.clamp(60, 2000) / 16) as usize).clamp(4, 30);
        let step_delay = Duration::from_millis(req.duration_ms.clamp(60, 2000) / steps as u64);

        let p1_start = ((cx as f64 - start_half).round() as i32).clamp(0, w as i32 - 1);
        let p2_start = ((cx as f64 + start_half).round() as i32).clamp(0, w as i32 - 1);

        self.send_control(encode_inject_touch(
            AMOTION_EVENT_ACTION_DOWN,
            POINTER_ID_GENERIC_FINGER,
            p1_start,
            cy,
            w,
            h,
            1.0,
            0,
            0,
        ))
        .await?;
        self.send_control(encode_inject_touch(
            AMOTION_EVENT_ACTION_DOWN,
            POINTER_ID_VIRTUAL_FINGER,
            p2_start,
            cy,
            w,
            h,
            1.0,
            0,
            0,
        ))
        .await?;

        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            let half = start_half + (end_half - start_half) * t;
            let p1x = ((cx as f64 - half).round() as i32).clamp(0, w as i32 - 1);
            let p2x = ((cx as f64 + half).round() as i32).clamp(0, w as i32 - 1);
            tokio::time::sleep(step_delay).await;
            self.send_control(encode_inject_touch(
                AMOTION_EVENT_ACTION_MOVE,
                POINTER_ID_GENERIC_FINGER,
                p1x,
                cy,
                w,
                h,
                1.0,
                0,
                0,
            ))
            .await?;
            self.send_control(encode_inject_touch(
                AMOTION_EVENT_ACTION_MOVE,
                POINTER_ID_VIRTUAL_FINGER,
                p2x,
                cy,
                w,
                h,
                1.0,
                0,
                0,
            ))
            .await?;
        }

        let p1_end = ((cx as f64 - end_half).round() as i32).clamp(0, w as i32 - 1);
        let p2_end = ((cx as f64 + end_half).round() as i32).clamp(0, w as i32 - 1);
        self.send_control(encode_inject_touch(
            AMOTION_EVENT_ACTION_UP,
            POINTER_ID_VIRTUAL_FINGER,
            p2_end,
            cy,
            w,
            h,
            0.0,
            0,
            0,
        ))
        .await?;
        self.send_control(encode_inject_touch(
            AMOTION_EVENT_ACTION_UP,
            POINTER_ID_GENERIC_FINGER,
            p1_end,
            cy,
            w,
            h,
            0.0,
            0,
            0,
        ))
        .await
    }

    pub async fn type_text(&self, req: TextRequest) -> anyhow::Result<()> {
        for chunk in split_utf8_chunks(&req.text, INJECT_TEXT_MAX_BYTES) {
            self.send_control(encode_inject_text(chunk)).await?;
        }
        if req.submit {
            self.send_keycode_press(KEYCODE_ENTER).await?;
        }
        Ok(())
    }

    pub async fn key_event(&self, key_name: &str) -> anyhow::Result<()> {
        let keycode = keycode_from_name(key_name)
            .with_context(|| format!("unsupported Android key name: '{key_name}'"))?;
        self.send_keycode_press(keycode).await
    }

    pub async fn send_keycode_press(&self, keycode: u32) -> anyhow::Result<()> {
        self.send_control(encode_inject_keycode(AKEY_EVENT_ACTION_DOWN, keycode, 0, 0))
            .await?;
        self.send_control(encode_inject_keycode(AKEY_EVENT_ACTION_UP, keycode, 0, 0))
            .await
    }

    pub async fn send_back_or_wake(&self) -> anyhow::Result<()> {
        self.send_control(encode_back_or_screen_on(AKEY_EVENT_ACTION_DOWN))
            .await?;
        self.send_control(encode_back_or_screen_on(AKEY_EVENT_ACTION_UP))
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_raw_touch(
        &self,
        action: u8,
        pointer_id: u64,
        x: i32,
        y: i32,
        screen_width: u16,
        screen_height: u16,
        pressure: f32,
        action_button: u32,
        buttons: u32,
    ) -> anyhow::Result<()> {
        self.send_control(encode_inject_touch(
            action,
            pointer_id,
            x,
            y,
            screen_width,
            screen_height,
            pressure,
            action_button,
            buttons,
        ))
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_raw_scroll(
        &self,
        x: i32,
        y: i32,
        screen_width: u16,
        screen_height: u16,
        hscroll: f32,
        vscroll: f32,
        buttons: u32,
    ) -> anyhow::Result<()> {
        self.send_control(encode_inject_scroll(
            x,
            y,
            screen_width,
            screen_height,
            hscroll,
            vscroll,
            buttons,
        ))
        .await
    }

    pub async fn send_raw_key(
        &self,
        action: u8,
        keycode: u32,
        repeat: u32,
        metastate: u32,
    ) -> anyhow::Result<()> {
        self.send_control(encode_inject_keycode(action, keycode, repeat, metastate))
            .await
    }

    pub async fn set_clipboard(&self, text: &str, paste: bool) -> anyhow::Result<()> {
        let seq = self.clipboard_seq.fetch_add(1, Ordering::Relaxed);
        self.send_control(encode_set_clipboard(seq, paste, text))
            .await
    }

    pub async fn launch_app(&self, package_name: &str) -> anyhow::Result<()> {
        let serial = self.active_serial().await?;
        self.adb.launch_app(&serial, package_name).await
    }

    pub async fn set_display_power(&self, on: bool) -> anyhow::Result<StatusResponse> {
        self.send_control(encode_set_display_power(on)).await?;
        {
            let mut guard = self.state.write().await;
            guard.stream.physical_screen_on = on;
        }
        self.emit_status().await;
        Ok(self.status().await)
    }

    pub async fn update_settings(
        self: &Arc<Self>,
        req: SettingsUpdateRequest,
    ) -> anyhow::Result<StatusResponse> {
        let _op = self.session_op_lock.lock().await;
        let (needs_restart, active_serial) = {
            let mut guard = self.state.write().await;
            let mut restart = false;

            if let Some(preset) = req.preset {
                if guard.stream.preset != preset {
                    guard.config.settings.preset = preset;
                    guard.stream.preset = preset;
                    guard.stream.max_size = preset.max_size();
                    guard.stream.max_fps = preset.max_fps();
                    guard.stream.video_bitrate_bps = preset.video_bitrate_bps();
                    restart = true;
                }
            }
            if let Some(audio) = req.audio_enabled {
                if guard.stream.audio_enabled != audio {
                    guard.config.settings.audio_enabled = audio;
                    guard.stream.audio_enabled = audio;
                    restart = true;
                }
            }
            if let Some(clip) = req.clipboard_sync {
                if guard.stream.clipboard_sync != clip {
                    guard.config.settings.clipboard_sync = clip;
                    guard.stream.clipboard_sync = clip;
                    self.clipboard_sync_flag.store(clip, Ordering::Relaxed);
                    restart = true;
                }
            }

            if let Err(e) = save_config_to(&self.config_path, &guard.config) {
                warn!("failed to save updated settings: {e}");
            }

            let serial = guard.device.as_ref().map(|d| d.serial.clone());
            (restart, serial)
        };

        if needs_restart {
            if let Some(serial) = active_serial {
                self.connect_inner(Some(serial), true).await?;
                return Ok(self.status().await);
            }
        }

        self.emit_status().await;
        Ok(self.status().await)
    }
}

struct ResolvedTarget {
    serial: String,
    instance_prefix: Option<String>,
}

fn snapshot_status(guard: &ControllerState) -> StatusResponse {
    StatusResponse {
        state: guard.connection_state,
        device: guard.device.clone(),
        stream: guard.stream.clone(),
        paired_device: guard.config.paired_device.clone(),
        paired_devices: guard.config.paired_devices.clone(),
        last_error: guard.last_error.clone(),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SerialOverrideKind {
    BareHost(String),
    HostPort {
        raw: String,
        host: String,
        port: u16,
    },
    SerialOrSaved(String),
}

fn classify_serial_override(raw: &str) -> SerialOverrideKind {
    let trimmed = raw.trim();
    let unbracketed = trimmed.trim_start_matches('[').trim_end_matches(']');
    if unbracketed.parse::<std::net::IpAddr>().is_ok() {
        return SerialOverrideKind::BareHost(unbracketed.to_string());
    }
    let (host, port) = parse_host_port_from_serial(trimmed);
    if !host.is_empty() && port > 0 {
        return SerialOverrideKind::HostPort {
            raw: trimmed.to_string(),
            host,
            port,
        };
    }
    SerialOverrideKind::SerialOrSaved(trimmed.to_string())
}

pub fn serial_matches_host(serial: &str, host: &str) -> bool {
    !host.is_empty() && parse_host_port_from_serial(serial).0 == host
}

pub fn select_friendly_device_name(
    device_name_setting: Option<&str>,
    marketname: Option<&str>,
    vendor_marketname: Option<&str>,
    model: Option<&str>,
    scrcpy_name: &str,
) -> String {
    fn clean(raw: Option<&str>) -> Option<String> {
        let s = raw?.trim();
        if s.is_empty()
            || s.eq_ignore_ascii_case("null")
            || s.contains('\n')
            || s.contains('\r')
            || s.contains("Exception")
            || s.contains("Error:")
            || s.contains("Failure")
        {
            return None;
        }
        Some(s.to_string())
    }

    clean(device_name_setting)
        .or_else(|| clean(marketname))
        .or_else(|| clean(vendor_marketname))
        .or_else(|| clean(model))
        .or_else(|| clean(Some(scrcpy_name)))
        .unwrap_or_else(|| "Android Device".to_string())
}

pub fn normalize_manufacturer(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        return None;
    }
    let normalized = match trimmed.to_ascii_lowercase().as_str() {
        "samsung" => "Samsung",
        "google" => "Google",
        "xiaomi" => "Xiaomi",
        "oneplus" => "OnePlus",
        "motorola" => "Motorola",
        "nothing" => "Nothing",
        "sony" => "Sony",
        "oppo" => "OPPO",
        "realme" => "realme",
        "vivo" => "vivo",
        _ => return Some(trimmed.to_string()),
    };
    Some(normalized.to_string())
}

fn resolve_coords(x: f64, y: f64, normalized: bool, width: u16, height: u16) -> (i32, i32) {
    let max_x = i32::from(width.saturating_sub(1));
    let max_y = i32::from(height.saturating_sub(1));
    if normalized {
        let px = (x.clamp(0.0, 1.0) * f64::from(width)).round() as i32;
        let py = (y.clamp(0.0, 1.0) * f64::from(height)).round() as i32;
        (px.clamp(0, max_x), py.clamp(0, max_y))
    } else {
        (
            (x.round() as i32).clamp(0, max_x),
            (y.round() as i32).clamp(0, max_y),
        )
    }
}

fn parse_host_port_from_serial(serial: &str) -> (String, u16) {
    if let Some((raw_host, raw_port)) = serial.rsplit_once(':') {
        if let Ok(port) = raw_port.parse::<u16>() {
            let host = raw_host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_string();
            return (host, port);
        }
    }
    (String::new(), 0)
}

fn resolve_last_host_port(
    parsed_host: &str,
    parsed_port: u16,
    hw_serial: &str,
    previous: Option<&PairedDevice>,
) -> (String, u16) {
    if !parsed_host.is_empty() && parsed_port > 0 {
        return (parsed_host.to_string(), parsed_port);
    }
    if let Some(prev) = previous.filter(|p| p.serial_id == hw_serial) {
        return (prev.last_host.clone(), prev.last_port);
    }
    (String::new(), 0)
}

fn extract_adb_prefix(instance_name: &str) -> Option<String> {
    if let Some(rest) = instance_name.strip_prefix("adb-") {
        if let Some((id, _)) = rest.rsplit_once('-') {
            return Some(format!("adb-{id}"));
        }
    }
    Some(instance_name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_last_host_port_for_mdns_serial() {
        let prev = PairedDevice {
            name: "Pixel 10".to_string(),
            serial_id: "58111FDCR0039T".to_string(),
            last_host: "192.168.1.8".to_string(),
            last_port: 41079,
            mdns_instance_prefix: Some("adb-58111FDCR0039T".to_string()),
            android_version: "17".to_string(),
            manufacturer: Some("Google".to_string()),
        };

        assert_eq!(
            resolve_last_host_port("", 0, "58111FDCR0039T", Some(&prev)),
            ("192.168.1.8".to_string(), 41079)
        );
        assert_eq!(
            resolve_last_host_port("192.168.1.9", 45555, "58111FDCR0039T", Some(&prev)),
            ("192.168.1.9".to_string(), 45555)
        );
        assert_eq!(
            resolve_last_host_port("", 0, "DIFFERENT_SERIAL", Some(&prev)),
            (String::new(), 0)
        );
    }

    #[test]
    fn matches_exact_host_without_ipv4_prefix_collisions() {
        assert!(serial_matches_host("192.168.1.10:41234", "192.168.1.10"));
        assert!(!serial_matches_host("192.168.1.10:41234", "192.168.1.1"));
        assert!(!serial_matches_host("R5CX123456A", "192.168.1.1"));
        assert!(!serial_matches_host("192.168.1.10:41234", ""));
    }

    #[test]
    fn extracts_adb_prefix_preserving_hyphens_in_serial() {
        assert_eq!(
            extract_adb_prefix("adb-R5CX-1234-aBc123"),
            Some("adb-R5CX-1234".to_string())
        );
        assert_eq!(
            extract_adb_prefix("adb-58111FDCR0039T-fbVHB1"),
            Some("adb-58111FDCR0039T".to_string())
        );
    }

    #[test]
    fn classifies_serial_override_variants() {
        assert_eq!(
            classify_serial_override("192.168.1.55"),
            SerialOverrideKind::BareHost("192.168.1.55".to_string())
        );
        assert_eq!(
            classify_serial_override("fe80::1"),
            SerialOverrideKind::BareHost("fe80::1".to_string())
        );
        assert_eq!(
            classify_serial_override("192.168.1.55:39101"),
            SerialOverrideKind::HostPort {
                raw: "192.168.1.55:39101".to_string(),
                host: "192.168.1.55".to_string(),
                port: 39101
            }
        );
        assert_eq!(
            classify_serial_override("[2001:db8::1]:39101"),
            SerialOverrideKind::HostPort {
                raw: "[2001:db8::1]:39101".to_string(),
                host: "2001:db8::1".to_string(),
                port: 39101
            }
        );
        assert_eq!(
            classify_serial_override("R5CX123456A"),
            SerialOverrideKind::SerialOrSaved("R5CX123456A".to_string())
        );
    }

    #[test]
    fn selects_friendly_android_device_name_and_normalizes_manufacturer() {
        assert_eq!(
            select_friendly_device_name(
                Some("Galaxy S25 Ultra"),
                None,
                None,
                Some("SM-S938B"),
                "SM-S938B"
            ),
            "Galaxy S25 Ultra"
        );
        assert_eq!(
            select_friendly_device_name(
                Some("null"),
                Some("Xiaomi 15"),
                None,
                Some("24129PN74G"),
                "24129PN74G"
            ),
            "Xiaomi 15"
        );
        assert_eq!(
            select_friendly_device_name(
                Some("SecurityException: denied"),
                Some("  "),
                None,
                Some("null"),
                ""
            ),
            "Android Device"
        );
        assert_eq!(
            normalize_manufacturer("samsung"),
            Some("Samsung".to_string())
        );
        assert_eq!(
            normalize_manufacturer("oneplus"),
            Some("OnePlus".to_string())
        );
        assert_eq!(normalize_manufacturer("null"), None);
        assert_eq!(
            normalize_manufacturer("Fairphone"),
            Some("Fairphone".to_string())
        );
    }
}
