//! `install`: install or repair the whole host stack, idempotently.
//!
//! The sequence is the host's measured steps, restated in argv (this module does not invent an
//! order):
//!
//! 1. the bridge binary: bundled with this app (a Tauri resource) and copied into the deploy root,
//!    so manager and bridge versions always move together; a dev build without the resource
//!    falls back to the release zip on the self-hosted registry
//! 2. cloudflared: fetched from the registry's pinned 2026.11.2 URL into the deploy root and
//!    verified by running `cloudflared --version` — Cloudflare publishes no checksum for the bare
//!    exe, so the binary's own version answer is the integrity check. The manager does NOT run it:
//!    the bridge spawns its own cloudflared child (10-02)
//! 3. `bridge.env`: written once. An existing `BRIDGE_TOKEN` is **kept** — regenerating it would
//!    silently orphan every hub registration that holds the old one (AC-5). Configuration lines
//!    are refreshed: `MT5_MCP_URL`, plus the two keys the bridge's side bands read
//!    (`CLOUDFLARED_EXE`, `HUB_ORIGIN`)
//! 4. the legacy `VTVTunnel` task deleted (the named tunnel retired in 10-02; a repair on a
//!    v0.3.5-era host must not leave it registered)
//! 5. the `vtradingview-manager://` scheme registered (HKCU `reg add`s), so a Settings callback
//!    link opens this app
//! 6. the `VTVBridge` task registered ONSTART with restart-on-failure
//! 7. start it and poll `/health` with one bounded deadline
//! 8. the terminal's MCP endpoint and token probed
//!
//! Decision 4 of the phase architecture: install and repair are the same path, so a half-broken
//! host is repaired by running this again.
//!
//! What this module will not do: own a tunnel. It installs cloudflared, points `CLOUDFLARED_EXE`
//! at it, and lets the bridge supervise the quick tunnel and announce itself (10-02's surface;
//! this module only writes the env keys that side band reads).

use std::time::Duration;

use crate::http::Http;
use crate::runner::{CmdResult, CommandRunner, Fs};
use crate::secret::Secret;

use super::status::HealthAnswer;
use super::Failure;

/// The scheduled task the pre-10-03 manager registered for its own named tunnel. Install no longer
/// creates it, and a repair deletes it (the bridge runs its own cloudflared child now).
pub const LEGACY_TUNNEL_TASK: &str = "VTVTunnel";
/// The host installer's bridge port (`bridge/host-install.ps1:83`).
pub const DEFAULT_PORT: u16 = 8797;
/// How long the post-install /health poll waits: 15 tries, one second apart (host-install.ps1:129).
pub const HEALTH_ATTEMPTS: u32 = 15;
/// The MCP probe's own deadline. Short on purpose: a terminal that is up answers the handshake in
/// milliseconds, and a dead port should not stall the install panel.
pub const MCP_PROBE_TIMEOUT_S: u64 = 5;

/// Where everything lives. Defaults match the host installer's layout
/// (`C:\Users\Administrator\project\vtradingview`), and the UI may override the root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallPaths {
    pub deploy_root: String,
    pub port: u16,
}

impl Default for InstallPaths {
    fn default() -> Self {
        Self {
            deploy_root: r"C:\Users\Administrator\project\vtradingview".to_string(),
            port: DEFAULT_PORT,
        }
    }
}

impl InstallPaths {
    pub fn bridge_dir(&self) -> String {
        format!(r"{}\bridge", self.deploy_root)
    }

    pub fn env_file(&self) -> String {
        format!(r"{}\bridge.env", self.bridge_dir())
    }

    pub fn log_dir(&self) -> String {
        format!(r"{}\logs", self.deploy_root)
    }

    /// The cloudflared exe install puts in the deploy root — the path `CLOUDFLARED_EXE` names, so
    /// the bridge's side band spawns exactly the binary this app verified.
    ///
    /// FORWARD slashes, deliberately: the value lands in `bridge.env`, which the bridge reads with
    /// dotenvy, and an unquoted backslash path (`C:\Users\...`) is an escape sequence to dotenvy's
    /// parser — the line fails to parse and every key AFTER it is silently lost (measured live
    /// 2026-11-29: the host's bridge logged "tunnel idle: CLOUDFLARED_EXE is unset" with the key
    /// present in the file; with `C:/...` the tunnel comes up on the first spawn). Windows accepts
    /// forward-slash paths everywhere this value is consumed.
    pub fn cloudflared_exe(&self) -> String {
        format!(r"{}\cloudflared\cloudflared.exe", self.deploy_root).replace('\\', "/")
    }

    /// Where the bridge binary looks for its env: beside its own exe, with no argument to redirect it
    /// (`crates/mt5-bridge/src/main.rs:141`, `dotenvy::from_path(dir.join("bridge.env"))`).
    ///
    /// Derived from the path `mise which mt5-bridge` printed, so a mise layout change moves this
    /// with it. An empty exe path is a programming error upstream, not a valid root.
    pub fn env_beside_exe(&self, bridge_exe: &str) -> String {
        let dir = bridge_exe
            .rfind(['\\', '/'])
            .map(|i| &bridge_exe[..i])
            .unwrap_or("");
        if dir.is_empty() {
            self.env_file()
        } else {
            format!(r"{dir}\bridge.env")
        }
    }
}

/// The per-step truth: what happened, so the panel shows a list rather than one green tick.
///
/// Serialised for the IPC boundary: `manager.js` renders one line per step, and `Skipped` carries the
/// reason a step did not run (AC-5's "names the cause").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum StepOutcome {
    /// Done for the first time.
    Installed,
    /// Already there; nothing changed.
    Kept,
    /// Present and updated in place.
    Updated,
    /// Deliberately not run, with the reason.
    Skipped(String),
    /// A measurement, not an action: the step ran and this is what it observed. Distinct from
    /// `Skipped` because the panel must not paint a reachable endpoint as a warning, and distinct
    /// from `Installed` because nothing was installed.
    Observed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Step {
    pub name: &'static str,
    pub outcome: StepOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct InstallOutcome {
    pub steps: Vec<Step>,
    pub bridge_exe: String,
    pub tunnel_exe: String,
    pub health: Option<HealthAnswer>,
}

/// What the panel can show while an install runs.
///
/// This exists because the webview is NOT allowed an event bus (AC-2 forbids `core:event:*`), so the
/// backend cannot push progress into it. The UI polls this snapshot instead: the install writes it as
/// it goes and `install_progress` reads it. One mutex, no new permission class, and no second channel
/// that could carry a secret — every field is a count or text that is already shown at the end.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Progress {
    /// 1-based index of the step now running.
    pub index: u32,
    pub total: u32,
    /// The step's name, the same string the finished list uses.
    pub label: String,
    /// The artifact or command detail for this step: for a mise step, the tool and the line mise
    /// printed about the file it fetched. Empty when the label is all there is to say.
    pub detail: String,
    /// `true` once the run has finished, so a poller knows to stop.
    pub done: bool,
}

/// How many steps a full pass reports. Kept beside the sequence so adding a step cannot silently
/// leave the bar short of 100%.
pub const STEPS: u32 = 8;

impl Progress {
    pub fn at(index: u32, label: &str, detail: &str) -> Self {
        Self {
            index,
            total: STEPS,
            label: label.to_string(),
            detail: detail.to_string(),
            done: false,
        }
    }

    pub fn finished(total: u32) -> Self {
        Self {
            index: total,
            total,
            label: "Finished".to_string(),
            detail: String::new(),
            done: true,
        }
    }

    /// A finished snapshot whose label carries the reason, for a run that stopped early.
    pub fn with_label(mut self, label: &str) -> Self {
        self.label = label.to_string();
        self.done = true;
        self
    }
}

/// The reporter an install calls as it moves. A no-op implementation keeps every existing test and
/// every non-GUI caller source-compatible.
pub trait ProgressSink {
    fn report(&self, p: Progress);
}

/// Discards progress: what a test or a scripted caller uses.
pub struct NoProgress;
impl ProgressSink for NoProgress {
    fn report(&self, _p: Progress) {}
}

/// The line mise printed about what it fetched, for the progress detail.
///
/// mise names the asset and prints where it went; that is the honest answer to "which file". When it
/// printed nothing (a cached hit, or a terse build) the detail falls back to the label rather than
/// inventing a filename the app cannot know.
pub fn download_detail(label: &str, res: &CmdResult) -> String {
    let line = res
        .stdout
        .lines()
        .rev()
        .chain(res.stderr.lines().rev())
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("mise "));
    match line {
        Some(l) => format!("{label} — {l}"),
        None => format!("{label} — already present, nothing to download"),
    }
}

/// Sleeping, so the bounded /health poll is testable without taking 15 real seconds.
pub trait Delay {
    fn sleep(&self, d: Duration);
}

pub struct RealDelay;

impl Delay for RealDelay {
    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

#[derive(Default)]
pub struct FakeDelay {
    pub slept: std::sync::Mutex<Vec<Duration>>,
}

impl Delay for FakeDelay {
    fn sleep(&self, d: Duration) {
        self.slept.lock().expect("fake delay").push(d);
    }
}

/// Reads `KEY=value` pairs out of an env file, ignoring comments and blanks.
pub fn parse_env(contents: &str) -> Vec<(String, String)> {
    contents
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (k, v) = line.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

fn env_value(contents: &str, key: &str) -> Option<String> {
    parse_env(contents)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// `deploy_root` reaches two dangerous places: the `/TR` quoted string of both scheduled tasks and
/// the file paths written. Both are local-only surfaces (the webview is the app's own page), but a
/// root containing a quote or a shell metacharacter would break out of the /TR quoting, so it is
/// refused here instead of escaped everywhere downstream.
pub fn validate_deploy_root(root: &str) -> Result<(), Failure> {
    if root.trim().is_empty() {
        return Err(Failure::Input("the deploy root is empty".to_string()));
    }
    let bad: Vec<char> = root
        .chars()
        .filter(|c| {
            matches!(c, '"' | '\'' | '|' | '&' | '<' | '>' | '^' | '%' | '!') || (*c as u32) < 32
        })
        .collect();
    if !bad.is_empty() {
        return Err(Failure::Input(format!(
            "the deploy root must not contain {}",
            bad.iter()
                .map(|c| format!("'{c}'"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    Ok(())
}

/// The terminal's MCP endpoint when the operator names none. Kept identical to
/// `crates/mt5-bridge/src/main.rs:75` and the retired oracle's default, so "unset" means the same
/// address on both sides of the pipe.
pub const DEFAULT_MCP_URL: &str = "http://127.0.0.1:22346/mcp";

/// The hub the bridge announces to when the operator names none. The panel carries no hub field
/// (the code-only pair form, 09-05), so `None` used to mean "leave the key out" — and an env
/// predating the key could then never gain it: pair refuses until install lands it, and install
/// landed nothing (the owner's deadlock, measured live 2026-11-29). Same rule as
/// `DEFAULT_MCP_URL`: unset means the compiled default.
pub const DEFAULT_HUB_ORIGIN: &str = "https://vtradingview.com";

/// Writes `bridge.env`, keeping any token already there. Returns the outcome and the token that is
/// now in force, so the caller can poll /health with the same value the bridge will read.
///
/// This is AC-5's "no overwrite": the existing file is the source of truth for its own secrets.
/// Only the CONFIGURATION lines are refreshed — `MT5_MCP_URL` when the operator names one, plus
/// the two keys the bridge's side bands read (`CLOUDFLARED_EXE`, `HUB_ORIGIN`) — and only a real
/// change rewrites the file.
///
/// `mcp_url` is written explicitly even when it equals the compiled default: an operator with a
/// non-standard port needs the file to say so, and a file that states its address can be diffed
/// against `Tools > Options > MCP` instead of requiring the reader to know the default.
pub fn ensure_env<F: Fs>(
    fs: &F,
    paths: &InstallPaths,
    mcp_token: Option<&Secret>,
    mcp_url: Option<&str>,
    hub_origin: Option<&str>,
) -> Result<(StepOutcome, Secret), Failure> {
    let url = normalize_mcp_url(mcp_url)?;
    let cloudflared_exe = paths.cloudflared_exe();
    // The hub origin is configuration, but a malformed one is refused before any write: the bridge
    // would announce to whatever the file says, so install validates it exactly like pair does.
    let hub = match hub_origin.map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => Some(super::pair::hub_origin(h)?),
        // Unset means the compiled default, not "leave the key out": every install and repair
        // must land HUB_ORIGIN, or an env predating the key deadlocks pair (see the const).
        None => Some(DEFAULT_HUB_ORIGIN.to_string()),
    };
    let path = paths.env_file();
    if let Some(existing) = fs.read(&path) {
        let token = env_value(&existing, "BRIDGE_TOKEN").ok_or_else(|| {
            Failure::File(format!(
                "{path} exists but has no BRIDGE_TOKEN; fix or delete it, then install again"
            ))
        })?;
        if env_value(&existing, "MT5_MCP_TOKEN").is_none() {
            return Err(Failure::File(format!(
                "{path} has no MT5_MCP_TOKEN (MT5: Tools > Options > MCP); add it, then install again"
            )));
        }
        // BRIDGE_TOKEN is kept, never regenerated: a registration elsewhere depends on this exact
        // value. The TERMINAL's token, though, can rotate (a terminal reinstall or an MCP addon
        // regeneration), and the operator typing a fresh one IS the signal to replace it — a
        // repair that ignored the typed token left "copy it again from MT5" with no effect (the
        // owner hit exactly that after an upgrade, 2026-11-29). Empty field = keep the stored one.
        let mut token_now = Secret::new(token);
        let mut rewrote = false;
        let mut next = existing.clone();
        if let Some(fresh) = mcp_token.filter(|t| !t.is_empty()) {
            if fresh.expose() != token_now.expose() {
                next = upsert_env_value(&next, "MT5_MCP_TOKEN", fresh.expose());
                token_now = fresh.clone();
                rewrote = true;
            }
        }
        // Configuration is refreshed, secrets are not. Unset MT5_MCP_URL leaves that line alone; the
        // two side-band keys are always refreshed, because a repair is how an upgrade lands them.
        if let Some(wanted) = mcp_url.map(str::trim).filter(|u| !u.is_empty()) {
            let wanted = normalize_mcp_url(Some(wanted))?;
            next = upsert_env_value(&next, "MT5_MCP_URL", &wanted);
        }
        next = upsert_env_value(&next, "CLOUDFLARED_EXE", &cloudflared_exe);
        if let Some(h) = &hub {
            next = upsert_env_value(&next, "HUB_ORIGIN", h);
        }
        if next != existing {
            fs.write(&path, &format!("{}\n", next.trim_end_matches('\n')))?;
            rewrote = true;
        }
        // Updated (not Kept) when the file moved: the caller restarts the running bridge so it
        // re-reads what changed — schtasks /Run on a running task is a no-op.
        return Ok((
            if rewrote {
                StepOutcome::Updated
            } else {
                StepOutcome::Kept
            },
            token_now,
        ));
    }

    let mcp = mcp_token.ok_or_else(|| {
        Failure::Input(
            "the MT5 MCP token is required on the first install (MT5: Tools > Options > MCP)"
                .to_string(),
        )
    })?;
    if mcp.is_empty() {
        return Err(Failure::Input(
            "the MT5 MCP token is empty (MT5: Tools > Options > MCP)".to_string(),
        ));
    }
    let token = Secret::mint();
    let mut lines = vec![
        format!("BRIDGE_TOKEN={}", token.expose()),
        format!("MT5_MCP_TOKEN={}", mcp.expose()),
        format!("MT5_MCP_URL={url}"),
        "BRIDGE_BIND=127.0.0.1".to_string(),
        format!("BRIDGE_PORT={}", paths.port),
        // The side-band keys the bridge reads (10-02): where its cloudflared child lives and which
        // hub the announce POSTs to. Both optional for the bridge (absent = idle), written here
        // because install is the moment the paths and origin are known.
        format!("CLOUDFLARED_EXE={cloudflared_exe}"),
    ];
    if let Some(h) = &hub {
        lines.push(format!("HUB_ORIGIN={h}"));
    }
    let contents = format!("{}\n", lines.join("\n"));
    fs.write(&path, &contents)?;
    Ok((StepOutcome::Installed, token))
}

/// Replaces or appends one `KEY=value` line, preserving every other line in place. Returns the
/// contents unchanged (as a String with the same content) when the line already holds the value,
/// so a repair can decide whether the file changed at all — a repair that changes nothing must not
/// rewrite `bridge.env` (AC-5).
pub fn upsert_env_value(contents: &str, key: &str, value: &str) -> String {
    let needle = format!("{key}=");
    let mut replaced = false;
    let mut lines: Vec<String> = contents
        .lines()
        .map(|l| {
            if l.trim_start().starts_with(&needle) {
                replaced = true;
                format!("{key}={value}")
            } else {
                l.to_string()
            }
        })
        .collect();
    if !replaced {
        lines.push(format!("{key}={value}"));
    }
    let mut out = lines.join("\n");
    if contents.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// The `MT5_MCP_TOKEN` currently in `bridge.env`, for a check that runs after the write.
fn read_env_token<F: Fs>(fs: &F, paths: &InstallPaths) -> Option<Secret> {
    let body = fs.read(&paths.env_file())?;
    env_value(&body, "MT5_MCP_TOKEN").map(Secret::new)
}

/// Refuses control characters in a `bridge.env` VALUE: a newline would inject extra env lines —
/// `save_mcp_token` writes an operator-supplied string, and a hostile page could POST a
/// multi-line "token" to smuggle `HUB_ORIGIN=...` past the ACL's one-key write (the 09-07
/// UNIFY security review's finding, fixed before the loop closed). Returns the trimmed value.
pub fn sanitize_env_value(value: &str) -> Result<String, Failure> {
    let trimmed = value.trim();
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(Failure::Input(
            "the value contains control characters".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// The deploy root the VTVBridge task actually runs from, when the task exists: the task's /TR is
/// the bare bundled bridge exe (the installer's own shape, see `register_task`), so the exe's
/// directory is `<root>\bridge` and its parent is the root. An install whose root predates the
/// compiled default — the owner's host, 2026-11-29: the live task points at a non-default root
/// while the app guessed the default, so token reads came back stale, pair refused on a missing
/// HUB_ORIGIN, and the tunnel URL never appeared — is adopted instead of guessed. `None` when the
/// task is absent or its XML names no bridge path: the caller falls back to the default.
pub fn discover_deploy_root(runner: &impl CommandRunner) -> Option<String> {
    let res = runner.run(&crate::runner::CmdSpec::new(
        "schtasks",
        &["/Query", "/TN", "VTVBridge", "/XML"],
    ));
    if !res.ok() {
        return None;
    }
    let cmd = xml_tag(&res.stdout, "Command")?;
    let exe = cmd.trim().trim_matches('"');
    let idx = exe.rfind("\\bridge\\")?;
    let root = exe[..idx].to_string();
    validate_deploy_root(&root).ok()?;
    Some(root)
}

/// The first `<Tag>` element's text, verbatim. The task XML is machine-written and one action
/// wide; a full XML dependency would be a crate for one field.
fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].to_string())
}

/// What the last install left behind, for the panel's startup restore (the owner's 2026-11-29
/// report: after every upgrade the panel came up blank and read as if the MCP token were owed
/// again — `bridge.env` was never the problem, the in-memory state was). The token is carried
/// here for the caller's probe only and NEVER serialized: it does not cross the IPC boundary.
pub struct InstalledSummary {
    pub deploy_root: String,
    pub mcp_url: Option<String>,
    pub mcp_token_present: bool,
    /// The token's value (09-07, owner decision 2026-11-29: "anything user config must save and
    /// restore in later open" — the panel field fills from the file like the address does). For
    /// the view's serialization only; nothing writes it back to disk.
    pub mcp_token: Option<Secret>,
    pub hub_origin: Option<String>,
    pub bridge_id: Option<String>,
    pub bridge_token: Option<Secret>,
}

/// Reads the install's own `bridge.env` back. `None` when there is no file (a fresh host: the
/// panel legitimately asks for everything).
pub fn installed_summary<F: Fs>(fs: &F, paths: &InstallPaths) -> Option<InstalledSummary> {
    let body = fs.read(&paths.env_file())?;
    let get = |k: &str| env_value(&body, k);
    let mcp_token = get("MT5_MCP_TOKEN");
    Some(InstalledSummary {
        deploy_root: paths.deploy_root.clone(),
        mcp_url: get("MT5_MCP_URL"),
        mcp_token_present: mcp_token.as_ref().map(|t| !t.is_empty()).unwrap_or(false),
        mcp_token: mcp_token.filter(|t| !t.is_empty()).map(Secret::new),
        hub_origin: get("HUB_ORIGIN"),
        bridge_id: get("BRIDGE_ID"),
        bridge_token: get("BRIDGE_TOKEN").map(Secret::new),
    })
}

/// Validates an operator-supplied MCP address, defaulting when absent.
///
/// Loopback only, `http` only, `/mcp` path: the terminal binds `127.0.0.1` and serves a plain
/// endpoint, so anything else is a typo that would otherwise surface as a silent "cannot read bars"
/// hours later. The scheme is deliberately NOT https — this is a same-machine call, and the bridge's
/// own MCP client speaks plain HTTP to it.
pub fn normalize_mcp_url(raw: Option<&str>) -> Result<String, Failure> {
    let value = raw.map(str::trim).filter(|v| !v.is_empty());
    let Some(value) = value else {
        return Ok(DEFAULT_MCP_URL.to_string());
    };
    let parsed = url::Url::parse(value).map_err(|e| {
        Failure::Input(format!(
            "the MT5 MCP URL does not parse ({e}); it looks like http://127.0.0.1:22346/mcp"
        ))
    })?;
    if parsed.scheme() != "http" {
        return Err(Failure::Input(format!(
            "the MT5 MCP URL must be http:// (the terminal serves plain HTTP on loopback), not {}://",
            parsed.scheme()
        )));
    }
    let host = parsed.host_str().unwrap_or_default();
    if !matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1") {
        return Err(Failure::Input(format!(
            "the MT5 MCP URL must point at this machine (127.0.0.1/localhost), not {host}: the terminal binds loopback only"
        )));
    }
    // A trailing slash is the same endpoint (`/mcp/` and `/mcp` both reach the handler), so it is
    // normalized rather than refused — refusing it would fail an operator over a harmless keystroke.
    if parsed.path().trim_end_matches('/') != "/mcp" {
        return Err(Failure::Input(format!(
            "the MT5 MCP URL path must be /mcp, not {}",
            parsed.path()
        )));
    }
    if parsed.port().is_none() {
        return Err(Failure::Input(
            "the MT5 MCP URL needs an explicit port (22346 unless the terminal was changed)"
                .to_string(),
        ));
    }
    Ok(parsed.to_string().trim_end_matches('/').to_string())
}

/// Where the bundled bridge binary sits inside the installed app (tauri.conf.json's
/// `bundle.resources`). A dev build has no bundle, so the path only resolves in an installed app;
/// [`bridge_bytes`] falls back to the mirror when it is missing.
#[cfg(windows)]
const BRIDGE_RESOURCE: &str = "resources/mt5-bridge.exe";

/// The self-hosted static registry (registry.giaodich.online — /app/registry on the VPS, served
/// by caddy): the pinned cloudflared 2026.11.2 binary is mirrored there, so installs do not
/// depend on Cloudflare's GitHub. Pinned, not "latest": a scheduled task should survive a
/// cloudflared release the same way it survives everything else — until someone runs install
/// again. No checksum is published for the bare exe, so the caller verifies by running
/// `cloudflared --version`.
const CLOUDFLARED_URL: &str = "https://registry.giaodich.online/cloudflared-windows-amd64.exe";

/// The bridge binary's bytes: the bundled resource when the app was installed from an NSIS/zip
/// bundle, else the version's zip on the self-hosted registry (a dev build, which has no bundle
/// and a Rust toolchain to rebuild with anyway). The zip holds the exe at its root, so the
/// archive is the payload and the caller unzips.
fn bridge_bytes<H: Http>(http: &H, version: &str) -> Result<Vec<u8>, Failure> {
    if let Some(bytes) = bundled_bridge() {
        return Ok(bytes);
    }
    // The registry's per-app layout: bridge/<version>/<archive>, beside bridge/latest.json.
    let url = format!(
        "https://registry.giaodich.online/bridge/v{version}/mt5-bridge-v{version}-windows-x64.zip"
    );
    let zip = http.download(&url, Duration::from_secs(120)).map_err(|e| {
        Failure::Input(format!("the bridge release download failed: {}", e.cause()))
    })?;
    unzip_one_file(&zip, "mt5-bridge.exe")
        .map_err(|e| Failure::Input(format!("the bridge release zip could not be read: {e}")))
}

/// The bundled resource, when it exists (installed builds only). Tauri lays `bundle.resources`
/// out beside the exe, so the path is resolved from the running binary's own directory — the
/// app's cwd is wherever Windows launched it from, never a usable base.
#[cfg(windows)]
fn bundled_bridge() -> Option<Vec<u8>> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    std::fs::read(dir.join(BRIDGE_RESOURCE)).ok()
}

#[cfg(not(windows))]
fn bundled_bridge() -> Option<Vec<u8>> {
    None
}

/// The single file named `name` out of a zip archive, as bytes. The bridge release zip holds
/// exactly one file; anything else is a packaging error worth naming, not guessing around.
fn unzip_one_file(zip: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let reader = std::io::Cursor::new(zip);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| e.to_string())?;
    let mut matched = None;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        if file.name().ends_with(name) {
            if matched.is_some() {
                return Err(format!("the zip holds more than one {name}"));
            }
            let mut buf = Vec::with_capacity(file.size() as usize);
            std::io::copy(&mut file, &mut buf).map_err(|e| e.to_string())?;
            matched = Some(buf);
        }
    }
    matched.ok_or_else(|| format!("no {name} in the zip"))
}

/// cloudflared's bytes: one pinned Cloudflare release asset, downloaded anonymously. Cloudflare
/// publishes no checksum for the bare exe, so the caller verifies by running `cloudflared
/// --version` on the result — a truncated or HTML error page fails that loudly.
fn cloudflared_bytes<H: Http>(http: &H) -> Result<Vec<u8>, Failure> {
    http.download(CLOUDFLARED_URL, Duration::from_secs(300))
        .map_err(|e| Failure::Input(format!("the cloudflared download failed: {}", e.cause())))
}

/// Registers or updates one scheduled task.
///
/// `schtasks /Create /F` is the argv equivalent of `Set-ScheduledTask` vs `Register-ScheduledTask`:
/// `/F` silently overwrites, so one command serves both "absent" and "present". The distinction the
/// AC asks for is preserved in the *outcome* ([`StepOutcome::Installed`] vs `Updated`) and in the
/// query that decides it — what must not happen is a second registration, and `/F` cannot create one.
///
/// Restart-on-failure (AC-2) needs a second call: `schtasks /Create` has no flag for it — `RestartCount`
/// and `RestartInterval` live only in the task's XML/Settings, and `/Change` cannot set them either.
/// The constant PowerShell script below is the argv-only form (the S1 lesson): the task name is the
/// only variable and it travels in `VTV_TASK`, never concatenated into the script string.
fn register_task<R: CommandRunner>(
    runner: &R,
    existing: bool,
    name: &str,
    exe: &str,
    args: Option<&str>,
) -> Result<StepOutcome, Failure> {
    let mut argv = vec![
        "/Create".to_string(),
        "/TN".to_string(),
        name.to_string(),
        "/SC".to_string(),
        "ONSTART".to_string(),
        "/TR".to_string(),
    ];
    // /TR takes one quoted command string; the exe path may contain spaces, so it is quoted here
    // and nowhere else. No user input reaches this string: exe comes from `mise which`.
    argv.push(match args {
        Some(a) => format!("\"{exe}\" {a}"),
        None => format!("\"{exe}\""),
    });
    argv.extend([
        "/RU".to_string(),
        "SYSTEM".to_string(),
        "/RL".to_string(),
        "HIGHEST".to_string(),
        // Overwrite in place, so a re-run repairs rather than duplicating.
        "/F".to_string(),
    ]);
    let arg_refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let res = runner.run(&crate::runner::CmdSpec::new("schtasks", &arg_refs));
    if !res.ok() {
        return Err(Failure::from_cmd("schtasks", &res));
    }

    // The hardening AC-2 asks for: restart on failure, no execution time limit, and start when the
    // trigger was missed. `RestartCount` caps the retries so a permanently broken bridge does not
    // spin forever.
    const SETTINGS: &str = "Set-ScheduledTask -TaskName $env:VTV_TASK -Settings \
        (New-ScheduledTaskSettingsSet -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) \
        -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero)) | Out-Null";
    let mut spec = crate::runner::CmdSpec::new(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", SETTINGS],
    )
    .with_env("VTV_TASK", name);
    spec.timeout = std::time::Duration::from_secs(60);
    let settings = runner.run(&spec);
    if !settings.ok() {
        return Err(Failure::from_cmd("powershell.exe", &settings));
    }

    Ok(if existing {
        StepOutcome::Updated
    } else {
        StepOutcome::Installed
    })
}

fn task_exists<R: CommandRunner>(runner: &R, name: &str) -> bool {
    runner
        .run(&crate::runner::CmdSpec::new(
            "schtasks",
            &["/Query", "/TN", name],
        ))
        .ok()
}

/// The bounded /health poll: one deadline for the whole wait, dying on the first answer.
pub fn poll_health<H: Http, D: Delay>(
    http: &H,
    delay: &D,
    port: u16,
    token: &Secret,
) -> Option<HealthAnswer> {
    for attempt in 0..HEALTH_ATTEMPTS {
        if attempt > 0 {
            delay.sleep(Duration::from_secs(1));
        }
        if let Ok(answer) = super::status::local_health(http, port, token) {
            if answer.ok() {
                return Some(answer);
            }
        }
    }
    None
}

/// The whole install / repair pass.
#[allow(clippy::too_many_arguments)]
pub fn install_stack<R: CommandRunner, F: Fs, H: Http, D: Delay>(
    runner: &R,
    fs: &F,
    http: &H,
    delay: &D,
    paths: &InstallPaths,
    mcp_token: Option<&Secret>,
    mcp_url: Option<&str>,
    hub_origin: Option<&str>,
) -> Result<InstallOutcome, Failure> {
    install_stack_reporting(
        runner,
        fs,
        http,
        delay,
        paths,
        mcp_token,
        mcp_url,
        hub_origin,
        &NoProgress,
    )
}

/// The same pass, reporting each step as it starts so a UI can show where it is.
#[allow(clippy::too_many_arguments)]
pub fn install_stack_reporting<R: CommandRunner, F: Fs, H: Http, D: Delay, P: ProgressSink>(
    runner: &R,
    fs: &F,
    http: &H,
    delay: &D,
    paths: &InstallPaths,
    mcp_token: Option<&Secret>,
    mcp_url: Option<&str>,
    hub_origin: Option<&str>,
    progress: &P,
) -> Result<InstallOutcome, Failure> {
    validate_deploy_root(&paths.deploy_root)?;
    let mut steps = Vec::new();

    // 1. the bridge binary: bundled with this app, copied into the deploy root. Manager and
    // bridge versions move together by construction; the scheduled task points inside the deploy
    // root, never a tool cache an upgrade could relocate.
    let bridge_exe = format!(r"{}\bridge\mt5-bridge.exe", paths.deploy_root);
    progress.report(Progress::at(
        1,
        "install the bridge",
        "copying the bundled binary",
    ));
    // A bridge left running by an earlier install holds its own exe, and the copy below fails
    // with os error 5 ("Access is denied") or 32 ("being used by another process"). End the task
    // first — non-fatal when it was not running — and let the unconditional /Run near the end
    // start it again. /End is graceful: the process can hold its exe a beat longer after the
    // task reports stopped (the owner's host, 2026-11-30: os error 32 on the write), so the
    // write retries with a force-kill between attempts.
    let _ = runner.run(&crate::runner::CmdSpec::new(
        "schtasks",
        &["/End", "/TN", "VTVBridge"],
    ));
    let bridge = bridge_bytes(http, env!("CARGO_PKG_VERSION"))?;
    let mut wrote = false;
    for attempt in 1..=5 {
        match fs.write_bytes(&bridge_exe, &bridge) {
            Ok(()) => {
                wrote = true;
                break;
            }
            Err(e) if attempt < 5 => {
                let _ = runner.run(&crate::runner::CmdSpec::new(
                    "taskkill",
                    &["/IM", "mt5-bridge.exe", "/F"],
                ));
                std::thread::sleep(std::time::Duration::from_secs(2));
                let _ = e;
            }
            Err(e) => {
                return Err(Failure::File(format!(
                    "{bridge_exe}: {e}; the running bridge still holds its exe — stop it (Start or Stop the service) and run the repair again"
                )));
            }
        }
    }
    let _ = wrote;
    steps.push(Step {
        name: "install the bridge",
        outcome: StepOutcome::Installed,
    });

    // 2. cloudflared: one pinned Cloudflare release asset, fetched anonymously. No upstream
    // checksum exists for the bare exe, so the download is verified by running the binary's own
    // `--version` — a truncated or wrong file fails there loudly.
    let tunnel_exe = format!(r"{}\cloudflared\cloudflared.exe", paths.deploy_root);
    progress.report(Progress::at(
        2,
        "install cloudflared",
        "downloading the pinned release from Cloudflare",
    ));
    let tunnel = cloudflared_bytes(http)?;
    fs.write_bytes(&tunnel_exe, &tunnel)?;
    let check = runner.run(
        &crate::runner::CmdSpec::new(&tunnel_exe, &["--version"])
            .with_timeout(std::time::Duration::from_secs(30)),
    );
    if !check.ok() {
        return Err(Failure::from_cmd("cloudflared --version", &check));
    }
    let tunnel_detail = download_detail("cloudflared", &check);
    steps.push(Step {
        name: "install cloudflared",
        outcome: StepOutcome::Installed,
    });

    // 2. bridge.env, keeping any token already there (AC-5).
    progress.report(Progress::at(3, "bridge.env", &tunnel_detail));
    let (env_outcome, token) = ensure_env(fs, paths, mcp_token, mcp_url, hub_origin)?;
    let env_rewrote = env_outcome == StepOutcome::Updated;
    steps.push(Step {
        name: "bridge.env",
        outcome: env_outcome,
    });

    // A rewritten env must reach the RUNNING bridge: schtasks /Run on an already-running task is
    // a no-op, so the rewrite restarts it — that is what makes a rotated terminal token land
    // without a reboot. Both calls are non-fatal: a task that was not running simply starts below.
    if env_rewrote {
        let _ = runner.run(&crate::runner::CmdSpec::new(
            "schtasks",
            &["/End", "/TN", "VTVBridge"],
        ));
        let _ = runner.run(&crate::runner::CmdSpec::new(
            "schtasks",
            &["/Run", "/TN", "VTVBridge"],
        ));
        steps.push(Step {
            name: "restart the bridge (the env changed)",
            outcome: StepOutcome::Installed,
        });
    }

    // 2b. the copy the BINARY actually reads. `crates/mt5-bridge/src/main.rs:141` loads
    // `bridge.env` from the exe's own directory and parses no arguments at all, so a task pointed
    // at the deploy root would exit 1 with "BRIDGE_TOKEN is required". The deploy-root file stays
    // canonical (it is what the panel and the /health poll read); this mirror is rewritten on every
    // install, which also restores it after `mise install` replaces the exe's directory.
    let env_body = fs.read(&paths.env_file()).ok_or_else(|| {
        Failure::Input(format!("{} vanished after being written", paths.env_file()))
    })?;
    let exe_env = paths.env_beside_exe(&bridge_exe);
    if exe_env != paths.env_file() {
        fs.write(&exe_env, &env_body)?;
        steps.push(Step {
            name: "bridge.env beside the binary",
            outcome: StepOutcome::Installed,
        });
    }

    // 4. the legacy VTVTunnel task, deleted on every run: the bridge owns its tunnel since 10-02,
    // and a repair on a host upgraded from v0.3.5 must not leave the old named-tunnel task behind.
    progress.report(Progress::at(
        4,
        "remove the legacy tunnel task",
        "VTVTunnel is obsolete; the bridge runs its own cloudflared",
    ));
    let legacy = if task_exists(runner, LEGACY_TUNNEL_TASK) {
        let del = runner.run(&crate::runner::CmdSpec::new(
            "schtasks",
            &["/Delete", "/TN", LEGACY_TUNNEL_TASK, "/F"],
        ));
        let cause = del.cause();
        if del.ok() {
            StepOutcome::Installed
        } else if cause.contains("cannot find") || cause.contains("does not exist") {
            // The normal race between the query and the delete; nothing left to do.
            StepOutcome::Kept
        } else {
            StepOutcome::Skipped(format!("the legacy task could not be deleted: {cause}"))
        }
    } else {
        StepOutcome::Kept
    };
    steps.push(Step {
        name: "remove the legacy tunnel task",
        outcome: legacy,
    });

    progress.report(Progress::at(
        5,
        "task VTVBridge",
        "ONSTART with restart-on-failure",
    ));
    // 5. the bridge task: updated when present, registered when absent. The bridge task takes NO
    // arguments: the binary reads `bridge.env` beside its exe and parses nothing else (step 2b
    // mirrors the file there).
    let bridge_existed = task_exists(runner, "VTVBridge");
    let out = register_task(runner, bridge_existed, "VTVBridge", &bridge_exe, None)?;
    steps.push(Step {
        name: "task VTVBridge",
        outcome: out,
    });

    progress.report(Progress::at(
        6,
        "starting the bridge",
        "schtasks /Run VTVBridge",
    ));
    // 6. start it, then one bounded /health poll. A task that was already running answers non-zero
    // on some builds; the /health poll below is the real check, so this is recorded and not fatal.
    let run = runner.run(&crate::runner::CmdSpec::new(
        "schtasks",
        &["/Run", "/TN", "VTVBridge"],
    ));
    steps.push(Step {
        name: if run.ok() {
            "start"
        } else {
            "start (reported non-zero)"
        },
        outcome: StepOutcome::Installed,
    });
    progress.report(Progress::at(
        7,
        "bridge /health",
        "one bounded poll (up to 15 s)",
    ));
    let health = poll_health(http, delay, paths.port, &token);
    steps.push(Step {
        name: "bridge /health",
        outcome: if health.is_some() {
            StepOutcome::Installed
        } else {
            StepOutcome::Skipped(format!(
                "no /health answer in {HEALTH_ATTEMPTS}s — is the MT5 terminal running with MCP enabled?"
            ))
        },
    });

    // 7. the terminal's MCP endpoint AND the token, checked together before anything is claimed.
    //
    // The bridge answers `/health` even when the terminal's MCP is dead: like the oracle it only
    // raises on a call. Reporting "installed" on that alone is the false green the owner hit — a
    // healthy bridge that can never fetch a bar. Sending the token distinguishes "address wrong"
    // (fix the port) from "token wrong" (copy it again), which a tokenless probe cannot.
    let mcp_addr = normalize_mcp_url(mcp_url)?;
    let check_token = read_env_token(fs, paths).unwrap_or(token.clone());
    progress.report(Progress::at(
        8,
        "MT5 MCP address and token",
        &format!("probing {mcp_addr} with the stored token"),
    ));
    steps.push(Step {
        name: "MT5 MCP address and token",
        outcome: match probe_mcp(http, &mcp_addr) {
            Err(why) => StepOutcome::Skipped(why),
            Ok(_) => match probe_token(http, &mcp_addr, &check_token) {
                Ok(status) => {
                    StepOutcome::Observed(format!("token accepted (the terminal answered {status})"))
                }
                Err(TokenProbe::NoToken) => StepOutcome::Skipped(
                    "address reachable; no token to test yet — paste the MT5 MCP token and install again"
                        .to_string(),
                ),
                Err(TokenProbe::Refused(why)) | Err(TokenProbe::Unreachable(why)) => {
                    StepOutcome::Skipped(why)
                }
            },
        },
    });

    progress.report(Progress::finished(STEPS));

    Ok(InstallOutcome {
        steps,
        bridge_exe,
        tunnel_exe,
        health,
    })
}

/// One tokenless request to the terminal's own MCP address, judged by what that server answers.
///
/// Deliberately reuses the `Http` seam with a GET-free POST: the endpoint rejects an unauthenticated
/// call with 401, which is the proof we want and needs no secret. A 2xx (a permissive local build)
/// is equally proof. Everything else — refused, timeout, 404 — is a wrong address, and the message
/// says which.
pub fn probe_mcp<H: Http>(http: &H, url: &str) -> Result<String, String> {
    match http.post_json(url, MCP_INIT_BODY, Duration::from_secs(MCP_PROBE_TIMEOUT_S)) {
        Ok(resp) if resp.status == 401 || (200..300).contains(&resp.status) => {
            Ok(format!("answered {}", resp.status))
        }
        Ok(resp) => Err(format!(
            "{} answered {} — is that the terminal's MCP address (Tools > Options > MCP)?",
            url, resp.status
        )),
        Err(e) => Err(format!(
            "{} did not answer ({}) — is the MT5 terminal running with MCP enabled, on that port?",
            url,
            e.cause()
        )),
    }
}

/// The JSON-RPC handshake every MCP server answers. One constant so the probe and the token check
/// cannot drift into asking different questions.
const MCP_INIT_BODY: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"BridgeManager","version":"0.3.0"}}}"#;

/// Checks the TOKEN, once the address is known to answer. The two failures feel identical to a
/// tokenless probe, and their fixes differ: **Refused** (401/403 with the bearer sent) means the
/// address is right and the credential is stale — copy it again from Tools > Options > MCP;
/// **Unreachable** means the address itself. `NoToken` is not a failure: the panel shows a neutral
/// dot and waits.
pub fn probe_token<H: Http>(http: &H, url: &str, token: &Secret) -> Result<u16, TokenProbe> {
    if token.is_empty() {
        return Err(TokenProbe::NoToken);
    }
    let bearer = format!("Bearer {}", token.expose());
    match http.post_json_auth(
        url,
        MCP_INIT_BODY,
        &bearer,
        Duration::from_secs(MCP_PROBE_TIMEOUT_S),
    ) {
        Ok(resp) if (200..300).contains(&resp.status) => Ok(resp.status),
        // An MCP server that authenticated us but rejected the handshake parameters still proves the
        // token: 400/422 with a JSON-RPC error body is a working credential.
        Ok(resp) if matches!(resp.status, 400 | 406 | 422) && looks_like_jsonrpc(&resp.body) => {
            Ok(resp.status)
        }
        Ok(resp) if resp.status == 401 || resp.status == 403 => {
            // Name WHICH token was sent, by its tail only: the operator compares it against
            // Tools > Options > MCP in one glance, and the terminal's own body rides along (some
            // refusals say more than "unauthorized"). The token itself is never shown.
            let tail = {
                let t = token.expose();
                let n = t.chars().count();
                if n >= 4 {
                    format!("…{}", t.chars().skip(n - 4).collect::<String>())
                } else {
                    format!("({n} chars)")
                }
            };
            let body = resp.body.trim();
            let said = if body.is_empty() {
                String::new()
            } else {
                format!(
                    "; the terminal said: {}",
                    body.chars().take(120).collect::<String>()
                )
            };
            Err(TokenProbe::Refused(format!(
                "the terminal answered {} with the token sent (the stored token ends in {tail}{said}): \
                 the address is right, the token is not. Compare that tail with Tools > Options > MCP \
                 — if they differ, copy the current one into the panel's MT5 MCP token field and run \
                 Install or repair (the repair replaces the stored token and restarts the bridge).",
                resp.status
            )))
        }
        Ok(resp) => Err(TokenProbe::Unreachable(format!(
            "{} answered {} — is that the terminal's MCP address (Tools > Options > MCP)?",
            url, resp.status
        ))),
        Err(e) => Err(TokenProbe::Unreachable(format!(
            "{} did not answer ({}) — is the MT5 terminal running with MCP enabled, on that port?",
            url,
            e.cause()
        ))),
    }
}

/// Why a token probe did not end in "accepted". The panel paints these differently: `NoToken` is
/// neutral, `Refused` is red on the token dot only, `Unreachable` is red on the address dot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenProbe {
    /// No credential was supplied, so there is nothing to test.
    NoToken,
    /// The endpoint answered and rejected the credential: an address problem would not do this.
    Refused(String),
    /// The address did not behave like the terminal's MCP endpoint.
    Unreachable(String),
}

fn looks_like_jsonrpc(body: &str) -> bool {
    body.contains("\"jsonrpc\"") || body.contains("\"error\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{Fake as FakeHttp, HttpError, HttpResponse};
    use crate::runner::Fake as FakeRunner;
    use crate::runner::FakeFs;

    fn paths() -> InstallPaths {
        InstallPaths::default()
    }

    fn ok(s: &str) -> CmdResult {
        CmdResult::success(s)
    }

    /// A real minimal zip holding one `mt5-bridge.exe` entry — the dev-build fallback unzips the
    /// download, so the script must hand over archive bytes, not raw exe bytes.
    fn bridge_zip() -> Vec<u8> {
        vec![
            80, 75, 3, 4, 20, 0, 0, 0, 0, 0, 227, 70, 124, 93, 179, 164, 101, 20, 23, 0, 0, 0, 23,
            0, 0, 0, 14, 0, 0, 0, 109, 116, 53, 45, 98, 114, 105, 100, 103, 101, 46, 101, 120, 101,
            77, 90, 144, 0, 102, 97, 107, 101, 45, 98, 114, 105, 100, 103, 101, 45, 112, 97, 121,
            108, 111, 97, 100, 80, 75, 1, 2, 20, 0, 20, 0, 0, 0, 0, 0, 227, 70, 124, 93, 179, 164,
            101, 20, 23, 0, 0, 0, 23, 0, 0, 0, 14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 1, 0, 0,
            0, 0, 109, 116, 53, 45, 98, 114, 105, 100, 103, 101, 46, 101, 120, 101, 80, 75, 5, 6,
            0, 0, 0, 0, 1, 0, 1, 0, 60, 0, 0, 0, 67, 0, 0, 0, 0, 0,
        ]
    }

    fn token() -> Secret {
        Secret::new("mcp-token".to_string())
    }

    fn health_ok() -> Result<HttpResponse, HttpError> {
        Ok(HttpResponse {
            status: 200,
            body: r#"{"ok":true,"server":"Exness-MT5Real28"}"#.to_string(),
        })
    }

    #[test]
    fn a_first_install_writes_the_env_and_registers_the_bridge_task() {
        let runner = FakeRunner::new(vec![
            ok("SUCCESS"), // the pre-copy /End of VTVBridge (09-05: end before the exe write)
            ok("cloudflared version 2026.11.2"), // the download's integrity check
            CmdResult::failure(1, "ERROR: The system cannot find the file specified.\r\n"), // VTVTunnel?
            CmdResult::failure(1, "ERROR: The system cannot find the file specified.\r\n"), // VTVBridge?
            ok("SUCCESS"), // create VTVBridge
            ok(""),        // its restart-on-failure settings
            ok("SUCCESS"), // start bridge
        ]);
        let fs = FakeFs::default();
        let http = FakeHttp::with_downloads_and_gets(
            vec![Ok(bridge_zip()), Ok(b"MZ-cloudflared".to_vec())],
            vec![health_ok()],
        );
        let delay = FakeDelay::default();
        let out = install_stack(
            &runner,
            &fs,
            &http,
            &delay,
            &paths(),
            Some(&token()),
            None,
            Some("https://vtradingview.com"),
        )
        .expect("install ok");
        assert!(out.health.is_some());
        assert_eq!(
            out.bridge_exe,
            format!(r"{}\bridge\mt5-bridge.exe", paths().deploy_root)
        );

        let env = fs.read(&paths().env_file()).expect("env written");
        assert!(env.contains("BRIDGE_TOKEN="));
        assert!(env.contains("MT5_MCP_TOKEN=mcp-token"));
        assert!(env.contains("BRIDGE_PORT=8797"));
        // The side-band keys the bridge reads (10-02): where its cloudflared child lives and
        // which hub the announce POSTs to.
        assert!(
            env.contains(&format!("CLOUDFLARED_EXE={}", paths().cloudflared_exe())),
            "{env}"
        );
        // dotenvy-safe: an unquoted backslash path is an escape sequence to the bridge's env parser
        // and kills every key written after it (measured live 2026-11-29 on the host's symptom).
        assert!(
            !env.lines()
                .any(|l| l.starts_with("CLOUDFLARED_EXE=") && l.contains('\\')),
            "the CLOUDFLARED_EXE line must carry forward slashes: {env}"
        );
        assert!(env.contains("HUB_ORIGIN=https://vtradingview.com"), "{env}");

        let names: Vec<&str> = out.steps.iter().map(|s| s.name).collect();
        assert!(names.contains(&"install the bridge"));
        assert!(names.contains(&"install cloudflared"));
        assert!(names.contains(&"remove the legacy tunnel task"));
        assert!(names.contains(&"task VTVBridge"));
        assert!(
            !names.iter().any(|n| n.contains("VTVTunnel")),
            "the tunnel task is legacy cleanup now, never a registration"
        );
        let bridge_step = out
            .steps
            .iter()
            .find(|s| s.name == "task VTVBridge")
            .unwrap();
        assert_eq!(bridge_step.outcome, StepOutcome::Installed);
        // Both binaries landed in the deploy root: the bridge unzipped from the release payload
        // (23 bytes = the scripted archive's entry), cloudflared written as downloaded (14).
        let bytes = fs.bytes_written();
        assert_eq!(
            bytes,
            vec![
                (
                    format!(r"{}\bridge\mt5-bridge.exe", paths().deploy_root),
                    b"MZ\x90\x00fake-bridge-payload".len()
                ),
                (
                    format!(r"{}\cloudflared\cloudflared.exe", paths().deploy_root),
                    b"MZ-cloudflared".len()
                ),
            ]
        );
    }

    #[test]
    fn a_second_run_keeps_the_token_and_updates_the_task_instead_of_registering_it() {
        let existing = format!(
            "BRIDGE_TOKEN=the-original-token\nMT5_MCP_TOKEN=orig-mcp\nBRIDGE_BIND=127.0.0.1\nBRIDGE_PORT=8797\nCLOUDFLARED_EXE={}\nHUB_ORIGIN=https://vtradingview.com\n",
            paths().cloudflared_exe()
        );
        let fs = FakeFs::with_file(&paths().env_file(), &existing);
        let runner = FakeRunner::new(vec![
            ok("SUCCESS"), // the pre-copy /End of VTVBridge (09-05: end before the exe write)
            ok("cloudflared version 2026.11.2"),
            CmdResult::failure(1, "ERROR: The system cannot find the file specified.\r\n"), // VTVTunnel gone
            ok("TaskName: \\VTVBridge\r\n"), // exists
            ok("SUCCESS"),                   // /Create /F
            ok(""),                          // restart-on-failure settings
            ok("SUCCESS"),                   // /Run
        ]);
        let http = FakeHttp::with_downloads_and_gets(
            vec![Ok(bridge_zip()), Ok(b"MZ-cloudflared".to_vec())],
            vec![health_ok()],
        );
        let delay = FakeDelay::default();
        let out = install_stack(
            &runner,
            &fs,
            &http,
            &delay,
            &paths(),
            None,
            None,
            Some("https://vtradingview.com"),
        )
        .expect("repair ok");

        // The env file is the source of truth for its own secrets: never rewritten when the
        // configuration lines already match.
        assert!(
            !fs.written().contains(&paths().env_file()),
            "bridge.env must not be rewritten when nothing changed: {:?}",
            fs.written()
        );
        let env = fs.read(&paths().env_file()).expect("still there");
        assert!(env.contains("BRIDGE_TOKEN=the-original-token"));

        let task = out
            .steps
            .iter()
            .find(|s| s.name == "task VTVBridge")
            .expect("task");
        assert_eq!(task.outcome, StepOutcome::Updated);
        let legacy = out
            .steps
            .iter()
            .find(|s| s.name == "remove the legacy tunnel task")
            .unwrap();
        assert_eq!(legacy.outcome, StepOutcome::Kept);

        // The /health poll used the token the env file holds, not a fresh one.
        assert_eq!(
            out.health.expect("answered").server().as_deref(),
            Some("Exness-MT5Real28")
        );
    }

    #[test]
    fn the_repair_run_deletes_a_legacy_vtvtunnel_task_and_ignores_its_absence() {
        // AC-1: the recordings contain NO tunnel login/create/route step and NO VTVTunnel
        // registration — only the query and the delete — and a host without the legacy task is a
        // quiet Kept.
        let runner = FakeRunner::new(vec![
            ok("SUCCESS"), // the pre-copy /End of VTVBridge (09-05: end before the exe write)
            ok("cloudflared version 2026.11.2"),
            ok("TaskName:      \\VTVTunnel\r\nStatus:        Ready\r\n"), // the v0.3.5-era task
            ok("SUCCESS"), // /Delete /TN VTVTunnel /F
            CmdResult::failure(1, "ERROR: The system cannot find the file specified.\r\n"), // VTVBridge?
            ok("SUCCESS"),
            ok(""),
            ok("SUCCESS"), // /Run
        ]);
        let fs = FakeFs::default();
        let http = FakeHttp::with_downloads_and_gets(
            vec![Ok(bridge_zip()), Ok(b"MZ-cloudflared".to_vec())],
            vec![health_ok()],
        );
        let out = install_stack(
            &runner,
            &fs,
            &http,
            &FakeDelay::default(),
            &paths(),
            Some(&token()),
            None,
            None,
        )
        .expect("install ok");
        let legacy = out
            .steps
            .iter()
            .find(|s| s.name == "remove the legacy tunnel task")
            .unwrap();
        assert_eq!(legacy.outcome, StepOutcome::Installed);
        for spec in runner.recorded() {
            if spec.args.iter().any(|a| a == "VTVTunnel") {
                assert!(
                    spec.args.iter().any(|a| a == "/Query" || a == "/Delete"),
                    "only the query and the delete may name VTVTunnel: {:?}",
                    spec.args
                );
            }
        }
        assert!(
            !fs.written().iter().any(|p| p.ends_with("config.yml")),
            "no named-tunnel config is ever written"
        );

        // And its absence: the same pass on a clean host answers Kept without a delete. A fresh
        // Http fake: the downloads above were consumed by the first pass.
        let runner = FakeRunner::new(vec![
            ok("SUCCESS"), // the pre-copy /End of VTVBridge (09-05: end before the exe write)
            ok("cloudflared version 2026.11.2"),
            CmdResult::failure(1, "ERROR: The system cannot find the file specified.\r\n"), // VTVTunnel?
            CmdResult::failure(1, "ERROR: The system cannot find the file specified.\r\n"), // VTVBridge?
            ok("SUCCESS"),
            ok(""),
            ok("SUCCESS"),
        ]);
        let fs = FakeFs::default();
        let http = FakeHttp::with_downloads_and_gets(
            vec![Ok(bridge_zip()), Ok(b"MZ-cloudflared".to_vec())],
            vec![health_ok()],
        );
        let out = install_stack(
            &runner,
            &fs,
            &http,
            &FakeDelay::default(),
            &paths(),
            Some(&token()),
            None,
            None,
        )
        .expect("install ok");
        let legacy = out
            .steps
            .iter()
            .find(|s| s.name == "remove the legacy tunnel task")
            .unwrap();
        assert_eq!(legacy.outcome, StepOutcome::Kept);
    }

    #[test]
    fn an_existing_env_without_a_token_is_an_error_not_a_regeneration() {
        let fs = FakeFs::with_file(&paths().env_file(), "MT5_MCP_TOKEN=x\n");
        let err = ensure_env(&fs, &paths(), Some(&token()), None, None).expect_err("broken env");
        assert!(err.cause().contains("no BRIDGE_TOKEN"), "{}", err.cause());
        assert!(fs.written().is_empty());
    }

    #[test]
    fn a_first_install_without_an_mcp_token_is_refused_before_writing() {
        let fs = FakeFs::default();
        let err = ensure_env(&fs, &paths(), None, None, None).expect_err("no mcp token");
        assert!(
            err.cause().contains("Tools > Options > MCP"),
            "{}",
            err.cause()
        );
        assert!(fs.written().is_empty());
    }

    #[test]
    fn the_health_poll_gives_up_on_one_deadline_and_does_not_spin_free() {
        let http = FakeHttp::with_gets(vec![
            Err(HttpError::Timeout),
            Err(HttpError::Timeout),
            Err(HttpError::Timeout),
        ]);
        let delay = FakeDelay::default();
        let out = poll_health(&http, &delay, 8797, &Secret::new("t".to_string()));
        assert!(out.is_none());
        assert_eq!(
            http.total_calls(),
            HEALTH_ATTEMPTS as usize,
            "the poll stops at the deadline, not at the first failure"
        );
        assert!(
            delay
                .slept
                .lock()
                .unwrap()
                .iter()
                .all(|d| *d == Duration::from_secs(1)),
            "one second between tries, never a tighter loop"
        );
    }

    #[test]
    fn the_health_poll_stops_at_the_first_good_answer() {
        let http = FakeHttp::with_gets(vec![Err(HttpError::Timeout), health_ok()]);
        let delay = FakeDelay::default();
        let out = poll_health(&http, &delay, 8797, &Secret::new("t".to_string()));
        assert!(out.is_some());
        assert_eq!(http.total_calls(), 2);
        assert_eq!(delay.slept.lock().unwrap().len(), 1);
    }

    #[test]
    fn every_registered_task_gets_restart_on_failure_settings() {
        // AC-2's "restart-on-failure": schtasks /Create cannot set it, so a second, argv-only call
        // must follow every registration. Pin the count and the carrier: ONE task means one
        // settings call, and the task name travels in the environment, never in the script text
        // (the S1 lesson: trailing -Command tokens are concatenated into the script).
        let runner = FakeRunner::new(vec![
            ok("SUCCESS"), // the pre-copy /End of VTVBridge (09-05: end before the exe write)
            ok("cloudflared version 2026.11.2"),
            CmdResult::failure(1, "not found\r\n"), // VTVTunnel?
            CmdResult::failure(1, "not found\r\n"), // VTVBridge?
            ok("SUCCESS"),
            ok(""),
            ok("SUCCESS"),
        ]);
        let fs = FakeFs::default();
        let http = FakeHttp::with_downloads_and_gets(
            vec![Ok(bridge_zip()), Ok(b"MZ-cloudflared".to_vec())],
            vec![health_ok()],
        );
        let out = install_stack(
            &runner,
            &fs,
            &http,
            &FakeDelay::default(),
            &paths(),
            Some(&token()),
            None,
            None,
        )
        .expect("install ok");
        assert!(out.health.is_some());

        let specs = runner.recorded();
        let settings: Vec<&crate::runner::CmdSpec> = specs
            .iter()
            .filter(|s| s.program == "powershell.exe")
            .collect();
        assert_eq!(settings.len(), 1, "one settings call per registered task");
        let carried: Vec<&str> = settings
            .iter()
            .filter_map(|s| {
                s.env
                    .iter()
                    .find(|(k, _)| k == "VTV_TASK")
                    .map(|(_, v)| v.as_str())
            })
            .collect();
        assert_eq!(carried, vec!["VTVBridge"]);
        for spec in settings {
            let script = spec.args.join(" ");
            assert!(
                script.contains("RestartCount") && script.contains("ExecutionTimeLimit"),
                "{script}"
            );
            assert!(
                !script.contains("VTVBridge") && !script.contains("VTVTunnel"),
                "the task name must not reach the script text: {script}"
            );
        }
        assert!(
            !specs.iter().any(|s| s.program == "reg"),
            "no scheme registration without a manager exe to register"
        );
    }

    #[test]
    fn the_task_gets_an_env_file_the_binary_can_actually_read() {
        // The binary loads `bridge.env` beside its own exe and parses no arguments
        // (crates/mt5-bridge/src/main.rs:141). The bundled exe lives in the deploy root's
        // bridge\ directory, so the canonical env_file and the exe-side copy are the SAME path —
        // this test pins that convergence: one file, written once, and the task's /TR pointing at
        // the bundled exe.
        let runner = FakeRunner::new(vec![
            ok("SUCCESS"), // the pre-copy /End of VTVBridge (09-05: end before the exe write)
            ok("cloudflared version 2026.11.2"),
            CmdResult::failure(1, "not found\r\n"), // VTVTunnel?
            CmdResult::failure(1, "not found\r\n"), // VTVBridge?
            ok("SUCCESS"),
            ok(""),
            ok("SUCCESS"),
        ]);
        let fs = FakeFs::default();
        let http = FakeHttp::with_downloads_and_gets(
            vec![Ok(bridge_zip()), Ok(b"MZ-cloudflared".to_vec())],
            vec![health_ok()],
        );
        install_stack(
            &runner,
            &fs,
            &http,
            &FakeDelay::default(),
            &paths(),
            Some(&token()),
            None,
            None,
        )
        .expect("install ok");

        let env = fs
            .read(&paths().env_file())
            .expect("env written beside the bundled exe");
        assert!(env.contains("BRIDGE_TOKEN="), "{env}");
        assert!(env.contains("MT5_MCP_TOKEN=mcp-token"), "{env}");
        // The bridge exe's directory IS the deploy root's bridge\ dir, so no second copy exists.
        assert_eq!(
            paths().env_file(),
            format!(r"{}\bridge\bridge.env", paths().deploy_root)
        );
        // And the bridge task's /TR is the bare bundled exe: the binary would ignore anything
        // appended. (The tunnel task keeps its --config; cloudflared does read that flag.)
        let specs = runner.recorded();
        let mut trs: Vec<(String, String)> = Vec::new();
        for spec in specs.iter().filter(|s| s.program == "schtasks") {
            if !spec.args.iter().any(|a| a == "/Create") {
                continue;
            }
            let tn = spec
                .args
                .iter()
                .position(|a| a == "/TN")
                .and_then(|i| spec.args.get(i + 1))
                .cloned()
                .unwrap_or_default();
            let tr = spec
                .args
                .iter()
                .position(|a| a == "/TR")
                .and_then(|i| spec.args.get(i + 1))
                .cloned()
                .unwrap_or_default();
            trs.push((tn, tr));
        }
        let bridge_tr = trs
            .iter()
            .find(|(tn, _)| tn == "VTVBridge")
            .map(|(_, tr)| tr.as_str())
            .expect("the bridge task");
        assert_eq!(
            bridge_tr,
            format!("\"{}\\bridge\\mt5-bridge.exe\"", paths().deploy_root),
            "the bridge reads no arguments"
        );
    }

    #[test]
    fn upsert_env_value_replaces_in_place_and_appends_when_absent() {
        let base = "A=1\nB=2\nC=3\n";
        let updated = upsert_env_value(base, "B", "9");
        assert_eq!(updated, "A=1\nB=9\nC=3\n", "the line moves nowhere else");
        let added = upsert_env_value(base, "D", "4");
        assert_eq!(added, "A=1\nB=2\nC=3\nD=4\n", "absent means appended");
        assert_eq!(
            upsert_env_value(base, "B", "2"),
            base,
            "an unchanged upsert must not alter the contents"
        );
        // The key matches exactly: MT5_MCP_TOKEN must not swallow MT5_MCP_TOKEN_EXTRA, and a
        // different key's line is never touched.
        let tricky = "MT5_MCP_TOKEN_EXTRA=x\nMT5_MCP_TOKEN=t\n";
        assert_eq!(
            upsert_env_value(tricky, "MT5_MCP_TOKEN", "n"),
            "MT5_MCP_TOKEN_EXTRA=x\nMT5_MCP_TOKEN=n\n"
        );
    }

    #[test]
    fn a_repair_refreshes_a_stale_hub_origin_and_lands_the_side_band_keys() {
        // The upgrade path: an env written before 10-03 has no CLOUDFLARED_EXE and points at
        // whatever HUB_ORIGIN it was installed with. The repair refreshes configuration and keeps
        // every secret byte-identical.
        let existing = "BRIDGE_TOKEN=keep-me\nMT5_MCP_TOKEN=keep-mcp\nMT5_MCP_URL=http://127.0.0.1:22346/mcp\nBRIDGE_BIND=127.0.0.1\nBRIDGE_PORT=8797\nHUB_ORIGIN=https://old.example\n";
        let fs = FakeFs::with_file(&paths().env_file(), existing);
        ensure_env(&fs, &paths(), None, None, Some("https://vtradingview.com/")).expect("repair");
        let env = fs.read(&paths().env_file()).expect("updated");
        assert!(env.contains("HUB_ORIGIN=https://vtradingview.com"), "{env}");
        assert!(!env.contains("old.example"), "{env}");
        assert!(env.contains("BRIDGE_TOKEN=keep-me"), "{env}");
        assert!(env.contains("MT5_MCP_TOKEN=keep-mcp"), "{env}");
        assert!(
            env.contains(&format!("CLOUDFLARED_EXE={}", paths().cloudflared_exe())),
            "{env}"
        );
        assert_eq!(env.matches("HUB_ORIGIN=").count(), 1, "{env}");
    }

    #[test]
    fn sanitize_env_value_refuses_control_characters() {
        // The negative control first: a clean value passes through trimmed.
        assert_eq!(sanitize_env_value("  clean-key  ").unwrap(), "clean-key");
        // The injection: a newline would smuggle a second env line past the one-key write.
        assert!(sanitize_env_value("good\nHUB_ORIGIN=https://evil.example").is_err());
        assert!(sanitize_env_value("good\rX").is_err());
    }

    #[test]
    fn the_task_command_line_yields_the_deploy_root() {
        // The installer's own /TR shape is the bare bundled exe inside <root>\bridge, so the task
        // XML's Command names the root. The owner's host runs the live task at a NON-default root;
        // the app adopts it instead of guessing the compiled default.
        let runner = FakeRunner::new(vec![CmdResult::success(
            r#"<Task><Actions><Exec><Command>C:\Users\real\project\vtradingview\bridge\mt5-bridge.exe</Command><Arguments></Arguments></Exec></Actions></Task>"#,
        )]);
        assert_eq!(
            discover_deploy_root(&runner).as_deref(),
            Some(r"C:\Users\real\project\vtradingview")
        );
    }

    #[test]
    fn an_absent_or_foreign_task_yields_no_root() {
        // Task absent: the caller falls back to the compiled default.
        let runner = FakeRunner::new(vec![CmdResult::failure(
            1,
            "ERROR: The system cannot find the file specified.",
        )]);
        assert_eq!(discover_deploy_root(&runner), None);
        // A Command that is not a bundled bridge path names no root.
        let runner = FakeRunner::new(vec![CmdResult::success(
            "<Task><Actions><Exec><Command>notepad.exe</Command></Exec></Actions></Task>",
        )]);
        assert_eq!(discover_deploy_root(&runner), None);
    }

    #[test]
    fn a_repair_lands_the_default_hub_origin_when_none_is_given() {
        // The deadlock's negative→positive control: the panel sends no hub field, so the real
        // caller passes None. An env predating HUB_ORIGIN must come out of the repair WITH the
        // key — pair refuses until it is there, and pair cannot write it itself (it refuses
        // first). The pre-state proves the check can fail: this env has no HUB_ORIGIN line.
        let existing = "BRIDGE_TOKEN=keep-me\nMT5_MCP_TOKEN=keep-mcp\nMT5_MCP_URL=http://127.0.0.1:22346/mcp\nBRIDGE_BIND=127.0.0.1\nBRIDGE_PORT=8797\n";
        assert!(!existing.contains("HUB_ORIGIN"));
        let fs = FakeFs::with_file(&paths().env_file(), existing);
        ensure_env(&fs, &paths(), None, None, None).expect("repair");
        let env = fs.read(&paths().env_file()).expect("updated");
        assert!(
            env.contains(&format!("HUB_ORIGIN={DEFAULT_HUB_ORIGIN}")),
            "{env}"
        );
        assert!(env.contains("BRIDGE_TOKEN=keep-me"), "{env}");
        assert!(env.contains("MT5_MCP_TOKEN=keep-mcp"), "{env}");
        assert_eq!(env.matches("HUB_ORIGIN=").count(), 1, "{env}");
    }

    #[test]
    fn the_mcp_address_defaults_and_refuses_what_the_terminal_cannot_serve() {
        // Unset means the compiled default, the same address the bridge binary falls back to
        // (crates/mt5-bridge/src/main.rs:75). An empty string is "unset", not "empty URL".
        assert_eq!(normalize_mcp_url(None).unwrap(), DEFAULT_MCP_URL);
        assert_eq!(normalize_mcp_url(Some("")).unwrap(), DEFAULT_MCP_URL);
        assert_eq!(normalize_mcp_url(Some("   ")).unwrap(), DEFAULT_MCP_URL);
        // A moved port is the reason this field exists.
        assert_eq!(
            normalize_mcp_url(Some("http://127.0.0.1:22347/mcp")).unwrap(),
            "http://127.0.0.1:22347/mcp"
        );
        assert_eq!(
            normalize_mcp_url(Some("http://localhost:22346/mcp/")).unwrap(),
            "http://localhost:22346/mcp"
        );
        // Everything the terminal cannot serve is refused with a message naming the shape.
        for (bad, needle) in [
            ("https://127.0.0.1:22346/mcp", "must be http://"),
            ("http://10.0.0.5:22346/mcp", "must point at this machine"),
            ("http://127.0.0.1:22346/", "must be /mcp"),
            ("http://127.0.0.1/mcp", "explicit port"),
            ("not a url", "does not parse"),
        ] {
            let err = normalize_mcp_url(Some(bad)).expect_err(bad);
            assert!(
                err.cause().contains(needle),
                "{bad}: expected {needle:?}, got {:?}",
                err.cause()
            );
        }
    }

    #[test]
    fn the_env_file_states_the_mcp_address_it_was_installed_with() {
        let fs = FakeFs::default();
        ensure_env(
            &fs,
            &paths(),
            Some(&token()),
            Some("http://127.0.0.1:22347/mcp"),
            None,
        )
        .expect("first install");
        let env = fs.read(&paths().env_file()).expect("written");
        assert!(
            env.contains("MT5_MCP_URL=http://127.0.0.1:22347/mcp"),
            "{env}"
        );
        // And the default is written too, never implied: a file that states its address can be
        // diffed against Tools > Options > MCP.
        let fs2 = FakeFs::default();
        ensure_env(&fs2, &paths(), Some(&token()), None, None).expect("first install");
        let env2 = fs2.read(&paths().env_file()).expect("written");
        assert!(
            env2.contains(&format!("MT5_MCP_URL={DEFAULT_MCP_URL}")),
            "{env2}"
        );
    }

    #[test]
    fn a_repair_corrects_a_moved_mcp_port_without_touching_the_tokens() {
        // The owner's case: bridge.env exists from an earlier install, the terminal's port changed.
        // The address is configuration, so a repair updates it; the two secrets stay byte-identical.
        let existing = "BRIDGE_TOKEN=keep-me\nMT5_MCP_TOKEN=keep-mcp\nMT5_MCP_URL=http://127.0.0.1:22346/mcp\nBRIDGE_BIND=127.0.0.1\nBRIDGE_PORT=8797\n";
        let fs = FakeFs::with_file(&paths().env_file(), existing);
        let (outcome, tok) = ensure_env(
            &fs,
            &paths(),
            None,
            Some("http://127.0.0.1:22347/mcp"),
            None,
        )
        .expect("repair");
        // The rewrite also lands the side-band keys this env lacked, so the outcome is Updated
        // (the caller restarts the bridge); the two secrets stay byte-identical.
        assert_eq!(outcome, StepOutcome::Updated);
        assert_eq!(tok.expose(), "keep-me");
        let env = fs.read(&paths().env_file()).expect("still there");
        assert!(
            env.contains("MT5_MCP_URL=http://127.0.0.1:22347/mcp"),
            "{env}"
        );
        assert!(env.contains("BRIDGE_TOKEN=keep-me"), "{env}");
        assert!(env.contains("MT5_MCP_TOKEN=keep-mcp"), "{env}");
        assert_eq!(
            env.matches("MT5_MCP_URL=").count(),
            1,
            "the old line is replaced, not appended: {env}"
        );
    }

    #[test]
    fn a_repair_with_no_address_named_leaves_the_existing_one_alone() {
        let existing = format!(
            "BRIDGE_TOKEN=t\nMT5_MCP_TOKEN=m\nMT5_MCP_URL=http://127.0.0.1:22347/mcp\nBRIDGE_BIND=127.0.0.1\nBRIDGE_PORT=8797\nCLOUDFLARED_EXE={}\nHUB_ORIGIN=https://vtradingview.com\n",
            paths().cloudflared_exe()
        );
        let fs = FakeFs::with_file(&paths().env_file(), &existing);
        ensure_env(&fs, &paths(), None, None, Some("https://vtradingview.com")).expect("repair");
        assert!(
            fs.written().is_empty(),
            "an unchanged env must not be rewritten: {:?}",
            fs.written()
        );
    }

    #[test]
    fn a_repair_replaces_a_rotated_terminal_token_and_reports_the_rewrite() {
        // The owner's 2026-11-29 case: the terminal's MCP token rotated after the first install;
        // the typed fresh token must REPLACE the stored one (a repair that ignored it left the
        // refusal unfixable), and the outcome must say Updated so the caller restarts the bridge.
        let existing = format!(
            "BRIDGE_TOKEN=keep-me
MT5_MCP_TOKEN=stale-token
MT5_MCP_URL=http://127.0.0.1:22346/mcp
BRIDGE_BIND=127.0.0.1
BRIDGE_PORT=8797
CLOUDFLARED_EXE={}
HUB_ORIGIN=https://vtradingview.com
",
            paths().cloudflared_exe()
        );
        let fs = FakeFs::with_file(&paths().env_file(), &existing);
        let fresh = Secret::new("current-token".to_string());
        let (outcome, tok) = ensure_env(&fs, &paths(), Some(&fresh), None, None).expect("repair");
        assert_eq!(
            outcome,
            StepOutcome::Updated,
            "the caller must restart the bridge"
        );
        assert_eq!(tok.expose(), "current-token");
        let env = fs.read(&paths().env_file()).expect("updated");
        assert!(env.contains("MT5_MCP_TOKEN=current-token"), "{env}");
        assert!(env.contains("BRIDGE_TOKEN=keep-me"), "{env}");
        assert!(!env.contains("stale-token"), "{env}");
        // An empty field keeps the stored token: Kept, no rewrite.
        let fs = FakeFs::with_file(&paths().env_file(), &existing);
        let (outcome, tok) =
            ensure_env(&fs, &paths(), Some(&Secret::new(String::new())), None, None)
                .expect("repair");
        assert_eq!(outcome, StepOutcome::Kept);
        // The returned token is the BRIDGE_TOKEN in force (what the /health poll uses).
        assert_eq!(tok.expose(), "keep-me");
        assert!(fs.written().is_empty());
    }

    #[test]
    fn the_startup_restore_reads_back_what_the_install_left() {
        // The owner's upgrade complaint (2026-11-29): after a restart the panel came up blank and
        // read as if the MCP token were owed again. bridge.env is the restore source; the token is
        // carried for the caller's probe and never serialized.
        let existing = format!(
            "BRIDGE_TOKEN=t\nMT5_MCP_TOKEN=m\nMT5_MCP_URL=http://127.0.0.1:22346/mcp\nBRIDGE_BIND=127.0.0.1\nBRIDGE_PORT=8797\nCLOUDFLARED_EXE={}\nHUB_ORIGIN=https://vtradingview.com\nBRIDGE_ID=b-1\n",
            paths().cloudflared_exe()
        );
        let fs = FakeFs::with_file(&paths().env_file(), &existing);
        let s = installed_summary(&fs, &paths()).expect("the file is there");
        assert_eq!(s.mcp_url.as_deref(), Some("http://127.0.0.1:22346/mcp"));
        assert!(s.mcp_token_present);
        assert_eq!(s.hub_origin.as_deref(), Some("https://vtradingview.com"));
        assert_eq!(s.bridge_id.as_deref(), Some("b-1"));
        assert_eq!(s.bridge_token.as_ref().expect("token").expose(), "t");
        // No file: a fresh host, and the panel legitimately asks for everything.
        let fs = FakeFs::default();
        assert!(installed_summary(&fs, &paths()).is_none());
    }

    #[test]
    fn the_mcp_probe_accepts_only_an_answer_that_proves_the_endpoint() {
        // 401 is the measured real answer from MetaTrader5-MCP for a tokenless call: it proves the
        // server is up and speaking MCP without needing the secret.
        let http = FakeHttp::with_posts(vec![Ok(HttpResponse {
            status: 401,
            body: String::new(),
        })]);
        assert!(probe_mcp(&http, DEFAULT_MCP_URL).is_ok());
        assert_eq!(http.post_calls().len(), 1);

        // A permissive local build answering 200 is equally proof.
        let http = FakeHttp::with_posts(vec![Ok(HttpResponse {
            status: 200,
            body: "{}".into(),
        })]);
        assert!(probe_mcp(&http, DEFAULT_MCP_URL).is_ok());

        // A wrong port: something answers, but it is not the terminal.
        let http = FakeHttp::with_posts(vec![Ok(HttpResponse {
            status: 404,
            body: String::new(),
        })]);
        let err = probe_mcp(&http, "http://127.0.0.1:22347/mcp").expect_err("404");
        assert!(err.contains("404"), "{err}");
        assert!(err.contains("Tools > Options > MCP"), "{err}");

        // Nothing listening at all.
        let http = FakeHttp::with_posts(vec![Err(HttpError::Transport("refused".into()))]);
        let err = probe_mcp(&http, DEFAULT_MCP_URL).expect_err("refused");
        assert!(err.contains("refused"), "{err}");
    }

    #[test]
    fn probe_token_separates_a_wrong_address_from_a_wrong_token() {
        let tok = Secret::new("good-token".to_string());
        // Token accepted: 2xx.
        let http = FakeHttp::with_posts(vec![Ok(HttpResponse {
            status: 200,
            body: r#"{"jsonrpc":"2.0","id":1,"result":{}}"#.into(),
        })]);
        assert_eq!(probe_token(&http, DEFAULT_MCP_URL, &tok).unwrap(), 200);
        // And the token actually travelled: a tokenless probe would have got 401 instead.
        let auths = http.auth_calls();
        assert_eq!(auths.len(), 1);
        assert_eq!(auths[1 - 1].1, "Bearer good-token");
        assert_eq!(auths[0].0, DEFAULT_MCP_URL);

        // Token rejected: 401 WITH the bearer sent. The address is right, so the verdict must be
        // Refused, not Unreachable — that is the whole point of sending the credential.
        let http = FakeHttp::with_posts(vec![Ok(HttpResponse {
            status: 401,
            body: String::new(),
        })]);
        match probe_token(&http, DEFAULT_MCP_URL, &tok) {
            Err(TokenProbe::Refused(m)) => assert!(m.contains("the token is not"), "{m}"),
            other => panic!("expected Refused, got {other:?}"),
        }

        // A server that dislikes our handshake but authenticated us is still a working token: 400
        // with a JSON-RPC error body (some builds reject protocolVersion).
        let http = FakeHttp::with_posts(vec![Ok(HttpResponse {
            status: 400,
            body: r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"bad request"}}"#.into(),
        })]);
        assert_eq!(probe_token(&http, DEFAULT_MCP_URL, &tok).unwrap(), 400);

        // Address wrong: something else on the port answers 404.
        let http = FakeHttp::with_posts(vec![Ok(HttpResponse {
            status: 404,
            body: String::new(),
        })]);
        match probe_token(&http, DEFAULT_MCP_URL, &tok) {
            Err(TokenProbe::Unreachable(m)) => assert!(m.contains("404"), "{m}"),
            other => panic!("expected Unreachable, got {other:?}"),
        }

        // Nothing listening.
        let http = FakeHttp::with_posts(vec![Err(HttpError::Transport("refused".into()))]);
        match probe_token(&http, DEFAULT_MCP_URL, &tok) {
            Err(TokenProbe::Unreachable(m)) => assert!(m.contains("refused"), "{m}"),
            other => panic!("expected Unreachable, got {other:?}"),
        }

        // No token: neutral no-token verdict, and no request leaves the process.
        let http = FakeHttp::with_posts(vec![]);
        assert_eq!(
            probe_token(&http, DEFAULT_MCP_URL, &Secret::new(String::new())),
            Err(TokenProbe::NoToken)
        );
        assert!(http.post_calls().is_empty(), "no token means no request");
    }

    #[test]
    fn the_address_probe_accepts_401_as_reachable() {
        // The terminal answers a tokenless initialize with 401 (measured against MetaTrader5-MCP),
        // which is proof the port and path are right — the URL dot's green, before any token exists.
        let http = FakeHttp::with_posts(vec![Ok(HttpResponse {
            status: 401,
            body: String::new(),
        })]);
        assert!(probe_mcp(&http, DEFAULT_MCP_URL).is_ok());
        assert_eq!(http.post_calls().len(), 1, "exactly one tokenless probe");

        // A dead port is the red branch.
        let http = FakeHttp::with_posts(vec![Err(HttpError::Transport("refused".into()))]);
        let err = probe_mcp(&http, DEFAULT_MCP_URL).expect_err("refused");
        assert!(err.contains("did not answer"), "{err}");
    }

    #[test]
    fn install_reports_the_mcp_endpoint_as_its_own_step() {
        let runner = FakeRunner::new(vec![
            ok("SUCCESS"), // the pre-copy /End of VTVBridge (09-05: end before the exe write)
            ok("cloudflared version 2026.11.2"),
            CmdResult::failure(1, "not found\r\n"), // VTVTunnel?
            CmdResult::failure(1, "not found\r\n"), // VTVBridge?
            ok("SUCCESS"),
            ok(""),
            ok("SUCCESS"),
        ]);
        let fs = FakeFs::default();
        // Two POSTs are consumed by the MCP step: the tokenless address probe, then the token probe.
        // Both answer 401 (the measured real behavior) — reachable address, stale token.
        let http = FakeHttp::with_downloads_and_posts(
            vec![Ok(bridge_zip()), Ok(b"MZ-cloudflared".to_vec())],
            vec![
                Ok(HttpResponse {
                    status: 401,
                    body: String::new(),
                }),
                Ok(HttpResponse {
                    status: 401,
                    body: String::new(),
                }),
            ],
        );
        let out = install_stack(
            &runner,
            &fs,
            &http,
            &FakeDelay::default(),
            &paths(),
            Some(&token()),
            None,
            None,
        )
        .expect("install ok");

        let step = out
            .steps
            .iter()
            .find(|s| s.name == "MT5 MCP address and token")
            .expect("the MCP step exists");
        match &step.outcome {
            // The fake answers 401 to the AUTHENTICATED call, which is the "address right, token
            // wrong" branch: the step must say so rather than claim the token works.
            StepOutcome::Skipped(detail) => {
                assert!(detail.contains("the token is not"), "{detail}")
            }
            other => panic!("expected the token verdict, got {other:?}"),
        }
        // It probed the terminal's own address, not the bridge's port.
        let posts = http.post_calls();
        let url = posts.last().expect("one probe").0.clone();
        assert_eq!(url, DEFAULT_MCP_URL);
    }

    #[test]
    fn the_env_parser_ignores_comments_and_blanks() {
        let parsed = parse_env("# c\n\nA=1\nB = two \n");
        assert_eq!(
            parsed,
            vec![
                ("A".to_string(), "1".to_string()),
                ("B".to_string(), "two".to_string())
            ]
        );
    }

    #[test]
    fn a_deploy_root_with_quoting_or_metacharacters_is_refused() {
        for bad in [
            r#"C:\say \"hi\""#,
            r"C:\a|b",
            r"C:\a&b",
            r"C:\a<b",
            "C:\u{1}b",
            "",
            "   ",
        ] {
            let err = validate_deploy_root(bad).expect_err(bad);
            assert!(matches!(err, Failure::Input(_)), "{bad}: {err}");
        }
        validate_deploy_root(r"C:\Users\Administrator\project\vtradingview").expect("default ok");
        validate_deploy_root(r"D:\vtv bridge").expect("spaces are fine");
    }

    #[test]
    fn the_paths_match_the_host_installers_layout() {
        let p = paths();
        assert_eq!(p.port, 8797, "bridge/host-install.ps1:83");
        assert!(p.env_file().ends_with(r"bridge\bridge.env"));
        // Forward slashes: the value lands in bridge.env, and dotenvy's parser loses every key
        // written after an unquoted backslash path (measured live 2026-11-29).
        assert!(p.cloudflared_exe().ends_with("cloudflared/cloudflared.exe"));
    }
}
