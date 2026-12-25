import "./styles.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { LogicalSize } from "@tauri-apps/api/dpi";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { AudioPlayer } from "./audioPlayer";
import { InputHandler } from "./inputHandler";
import { VideoPlayer } from "./videoPlayer";

interface DeviceInfo {
  name: string;
  serial: string;
  serial_id?: string | null;
  manufacturer?: string | null;
  android_version: string;
  width: number;
  height: number;
  orientation: "portrait" | "landscape";
}

interface StreamSettings {
  preset: "native" | "sharp" | "balanced" | "low-bandwidth";
  max_size: number;
  max_fps: number;
  video_bitrate_bps: number;
  audio_enabled: boolean;
  clipboard_sync: boolean;
  physical_screen_on: boolean;
}

interface PairedDevice {
  name: string;
  serial_id: string;
  last_host: string;
  last_port: number;
  mdns_instance_prefix?: string | null;
  android_version: string;
  manufacturer?: string | null;
}

interface StatusResponse {
  state: "disconnected" | "discovering" | "connecting" | "connected" | "error";
  device: DeviceInfo | null;
  stream: StreamSettings;
  paired_device: PairedDevice | null;
  paired_devices: PairedDevice[];
  last_error?: string | null;
}

interface DiscoveredService {
  kind: "connect" | "pairing";
  instance_name: string;
  host: string;
  port: number;
  device_name?: string | null;
}

interface DiscoveryResult {
  connect_services: DiscoveredService[];
  pairing_services: DiscoveredService[];
  adb_devices: Array<{
    serial: string;
    state: string;
    model?: string | null;
  }>;
}

const appWindow = getCurrentWindow();
const statusDot = document.getElementById("status-dot") as HTMLSpanElement;
const deviceTitle = document.getElementById("device-title") as HTMLSpanElement;
const streamMetrics = document.getElementById("stream-metrics") as HTMLSpanElement;
const overlayPanel = document.getElementById("overlay-panel") as HTMLDivElement;
const overlayHeading = document.getElementById("overlay-heading") as HTMLHeadingElement;
const overlaySubtitle = document.getElementById("overlay-subtitle") as HTMLParagraphElement;
const errorBanner = document.getElementById("error-banner") as HTMLDivElement;
const connectedWarning = document.getElementById("connected-warning") as HTMLDivElement;
const connectedWarningText = document.getElementById("connected-warning-text") as HTMLSpanElement;
const btnDismissWarning = document.getElementById("btn-dismiss-warning") as HTMLButtonElement;
const savedSection = document.getElementById("saved-section") as HTMLElement;
const savedList = document.getElementById("saved-list") as HTMLDivElement;
const connectSection = document.getElementById("connect-section") as HTMLElement;
const connectList = document.getElementById("connect-list") as HTMLDivElement;
const pairingSection = document.getElementById("pairing-section") as HTMLElement;
const pairingList = document.getElementById("pairing-list") as HTMLDivElement;
const phoneBezel = document.getElementById("phone-bezel") as HTMLDivElement;
const canvas = document.getElementById("mirror-canvas") as HTMLCanvasElement;

const btnMinimize = document.getElementById("btn-minimize") as HTMLButtonElement;
const btnClose = document.getElementById("btn-close") as HTMLButtonElement;
const btnScan = document.getElementById("btn-scan") as HTMLButtonElement;
const btnScanLabel = document.getElementById("btn-scan-label") as HTMLSpanElement;
const btnAutoConnect = document.getElementById("btn-auto-connect") as HTMLButtonElement;
const manualPairDetails = document.getElementById("manual-pair-details") as HTMLDetailsElement;
const manualPairForm = document.getElementById("manual-pair-form") as HTMLFormElement;
const manualConnectForm = document.getElementById("manual-connect-form") as HTMLFormElement;
const connectSerialInput = document.getElementById("connect-serial") as HTMLInputElement;

const tbBack = document.getElementById("tb-back") as HTMLButtonElement;
const tbHome = document.getElementById("tb-home") as HTMLButtonElement;
const tbRecents = document.getElementById("tb-recents") as HTMLButtonElement;
const tbScreen = document.getElementById("tb-screen") as HTMLButtonElement;
const tbAudio = document.getElementById("tb-audio") as HTMLButtonElement;
const tbClipboard = document.getElementById("tb-clipboard") as HTMLButtonElement;
const tbPreset = document.getElementById("tb-preset") as HTMLSelectElement;
const tbFullscreen = document.getElementById("tb-fullscreen") as HTMLButtonElement;
const tbDisconnect = document.getElementById("tb-disconnect") as HTMLButtonElement;
const tbUnpair = document.getElementById("tb-unpair") as HTMLButtonElement;

const audioPlayer = new AudioPlayer();
const inputHandler = new InputHandler(canvas, audioPlayer);

let currentStatus: StatusResponse | null = null;
let previousState: StatusResponse["state"] | null = null;
let lastDiscovery: DiscoveryResult | null = null;
let lastLayoutKey: string | null = null;
let dismissedWarning: string | null = null;
let currentFps = 0;
let discoveryInFlight = false;
let pendingDiscovery: { silent: boolean; forceRefresh: boolean } | null = null;
let discoveryLoopPromise: Promise<void> | null = null;
let discoveryEpoch = 0;
let autoScanTimer: number | null = null;
let lastPairingSignature = "";

const videoPlayer = new VideoPlayer(
  canvas,
  audioPlayer,
  (dims) => {
    inputHandler.setDeviceState(true, dims.width, dims.height);
    updateMetrics(dims.width, dims.height);
    void applyOrientationLayout(dims.orientation, dims.width, dims.height);
  },
  (fps) => {
    currentFps = fps;
    const dev = currentStatus?.device;
    if (dev) {
      updateMetrics(dev.width, dev.height);
    }
  }
);

function updateMetrics(width: number, height: number): void {
  if (!currentStatus || currentStatus.state !== "connected") {
    streamMetrics.hidden = true;
    return;
  }
  streamMetrics.hidden = false;
  streamMetrics.textContent =
    currentFps > 0 ? `${width}x${height} · ${currentFps} fps` : `${width}x${height}`;
}

async function applyOrientationLayout(
  orientation: "portrait" | "landscape",
  width: number,
  height: number
): Promise<void> {
  phoneBezel.classList.toggle("portrait", orientation === "portrait");
  phoneBezel.classList.toggle("landscape", orientation === "landscape");

  const aspect =
    width > 0 && height > 0 ? width / height : orientation === "portrait" ? 0.445 : 2.24;
  const layoutKey = `${orientation}:${Math.round(aspect * 20)}`;
  if (lastLayoutKey === layoutKey) return;
  lastLayoutKey = layoutKey;

  try {
    if (await appWindow.isFullscreen()) return;
    const availW = window.screen.availWidth || 1440;
    const availH = window.screen.availHeight || 900;
    const maxWinW = Math.max(720, Math.round(availW * 0.85));
    const maxWinH = Math.max(600, Math.round(availH * 0.85));

    if (orientation === "landscape") {
      const targetH = aspect < 1.75 ? Math.min(maxWinH, 680) : Math.min(maxWinH, 500);
      const rawW = (targetH - 92) * aspect + 40;
      const targetW = Math.round(Math.max(720, Math.min(maxWinW, rawW)));
      await appWindow.setSize(new LogicalSize(targetW, targetH));
    } else {
      const isWidePortrait = aspect >= 0.6;
      const baseW = isWidePortrait ? 580 : 410;
      const targetW = Math.round(Math.max(360, Math.min(maxWinW, baseW)));
      const rawH = (targetW - 32) / aspect + 92;
      const targetH = Math.round(Math.max(640, Math.min(maxWinH, rawH)));
      await appWindow.setSize(new LogicalSize(targetW, targetH));
    }
  } catch {
    // Ignore window resize errors in restricted environments
  }
}

function getSavedDevices(status: StatusResponse | null): PairedDevice[] {
  if (!status) return [];
  if (Array.isArray(status.paired_devices) && status.paired_devices.length > 0) {
    return status.paired_devices;
  }
  return status.paired_device ? [status.paired_device] : [];
}

function normalizeHost(host: string): string {
  return host.trim().replace(/^\[|\]$/g, "");
}

function formatEndpoint(host: string, port: number): string {
  const clean = normalizeHost(host);
  return clean.includes(":") ? `[${clean}]:${port}` : `${clean}:${port}`;
}

function extractHostFromSerial(serial: string): string {
  const idx = serial.lastIndexOf(":");
  if (idx <= 0) return "";
  return normalizeHost(serial.slice(0, idx));
}

function matchesSavedDevice(svc: DiscoveredService, dev: PairedDevice): boolean {
  if (dev.mdns_instance_prefix && svc.instance_name.startsWith(dev.mdns_instance_prefix)) {
    return true;
  }
  const savedHost = normalizeHost(dev.last_host || "");
  return Boolean(savedHost) && normalizeHost(svc.host) === savedHost;
}

function matchesSavedAdbDevice(
  adb: DiscoveryResult["adb_devices"][number],
  dev: PairedDevice
): boolean {
  if (adb.serial === dev.serial_id) return true;
  if (dev.mdns_instance_prefix && adb.serial.startsWith(dev.mdns_instance_prefix)) {
    return true;
  }
  const savedHost = normalizeHost(dev.last_host || "");
  if (savedHost) {
    const host = extractHostFromSerial(adb.serial);
    if (host && host === savedHost) return true;
  }
  return false;
}

function findLiveEndpointForSaved(dev: PairedDevice): string | null {
  if (!lastDiscovery) return null;
  const svc = lastDiscovery.connect_services.find((s) => matchesSavedDevice(s, dev));
  if (svc) {
    return formatEndpoint(svc.host, svc.port);
  }
  const adb = lastDiscovery.adb_devices.find(
    (d) => d.state === "device" && matchesSavedAdbDevice(d, dev)
  );
  return adb ? adb.serial : null;
}

function updateDisconnectedTitle(): void {
  if (!currentStatus) return;
  if (currentStatus.state === "connected" || currentStatus.state === "connecting") {
    return;
  }
  const saved = getSavedDevices(currentStatus);
  if (saved.length === 1) {
    const isOnline = Boolean(findLiveEndpointForSaved(saved[0]));
    deviceTitle.textContent = `${saved[0].name} (${isOnline ? "Online" : "Offline"})`;
  } else {
    deviceTitle.textContent = "Pixel Mirror";
  }
}

function clearDiscoveryState(): void {
  lastDiscovery = null;
  discoveryEpoch += 1;
  lastPairingSignature = "";
  connectList.innerHTML = "";
  connectSection.hidden = true;
  pairingList.innerHTML = "";
  pairingSection.hidden = true;
}

function setRefreshButtonBusy(busy: boolean): void {
  btnScan.disabled = busy;
  btnScan.classList.toggle("is-spinning", busy);
  btnScanLabel.textContent = busy ? "Refreshing…" : "Refresh";
}

function renderSavedDevices(): void {
  const saved = getSavedDevices(currentStatus);
  savedSection.hidden = saved.length === 0;
  savedList.innerHTML = "";

  for (const dev of saved) {
    const liveEndpoint = findLiveEndpointForSaved(dev);
    const item = document.createElement("div");
    item.className = "device-item";

    const row = document.createElement("div");
    row.className = "device-item-row";

    const meta = document.createElement("div");
    meta.className = "device-meta";

    const nameRow = document.createElement("div");
    nameRow.className = "device-name-row";
    const name = document.createElement("div");
    name.className = "device-name";
    name.textContent = dev.name;
    const badge = document.createElement("span");
    badge.className = liveEndpoint ? "online-badge" : "offline-badge";
    badge.textContent = liveEndpoint ? "Online" : "Offline";
    nameRow.append(name, badge);

    const ep = document.createElement("div");
    ep.className = "device-ep";
    const details = [`Android ${dev.android_version}`];
    if (liveEndpoint) {
      details.push(liveEndpoint);
    } else if (dev.last_host && dev.last_port > 0) {
      details.push(formatEndpoint(dev.last_host, dev.last_port));
    } else {
      details.push(dev.serial_id);
    }
    ep.textContent = details.join(" · ");
    meta.append(nameRow, ep);

    const actions = document.createElement("div");
    actions.className = "device-actions";

    const connectBtn = document.createElement("button");
    connectBtn.className = liveEndpoint ? "btn btn-primary" : "btn btn-secondary";
    connectBtn.textContent = "Connect";
    connectBtn.onclick = () => void connectWithSerial(liveEndpoint ?? dev.serial_id, connectBtn);

    const forgetBtn = document.createElement("button");
    forgetBtn.className = "btn-icon-danger";
    forgetBtn.title = `Forget ${dev.name}`;
    forgetBtn.setAttribute("aria-label", `Forget ${dev.name}`);
    forgetBtn.textContent = "×";
    forgetBtn.onclick = async () => {
      forgetBtn.disabled = true;
      try {
        const st = await invoke<StatusResponse>("unpair_device", {
          serialId: dev.serial_id,
        });
        renderStatus(st);
        await runDiscovery(true, true);
      } catch (err) {
        errorBanner.hidden = false;
        errorBanner.textContent = String(err);
      } finally {
        forgetBtn.disabled = false;
      }
    };

    actions.append(connectBtn, forgetBtn);
    row.append(meta, actions);
    item.append(row);
    savedList.append(item);
  }
}

function renderStatus(status: StatusResponse): void {
  const prevState = previousState;
  previousState = status.state;
  currentStatus = status;
  const saved = getSavedDevices(status);

  const droppedFromConnected =
    prevState === "connected" &&
    (status.state === "disconnected" || status.state === "error");

  if (droppedFromConnected) {
    clearDiscoveryState();
  }

  statusDot.className = `status-dot status-${status.state}`;
  tbPreset.value = status.stream.preset;
  tbAudio.classList.toggle("active", status.stream.audio_enabled);
  tbClipboard.classList.toggle("active", status.stream.clipboard_sync);
  tbScreen.classList.toggle("active", !status.stream.physical_screen_on);
  audioPlayer.setEnabled(status.stream.audio_enabled);

  if (status.state === "connected" && status.device) {
    deviceTitle.textContent = `${status.device.name} · Android ${status.device.android_version}`;
    overlayPanel.hidden = true;
    tbDisconnect.disabled = false;
    tbUnpair.disabled = false;
    inputHandler.setDeviceState(true, status.device.width, status.device.height);
    updateMetrics(status.device.width, status.device.height);
    void applyOrientationLayout(
      status.device.orientation,
      status.device.width,
      status.device.height
    );

    if (status.last_error && status.last_error !== dismissedWarning) {
      connectedWarningText.textContent = status.last_error;
      connectedWarning.hidden = false;
    } else {
      connectedWarning.hidden = true;
    }
  } else {
    videoPlayer.clearCanvas();
    audioPlayer.reset();
    inputHandler.setDeviceState(false);
    lastLayoutKey = null;
    currentFps = 0;
    dismissedWarning = null;
    connectedWarning.hidden = true;
    streamMetrics.hidden = true;
    overlayPanel.hidden = false;
    tbDisconnect.disabled = true;
    tbUnpair.disabled = saved.length === 0;

    if (status.state === "connecting") {
      deviceTitle.textContent = "Connecting…";
      overlayHeading.textContent = "Connecting to Android device…";
      overlaySubtitle.textContent =
        "Starting secure scrcpy stream over Wireless Debugging.";
    } else if (saved.length === 1) {
      updateDisconnectedTitle();
      overlayHeading.textContent = `Reconnect ${saved[0].name}`;
      overlaySubtitle.textContent =
        "Turn on Wireless Debugging in Developer Options on your Android device, then click Connect or Refresh.";
    } else if (saved.length > 1) {
      updateDisconnectedTitle();
      overlayHeading.textContent = "Select an Android device";
      overlaySubtitle.textContent =
        "Choose a saved device below, or click Refresh to discover and pair another Android device.";
    } else {
      updateDisconnectedTitle();
      overlayHeading.textContent = "Connect an Android device";
      overlaySubtitle.textContent =
        "Enable Wireless Debugging in Developer Options on your Android device (Android 11+), then pair once or connect automatically over Wi-Fi.";
    }

    if (status.last_error) {
      errorBanner.hidden = false;
      errorBanner.textContent = status.last_error;
    } else {
      errorBanner.hidden = true;
      errorBanner.textContent = "";
    }

    renderSavedDevices();
    if (lastDiscovery) {
      renderDiscoveredDevices(lastDiscovery);
    }
  }

  syncAutoDiscovery(status.state);

  if (droppedFromConnected) {
    void runDiscovery(true, true);
  }
}

function syncAutoDiscovery(state: StatusResponse["state"]): void {
  const shouldPoll = state === "disconnected" || state === "error";
  if (shouldPoll && autoScanTimer === null) {
    autoScanTimer = window.setInterval(() => {
      if (
        !discoveryInFlight &&
        currentStatus &&
        (currentStatus.state === "disconnected" || currentStatus.state === "error")
      ) {
        void runDiscovery(true, false);
      }
    }, 4000);
  } else if (!shouldPoll && autoScanTimer !== null) {
    window.clearInterval(autoScanTimer);
    autoScanTimer = null;
  }
}

async function runDiscovery(silent = false, forceRefresh = false): Promise<void> {
  if (discoveryInFlight) {
    if (!silent || forceRefresh) {
      pendingDiscovery = {
        silent: pendingDiscovery ? pendingDiscovery.silent && silent : silent,
        forceRefresh: (pendingDiscovery?.forceRefresh ?? false) || forceRefresh,
      };
      if (!silent) {
        setRefreshButtonBusy(true);
      }
    }
    if (discoveryLoopPromise) {
      await discoveryLoopPromise;
    }
    return;
  }

  discoveryInFlight = true;
  let currentSilent = silent;
  let currentForce = forceRefresh;

  const execute = async (): Promise<void> => {
    try {
      while (true) {
        setRefreshButtonBusy(!currentSilent);
        const epochAtStart = discoveryEpoch;
        try {
          const res = await invoke<DiscoveryResult>("discover_devices", {
            waitMs: currentSilent ? 500 : 900,
            forceRefresh: currentForce,
          });
          if (epochAtStart === discoveryEpoch) {
            renderDiscovery(res);
          }
        } catch (err) {
          if (!currentSilent) {
            errorBanner.hidden = false;
            errorBanner.textContent = String(err);
          }
        }

        if (pendingDiscovery) {
          const next = pendingDiscovery;
          pendingDiscovery = null;
          currentSilent = next.silent;
          currentForce = next.forceRefresh;
        } else {
          break;
        }
      }
    } finally {
      discoveryInFlight = false;
      discoveryLoopPromise = null;
      setRefreshButtonBusy(false);
    }
  };

  discoveryLoopPromise = execute();
  await discoveryLoopPromise;
}

function renderDiscoveredDevices(res: DiscoveryResult): void {
  connectList.innerHTML = "";
  const saved = getSavedDevices(currentStatus);

  const unsavedConnectServices = res.connect_services.filter(
    (svc) => !saved.some((p) => matchesSavedDevice(svc, p))
  );

  const seenEndpoints = new Set<string>();
  for (const svc of res.connect_services) {
    seenEndpoints.add(formatEndpoint(svc.host, svc.port));
    seenEndpoints.add(`${svc.host}:${svc.port}`);
  }

  const unsavedAdbDevices = res.adb_devices.filter((dev) => {
    if (dev.state !== "device") return false;
    if (seenEndpoints.has(dev.serial)) return false;
    if (saved.some((p) => matchesSavedAdbDevice(dev, p))) return false;
    return true;
  });

  const hasConnect =
    unsavedConnectServices.length > 0 || unsavedAdbDevices.length > 0;
  connectSection.hidden = !hasConnect;

  for (const svc of unsavedConnectServices) {
    const displayName = svc.device_name || svc.instance_name;
    const endpoint = formatEndpoint(svc.host, svc.port);

    const item = document.createElement("div");
    item.className = "device-item";
    const row = document.createElement("div");
    row.className = "device-item-row";

    const meta = document.createElement("div");
    meta.className = "device-meta";
    const name = document.createElement("div");
    name.className = "device-name";
    name.textContent = displayName;
    const ep = document.createElement("div");
    ep.className = "device-ep";
    ep.textContent = endpoint;
    meta.append(name, ep);

    const btn = document.createElement("button");
    btn.className = "btn btn-primary";
    btn.textContent = "Connect";
    btn.onclick = () => void connectWithSerial(endpoint, btn);

    row.append(meta, btn);
    item.append(row);
    connectList.append(item);
  }

  for (const dev of unsavedAdbDevices) {
    const item = document.createElement("div");
    item.className = "device-item";
    const row = document.createElement("div");
    row.className = "device-item-row";

    const meta = document.createElement("div");
    meta.className = "device-meta";
    const name = document.createElement("div");
    name.className = "device-name";
    name.textContent = dev.model || dev.serial;
    const ep = document.createElement("div");
    ep.className = "device-ep";
    ep.textContent = dev.serial;
    meta.append(name, ep);

    const btn = document.createElement("button");
    btn.className = "btn btn-secondary";
    btn.textContent = "Connect";
    btn.onclick = () => void connectWithSerial(dev.serial, btn);

    row.append(meta, btn);
    item.append(row);
    connectList.append(item);
  }
}

function renderDiscovery(res: DiscoveryResult): void {
  lastDiscovery = res;
  renderSavedDevices();
  updateDisconnectedTitle();
  renderDiscoveredDevices(res);

  const pairingSig = res.pairing_services
    .map((s) => `${s.instance_name}@${s.host}:${s.port}`)
    .join("|");
  const typingInPairing =
    document.activeElement instanceof HTMLElement &&
    pairingList.contains(document.activeElement);

  pairingSection.hidden = res.pairing_services.length === 0;
  if (typingInPairing && pairingSig === lastPairingSignature) {
    return;
  }
  lastPairingSignature = pairingSig;
  pairingList.innerHTML = "";

  for (const svc of res.pairing_services) {
    const item = document.createElement("div");
    item.className = "device-item";

    const meta = document.createElement("div");
    meta.className = "device-meta";
    const name = document.createElement("div");
    name.className = "device-name";
    name.textContent = `Pairing: ${svc.instance_name}`;
    const ep = document.createElement("div");
    ep.className = "device-ep";
    ep.textContent = `${svc.host}:${svc.port}`;
    meta.append(name, ep);

    const form = document.createElement("form");
    form.className = "input-row";
    const input = document.createElement("input");
    input.type = "text";
    input.inputMode = "numeric";
    input.maxLength = 6;
    input.placeholder = "6-digit code";
    input.required = true;
    const btn = document.createElement("button");
    btn.type = "submit";
    btn.className = "btn btn-primary";
    btn.textContent = "Pair";
    form.append(input, btn);

    form.onsubmit = async (ev) => {
      ev.preventDefault();
      btn.disabled = true;
      btn.textContent = "Pairing…";
      try {
        await invoke("pair_device", {
          host: svc.host,
          port: svc.port,
          code: input.value.trim(),
        });
        const connected = await connectWithSerial(svc.host);
        if (!connected) {
          promptDirectConnectForHost(svc.host);
        }
      } catch (err) {
        errorBanner.hidden = false;
        errorBanner.textContent = String(err);
      } finally {
        btn.disabled = false;
        btn.textContent = "Pair";
      }
    };

    item.append(meta, form);
    pairingList.append(item);
  }
}

function promptDirectConnectForHost(host: string): void {
  const cleanHost = host.trim().replace(/^\[|\]$/g, "");
  if (!cleanHost) return;
  const prefix = cleanHost.includes(":") ? `[${cleanHost}]:` : `${cleanHost}:`;
  manualPairDetails.open = true;
  connectSerialInput.value = prefix;
  connectSerialInput.focus();
  connectSerialInput.setSelectionRange(prefix.length, prefix.length);
}

async function connectWithSerial(
  serial: string | null,
  triggerBtn?: HTMLButtonElement
): Promise<boolean> {
  errorBanner.hidden = true;
  const prevText = triggerBtn?.textContent ?? "";
  if (triggerBtn) {
    triggerBtn.disabled = true;
    triggerBtn.textContent = "Connecting…";
  }
  try {
    const st = await invoke<StatusResponse>("connect_device", { serial });
    renderStatus(st);
    return true;
  } catch (err) {
    errorBanner.hidden = false;
    errorBanner.textContent = String(err);
    void runDiscovery(true, true);
    return false;
  } finally {
    if (triggerBtn) {
      triggerBtn.disabled = false;
      triggerBtn.textContent = prevText;
    }
  }
}

async function bootstrap(): Promise<void> {
  btnMinimize.onclick = () => void appWindow.minimize();
  btnClose.onclick = () => void appWindow.close();
  btnDismissWarning.onclick = () => {
    dismissedWarning = currentStatus?.last_error ?? null;
    connectedWarning.hidden = true;
  };

  btnScan.onclick = () => void runDiscovery(false, true);
  btnAutoConnect.onclick = () => void connectWithSerial(null, btnAutoConnect);

  manualPairForm.onsubmit = async (ev) => {
    ev.preventDefault();
    const submitBtn = manualPairForm.querySelector('button[type="submit"]') as HTMLButtonElement | null;
    const prevText = submitBtn?.textContent ?? "Pair & Connect";
    const host = (document.getElementById("pair-host") as HTMLInputElement).value.trim();
    const port = Number((document.getElementById("pair-port") as HTMLInputElement).value.trim());
    const code = (document.getElementById("pair-code") as HTMLInputElement).value.trim();
    errorBanner.hidden = true;
    if (submitBtn) {
      submitBtn.disabled = true;
      submitBtn.textContent = "Pairing…";
    }
    try {
      await invoke("pair_device", { host, port, code });
      if (submitBtn) {
        submitBtn.textContent = "Connecting…";
      }
      const connected = await connectWithSerial(host);
      if (!connected) {
        promptDirectConnectForHost(host);
      }
    } catch (err) {
      errorBanner.hidden = false;
      errorBanner.textContent = String(err);
    } finally {
      if (submitBtn) {
        submitBtn.disabled = false;
        submitBtn.textContent = prevText;
      }
    }
  };

  manualConnectForm.onsubmit = async (ev) => {
    ev.preventDefault();
    const submitBtn = manualConnectForm.querySelector('button[type="submit"]') as HTMLButtonElement | null;
    const serial = connectSerialInput.value.trim();
    await connectWithSerial(serial || null, submitBtn ?? undefined);
  };

  tbBack.onclick = () => void invoke("send_named_key", { key: "back" });
  tbHome.onclick = () => void invoke("send_named_key", { key: "home" });
  tbRecents.onclick = () => void invoke("send_named_key", { key: "recents" });

  tbScreen.onclick = async () => {
    if (!currentStatus) return;
    const nextOn = !currentStatus.stream.physical_screen_on;
    try {
      const st = await invoke<StatusResponse>("set_display_power", { on: nextOn });
      renderStatus(st);
    } catch (err) {
      errorBanner.hidden = false;
      errorBanner.textContent = String(err);
    }
  };

  tbAudio.onclick = async () => {
    if (!currentStatus) return;
    const nextAudio = !currentStatus.stream.audio_enabled;
    audioPlayer.setEnabled(nextAudio);
    audioPlayer.unlock();
    const st = await invoke<StatusResponse>("update_settings", {
      req: { audio_enabled: nextAudio },
    });
    renderStatus(st);
  };

  tbClipboard.onclick = async () => {
    if (!currentStatus) return;
    const st = await invoke<StatusResponse>("update_settings", {
      req: { clipboard_sync: !currentStatus.stream.clipboard_sync },
    });
    renderStatus(st);
  };

  tbPreset.onchange = async () => {
    const st = await invoke<StatusResponse>("update_settings", {
      req: { preset: tbPreset.value },
    });
    renderStatus(st);
  };

  tbFullscreen.onclick = async () => {
    const fs = await appWindow.isFullscreen();
    await appWindow.setFullscreen(!fs);
    tbFullscreen.classList.toggle("active", !fs);
  };

  tbDisconnect.onclick = async () => {
    tbDisconnect.disabled = true;
    try {
      const st = await invoke<StatusResponse>("disconnect_device");
      renderStatus(st);
      if (!discoveryInFlight) {
        await runDiscovery(true, true);
      }
    } catch (err) {
      errorBanner.hidden = false;
      errorBanner.textContent = String(err);
    }
  };

  tbUnpair.onclick = async () => {
    try {
      const st = await invoke<StatusResponse>("unpair_device", {
        serialId: currentStatus?.device?.serial_id ?? null,
      });
      renderStatus(st);
      if (!discoveryInFlight) {
        await runDiscovery(true, true);
      }
    } catch (err) {
      errorBanner.hidden = false;
      errorBanner.textContent = String(err);
    }
  };

  await listen<StatusResponse>("pixel-mirror://status", (ev) => {
    renderStatus(ev.payload);
  });

  const [status, streamInfo] = await Promise.all([
    invoke<StatusResponse>("get_status"),
    invoke<{ ws_url: string }>("get_stream_info"),
  ]);
  renderStatus(status);
  videoPlayer.start(streamInfo.ws_url);
  if (status.state !== "connected") {
    void runDiscovery(false, true);
  }
}

void bootstrap();
