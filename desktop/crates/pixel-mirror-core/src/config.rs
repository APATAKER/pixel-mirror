use std::path::{Path, PathBuf};

use anyhow::Context;
use directories::BaseDirs;
use serde::{Deserialize, Serialize};

use crate::types::{PairedDevice, QualityPreset, StreamSettings};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PersistedSettings {
    #[serde(default)]
    pub preset: QualityPreset,
    #[serde(default)]
    pub audio_enabled: bool,
    #[serde(default)]
    pub clipboard_sync: bool,
}

impl From<&PersistedSettings> for StreamSettings {
    fn from(s: &PersistedSettings) -> Self {
        Self {
            preset: s.preset,
            max_size: s.preset.max_size(),
            max_fps: s.preset.max_fps(),
            video_bitrate_bps: s.preset.video_bitrate_bps(),
            audio_enabled: s.audio_enabled,
            clipboard_sync: s.clipboard_sync,
            physical_screen_on: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AppConfig {
    pub paired_device: Option<PairedDevice>,
    #[serde(default)]
    pub settings: PersistedSettings,
}

pub fn default_config_path() -> PathBuf {
    if let Ok(custom) = std::env::var("PIXEL_MIRROR_CONFIG_PATH") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata)
                .join("PixelMirror")
                .join("config.json");
        }
    }
    if let Some(dirs) = BaseDirs::new() {
        return dirs.config_dir().join("PixelMirror").join("config.json");
    }
    PathBuf::from("pixel-mirror-config.json")
}

pub fn load_config_from(path: &Path) -> anyhow::Result<AppConfig> {
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read config at {}", path.display()))?;
    if text.trim().is_empty() {
        return Ok(AppConfig::default());
    }
    let cfg: AppConfig = serde_json::from_str(&text)
        .with_context(|| format!("failed to parse config JSON at {}", path.display()))?;
    Ok(cfg)
}

pub fn save_config_to(path: &Path, config: &AppConfig) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create config dir {}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(config)?;
    std::fs::write(path, json)
        .with_context(|| format!("failed to write config at {}", path.display()))?;
    Ok(())
}

pub fn clear_paired_device_at(path: &Path) -> anyhow::Result<AppConfig> {
    let mut cfg = load_config_from(path)?;
    cfg.paired_device = None;
    save_config_to(path, &cfg)?;
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_save_load_and_clear() {
        let dir =
            std::env::temp_dir().join(format!("pixel_mirror_cfg_test_{}", std::process::id()));
        let path = dir.join("config.json");
        let _ = std::fs::remove_dir_all(&dir);

        let initial = load_config_from(&path).unwrap();
        assert!(initial.paired_device.is_none());
        assert_eq!(initial.settings.preset, QualityPreset::Balanced);

        let updated = AppConfig {
            paired_device: Some(PairedDevice {
                name: "Pixel 10".to_string(),
                serial_id: "58011FDAP00011".to_string(),
                last_host: "192.168.1.42".to_string(),
                last_port: 41923,
                mdns_instance_prefix: Some("adb-58011FDAP00011".to_string()),
                android_version: "16".to_string(),
            }),
            settings: PersistedSettings {
                preset: QualityPreset::Sharp,
                audio_enabled: true,
                clipboard_sync: false,
            },
        };
        save_config_to(&path, &updated).unwrap();

        let reloaded = load_config_from(&path).unwrap();
        assert_eq!(reloaded, updated);

        let cleared = clear_paired_device_at(&path).unwrap();
        assert!(cleared.paired_device.is_none());
        assert_eq!(cleared.settings.preset, QualityPreset::Sharp);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
