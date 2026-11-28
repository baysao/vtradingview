//! The Tauri wiring: five commands, one window, in-memory secrets.
//!
//! This module is the ONLY place that names `Real`/`RealFs`, so the domain stays fake-driven and a
//! reader can audit the entire privileged surface in one file.
//!
//! Rules this file keeps:
//! - every command takes enums or plain strings that the domain re-validates; nothing here builds a
//!   shell string, and no command accepts one
//! - errors become [`CommandError`] verbatim; no `unwrap` on the invoke path turns a refusal into a
//!   panic the UI cannot show
//! - secrets live in a `Mutex` in app state and never touch the disk or a log line

use std::sync::Mutex;

use tauri::Manager;

use crate::commands::install::{
    self, InstallOutcome, InstallPaths, Progress, ProgressSink, RealDelay,
};
use crate::commands::status::{self, Endpoints};
use crate::commands::{self, Failure, SvcAction, SvcName};
use crate::http;
use crate::runner::{Real, RealFs};
use crate::secret::Secret;
use crate::view::{CommandError, PairView, StatusView};

/// Every command is `async` and runs its blocking half on a worker thread: Tauri executes a sync
/// command on the MAIN thread, so a 30 s pair or a minutes-long install would freeze the window.
/// The runtime thread that awaits here never touches the blocking call itself.
async fn blocking<T, F>(f: F) -> CmdResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, Failure> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| CommandError::new(format!("the worker died: {e}"), None))?
        .map_err(CommandError::from)
}

/// Everything the window may read and the Rust side must remember.
///
/// Nothing is persisted: a restart means pairing again. That is the deliberate cost of never
/// writing a revoke secret to disk (AC-3).
#[derive(Default)]
pub struct AppState {
    paired: Mutex<Option<PairedState>>,
    /// The bridge token used for /health. Separate from `paired` because install needs it before any
    /// pairing (it polls the bridge the installer just started).
    bridge_token: Mutex<Option<Secret>>,
    /// The public edge URL, once known.
    edge_url: Mutex<Option<String>>,
    /// The running install's progress snapshot. Written by the install thread, read by the panel's
    /// poller: the webview has no event bus (AC-2), so push is not available and pull is the design.
    progress: std::sync::Arc<Mutex<Progress>>,
    /// The `cloudflared tunnel login` flow's snapshot, if one was started: the login URL once
    /// cloudflared prints it and the process outcome once it exits. The reader thread owns the
    /// child; this slot is what the panel polls.
    tunnel_login: std::sync::Arc<Mutex<Option<TunnelLogin>>>,
}

/// The `ProgressSink` the install thread gets: writes into the shared snapshot.
struct StateProgress(std::sync::Arc<Mutex<Progress>>);

impl ProgressSink for StateProgress {
    fn report(&self, p: Progress) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = p;
        }
    }
}

struct PairedState {
    hub_url: String,
    id: String,
    revoke_code: Secret,
    label: String,
}

type CmdResult<T> = Result<T, CommandError>;

fn real_http() -> CmdResult<http::Real> {
    http::Real::new().map_err(|e| CommandError::new(e, Some("Restart the app.")))
}

#[tauri::command]
pub async fn pair(
    st: tauri::State<'_, AppState>,
    hub_url: String,
    label: String,
    bridge_url: String,
    token: String,
    code: String,
) -> CmdResult<PairView> {
    let http = real_http()?;
    let token = Secret::new(token);
    let hub = hub_url.clone();
    let send_token = token.clone();
    let out =
        blocking(move || commands::pair(&http, &hub, &label, &bridge_url, &send_token, &code))
            .await?;
    let origin = status::normalized_hub(&hub_url)?;
    {
        let mut paired = st.paired.lock().expect("state lock");
        *paired = Some(PairedState {
            hub_url: origin,
            id: out.bridge.id.clone(),
            revoke_code: out.bridge.revoke_code.clone(),
            label: out.bridge.label.clone(),
        });
    }
    *st.bridge_token.lock().expect("state lock") = Some(token);
    Ok(PairView {
        id: out.bridge.id,
        label: out.bridge.label,
        url: out.bridge.url,
        symbol_count: out.bridge.symbol_count,
        connected: out.bridge.connected,
        revoke_code: out.bridge.revoke_code.expose().to_string(),
    })
}

/// Checks the MCP address and the token separately, WITHOUT installing anything, so the panel can
/// show two independent indicators while the operator types. The address probe carries no credential;
/// the token probe carries it. One command, two verdicts — not two commands, because the ACL surface
/// stays one entry wide.
#[tauri::command]
pub fn check_mcp(mcp_url: Option<String>, mcp_token: Option<String>) -> CmdResult<McpView> {
    let http = real_http()?;
    let url = install::normalize_mcp_url(mcp_url.as_deref())?;
    let token = mcp_token
        .filter(|t| !t.trim().is_empty())
        .map(Secret::new)
        .unwrap_or_else(|| Secret::new(String::new()));

    // Address first: its verdict is independent of the token, and the token verdict is meaningless
    // when the endpoint never answered.
    let (url_ok, url_detail) = match install::probe_mcp(&http, &url) {
        Ok(detail) => (true, format!("Port and path are reachable ({detail}).")),
        Err(why) => (false, why),
    };

    let (token_ok, token_detail) = if !url_ok {
        // Do not send the token to something that is not the terminal.
        (None, "Skipped: the address is not answering.".to_string())
    } else {
        match install::probe_token(&http, &url, &token) {
            Ok(status) => (
                Some(true),
                format!("The terminal accepted the token (answered {status})."),
            ),
            Err(install::TokenProbe::NoToken) => (
                None,
                "No token to test yet — paste it from MT5: Tools > Options > MCP.".to_string(),
            ),
            Err(install::TokenProbe::Refused(why)) => (Some(false), why),
            Err(install::TokenProbe::Unreachable(why)) => {
                // The address probe just passed, so this is a contradiction worth naming honestly.
                (Some(false), why)
            }
        }
    };

    Ok(McpView {
        url_ok,
        url_detail,
        token_ok,
        token_detail,
    })
}

/// The two verdicts the panel paints as its address and token dots. `token_ok` is `None` while no
/// token has been typed: neutral, not a failure.
#[derive(serde::Serialize)]
pub struct McpView {
    pub url_ok: bool,
    pub url_detail: String,
    pub token_ok: Option<bool>,
    pub token_detail: String,
}

/// The running install's progress. Pull-based on purpose: `core:event:*` is forbidden by AC-2, so the
/// panel polls this instead of the backend pushing.
#[tauri::command]
pub fn install_progress(st: tauri::State<'_, AppState>) -> Progress {
    st.progress.lock().map(|p| p.clone()).unwrap_or_default()
}

#[tauri::command]
pub fn install(
    st: tauri::State<'_, AppState>,
    deploy_root: Option<String>,
    mcp_token: Option<String>,
    mcp_url: Option<String>,
) -> CmdResult<InstallOutcome> {
    let http = real_http()?;
    let mut paths = InstallPaths::default();
    if let Some(root) = deploy_root.filter(|r| !r.trim().is_empty()) {
        paths.deploy_root = root.trim().to_string();
    }
    let mcp = mcp_token.filter(|t| !t.trim().is_empty()).map(Secret::new);
    // Reset the snapshot so a second run cannot show the previous run's last step.
    if let Ok(mut slot) = st.progress.lock() {
        *slot = Progress::at(0, "starting", "preparing");
    }
    let sink = StateProgress(st.progress.clone());
    let out = install::install_stack_reporting(
        &Real,
        &RealFs,
        &http,
        &RealDelay,
        &paths,
        mcp.as_ref(),
        mcp_url.as_deref(),
        &sink,
    )
    .inspect_err(|e| {
        // A failed install must not leave the bar mid-flight forever.
        sink.report(Progress::finished(1).with_label(&format!("Stopped: {}", e.cause())));
    })?;
    // The poll used whatever token bridge.env holds; remember that one for /health.
    if out.health.is_some() {
        if let Ok(env) = std::fs::read_to_string(paths.env_file()) {
            if let Some((_, tok)) = install::parse_env(&env)
                .into_iter()
                .find(|(k, _)| k == "BRIDGE_TOKEN")
            {
                *st.bridge_token.lock().expect("state lock") = Some(Secret::new(tok));
            }
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn control(svc: String, action: String) -> CmdResult<String> {
    let svc = SvcName::parse(&svc)?;
    let action = SvcAction::parse(&action)?;
    // The needle identifies the process for the kill fallback (L-034's command-line match).
    let needle = svc.image();
    blocking(move || commands::control(&Real, svc, action, needle).map(|o| o.message(svc))).await
}

#[tauri::command]
pub async fn status(
    st: tauri::State<'_, AppState>,
    bridge_port: Option<u16>,
) -> CmdResult<StatusView> {
    let http = real_http()?;
    let token = st
        .bridge_token
        .lock()
        .expect("state lock")
        .clone()
        .unwrap_or_else(|| Secret::new(String::new()));
    let endpoints = Endpoints {
        bridge_port: bridge_port.unwrap_or(install::DEFAULT_PORT),
        edge_url: st.edge_url.lock().expect("state lock").clone(),
    };
    let report = blocking(move || Ok(status::status(&http, &Real, &endpoints, &token))).await?;
    Ok(StatusView::from_report(&report))
}

#[tauri::command]
pub async fn revoke(st: tauri::State<'_, AppState>, hub_url: Option<String>) -> CmdResult<String> {
    let held = st.paired.lock().expect("state lock").take();
    let Some(held) = held else {
        return Err(CommandError::new(
            "no bridge is paired in this session",
            Some("Unregister it from the hub's Settings, or pair first."),
        ));
    };
    let http = real_http()?;
    let hub = hub_url
        .filter(|h| !h.trim().is_empty())
        .unwrap_or(held.hub_url);
    let id = held.id;
    let code = held.revoke_code;
    blocking(move || commands::revoke(&http, &hub, &id, &code)).await?;
    Ok(format!("{} unregistered", held.label))
}

/// A webview-side fault the panel caught (`error` / `unhandledrejection`). The panic integration
/// never sees JS, so this command is the only door frontend exceptions have to Rustrak. Strings
/// are clipped like notify's: a stack can be long, an event cannot.
#[tauri::command]
pub fn report_event(kind: String, message: String, stack: Option<String>) -> CmdResult<()> {
    let clip = |s: &str, max: usize| -> String { s.trim().chars().take(max).collect() };
    let kind = clip(&kind, 40);
    let message = clip(&message, 500);
    let stack = stack.as_deref().map(|s| clip(s, 4000));
    log::error!(
        "webview {kind}: {message}{}",
        stack.as_deref().map(|s| format!("\n{s}")).unwrap_or_default()
    );
    sentry::with_scope(
        |scope| {
            scope.set_tag("source", "webview");
            scope.set_tag("event_kind", kind);
        },
        || sentry::capture_message(&message, sentry::Level::Error),
    );
    Ok(())
}

// ------------------------------------------------------------- tunnel login (09-03 UX)

/// The `cloudflared tunnel login` flow's shared snapshot, written by the reader thread and read
/// by the panel's poller.
#[derive(Clone, Debug, Default)]
struct TunnelLogin {
    url: Option<String>,
    done: Option<Result<(), String>>,
}

/// What the panel paints while the login runs.
#[derive(serde::Serialize)]
pub struct TunnelLoginView {
    pub running: bool,
    pub url: Option<String>,
    pub ok: Option<bool>,
    pub message: Option<String>,
}

/// The dash.cloudflare.com link inside one line of cloudflared's output, if the line carries one.
/// Pure so a test can pin the format cloudflared prints.
fn login_url(line: &str) -> Option<String> {
    let start = line.find("https://dash.cloudflare.com/")?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
        .unwrap_or(rest.len());
    let url = &rest[..end];
    (url.len() > "https://dash.cloudflare.com/".len()).then(|| url.to_string())
}

/// Starts `cloudflared tunnel login`, or reports the one already running. cloudflared prints the
/// dash.cloudflare.com link, opens the host's default browser and blocks until the operator
/// completes the login; the child belongs to this command's reader thread and this process holds
/// only the snapshot in the app state. This is the one UI-flow spawn outside the CommandRunner
/// seam: the seam models run-to-completion install steps, and a login is a minutes-long
/// interactive wait the panel must observe live. Double spawns would race the cert.pem write, so
/// an in-flight login is reported, not restarted; a finished one is restarted by this click.
#[tauri::command]
pub fn tunnel_login(st: tauri::State<'_, AppState>) -> CmdResult<TunnelLoginView> {
    {
        let mut held = st.tunnel_login.lock().expect("state lock");
        match held.as_ref() {
            Some(t) if t.done.is_none() => {
                return Ok(TunnelLoginView {
                    running: true,
                    url: t.url.clone(),
                    ok: None,
                    message: None,
                });
            }
            _ => *held = Some(TunnelLogin::default()),
        }
    }
    let exe = format!(
        r"{}\cloudflared\cloudflared.exe",
        install::InstallPaths::default().deploy_root
    );
    let mut child = std::process::Command::new(&exe)
        .args(["tunnel", "login"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| {
            CommandError::new(
                format!("could not start cloudflared tunnel login from {exe}: {e}"),
                Some("Run Install or repair first — that step installs cloudflared."),
            )
        })?;
    let stdout = child.stdout.take().expect("piped stdout");
    let slot = st.tunnel_login.clone();
    std::thread::spawn(move || {
        use std::io::BufRead;
        let mut url = None;
        let mut last_line = String::new();
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Some(u) = login_url(&line) {
                url = Some(u);
            }
            last_line = line;
        }
        let done = match child.wait() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(format!("cloudflared exited with {status}: {last_line}")),
            Err(e) => Err(format!("cloudflared could not be waited on: {e}")),
        };
        if let Ok(mut slot) = slot.lock() {
            *slot = Some(TunnelLogin { url, done: Some(done) });
        }
    });
    Ok(TunnelLoginView {
        running: true,
        url: None,
        ok: None,
        message: None,
    })
}

/// The login snapshot the panel polls.
#[tauri::command]
pub fn tunnel_login_state(st: tauri::State<'_, AppState>) -> CmdResult<TunnelLoginView> {
    let held = st.tunnel_login.lock().expect("state lock");
    Ok(held
        .as_ref()
        .map(|t| TunnelLoginView {
            running: t.done.is_none(),
            url: t.url.clone(),
            ok: t.done.as_ref().map(|r| r.is_ok()),
            message: t.done.as_ref().and_then(|r| r.clone().err()),
        })
        .unwrap_or(TunnelLoginView {
            running: false,
            url: None,
            ok: None,
            message: Some("no tunnel login has been started".to_string()),
        }))
}

/// Opens the tunnel-login link in the default browser: explorer hands a URL argument to the
/// system's file association, so no shell string is ever built from webview input. Only a
/// Cloudflare dashboard link is accepted — anything else is refused here, not navigated to.
#[tauri::command]
pub fn open_url(url: String) -> CmdResult<()> {
    if !url.starts_with("https://dash.cloudflare.com/") {
        return Err(CommandError::new(
            "only a Cloudflare dashboard link may be opened",
            Some("Use the link the panel shows."),
        ));
    }
    std::process::Command::new("explorer")
        .arg(&url)
        .spawn()
        .map_err(|e| CommandError::new(format!("the browser did not open: {e}"), None))?;
    Ok(())
}

/// The running binary's version: the panel paints this over the static build-time line so a
/// just-updated app never shows the previous release's number.
#[tauri::command]
pub fn app_version() -> CmdResult<String> {
    Ok(env!("CARGO_PKG_VERSION").to_string())
}

// ------------------------------------------------------------- app updates (09-04)

/// One OS toast. The panel has no plugin JS API (no npm build), so this command is the only door
/// to tauri-plugin-notification. Title and body are clipped: they are webview-supplied strings and
/// a toast holds one sentence.
#[tauri::command]
pub fn notify(app: tauri::AppHandle, title: String, body: String) -> CmdResult<()> {
    use tauri_plugin_notification::NotificationExt;
    let clip = |s: &str, max: usize| -> String { s.trim().chars().take(max).collect() };
    app.notification()
        .builder()
        .title(clip(&title, 80))
        .body(clip(&body, 240))
        .show()
        .map_err(|e| CommandError::new(format!("the OS refused the notification: {e}"), None))
}

/// What the panel paints when a check finds an update.
#[derive(serde::Serialize)]
pub struct UpdateView {
    /// This build's version (tauri.conf.json's).
    pub current: String,
    /// The version the release manifest offers.
    pub version: String,
    /// The release notes body, verbatim; empty when the manifest carries none.
    pub notes: String,
}

/// The updater's verdict: `Ok(None)` is "up to date"; an Err carries the plugin's cause verbatim.
/// The launch-time check calls this quietly, the button calls it with an operator watching.
#[tauri::command]
pub async fn check_update(app: tauri::AppHandle) -> CmdResult<Option<UpdateView>> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app
        .updater()
        .map_err(|e| CommandError::new(e.to_string(), None))?;
    match updater
        .check()
        .await
        .map_err(|e| CommandError::new(e.to_string(), None))?
    {
        None => Ok(None),
        Some(u) => Ok(Some(UpdateView {
            current: u.current_version.clone(),
            version: u.version.clone(),
            notes: u.body.clone().unwrap_or_default(),
        })),
    }
}

/// Download, install, relaunch. On success the relaunch replaces this process, so the command
/// usually never returns; the panel paints "restarting…" and any failure lands verbatim instead of
/// leaving a dead window.
#[tauri::command]
pub async fn install_update(app: tauri::AppHandle) -> CmdResult<UpdateView> {
    use tauri_plugin_updater::UpdaterExt;
    fn cause(e: impl std::fmt::Display) -> CommandError {
        CommandError::new(e.to_string(), None)
    }
    let updater = app.updater().map_err(cause)?;
    let Some(update) = updater.check().await.map_err(cause)? else {
        return Err(CommandError::new(
            "no update is available",
            Some("Run Check for updates first; this button only finishes a found update."),
        ));
    };
    // The panel already carries this version from its check; the install result never returns
    // (restart diverges), so the view would be dead. The fields are read for their side effect:
    // cloning before download_and_install consumes the update.
    let _view = UpdateView {
        current: update.current_version.clone(),
        version: update.version.clone(),
        notes: update.body.clone().unwrap_or_default(),
    };
    let counter = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let progress = counter.clone();
    update
        .download_and_install(
            move |chunk: usize, total: Option<u64>| {
                let n = progress.fetch_add(chunk as u64, std::sync::atomic::Ordering::SeqCst)
                    + chunk as u64;
                log::info!("update download: {n} of {} bytes", total.unwrap_or(0));
            },
            || log::info!("update downloaded; installing"),
        )
        .await
        .map_err(cause)?;
    // Relaunch is tauri core (AppHandle::restart, diverges): the new process replaces this one, so
    // the command's success value never reaches the panel.
    app.restart();
}

/// The app entry point: one window, loaded from `ui/`, holding the commands above.
pub fn run() {
    // Error tracking (Rustrak, the self-hosted Sentry-compatible instance). The panic integration
    // is a hook chained before the default one, so a crash both reports and dies normally. The
    // DSN is the public ingest key for the vtradingview:mt-manager project — a DSN is a write-only
    // key, safe to embed (the same posture as the updater pubkey). ClientOptions is
    // #[non_exhaustive], so it is built through its methods, not a struct literal.
    let _guard = sentry::init((
        "https://54d262ca6fe74741b407007e584affed@sendme.giaodich.online/1",
        sentry::ClientOptions::new()
            .release(env!("CARGO_PKG_VERSION"))
            .attach_stacktrace(true),
    ));
    tauri::Builder::default()
        // Single-instance FIRST (the template registers it before everything): the callback runs
        // whenever a second BridgeManager launches, and two instances on one host would race
        // pairing and the schtasks calls.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        // File + webview logging: a release GUI build has no console (windows_subsystem), so the
        // LogDir target is the operator's only durable diagnostic on the host. The webview target
        // mirrors everything into the devtools console, where the design gates read it.
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir {
                        file_name: Some("bridgemanager".into()),
                    }),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Webview),
                ])
                .level(if cfg!(debug_assertions) {
                    log::LevelFilter::Debug
                } else {
                    log::LevelFilter::Info
                })
                .build(),
        )
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            pair,
            install,
            control,
            status,
            revoke,
            check_mcp,
            install_progress,
            notify,
            check_update,
            install_update,
            report_event,
            app_version,
            tunnel_login,
            tunnel_login_state,
            open_url
        ])
        .setup(|app| {
            // Managed here (not passed to a window builder): a `State<'_, T>` resolves only against
            // the app's managed store, and an unmanaged state fails every call (crates/desktop's
            // lib.rs:44 records the same trap found live in 06-01).
            app.manage(AppState::default());

            // One local window, built in Rust: `frontendDist` is `ui/`, and a single window means
            // the capability's `windows: ["main"]` names everything there is.
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("BridgeManager")
            .inner_size(900.0, 760.0)
            .min_inner_size(560.0, 480.0)
            .visible(false)
            .build()?;
            if let Some(win) = app.get_webview_window("main") {
                // Shown after first paint: an empty white rectangle reads as a broken app.
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(120));
                    let _ = win.show();
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the BridgeManager");
}

#[cfg(test)]
mod tests {
    use super::login_url;

    #[test]
    fn the_login_link_is_extracted_from_cloudflareds_output_line() {
        assert_eq!(
            login_url("Please open the following URL and log in with your Cloudflare account:"),
            None
        );
        let line = "https://dash.cloudflare.com/argotunnel?aud=&callback=https%3A%2F%2Fwssignal.cloudflare.com%2Fargotunnel%3Fkey%3Dsecret";
        assert_eq!(login_url(line).as_deref(), Some(line));
        assert_eq!(
            login_url("see \"https://dash.cloudflare.com/argotunnel?x=1\" for the login").as_deref(),
            Some("https://dash.cloudflare.com/argotunnel?x=1")
        );
    }
}
