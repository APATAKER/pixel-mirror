use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

mod updater;
mod window_capture;

use pixel_mirror_api::{
    start_rest_server, start_stream_ws_server, ServerHandle, StreamServerHandle, DEFAULT_API_PORT,
};
use pixel_mirror_core::scrcpy::POINTER_ID_GENERIC_FINGER;
use pixel_mirror_core::{
    CoreController, DiscoveryResult, PairRequest, PinchRequest, SettingsUpdateRequest,
    StatusResponse,
};
use serde::Serialize;
use tauri::{Emitter, Manager, RunEvent, WindowEvent};
use tokio::sync::Mutex;
use tracing::{info, warn};

struct AppState {
    controller: Arc<CoreController>,
    stream_ws_url: String,
    rest_server: Arc<Mutex<Option<ServerHandle>>>,
    stream_server: Arc<Mutex<Option<StreamServerHandle>>>,
    shutting_down: Arc<AtomicBool>,
    shutdown_done: Arc<AtomicBool>,
    pending_update: Arc<Mutex<Option<tauri_plugin_updater::Update>>>,
    installing_update: Arc<AtomicBool>,
}

async fn shutdown_services(
    controller: Arc<CoreController>,
    rest_server: Arc<Mutex<Option<ServerHandle>>>,
    stream_server: Arc<Mutex<Option<StreamServerHandle>>>,
    timeout: Duration,
) {
    let _ = tokio::time::timeout(timeout, async {
        controller.shutdown().await;
        if let Some(mut r) = rest_server.lock().await.take() {
            r.shutdown();
        }
        if let Some(mut s) = stream_server.lock().await.take() {
            s.shutdown();
        }
    })
    .await;
}

#[derive(Debug, Clone, Serialize)]
struct StreamInfoResponse {
    ws_url: String,
}

#[tauri::command]
async fn get_status(state: tauri::State<'_, AppState>) -> Result<StatusResponse, String> {
    Ok(state.controller.status().await)
}

#[tauri::command]
async fn get_stream_info(state: tauri::State<'_, AppState>) -> Result<StreamInfoResponse, String> {
    Ok(StreamInfoResponse {
        ws_url: state.stream_ws_url.clone(),
    })
}

#[tauri::command]
async fn discover_devices(
    state: tauri::State<'_, AppState>,
    wait_ms: Option<u64>,
    force_refresh: Option<bool>,
) -> Result<DiscoveryResult, String> {
    Ok(state
        .controller
        .discover_with_refresh(
            wait_ms.unwrap_or(900).min(5000),
            force_refresh.unwrap_or(false),
        )
        .await)
}

#[tauri::command]
async fn pair_device(
    state: tauri::State<'_, AppState>,
    host: String,
    port: u16,
    code: String,
) -> Result<String, String> {
    let ctrl = state.controller.clone();
    ctrl.pair(PairRequest { host, port, code })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn connect_device(
    state: tauri::State<'_, AppState>,
    serial: Option<String>,
) -> Result<StatusResponse, String> {
    let ctrl = state.controller.clone();
    ctrl.connect(serial).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn disconnect_device(state: tauri::State<'_, AppState>) -> Result<StatusResponse, String> {
    let ctrl = state.controller.clone();
    ctrl.disconnect().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn unpair_device(
    state: tauri::State<'_, AppState>,
    serial_id: Option<String>,
) -> Result<StatusResponse, String> {
    let ctrl = state.controller.clone();
    ctrl.unpair(serial_id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn update_settings(
    state: tauri::State<'_, AppState>,
    req: SettingsUpdateRequest,
) -> Result<StatusResponse, String> {
    let ctrl = state.controller.clone();
    ctrl.update_settings(req).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_display_power(
    state: tauri::State<'_, AppState>,
    on: bool,
) -> Result<StatusResponse, String> {
    let ctrl = state.controller.clone();
    ctrl.set_display_power(on).await.map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn send_touch(
    state: tauri::State<'_, AppState>,
    action: u8,
    x: i32,
    y: i32,
    width: u16,
    height: u16,
    pressure: f32,
    action_button: u32,
    buttons: u32,
) -> Result<(), String> {
    let ctrl = state.controller.clone();
    ctrl.send_raw_touch(
        action,
        POINTER_ID_GENERIC_FINGER,
        x,
        y,
        width,
        height,
        pressure,
        action_button,
        buttons,
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn send_scroll(
    state: tauri::State<'_, AppState>,
    x: i32,
    y: i32,
    width: u16,
    height: u16,
    hscroll: f32,
    vscroll: f32,
) -> Result<(), String> {
    let ctrl = state.controller.clone();
    ctrl.send_raw_scroll(x, y, width, height, hscroll, vscroll, 0)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn send_pinch(
    state: tauri::State<'_, AppState>,
    x: f64,
    y: f64,
    scale: f64,
) -> Result<(), String> {
    let ctrl = state.controller.clone();
    ctrl.pinch(PinchRequest {
        x,
        y,
        scale,
        duration_ms: 180,
        normalized: false,
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn send_key(
    state: tauri::State<'_, AppState>,
    action: u8,
    keycode: u32,
    repeat: u32,
    metastate: u32,
) -> Result<(), String> {
    let ctrl = state.controller.clone();
    ctrl.send_raw_key(action, keycode, repeat, metastate)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn send_named_key(state: tauri::State<'_, AppState>, key: String) -> Result<(), String> {
    let ctrl = state.controller.clone();
    if key == "back_or_wake" {
        ctrl.send_back_or_wake().await.map_err(|e| e.to_string())
    } else {
        ctrl.key_event(&key).await.map_err(|e| e.to_string())
    }
}

#[tauri::command]
async fn send_text(
    state: tauri::State<'_, AppState>,
    text: String,
    submit: bool,
) -> Result<(), String> {
    let ctrl = state.controller.clone();
    ctrl.type_text(pixel_mirror_core::TextRequest { text, submit })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_clipboard(
    state: tauri::State<'_, AppState>,
    text: String,
    paste: bool,
) -> Result<(), String> {
    let ctrl = state.controller.clone();
    ctrl.set_clipboard(&text, paste)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
async fn check_for_update(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<Option<updater::UpdateInfo>, String> {
    let updater = updater::build_updater(&app)?;
    let update = updater
        .check()
        .await
        .map_err(|e| format!("Failed to check for updates: {e}"))?;

    match update {
        Some(update) => {
            let info = updater::update_info_from_update(&update);
            *state.pending_update.lock().await = Some(update);
            Ok(Some(info))
        }
        None => {
            *state.pending_update.lock().await = None;
            Ok(None)
        }
    }
}

#[tauri::command]
async fn install_update(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    if state.installing_update.swap(true, Ordering::SeqCst) {
        return Err("An update installation is already in progress.".to_string());
    }

    struct InstallGuard(Arc<AtomicBool>);
    impl Drop for InstallGuard {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let _install_guard = InstallGuard(state.installing_update.clone());

    let update = {
        let cached = state.pending_update.lock().await.clone();
        match cached {
            Some(update) => update,
            None => {
                let updater = updater::build_updater(&app)?;
                let checked = updater
                    .check()
                    .await
                    .map_err(|e| format!("Failed to check for updates: {e}"))?;
                let Some(found) = checked else {
                    return Err("No update available to install.".to_string());
                };
                *state.pending_update.lock().await = Some(found.clone());
                found
            }
        }
    };

    updater::emit_progress(
        &app,
        updater::UpdateProgressEvent {
            stage: "downloading".to_string(),
            downloaded_bytes: 0,
            total_bytes: None,
            percent: None,
            message: None,
        },
    );

    let downloaded_bytes = AtomicU64::new(0);
    let total_bytes = AtomicU64::new(0);
    let has_total_bytes = AtomicBool::new(false);
    let mut last_percent: Option<u8> = None;
    let mut last_emitted_bytes: u64 = 0;
    let mut emitted_chunk = false;

    let download_result = update
        .download(
            |chunk_len, content_length| {
                let downloaded = downloaded_bytes
                    .fetch_add(chunk_len as u64, Ordering::Relaxed)
                    .saturating_add(chunk_len as u64);
                if let Some(len) = content_length {
                    total_bytes.store(len, Ordering::Relaxed);
                    has_total_bytes.store(true, Ordering::Relaxed);
                }
                let total = has_total_bytes
                    .load(Ordering::Relaxed)
                    .then(|| total_bytes.load(Ordering::Relaxed));
                let percent = updater::compute_progress_percent(downloaded, total);
                let should_emit = !emitted_chunk
                    || percent != last_percent
                    || downloaded.saturating_sub(last_emitted_bytes)
                        >= updater::PROGRESS_EMIT_MIN_BYTES;

                if should_emit {
                    emitted_chunk = true;
                    last_percent = percent;
                    last_emitted_bytes = downloaded;
                    updater::emit_progress(
                        &app,
                        updater::UpdateProgressEvent {
                            stage: "downloading".to_string(),
                            downloaded_bytes: downloaded,
                            total_bytes: total,
                            percent,
                            message: None,
                        },
                    );
                }
            },
            || {
                let downloaded = downloaded_bytes.load(Ordering::Relaxed);
                let total = has_total_bytes
                    .load(Ordering::Relaxed)
                    .then(|| total_bytes.load(Ordering::Relaxed));
                let percent = updater::compute_progress_percent(downloaded, total).or(Some(100));
                updater::emit_progress(
                    &app,
                    updater::UpdateProgressEvent {
                        stage: "downloading".to_string(),
                        downloaded_bytes: downloaded,
                        total_bytes: total,
                        percent,
                        message: None,
                    },
                );
            },
        )
        .await;

    let final_downloaded = downloaded_bytes.load(Ordering::Relaxed);
    let final_total = has_total_bytes
        .load(Ordering::Relaxed)
        .then(|| total_bytes.load(Ordering::Relaxed));

    let bytes = match download_result {
        Ok(bytes) => bytes,
        Err(e) => {
            let msg = format!("Failed to download or verify update: {e}");
            updater::emit_progress(
                &app,
                updater::UpdateProgressEvent {
                    stage: "error".to_string(),
                    downloaded_bytes: final_downloaded,
                    total_bytes: final_total,
                    percent: updater::compute_progress_percent(final_downloaded, final_total),
                    message: Some(msg.clone()),
                },
            );
            return Err(msg);
        }
    };

    updater::emit_progress(
        &app,
        updater::UpdateProgressEvent {
            stage: "installing".to_string(),
            downloaded_bytes: final_downloaded,
            total_bytes: final_total,
            percent: Some(100),
            message: None,
        },
    );

    tokio::time::sleep(Duration::from_millis(50)).await;

    if !state.shutting_down.swap(true, Ordering::SeqCst) {
        shutdown_services(
            state.controller.clone(),
            state.rest_server.clone(),
            state.stream_server.clone(),
            Duration::from_secs(3),
        )
        .await;
        state.shutdown_done.store(true, Ordering::SeqCst);
    }

    if let Err(e) = update.install(&bytes) {
        let msg = format!("Failed to launch update installer: {e}");
        updater::emit_progress(
            &app,
            updater::UpdateProgressEvent {
                stage: "error".to_string(),
                downloaded_bytes: final_downloaded,
                total_bytes: final_total,
                percent: Some(100),
                message: Some(msg.clone()),
            },
        );
        return Err(msg);
    }

    #[cfg(not(windows))]
    app.restart();

    #[cfg(windows)]
    Ok(())
}

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let resource_dir = app.path().resource_dir().ok();
            let controller = CoreController::new(resource_dir)?;

            if let Some(main_win) = app.get_webview_window("main") {
                #[cfg(windows)]
                if let Ok(hwnd) = main_win.hwnd() {
                    let hwnd_raw = hwnd.0 as isize;
                    controller.set_app_screenshot_handler(Arc::new(move || {
                        window_capture::capture_window_png(hwnd_raw)
                    }));
                }
            }

            let stream_handle =
                tauri::async_runtime::block_on(start_stream_ws_server(controller.clone()))?;
            let stream_ws_url = stream_handle.ws_url.clone();

            let rest_handle = match tauri::async_runtime::block_on(start_rest_server(
                controller.clone(),
                DEFAULT_API_PORT,
            )) {
                Ok(h) => Some(h),
                Err(e) => {
                    warn!("Could not bind REST API port {DEFAULT_API_PORT}: {e}");
                    None
                }
            };

            let app_handle = app.handle().clone();
            let mut status_rx = controller.subscribe_status();
            tauri::async_runtime::spawn(async move {
                while let Ok(snap) = status_rx.recv().await {
                    let _ = app_handle.emit("pixel-mirror://status", &snap);
                }
            });

            let auto_ctrl = controller.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                if let Err(e) = auto_ctrl.auto_connect_if_paired().await {
                    info!("Auto-connect did not find paired device yet: {e}");
                }
            });

            app.manage(AppState {
                controller,
                stream_ws_url,
                rest_server: Arc::new(Mutex::new(rest_handle)),
                stream_server: Arc::new(Mutex::new(Some(stream_handle))),
                shutting_down: Arc::new(AtomicBool::new(false)),
                shutdown_done: Arc::new(AtomicBool::new(false)),
                pending_update: Arc::new(Mutex::new(None)),
                installing_update: Arc::new(AtomicBool::new(false)),
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            get_stream_info,
            discover_devices,
            pair_device,
            connect_device,
            disconnect_device,
            unpair_device,
            update_settings,
            set_display_power,
            send_touch,
            send_scroll,
            send_pinch,
            send_key,
            send_named_key,
            send_text,
            set_clipboard,
            get_app_version,
            check_for_update,
            install_update,
        ]);

    let app = builder
        .build(tauri::generate_context!())
        .expect("error while building Pixel Mirror application");

    app.run(move |app_handle, event| match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            let state = app_handle.state::<AppState>();
            if state.shutdown_done.load(Ordering::SeqCst) {
                return;
            }
            if !state.shutting_down.swap(true, Ordering::SeqCst) {
                api.prevent_close();
                let ctrl = state.controller.clone();
                let rest = state.rest_server.clone();
                let stream = state.stream_server.clone();
                let handle = app_handle.clone();
                let flag = state.shutdown_done.clone();
                tauri::async_runtime::spawn(async move {
                    shutdown_services(ctrl, rest, stream, Duration::from_secs(3)).await;
                    flag.store(true, Ordering::SeqCst);
                    handle.exit(0);
                });
            }
        }
        RunEvent::Exit => {
            let state = app_handle.state::<AppState>();
            if !state.shutting_down.swap(true, Ordering::SeqCst) {
                let ctrl = state.controller.clone();
                let rest = state.rest_server.clone();
                let stream = state.stream_server.clone();
                tauri::async_runtime::block_on(shutdown_services(
                    ctrl,
                    rest,
                    stream,
                    Duration::from_secs(2),
                ));
                state.shutdown_done.store(true, Ordering::SeqCst);
            }
        }
        _ => {}
    });
}
