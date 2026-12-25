# Pixel Mirror

Seamless Wi-Fi screen mirroring, remote control, and AI automation for **Android 11+ devices (Google Pixel, Samsung Galaxy, OnePlus, Xiaomi, tablets, and foldables)** on **Windows 11** — inspired by macOS iPhone Mirroring. No root, no USB cable after one-time pairing, and no cloud servers.

## Architecture at a Glance

- **Wireless Debugging (TLS + mDNS):** Uses Android's built-in authenticated Wireless Debugging daemon for one-time Wi-Fi pairing and automatic local discovery (`_adb-tls-connect._tcp`).
- **Windows 11 Desktop App (`desktop/` — Rust + Tauri v2 + TypeScript):**
  - Multi-device saved profiles (`paired_devices`) with clean **Disconnect & Switch Device** handoff and per-device **Forget** controls.
  - Sleek dark-bezel floating window with adaptive sizing across phones, foldables, and tablets plus dynamic portrait/landscape rotation.
  - Self-contained Windows installer bundling official Google `adb` and `scrcpy-server` (Apache 2.0).
  - Hardware-accelerated H.264 decoding via WebCodecs (`1080p @ 60fps, 8 Mbps` default, with Sharp / Balanced / Low-Bandwidth presets) with automatic fallback when an OEM stream fails hardware decode.
  - Full mouse-to-touch control (`click` = tap, `hold` = long-press, `drag` = swipe, `wheel` = scroll, `Ctrl+Wheel` = pinch-to-zoom) and direct Windows keyboard input.
  - Physical device screen stays **ON by default** with a toolbar toggle to turn it off.
  - Toggleable audio streaming and clipboard sync for seamless coexistence with **Microsoft Phone Link**.
  - Built-in **local REST API**, **MCP server**, and **CLI** (active while the desktop app is open) so AI agents can inspect screenshots/UI trees and automate the connected Android device.
- **Pixel Companion App (`android/` — Kotlin + Jetpack Compose):**
  - Ultra-minimal optional helper APK (`com.pixelmirror.companion`) for Pixel 10 / Android 14–16 (other Android 11+ devices such as Samsung Galaxy can pair directly via **Settings → Developer options → Wireless debugging**).
  - Displays local Wi-Fi IP, Wireless Debugging & Developer Options readiness, pairing guide, and a **1-tap shortcut** (plus a Quick Settings tile) to open Wireless Debugging settings after a reboot.

## Repository Structure

```text
pixel-mirror/
├── android/                  # Minimal Pixel 10 Companion APK (Kotlin + Jetpack Compose)
├── desktop/                  # Windows 11 Tauri v2 + Rust desktop app, MCP server & CLI (built on MSI)
├── docs/
│   ├── ARCHITECTURE.md       # System architecture, Phone Link coexistence, and security model
│   ├── PROTOCOL.md           # Local REST API, MCP tool schemas, and Tauri IPC spec
│   └── MSI_HANDOFF.md        # Step-by-step build & dev guide for the Windows MSI machine
└── .github/workflows/
    ├── android-ci.yml        # Android lint, unit tests, and Debug APK artifact build
    ├── desktop-ci.yml        # Rust/Tauri lint, tests, sidecar bundling, and Windows .exe/.msi build
    └── release.yml           # Tag-triggered GitHub Release attaching Windows installer + Android APK
```

## Quick Start

### 1. Pixel Companion App (Android)
- Download the latest `pixel-mirror-companion-debug.apk` from **GitHub Actions** artifacts (or **Releases**), or build locally:
  ```bash
  cd android
  ./gradlew assembleDebug
  ```
- Install on your Pixel 10, grant Developer Options / Wireless Debugging via the in-app 1-tap shortcut, and pair once from the Windows app.

### 2. Windows 11 Desktop App (MSI)
See [`docs/MSI_HANDOFF.md`](docs/MSI_HANDOFF.md) for setting up and building the Rust + Tauri v2 Windows desktop app on your MSI laptop.

## Documentation

- [`CHANGELOG.md`](CHANGELOG.md) — Release history and unreleased changes (automatically published to GitHub Releases on `v*` tags).
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — Full design decisions, discovery/pairing flow, and Microsoft Phone Link notes.
- [`docs/PROTOCOL.md`](docs/PROTOCOL.md) — Local HTTP REST API, MCP server tools, and CLI specification for AI automation.
- [`docs/MSI_HANDOFF.md`](docs/MSI_HANDOFF.md) — Implementation blueprint for the Windows Rust desktop app.

## Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Scope:** Official Windows release artifacts built from this repository's public GitHub Actions workflow ([`.github/workflows/release.yml`](.github/workflows/release.yml)) — including the NSIS installer (`Pixel.Mirror_*_x64-setup.exe`), MSI installer (`Pixel.Mirror_*_x64_en-US.msi`), `pixel-mirror-cli.exe`, and `pixel-mirror-mcp.exe`. Bundled third-party binaries (such as Google's `adb.exe`) retain their original vendor signatures.
- **Provenance:** No release binaries are built or signed locally. All signed artifacts are built transparently from tagged commits in [`APATAKER/pixel-mirror`](https://github.com/APATAKER/pixel-mirror) via GitHub Actions.
- **Team Roles:**
  - **Committers & Reviewers:** [`@APATAKER`](https://github.com/APATAKER)
  - **Approvers:** [`@APATAKER`](https://github.com/APATAKER) (requires multi-factor authentication on GitHub and SignPath)
- **Privacy Policy:** Pixel Mirror operates strictly over your local network (`127.0.0.1` and local Wi-Fi mDNS/TLS). It does not collect telemetry, analytics, or transmit user data to external servers.

## License

This project is licensed under the [Apache License 2.0](LICENSE).
