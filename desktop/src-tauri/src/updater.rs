use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime, Url};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};
use tracing::info;

pub const UPDATE_PROGRESS_EVENT: &str = "pixel-mirror://update-progress";
pub const UPDATER_ENDPOINT_ENV: &str = "PIXEL_MIRROR_UPDATER_ENDPOINT";
pub const PROGRESS_EMIT_MIN_BYTES: u64 = 65_536;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateInfo {
    pub current_version: String,
    pub version: String,
    pub body: Option<String>,
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateProgressEvent {
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<u8>,
    pub message: Option<String>,
}

pub fn update_info_from_update(update: &Update) -> UpdateInfo {
    let date = update
        .raw_json
        .get("pub_date")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned)
        .or_else(|| update.date.map(|d| d.to_string()));

    UpdateInfo {
        current_version: update.current_version.clone(),
        version: update.version.clone(),
        body: update.body.clone(),
        date,
    }
}

pub fn parse_localhost_endpoint_override(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with("http://127.0.0.1:") && !trimmed.starts_with("http://localhost:") {
        return Err(format!(
            "Invalid {UPDATER_ENDPOINT_ENV}: must start with http://127.0.0.1: or http://localhost:"
        ));
    }

    let url =
        Url::parse(trimmed).map_err(|e| format!("Invalid {UPDATER_ENDPOINT_ENV} URL: {e}"))?;

    if url.scheme() != "http"
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.host_str(), Some("127.0.0.1") | Some("localhost"))
        || url.port().is_none()
    {
        return Err(format!(
            "Invalid {UPDATER_ENDPOINT_ENV}: only http://127.0.0.1:<port> or http://localhost:<port> overrides are allowed"
        ));
    }

    Ok(url)
}

pub fn resolve_endpoint_override() -> Result<Option<Url>, String> {
    match std::env::var(UPDATER_ENDPOINT_ENV) {
        Ok(raw) if !raw.trim().is_empty() => parse_localhost_endpoint_override(&raw).map(Some),
        Ok(_) | Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!(
            "Invalid {UPDATER_ENDPOINT_ENV}: value is not valid UTF-8"
        )),
    }
}

pub fn build_updater<R: Runtime>(app: &AppHandle<R>) -> Result<Updater, String> {
    let mut builder = app.updater_builder();

    if let Some(endpoint) = resolve_endpoint_override()? {
        info!("Using localhost updater endpoint override: {endpoint}");
        builder = builder
            .endpoints(vec![endpoint])
            .map_err(|e| format!("Failed to configure updater endpoint override: {e}"))?;
    }

    builder
        .build()
        .map_err(|e| format!("Failed to initialize updater: {e}"))
}

pub fn compute_progress_percent(downloaded_bytes: u64, total_bytes: Option<u64>) -> Option<u8> {
    let total = total_bytes?;
    if total == 0 {
        return None;
    }
    let pct = (u128::from(downloaded_bytes).saturating_mul(100) / u128::from(total)).min(100);
    Some(pct as u8)
}

pub fn emit_progress<R: Runtime>(app: &AppHandle<R>, event: UpdateProgressEvent) {
    let _ = app.emit(UPDATE_PROGRESS_EVENT, &event);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_localhost_endpoints() {
        let ip = parse_localhost_endpoint_override("http://127.0.0.1:8080/latest.json")
            .expect("127.0.0.1 with port should be accepted");
        assert_eq!(ip.as_str(), "http://127.0.0.1:8080/latest.json");

        let host = parse_localhost_endpoint_override("http://localhost:3456/releases/latest.json")
            .expect("localhost with port should be accepted");
        assert_eq!(host.as_str(), "http://localhost:3456/releases/latest.json");

        let bare = parse_localhost_endpoint_override("  http://127.0.0.1:9999  ")
            .expect("trimmed localhost endpoint should be accepted");
        assert_eq!(bare.port(), Some(9999));
    }

    #[test]
    fn rejects_non_localhost_and_malformed_endpoints() {
        let invalid = [
            "",
            "   ",
            "https://github.com/APATAKER/pixel-mirror/releases/latest/download/latest.json",
            "http://example.com:8080/latest.json",
            "http://192.168.1.10:8080/latest.json",
            "http://localhost.evil.com:8080/latest.json",
            "http://localhost:8080@evil.com/latest.json",
            "http://127.0.0.1:8080@evil.com/latest.json",
            "http://localhost/latest.json",
            "http://127.0.0.1/latest.json",
            "https://127.0.0.1:8080/latest.json",
            "https://localhost:8080/latest.json",
            "http://127.0.0.1:notaport/latest.json",
            "file:///tmp/latest.json",
        ];

        for candidate in invalid {
            assert!(
                parse_localhost_endpoint_override(candidate).is_err(),
                "expected endpoint {candidate:?} to be rejected"
            );
        }
    }

    #[test]
    fn computes_progress_percentage_safely() {
        assert_eq!(compute_progress_percent(0, None), None);
        assert_eq!(compute_progress_percent(500, None), None);
        assert_eq!(compute_progress_percent(0, Some(0)), None);
        assert_eq!(compute_progress_percent(100, Some(0)), None);

        assert_eq!(compute_progress_percent(0, Some(100)), Some(0));
        assert_eq!(compute_progress_percent(1, Some(3)), Some(33));
        assert_eq!(compute_progress_percent(50, Some(100)), Some(50));
        assert_eq!(compute_progress_percent(100, Some(100)), Some(100));
        assert_eq!(compute_progress_percent(250, Some(100)), Some(100));

        // Large values should not overflow u64 multiplication.
        assert_eq!(
            compute_progress_percent(u64::MAX / 2, Some(u64::MAX)),
            Some(49)
        );
        assert_eq!(
            compute_progress_percent((u64::MAX - 1) / 2, Some(u64::MAX - 1)),
            Some(50)
        );
        assert_eq!(
            compute_progress_percent(u64::MAX, Some(u64::MAX)),
            Some(100)
        );
    }
}
