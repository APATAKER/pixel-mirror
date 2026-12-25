# Changelog

All notable changes to **Pixel Mirror** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

When a release tag (`v*`) is pushed, GitHub Actions automatically extracts the matching section below (or groups commits since the previous tag if no section exists yet) and publishes it as the GitHub Release notes.

## [Unreleased]

## [0.2.0] - 2026-12-25

### Added
- **Multi-device saved profiles:** Store multiple paired Android devices in most-recently-used order (`paired_devices` in config and `GET /v1/status`) while keeping legacy `paired_device` synced for backwards compatibility.
- **Device Switcher & Saved Devices UI:** Added a **Disconnect & Switch Device** button to the floating toolbar and a **Saved Devices** list on the connect screen with live Online badges and per-device **Connect** / **Forget** actions.
- **Per-device unpair API & CLI support:** Added optional `serial_id` to `unpair_device` (Tauri IPC), `POST /v1/devices/unpair`, and `pixel-mirror-cli unpair --serial-id <id>`.
- **Friendly Android device naming:** Resolve display names from `settings get global device_name` → `ro.product.marketname` → `ro.product.vendor.marketname` → `ro.product.model` so Samsung Galaxy and other Android phones display friendly marketing names instead of raw model codes.
- **OEM security block warnings:** Detect `INJECT_EVENTS` / `SecurityException` errors in `scrcpy-server` logs and display a dismissible banner with guidance for Xiaomi/HyperOS, Oppo/OnePlus/Realme, and Samsung Auto Blocker.
- **Automated release changelogs:** Added `CHANGELOG.md`, `.github/scripts/generate-release-notes.py`, and release workflow integration to attach curated or commit-derived release notes on every GitHub Release.

### Changed
- **Clean session cutoff & session-ID fencing:** Tag sessions with monotonic IDs so teardown events from a previous device cannot overwrite a newly connected session, explicitly disconnect Wi-Fi ADB TCP transports when disconnecting or switching devices, and fully reset video decoder, audio buffer, pointer state, and layout cache between devices.
- **Adaptive window sizing:** Scale the desktop window from live aspect ratio and screen bounds so tall phones, unfolded foldables, and tablets all fit cleanly.
- **WebCodecs decoder resilience:** Automatically fall back from `prefer-hardware` to `no-preference` (and baseline H.264 codec string if needed) when an OEM encoder profile fails hardware decoding.
- **Broad Android messaging:** Generalized target-device UI copy, error messages, CLI help, MCP tool descriptions, and docs to Android 11+ devices while preserving the **Pixel Mirror** project name and all 13 `pixel_*` MCP tool names.

### Fixed
- **Post-pair handoff bug:** Direct newly paired devices by host (and parsed `adb pair` GUID prefix) instead of calling generic auto-connect, preventing Pixel Mirror from reconnecting to an older saved phone right after pairing a new one.
- **IPv4 prefix collision in device matching:** Replaced `starts_with` host matching with exact parsed-host comparison so addresses like `192.168.1.1` never match `192.168.1.10:port`.
- **Hyphenated serial mDNS prefixes:** Parse `adb-<serial>-<suffix>` using `rsplit_once('-')` so device serials containing hyphens stay intact.
- **Uninterrupted post-pair mDNS discovery:** Avoid restarting the mDNS browser immediately after `adb pair`, extend the post-pair connect broadcast wait window to ~5 seconds (with targeted refreshes at 2.5s and 4s), and automatically expand & pre-fill Direct Connect with `<host>:` when Samsung/OEM devices do not emit `_adb-tls-connect._tcp` immediately after pairing.

## [0.1.2] - 2026-12-22

### Added
- Prioritized direct Wireless Debugging button in the Android companion app and added `SECURITY.md`.
- Added SignPath Foundation code signing policy and attribution in `README.md` and release notes.
- Added Apache License 2.0 (`LICENSE`).

### Changed
- Upgraded GitHub Actions workflows to the latest major versions.
- Bumped workspace version to `0.1.2` and aligned Cargo license metadata to `Apache-2.0`.

## [0.1.1] - 2026-12-22

### Fixed
- Hardened mDNS browser refresh, stale ADB transport recovery, and TLS pairing error classification.
- Fixed `gh release` repository and asset path handling in the release workflow.

## [0.1.0] - 2026-12-22

### Added
- Initial release of the **Pixel Mirror** monorepo (Windows 11 Tauri v2 + Rust desktop app, `scrcpy-server` v5.1 integration, Native quality preset, local REST API, MCP server, CLI, and Android Companion APK).
- Signed release APK and Windows installer CI/CD pipelines.

[Unreleased]: https://github.com/APATAKER/pixel-mirror/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/APATAKER/pixel-mirror/compare/v0.1.2...v0.2.0
[0.1.2]: https://github.com/APATAKER/pixel-mirror/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/APATAKER/pixel-mirror/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/APATAKER/pixel-mirror/releases/tag/v0.1.0
