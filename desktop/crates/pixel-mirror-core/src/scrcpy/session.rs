use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context};
use bytes::{Bytes, BytesMut};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::process::Child;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tracing::{debug, error, info, warn};

use crate::adb::AdbManager;
use crate::h264;
use crate::scrcpy::control::{
    encode_set_display_power, DEVICE_MSG_TYPE_ACK_CLIPBOARD, DEVICE_MSG_TYPE_CLIPBOARD,
    DEVICE_MSG_TYPE_UHID_OUTPUT,
};
use crate::types::{
    encode_stream_frame, write_stream_frame_header, Orientation, StreamSettings, VideoMetaPayload,
    FRAME_FLAG_CONFIG, FRAME_FLAG_KEYFRAME, STREAM_FRAME_HEADER_LEN, STREAM_TYPE_AUDIO,
    STREAM_TYPE_META, STREAM_TYPE_VIDEO,
};

const PACKET_FLAG_SESSION: u64 = 1u64 << 63;
const PACKET_FLAG_CONFIG: u64 = 1u64 << 62;
const PACKET_FLAG_KEY_FRAME: u64 = 1u64 << 61;
const PACKET_PTS_MASK: u64 = PACKET_FLAG_KEY_FRAME - 1;
const MAX_MEDIA_PACKET_BYTES: usize = 16 * 1024 * 1024;
const MAX_GOP_FRAMES: usize = 90;
const MAX_GOP_BYTES: usize = 6 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
enum MediaHeader {
    Session {
        width: u32,
        height: u32,
    },
    Packet {
        pts_us: u64,
        is_config: bool,
        is_keyframe: bool,
        size: usize,
    },
}

fn decode_media_header(header: [u8; 12]) -> MediaHeader {
    let pts_flags = u64::from_be_bytes(header[0..8].try_into().unwrap());
    if (pts_flags & PACKET_FLAG_SESSION) != 0 {
        let width = u32::from_be_bytes(header[4..8].try_into().unwrap());
        let height = u32::from_be_bytes(header[8..12].try_into().unwrap());
        return MediaHeader::Session { width, height };
    }
    let size = u32::from_be_bytes(header[8..12].try_into().unwrap()) as usize;
    MediaHeader::Packet {
        pts_us: pts_flags & PACKET_PTS_MASK,
        is_config: (pts_flags & PACKET_FLAG_CONFIG) != 0,
        is_keyframe: (pts_flags & PACKET_FLAG_KEY_FRAME) != 0,
        size,
    }
}

#[derive(Debug, Clone)]
pub struct SessionStartConfig {
    pub max_size: u32,
    pub max_fps: u32,
    pub video_bitrate_bps: u32,
    pub audio_enabled: bool,
    pub clipboard_sync: bool,
}

impl From<&StreamSettings> for SessionStartConfig {
    fn from(s: &StreamSettings) -> Self {
        Self {
            max_size: s.max_size,
            max_fps: s.max_fps,
            video_bitrate_bps: s.video_bitrate_bps,
            audio_enabled: s.audio_enabled,
            clipboard_sync: s.clipboard_sync,
        }
    }
}

#[derive(Debug, Clone)]
pub enum StatusEvent {
    VideoDimensionsChanged {
        width: u32,
        height: u32,
        orientation: Orientation,
    },
    Warning {
        message: String,
    },
    SessionEnded {
        reason: Option<String>,
    },
}

pub fn detect_oem_stderr_warning(line: &str) -> Option<&'static str> {
    let lower = line.to_ascii_lowercase();
    if line.contains("INJECT_EVENTS")
        || (line.contains("SecurityException")
            && (lower.contains("inject") || lower.contains("permission")))
    {
        return Some(
            "Touch/keyboard input was blocked by Android security settings. On Xiaomi/HyperOS enable 'USB debugging (Security settings)'; on Oppo/OnePlus/Realme enable 'Disable permission monitoring'; on Samsung check Security → Auto Blocker.",
        );
    }
    None
}

pub type SharedFrame = Bytes;
pub type StreamReplay = (Vec<SharedFrame>, broadcast::Receiver<SharedFrame>);

#[derive(Default)]
struct StreamCache {
    last_meta_frame: Option<SharedFrame>,
    last_config_frame: Option<SharedFrame>,
    current_gop: Vec<SharedFrame>,
    total_gop_bytes: usize,
}

pub struct StreamHub {
    broadcast_tx: broadcast::Sender<SharedFrame>,
    cache: StdMutex<StreamCache>,
}

impl StreamHub {
    pub fn new() -> Self {
        let (broadcast_tx, _) = broadcast::channel(512);
        Self {
            broadcast_tx,
            cache: StdMutex::new(StreamCache::default()),
        }
    }

    pub fn clear_cache(&self) {
        if let Ok(mut guard) = self.cache.lock() {
            *guard = StreamCache::default();
        }
    }

    pub fn publish(&self, frame: impl Into<SharedFrame>) {
        let frame: SharedFrame = frame.into();
        if frame.is_empty() {
            return;
        }
        let stream_type = frame[0];
        let flags = *frame.get(1).unwrap_or(&0);

        if let Ok(mut cache) = self.cache.lock() {
            match stream_type {
                STREAM_TYPE_META => {
                    cache.last_meta_frame = Some(frame.clone());
                }
                STREAM_TYPE_VIDEO => {
                    if (flags & FRAME_FLAG_CONFIG) != 0 {
                        cache.last_config_frame = Some(frame.clone());
                    } else if (flags & FRAME_FLAG_KEYFRAME) != 0 {
                        cache.current_gop.clear();
                        cache.total_gop_bytes = frame.len();
                        cache.current_gop.push(frame.clone());
                    } else if !cache.current_gop.is_empty()
                        && cache.current_gop.len() < MAX_GOP_FRAMES
                        && cache.total_gop_bytes + frame.len() <= MAX_GOP_BYTES
                    {
                        cache.total_gop_bytes += frame.len();
                        cache.current_gop.push(frame.clone());
                    }
                }
                _ => {}
            }
        }

        let _ = self.broadcast_tx.send(frame);
    }

    pub fn subscribe_with_replay(&self) -> StreamReplay {
        let mut replay = Vec::new();
        let rx = self.broadcast_tx.subscribe();
        if let Ok(cache) = self.cache.lock() {
            if let Some(meta) = &cache.last_meta_frame {
                replay.push(meta.clone());
            }
            if let Some(cfg) = &cache.last_config_frame {
                replay.push(cfg.clone());
            }
            replay.extend(cache.current_gop.iter().cloned());
        }
        (replay, rx)
    }
}

impl Default for StreamHub {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ScrcpySession {
    serial: String,
    local_port: u16,
    device_name: String,
    initial_width: u32,
    initial_height: u32,
    control_tx: mpsc::UnboundedSender<Vec<u8>>,
    adb: AdbManager,
    child: Arc<tokio::sync::Mutex<Option<Child>>>,
    tasks: Vec<JoinHandle<()>>,
    stopped: Arc<AtomicBool>,
}

impl ScrcpySession {
    pub async fn start(
        adb: AdbManager,
        serial: String,
        config: SessionStartConfig,
        stream_hub: Arc<StreamHub>,
        clipboard_sync_flag: Arc<AtomicBool>,
        event_tx: mpsc::UnboundedSender<StatusEvent>,
    ) -> anyhow::Result<Self> {
        stream_hub.clear_cache();

        let scid: u32 = rand::random::<u32>() & 0x7FFF_FFFF;
        let scid_hex = format!("{scid:08x}");
        let socket_name = format!("scrcpy_{scid_hex}");

        info!(
            "Pushing scrcpy-server v{} to {} (scid={})",
            adb.scrcpy_version(),
            serial,
            scid_hex
        );
        adb.push(
            &serial,
            adb.scrcpy_server_path(),
            "/data/local/tmp/scrcpy-server.jar",
        )
        .await?;

        let local_port = adb.forward_ephemeral(&serial, &socket_name).await?;

        let mut server_args = vec![
            format!("scid={scid_hex}"),
            "log_level=info".to_string(),
            "video=true".to_string(),
            "video_codec=h264".to_string(),
            format!("max_size={}", config.max_size),
            format!("max_fps={}", config.max_fps),
            format!("video_bit_rate={}", config.video_bitrate_bps),
            format!("audio={}", config.audio_enabled),
        ];
        if config.audio_enabled {
            server_args.push("audio_codec=raw".to_string());
        }
        server_args.extend([
            "control=true".to_string(),
            "tunnel_forward=true".to_string(),
            "send_device_meta=true".to_string(),
            "send_stream_meta=true".to_string(),
            "send_frame_meta=true".to_string(),
            "send_dummy_byte=true".to_string(),
            format!("clipboard_autosync={}", config.clipboard_sync),
            "power_off_on_close=false".to_string(),
            "cleanup=true".to_string(),
            "stay_awake=false".to_string(),
        ]);

        let mut child = match adb.spawn_scrcpy_server(&serial, &server_args) {
            Ok(c) => c,
            Err(e) => {
                let _ = adb.forward_remove(&serial, local_port).await;
                return Err(e);
            }
        };

        let mut tasks = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            tasks.push(tokio::spawn(drain_process_logs(stdout, "scrcpy-stdout")));
        }
        let stderr_lines = Arc::new(StdMutex::new(Vec::<String>::new()));
        if let Some(stderr) = child.stderr.take() {
            tasks.push(tokio::spawn(drain_stderr_logs(
                stderr,
                stderr_lines.clone(),
                event_tx.clone(),
            )));
        }

        let connect_res =
            connect_and_handshake(local_port, config.audio_enabled, &mut child, &stderr_lines)
                .await;

        let (
            mut video_stream,
            audio_stream,
            control_stream,
            device_name,
            initial_width,
            initial_height,
            pending_header,
        ) = match connect_res {
            Ok(v) => v,
            Err(e) => {
                let _ = child.kill().await;
                let _ = adb.forward_remove(&serial, local_port).await;
                for t in tasks {
                    t.abort();
                }
                return Err(e);
            }
        };

        info!(
            "scrcpy connected: device='{}' initial={}x{}",
            device_name, initial_width, initial_height
        );

        let initial_orientation = Orientation::from_dimensions(initial_width, initial_height);
        let init_meta = VideoMetaPayload {
            width: initial_width,
            height: initial_height,
            orientation: initial_orientation,
            codec: None,
        };
        if let Ok(json_bytes) = serde_json::to_vec(&init_meta) {
            stream_hub.publish(encode_stream_frame(STREAM_TYPE_META, 0, 0, &json_bytes));
        }

        let stopped = Arc::new(AtomicBool::new(false));
        let (control_tx, control_rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let (ctrl_read, ctrl_write) = control_stream.into_split();

        tasks.push(tokio::spawn(run_control_writer(ctrl_write, control_rx)));
        tasks.push(tokio::spawn(run_control_reader(
            ctrl_read,
            clipboard_sync_flag,
        )));

        if let Some(audio_sock) = audio_stream {
            tasks.push(tokio::spawn(run_audio_reader(
                audio_sock,
                stream_hub.clone(),
            )));
        }

        let video_stopped = stopped.clone();
        let video_event_tx = event_tx.clone();
        tasks.push(tokio::spawn(async move {
            let reason = run_video_reader(
                &mut video_stream,
                stream_hub,
                initial_width,
                initial_height,
                pending_header,
                video_event_tx.clone(),
            )
            .await;
            if !video_stopped.swap(true, Ordering::SeqCst) {
                let _ = video_event_tx.send(StatusEvent::SessionEnded { reason });
            }
        }));

        Ok(Self {
            serial,
            local_port,
            device_name,
            initial_width,
            initial_height,
            control_tx,
            adb,
            child: Arc::new(tokio::sync::Mutex::new(Some(child))),
            tasks,
            stopped,
        })
    }

    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    pub fn initial_dimensions(&self) -> (u32, u32) {
        (self.initial_width, self.initial_height)
    }

    pub fn send_control(&self, bytes: Vec<u8>) -> anyhow::Result<()> {
        if self.stopped.load(Ordering::Relaxed) {
            bail!("scrcpy session is no longer active");
        }
        self.control_tx
            .send(bytes)
            .map_err(|_| anyhow!("scrcpy control channel closed"))
    }

    pub async fn stop(mut self, restore_display_power: bool) {
        self.stopped.store(true, Ordering::SeqCst);
        if restore_display_power {
            let _ = self.control_tx.send(encode_set_display_power(true));
            tokio::time::sleep(Duration::from_millis(80)).await;
        }

        // Drop tasks and wait briefly for child exit
        for task in self.tasks.drain(..) {
            task.abort();
        }

        if let Some(mut child) = self.child.lock().await.take() {
            let _ = child.kill().await;
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        }

        let _ = self.adb.forward_remove(&self.serial, self.local_port).await;
    }
}

type HandshakeResult = (
    TcpStream,
    Option<TcpStream>,
    TcpStream,
    String,
    u32,
    u32,
    Option<[u8; 12]>,
);

async fn connect_and_handshake(
    local_port: u16,
    audio_enabled: bool,
    child: &mut Child,
    stderr_lines: &Arc<StdMutex<Vec<String>>>,
) -> anyhow::Result<HandshakeResult> {
    let addr = format!("127.0.0.1:{local_port}");
    let mut video_stream = None;
    let mut last_err = String::from("timed out waiting for scrcpy-server socket");

    for _ in 0..80 {
        if let Ok(Some(status)) = child.try_wait() {
            let err_tail = stderr_lines
                .lock()
                .map(|v| v.join(" | "))
                .unwrap_or_default();
            bail!("scrcpy-server exited early ({status}): {err_tail}");
        }

        match tokio::time::timeout(Duration::from_millis(500), TcpStream::connect(&addr)).await {
            Ok(Ok(mut stream)) => {
                let mut dummy = [0u8; 1];
                match tokio::time::timeout(
                    Duration::from_millis(500),
                    stream.read_exact(&mut dummy),
                )
                .await
                {
                    Ok(Ok(_)) => {
                        let _ = stream.set_nodelay(true);
                        video_stream = Some(stream);
                        break;
                    }
                    Ok(Err(e)) => {
                        last_err = format!("waiting for server dummy byte: {e}");
                    }
                    Err(_) => {
                        last_err = "timed out reading dummy byte".to_string();
                    }
                }
            }
            Ok(Err(e)) => {
                last_err = format!("TCP connect failed: {e}");
            }
            Err(_) => {
                last_err = "TCP connect timeout".to_string();
            }
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }

    let mut video_stream = video_stream.ok_or_else(|| anyhow!("{last_err}"))?;

    let audio_stream = if audio_enabled {
        let s = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(&addr))
            .await
            .context("timed out connecting scrcpy audio socket")?
            .context("failed connecting scrcpy audio socket")?;
        let _ = s.set_nodelay(true);
        Some(s)
    } else {
        None
    };

    let control_stream = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(&addr))
        .await
        .context("timed out connecting scrcpy control socket")?
        .context("failed connecting scrcpy control socket")?;
    let _ = control_stream.set_nodelay(true);

    let mut name_buf = [0u8; 64];
    tokio::time::timeout(
        Duration::from_secs(5),
        video_stream.read_exact(&mut name_buf),
    )
    .await
    .context("timed out reading scrcpy device name")?
    .context("failed reading scrcpy device name")?;

    let nul_pos = name_buf
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(name_buf.len());
    let device_name = String::from_utf8_lossy(&name_buf[..nul_pos])
        .trim()
        .to_string();

    let mut codec_hdr = [0u8; 4];
    tokio::time::timeout(
        Duration::from_secs(5),
        video_stream.read_exact(&mut codec_hdr),
    )
    .await
    .context("timed out reading scrcpy video codec header")?
    .context("failed reading scrcpy video codec header")?;

    let codec_id = u32::from_be_bytes(codec_hdr);
    if codec_id == 0 || codec_id == 1 {
        bail!("scrcpy server disabled or failed video stream (codec_id={codec_id})");
    }

    // scrcpy v5.x emits an initial 12-byte PACKET_FLAG_SESSION header with width & height.
    let mut first_hdr = [0u8; 12];
    tokio::time::timeout(
        Duration::from_secs(5),
        video_stream.read_exact(&mut first_hdr),
    )
    .await
    .context("timed out reading scrcpy initial session header")?
    .context("failed reading scrcpy initial session header")?;

    let (width, height, pending_header) = match decode_media_header(first_hdr) {
        MediaHeader::Session { width, height } if width > 0 && height > 0 => (width, height, None),
        _ => (1080, 2424, Some(first_hdr)),
    };

    Ok((
        video_stream,
        audio_stream,
        control_stream,
        device_name,
        width,
        height,
        pending_header,
    ))
}

async fn run_video_reader(
    stream: &mut TcpStream,
    stream_hub: Arc<StreamHub>,
    mut current_width: u32,
    mut current_height: u32,
    mut pending_header: Option<[u8; 12]>,
    event_tx: mpsc::UnboundedSender<StatusEvent>,
) -> Option<String> {
    let mut header = [0u8; 12];
    let mut latest_codec: Option<String> = None;

    loop {
        if let Some(first) = pending_header.take() {
            header = first;
        } else if let Err(e) = stream.read_exact(&mut header).await {
            debug!("scrcpy video stream closed: {e}");
            return Some(format!("video stream ended: {e}"));
        }

        let (pts_us, is_config, is_keyframe, size) = match decode_media_header(header) {
            MediaHeader::Session { width, height } => {
                if width > 0 && height > 0 && (width != current_width || height != current_height) {
                    current_width = width;
                    current_height = height;
                    let orientation = Orientation::from_dimensions(current_width, current_height);
                    let meta = VideoMetaPayload {
                        width: current_width,
                        height: current_height,
                        orientation,
                        codec: latest_codec.clone(),
                    };
                    if let Ok(json_bytes) = serde_json::to_vec(&meta) {
                        stream_hub.publish(encode_stream_frame(
                            STREAM_TYPE_META,
                            0,
                            0,
                            &json_bytes,
                        ));
                    }
                    let _ = event_tx.send(StatusEvent::VideoDimensionsChanged {
                        width: current_width,
                        height: current_height,
                        orientation,
                    });
                }
                continue;
            }
            MediaHeader::Packet {
                pts_us,
                is_config,
                is_keyframe,
                size,
            } => (pts_us, is_config, is_keyframe, size),
        };

        if size == 0 || size > MAX_MEDIA_PACKET_BYTES {
            error!("invalid scrcpy video packet size: {size}");
            return Some(format!("invalid video packet size: {size}"));
        }

        let mut frame_buf = BytesMut::zeroed(STREAM_FRAME_HEADER_LEN + size);
        if let Err(e) = stream
            .read_exact(&mut frame_buf[STREAM_FRAME_HEADER_LEN..])
            .await
        {
            debug!("scrcpy video payload read failed: {e}");
            return Some(format!("video stream closed: {e}"));
        }

        if is_config {
            if let Some(sps) = h264::parse_sps_from_annex_b(&frame_buf[STREAM_FRAME_HEADER_LEN..]) {
                let codec = sps.codec_string();
                let dims_changed = sps.width != current_width || sps.height != current_height;
                let codec_changed = latest_codec.as_deref() != Some(&codec);
                if dims_changed || codec_changed {
                    current_width = sps.width;
                    current_height = sps.height;
                    latest_codec = Some(codec.clone());
                    let orientation = Orientation::from_dimensions(current_width, current_height);
                    let meta = VideoMetaPayload {
                        width: current_width,
                        height: current_height,
                        orientation,
                        codec: Some(codec),
                    };
                    if let Ok(json_bytes) = serde_json::to_vec(&meta) {
                        stream_hub.publish(encode_stream_frame(
                            STREAM_TYPE_META,
                            0,
                            0,
                            &json_bytes,
                        ));
                    }
                    if dims_changed {
                        let _ = event_tx.send(StatusEvent::VideoDimensionsChanged {
                            width: current_width,
                            height: current_height,
                            orientation,
                        });
                    }
                }
            }

            write_stream_frame_header(
                &mut frame_buf[..STREAM_FRAME_HEADER_LEN],
                STREAM_TYPE_VIDEO,
                FRAME_FLAG_CONFIG,
                0,
            );
            stream_hub.publish(frame_buf.freeze());
        } else {
            let flags = if is_keyframe { FRAME_FLAG_KEYFRAME } else { 0 };
            write_stream_frame_header(
                &mut frame_buf[..STREAM_FRAME_HEADER_LEN],
                STREAM_TYPE_VIDEO,
                flags,
                pts_us,
            );
            stream_hub.publish(frame_buf.freeze());
        }
    }
}

async fn run_audio_reader(mut stream: TcpStream, stream_hub: Arc<StreamHub>) {
    let mut codec_hdr = [0u8; 4];
    if let Err(e) = stream.read_exact(&mut codec_hdr).await {
        debug!("scrcpy audio header read ended: {e}");
        return;
    }
    let codec_id = u32::from_be_bytes(codec_hdr);
    if codec_id == 0 || codec_id == 1 {
        warn!("scrcpy audio stream disabled by device (code={codec_id})");
        return;
    }

    let mut header = [0u8; 12];
    loop {
        if stream.read_exact(&mut header).await.is_err() {
            break;
        }
        let (pts_us, is_config, size) = match decode_media_header(header) {
            MediaHeader::Session { .. } => continue,
            MediaHeader::Packet {
                pts_us,
                is_config,
                size,
                ..
            } => (pts_us, is_config, size),
        };
        if size == 0 || size > MAX_MEDIA_PACKET_BYTES {
            break;
        }
        let mut frame_buf = BytesMut::zeroed(STREAM_FRAME_HEADER_LEN + size);
        if stream
            .read_exact(&mut frame_buf[STREAM_FRAME_HEADER_LEN..])
            .await
            .is_err()
        {
            break;
        }
        if is_config {
            continue;
        }
        write_stream_frame_header(
            &mut frame_buf[..STREAM_FRAME_HEADER_LEN],
            STREAM_TYPE_AUDIO,
            0,
            pts_us,
        );
        stream_hub.publish(frame_buf.freeze());
    }
}

async fn run_control_writer(mut writer: OwnedWriteHalf, mut rx: mpsc::UnboundedReceiver<Vec<u8>>) {
    while let Some(msg) = rx.recv().await {
        if let Err(e) = writer.write_all(&msg).await {
            debug!("scrcpy control write ended: {e}");
            break;
        }
    }
}

async fn run_control_reader(mut reader: OwnedReadHalf, clipboard_sync_flag: Arc<AtomicBool>) {
    let mut msg_type = [0u8; 1];
    while reader.read_exact(&mut msg_type).await.is_ok() {
        match msg_type[0] {
            DEVICE_MSG_TYPE_CLIPBOARD => {
                let mut len_buf = [0u8; 4];
                if reader.read_exact(&mut len_buf).await.is_err() {
                    break;
                }
                let len = u32::from_be_bytes(len_buf) as usize;
                if len > MAX_MEDIA_PACKET_BYTES {
                    break;
                }
                let mut text_buf = vec![0u8; len];
                if reader.read_exact(&mut text_buf).await.is_err() {
                    break;
                }
                if clipboard_sync_flag.load(Ordering::Relaxed) {
                    let text = String::from_utf8_lossy(&text_buf).to_string();
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            let _ = cb.set_text(text);
                        }
                    })
                    .await;
                }
            }
            DEVICE_MSG_TYPE_ACK_CLIPBOARD => {
                let mut seq_buf = [0u8; 8];
                if reader.read_exact(&mut seq_buf).await.is_err() {
                    break;
                }
            }
            DEVICE_MSG_TYPE_UHID_OUTPUT => {
                let mut hdr = [0u8; 4];
                if reader.read_exact(&mut hdr).await.is_err() {
                    break;
                }
                let size = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                let mut data = vec![0u8; size];
                if reader.read_exact(&mut data).await.is_err() {
                    break;
                }
            }
            other => {
                debug!("unknown scrcpy device message type: {other}");
                break;
            }
        }
    }
}

async fn drain_process_logs<R: tokio::io::AsyncRead + Unpin>(reader: R, label: &'static str) {
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        debug!("[{label}] {line}");
    }
}

async fn drain_stderr_logs<R: tokio::io::AsyncRead + Unpin>(
    reader: R,
    captured: Arc<StdMutex<Vec<String>>>,
    event_tx: mpsc::UnboundedSender<StatusEvent>,
) {
    let mut lines = BufReader::new(reader).lines();
    let mut warned = false;
    while let Ok(Some(line)) = lines.next_line().await {
        warn!("[scrcpy-stderr] {line}");
        if !warned {
            if let Some(msg) = detect_oem_stderr_warning(&line) {
                warned = true;
                let _ = event_tx.send(StatusEvent::Warning {
                    message: msg.to_string(),
                });
            }
        }
        if let Ok(mut guard) = captured.lock() {
            guard.push(line);
            if guard.len() > 20 {
                guard.remove(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_scrcpy_v5_session_config_and_keyframe_headers() {
        let mut session = [0u8; 12];
        session[0..4].copy_from_slice(&0x8000_0000u32.to_be_bytes());
        session[4..8].copy_from_slice(&1080u32.to_be_bytes());
        session[8..12].copy_from_slice(&2424u32.to_be_bytes());
        assert_eq!(
            decode_media_header(session),
            MediaHeader::Session {
                width: 1080,
                height: 2424
            }
        );

        let mut cfg = [0u8; 12];
        cfg[0..8].copy_from_slice(&PACKET_FLAG_CONFIG.to_be_bytes());
        cfg[8..12].copy_from_slice(&42u32.to_be_bytes());
        assert_eq!(
            decode_media_header(cfg),
            MediaHeader::Packet {
                pts_us: 0,
                is_config: true,
                is_keyframe: false,
                size: 42
            }
        );

        let mut kf = [0u8; 12];
        let pts_and_flag = PACKET_FLAG_KEY_FRAME | 123_456u64;
        kf[0..8].copy_from_slice(&pts_and_flag.to_be_bytes());
        kf[8..12].copy_from_slice(&9001u32.to_be_bytes());
        assert_eq!(
            decode_media_header(kf),
            MediaHeader::Packet {
                pts_us: 123_456,
                is_config: false,
                is_keyframe: true,
                size: 9001
            }
        );
    }

    #[test]
    fn detects_oem_inject_events_security_exception() {
        let msg = detect_oem_stderr_warning(
            "java.lang.SecurityException: Injecting to another application requires INJECT_EVENTS permission",
        );
        assert!(msg.is_some());
        assert!(msg.unwrap().contains("Auto Blocker"));
        assert!(msg.unwrap().contains("USB debugging (Security settings)"));
        assert!(detect_oem_stderr_warning("INFO: Device: [samsung] samsung SM-S938B").is_none());
    }

    #[test]
    fn stream_hub_replays_meta_config_and_gop_zero_copy() {
        let hub = StreamHub::new();
        let meta = encode_stream_frame(STREAM_TYPE_META, 0, 0, br#"{"width":1080}"#);
        let config =
            encode_stream_frame(STREAM_TYPE_VIDEO, FRAME_FLAG_CONFIG, 0, &[0x00, 0x01, 0x67]);
        let keyframe1 =
            encode_stream_frame(STREAM_TYPE_VIDEO, FRAME_FLAG_KEYFRAME, 100, &[0x65, 0x01]);
        let delta1 = encode_stream_frame(STREAM_TYPE_VIDEO, 0, 200, &[0x41, 0x02]);

        hub.publish(meta.clone());
        hub.publish(config.clone());
        hub.publish(keyframe1.clone());
        hub.publish(delta1.clone());

        let (replay, _rx) = hub.subscribe_with_replay();
        assert_eq!(replay.len(), 4);
        assert_eq!(replay[0].as_ptr(), meta.as_ptr());
        assert_eq!(replay[1].as_ptr(), config.as_ptr());
        assert_eq!(replay[2].as_ptr(), keyframe1.as_ptr());
        assert_eq!(replay[3].as_ptr(), delta1.as_ptr());
        assert_eq!(replay[0], meta);
        assert_eq!(replay[1], config);
        assert_eq!(replay[2], keyframe1);
        assert_eq!(replay[3], delta1);

        let keyframe2 =
            encode_stream_frame(STREAM_TYPE_VIDEO, FRAME_FLAG_KEYFRAME, 300, &[0x65, 0x02]);
        hub.publish(keyframe2.clone());

        let (replay2, _rx2) = hub.subscribe_with_replay();
        assert_eq!(replay2.len(), 3);
        assert_eq!(replay2[0].as_ptr(), meta.as_ptr());
        assert_eq!(replay2[1].as_ptr(), config.as_ptr());
        assert_eq!(replay2[2].as_ptr(), keyframe2.as_ptr());

        hub.clear_cache();
        let (replay3, _rx3) = hub.subscribe_with_replay();
        assert!(replay3.is_empty());
    }
}
