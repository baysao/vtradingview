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
use crate::runner::{Fs, Real, RealFs};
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
    /// Where install put the stack, so pair can find `bridge.env` afterwards. `None` until this
    /// session's first install; the standard layout is the fallback (the installer's own default).
    deploy_root: Mutex<Option<String>>,
    /// The staged update (09-07 Task 1b): the checked `Update` and its verified bytes, set by
    /// download_update and spent by apply_update. In memory only, like every secret here (AC-3).
    update: Mutex<Option<UpdateHeld>>,
    /// The download's byte snapshot for the panel's poller (no event bus, AC-2): written by the
    /// stream callbacks, read by `update_progress`.
    update_progress: std::sync::Arc<Mutex<UpdateDl>>,
}

/// A checked update with its verified installer bytes, held between the download and the click.
struct UpdateHeld {
    update: tauri_plugin_updater::Update,
    bytes: Vec<u8>,
}

/// The updater download's progress: bytes fetched and the announced total, if the server sent one.
#[derive(Clone, Default, serde::Serialize)]
pub struct UpdateDl {
    pub downloaded: u64,
    pub total: Option<u64>,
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

/// Explicit arg first, then the live VTVBridge task's own root (discovery from the task's /TR),
/// then the compiled default. One resolver so restore, pair and install cannot disagree about
/// which bridge.env is real — the owner's host runs the task at a non-default root, and every
/// default-path guess read a stale file (2026-11-29, measured live).
fn resolve_deploy_root(explicit: Option<String>) -> String {
    explicit
        .filter(|r| !r.trim().is_empty())
        .or_else(|| commands::install::discover_deploy_root(&Real))
        .unwrap_or_else(|| install::InstallPaths::default().deploy_root)
}

#[tauri::command]
pub async fn pair(st: tauri::State<'_, AppState>, code: String) -> CmdResult<PairView> {
    // The code is the only thing the operator types; everything else derives from the host's
    // own install (bridge.env + .bridge_tunnel), so the bridge token never crosses the IPC
    // boundary. Read fresh at pair time: install and pair can land in the same session.
    // DEBT-051: every reqwest blocking client is created and dropped INSIDE a blocking
    // closure — one created on the tokio thread panics that thread on drop, after the
    // answer, and the invoke's response is lost (observed live 2026-11-29: pair and status
    // both hung with no reply and the status card never filled).
    let root = resolve_deploy_root(st.deploy_root.lock().expect("state lock").clone());
    let paths = install::InstallPaths {
        deploy_root: root,
        port: install::DEFAULT_PORT,
    };
    let tunnel_file = format!(r"{}\bridge\.bridge_tunnel", paths.deploy_root);
    let derived = blocking(
        move || -> Result<commands::pair::DerivedPairInputs, Failure> {
            // The tunnel needs a beat after a restart: cloudflared reports its URL to .bridge_tunnel
            // seconds in, and a Pair clicked inside that window failed on timing alone (owner hit,
            // 2026-11-29). Bounded wait for the URL; once the deadline passes the refusal stands and
            // names step 3.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            loop {
                let waiting = commands::pair::tunnel_url(&RealFs, &tunnel_file).is_none();
                let out = commands::derive_pair_inputs(&RealFs, &paths, &tunnel_file);
                if out.is_ok() || !waiting || std::time::Instant::now() >= deadline {
                    return out;
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        },
    )
    .await?;
    let hub = derived.hub.clone();
    let label = derived.label.clone();
    let bridge_url = derived.bridge_url.clone();
    let send_token = derived.token.clone();
    let out = blocking(move || {
        let http = http::Real::new().map_err(Failure::Transport)?;
        commands::pair(&http, &hub, &label, &bridge_url, &send_token, &code)
    })
    .await?;
    let origin = status::normalized_hub(&derived.hub)?;
    {
        let mut paired = st.paired.lock().expect("state lock");
        *paired = Some(PairedState {
            hub_url: origin.clone(),
            id: out.bridge.id.clone(),
            revoke_code: out.bridge.revoke_code.clone(),
            label: out.bridge.label.clone(),
        });
    }
    *st.bridge_token.lock().expect("state lock") = Some(derived.token);
    // The bridge must learn its identity to announce it (10-03): BRIDGE_ID plus the hub origin the
    // pair actually used go into the env file the bridge reads, then the VTVBridge task restarts so
    // the running bridge picks both up and announces itself.
    let id = out.bridge.id.clone();
    let hub_for_env = origin.clone();
    let root = st
        .deploy_root
        .lock()
        .expect("state lock")
        .clone()
        .unwrap_or_else(|| install::InstallPaths::default().deploy_root);
    blocking(move || -> Result<(), Failure> {
        let paths = install::InstallPaths {
            deploy_root: root,
            port: install::DEFAULT_PORT,
        };
        let env_path = paths.env_file();
        let existing = RealFs.read(&env_path).ok_or_else(|| {
            Failure::File(format!(
                "{env_path} does not exist; run Install or repair first, then pair again"
            ))
        })?;
        let updated = install::upsert_env_value(&existing, "BRIDGE_ID", &id);
        let updated = install::upsert_env_value(&updated, "HUB_ORIGIN", &hub_for_env);
        RealFs.write(&env_path, &updated)?;
        Ok(())
    })
    .await?;
    blocking(move || {
        commands::control(
            &Real,
            SvcName::Bridge,
            SvcAction::Restart,
            SvcName::Bridge.image(),
        )
    })
    .await?;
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

/// Saves a verified MCP token into `bridge.env` without a full install (09-07, owner ask: "after
/// check success it will be saved; stop and restart the app will auto restore and re-check").
/// Idempotent: when the file already holds this exact value nothing is written and the bridge is
/// not restarted. Only the one key moves — every other line stays byte-identical (AC-5's
/// no-overwrite, narrowed). The panel calls this only after a green token probe.
#[tauri::command]
pub async fn save_mcp_token(st: tauri::State<'_, AppState>, token: String) -> CmdResult<String> {
    // The value lands in bridge.env as one line: control characters are refused here — a newline
    // would inject extra env lines past the ACL's one-key write (the UNIFY security review).
    let trimmed =
        install::sanitize_env_value(&token).map_err(|e| CommandError::new(e.to_string(), None))?;
    if trimmed.is_empty() {
        return Err(CommandError::new(
            "the token is empty",
            Some("Paste the current key from MT5: Tools > Options > MCP."),
        ));
    }
    let root = resolve_deploy_root(st.deploy_root.lock().expect("state lock").clone());
    let saved = blocking(move || -> Result<bool, Failure> {
        let paths = install::InstallPaths {
            deploy_root: root,
            port: install::DEFAULT_PORT,
        };
        let env_path = paths.env_file();
        let existing = RealFs.read(&env_path).ok_or_else(|| {
            Failure::File(format!(
                "{env_path} does not exist; run Install or repair first"
            ))
        })?;
        let next = install::upsert_env_value(&existing, "MT5_MCP_TOKEN", &trimmed);
        if next == existing {
            return Ok(false);
        }
        RealFs.write(&env_path, &format!("{}\n", next.trim_end_matches('\n')))?;
        Ok(true)
    })
    .await?;
    if saved {
        // The running bridge reads its env at boot: restart so the new token is in force.
        blocking(move || {
            commands::control(
                &Real,
                SvcName::Bridge,
                SvcAction::Restart,
                SvcName::Bridge.image(),
            )
        })
        .await?;
    }
    Ok(if saved { "saved" } else { "unchanged" }.to_string())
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
    hub_url: Option<String>,
    mcp_token: Option<String>,
    mcp_url: Option<String>,
) -> CmdResult<InstallOutcome> {
    // A sync command: it runs on Tauri's command thread, not a tokio worker, so the
    // blocking client's drop cannot hit the DEBT-051 panic there.
    let http = real_http()?;
    let paths = InstallPaths {
        deploy_root: resolve_deploy_root(deploy_root),
        port: install::DEFAULT_PORT,
    };
    // The hub origin the bridge announces to: the panel's one hub field. A malformed origin is
    // refused before any write (ensure_env validates it exactly the same way).
    let hub = hub_url
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty());
    if let Some(h) = &hub {
        status::normalized_hub(h)?;
    }
    let mcp = mcp_token.filter(|t| !t.trim().is_empty()).map(Secret::new);
    // Reset the snapshot so a second run cannot show the previous run's last step.
    if let Ok(mut slot) = st.progress.lock() {
        *slot = Progress::at(0, "starting", "preparing");
    }
    // Pair needs to find bridge.env after this run: remember the root.
    *st.deploy_root.lock().expect("state lock") = Some(paths.deploy_root.clone());
    let sink = StateProgress(st.progress.clone());
    let out = install::install_stack_reporting(
        &Real,
        &RealFs,
        &http,
        &RealDelay,
        &paths,
        mcp.as_ref(),
        mcp_url.as_deref(),
        hub.as_deref(),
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
    // The bridge's own tunnel state file (10-02): `.bridge_tunnel` beside the bridge exe, i.e. the
    // deploy root's bridge\ directory. Absent = the bridge-idle state, never an error toast (AC-5).
    let root = st
        .deploy_root
        .lock()
        .expect("state lock")
        .clone()
        .unwrap_or_else(|| install::InstallPaths::default().deploy_root);
    let tunnel_file = format!(r"{}\bridge\.bridge_tunnel", root);
    let report = blocking(move || {
        // DEBT-051: the client lives and dies on this blocking thread, never the runtime's.
        let http = http::Real::new().map_err(Failure::Transport)?;
        Ok(status::status(
            &http,
            &Real,
            &RealFs,
            Some(&tunnel_file),
            &endpoints,
            &token,
        ))
    })
    .await?;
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
    let hub = hub_url
        .filter(|h| !h.trim().is_empty())
        .unwrap_or(held.hub_url);
    let id = held.id;
    let code = held.revoke_code;
    blocking(move || {
        let http = http::Real::new().map_err(Failure::Transport)?;
        commands::revoke(&http, &hub, &id, &code)
    })
    .await?;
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
    // The webview's message is free text: scrub before it reaches Rustrak
    // (DEBT-058), after the clip.
    let message = crate::view::scrub_event_text(&message);
    let stack = stack.as_deref().map(|s| clip(s, 4000));
    log::error!(
        "webview {kind}: {message}{}",
        stack
            .as_deref()
            .map(|s| format!("\n{s}"))
            .unwrap_or_default()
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

// ------------------------------------------------------------- pairing callback (10-03)

/// The running binary's version: the panel paints this over the static build-time line so a
/// just-updated app never shows the previous release's number.
#[tauri::command]
pub fn app_version() -> CmdResult<String> {
    Ok(env!("CARGO_PKG_VERSION").to_string())
}

// ------------------------------------------------------------- branding (09-07, owner ask)

/// The display name and logos as data URLs. The config file is read once at startup; this hands
/// the panel its bytes without giving the webview any file path (AC-2).
#[tauri::command]
pub fn branding(v: tauri::State<'_, crate::branding::Branding>) -> crate::branding::BrandingView {
    v.view()
}

/// What the last install left behind, restored at startup (the owner's upgrade complaint: after
/// every update the panel came up blank and read as if the MCP token were owed again).
///
/// The MCP TOKEN NEVER CROSSES THIS BOUNDARY: the summary carries only its PRESENCE, the address
/// and token verdicts come from a probe this command runs itself with the file's own token (the
/// same two dots `check_mcp` paints, sourced from disk instead of the form). It also arms the
/// session with the stored deploy root and BRIDGE_TOKEN, so status and pair work after a restart
/// without a fresh install first. No env file = `installed: false` — a fresh host, and the panel
/// legitimately asks for everything.
#[tauri::command]
pub fn installed_config(st: tauri::State<'_, AppState>) -> CmdResult<InstalledView> {
    // The root the app serves is the root the VTVBridge task actually runs from when one exists;
    // the compiled default is the last resort. Armed here so pair and install agree with this read.
    let root = resolve_deploy_root(None);
    *st.deploy_root.lock().expect("state lock") = Some(root.clone());
    let paths = install::InstallPaths {
        deploy_root: root,
        port: install::DEFAULT_PORT,
    };
    let Some(s) = install::installed_summary(&RealFs, &paths) else {
        return Ok(InstalledView {
            installed: false,
            mcp_url: None,
            mcp_token_present: false,
            mcp_token: None,
            url_ok: None,
            url_detail: String::new(),
            token_ok: None,
            token_detail: String::new(),
            hub_origin: None,
            bridge_id: None,
        });
    };
    // Arm the session before anything can fail: status and pair use the root and the token.
    *st.deploy_root.lock().expect("state lock") = Some(s.deploy_root.clone());
    if let Some(tok) = &s.bridge_token {
        *st.bridge_token.lock().expect("state lock") = Some(tok.clone());
    }
    let http = real_http()?;
    // The stored address was normalized at write time; a malformed survivor (hand-edited file)
    // is refused with its cause rather than silently probed at the default.
    let mcp_addr = install::normalize_mcp_url(s.mcp_url.as_deref())?;
    let (url_ok, url_detail) = match install::probe_mcp(&http, &mcp_addr) {
        Ok(detail) => (
            Some(true),
            format!("Port and path are reachable ({detail})."),
        ),
        Err(why) => (Some(false), why),
    };
    let (token_ok, token_detail) = if !s.mcp_token_present {
        (
            None,
            "No token stored yet — paste it from MT5: Tools > Options > MCP.".to_string(),
        )
    } else if url_ok != Some(true) {
        (None, "Skipped: the address is not answering.".to_string())
    } else {
        let tok = s
            .bridge_token
            .clone()
            .unwrap_or_else(|| Secret::new(String::new()));
        match install::probe_token(&http, &mcp_addr, &tok) {
            Ok(status) => (
                Some(true),
                format!("The terminal accepted the stored token (answered {status})."),
            ),
            Err(install::TokenProbe::NoToken) => (
                None,
                "No token stored yet — paste it from MT5: Tools > Options > MCP.".to_string(),
            ),
            Err(install::TokenProbe::Refused(why)) => (Some(false), why),
            Err(install::TokenProbe::Unreachable(why)) => (Some(false), why),
        }
    };
    Ok(InstalledView {
        installed: true,
        mcp_url: Some(mcp_addr),
        mcp_token_present: s.mcp_token_present,
        mcp_token: s.mcp_token.as_ref().map(|t| t.expose().to_string()),
        url_ok,
        url_detail,
        token_ok,
        token_detail,
        hub_origin: s.hub_origin,
        bridge_id: s.bridge_id,
    })
}

/// The view the panel reads on load. The MCP token's VALUE rides here by owner decision
/// (2026-11-29: "anything user config must save and restore in later open") — the field fills
/// from bridge.env exactly like the address does. It crosses IPC in memory only: nothing the
/// panel does writes it back to disk (the file it came from stays the source of truth), and the
/// revoke code still never leaves its Mutex (AC-3).
#[derive(serde::Serialize)]
pub struct InstalledView {
    pub installed: bool,
    pub mcp_url: Option<String>,
    pub mcp_token_present: bool,
    pub mcp_token: Option<String>,
    pub url_ok: Option<bool>,
    pub url_detail: String,
    pub token_ok: Option<bool>,
    pub token_detail: String,
    pub hub_origin: Option<String>,
    pub bridge_id: Option<String>,
}

// ------------------------------------------------------------- bug report (0.3.16)

/// The facts a bug report carries, gathered from the session state. The struct IS the redaction
/// guarantee: there is no field a secret could ride in — the stored bridge token and the revoke
/// code are never read out of their Mutexes, only counted.
struct BugFacts {
    paired_label: Option<String>,
    paired_id: Option<String>,
    paired_hub: Option<String>,
    bridge_token_stored: bool,
    last_step: Option<String>,
}

/// Assembles the report: a FIXED message, so every operator report groups into one Rustrak issue
/// instead of scattering a free-text description across the issue stream, with the description and
/// the panel's painted status as extras. Both free-text fields are clipped HERE, the one place a
/// reader can see the bounds. The level is Error deliberately: Rustrak's issue stream groups error
/// occurrences, and an Info event would ingest without ever forming an issue the agent could read.
fn bug_report_event(
    facts: &BugFacts,
    description: &str,
    status_json: &str,
) -> (String, serde_json::Map<String, serde_json::Value>) {
    use crate::view::scrub_event_text;
    let clip = |s: &str, max: usize| -> String { s.trim().chars().take(max).collect() };
    let mut extras = serde_json::Map::new();
    // The free-text fields are operator-supplied: scrub before they cross the
    // wire (DEBT-058), then clip.
    extras.insert(
        "description".into(),
        serde_json::Value::String(clip(&scrub_event_text(description), 1000)),
    );
    extras.insert(
        "panel_status".into(),
        serde_json::Value::String(clip(&scrub_event_text(status_json), 4000)),
    );
    if let Some(label) = &facts.paired_label {
        extras.insert(
            "pair_label".into(),
            serde_json::Value::String(label.clone()),
        );
    }
    if let Some(id) = &facts.paired_id {
        extras.insert("pair_id".into(), serde_json::Value::String(id.clone()));
    }
    if let Some(hub) = &facts.paired_hub {
        extras.insert("pair_hub".into(), serde_json::Value::String(hub.clone()));
    }
    extras.insert(
        "bridge_token_stored".into(),
        serde_json::Value::Bool(facts.bridge_token_stored),
    );
    if let Some(step) = &facts.last_step {
        extras.insert(
            "last_install_step".into(),
            serde_json::Value::String(step.clone()),
        );
    }
    ("operator bug report".to_string(), extras)
}

/// The panel's Bug-report button: one event to Rustrak carrying what the panel knows, so the
/// maintainer reads the operator's state without any secret crossing the wire. `status_json` is
/// the status card's own last JSON — what the operator was looking at when they pressed.
#[tauri::command]
pub fn bug_report(
    st: tauri::State<'_, AppState>,
    description: Option<String>,
    status_json: Option<String>,
) -> CmdResult<String> {
    let facts = {
        let paired = st.paired.lock().expect("state lock");
        let token = st.bridge_token.lock().expect("state lock");
        let progress = st.progress.lock().expect("state lock");
        BugFacts {
            paired_label: paired.as_ref().map(|p| p.label.clone()),
            paired_id: paired.as_ref().map(|p| p.id.clone()),
            paired_hub: paired.as_ref().map(|p| p.hub_url.clone()),
            bridge_token_stored: token.is_some(),
            last_step: if progress.index > 0 || progress.done {
                Some(format!(
                    "step {} of {}: {}{}",
                    progress.index,
                    progress.total,
                    progress.label,
                    if progress.detail.is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", progress.detail)
                    }
                ))
            } else {
                None
            },
        }
    };
    let (message, extras) = bug_report_event(
        &facts,
        description.as_deref().unwrap_or(""),
        status_json.as_deref().unwrap_or(""),
    );
    log::info!(
        "bug report filed (description {} chars, status {} chars)",
        description
            .as_deref()
            .map(|d| d.trim().chars().count())
            .unwrap_or(0),
        status_json
            .as_deref()
            .map(|s| s.chars().count())
            .unwrap_or(0)
    );
    let id = sentry::with_scope(
        |scope| {
            scope.set_tag("source", "bug-report");
            scope.set_tag("event_kind", "operator");
            for (k, v) in &extras {
                scope.set_extra(k, v.clone());
            }
        },
        || sentry::capture_message(&message, sentry::Level::Error),
    );
    if id.is_nil() {
        return Err(CommandError::new(
            "the report could not be sent: the reporter is not configured",
            None,
        ));
    }
    let s = id.simple().to_string();
    Ok(format!("Sent (ref {})", &s[..8]))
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

// The updater split (09-07 Task 1b): a check that finds an update downloads it automatically;
// only the restart waits for the operator's click. Three commands replace the old
// install-and-relaunch one — the download (progress polled), the progress read, and the
// click-gated apply.

/// Download the found update and stage its verified bytes for apply_update. Progress lands in
/// AppState for the panel's poller — the webview has no event bus (AC-2), so push is not
/// available. The returned view is the panel's "download complete" signal.
#[tauri::command]
pub async fn download_update(
    app: tauri::AppHandle,
    st: tauri::State<'_, AppState>,
) -> CmdResult<UpdateView> {
    use tauri_plugin_updater::UpdaterExt;
    fn cause(e: impl std::fmt::Display) -> CommandError {
        CommandError::new(e.to_string(), None)
    }
    let updater = app.updater().map_err(cause)?;
    let update = match updater.check().await.map_err(cause)? {
        None => {
            return Err(CommandError::new(
                "no update is available",
                Some("The panel downloads only after a check has found one."),
            ))
        }
        Some(u) => u,
    };
    let view = UpdateView {
        current: update.current_version.clone(),
        version: update.version.clone(),
        notes: update.body.clone().unwrap_or_default(),
    };
    // Reset the snapshot before the stream starts; the callbacks own it while it runs.
    *st.update_progress.lock().expect("state lock") = UpdateDl::default();
    let progress = st.update_progress.clone();
    let bytes = update
        .download(
            move |chunk: usize, total: Option<u64>| {
                if let Ok(mut p) = progress.lock() {
                    p.downloaded += chunk as u64;
                    if total.is_some() {
                        p.total = total;
                    }
                }
            },
            || {},
        )
        .await
        .map_err(cause)?;
    // download() verified the bytes against the manifest's signature; install re-verifies on
    // use (the plugin's own guard). The payload sits in memory only until the click spends it.
    *st.update.lock().expect("state lock") = Some(UpdateHeld { update, bytes });
    Ok(view)
}

/// The download's progress snapshot (the panel's poller pulls it; no event bus, AC-2).
#[tauri::command]
pub fn update_progress(st: tauri::State<'_, AppState>) -> UpdateDl {
    st.update_progress
        .lock()
        .map(|p| p.clone())
        .unwrap_or_default()
}

/// Install the staged update. Click-gated on purpose (owner decision 2026-11-29: no
/// auto-restart). On Windows the plugin launches the installer and exits the process, so the
/// success path never returns; elsewhere the restart below diverges the same way.
#[tauri::command]
pub async fn apply_update(app: tauri::AppHandle, st: tauri::State<'_, AppState>) -> CmdResult<()> {
    let held = st
        .update
        .lock()
        .expect("state lock")
        .take()
        .ok_or_else(|| {
            CommandError::new(
                "no downloaded update is staged",
                Some("The panel stages one automatically when a check finds an update."),
            )
        })?;
    // install() is synchronous (it launches the NSIS updater); a worker keeps the runtime thread
    // free for the duration. Two fallibles join here: the worker (join error) and the install
    // inside it — the outer ? unwraps the join, the second consumes the install's own Result.
    let installed = tauri::async_runtime::spawn_blocking(move || {
        held.update
            .install(&held.bytes)
            .map_err(|e| CommandError::new(e.to_string(), None))
    })
    .await
    .map_err(|e| CommandError::new(format!("the installer worker died: {e}"), None))?;
    installed?;
    // Relaunch is tauri core (AppHandle::restart, diverges): unreachable when install returned.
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
        // pairing and the schtasks calls. A second launch may carry the callback link (Windows
        // hands a deeplink to the new argv); its code parks in the pending slot, then the window
        // the link arrived for is focused.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // A second launch surfaces the first window even when close-to-tray has hidden it.
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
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
            download_update,
            update_progress,
            apply_update,
            report_event,
            app_version,
            branding,
            save_mcp_token,
            installed_config,
            bug_report
        ])
        .setup(|app| {
            // Managed here (not passed to a window builder): a `State<'_, T>` resolves only against
            // the app's managed store, and an unmanaged state fails every call (crates/desktop's
            // lib.rs:44 records the same trap found live in 06-01).
            app.manage(AppState::default());

            // Branding (name + logos) is config-driven (owner ask 2026-11-29): every key falls
            // back to its built-in default, so a missing or broken config degrades to the shipped
            // branding. Managed once; the window title, the tray and the `branding` command read it.
            let branding = crate::branding::Branding::load();
            app.manage(branding.clone());

            // One local window, built in Rust: `frontendDist` is `ui/`, and a single window means
            // the capability's `windows: ["main"]` names everything there is.
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title(&branding.app_name)
            .inner_size(900.0, 760.0)
            .min_inner_size(560.0, 480.0)
            .visible(false)
            .build()?;

            // The tray owns the exit: closing the window hides it and the process stays resident.
            // Built Rust-side only — a conf `trayIcon` block would build a second, menu-less icon
            // beside this one (tauri-2.12.7/src/app.rs:2589 builds it verbatim from config).
            crate::tray::build(app.handle(), &branding)?;
            if let Some(win) = app.get_webview_window("main") {
                // Close-to-tray (owner ask 2026-11-29): CloseRequested hides, the tray's Quit is
                // the way out. The same shape crates/desktop/src/window.rs:70 ships.
                let hidden = win.clone();
                win.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = hidden.hide();
                    }
                });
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
    // The pairing surface's tests live in commands::pair (the slot and extract_callback left with
    // the callback-link flow, reverted 2026-11-29 to the typed-code pairing).
    use super::*;

    #[test]
    fn the_bug_report_carries_the_safe_facts_and_clips_the_free_text() {
        let facts = BugFacts {
            paired_label: Some("VPS Exness".into()),
            paired_id: Some("ab12cd34".into()),
            paired_hub: Some("https://vtradingview.com".into()),
            bridge_token_stored: true,
            last_step: Some("step 6 of 8: bridge.env".into()),
        };
        let long = "x".repeat(2000);
        let longer = "y".repeat(5000);
        let (message, extras) = bug_report_event(&facts, &long, &longer);
        // The fixed message is the grouping contract: one issue for every operator report.
        assert_eq!(message, "operator bug report");
        let text = |k: &str| extras.get(k).and_then(|v| v.as_str());
        assert_eq!(text("description").map(|s| s.chars().count()), Some(1000));
        assert_eq!(text("panel_status").map(|s| s.chars().count()), Some(4000));
        assert_eq!(text("pair_label"), Some("VPS Exness"));
        assert_eq!(text("pair_id"), Some("ab12cd34"));
        assert_eq!(text("pair_hub"), Some("https://vtradingview.com"));
        assert_eq!(
            extras.get("bridge_token_stored"),
            Some(&serde_json::Value::Bool(true))
        );
        assert_eq!(text("last_install_step"), Some("step 6 of 8: bridge.env"));
    }

    #[test]
    fn an_empty_session_reports_nothing_it_does_not_know() {
        // Unknown facts are OMITTED, not empty strings: a reader must be able to tell "not paired"
        // from "paired with a blank label".
        let facts = BugFacts {
            paired_label: None,
            paired_id: None,
            paired_hub: None,
            bridge_token_stored: false,
            last_step: None,
        };
        let (message, extras) = bug_report_event(&facts, "chart is blank", "");
        assert_eq!(message, "operator bug report");
        assert!(!extras.contains_key("pair_label"));
        assert!(!extras.contains_key("pair_id"));
        assert!(!extras.contains_key("pair_hub"));
        assert!(!extras.contains_key("last_install_step"));
        assert_eq!(
            extras.get("bridge_token_stored"),
            Some(&serde_json::Value::Bool(false))
        );
        let text = |k: &str| extras.get(k).and_then(|v| v.as_str());
        assert_eq!(text("description"), Some("chart is blank"));
        assert_eq!(text("panel_status"), Some(""));
    }
}
