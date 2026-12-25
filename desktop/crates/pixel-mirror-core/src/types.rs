use bytes::{Bytes, BytesMut};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    Disconnected,
    Discovering,
    Connecting,
    Connected,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    Portrait,
    Landscape,
}

impl Orientation {
    pub fn from_dimensions(width: u32, height: u32) -> Self {
        if width > height {
            Self::Landscape
        } else {
            Self::Portrait
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum QualityPreset {
    Native,
    Sharp,
    #[default]
    Balanced,
    LowBandwidth,
}

impl QualityPreset {
    pub fn max_size(self) -> u32 {
        match self {
            Self::Native => 0,
            Self::Sharp => 1440,
            Self::Balanced => 1080,
            Self::LowBandwidth => 720,
        }
    }

    pub fn max_fps(self) -> u32 {
        60
    }

    pub fn video_bitrate_bps(self) -> u32 {
        match self {
            Self::Native => 24_000_000,
            Self::Sharp => 16_000_000,
            Self::Balanced => 8_000_000,
            Self::LowBandwidth => 4_000_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub name: String,
    pub serial: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    pub android_version: String,
    pub width: u32,
    pub height: u32,
    pub orientation: Orientation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamSettings {
    pub preset: QualityPreset,
    pub max_size: u32,
    pub max_fps: u32,
    pub video_bitrate_bps: u32,
    pub audio_enabled: bool,
    pub clipboard_sync: bool,
    pub physical_screen_on: bool,
}

impl Default for StreamSettings {
    fn default() -> Self {
        let preset = QualityPreset::Balanced;
        Self {
            preset,
            max_size: preset.max_size(),
            max_fps: preset.max_fps(),
            video_bitrate_bps: preset.video_bitrate_bps(),
            audio_enabled: false,
            clipboard_sync: false,
            physical_screen_on: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedDevice {
    pub name: String,
    pub serial_id: String,
    pub last_host: String,
    pub last_port: u16,
    pub mdns_instance_prefix: Option<String>,
    pub android_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusResponse {
    pub state: ConnectionState,
    pub device: Option<DeviceInfo>,
    pub stream: StreamSettings,
    pub paired_device: Option<PairedDevice>,
    #[serde(default)]
    pub paired_devices: Vec<PairedDevice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    Connect,
    Pairing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredService {
    pub kind: ServiceKind,
    pub instance_name: String,
    pub host: String,
    pub port: u16,
    pub device_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdbDeviceEntry {
    pub serial: String,
    pub state: String,
    pub model: Option<String>,
    pub device: Option<String>,
    pub transport_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryResult {
    pub connect_services: Vec<DiscoveredService>,
    pub pairing_services: Vec<DiscoveredService>,
    pub adb_devices: Vec<AdbDeviceEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PairRequest {
    pub host: String,
    pub port: u16,
    pub code: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ConnectRequest {
    pub serial: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UnpairRequest {
    pub serial_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TapRequest {
    pub x: f64,
    pub y: f64,
    #[serde(default = "default_true")]
    pub normalized: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LongPressRequest {
    pub x: f64,
    pub y: f64,
    #[serde(default = "default_long_press_ms")]
    pub duration_ms: u64,
    #[serde(default = "default_true")]
    pub normalized: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SwipeRequest {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    #[serde(default = "default_swipe_ms")]
    pub duration_ms: u64,
    #[serde(default = "default_true")]
    pub normalized: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScrollRequest {
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub dx: f32,
    #[serde(default)]
    pub dy: f32,
    #[serde(default = "default_true")]
    pub normalized: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PinchRequest {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    #[serde(default = "default_pinch_ms")]
    pub duration_ms: u64,
    #[serde(default = "default_true")]
    pub normalized: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TextRequest {
    pub text: String,
    #[serde(default)]
    pub submit: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct KeyRequest {
    pub key: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LaunchAppRequest {
    pub package_name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DisplayPowerRequest {
    pub on: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SettingsUpdateRequest {
    pub preset: Option<QualityPreset>,
    pub audio_enabled: Option<bool>,
    pub clipboard_sync: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub center_x: i32,
    pub center_y: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiNode {
    pub text: String,
    pub content_desc: String,
    pub resource_id: String,
    pub class: String,
    pub package: String,
    pub bounds: UiBounds,
    pub clickable: bool,
    pub scrollable: bool,
    pub focused: bool,
    pub enabled: bool,
    pub checked: bool,
    pub selected: bool,
    pub visible: bool,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub children: Vec<UiNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoMetaPayload {
    pub width: u32,
    pub height: u32,
    pub orientation: Orientation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
}

pub const STREAM_TYPE_VIDEO: u8 = 0x01;
pub const STREAM_TYPE_AUDIO: u8 = 0x02;
pub const STREAM_TYPE_META: u8 = 0x03;

pub const FRAME_FLAG_KEYFRAME: u8 = 0x01;
pub const FRAME_FLAG_CONFIG: u8 = 0x02;

pub const STREAM_FRAME_HEADER_LEN: usize = 13;

/// Writes the 13-byte big-endian binary stream frame header defined in docs/PROTOCOL.md.
pub fn write_stream_frame_header(dst: &mut [u8], stream_type: u8, flags: u8, pts_us: u64) {
    debug_assert!(dst.len() >= STREAM_FRAME_HEADER_LEN);
    dst[0] = stream_type;
    dst[1] = flags;
    dst[2..10].copy_from_slice(&pts_us.to_be_bytes());
    dst[10..13].fill(0);
}

/// Encodes a binary stream frame with the 13-byte big-endian header defined in docs/PROTOCOL.md.
pub fn encode_stream_frame(stream_type: u8, flags: u8, pts_us: u64, payload: &[u8]) -> Bytes {
    let mut buf = BytesMut::with_capacity(STREAM_FRAME_HEADER_LEN + payload.len());
    buf.resize(STREAM_FRAME_HEADER_LEN, 0);
    write_stream_frame_header(
        &mut buf[..STREAM_FRAME_HEADER_LEN],
        stream_type,
        flags,
        pts_us,
    );
    buf.extend_from_slice(payload);
    buf.freeze()
}

fn default_true() -> bool {
    true
}

fn default_long_press_ms() -> u64 {
    600
}

fn default_swipe_ms() -> u64 {
    300
}

fn default_pinch_ms() -> u64 {
    250
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_stream_frame_header_big_endian() {
        let frame = encode_stream_frame(
            STREAM_TYPE_VIDEO,
            FRAME_FLAG_KEYFRAME,
            0x0102_0304_0506_0708,
            &[0xAA, 0xBB],
        );
        assert_eq!(frame.len(), 15);
        assert_eq!(frame[0], 0x01);
        assert_eq!(frame[1], 0x01);
        assert_eq!(
            &frame[2..10],
            &[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]
        );
        assert_eq!(&frame[10..13], &[0x00, 0x00, 0x00]);
        assert_eq!(&frame[13..15], &[0xAA, 0xBB]);
    }

    #[test]
    fn writes_stream_frame_header_into_existing_slice() {
        let mut buf = [0xFFu8; STREAM_FRAME_HEADER_LEN + 2];
        write_stream_frame_header(
            &mut buf[..STREAM_FRAME_HEADER_LEN],
            STREAM_TYPE_AUDIO,
            FRAME_FLAG_CONFIG,
            0x1122_3344_5566_7788,
        );
        assert_eq!(buf[0], STREAM_TYPE_AUDIO);
        assert_eq!(buf[1], FRAME_FLAG_CONFIG);
        assert_eq!(
            &buf[2..10],
            &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]
        );
        assert_eq!(&buf[10..13], &[0x00, 0x00, 0x00]);
        assert_eq!(&buf[13..15], &[0xFF, 0xFF]);
    }

    #[test]
    fn preset_kebab_case_serialization() {
        let json = serde_json::to_string(&QualityPreset::LowBandwidth).unwrap();
        assert_eq!(json, "\"low-bandwidth\"");
        let parsed: QualityPreset = serde_json::from_str("\"sharp\"").unwrap();
        assert_eq!(parsed, QualityPreset::Sharp);
        let native_json = serde_json::to_string(&QualityPreset::Native).unwrap();
        assert_eq!(native_json, "\"native\"");
        let native: QualityPreset = serde_json::from_str("\"native\"").unwrap();
        assert_eq!(native, QualityPreset::Native);
        assert_eq!(native.max_size(), 0);
        assert_eq!(native.video_bitrate_bps(), 24_000_000);
    }
}
