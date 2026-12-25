# Changelog

All notable changes to **Pixel Mirror** are documented in this file.

Entries are written in plain, human-readable language paired lightly with technical context so anyone browsing the GitHub Releases page can quickly understand what changed.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html). When a release tag (`v*`) is pushed, GitHub Actions automatically extracts the matching section below (or summarizes commits since the previous tag) and publishes it as the GitHub Release notes.

## [Unreleased]

## [0.3.0] - 2026-12-26

### Improvements
- **Zero-copy video & audio streaming:** Reworked the Rust `scrcpy` frame pipeline and local WebSocket hub to share `bytes::Bytes` buffers directly instead of copying every frame twice, cutting CPU and memory churn during 60fps mirroring.
- **Smoother off-thread audio playback:** Moved stereo PCM audio buffering into a dedicated CSP-safe `AudioWorklet` ring buffer (`pcm-worklet.js`) with low-latency drift clamping and automatic fallback to scheduled Web Audio playback.
- **More responsive pointer & drag input:** Cached canvas viewport bounds across pointer moves (refreshing on resize and at gesture start) to eliminate per-move layout reads during mouse drags and scrolling.
- **Leaner, faster Windows release builds:** Tuned the Cargo release profile (`opt-level = 3`, thin LTO, single codegen unit, symbol stripping) and dropped unused mobile library crate types (`staticlib`/`cdylib`) from the desktop build.

## [0.2.2] - 2026-12-25

### What's New
- **In-app self-updates:** Pixel Mirror now checks GitHub Releases quietly on launch (plus a manual **Check for updates** button in the titlebar) and shows a compact **Update** pill with live download progress when a newer version ships. Updates are cryptographically verified (Ed25519 signatures via `tauri-plugin-updater` and `latest.json`), gracefully stop the active session and bundled `adb.exe`, install passively in place without losing saved devices or settings (`%APPDATA%\PixelMirror`), and relaunch automatically—never forcing a restart while mirroring.
- **Opt-in configuration cleanup on uninstall:** Both the NSIS (`.exe`) and MSI (`.msi`) uninstallers now include an unchecked-by-default option to delete saved devices, settings (`%APPDATA%\PixelMirror`), and WebView2 app data when you want a completely fresh reset (also supported silently via `/DELETEAPPDATA` for NSIS and `DELETE_APP_DATA=1` for MSI).

### Bug Fixes
- **Clean uninstalls and upgrades without locked ADB files:** Closing Pixel Mirror now shuts down its own bundled `adb.exe` server (without touching any external Android SDK ADB), and both NSIS and MSI installers/uninstallers stop running Pixel Mirror and bundled ADB processes before replacing or deleting files.

## [0.2.1] - 2026-12-25

### What's New & Improved
- **Live device status & Refresh button:** Replaced **Scan Wi-Fi** with a **Refresh** button that checks which phones are actually reachable right now (fast parallel TCP probes + 45-second mDNS cache expiry). Devices that disconnect or leave Wi-Fi now disappear instead of lingering on screen.
- **Clearer device lists:** Every saved phone now shows an **Online** or **Offline** badge, the titlebar updates to match your phone's live status, saved phones are no longer duplicated under **Discovered Devices**, and stale offline ADB entries are hidden.
- **Automatic screen fitting for any phone or PC monitor:** Pixel Mirror now reads your active monitor's usable screen area (DPI scaling, taskbar space, and multi-monitor setups) and sizes both the window and phone frame to match your Android device's exact aspect ratio with no black bars. Manual resizing snaps cleanly to the phone's proportions, and a new **Fit to Screen** button (`Ctrl+0` / `Cmd+0` or double-clicking the titlebar) resets the fit anytime.
- **Responsive bottom toolbar:** On narrow portrait windows, the bottom controls now wrap cleanly into two centered rows with shorter quality labels (`Native`, `1440p`, `1080p`, `720p`) instead of hiding buttons off the right edge.

### Bug Fixes
- **Instant cleanup when a phone disconnects:** Dropping a mirroring session now clears the old Wi-Fi ADB connection and cached network entry right away and refreshes device status immediately.
- **Better fit & scrolling on smaller laptops:** Lowered the default starting window height so it fits comfortably above the taskbar, and fixed vertical scrolling in the connect screen so top content is never cut off on short displays.

## [0.2.0] - 2026-12-25

### What's New
- **Support for multiple Android devices:** You can now pair and save more than one Android phone or tablet (stored in most-recently-used order), switch between them cleanly with the new **Disconnect & Switch Device** button, and remove individual devices with **Forget**.
- **Friendly phone names:** Pixel Mirror now displays your phone's real name (like *Pixel 10* or *Galaxy S25 Ultra*) instead of raw hardware model codes.
- **Helpful security warning banner:** If a phone brand blocks remote touch or keyboard control (such as Xiaomi/HyperOS, Oppo/OnePlus/Realme, or Samsung Auto Blocker), Pixel Mirror shows a dismissible banner explaining which setting to turn on.
- **Automatic GitHub Release notes:** Added `CHANGELOG.md` and an automated release notes generator so every tagged release includes readable release notes.

### Improvements
- **Cleaner device switching:** Disconnecting or switching phones now cleanly closes the previous Wi-Fi ADB connection and resets video, audio, touch state, and window layout so leftover activity from an old device never interferes with the next one.
- **Adaptive window sizing:** Automatically adjusts the window proportions for tall phones, unfolded foldables, and tablets.
- **Smoother video compatibility:** If a phone's video stream fails hardware decoding on your PC (WebCodecs), Pixel Mirror automatically falls back to a compatible decoder mode instead of showing a blank screen.
- **Works across Android 11+ devices:** Updated prompts, CLI help, and automation descriptions to cover Samsung, OnePlus, Xiaomi, and other Android 11+ devices alongside Pixel (all existing `pixel_*` automation tool names stay the same).

### Bug Fixes
- **Fixed pairing a second phone:** After pairing a new phone, Pixel Mirror now connects straight to that phone instead of accidentally jumping back to a previously saved one.
- **Fixed mixed-up IP addresses:** Device matching now compares exact IP addresses instead of partial text prefixes (so `192.168.1.1` won't collide with `192.168.1.10`).
- **Fixed phones with hyphens in their IDs:** Discovery now preserves full device identifiers containing hyphens.
- **More reliable pairing on Samsung and other brands:** Improved the waiting period after pairing over Wi-Fi, and automatically opens **Direct Connect** pre-filled with your phone's IP if it doesn't broadcast its port immediately.

## [0.1.2] - 2026-12-22

### What's New
- **Easier setup in the Android helper app:** Put the direct **Wireless Debugging** shortcut button front and center, and added `SECURITY.md`.
- **Transparent licensing & code signing:** Added the Apache 2.0 license (`LICENSE`) and SignPath Foundation code signing policy to `README.md` and release notes.

### Improvements
- Updated GitHub Actions build workflows to their latest major versions.
- Bumped the desktop app version to `0.1.2` and aligned license metadata to Apache-2.0.

## [0.1.1] - 2026-12-22

### Bug Fixes
- **More reliable Wi-Fi discovery & error messages:** Improved mDNS refresh behavior, automatic recovery from stale ADB connections, and clearer messages when a phone needs to be re-paired.
- **Fixed release publishing:** Corrected repository and asset path handling when uploading GitHub Release installers.

## [0.1.0] - 2026-12-22

### What's New
- **First release of Pixel Mirror:** Windows 11 desktop mirroring app (Tauri v2 + Rust + `scrcpy-server` v5.1) with Native quality mode, local REST API, MCP server for AI assistants, command-line tool, and optional Android companion APK.
- Automated build and release pipelines for the Windows installer and signed Android APK.

[Unreleased]: https://github.com/APATAKER/pixel-mirror/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/APATAKER/pixel-mirror/compare/v0.2.2...v0.3.0
[0.2.2]: https://github.com/APATAKER/pixel-mirror/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/APATAKER/pixel-mirror/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/APATAKER/pixel-mirror/compare/v0.1.2...v0.2.0
[0.1.2]: https://github.com/APATAKER/pixel-mirror/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/APATAKER/pixel-mirror/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/APATAKER/pixel-mirror/releases/tag/v0.1.0
