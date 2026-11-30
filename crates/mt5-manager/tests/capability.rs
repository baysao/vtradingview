//! The capability file is this phase's security boundary (ROADMAP gate: "the app's own
//! capabilities stay as locked down as the v0.2 shell's"), so it gets a test that fails when the
//! boundary widens — not a comment asking future readers to be careful.
//!
//! It asserts the *manifest*, not a live invoke (a live invoke needs a running window, which CI
//! does not have). The live half is 09-02-SUMMARY.md's look pass.
//!
//! Mirrors crates/desktop/tests/capability.rs, with one deliberate difference: that shell's
//! capability is REMOTE-scoped (`remote.urls: https://vtradingview.com/*`) because it loads the
//! hosted page. This app never loads a remote page, so its capability is local-only and the test
//! asserts the absence of a remote block.

use std::path::PathBuf;

fn capability() -> serde_json::Value {
    // CARGO_MANIFEST_DIR is the crate root, so this works from any cwd.
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("capabilities/manager.json");
    let raw = std::fs::read_to_string(&path).expect("capabilities/manager.json is readable");
    serde_json::from_str(&raw).expect("capabilities/manager.json is valid JSON")
}

fn config() -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tauri.conf.json");
    let raw = std::fs::read_to_string(&path).expect("tauri.conf.json is readable");
    serde_json::from_str(&raw).expect("tauri.conf.json is valid JSON")
}

fn permissions() -> Vec<String> {
    capability()["permissions"]
        .as_array()
        .expect("permissions is an array")
        .iter()
        .map(|p| p.as_str().expect("a permission is a string").to_string())
        .collect()
}

#[test]
fn the_local_window_gets_exactly_the_app_commands() {
    // AC-2's list, in the order the plans named them: 09-02's seven, then 09-04's three app-meta
    // commands, then the webview fault reporter. A superset is the defect this test exists for:
    // one more permission is one more thing a compromised page could call.
    assert_eq!(
        permissions(),
        vec![
            "allow-pair".to_string(),
            "allow-install".to_string(),
            "allow-control".to_string(),
            "allow-status".to_string(),
            "allow-revoke".to_string(),
            // Read-only: one HTTPS POST that carries the token to the terminal's own loopback
            // endpoint and reports the answer. It installs nothing, writes nothing and holds no state,
            // which is why it is allowed to exist beside the five that act.
            "allow-check-mcp".to_string(),
            // A read of the install's own in-memory progress snapshot: no side effect, no state
            // written, and the only way the panel can show a bar without an event bus (AC-2).
            "allow-install-progress".to_string(),
            // 09-04's app-meta surface plus the 09-07 updater split: a clipped-string OS toast,
            // the check, the automatic download (progress polled, bytes staged in memory), and
            // the click-gated apply. No file, shell or event surface; the plugin crate is touched
            // only from app.rs behind these five commands.
            "allow-notify".to_string(),
            "allow-check-update".to_string(),
            "allow-download-update".to_string(),
            "allow-update-progress".to_string(),
            "allow-apply-update".to_string(),
            // The webview fault reporter: a clipped-string capture of an uncaught JS error or
            // rejection. It writes nothing and touches nothing — it only forwards what the panel
            // already saw to Rustrak.
            "allow-report-event".to_string(),
            // The running version the panel paints over its static build-time line.
            "allow-app-version".to_string(),
            // Branding (09-07): the config-driven display name and logos as data URLs — bytes
            // only, no file path reaches the webview.
            "allow-branding".to_string(),
            // The verified token's one-key save into bridge.env (09-07, owner ask): idempotent,
            // everything else in the file stays byte-identical.
            "allow-save-mcp-token".to_string(),
            // The startup restore (the owner's upgrade complaint): what the last install left
            // behind, with the MCP verdicts probed server-side — the token never crosses IPC.
            "allow-installed-config".to_string(),
            // The operator's bug report (0.3.16): one Rustrak event of the panel's own state.
            // The facts struct carries no Secret field, so the report structurally cannot leak a
            // token or a revoke code.
            "allow-bug-report".to_string(),
        ]
    );
}

#[test]
fn no_plugin_or_core_permission_reaches_the_webview() {
    for p in permissions() {
        assert!(
            !p.starts_with("plugin:") && !p.starts_with("core:"),
            "{p} would hand the webview a plugin or core surface (fs, shell, opener, clipboard, \
             http, event bus are all out by AC-2)"
        );
    }
}

#[test]
fn the_capability_is_local_and_not_remote() {
    let cap = capability();
    assert_eq!(
        cap["local"],
        serde_json::Value::Bool(true),
        "the manager's window is app-local; without this the grant would not apply to it"
    );
    assert!(
        cap.get("remote").is_none(),
        "a remote block would mean this app loads a foreign origin, which it must never do \
         (contrast crates/desktop/capabilities/hub.json, which is remote-scoped by design)"
    );
}

#[test]
fn the_grant_targets_the_one_window() {
    let windows: Vec<String> = capability()["windows"]
        .as_array()
        .expect("windows is an array")
        .iter()
        .map(|w| w.as_str().expect("a window label is a string").to_string())
        .collect();
    assert_eq!(windows, vec!["main".to_string()]);
}

#[test]
fn the_config_loads_no_remote_url_and_grants_no_global_tauri_object() {
    let cfg = config();
    assert_eq!(
        cfg["app"]["withGlobalTauri"],
        serde_json::Value::Bool(false),
        "the friendly global namespace is off; the ACL is the boundary and a global object invites \
         scripts to try it"
    );
    assert_eq!(cfg["build"]["frontendDist"], "ui");
    // `$schema` is a tooling URL, not something the app loads; everything the runtime reads must be
    // free of remote origins.
    for section in ["app", "build", "bundle"] {
        let text = serde_json::to_string(&cfg[section]).expect("serialises");
        assert!(
            !text.contains("http://") && !text.contains("https://"),
            "the manager's {section} config names no remote origin: {text}"
        );
    }
    let caps: Vec<String> = cfg["app"]["security"]["capabilities"]
        .as_array()
        .expect("capabilities is an array")
        .iter()
        .map(|c| c.as_str().expect("a capability id").to_string())
        .collect();
    assert_eq!(caps, vec!["manager".to_string()], "exactly one capability");
}

#[test]
fn the_identifier_and_product_name_do_not_collide_with_the_v02_shell() {
    // A shared identifier would make the two installers overwrite each other's uninstall entry.
    let cfg = config();
    assert_eq!(cfg["identifier"], "com.vtradingview.bridgemanager");
    assert_ne!(cfg["productName"], "VTradingView");
}

#[test]
fn the_ui_shows_the_shipped_version() {
    // The panel hardcodes the version in two places (the updates card and the footer); the 0.3.2
    // cut shipped with both still reading 0.3.1 — display-only drift, but one that recurs at
    // every bump unless a gate bites. DEBT-048's anchor pattern: assert the artifact carries the
    // conf's version. (The runtime version itself is off the table for the UI — the updater's
    // own comparison uses it, and a core:app permission is exactly what the test above forbids.)
    let version = config()["version"]
        .as_str()
        .expect("tauri.conf.json has a version")
        .to_string();
    let ui =
        std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/index.html"))
            .expect("ui/index.html is readable");
    for needle in [
        format!("<span class=\"v\" id=\"upd-current\">{version}</span>"),
        // The footer's name paints over from the branding config; the shipped version must still
        // be adjacent to it in the static markup.
        format!("<span class=\"brand-name\">BridgeManager</span> {version}"),
    ] {
        assert!(
            ui.contains(&needle),
            "ui/index.html must show the shipped version {version}: missing {needle:?}"
        );
    }
}

#[test]
fn mutation_control_the_permission_list_is_read_from_the_file_not_a_constant() {
    // Proves the assertions above bite: a widened file must change what `permissions()` returns.
    // (The real mutation is recorded in the SUMMARY: add one permission, watch this suite fail.)
    let perms = permissions();
    // 10-03's arithmetic: 15 grants minus the retired trio (tunnel-login, tunnel-login-state,
    // open-url) and the reverted callback surface (pair-callback-peek) = 13; 0.3.16 adds
    // bug-report = 14; 09-07's updater split trades install-update for download-update,
    // update-progress and apply-update = 16; branding (config-driven name + logos) = 17; the
    // verified token's one-key save = 18. Every grant is a command permission: no plugin surface
    // remains (the tray added none — Rust-side).
    let allows = perms.iter().filter(|p| p.starts_with("allow-")).count();
    assert_eq!(allows, 18);
    assert_eq!(perms.len(), 18, "18 allow-* grants, no plugin surface");
    assert!(perms.iter().all(|p| p.starts_with("allow-")));
}
