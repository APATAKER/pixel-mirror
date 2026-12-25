import "./styles.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { LogicalSize, PhysicalPosition } from "@tauri-apps/api/dpi";
import { currentMonitor, getCurrentWindow, primaryMonitor } from "@tauri-apps/api/window";
import { AudioPlayer } from "./audioPlayer";
import { InputHandler } from "./inputHandler";
import {
  formatCheckButtonTooltip,
  formatInstallProgressView,
  formatUpdateError,
  formatUpdatePillLabel,
  formatUpdateTooltip,
  formatVersionTag,
  type UpdateInfo,
  type UpdateProgressEvent,
} from "./updateUi";
import { VideoPlayer } from "./videoPlayer";
import {
  computeAutoFitWindowSize,
  computeBezelFitSize,
  computeClampedWindowPosition,
  computeDisconnectedWindowSize,
  computeSnappedWindowSize,
  getLogicalWorkAreaSize,
  type ChromeInsets,
  type MonitorWorkArea,
  type Size2D,
  type WindowBoundsConstraints,
} from "./windowLayout";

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
const titlebar = document.querySelector(".titlebar") as HTMLElement | null;
const titlebarLeft = document.querySelector(".titlebar-left") as HTMLElement | null;
const stageEl = document.querySelector(".stage") as HTMLElement | null;
const toolbarWrap = document.querySelector(".toolbar-wrap") as HTMLElement | null;
const canvas = document.getElementById("mirror-canvas") as HTMLCanvasElement;

const btnMinimize = document.getElementById("btn-minimize") as HTMLButtonElement;
const btnClose = document.getElementById("btn-close") as HTMLButtonElement;
const btnCheckUpdate = document.getElementById("btn-check-update") as HTMLButtonElement;
const btnUpdatePill = document.getElementById("btn-update-pill") as HTMLButtonElement;
const updatePillLabel = document.getElementById("update-pill-label") as HTMLSpanElement;
const updateStatusChip = document.getElementById("update-status-chip") as HTMLSpanElement;
const appVersionEl = document.getElementById("app-version") as HTMLSpanElement;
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
const tbFit = document.getElementById("tb-fit") as HTMLButtonElement;
const tbFullscreen = document.getElementById("tb-fullscreen") as HTMLButtonElement;
const tbDisconnect = document.getElementById("tb-disconnect") as HTMLButtonElement;
const tbUnpair = document.getElementById("tb-unpair") as HTMLButtonElement;

const audioPlayer = new AudioPlayer();
const inputHandler = new InputHandler(canvas, audioPlayer);

const WINDOW_CONSTRAINTS: WindowBoundsConstraints = {
  minWinW: 340,
  minWinH: 420,
};

let currentStatus: StatusResponse | null = null;
let previousState: StatusResponse["state"] | null = null;
let lastDiscovery: DiscoveryResult | null = null;
let lastLayoutKey: string | null = null;
let activeDeviceDims: { width: number; height: number; orientation: "portrait" | "landscape" } | null = null;
let preferredHeightRatio: Partial<Record<"portrait" | "landscape", number>> = {};
let lastTrackedLogicalSize: Size2D | null = null;
let lastMonitorKey: string | null = null;
let programmaticResizeUntil = 0;
let lastProgrammaticSize: Size2D | null = null;
let resizeSnapTimer: number | null = null;
let monitorCheckTimer: number | null = null;
let dismissedWarning: string | null = null;
let currentFps = 0;
let discoveryInFlight = false;
let pendingDiscovery: { silent: boolean; forceRefresh: boolean } | null = null;
let discoveryLoopPromise: Promise<void> | null = null;
let discoveryEpoch = 0;
let autoScanTimer: number | null = null;
let lastPairingSignature = "";

let appVersion: string | null = null;
let availableUpdate: UpdateInfo | null = null;
let updateCheckInFlight = false;
let updateCheckManualRequested = false;
let isInstallingUpdate = false;
let installErrorReported = false;
let updateError: string | null = null;
let updateFeedbackTimer: number | null = null;
let startupUpdateTimer: number | null = null;

const videoPlayer = new VideoPlayer(
  canvas,
  audioPlayer,
  (dims) => {
    inputHandler.setDeviceState(true, dims.width, dims.height);
    updateMetrics(dims.width, dims.height);
    void fitWindowToDevice(dims.orientation, dims.width, dims.height);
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

function monitorKeyOf(workArea: MonitorWorkArea): string {
  return `${workArea.physX},${workArea.physY},${workArea.physWidth}x${workArea.physHeight}@${workArea.scaleFactor}`;
}

async function getMonitorWorkArea(): Promise<MonitorWorkArea> {
  try {
    const mon = (await currentMonitor()) ?? (await primaryMonitor());
    if (mon && mon.workArea.size.width > 0 && mon.workArea.size.height > 0) {
      return {
        physX: mon.workArea.position.x,
        physY: mon.workArea.position.y,
        physWidth: mon.workArea.size.width,
        physHeight: mon.workArea.size.height,
        scaleFactor: mon.scaleFactor > 0 ? mon.scaleFactor : 1,
      };
    }
  } catch {
    // Fall back to DOM screen dimensions below
  }
  const scaleFactor = window.devicePixelRatio > 0 ? window.devicePixelRatio : 1;
  const availW = window.screen.availWidth || 1440;
  const availH = window.screen.availHeight || 900;
  return {
    physX: 0,
    physY: 0,
    physWidth: Math.round(availW * scaleFactor),
    physHeight: Math.round(availH * scaleFactor),
    scaleFactor,
  };
}

function measureChromeInsets(): ChromeInsets {
  const stageStyle = stageEl ? getComputedStyle(stageEl) : null;
  const bezelStyle = getComputedStyle(phoneBezel);
  const stagePadX = stageStyle
    ? (parseFloat(stageStyle.paddingLeft) || 0) + (parseFloat(stageStyle.paddingRight) || 0)
    : 24;
  const stagePadY = stageStyle
    ? (parseFloat(stageStyle.paddingTop) || 0) + (parseFloat(stageStyle.paddingBottom) || 0)
    : 10;
  const bezelPadW =
    (parseFloat(bezelStyle.paddingLeft) || 0) + (parseFloat(bezelStyle.paddingRight) || 0);
  const bezelPadH =
    (parseFloat(bezelStyle.paddingTop) || 0) + (parseFloat(bezelStyle.paddingBottom) || 0);
  const titlebarH = titlebar?.getBoundingClientRect().height || 36;
  const toolbarH = toolbarWrap?.getBoundingClientRect().height || 50;

  return {
    chromeW: Math.round(stagePadX + bezelPadW) || 40,
    chromeH: Math.round(titlebarH + toolbarH + stagePadY + bezelPadH) || 112,
    bezelPadW: Math.round(bezelPadW) || 16,
    bezelPadH: Math.round(bezelPadH) || 16,
  };
}

function syncBezelFit(): void {
  if (currentStatus?.state === "connected" && activeDeviceDims && stageEl) {
    const stageStyle = getComputedStyle(stageEl);
    const padX =
      (parseFloat(stageStyle.paddingLeft) || 0) + (parseFloat(stageStyle.paddingRight) || 0);
    const padY =
      (parseFloat(stageStyle.paddingTop) || 0) + (parseFloat(stageStyle.paddingBottom) || 0);
    const innerW = stageEl.clientWidth - padX;
    const innerH = stageEl.clientHeight - padY;
    if (innerW > 0 && innerH > 0) {
      const bezelStyle = getComputedStyle(phoneBezel);
      const bezelPadW =
        (parseFloat(bezelStyle.paddingLeft) || 0) + (parseFloat(bezelStyle.paddingRight) || 0);
      const bezelPadH =
        (parseFloat(bezelStyle.paddingTop) || 0) + (parseFloat(bezelStyle.paddingBottom) || 0);
      const fit = computeBezelFitSize(
        innerW,
        innerH,
        activeDeviceDims.width,
        activeDeviceDims.height,
        bezelPadW,
        bezelPadH
      );
      phoneBezel.classList.add("connected-fit");
      phoneBezel.style.width = `${fit.width}px`;
      phoneBezel.style.height = `${fit.height}px`;
      return;
    }
  }
  phoneBezel.classList.remove("connected-fit");
  phoneBezel.style.width = "";
  phoneBezel.style.height = "";
}

function nextAnimationFrame(): Promise<void> {
  return new Promise((resolve) => {
    window.requestAnimationFrame(() => resolve());
  });
}

async function applyWindowBounds(
  targetW: number,
  targetH: number,
  workArea: MonitorWorkArea
): Promise<void> {
  if ((await appWindow.isFullscreen()) || (await appWindow.isMaximized())) {
    return;
  }
  const [curPhysSize, curPhysPos] = await Promise.all([
    appWindow.innerSize(),
    appWindow.outerPosition(),
  ]);
  if (curPhysSize.width <= 0 || curPhysSize.height <= 0) {
    return;
  }
  const scale = workArea.scaleFactor > 0 ? workArea.scaleFactor : 1;
  const curLogicalW = curPhysSize.width / scale;
  const curLogicalH = curPhysSize.height / scale;
  const needsResize = Math.abs(curLogicalW - targetW) > 2 || Math.abs(curLogicalH - targetH) > 2;
  const nextPos = computeClampedWindowPosition(
    { x: curPhysPos.x, y: curPhysPos.y },
    { width: curPhysSize.width, height: curPhysSize.height },
    { width: targetW, height: targetH },
    workArea
  );
  const needsMove =
    Math.abs(nextPos.x - curPhysPos.x) > 2 || Math.abs(nextPos.y - curPhysPos.y) > 2;

  if (needsResize || needsMove) {
    programmaticResizeUntil = performance.now() + 350;
    lastProgrammaticSize = { width: targetW, height: targetH };
  }
  if (needsResize) {
    await appWindow.setSize(new LogicalSize(targetW, targetH));
  }
  if (needsMove) {
    await appWindow.setPosition(new PhysicalPosition(nextPos.x, nextPos.y));
  }
  lastTrackedLogicalSize = { width: targetW, height: targetH };
}

async function fitWindowToDevice(
  orientation: "portrait" | "landscape",
  width: number,
  height: number,
  opts?: { resetUserScale?: boolean; force?: boolean }
): Promise<void> {
  activeDeviceDims = { width, height, orientation };
  phoneBezel.classList.toggle("portrait", orientation === "portrait");
  phoneBezel.classList.toggle("landscape", orientation === "landscape");
  syncBezelFit();

  try {
    const workArea = await getMonitorWorkArea();
    const monitorKey = monitorKeyOf(workArea);
    lastMonitorKey = monitorKey;

    const aspect =
      width > 0 && height > 0 ? width / height : orientation === "portrait" ? 0.445 : 2.24;
    const layoutKey = `${orientation}:${Math.round(aspect * 1000)}:${monitorKey}`;
    if (!opts?.force && lastLayoutKey === layoutKey) {
      return;
    }
    lastLayoutKey = layoutKey;

    if ((await appWindow.isFullscreen()) || (await appWindow.isMaximized())) {
      return;
    }
    if (opts?.resetUserScale) {
      delete preferredHeightRatio[orientation];
    }

    const chrome = measureChromeInsets();
    const preferredRatio = opts?.resetUserScale ? null : preferredHeightRatio[orientation] ?? null;
    const target = computeAutoFitWindowSize(
      width,
      height,
      workArea,
      chrome,
      WINDOW_CONSTRAINTS,
      preferredRatio
    );
    await applyWindowBounds(target.width, target.height, workArea);
    syncBezelFit();

    await nextAnimationFrame();
    const afterChrome = measureChromeInsets();
    if (
      Math.abs(afterChrome.chromeH - chrome.chromeH) > 2 ||
      Math.abs(afterChrome.chromeW - chrome.chromeW) > 2
    ) {
      const refined = computeAutoFitWindowSize(
        width,
        height,
        workArea,
        afterChrome,
        WINDOW_CONSTRAINTS,
        preferredRatio
      );
      await applyWindowBounds(refined.width, refined.height, workArea);
      syncBezelFit();
    }
  } catch {
    // Ignore window resize errors in restricted environments
  }
}

async function fitWindowToOverlay(force = false): Promise<void> {
  try {
    if ((await appWindow.isFullscreen()) || (await appWindow.isMaximized())) {
      return;
    }
    const workArea = await getMonitorWorkArea();
    lastMonitorKey = monitorKeyOf(workArea);
    const target = computeDisconnectedWindowSize(workArea, WINDOW_CONSTRAINTS);

    if (!force) {
      const curPhysSize = await appWindow.innerSize();
      if (curPhysSize.width <= 0 || curPhysSize.height <= 0) {
        return;
      }
      const scale = workArea.scaleFactor > 0 ? workArea.scaleFactor : 1;
      const curLogicalW = curPhysSize.width / scale;
      const curLogicalH = curPhysSize.height / scale;
      const logical = getLogicalWorkAreaSize(workArea);
      const overflows = curLogicalW > logical.width * 0.96 || curLogicalH > logical.height * 0.94;
      if (!overflows) {
        lastTrackedLogicalSize = { width: curLogicalW, height: curLogicalH };
        return;
      }
    }

    await applyWindowBounds(target.width, target.height, workArea);
  } catch {
    // Ignore window resize errors in restricted environments
  }
}

async function handleFitAction(): Promise<void> {
  try {
    if (await appWindow.isFullscreen()) {
      await appWindow.setFullscreen(false);
      tbFullscreen.classList.remove("active");
    }
    if (currentStatus?.state === "connected" && activeDeviceDims) {
      delete preferredHeightRatio[activeDeviceDims.orientation];
      await fitWindowToDevice(
        activeDeviceDims.orientation,
        activeDeviceDims.width,
        activeDeviceDims.height,
        { resetUserScale: true, force: true }
      );
    } else {
      await fitWindowToOverlay(true);
    }
  } catch {
    // Ignore window resize errors in restricted environments
  }
}

function scheduleMonitorCheck(): void {
  if (monitorCheckTimer !== null) {
    window.clearTimeout(monitorCheckTimer);
  }
  monitorCheckTimer = window.setTimeout(() => {
    monitorCheckTimer = null;
    void (async () => {
      try {
        const workArea = await getMonitorWorkArea();
        const key = monitorKeyOf(workArea);
        if (key === lastMonitorKey) {
          return;
        }
        lastMonitorKey = key;
        if (currentStatus?.state === "connected" && activeDeviceDims) {
          await fitWindowToDevice(
            activeDeviceDims.orientation,
            activeDeviceDims.width,
            activeDeviceDims.height,
            { force: true }
          );
        } else {
          await fitWindowToOverlay(false);
        }
      } catch {
        // Ignore transient monitor query failures
      }
    })();
  }, 250);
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
    void fitWindowToDevice(
      status.device.orientation,
      status.device.width,
      status.device.height
    );

    const warningText =
      status.last_error && status.last_error !== dismissedWarning
        ? status.last_error
        : updateError && updateError !== dismissedWarning
          ? updateError
          : null;
    if (warningText) {
      connectedWarningText.textContent = warningText;
      connectedWarning.hidden = false;
    } else {
      connectedWarning.hidden = true;
    }
  } else {
    const wasConnected = prevState === "connected";
    const wasWideLayout =
      activeDeviceDims?.orientation === "landscape" ||
      (lastTrackedLogicalSize?.width ?? 0) > 500 ||
      (lastTrackedLogicalSize?.height ?? 0) > 820;
    videoPlayer.clearCanvas();
    audioPlayer.reset();
    inputHandler.setDeviceState(false);
    lastLayoutKey = null;
    activeDeviceDims = null;
    syncBezelFit();
    currentFps = 0;
    dismissedWarning = null;
    connectedWarning.hidden = true;
    streamMetrics.hidden = true;
    overlayPanel.hidden = false;
    tbDisconnect.disabled = true;
    tbUnpair.disabled = saved.length === 0;
    if (wasConnected && wasWideLayout) {
      void fitWindowToOverlay(true);
    }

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

    const bannerError = status.last_error || updateError;
    if (bannerError) {
      errorBanner.hidden = false;
      errorBanner.textContent = bannerError;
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
  updateError = null;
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

function syncCheckUpdateButton(): void {
  const checking = updateCheckInFlight && updateCheckManualRequested;
  btnCheckUpdate.disabled = checking || isInstallingUpdate;
  btnCheckUpdate.classList.toggle("is-checking", checking);
  btnCheckUpdate.setAttribute("aria-busy", checking ? "true" : "false");
  const tooltip = formatCheckButtonTooltip(appVersion, checking);
  btnCheckUpdate.title = tooltip;
  btnCheckUpdate.setAttribute("aria-label", tooltip);
}

function clearUpdateFeedback(): void {
  if (updateFeedbackTimer !== null) {
    window.clearTimeout(updateFeedbackTimer);
    updateFeedbackTimer = null;
  }
  updateStatusChip.hidden = true;
  updateStatusChip.textContent = "";
  updateStatusChip.title = "";
  updateStatusChip.classList.remove("is-ok", "is-error");
}

function showUpdateFeedback(
  label: string,
  kind: "ok" | "error",
  tooltip?: string,
  durationMs = 3200
): void {
  clearUpdateFeedback();
  updateStatusChip.textContent = label;
  updateStatusChip.title = tooltip || label;
  updateStatusChip.classList.add(kind === "ok" ? "is-ok" : "is-error");
  updateStatusChip.hidden = false;
  updateFeedbackTimer = window.setTimeout(() => {
    updateFeedbackTimer = null;
    clearUpdateFeedback();
  }, durationMs);
}

function showUpdateError(message: string): void {
  updateError = message;
  if (currentStatus?.state === "connected") {
    if (dismissedWarning === message) {
      dismissedWarning = null;
    }
    connectedWarningText.textContent = message;
    connectedWarning.hidden = false;
  } else {
    errorBanner.textContent = message;
    errorBanner.hidden = false;
  }
}

function clearUpdateError(): void {
  if (!updateError) return;
  const prev = updateError;
  updateError = null;
  if (currentStatus?.state === "connected") {
    if (connectedWarningText.textContent === prev) {
      if (currentStatus.last_error && currentStatus.last_error !== dismissedWarning) {
        connectedWarningText.textContent = currentStatus.last_error;
        connectedWarning.hidden = false;
      } else {
        connectedWarning.hidden = true;
      }
    }
  } else if (errorBanner.textContent === prev) {
    if (currentStatus?.last_error) {
      errorBanner.textContent = currentStatus.last_error;
      errorBanner.hidden = false;
    } else {
      errorBanner.textContent = "";
      errorBanner.hidden = true;
    }
  }
}

function renderUpdatePillReady(): void {
  if (!availableUpdate) {
    btnUpdatePill.hidden = true;
    titlebar?.classList.remove("has-update-pill");
    return;
  }
  const label = formatUpdatePillLabel(availableUpdate);
  const tooltip = formatUpdateTooltip(availableUpdate);
  updatePillLabel.textContent = label;
  btnUpdatePill.style.setProperty("--update-progress", "0%");
  btnUpdatePill.classList.remove("is-installing", "is-indeterminate");
  btnUpdatePill.disabled = false;
  btnUpdatePill.setAttribute("aria-busy", "false");
  btnUpdatePill.title = tooltip;
  btnUpdatePill.setAttribute("aria-label", `${label}. Click to download and install.`);
  btnUpdatePill.hidden = false;
  titlebar?.classList.add("has-update-pill");
}

function restorePillAfterInstallError(message: string): void {
  isInstallingUpdate = false;
  renderUpdatePillReady();
  syncCheckUpdateButton();
  showUpdateError(message);
}

function handleUpdateProgress(ev: UpdateProgressEvent): void {
  if (!isInstallingUpdate && ev.stage !== "error") {
    return;
  }
  const view = formatInstallProgressView(availableUpdate, ev);
  if (view.isError) {
    installErrorReported = true;
    restorePillAfterInstallError(view.errorMessage || "Update failed. Please try again.");
    return;
  }
  updatePillLabel.textContent = view.label;
  btnUpdatePill.style.setProperty(
    "--update-progress",
    `${view.percent !== null ? view.percent : 0}%`
  );
  btnUpdatePill.classList.toggle("is-indeterminate", view.indeterminate);
  btnUpdatePill.title = view.tooltip;
  btnUpdatePill.setAttribute("aria-label", view.tooltip);
}

async function runUpdateCheck(silent: boolean): Promise<void> {
  if (isInstallingUpdate) {
    return;
  }
  if (!silent && startupUpdateTimer !== null) {
    window.clearTimeout(startupUpdateTimer);
    startupUpdateTimer = null;
  }
  if (updateCheckInFlight) {
    if (!silent) {
      updateCheckManualRequested = true;
      clearUpdateFeedback();
      syncCheckUpdateButton();
    }
    return;
  }

  updateCheckInFlight = true;
  updateCheckManualRequested = !silent;
  if (!silent) {
    clearUpdateFeedback();
    clearUpdateError();
  }
  syncCheckUpdateButton();

  try {
    const info = await invoke<UpdateInfo | null>("check_for_update");
    const wasManual = updateCheckManualRequested;
    if (info) {
      availableUpdate = info;
      clearUpdateFeedback();
      clearUpdateError();
      renderUpdatePillReady();
    } else {
      availableUpdate = null;
      renderUpdatePillReady();
      if (wasManual) {
        showUpdateFeedback("Up to date", "ok", "You are running the latest version.");
      }
    }
  } catch (err) {
    const wasManual = updateCheckManualRequested;
    if (wasManual) {
      const msg = formatUpdateError(err);
      showUpdateFeedback("Check failed", "error", msg, 4000);
      showUpdateError(`Update check failed: ${msg}`);
    }
  } finally {
    updateCheckInFlight = false;
    updateCheckManualRequested = false;
    syncCheckUpdateButton();
  }
}

async function startUpdateInstall(): Promise<void> {
  if (isInstallingUpdate || !availableUpdate) {
    return;
  }
  if (startupUpdateTimer !== null) {
    window.clearTimeout(startupUpdateTimer);
    startupUpdateTimer = null;
  }
  clearUpdateFeedback();
  clearUpdateError();

  isInstallingUpdate = true;
  installErrorReported = false;
  btnUpdatePill.disabled = true;
  btnUpdatePill.setAttribute("aria-busy", "true");
  btnUpdatePill.classList.add("is-installing", "is-indeterminate");
  btnUpdatePill.style.setProperty("--update-progress", "0%");
  updatePillLabel.textContent = "Updating…";
  const initialTip = `Downloading ${formatVersionTag(availableUpdate.version)}…`;
  btnUpdatePill.title = initialTip;
  btnUpdatePill.setAttribute("aria-label", initialTip);
  syncCheckUpdateButton();

  try {
    await invoke<void>("install_update");
  } catch (err) {
    if (!installErrorReported) {
      restorePillAfterInstallError(formatUpdateError(err));
    } else if (isInstallingUpdate) {
      isInstallingUpdate = false;
      renderUpdatePillReady();
      syncCheckUpdateButton();
    }
  }
}

async function bootstrap(): Promise<void> {
  btnMinimize.onclick = () => void appWindow.minimize();
  btnClose.onclick = () => void appWindow.close();
  btnCheckUpdate.onclick = () => void runUpdateCheck(false);
  btnUpdatePill.onclick = () => void startUpdateInstall();
  btnDismissWarning.onclick = () => {
    dismissedWarning = currentStatus?.last_error ?? updateError ?? null;
    updateError = null;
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

  tbFit.onclick = () => void handleFitAction();

  if (titlebarLeft) {
    titlebarLeft.addEventListener("dblclick", (ev) => {
      if (ev.target instanceof Element && ev.target.closest("button")) return;
      void handleFitAction();
    });
  }

  window.addEventListener("keydown", (ev) => {
    if (!(ev.ctrlKey || ev.metaKey) || ev.key !== "0") return;
    const target = ev.target as HTMLElement | null;
    if (
      target &&
      (target.tagName === "INPUT" ||
        target.tagName === "TEXTAREA" ||
        target.tagName === "SELECT")
    ) {
      return;
    }
    ev.preventDefault();
    void handleFitAction();
  });

  if (stageEl && "ResizeObserver" in window) {
    const stageObserver = new ResizeObserver(() => {
      syncBezelFit();
    });
    stageObserver.observe(stageEl);
  }

  tbFullscreen.onclick = async () => {
    const fs = await appWindow.isFullscreen();
    await appWindow.setFullscreen(!fs);
    tbFullscreen.classList.toggle("active", !fs);
    syncBezelFit();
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

  await listen<UpdateProgressEvent>("pixel-mirror://update-progress", (ev) => {
    handleUpdateProgress(ev.payload);
  });

  void appWindow.onResized(() => {
    syncBezelFit();
    if (
      currentStatus?.state !== "connected" ||
      !activeDeviceDims ||
      performance.now() < programmaticResizeUntil
    ) {
      return;
    }
    if (resizeSnapTimer !== null) {
      window.clearTimeout(resizeSnapTimer);
    }
    resizeSnapTimer = window.setTimeout(() => {
      resizeSnapTimer = null;
      void (async () => {
        if (currentStatus?.state !== "connected" || !activeDeviceDims) return;
        if (performance.now() < programmaticResizeUntil) return;
        try {
          if ((await appWindow.isFullscreen()) || (await appWindow.isMaximized())) {
            return;
          }
          const [curPhysSize, workArea] = await Promise.all([
            appWindow.innerSize(),
            getMonitorWorkArea(),
          ]);
          if (curPhysSize.width <= 0 || curPhysSize.height <= 0) return;
          const scale = workArea.scaleFactor > 0 ? workArea.scaleFactor : 1;
          const curLogical: Size2D = {
            width: curPhysSize.width / scale,
            height: curPhysSize.height / scale,
          };
          if (
            lastProgrammaticSize &&
            Math.abs(curLogical.width - lastProgrammaticSize.width) <= 2 &&
            Math.abs(curLogical.height - lastProgrammaticSize.height) <= 2
          ) {
            return;
          }
          const prev = lastTrackedLogicalSize ?? curLogical;
          const chrome = measureChromeInsets();
          const snapped = computeSnappedWindowSize(
            curLogical.width,
            curLogical.height,
            prev.width,
            prev.height,
            activeDeviceDims.width,
            activeDeviceDims.height,
            workArea,
            chrome,
            WINDOW_CONSTRAINTS
          );
          const logicalWork = getLogicalWorkAreaSize(workArea);
          preferredHeightRatio[activeDeviceDims.orientation] =
            snapped.height / logicalWork.height;
          if (
            Math.abs(snapped.width - curLogical.width) > 2 ||
            Math.abs(snapped.height - curLogical.height) > 2
          ) {
            await applyWindowBounds(snapped.width, snapped.height, workArea);
            syncBezelFit();

            await nextAnimationFrame();
            if (currentStatus?.state !== "connected" || !activeDeviceDims) return;
            const afterChrome = measureChromeInsets();
            if (
              Math.abs(afterChrome.chromeH - chrome.chromeH) > 2 ||
              Math.abs(afterChrome.chromeW - chrome.chromeW) > 2
            ) {
              const refined = computeSnappedWindowSize(
                snapped.width,
                snapped.height,
                prev.width,
                prev.height,
                activeDeviceDims.width,
                activeDeviceDims.height,
                workArea,
                afterChrome,
                WINDOW_CONSTRAINTS
              );
              preferredHeightRatio[activeDeviceDims.orientation] =
                refined.height / logicalWork.height;
              await applyWindowBounds(refined.width, refined.height, workArea);
              syncBezelFit();
            }
          } else {
            lastTrackedLogicalSize = curLogical;
          }
        } catch {
          // Ignore transient resize errors
        }
      })();
    }, 150);
  });

  void appWindow.onMoved(() => {
    scheduleMonitorCheck();
  });

  void appWindow.onScaleChanged(() => {
    scheduleMonitorCheck();
  });

  const [status, streamInfo, version] = await Promise.all([
    invoke<StatusResponse>("get_status"),
    invoke<{ ws_url: string }>("get_stream_info"),
    invoke<string>("get_app_version").catch(() => null),
  ]);
  if (version && version.trim()) {
    appVersion = version.trim();
    appVersionEl.textContent = formatVersionTag(appVersion);
    appVersionEl.hidden = false;
  }
  syncCheckUpdateButton();

  renderStatus(status);
  videoPlayer.start(streamInfo.ws_url);
  if (status.state !== "connected") {
    void fitWindowToOverlay(false);
    void runDiscovery(false, true);
  }

  startupUpdateTimer = window.setTimeout(() => {
    startupUpdateTimer = null;
    void runUpdateCheck(true);
  }, 2500);
}

void bootstrap();
