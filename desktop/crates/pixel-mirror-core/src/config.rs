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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_device: Option<PairedDevice>,
    #[serde(default)]
    pub paired_devices: Vec<PairedDevice>,
    #[serde(default)]
    pub settings: PersistedSettings,
}

impl AppConfig {
    pub fn normalize(&mut self) {
        if let Some(legacy) = self.paired_device.clone() {
            let exists = self.paired_devices.iter().any(|existing| {
                (!legacy.serial_id.is_empty() && existing.serial_id == legacy.serial_id)
                    || (legacy.serial_id.is_empty()
                        && existing.serial_id.is_empty()
                        && !legacy.last_host.is_empty()
                        && existing.last_host == legacy.last_host)
            });
            if !exists {
                self.paired_devices.insert(0, legacy);
            }
        }

        let mut seen = std::collections::HashSet::new();
        self.paired_devices.retain(|d| {
            let key = if !d.serial_id.is_empty() {
                format!("id:{}", d.serial_id)
            } else {
                format!("ep:{}:{}", d.last_host, d.last_port)
            };
            seen.insert(key)
        });

        self.paired_device = self.paired_devices.first().cloned();
    }

    pub fn upsert_paired_device(&mut self, device: PairedDevice) {
        self.paired_devices.retain(|existing| {
            let same_serial =
                !device.serial_id.is_empty() && existing.serial_id == device.serial_id;
            let same_host_no_serial = device.serial_id.is_empty()
                && !device.last_host.is_empty()
                && existing.last_host == device.last_host;
            !(same_serial || same_host_no_serial)
        });
        self.paired_devices.insert(0, device);
        self.normalize();
    }

    pub fn remove_paired_device(&mut self, target: &str) -> Vec<PairedDevice> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let mut removed = Vec::new();
        let mut retained = Vec::with_capacity(self.paired_devices.len());
        for dev in self.paired_devices.drain(..) {
            let matches = dev.serial_id == trimmed
                || dev.mdns_instance_prefix.as_deref() == Some(trimmed)
                || (!dev.last_host.is_empty() && dev.last_host == trimmed)
                || (!dev.last_host.is_empty()
                    && dev.last_port > 0
                    && crate::adb::format_host_port(&dev.last_host, dev.last_port) == trimmed);
            if matches {
                removed.push(dev);
            } else {
                retained.push(dev);
            }
        }
        self.paired_devices = retained;
        self.normalize();
        removed
    }

    pub fn clear_all_paired_devices(&mut self) {
        self.paired_devices.clear();
        self.paired_device = None;
    }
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
    let mut cfg: AppConfig = serde_json::from_str(&text)
        .with_context(|| format!("failed to parse config JSON at {}", path.display()))?;
    cfg.normalize();
    Ok(cfg)
}

pub fn save_config_to(path: &Path, config: &AppConfig) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create config dir {}", parent.display()))?;
    }
    let mut normalized = config.clone();
    normalized.normalize();
    let json = serde_json::to_string_pretty(&normalized)?;
    std::fs::write(path, json)
        .with_context(|| format!("failed to write config at {}", path.display()))?;
    Ok(())
}

pub fn clear_paired_device_at(path: &Path) -> anyhow::Result<AppConfig> {
    let mut cfg = load_config_from(path)?;
    cfg.clear_all_paired_devices();
    save_config_to(path, &cfg)?;
    Ok(cfg)
}

pub fn remove_paired_device_at(
    path: &Path,
    target: &str,
) -> anyhow::Result<(AppConfig, Vec<PairedDevice>)> {
    let mut cfg = load_config_from(path)?;
    let removed = cfg.remove_paired_device(target);
    save_config_to(path, &cfg)?;
    Ok((cfg, removed))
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

        let pixel = PairedDevice {
            name: "Pixel 10".to_string(),
            serial_id: "58011FDAP00011".to_string(),
            last_host: "192.168.1.42".to_string(),
            last_port: 41923,
            mdns_instance_prefix: Some("adb-58011FDAP00011".to_string()),
            android_version: "16".to_string(),
            manufacturer: Some("Google".to_string()),
        };
        let updated = AppConfig {
            paired_device: Some(pixel.clone()),
            paired_devices: vec![pixel],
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
        assert!(cleared.paired_devices.is_empty());
        assert_eq!(cleared.settings.preset, QualityPreset::Sharp);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_single_paired_device_json() {
        let dir =
            std::env::temp_dir().join(format!("pixel_mirror_cfg_migrate_{}", std::process::id()));
        let path = dir.join("config.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let legacy_json = r#"{
  "paired_device": {
    "name": "Pixel 10",
    "serial_id": "58011FDAP00011",
    "last_host": "192.168.1.42",
    "last_port": 41923,
    "mdns_instance_prefix": "adb-58011FDAP00011",
    "android_version": "16"
  },
  "settings": {
    "preset": "balanced",
    "audio_enabled": false,
    "clipboard_sync": false
  }
}"#;
        std::fs::write(&path, legacy_json).unwrap();

        let cfg = load_config_from(&path).unwrap();
        assert_eq!(cfg.paired_devices.len(), 1);
        assert_eq!(cfg.paired_devices[0].name, "Pixel 10");
        assert_eq!(cfg.paired_devices[0].manufacturer, None);
        assert_eq!(cfg.paired_device.as_ref(), cfg.paired_devices.first());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upserts_multiple_devices_in_mru_order_and_removes_single_device() {
        let mut cfg = AppConfig::default();
        let pixel = PairedDevice {
            name: "Pixel 10".to_string(),
            serial_id: "58011FDAP00011".to_string(),
            last_host: "192.168.1.42".to_string(),
            last_port: 41923,
            mdns_instance_prefix: Some("adb-58011FDAP00011".to_string()),
            android_version: "16".to_string(),
            manufacturer: Some("Google".to_string()),
        };
        let samsung = PairedDevice {
            name: "Galaxy S25 Ultra".to_string(),
            serial_id: "R5CX123456A".to_string(),
            last_host: "192.168.1.55".to_string(),
            last_port: 39101,
            mdns_instance_prefix: Some("adb-R5CX123456A".to_string()),
            android_version: "16".to_string(),
            manufacturer: Some("Samsung".to_string()),
        };

        cfg.upsert_paired_device(pixel.clone());
        cfg.upsert_paired_device(samsung.clone());
        assert_eq!(cfg.paired_devices.len(), 2);
        assert_eq!(cfg.paired_devices[0].serial_id, samsung.serial_id);
        assert_eq!(cfg.paired_devices[1].serial_id, pixel.serial_id);
        assert_eq!(
            cfg.paired_device.as_ref().map(|d| d.serial_id.as_str()),
            Some("R5CX123456A")
        );

        let mut pixel_updated = pixel.clone();
        pixel_updated.last_port = 42000;
        cfg.upsert_paired_device(pixel_updated);
        assert_eq!(cfg.paired_devices.len(), 2);
        assert_eq!(cfg.paired_devices[0].serial_id, pixel.serial_id);
        assert_eq!(cfg.paired_devices[0].last_port, 42000);
        assert_eq!(cfg.paired_devices[1].serial_id, samsung.serial_id);

        let removed = cfg.remove_paired_device("R5CX123456A");
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].name, "Galaxy S25 Ultra");
        assert_eq!(cfg.paired_devices.len(), 1);
        assert_eq!(cfg.paired_devices[0].serial_id, pixel.serial_id);
        assert_eq!(
            cfg.paired_device.as_ref().map(|d| d.serial_id.as_str()),
            Some("58011FDAP00011")
        );
    }
}
