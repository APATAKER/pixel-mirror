use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail};
use base64::Engine;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};
use tracing::{debug, error};

const PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Deserialize)]
struct RpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct RpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RpcError>,
}

#[derive(Debug, Serialize)]
struct RpcError {
    code: i64,
    message: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let base_url = std::env::var("PIXEL_MIRROR_API_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:47821".to_string());
    let client = Client::builder().timeout(Duration::from_secs(20)).build()?;

    let stdin = tokio::io::stdin();
    let mut lines = BufReader::new(stdin).lines();
    let stdout = std::io::stdout();

    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        debug!("MCP recv: {trimmed}");

        let req: RpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let err_resp = RpcResponse {
                    jsonrpc: "2.0",
                    id: Value::Null,
                    result: None,
                    error: Some(RpcError {
                        code: -32700,
                        message: format!("Parse error: {e}"),
                    }),
                };
                write_response(&stdout, &err_resp)?;
                continue;
            }
        };

        let Some(id) = req.id.clone() else {
            // JSON-RPC notification (e.g. notifications/initialized) expects no reply.
            continue;
        };

        let resp = match handle_request(&client, &base_url, req).await {
            Ok(result) => RpcResponse {
                jsonrpc: "2.0",
                id,
                result: Some(result),
                error: None,
            },
            Err((code, msg)) => RpcResponse {
                jsonrpc: "2.0",
                id,
                result: None,
                error: Some(RpcError { code, message: msg }),
            },
        };

        if let Err(e) = write_response(&stdout, &resp) {
            error!("Failed writing MCP response: {e}");
            break;
        }
    }

    Ok(())
}

fn write_response(stdout: &std::io::Stdout, resp: &RpcResponse) -> anyhow::Result<()> {
    let mut lock = stdout.lock();
    serde_json::to_writer(&mut lock, resp)?;
    lock.write_all(b"\n")?;
    lock.flush()?;
    Ok(())
}

async fn handle_request(
    client: &Client,
    base_url: &str,
    req: RpcRequest,
) -> Result<Value, (i64, String)> {
    match req.method.as_str() {
        "initialize" => {
            let client_ver = req
                .params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or(PROTOCOL_VERSION);
            Ok(json!({
                "protocolVersion": client_ver,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "pixel-mirror-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let name = req
                .params
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or((-32602, "Missing tool name".to_string()))?;
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            match call_tool(client, base_url, name, args).await {
                Ok(val) => Ok(val),
                Err(e) => Ok(json!({
                    "content": [{ "type": "text", "text": format!("Error: {e}") }],
                    "isError": true
                })),
            }
        }
        other => Err((-32601, format!("Method not found: {other}"))),
    }
}

async fn call_tool(
    client: &Client,
    base_url: &str,
    name: &str,
    args: Value,
) -> anyhow::Result<Value> {
    match name {
        "pixel_status" => {
            let val = get_json(client, &format!("{base_url}/v1/status")).await?;
            Ok(text_result(serde_json::to_string_pretty(&val)?))
        }
        "pixel_connect" => {
            ensure_desktop_running(client, base_url).await?;
            let body = if let Some(serial) = args.get("serial").and_then(|v| v.as_str()) {
                json!({ "serial": serial })
            } else {
                json!({})
            };
            let val = post_json(client, &format!("{base_url}/v1/devices/connect"), body).await?;
            Ok(text_result(serde_json::to_string_pretty(&val)?))
        }
        "pixel_screenshot" => {
            let bytes = get_bytes(client, &format!("{base_url}/v1/screenshot")).await?;
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            Ok(json!({
                "content": [{
                    "type": "image",
                    "data": b64,
                    "mimeType": "image/png"
                }],
                "isError": false
            }))
        }
        "pixel_app_screenshot" => {
            let bytes = get_bytes(client, &format!("{base_url}/v1/app/screenshot")).await?;
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            Ok(json!({
                "content": [{
                    "type": "image",
                    "data": b64,
                    "mimeType": "image/png"
                }],
                "isError": false
            }))
        }
        "pixel_ui_tree" => {
            let include_invisible = args
                .get("include_invisible")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let url = format!("{base_url}/v1/ui-tree?include_invisible={include_invisible}");
            let val = get_json(client, &url).await?;
            Ok(text_result(serde_json::to_string_pretty(&val)?))
        }
        "pixel_tap" => {
            let val = post_json(client, &format!("{base_url}/v1/input/tap"), args).await?;
            Ok(text_result(serde_json::to_string(&val)?))
        }
        "pixel_long_press" => {
            let val = post_json(client, &format!("{base_url}/v1/input/long-press"), args).await?;
            Ok(text_result(serde_json::to_string(&val)?))
        }
        "pixel_swipe" => {
            let val = post_json(client, &format!("{base_url}/v1/input/swipe"), args).await?;
            Ok(text_result(serde_json::to_string(&val)?))
        }
        "pixel_scroll" => {
            let val = post_json(client, &format!("{base_url}/v1/input/scroll"), args).await?;
            Ok(text_result(serde_json::to_string(&val)?))
        }
        "pixel_type_text" => {
            let val = post_json(client, &format!("{base_url}/v1/input/text"), args).await?;
            Ok(text_result(serde_json::to_string(&val)?))
        }
        "pixel_key_event" => {
            let val = post_json(client, &format!("{base_url}/v1/input/key"), args).await?;
            Ok(text_result(serde_json::to_string(&val)?))
        }
        "pixel_launch_app" => {
            let val = post_json(client, &format!("{base_url}/v1/app/launch"), args).await?;
            Ok(text_result(serde_json::to_string(&val)?))
        }
        "pixel_set_screen_power" => {
            let val = post_json(client, &format!("{base_url}/v1/display/power"), args).await?;
            Ok(text_result(serde_json::to_string_pretty(&val)?))
        }
        _ => bail!("Unknown tool: {name}"),
    }
}

fn text_result(text: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

async fn get_json(client: &Client, url: &str) -> anyhow::Result<Value> {
    let resp = client.get(url).send().await?;
    parse_response_json(resp).await
}

async fn post_json(client: &Client, url: &str, body: Value) -> anyhow::Result<Value> {
    let resp = client.post(url).json(&body).send().await?;
    parse_response_json(resp).await
}

async fn get_bytes(client: &Client, url: &str) -> anyhow::Result<Vec<u8>> {
    let resp = client.get(url).send().await?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        bail!("API error ({status}): {text}");
    }
    Ok(resp.bytes().await?.to_vec())
}

async fn parse_response_json(resp: reqwest::Response) -> anyhow::Result<Value> {
    let status = resp.status();
    let text = resp.text().await?;
    let val: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }));
    if !status.is_success() {
        let err_msg = val
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or(&text)
            .to_string();
        bail!("API error ({status}): {err_msg}");
    }
    Ok(val)
}

async fn ensure_desktop_running(client: &Client, base_url: &str) -> anyhow::Result<()> {
    let health_url = format!("{base_url}/v1/health");
    if client
        .get(&health_url)
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
    {
        return Ok(());
    }

    let app_path = find_desktop_app().ok_or_else(|| {
        anyhow!("Pixel Mirror desktop app is not running and pixel-mirror.exe could not be found")
    })?;

    std::process::Command::new(&app_path).spawn()?;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if client
            .get(&health_url)
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            return Ok(());
        }
    }
    bail!("Timed out waiting for Pixel Mirror desktop app at {base_url}");
}

fn find_desktop_app() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("PIXEL_MIRROR_APP_PATH") {
        let path = PathBuf::from(p);
        if path.exists() {
            return Some(path);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("pixel-mirror.exe");
            if sibling.exists() {
                return Some(sibling);
            }
        }
    }
    None
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "pixel_status",
            "description": "Get current Pixel Mirror connection status, resolution, orientation, and stream settings.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_connect",
            "description": "Auto-discover and connect to a paired Android device (launches Pixel Mirror desktop app if configured/present).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "serial": { "type": "string", "description": "Optional ADB serial or host:port override." }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_screenshot",
            "description": "Capture and return the current Android device screen as base64 PNG image content.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_app_screenshot",
            "description": "Capture and return a PNG screenshot of the Pixel Mirror Windows desktop application window itself for debugging.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_ui_tree",
            "description": "Return structured Android accessibility UI element hierarchy with clickable bounds and labels.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "include_invisible": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_tap",
            "description": "Tap a coordinate on the device screen (normalized 0.0-1.0 by default, or pixel coordinates if normalized=false).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "normalized": { "type": "boolean", "default": true }
                },
                "required": ["x", "y"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_long_press",
            "description": "Long-press at a coordinate on the device screen.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "duration_ms": { "type": "integer", "default": 600 },
                    "normalized": { "type": "boolean", "default": true }
                },
                "required": ["x", "y"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_swipe",
            "description": "Swipe between two points on the device screen.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "x1": { "type": "number" },
                    "y1": { "type": "number" },
                    "x2": { "type": "number" },
                    "y2": { "type": "number" },
                    "duration_ms": { "type": "integer", "default": 300 },
                    "normalized": { "type": "boolean", "default": true }
                },
                "required": ["x1", "y1", "x2", "y2"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_scroll",
            "description": "Scroll vertically or horizontally at a screen coordinate.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "dx": { "type": "number", "default": 0.0 },
                    "dy": { "type": "number", "default": -3.0 },
                    "normalized": { "type": "boolean", "default": true }
                },
                "required": ["x", "y"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_type_text",
            "description": "Type text into the currently focused field on the Android device.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "submit": { "type": "boolean", "default": false }
                },
                "required": ["text"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_key_event",
            "description": "Send a system navigation or hardware key event.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "key": {
                        "type": "string",
                        "enum": ["back", "home", "recents", "enter", "backspace", "power", "volume_up", "volume_down"]
                    }
                },
                "required": ["key"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_launch_app",
            "description": "Launch an Android app by package ID (e.g., com.google.android.youtube).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "package_name": { "type": "string" }
                },
                "required": ["package_name"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "pixel_set_screen_power",
            "description": "Turn the Android device physical display off or on while mirroring continues.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "on": { "type": "boolean" }
                },
                "required": ["on"],
                "additionalProperties": false
            }
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defines_all_thirteen_protocol_tools() {
        let tools = tool_definitions();
        assert_eq!(tools.len(), 13);
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|t| t.get("name").and_then(|v| v.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![
                "pixel_status",
                "pixel_connect",
                "pixel_screenshot",
                "pixel_app_screenshot",
                "pixel_ui_tree",
                "pixel_tap",
                "pixel_long_press",
                "pixel_swipe",
                "pixel_scroll",
                "pixel_type_text",
                "pixel_key_event",
                "pixel_launch_app",
                "pixel_set_screen_power",
            ]
        );
    }
}
