use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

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

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let builder = tauri::Builder::default()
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
        ]);

    let app = builder
        .build(tauri::generate_context!())
        .expect("error while building Pixel Mirror application");

    let shutdown_done = Arc::new(AtomicBool::new(false));
    app.run(move |app_handle, event| match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            if shutdown_done.load(Ordering::SeqCst) {
                return;
            }
            let state = app_handle.state::<AppState>();
            if !state.shutting_down.swap(true, Ordering::SeqCst) {
                api.prevent_close();
                let ctrl = state.controller.clone();
                let rest = state.rest_server.clone();
                let stream = state.stream_server.clone();
                let handle = app_handle.clone();
                let flag = shutdown_done.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = tokio::time::timeout(Duration::from_secs(3), async {
                        ctrl.shutdown().await;
                        if let Some(mut r) = rest.lock().await.take() {
                            r.shutdown();
                        }
                        if let Some(mut s) = stream.lock().await.take() {
                            s.shutdown();
                        }
                    })
                    .await;
                    flag.store(true, Ordering::SeqCst);
                    handle.exit(0);
                });
            }
        }
        RunEvent::Exit if !shutdown_done.swap(true, Ordering::SeqCst) => {
            let state = app_handle.state::<AppState>();
            let ctrl = state.controller.clone();
            let rest = state.rest_server.clone();
            let stream = state.stream_server.clone();
            let _ = tauri::async_runtime::block_on(tokio::time::timeout(
                Duration::from_secs(2),
                async {
                    ctrl.shutdown().await;
                    if let Some(mut r) = rest.lock().await.take() {
                        r.shutdown();
                    }
                    if let Some(mut s) = stream.lock().await.take() {
                        s.shutdown();
                    }
                },
            ));
        }
        _ => {}
    });
}
