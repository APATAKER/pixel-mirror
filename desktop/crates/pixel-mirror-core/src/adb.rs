use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, bail, Context};
use tokio::process::{Child, Command};
use tokio::time::timeout;

use crate::types::{AdbDeviceEntry, DiscoveredService, ServiceKind};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct AdbManager {
    adb_path: PathBuf,
    scrcpy_server_path: PathBuf,
    scrcpy_version: String,
}

impl AdbManager {
    pub fn new(resource_dir_hint: Option<PathBuf>) -> anyhow::Result<Self> {
        let adb_path = resolve_adb_path();
        let scrcpy_server_path = resolve_scrcpy_server_path(resource_dir_hint.as_deref())
            .context("unable to locate bundled scrcpy-server")?;
        let scrcpy_version = read_scrcpy_version(&scrcpy_server_path);
        Ok(Self {
            adb_path,
            scrcpy_server_path,
            scrcpy_version,
        })
    }

    pub fn adb_path(&self) -> &Path {
        &self.adb_path
    }

    pub fn scrcpy_server_path(&self) -> &Path {
        &self.scrcpy_server_path
    }

    pub fn scrcpy_version(&self) -> &str {
        &self.scrcpy_version
    }

    pub async fn stop_bundled_server_if_running(&self) {
        let current_exe = std::env::current_exe().ok();
        if !is_bundled_adb_path(&self.adb_path, current_exe.as_deref()) {
            return;
        }

        #[cfg(windows)]
        {
            let target = self.adb_path.clone();
            let running =
                tokio::task::spawn_blocking(move || find_running_adb_pids_for_path(&target))
                    .await
                    .unwrap_or_default();
            if running.is_empty() {
                return;
            }

            let _ = self
                .run_adb(&["kill-server"], Duration::from_millis(1200))
                .await;
            tokio::time::sleep(Duration::from_millis(150)).await;

            let target_after = self.adb_path.clone();
            let _ = tokio::task::spawn_blocking(move || {
                for pid in find_running_adb_pids_for_path(&target_after) {
                    terminate_pid(pid);
                }
            })
            .await;
        }

        #[cfg(not(windows))]
        {
            let _ = self
                .run_adb(&["kill-server"], Duration::from_millis(1200))
                .await;
        }
    }

    fn base_command(&self) -> Command {
        let mut cmd = Command::new(&self.adb_path);
        cmd.kill_on_drop(true);
        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd
    }

    async fn run_adb(&self, args: &[&str], wait: Duration) -> anyhow::Result<String> {
        let mut cmd = self.base_command();
        cmd.args(args);
        let out = timeout(wait, cmd.output())
            .await
            .with_context(|| format!("adb {:?} timed out after {:?}", args, wait))?
            .with_context(|| format!("failed to execute adb {:?}", args))?;

        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        if !out.status.success() {
            let msg = if stderr.trim().is_empty() {
                stdout.trim().to_string()
            } else {
                stderr.trim().to_string()
            };
            bail!("adb {:?} failed ({}): {}", args, out.status, msg);
        }
        Ok(if stdout.trim().is_empty() {
            stderr
        } else {
            stdout
        })
    }

    pub async fn pair(&self, host: &str, port: u16, code: &str) -> anyhow::Result<String> {
        let addr = format_host_port(host, port);
        let trimmed_code = code.trim();
        if trimmed_code.is_empty() {
            bail!("pairing code cannot be empty");
        }
        let mut cmd = self.base_command();
        cmd.args(["pair", &addr, trimmed_code]);
        let out = timeout(Duration::from_secs(20), cmd.output())
            .await
            .context("adb pair timed out")?
            .context("failed to run adb pair")?;

        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if !out.status.success()
            || (!combined.contains("Successfully paired")
                && combined.to_ascii_lowercase().contains("failed"))
        {
            bail!("adb pair {} failed: {}", addr, combined.trim());
        }
        Ok(combined.trim().to_string())
    }

    pub async fn connect(&self, addr: &str) -> anyhow::Result<String> {
        let out = self
            .run_adb(&["connect", addr], Duration::from_secs(10))
            .await?;
        let lower = out.to_ascii_lowercase();
        if lower.contains("failed") || lower.contains("cannot connect") || lower.contains("unable")
        {
            let tcp_open = tokio::time::timeout(
                Duration::from_millis(800),
                tokio::net::TcpStream::connect(addr),
            )
            .await
            .is_ok_and(|res| res.is_ok());
            bail!("{}", classify_connect_failure(addr, out.trim(), tcp_open));
        }
        Ok(out.trim().to_string())
    }

    pub async fn disconnect(&self, addr: &str) -> anyhow::Result<()> {
        let _ = self
            .run_adb(&["disconnect", addr], Duration::from_secs(5))
            .await;
        Ok(())
    }

    pub async fn prune_offline_devices(&self) {
        if let Ok(devs) = self.devices().await {
            for dev in devs {
                if dev.state == "offline" && dev.serial.contains(':') {
                    let _ = self.disconnect(&dev.serial).await;
                }
            }
        }
    }

    pub async fn devices(&self) -> anyhow::Result<Vec<AdbDeviceEntry>> {
        let out = self
            .run_adb(&["devices", "-l"], Duration::from_secs(5))
            .await?;
        Ok(parse_adb_devices(&out))
    }

    pub async fn mdns_services(&self) -> anyhow::Result<Vec<DiscoveredService>> {
        let out = self
            .run_adb(&["mdns", "services"], Duration::from_secs(5))
            .await?;
        Ok(parse_adb_mdns_services(&out))
    }

    pub async fn get_prop(&self, serial: &str, prop: &str) -> anyhow::Result<String> {
        let out = self
            .run_adb(
                &["-s", serial, "shell", "getprop", prop],
                Duration::from_secs(5),
            )
            .await?;
        Ok(out.trim().to_string())
    }

    pub async fn get_setting(
        &self,
        serial: &str,
        namespace: &str,
        key: &str,
    ) -> anyhow::Result<String> {
        let out = self
            .run_adb(
                &["-s", serial, "shell", "settings", "get", namespace, key],
                Duration::from_secs(3),
            )
            .await?;
        Ok(out.trim().to_string())
    }

    pub async fn push(&self, serial: &str, local: &Path, remote: &str) -> anyhow::Result<()> {
        let local_str = local
            .to_str()
            .ok_or_else(|| anyhow!("non-UTF8 path: {}", local.display()))?;
        self.run_adb(
            &["-s", serial, "push", local_str, remote],
            Duration::from_secs(15),
        )
        .await?;
        Ok(())
    }

    pub async fn forward_ephemeral(
        &self,
        serial: &str,
        remote_abstract: &str,
    ) -> anyhow::Result<u16> {
        let remote = format!("localabstract:{remote_abstract}");
        let out = self
            .run_adb(
                &["-s", serial, "forward", "tcp:0", &remote],
                Duration::from_secs(5),
            )
            .await?;
        let port: u16 = out
            .trim()
            .parse()
            .with_context(|| format!("unexpected adb forward port output: '{}'", out.trim()))?;
        Ok(port)
    }

    pub async fn forward_remove(&self, serial: &str, local_port: u16) -> anyhow::Result<()> {
        let local = format!("tcp:{local_port}");
        let _ = self
            .run_adb(
                &["-s", serial, "forward", "--remove", &local],
                Duration::from_secs(5),
            )
            .await;
        Ok(())
    }

    pub async fn screencap_png(&self, serial: &str) -> anyhow::Result<Vec<u8>> {
        let mut cmd = self.base_command();
        cmd.args(["-s", serial, "exec-out", "screencap", "-p"]);
        let out = timeout(Duration::from_secs(10), cmd.output())
            .await
            .context("adb screencap timed out")?
            .context("failed to execute adb screencap")?;

        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            bail!("adb screencap failed: {}", err.trim());
        }
        if !out.stdout.starts_with(b"\x89PNG\r\n\x1a\n") {
            bail!(
                "adb screencap did not return valid PNG bytes (got {} bytes)",
                out.stdout.len()
            );
        }
        Ok(out.stdout)
    }

    pub async fn dump_ui_xml(&self, serial: &str) -> anyhow::Result<String> {
        let remote_path = "/data/local/tmp/pixel_mirror_ui.xml";
        let dump_out = self
            .run_adb(
                &["-s", serial, "shell", "uiautomator", "dump", remote_path],
                Duration::from_secs(10),
            )
            .await?;
        if dump_out.to_ascii_lowercase().contains("error") && !dump_out.contains(remote_path) {
            bail!("uiautomator dump failed: {}", dump_out.trim());
        }

        let mut cmd = self.base_command();
        cmd.args(["-s", serial, "exec-out", "cat", remote_path]);
        let cat_out = timeout(Duration::from_secs(5), cmd.output())
            .await
            .context("adb exec-out cat UI xml timed out")?
            .context("failed to read dumped UI xml")?;
        if !cat_out.status.success() {
            bail!(
                "failed to read {}: {}",
                remote_path,
                String::from_utf8_lossy(&cat_out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&cat_out.stdout).to_string())
    }

    pub async fn launch_app(&self, serial: &str, package_name: &str) -> anyhow::Result<()> {
        validate_package_name(package_name)?;
        self.run_adb(
            &[
                "-s",
                serial,
                "shell",
                "monkey",
                "-p",
                package_name,
                "-c",
                "android.intent.category.LAUNCHER",
                "1",
            ],
            Duration::from_secs(8),
        )
        .await?;
        Ok(())
    }

    pub fn spawn_scrcpy_server(
        &self,
        serial: &str,
        server_args: &[String],
    ) -> anyhow::Result<Child> {
        let mut cmd = self.base_command();
        cmd.arg("-s")
            .arg(serial)
            .arg("shell")
            .arg("CLASSPATH=/data/local/tmp/scrcpy-server.jar")
            .arg("app_process")
            .arg("/")
            .arg("com.genymobile.scrcpy.Server")
            .arg(&self.scrcpy_version)
            .args(server_args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        cmd.spawn()
            .context("failed to spawn scrcpy-server via adb app_process")
    }
}

pub fn classify_connect_failure(addr: &str, adb_output: &str, tcp_open: bool) -> String {
    let lower = adb_output.to_ascii_lowercase();
    let refused_or_timeout = lower.contains("refused")
        || lower.contains("10061")
        || lower.contains("timed out")
        || lower.contains("10060")
        || lower.contains("unreachable")
        || lower.contains("no route");

    if tcp_open && !refused_or_timeout {
        return format!(
            "Pairing required: Device at {addr} rejected this PC's certificate (forgotten or not yet paired). Tap \"Pair device with pairing code\" in Wireless Debugging on your Android device, then click Refresh to re-pair."
        );
    }
    format!("adb connect {addr} failed: {adb_output}")
}

pub fn parse_pair_guid(output: &str) -> Option<String> {
    let start = output.find("[guid=")? + "[guid=".len();
    let rest = &output[start..];
    let end = rest.find(']')?;
    let guid = rest[..end].trim();
    if guid.is_empty() {
        None
    } else {
        Some(guid.to_string())
    }
}

pub fn validate_package_name(pkg: &str) -> anyhow::Result<()> {
    if pkg.is_empty()
        || !pkg.contains('.')
        || !pkg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
    {
        bail!("invalid Android package name: '{pkg}'");
    }
    Ok(())
}

pub fn format_host_port(host: &str, port: u16) -> String {
    let clean = host.trim().trim_start_matches('[').trim_end_matches(']');
    if clean.contains(':') {
        format!("[{clean}]:{port}")
    } else {
        format!("{clean}:{port}")
    }
}

pub fn parse_adb_devices(output: &str) -> Vec<AdbDeviceEntry> {
    let mut entries = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("List of devices") || trimmed.starts_with('*')
        {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        let mut model = None;
        let mut device = None;
        let mut transport_id = None;
        for token in parts {
            if let Some(v) = token.strip_prefix("model:") {
                model = Some(v.replace('_', " "));
            } else if let Some(v) = token.strip_prefix("device:") {
                device = Some(v.to_string());
            } else if let Some(v) = token.strip_prefix("transport_id:") {
                transport_id = Some(v.to_string());
            }
        }
        entries.push(AdbDeviceEntry {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
            device,
            transport_id,
        });
    }
    entries
}

pub fn parse_adb_mdns_services(output: &str) -> Vec<DiscoveredService> {
    let mut out = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("List of discovered")
            || trimmed.starts_with('*')
        {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 3 {
            continue;
        }
        let instance = cols[0];
        let service_type = cols[1];
        let endpoint = cols[2];

        let kind = if service_type.contains("_adb-tls-connect") {
            ServiceKind::Connect
        } else if service_type.contains("_adb-tls-pairing") {
            ServiceKind::Pairing
        } else {
            continue;
        };

        let Some((raw_host, raw_port)) = endpoint.rsplit_once(':') else {
            continue;
        };
        let Ok(port) = raw_port.parse::<u16>() else {
            continue;
        };
        let host = raw_host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        out.push(DiscoveredService {
            kind,
            instance_name: instance.to_string(),
            host,
            port,
            device_name: None,
        });
    }
    out
}

fn resolve_adb_path() -> PathBuf {
    if let Ok(env_path) = std::env::var("PIXEL_MIRROR_ADB_PATH") {
        let p = PathBuf::from(env_path);
        if p.exists() {
            return p;
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidates = [
                dir.join("adb.exe"),
                dir.join("adb-x86_64-pc-windows-msvc.exe"),
                dir.join("binaries").join("adb-x86_64-pc-windows-msvc.exe"),
                dir.join("binaries").join("adb.exe"),
            ];
            for c in candidates {
                if c.exists() {
                    return c;
                }
            }
        }
    }

    let dev_candidates = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../src-tauri/binaries/adb-x86_64-pc-windows-msvc.exe"),
        PathBuf::from("src-tauri/binaries/adb-x86_64-pc-windows-msvc.exe"),
        PathBuf::from("desktop/src-tauri/binaries/adb-x86_64-pc-windows-msvc.exe"),
    ];
    for c in dev_candidates {
        if c.exists() {
            return c;
        }
    }

    PathBuf::from("adb")
}

fn normalize_windows_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
        .unwrap_or(&raw);
    stripped
        .replace('/', r"\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn paths_match_windows(a: &Path, b: &Path) -> bool {
    normalize_windows_path(a) == normalize_windows_path(b)
}

fn is_bundled_adb_path(adb_path: &Path, current_exe: Option<&Path>) -> bool {
    let Some(exe) = current_exe else {
        return false;
    };
    let Some(exe_dir) = exe.parent() else {
        return false;
    };
    let Some(adb_parent) = adb_path.parent() else {
        return false;
    };
    if adb_parent.as_os_str().is_empty() {
        return false;
    }

    let dirs_match = |a: &Path, b: &Path| {
        if cfg!(windows) {
            paths_match_windows(a, b)
        } else {
            a == b
        }
    };

    if dirs_match(adb_parent, exe_dir) {
        return true;
    }
    if adb_parent
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("binaries"))
    {
        if let Some(grandparent) = adb_parent.parent() {
            return dirs_match(grandparent, exe_dir);
        }
    }
    false
}

#[cfg(windows)]
fn find_running_adb_pids_for_path(target: &Path) -> Vec<u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let mut pids = Vec::new();
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return pids;
    }

    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

    if unsafe { Process32FirstW(snapshot, &mut entry) } != 0 {
        loop {
            let name_len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let exe_name = String::from_utf16_lossy(&entry.szExeFile[..name_len]);
            if exe_name.eq_ignore_ascii_case("adb.exe") {
                let handle = unsafe {
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID)
                };
                if !handle.is_null() {
                    let mut buf = vec![0u16; 4096];
                    let mut size = buf.len() as u32;
                    let ok = unsafe {
                        QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size)
                    };
                    unsafe {
                        CloseHandle(handle);
                    }
                    if ok != 0 {
                        let image_path = String::from_utf16_lossy(&buf[..size as usize]);
                        if paths_match_windows(Path::new(&image_path), target) {
                            pids.push(entry.th32ProcessID);
                        }
                    }
                }
            }
            if unsafe { Process32NextW(snapshot, &mut entry) } == 0 {
                break;
            }
        }
    }

    unsafe {
        CloseHandle(snapshot);
    }
    pids
}

#[cfg(windows)]
fn terminate_pid(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if !handle.is_null() {
        unsafe {
            TerminateProcess(handle, 0);
            CloseHandle(handle);
        }
    }
}

fn resolve_scrcpy_server_path(hint: Option<&Path>) -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("PIXEL_MIRROR_SCRCPY_SERVER") {
        let p = PathBuf::from(env_path);
        if p.exists() {
            return Some(p);
        }
    }

    if let Some(dir) = hint {
        for c in [
            dir.join("scrcpy-server"),
            dir.join("resources/scrcpy-server"),
        ] {
            if c.exists() {
                return Some(c);
            }
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for c in [
                dir.join("resources/scrcpy-server"),
                dir.join("scrcpy-server"),
            ] {
                if c.exists() {
                    return Some(c);
                }
            }
        }
    }

    let dev_candidates = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/resources/scrcpy-server"),
        PathBuf::from("src-tauri/resources/scrcpy-server"),
        PathBuf::from("desktop/src-tauri/resources/scrcpy-server"),
    ];
    dev_candidates.into_iter().find(|c| c.exists())
}

fn normalize_scrcpy_version(raw: &str) -> String {
    let trimmed = raw
        .trim_start_matches('\u{feff}')
        .trim()
        .trim_start_matches('v');
    if trimmed.is_empty() {
        "5.1".to_string()
    } else {
        trimmed.to_string()
    }
}

fn read_scrcpy_version(server_path: &Path) -> String {
    let ver_file = server_path.with_file_name("scrcpy-server.version");
    if let Ok(raw) = std::fs::read_to_string(&ver_file) {
        return normalize_scrcpy_version(&raw);
    }
    "5.1".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices_and_mdns_services() {
        let dev_out = "\
List of devices attached
192.168.1.42:41923     device product:komodo model:Pixel_10 device:komodo transport_id:4
emulator-5554          offline transport_id:1
";
        let devs = parse_adb_devices(dev_out);
        assert_eq!(devs.len(), 2);
        assert_eq!(devs[0].serial, "192.168.1.42:41923");
        assert_eq!(devs[0].state, "device");
        assert_eq!(devs[0].model.as_deref(), Some("Pixel 10"));

        let mdns_out = "\
List of discovered mdns services
adb-58011FDAP00011-a1b2c3\t_adb-tls-connect._tcp\t192.168.1.42:41923
studio-998877\t_adb-tls-pairing._tcp\t192.168.1.42:37123
";
        let svcs = parse_adb_mdns_services(mdns_out);
        assert_eq!(svcs.len(), 2);
        assert_eq!(svcs[0].kind, ServiceKind::Connect);
        assert_eq!(svcs[0].host, "192.168.1.42");
        assert_eq!(svcs[0].port, 41923);
        assert_eq!(svcs[1].kind, ServiceKind::Pairing);
        assert_eq!(svcs[1].port, 37123);
    }

    #[test]
    fn validates_package_names() {
        assert!(validate_package_name("com.android.settings").is_ok());
        assert!(validate_package_name("com.google.android.youtube").is_ok());
        assert!(validate_package_name("settings").is_err());
        assert!(validate_package_name("com.foo; rm -rf /").is_err());
    }

    #[test]
    fn strips_utf8_bom_and_v_prefix_from_scrcpy_version() {
        assert_eq!(normalize_scrcpy_version("\u{feff}5.1\r\n"), "5.1");
        assert_eq!(normalize_scrcpy_version("v5.1"), "5.1");
        assert_eq!(normalize_scrcpy_version("\u{feff}  \n"), "5.1");
    }

    #[test]
    fn classifies_tls_pairing_rejection_vs_connection_refused() {
        let rejected = classify_connect_failure(
            "192.168.1.8:34453",
            "failed to connect to '192.168.1.8:34453'",
            true,
        );
        assert!(rejected.contains("Pairing required"));
        assert!(rejected.contains("Pair device with pairing code"));
        assert!(rejected.contains("click Refresh to re-pair"));

        let refused = classify_connect_failure(
            "192.168.1.8:41079",
            "cannot connect to 192.168.1.8:41079: No connection could be made because the target machine actively refused it. (10061)",
            false,
        );
        assert!(refused.starts_with("adb connect 192.168.1.8:41079 failed:"));
    }

    #[test]
    fn parses_guid_from_adb_pair_output() {
        assert_eq!(
            parse_pair_guid(
                "Successfully paired to 192.168.1.55:37123 [guid=adb-R5CX123456A-XyZ9]"
            ),
            Some("adb-R5CX123456A-XyZ9".to_string())
        );
        assert_eq!(parse_pair_guid("Successfully paired [guid=   ]"), None);
        assert_eq!(
            parse_pair_guid("Failed: Wrong password or connection was dropped."),
            None
        );
    }

    #[test]
    fn detects_bundled_adb_vs_external_adb() {
        let exe = Path::new(r"D:\Program Files\Pixel Mirror\pixel-mirror.exe");
        assert!(is_bundled_adb_path(
            Path::new(r"D:\Program Files\Pixel Mirror\adb.exe"),
            Some(exe)
        ));
        assert!(is_bundled_adb_path(
            Path::new(r"D:\Program Files\Pixel Mirror\binaries\adb-x86_64-pc-windows-msvc.exe"),
            Some(exe)
        ));
        assert!(!is_bundled_adb_path(Path::new("adb"), Some(exe)));
        assert!(!is_bundled_adb_path(
            Path::new(r"C:\Android\Sdk\platform-tools\adb.exe"),
            Some(exe)
        ));
        assert!(!is_bundled_adb_path(
            Path::new(r"D:\Program Files\Pixel Mirror\adb.exe"),
            None
        ));
    }

    #[test]
    fn matches_windows_paths_case_insensitively_and_strips_verbatim_prefix() {
        assert!(paths_match_windows(
            Path::new(r"\\?\D:\Program Files\Pixel Mirror\adb.exe"),
            Path::new("d:/program files/pixel mirror/adb.exe")
        ));
        assert!(!paths_match_windows(
            Path::new(r"D:\Program Files\Pixel Mirror\adb.exe"),
            Path::new(r"C:\Android\Sdk\platform-tools\adb.exe")
        ));
    }
}
