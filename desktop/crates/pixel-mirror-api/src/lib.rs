use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::oneshot;
use tower_http::cors::CorsLayer;
use tracing::{info, warn};

use pixel_mirror_core::{
    ConnectRequest, CoreController, DisplayPowerRequest, KeyRequest, LaunchAppRequest,
    LongPressRequest, PairRequest, PinchRequest, ScrollRequest, SettingsUpdateRequest,
    SwipeRequest, TapRequest, TextRequest, UnpairRequest,
};

pub const DEFAULT_API_PORT: u16 = 47821;

#[derive(Clone)]
struct ApiState {
    controller: Arc<CoreController>,
}

#[derive(Clone)]
struct WsState {
    controller: Arc<CoreController>,
    token: String,
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    ok: bool,
    version: &'static str,
}

#[derive(Debug, Serialize)]
struct OkResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: String,
}

#[derive(Debug, Deserialize, Default)]
struct DiscoverBody {
    wait_ms: Option<u64>,
}

#[derive(Debug, Deserialize, Default)]
struct UiTreeQuery {
    #[serde(default)]
    include_invisible: bool,
}

#[derive(Debug, Deserialize)]
struct StreamQuery {
    token: String,
}

pub struct ServerHandle {
    pub addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl ServerHandle {
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

pub struct StreamServerHandle {
    pub ws_url: String,
    pub port: u16,
    pub token: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl StreamServerHandle {
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

pub fn build_rest_router(controller: Arc<CoreController>) -> Router {
    let state = ApiState { controller };
    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/status", get(status))
        .route("/v1/devices/discover", post(discover_devices))
        .route("/v1/devices/pair", post(pair_device))
        .route("/v1/devices/connect", post(connect_device))
        .route("/v1/devices/disconnect", post(disconnect_device))
        .route("/v1/devices/unpair", post(unpair_device))
        .route("/v1/screenshot", get(screenshot))
        .route("/v1/app/screenshot", get(app_screenshot))
        .route("/v1/ui-tree", get(ui_tree))
        .route("/v1/input/tap", post(input_tap))
        .route("/v1/input/long-press", post(input_long_press))
        .route("/v1/input/swipe", post(input_swipe))
        .route("/v1/input/scroll", post(input_scroll))
        .route("/v1/input/pinch", post(input_pinch))
        .route("/v1/input/text", post(input_text))
        .route("/v1/input/key", post(input_key))
        .route("/v1/app/launch", post(launch_app))
        .route("/v1/display/power", post(display_power))
        .route("/v1/settings", post(update_settings))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

pub async fn start_rest_server(
    controller: Arc<CoreController>,
    port: u16,
) -> anyhow::Result<ServerHandle> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(addr).await?;
    let bound_addr = listener.local_addr()?;
    let router = build_rest_router(controller);
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    info!("Pixel Mirror REST API listening on http://{}", bound_addr);
    tokio::spawn(async move {
        let server = axum::serve(listener, router).with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });
        if let Err(e) = server.await {
            warn!("REST API server stopped with error: {e}");
        }
    });

    Ok(ServerHandle {
        addr: bound_addr,
        shutdown_tx: Some(shutdown_tx),
    })
}

pub async fn start_stream_ws_server(
    controller: Arc<CoreController>,
) -> anyhow::Result<StreamServerHandle> {
    let raw_token: [u8; 16] = rand::random();
    let token: String = raw_token.iter().map(|b| format!("{b:02x}")).collect();

    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await?;
    let addr = listener.local_addr()?;
    let ws_url = format!("ws://127.0.0.1:{}/stream?token={}", addr.port(), token);

    let ws_state = WsState {
        controller,
        token: token.clone(),
    };
    let app = Router::new()
        .route("/stream", get(ws_stream_handler))
        .with_state(ws_state);

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    info!("WebSocket stream server ready on {}", ws_url);

    tokio::spawn(async move {
        let server = axum::serve(listener, app).with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });
        if let Err(e) = server.await {
            warn!("WebSocket stream server stopped: {e}");
        }
    });

    Ok(StreamServerHandle {
        ws_url,
        port: addr.port(),
        token,
        shutdown_tx: Some(shutdown_tx),
    })
}

async fn ws_stream_handler(
    State(state): State<WsState>,
    Query(query): Query<StreamQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    if query.token != state.token {
        return (StatusCode::UNAUTHORIZED, "Invalid stream token").into_response();
    }
    ws.on_upgrade(move |socket| handle_ws_client(socket, state.controller))
}

async fn handle_ws_client(socket: WebSocket, controller: Arc<CoreController>) {
    let (mut sender, mut receiver) = socket.split();
    let (replay, mut rx) = controller.stream_hub().subscribe_with_replay();

    for frame in replay {
        let bytes = bytes::Bytes::copy_from_slice(&frame);
        if sender.send(Message::Binary(bytes)).await.is_err() {
            return;
        }
    }

    loop {
        tokio::select! {
            recv_res = rx.recv() => {
                match recv_res {
                    Ok(frame) => {
                        let bytes = bytes::Bytes::copy_from_slice(&frame);
                        if sender.send(Message::Binary(bytes)).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                }
            }
            ws_msg = receiver.next() => {
                match ws_msg {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        ok: true,
        version: env!("CARGO_PKG_VERSION"),
    })
}

async fn status(State(state): State<ApiState>) -> Response {
    Json(state.controller.status().await).into_response()
}

async fn discover_devices(State(state): State<ApiState>, body: Bytes) -> Response {
    let req: DiscoverBody = parse_optional_json(&body).unwrap_or_default();
    let wait_ms = req.wait_ms.unwrap_or(1000).min(5000);
    Json(state.controller.discover(wait_ms).await).into_response()
}

async fn pair_device(State(state): State<ApiState>, Json(req): Json<PairRequest>) -> Response {
    match state.controller.pair(req).await {
        Ok(msg) => Json(OkResponse {
            ok: true,
            message: Some(msg),
        })
        .into_response(),
        Err(e) => err_response(StatusCode::BAD_REQUEST, e),
    }
}

async fn connect_device(State(state): State<ApiState>, body: Bytes) -> Response {
    let req: ConnectRequest = match parse_optional_json(&body) {
        Ok(r) => r,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };
    match state.controller.connect(req.serial).await {
        Ok(st) => Json(st).into_response(),
        Err(e) => err_response(StatusCode::SERVICE_UNAVAILABLE, e),
    }
}

async fn disconnect_device(State(state): State<ApiState>) -> Response {
    match state.controller.disconnect().await {
        Ok(st) => Json(st).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn unpair_device(State(state): State<ApiState>, body: Bytes) -> Response {
    let req: UnpairRequest = match parse_optional_json(&body) {
        Ok(r) => r,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };
    match state.controller.unpair(req.serial_id).await {
        Ok(st) => Json(st).into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn screenshot(State(state): State<ApiState>) -> Response {
    match state.controller.screenshot_png().await {
        Ok(png) => (StatusCode::OK, [(header::CONTENT_TYPE, "image/png")], png).into_response(),
        Err(e) => err_response(StatusCode::SERVICE_UNAVAILABLE, e),
    }
}

async fn app_screenshot(State(state): State<ApiState>) -> Response {
    match state.controller.app_screenshot_png().await {
        Ok(png) => (StatusCode::OK, [(header::CONTENT_TYPE, "image/png")], png).into_response(),
        Err(e) => err_response(StatusCode::SERVICE_UNAVAILABLE, e),
    }
}

async fn ui_tree(State(state): State<ApiState>, Query(q): Query<UiTreeQuery>) -> Response {
    match state.controller.ui_tree(q.include_invisible).await {
        Ok(nodes) => Json(serde_json::json!({ "nodes": nodes })).into_response(),
        Err(e) => err_response(StatusCode::SERVICE_UNAVAILABLE, e),
    }
}

async fn input_tap(State(state): State<ApiState>, Json(req): Json<TapRequest>) -> Response {
    ok_or_err(state.controller.tap(req).await)
}

async fn input_long_press(
    State(state): State<ApiState>,
    Json(req): Json<LongPressRequest>,
) -> Response {
    ok_or_err(state.controller.long_press(req).await)
}

async fn input_swipe(State(state): State<ApiState>, Json(req): Json<SwipeRequest>) -> Response {
    ok_or_err(state.controller.swipe(req).await)
}

async fn input_scroll(State(state): State<ApiState>, Json(req): Json<ScrollRequest>) -> Response {
    ok_or_err(state.controller.scroll(req).await)
}

async fn input_pinch(State(state): State<ApiState>, Json(req): Json<PinchRequest>) -> Response {
    ok_or_err(state.controller.pinch(req).await)
}

async fn input_text(State(state): State<ApiState>, Json(req): Json<TextRequest>) -> Response {
    ok_or_err(state.controller.type_text(req).await)
}

async fn input_key(State(state): State<ApiState>, Json(req): Json<KeyRequest>) -> Response {
    ok_or_err(state.controller.key_event(&req.key).await)
}

async fn launch_app(State(state): State<ApiState>, Json(req): Json<LaunchAppRequest>) -> Response {
    ok_or_err(state.controller.launch_app(&req.package_name).await)
}

async fn display_power(
    State(state): State<ApiState>,
    Json(req): Json<DisplayPowerRequest>,
) -> Response {
    match state.controller.set_display_power(req.on).await {
        Ok(st) => Json(st).into_response(),
        Err(e) => err_response(StatusCode::SERVICE_UNAVAILABLE, e),
    }
}

async fn update_settings(
    State(state): State<ApiState>,
    Json(req): Json<SettingsUpdateRequest>,
) -> Response {
    match state.controller.update_settings(req).await {
        Ok(st) => Json(st).into_response(),
        Err(e) => err_response(StatusCode::BAD_REQUEST, e),
    }
}

fn parse_optional_json<T: serde::de::DeserializeOwned + Default>(
    body: &Bytes,
) -> anyhow::Result<T> {
    if body.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(T::default());
    }
    Ok(serde_json::from_slice(body)?)
}

fn ok_or_err(res: anyhow::Result<()>) -> Response {
    match res {
        Ok(()) => Json(OkResponse {
            ok: true,
            message: None,
        })
        .into_response(),
        Err(e) => err_response(StatusCode::BAD_REQUEST, e),
    }
}

fn err_response(code: StatusCode, err: anyhow::Error) -> Response {
    (
        code,
        Json(ErrorBody {
            error: err.to_string(),
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    #[tokio::test]
    async fn health_and_status_endpoints_respond() {
        let dir = std::env::temp_dir().join(format!("pm_api_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("PIXEL_MIRROR_CONFIG_PATH", dir.join("config.json"));

        let controller = CoreController::new(None).unwrap();
        let app = build_rest_router(controller);

        let health_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(health_res.status(), StatusCode::OK);

        let status_res = app
            .oneshot(
                Request::builder()
                    .uri("/v1/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(status_res.status(), StatusCode::OK);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
