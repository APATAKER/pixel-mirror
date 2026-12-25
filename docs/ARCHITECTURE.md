# Pixel Mirror Architecture

## 1. Design Goals

1. **macOS iPhone Mirroring feel on Windows 11:** One-time Wi-Fi pairing, automatic discovery, ultra-low-latency 60fps mirroring, dynamic portrait/landscape rotation, and direct mouse/keyboard control.
2. **Minimal footprint on the Pixel 10:** The phone stays clean — no heavy foreground screen-recording app draining battery or forcing a manual Android 14+ *"Start now"* consent tap every session.
3. **AI-automation ready:** While the desktop app is open, it exposes a local REST API (`127.0.0.1`), an MCP server, and a CLI so AI agents can inspect live screenshots + Android UI accessibility trees and drive the Pixel reliably.
4. **Coexists with Microsoft Phone Link:** Audio forwarding and clipboard synchronization are independently toggleable so Phone Link Bluetooth calling and cross-device clipboard never conflict.

---

## 2. System Diagram

```mermaid
flowchart LR
    subgraph Pixel["Google Pixel 10 (Android 14–17)"]
        ADBD["Android Wireless Debugging\n(adbd over TLS + mDNS)"]
        SCRCPY["scrcpy-server v5.1\n(pushed ephemerally, shell privilege)"]
        COMP["Pixel Mirror Companion APK\n(Minimal Status & 1-Tap Settings UI)"]
    end

    subgraph Win["Windows 11 Desktop App (Rust + Tauri v2)"]
        MDNS["mDNS Discovery & Pairing\n(_adb-tls-connect / _adb-tls-pairing)"]
        CORE["Rust Core Controller\n(ADB Manager + scrcpy Stream/Control)"]
        UI["WebView2 UI (TypeScript)\nWebCodecs H.264 + WebAudio + Bezel"]
        AI["Local AI Interface (127.0.0.1)\nREST API + MCP Server + CLI"]
    end

    MDNS <-->|"TLS / mDNS over Wi-Fi"| ADBD
    CORE <-->|"TCP Tunnel via ADB\n(H.264 Video, Audio, Touch/Key Control)"| SCRCPY
    CORE <-->|"Local IPC / Binary Frames"| UI
    AI <-->|"Commands, Screenshots, UI Tree"| CORE
    COMP -.->|"1-tap shortcut & status check"| ADBD
```

---

## 3. Connection, Discovery & Security Model

### One-Time Pairing
1. On the Pixel 10, open **Pixel Mirror Companion** and tap **Open Wireless Debugging** (or use the Quick Settings tile).
2. Enable **Wireless debugging** and tap **Pair device with pairing code**.
3. The Windows app automatically detects `_adb-tls-pairing._tcp.local.` via mDNS and prompts for the 6-digit pairing code (or allows manual `IP:port` + code entry).
4. `adb pair <ip>:<port> <code>` exchanges and permanently stores the Windows host's RSA key in Android's trusted Wireless Debugging list.

### Seamless Auto-Reconnect
- On every subsequent launch, the Windows app browses `_adb-tls-connect._tcp.local.` via mDNS, matches the paired Pixel's device identity/fingerprint, and connects automatically — even when DHCP assigns a new IP or Android rotates the dynamic TLS port.
### Multi-Device Profiles & Clean Cutoff
- Saved devices are stored in most-recently-used order in `paired_devices` (with legacy `paired_device` kept synced to the newest entry for backwards compatibility).
- Switching devices or clicking **Disconnect & Switch Device** fences off old session events with a monotonic `active_session_id`, stops `scrcpy-server`, clears stream/audio/decoder/pointer caches, and runs `adb disconnect <serial>` for Wi-Fi TCP transports. Same-device quality/audio reloads keep the existing TCP transport for faster restarts.
- Friendly device names are resolved from `settings get global device_name` → `ro.product.marketname` → `ro.product.vendor.marketname` → `ro.product.model`, so Samsung Galaxy and other OEM phones show their marketing names.

### Unpair / Revoke
- Clicking **Forget (`×`)** on a saved device (or **Forget Current Device** in the toolbar) removes only that device profile locally; calling unpair while disconnected without a `serial_id` clears all saved devices. Users can also revoke the Windows host key in Android's *Wireless debugging → Paired devices* at any time.

### After a Pixel Reboot
Android resets the Wireless Debugging toggle to OFF after a device reboot for security. The **Pixel Mirror Companion** app includes:
- A 1-tap **Open Wireless Debugging** button.
- A **Quick Settings Tile** (`Pixel Mirror`) so re-enabling Wireless Debugging takes one swipe + tap.

---

## 4. Streaming & Input Engine (`scrcpy-server` v5.1)

Rather than fighting Android's sandboxed `MediaProjection` consent dialogs and `AccessibilityService` typing limitations, the Windows app bundles official Google `adb` (`platform-tools`) and `scrcpy-server` v5.1 (Apache 2.0):

| Feature | Default Behavior | Notes |
| --- | --- | --- |
| **Video Codec & Quality** | H.264, `1080p` max-size, `60 fps`, `8 Mbps` | Presets in Settings: **Native** (`max_size: 0` full native `1080×2424@60`, `24 Mbps`), **Sharp** (`1440p@60`, `16 Mbps`), **Balanced** (`1080p@60`, `8 Mbps`), **Low-Bandwidth** (`720p@60`, `4 Mbps`). |
| **Browser/WebView Decoding** | WebCodecs (`VideoDecoder`) | Tauri's `tauri://localhost` is a Secure Context on WebView2, enabling hardware-accelerated H.264 with minimal latency. |
| **Orientation** | Dynamic auto-rotation | `scrcpy-server` emits resolution/orientation change frames whenever the active Pixel app rotates; the Tauri window resizes smoothly between portrait and landscape bezels. |
| **Pixel Physical Screen** | **ON by default** | Floating toolbar includes a **Screen On/Off** button (`SET_DISPLAY_POWER_MODE`) to turn off the physical display on demand without locking the Pixel. |
| **Internal Audio** | Toggleable (Opus/PCM -> Web Audio API) | Captures Pixel media audio via Android's `AudioPlaybackCapture` / scrcpy audio pipeline. Off or quickly muteable during calls. |
| **Clipboard Sync** | **OFF by default** (toggleable) | Prevents double-sync loops with Microsoft Phone Link's clipboard sharing. |
| **Mouse & Keyboard** | Full hardware-level injection | Click = tap, hold = long-press, drag = live swipe, wheel = scroll, `Ctrl+Wheel` = synthetic 2-finger pinch-to-zoom, direct keyboard typing, `Esc` = Back, `Home` = Home. |

---

## 5. Microsoft Phone Link Coexistence (Pixel 10)

Microsoft Phone Link operates via Bluetooth (HFP/PBAP/MAP) + Link to Windows (`com.microsoft.appmanager`) and does **not** interfere with Android Wireless Debugging or `scrcpy-server`. To keep both working smoothly side-by-side:
- **Calls / Bluetooth Audio:** Keep Pixel Mirror audio muted (or automatically pause audio forwarding when desired) while taking calls via Phone Link.
- **Clipboard:** Pixel Mirror disables automatic clipboard sync by default; users can enable it in Settings if they disable Phone Link's clipboard sync.
- **Android 11+ multi-vendor desktop compatibility:** Works with Google Pixel, Samsung Galaxy (Android 16+), OnePlus, Xiaomi/HyperOS, tablets, and foldables over standard Android Wireless Debugging. Surfaces dismissible hints when OEM security toggles block `INJECT_EVENTS` (e.g., Xiaomi *USB debugging (Security settings)*, Oppo/OnePlus *Disable permission monitoring*, Samsung *Auto Blocker*).
- **Android 16/17 (API 36+) / Companion APK:** The optional companion APK targets `compileSdk = 35`, `targetSdk = 35`, `minSdk = 34`, and the desktop app bundles `scrcpy-server` v5.1 for broad Android compatibility.

---

## 6. Windows App Lifecycle

- Runs as a **standard Windows 11 desktop application** (no hidden background tray daemon when closed).
- Opening the app starts the local AI REST/MCP server on `127.0.0.1:47821` and attempts to auto-connect to the paired Pixel 10.
- Closing the app cleanly stops `scrcpy-server` on the Pixel, restores the Pixel's physical display power if turned off, and shuts down the local API server.
