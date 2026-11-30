//! Branding: the display name and logos, configurable without a rebuild.
//!
//! `%APPDATA%\vtradingview\manager.json` is the rebrand surface (owner ask 2026-11-29: "app name
//! and app logo can configurable via app config, so in future we can easy update new name, logo
//! for marketing event"). Every key falls back to its built-in default — a missing file, a
//! missing key and an unreadable logo all degrade to the shipped branding, never a failed launch.
//! The config carries PATHS only; the bytes load here (Rust-side fs) and reach the panel as data
//! URLs, so the webview gains no file surface (AC-2 stays sealed).

use std::fs;
use std::path::PathBuf;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

/// The default display name (owner set it 2026-11-29). The installer identity — tauri.conf.json's
/// productName — stays BridgeManager: that names the exe, the install dir and the task, and a
/// rebrand of it is a release-time decision, not a config edit.
const DEFAULT_NAME: &str = "VTradingView";
// The full stacked mark (chart + arrow + sun over the wordmark) — the owner's actual logo; the
// plain V tile read as "not our logo" (2026-11-29). Painted at ~64px header height, so the
// wordmark inside it stays legible. The icon variants stay bundled for the tray and config use.
const DARK_DEFAULT: &[u8] = include_bytes!("../ui/logo-dark.png");
const WHITE_DEFAULT: &[u8] = include_bytes!("../ui/logo-white.png");

/// The template the app writes when no config exists yet, so the surface is discoverable.
const TEMPLATE: &str = r#"{
  "_comment": "Rebrand this app by editing the keys below, then restarting it. app_name is the window title, tray tooltip and header name. logo_dark shows on the panel's dark (graphite) theme, logo_white on the light theme, tray_icon in the taskbar — all three take an absolute path to a PNG file, and an empty value uses the built-in artwork.",
  "app_name": "VTradingView",
  "logo_dark": "",
  "logo_white": "",
  "tray_icon": ""
}
"#;

#[derive(Clone)]
pub struct Branding {
    pub app_name: String,
    logo_dark: Vec<u8>,
    logo_white: Vec<u8>,
    pub tray_path: Option<PathBuf>,
}

impl Branding {
    /// Reads the config (writing the template on first run) and resolves every key to the bytes
    /// actually in force. Never fails: each unreadable piece falls back to the bundled asset.
    pub fn load() -> Self {
        let path = config_path();
        let raw = match fs::read_to_string(&path) {
            Ok(body) => Some(body),
            // First run: write the template so the owner has something to edit. A failure to
            // write (a locked or read-only profile) is not a failure to launch.
            Err(_) => {
                if let Some(dir) = path.parent() {
                    let _ = fs::create_dir_all(dir);
                }
                let _ = fs::write(&path, TEMPLATE);
                None
            }
        };
        let v = raw
            .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
            .unwrap_or(serde_json::Value::Null);
        let str_of = |k: &str| {
            v.get(k)
                .and_then(|x| x.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        Self {
            app_name: str_of("app_name").unwrap_or_else(|| DEFAULT_NAME.to_string()),
            logo_dark: str_of("logo_dark")
                .and_then(|p| fs::read(p).ok())
                .unwrap_or_else(|| DARK_DEFAULT.to_vec()),
            logo_white: str_of("logo_white")
                .and_then(|p| fs::read(p).ok())
                .unwrap_or_else(|| WHITE_DEFAULT.to_vec()),
            tray_path: str_of("tray_icon").map(PathBuf::from),
        }
    }

    /// The name and both logos as data URLs: bytes only, no path crosses to the webview.
    pub fn view(&self) -> BrandingView {
        BrandingView {
            app_name: self.app_name.clone(),
            logo_dark: data_url(&self.logo_dark),
            logo_white: data_url(&self.logo_white),
        }
    }
}

/// What the panel paints: the display name and the theme's logo.
#[derive(serde::Serialize)]
pub struct BrandingView {
    pub app_name: String,
    pub logo_dark: String,
    pub logo_white: String,
}

/// `%APPDATA%\vtradingview\manager.json`. APPDATA unset (an odd service context) degrades to the
/// working directory, where the file simply never gets edited — the defaults still apply.
fn config_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("vtradingview").join("manager.json"))
        .unwrap_or_else(|| PathBuf::from("manager.json"))
}

/// A logo file as an `img`-ready data URL. The webview never gets a path, only bytes; the MIME
/// comes from the magic bytes, so the SVG masters and PNG overrides both work.
fn data_url(bytes: &[u8]) -> String {
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(b"<") || bytes.starts_with(b"<?xml") {
        "image/svg+xml"
    } else {
        "image/png"
    };
    format!("data:{mime};base64,{}", STANDARD.encode(bytes))
}
