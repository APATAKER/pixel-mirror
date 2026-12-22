# MSI Windows 11 Desktop Development Handoff

This guide is for building and running the **Rust + Tauri v2** Windows 11 desktop application (`desktop/`) directly on your **MSI** machine against your live **Google Pixel 10**.

---

## 1. Prerequisites on MSI

Verify these tools are installed in PowerShell:
```powershell
rustc --version
cargo --version
node --version
npm --version
```
If Tauri CLI isn't installed yet:
```powershell
cargo install tauri-cli --version "^2"
```
(Windows 11 already includes Microsoft Edge **WebView2**.)

---

## 2. Planned Workspace Structure (`desktop/`)

Create a Cargo workspace at `desktop/Cargo.toml`:

```text
desktop/
├── Cargo.toml                         # Rust workspace root
├── scripts/
│   └── fetch-sidecars.ps1             # Downloads official Google adb + scrcpy-server v3.x
├── crates/
│   ├── pixel-mirror-core/             # mDNS discovery, ADB manager, scrcpy-server protocol, uiautomator parser
│   ├── pixel-mirror-api/              # Axum local REST server (127.0.0.1:47821) + stream WS
│   ├── pixel-mirror-mcp/              # MCP stdio server exposing pixel_* tools (see docs/PROTOCOL.md)
│   └── pixel-mirror-cli/              # CLI client (pixel-mirror-cli.exe)
├── src-tauri/                         # Tauri v2 desktop shell (standard window, IPC commands, sidecar config)
│   ├── Cargo.toml
│   ├── tauri.conf.json
│   ├── binaries/                      # Bundled adb-x86_64-pc-windows-msvc.exe (+ AdbWin*.dll)
│   └── resources/                     # Bundled scrcpy-server (JAR)
└── ui/                                # Vite + TypeScript dark bezel UI (WebCodecs H.264 + WebAudio + toolbar)
```

---

## 3. Core Implementation Requirements (Locked-In Decisions)

1. **Discovery & Pairing (`pixel-mirror-core`):**
   - Use `mdns-sd` crate to browse `_adb-tls-connect._tcp.local.` and `_adb-tls-pairing._tcp.local.`.
   - One-time pairing flow via `adb pair <host>:<port> <code>`. Persist paired device identity in `%APPDATA%\PixelMirror\config.json` with an **Unpair** button.
2. **Bundled Sidecars:**
   - Download official Google `platform-tools-latest-windows.zip` (`adb.exe`, `AdbWinApi.dll`, `AdbWinUsbApi.dll`) and official `scrcpy-server-v3.1` (or latest v3.x) from GitHub Releases.
   - Launch `scrcpy-server` over ADB reverse/forward tunnel with H.264 video, raw-stream/framed metadata, configurable `max_size`/`max_fps`/`video_bit_rate`, and toggleable audio (`audio=true/false`) + clipboard (`clipboard_autosync=false` by default for Phone Link compatibility).
3. **Video Quality Presets:**
   - **Balanced (Default):** `1080` max-size, `60` fps, `8_000_000` bps
   - **Sharp:** `1440` max-size, `60` fps, `16_000_000` bps
   - **Low-Bandwidth:** `720` max-size, `60` fps, `4_000_000` bps
4. **Window & UX:**
   - **Standard desktop window** (starts/stops cleanly with the window; no forced system tray daemon).
   - Dark floating phone bezel that dynamically resizes when the Pixel rotates portrait ↔ landscape.
   - Pixel physical screen stays **ON by default**; toolbar button toggles screen power (`SC_CONTROL_MSG_TYPE_SET_DISPLAY_POWER`).
   - Floating toolbar: **Back**, **Home**, **Recents**, **Screen On/Off**, **Audio Mute**, **Clipboard Sync**, **Quality Preset**, **Fullscreen**, **Unpair**.
   - Input: click=tap, hold=long-press, drag=live swipe, wheel=scroll, `Ctrl+Wheel`=2-finger pinch-to-zoom, direct keyboard typing, `Esc`=Back, `Home`=Home.
5. **AI Automation (`docs/PROTOCOL.md`):**
   - Start `pixel-mirror-api` (`127.0.0.1:47821`) whenever the desktop app is open.
   - Provide `pixel-mirror-mcp` and `pixel-mirror-cli` binaries.

---

## 4. CI/CD Activation

`.github/workflows/desktop-ci.yml` and `.github/workflows/release.yml` are already wired up in this repository! As soon as `desktop/Cargo.toml` is pushed to GitHub:
- `desktop-ci.yml` automatically runs `cargo fmt --check`, `cargo clippy`, `cargo test`, downloads Google `adb` + `scrcpy-server`, builds the self-contained Windows `.exe` / `.msi` installer via Tauri, and uploads it as a GitHub Actions artifact.
- Pushing a version tag (`git tag v0.1.0 && git push origin v0.1.0`) triggers `release.yml` to publish both the **Windows Installer** and the **Pixel Companion APK** to GitHub Releases.
