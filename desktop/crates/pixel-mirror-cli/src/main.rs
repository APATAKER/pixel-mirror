use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail};
use clap::{Parser, Subcommand, ValueEnum};
use reqwest::Client;
use serde_json::{json, Value};

#[derive(Debug, Parser)]
#[command(
    name = "pixel-mirror-cli",
    version,
    about = "CLI controller for Pixel Mirror"
)]
struct Cli {
    #[arg(long)]
    url: Option<String>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PowerState {
    On,
    Off,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Get current Pixel Mirror connection status and settings
    Status,
    /// Discover Android Wireless Debugging devices via mDNS
    Discover {
        #[arg(long, default_value_t = 1000)]
        wait_ms: u64,
    },
    /// Pair with an Android device over Wireless Debugging
    Pair {
        host: String,
        port: u16,
        code: String,
    },
    /// Connect to a paired Android device or specific ADB serial
    Connect {
        #[arg(long)]
        serial: Option<String>,
        #[arg(long)]
        launch: bool,
    },
    /// Disconnect active mirroring session
    Disconnect,
    /// Forget a saved device (or all saved devices when disconnected)
    Unpair {
        #[arg(long)]
        serial_id: Option<String>,
    },
    /// Capture live PNG screenshot of the connected Android device
    Screenshot {
        #[arg(short = 'o', long = "output", default_value = "screen.png")]
        output: PathBuf,
    },
    /// Capture PNG screenshot of the Pixel Mirror desktop application window
    AppScreenshot {
        #[arg(short = 'o', long = "output", default_value = "app.png")]
        output: PathBuf,
    },
    /// Dump live Android UI accessibility hierarchy as JSON
    UiTree {
        #[arg(long)]
        include_invisible: bool,
    },
    /// Tap coordinate (normalized 0.0-1.0 by default)
    Tap {
        x: f64,
        y: f64,
        #[arg(long)]
        pixels: bool,
    },
    /// Long-press at coordinate
    LongPress {
        x: f64,
        y: f64,
        #[arg(long, default_value_t = 600)]
        duration: u64,
        #[arg(long)]
        pixels: bool,
    },
    /// Swipe between two points
    Swipe {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        #[arg(long, default_value_t = 300)]
        duration: u64,
        #[arg(long)]
        pixels: bool,
    },
    /// Scroll at coordinate
    Scroll {
        x: f64,
        y: f64,
        #[arg(long, default_value_t = 0.0)]
        dx: f32,
        #[arg(long, default_value_t = -3.0)]
        dy: f32,
        #[arg(long)]
        pixels: bool,
    },
    /// Pinch-to-zoom at coordinate
    Pinch {
        x: f64,
        y: f64,
        #[arg(long, default_value_t = 1.5)]
        scale: f64,
        #[arg(long, default_value_t = 250)]
        duration: u64,
        #[arg(long)]
        pixels: bool,
    },
    /// Type text into focused field
    Type {
        text: String,
        #[arg(long)]
        submit: bool,
    },
    /// Send Android navigation/hardware key
    Key { key: String },
    /// Launch Android app by package name
    Launch { package_name: String },
    /// Turn physical Android device screen on or off
    Screen { state: PowerState },
    /// Update streaming settings
    Settings {
        #[arg(long)]
        preset: Option<String>,
        #[arg(long)]
        audio: Option<bool>,
        #[arg(long)]
        clipboard: Option<bool>,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let client = Client::builder().timeout(Duration::from_secs(20)).build()?;
    let raw_url = cli
        .url
        .or_else(|| std::env::var("PIXEL_MIRROR_API_URL").ok())
        .unwrap_or_else(|| "http://127.0.0.1:47821".to_string());
    let base = raw_url.trim_end_matches('/');

    match cli.command {
        Commands::Status => {
            print_json(&get_json(&client, &format!("{base}/v1/status")).await?)?;
        }
        Commands::Discover { wait_ms } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/devices/discover"),
                json!({ "wait_ms": wait_ms }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Pair { host, port, code } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/devices/pair"),
                json!({ "host": host, "port": port, "code": code }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Connect { serial, launch } => {
            if launch {
                ensure_desktop_running(&client, base).await?;
            }
            let body = if let Some(s) = serial {
                json!({ "serial": s })
            } else {
                json!({})
            };
            let val = post_json(&client, &format!("{base}/v1/devices/connect"), body).await?;
            print_json(&val)?;
        }
        Commands::Disconnect => {
            let val =
                post_json(&client, &format!("{base}/v1/devices/disconnect"), json!({})).await?;
            print_json(&val)?;
        }
        Commands::Unpair { serial_id } => {
            let body = if let Some(id) = serial_id {
                json!({ "serial_id": id })
            } else {
                json!({})
            };
            let val = post_json(&client, &format!("{base}/v1/devices/unpair"), body).await?;
            print_json(&val)?;
        }
        Commands::Screenshot { output } => {
            save_png_from_endpoint(
                &client,
                &format!("{base}/v1/screenshot"),
                &output,
                "screenshot",
            )
            .await?;
        }
        Commands::AppScreenshot { output } => {
            save_png_from_endpoint(
                &client,
                &format!("{base}/v1/app/screenshot"),
                &output,
                "app screenshot",
            )
            .await?;
        }
        Commands::UiTree { include_invisible } => {
            let val = get_json(
                &client,
                &format!("{base}/v1/ui-tree?include_invisible={include_invisible}"),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Tap { x, y, pixels } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/input/tap"),
                json!({ "x": x, "y": y, "normalized": !pixels }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::LongPress {
            x,
            y,
            duration,
            pixels,
        } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/input/long-press"),
                json!({ "x": x, "y": y, "duration_ms": duration, "normalized": !pixels }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration,
            pixels,
        } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/input/swipe"),
                json!({
                    "x1": x1,
                    "y1": y1,
                    "x2": x2,
                    "y2": y2,
                    "duration_ms": duration,
                    "normalized": !pixels
                }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Scroll {
            x,
            y,
            dx,
            dy,
            pixels,
        } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/input/scroll"),
                json!({ "x": x, "y": y, "dx": dx, "dy": dy, "normalized": !pixels }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Pinch {
            x,
            y,
            scale,
            duration,
            pixels,
        } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/input/pinch"),
                json!({
                    "x": x,
                    "y": y,
                    "scale": scale,
                    "duration_ms": duration,
                    "normalized": !pixels
                }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Type { text, submit } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/input/text"),
                json!({ "text": text, "submit": submit }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Key { key } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/input/key"),
                json!({ "key": key }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Launch { package_name } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/app/launch"),
                json!({ "package_name": package_name }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Screen { state } => {
            let on = matches!(state, PowerState::On);
            let val = post_json(
                &client,
                &format!("{base}/v1/display/power"),
                json!({ "on": on }),
            )
            .await?;
            print_json(&val)?;
        }
        Commands::Settings {
            preset,
            audio,
            clipboard,
        } => {
            let val = post_json(
                &client,
                &format!("{base}/v1/settings"),
                json!({
                    "preset": preset,
                    "audio_enabled": audio,
                    "clipboard_sync": clipboard
                }),
            )
            .await?;
            print_json(&val)?;
        }
    }

    Ok(())
}

async fn get_json(client: &Client, url: &str) -> anyhow::Result<Value> {
    let resp = client.get(url).send().await?;
    parse_json(resp).await
}

async fn post_json(client: &Client, url: &str, body: Value) -> anyhow::Result<Value> {
    let resp = client.post(url).json(&body).send().await?;
    parse_json(resp).await
}

async fn parse_json(resp: reqwest::Response) -> anyhow::Result<Value> {
    let status = resp.status();
    let text = resp.text().await?;
    let val: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }));
    if !status.is_success() {
        let msg = val
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or(&text)
            .to_string();
        bail!("HTTP {status}: {msg}");
    }
    Ok(val)
}

fn print_json(val: &Value) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(val)?);
    Ok(())
}

async fn save_png_from_endpoint(
    client: &Client,
    url: &str,
    output: &PathBuf,
    label: &str,
) -> anyhow::Result<()> {
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        bail!("{label} failed ({status}): {txt}");
    }
    let bytes = resp.bytes().await?;
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(output, &bytes)?;
    println!(
        "Saved {label} ({} bytes) to {}",
        bytes.len(),
        output.display()
    );
    Ok(())
}

async fn ensure_desktop_running(client: &Client, base: &str) -> anyhow::Result<()> {
    let health = format!("{base}/v1/health");
    if client
        .get(&health)
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
    {
        return Ok(());
    }
    let app_path = std::env::var("PIXEL_MIRROR_APP_PATH")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|d| d.join("pixel-mirror.exe")))
                .filter(|p| p.exists())
        })
        .ok_or_else(|| anyhow!("pixel-mirror.exe not found next to CLI"))?;

    std::process::Command::new(app_path).spawn()?;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if client
            .get(&health)
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            return Ok(());
        }
    }
    bail!("Timed out waiting for Pixel Mirror desktop app");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_protocol_doc_subcommands() {
        let c1 = Cli::try_parse_from(["pixel-mirror-cli", "connect", "--launch"]).unwrap();
        assert!(matches!(c1.command, Commands::Connect { launch: true, .. }));

        let c2 = Cli::try_parse_from([
            "pixel-mirror-cli",
            "swipe",
            "0.5",
            "0.8",
            "0.5",
            "0.2",
            "--duration",
            "250",
        ])
        .unwrap();
        assert!(matches!(c2.command, Commands::Swipe { duration: 250, .. }));

        let c3 = Cli::try_parse_from(["pixel-mirror-cli", "screen", "off"]).unwrap();
        assert!(matches!(
            c3.command,
            Commands::Screen {
                state: PowerState::Off
            }
        ));

        let c4 =
            Cli::try_parse_from(["pixel-mirror-cli", "app-screenshot", "-o", "debug.png"]).unwrap();
        assert!(matches!(c4.command, Commands::AppScreenshot { .. }));

        let c5 = Cli::try_parse_from(["pixel-mirror-cli", "unpair"]).unwrap();
        assert!(matches!(c5.command, Commands::Unpair { serial_id: None }));

        let c6 = Cli::try_parse_from(["pixel-mirror-cli", "unpair", "--serial-id", "R5CX123456"])
            .unwrap();
        assert!(matches!(
            c6.command,
            Commands::Unpair {
                serial_id: Some(ref id)
            } if id == "R5CX123456"
        ));
    }
}
