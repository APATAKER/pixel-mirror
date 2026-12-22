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
}

interface StatusResponse {
  state: "disconnected" | "discovering" | "connecting" | "connected" | "error";
  device: DeviceInfo | null;
  stream: StreamSettings;
  paired_device: PairedDevice | null;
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
const connectSection = document.getElementById("connect-section") as HTMLElement;
const connectList = document.getElementById("connect-list") as HTMLDivElement;
const pairingSection = document.getElementById("pairing-section") as HTMLElement;
const pairingList = document.getElementById("pairing-list") as HTMLDivElement;
const phoneBezel = document.getElementById("phone-bezel") as HTMLDivElement;
const canvas = document.getElementById("mirror-canvas") as HTMLCanvasElement;

const btnMinimize = document.getElementById("btn-minimize") as HTMLButtonElement;
const btnClose = document.getElementById("btn-close") as HTMLButtonElement;
const btnScan = document.getElementById("btn-scan") as HTMLButtonElement;
const btnAutoConnect = document.getElementById("btn-auto-connect") as HTMLButtonElement;
const manualPairForm = document.getElementById("manual-pair-form") as HTMLFormElement;
const manualConnectForm = document.getElementById("manual-connect-form") as HTMLFormElement;

const tbBack = document.getElementById("tb-back") as HTMLButtonElement;
const tbHome = document.getElementById("tb-home") as HTMLButtonElement;
const tbRecents = document.getElementById("tb-recents") as HTMLButtonElement;
const tbScreen = document.getElementById("tb-screen") as HTMLButtonElement;
const tbAudio = document.getElementById("tb-audio") as HTMLButtonElement;
const tbClipboard = document.getElementById("tb-clipboard") as HTMLButtonElement;
const tbPreset = document.getElementById("tb-preset") as HTMLSelectElement;
const tbFullscreen = document.getElementById("tb-fullscreen") as HTMLButtonElement;
const tbUnpair = document.getElementById("tb-unpair") as HTMLButtonElement;

const audioPlayer = new AudioPlayer();
const inputHandler = new InputHandler(canvas, audioPlayer);

let currentStatus: StatusResponse | null = null;
let lastOrientation: "portrait" | "landscape" | null = null;
let currentFps = 0;
let discoveryInFlight = false;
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

  if (lastOrientation === orientation) return;
  lastOrientation = orientation;

  try {
    if (await appWindow.isFullscreen()) return;
    const aspect = width > 0 && height > 0 ? width / height : orientation === "portrait" ? 0.445 : 2.24;
    if (orientation === "landscape") {
      const targetH = 470;
      const targetW = Math.round(Math.max(720, Math.min(1040, targetH * aspect + 24)));
      await appWindow.setSize(new LogicalSize(targetW, targetH));
    } else {
      const targetW = 410;
      const targetH = Math.round(Math.max(760, Math.min(920, (targetW - 32) / aspect + 92)));
      await appWindow.setSize(new LogicalSize(targetW, targetH));
    }
  } catch {
    // Ignore window resize errors in restricted environments
  }
}

function renderStatus(status: StatusResponse): void {
  currentStatus = status;

  statusDot.className = `status-dot status-${status.state}`;
  tbPreset.value = status.stream.preset;
  tbAudio.classList.toggle("active", status.stream.audio_enabled);
  tbClipboard.classList.toggle("active", status.stream.clipboard_sync);
  tbScreen.classList.toggle("active", !status.stream.physical_screen_on);
  audioPlayer.setEnabled(status.stream.audio_enabled);

  if (status.state === "connected" && status.device) {
    deviceTitle.textContent = `${status.device.name} · Android ${status.device.android_version}`;
    overlayPanel.hidden = true;
    inputHandler.setDeviceState(true, status.device.width, status.device.height);
    updateMetrics(status.device.width, status.device.height);
    void applyOrientationLayout(
      status.device.orientation,
      status.device.width,
      status.device.height
    );
  } else {
    videoPlayer.clearCanvas();
    inputHandler.setDeviceState(false);
    streamMetrics.hidden = true;
    overlayPanel.hidden = false;

    if (status.state === "connecting") {
      deviceTitle.textContent = "Connecting…";
      overlayHeading.textContent = "Connecting to Pixel…";
      overlaySubtitle.textContent =
        "Starting secure scrcpy stream over Wireless Debugging.";
    } else {
      deviceTitle.textContent = status.paired_device
        ? `${status.paired_device.name} (Offline)`
        : "Pixel Mirror";
      overlayHeading.textContent = status.paired_device
        ? `Reconnect ${status.paired_device.name}`
        : "Connect your Pixel 10";
      overlaySubtitle.textContent =
        "Turn on Wireless Debugging on your Pixel (via Quick Settings tile or Companion app), then click Auto-Connect.";
    }

    if (status.last_error) {
      errorBanner.hidden = false;
      errorBanner.textContent = status.last_error;
    } else {
      errorBanner.hidden = true;
      errorBanner.textContent = "";
    }
  }

  syncAutoDiscovery(status.state);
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
        void runDiscovery(true);
      }
    }, 4000);
  } else if (!shouldPoll && autoScanTimer !== null) {
    window.clearInterval(autoScanTimer);
    autoScanTimer = null;
  }
}

async function runDiscovery(silent = false): Promise<void> {
  if (discoveryInFlight) return;
  discoveryInFlight = true;
  if (!silent) {
    btnScan.disabled = true;
    btnScan.textContent = "Scanning…";
  }
  try {
    const res = await invoke<DiscoveryResult>("discover_devices", {
      waitMs: silent ? 500 : 900,
    });
    renderDiscovery(res);
  } catch (err) {
    if (!silent) {
      errorBanner.hidden = false;
      errorBanner.textContent = String(err);
    }
  } finally {
    discoveryInFlight = false;
    if (!silent) {
      btnScan.disabled = false;
      btnScan.textContent = "Scan Wi-Fi";
    }
  }
}

function renderDiscovery(res: DiscoveryResult): void {
  connectList.innerHTML = "";

  const hasConnect = res.connect_services.length > 0 || res.adb_devices.length > 0;
  connectSection.hidden = !hasConnect;

  for (const svc of res.connect_services) {
    const item = document.createElement("div");
    item.className = "device-item";
    const row = document.createElement("div");
    row.className = "device-item-row";

    const meta = document.createElement("div");
    meta.className = "device-meta";
    const name = document.createElement("div");
    name.className = "device-name";
    name.textContent = svc.device_name || svc.instance_name;
    const ep = document.createElement("div");
    ep.className = "device-ep";
    ep.textContent = `${svc.host}:${svc.port}`;
    meta.append(name, ep);

    const btn = document.createElement("button");
    btn.className = "btn btn-primary";
    btn.textContent = "Connect";
    btn.onclick = () => void connectWithSerial(`${svc.host}:${svc.port}`);

    row.append(meta, btn);
    item.append(row);
    connectList.append(item);
  }

  const seenEndpoints = new Set(res.connect_services.map((s) => `${s.host}:${s.port}`));

  for (const dev of res.adb_devices) {
    if (seenEndpoints.has(dev.serial)) continue;
    const item = document.createElement("div");
    item.className = "device-item";
    const row = document.createElement("div");
    row.className = "device-item-row";

    const meta = document.createElement("div");
    meta.className = "device-meta";
    const name = document.createElement("div");
    name.className = "device-name";
    name.textContent = dev.model ? `${dev.model} (${dev.state})` : dev.serial;
    const ep = document.createElement("div");
    ep.className = "device-ep";
    ep.textContent = dev.serial;
    meta.append(name, ep);

    const btn = document.createElement("button");
    btn.className = "btn btn-secondary";
    btn.textContent = "Connect";
    btn.onclick = () => void connectWithSerial(dev.serial);

    row.append(meta, btn);
    item.append(row);
    connectList.append(item);
  }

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
        await connectWithSerial(null);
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

async function connectWithSerial(serial: string | null, triggerBtn?: HTMLButtonElement): Promise<void> {
  errorBanner.hidden = true;
  const prevText = triggerBtn?.textContent ?? "";
  if (triggerBtn) {
    triggerBtn.disabled = true;
    triggerBtn.textContent = "Connecting…";
  }
  try {
    const st = await invoke<StatusResponse>("connect_device", { serial });
    renderStatus(st);
  } catch (err) {
    errorBanner.hidden = false;
    errorBanner.textContent = String(err);
    void runDiscovery();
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

  btnScan.onclick = () => void runDiscovery();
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
      await connectWithSerial(null);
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
    const serial = (document.getElementById("connect-serial") as HTMLInputElement).value.trim();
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

  tbUnpair.onclick = async () => {
    const st = await invoke<StatusResponse>("unpair_device");
    renderStatus(st);
    await runDiscovery();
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
    void runDiscovery();
  }
}

void bootstrap();
