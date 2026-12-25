# Pixel Mirror Protocol & AI Automation Specification

This document defines the contract between the Windows Rust desktop core, the Tauri UI, and external AI automation clients (REST API, MCP Server, and CLI).

---

## 1. Local REST API (`http://127.0.0.1:47821/v1`)

Bound exclusively to loopback (`127.0.0.1`) while the Pixel Mirror desktop app is open.

### Status & Device Lifecycle

| Method | Endpoint | Description |
| --- | --- | --- |
| `GET` | `/v1/health` | Liveness probe (`{"ok": true, "version": "0.1.0"}`). |
| `GET` | `/v1/status` | Connection state, active device info (`serial_id`, `manufacturer`), `paired_device` (latest), `paired_devices` (MRU list), video dimensions, orientation, screen power, audio/clipboard flags. |
| `POST` | `/v1/devices/discover` | Trigger mDNS scan for `_adb-tls-connect._tcp` and `_adb-tls-pairing._tcp` devices. |
| `POST` | `/v1/devices/pair` | Pair a device using Wireless Debugging code: `{"host": "192.168.1.42", "port": 37123, "code": "123456"}`. |
| `POST` | `/v1/devices/connect` | Connect to a specific `{"serial": "..."}` (host, `host:port`, ADB serial, or saved `serial_id`) or auto-connect the most recently used reachable device (`{}`). |
| `POST` | `/v1/devices/disconnect` | Stop mirroring session cleanly, disconnect Wi-Fi ADB TCP transport, and restore physical display power. |
| `POST` | `/v1/devices/unpair` | Forget one saved device via optional `{"serial_id": "..."}` (forgets active device if connected, or clears all saved devices when disconnected with `{}`). |

#### Example `GET /v1/status` Response
```json
{
  "state": "connected",
  "device": {
    "name": "Pixel 10",
    "serial": "192.168.1.42:41923",
    "serial_id": "58011FDAP00011",
    "manufacturer": "Google",
    "android_version": "16",
    "width": 1080,
    "height": 2424,
    "orientation": "portrait"
  },
  "paired_device": {
    "name": "Pixel 10",
    "serial_id": "58011FDAP00011",
    "last_host": "192.168.1.42",
    "last_port": 41923,
    "mdns_instance_prefix": "adb-58011FDAP00011",
    "android_version": "16",
    "manufacturer": "Google"
  },
  "paired_devices": [
    {
      "name": "Pixel 10",
      "serial_id": "58011FDAP00011",
      "last_host": "192.168.1.42",
      "last_port": 41923,
      "mdns_instance_prefix": "adb-58011FDAP00011",
      "android_version": "16",
      "manufacturer": "Google"
    }
  ],
  "stream": {
    "preset": "balanced",
    "max_size": 1080,
    "max_fps": 60,
    "video_bitrate_bps": 8000000,
    "audio_enabled": false,
    "clipboard_sync": false,
    "physical_screen_on": true
  }
}
```

### Inspection (AI Vision & Structure)

| Method | Endpoint | Response |
| --- | --- | --- |
| `GET` | `/v1/screenshot` | `image/png` binary screenshot (captured from latest decoded frame or `adb exec-out screencap -p`). |
| `GET` | `/v1/app/screenshot` | `image/png` binary screenshot of the Windows Pixel Mirror desktop window itself (for UI/rendering debugging). |
| `GET` | `/v1/ui-tree` | JSON representation of the live Android accessibility hierarchy (`uiautomator dump`), including `text`, `content_desc`, `resource_id`, `class`, `bounds`, `clickable`, `scrollable`, `focused`. |

### Remote Control & Input

Coordinates accept either normalized floats (`"normalized": true`, `0.0`–`1.0`) or pixel integers (`"normalized": false`).

| Method | Endpoint | JSON Request Body |
| --- | --- | --- |
| `POST` | `/v1/input/tap` | `{"x": 0.5, "y": 0.5, "normalized": true}` |
| `POST` | `/v1/input/long-press` | `{"x": 0.5, "y": 0.5, "duration_ms": 600, "normalized": true}` |
| `POST` | `/v1/input/swipe` | `{"x1": 0.5, "y1": 0.8, "x2": 0.5, "y2": 0.2, "duration_ms": 300, "normalized": true}` |
| `POST` | `/v1/input/scroll` | `{"x": 0.5, "y": 0.5, "dx": 0.0, "dy": -3.0, "normalized": true}` |
| `POST` | `/v1/input/pinch` | `{"x": 0.5, "y": 0.5, "scale": 1.5, "duration_ms": 250, "normalized": true}` |
| `POST` | `/v1/input/text` | `{"text": "Hello Pixel", "submit": false}` |
| `POST` | `/v1/input/key` | `{"key": "back"}` (`back`, `home`, `recents`, `enter`, `backspace`, `power`, `volume_up`, `volume_down`) |
| `POST` | `/v1/app/launch` | `{"package_name": "com.android.chrome"}` |
| `POST` | `/v1/display/power` | `{"on": false}` |
| `POST` | `/v1/settings` | `{"preset": "native" \| "sharp" \| "balanced" \| "low-bandwidth", "audio_enabled": true, "clipboard_sync": false}` (`native` = `max_size: 0`, `24 Mbps` for full `1080×2424@60`) |

---

## 2. MCP Server Tool Definitions (`pixel-mirror-mcp`)

The MCP server (`stdio` transport, launching or talking to the local REST API on `127.0.0.1:47821`) exposes these tools to AI agents:

| MCP Tool Name | Parameters | Description |
| --- | --- | --- |
| `pixel_status` | `{}` | Get current Pixel Mirror connection status, resolution, and settings. |
| `pixel_connect` | `{ "serial"?: string }` | Auto-discover and connect to a paired Android device (launches desktop app if configured). |
| `pixel_screenshot` | `{}` | Capture and return the current Android device screen as base64 PNG image content. |
| `pixel_app_screenshot` | `{}` | Capture and return a PNG screenshot of the Pixel Mirror Windows desktop application window itself. |
| `pixel_ui_tree` | `{ "include_invisible"?: boolean }` | Return structured UI element hierarchy with clickable bounds and labels. |
| `pixel_tap` | `{ "x": number, "y": number, "normalized"?: boolean }` | Tap a coordinate on the device screen. |
| `pixel_long_press` | `{ "x": number, "y": number, "duration_ms"?: number, "normalized"?: boolean }` | Long-press at a coordinate. |
| `pixel_swipe` | `{ "x1": number, "y1": number, "x2": number, "y2": number, "duration_ms"?: number, "normalized"?: boolean }` | Swipe between two points. |
| `pixel_scroll` | `{ "x": number, "y": number, "dx"?: number, "dy": number, "normalized"?: boolean }` | Scroll vertically/horizontally at a point. |
| `pixel_type_text` | `{ "text": string, "submit"?: boolean }` | Type text into the currently focused field on the Android device. |
| `pixel_key_event` | `{ "key": "back" \| "home" \| "recents" \| "enter" \| "backspace" \| "power" \| "volume_up" \| "volume_down" }` | Send a system navigation or hardware key event. |
| `pixel_launch_app` | `{ "package_name": string }` | Launch an Android app by package ID (e.g., `com.google.android.youtube`). |
| `pixel_set_screen_power` | `{ "on": boolean }` | Turn the Android device's physical screen off or on while mirroring continues. |

---

## 3. CLI (`pixel-mirror-cli`)

Thin Rust binary forwarding subcommands to `http://127.0.0.1:47821/v1` (with `--launch` flag to open the desktop app if not yet running):

```powershell
pixel-mirror-cli status
pixel-mirror-cli connect --launch
pixel-mirror-cli screenshot -o screen.png
pixel-mirror-cli app-screenshot -o app.png
pixel-mirror-cli ui-tree
pixel-mirror-cli tap 0.5 0.5
pixel-mirror-cli swipe 0.5 0.8 0.5 0.2 --duration 250
pixel-mirror-cli type "Hello from Windows" --submit
pixel-mirror-cli key home
pixel-mirror-cli launch com.android.settings
pixel-mirror-cli screen off
pixel-mirror-cli unpair --serial-id R5CX123456A
```

---

## 4. Tauri Desktop Backend ↔ WebView2 Video/Audio Stream

To keep latency minimal without JSON-encoding binary video frames over Tauri IPC, the Rust backend exposes a local loopback WebSocket (`ws://127.0.0.1:<ephemeral-port>/stream?token=<session-token>`) to the WebView2 UI:

### Binary Frame Header (13 bytes, big-endian)
```text
Byte 0       : stream_type (0x01 = H.264 video, 0x02 = Opus/PCM audio, 0x03 = video config/resize JSON)
Byte 1       : flags       (bit 0 = keyframe, bit 1 = codec config SPS/PPS)
Bytes 2..9   : pts_us      (u64 presentation timestamp in microseconds)
Bytes 10..12 : reserved / payload metadata
Bytes 13..N  : raw payload (Annex-B H.264 NAL unit, audio packet, or UTF-8 JSON metadata)
```

- When `stream_type == 0x03`, payload is UTF-8 JSON: `{"width": 1080, "height": 2424, "orientation": "portrait"}`.
- The WebView2 UI feeds `0x01` frames directly into `VideoDecoder` (`avc1.640028` / parsed SPS profile) and renders onto a `<canvas>` inside the dark phone bezel.
- Input events from WebView2 (pointer down/move/up, wheel, pinch, keyboard, toolbar buttons) call Tauri invoke commands directly into Rust, which encodes `scrcpy` binary control messages onto the scrcpy control socket.
