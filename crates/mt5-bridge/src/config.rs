//! Boot-time remote configuration (09-06): POST `/api/me/mt5/paired/{id}/config` with the
//! bridge's own BRIDGE_TOKEN — the same credential the announce loop presents. One attempt at
//! boot: any failure logs exactly one line and the bridge boots without Rustrak (expected
//! pre-pair; the pair flow's restart re-fetches). No retry loop: the supervisor's `select!`
//! shape (L-062) and the announce backoff stay untouched.
//!
//! Precedence for the DSN: `RUSTRAK_DSN_MT5_BRIDGE` from bridge.env (the dev-box override,
//! L-063's forward-slash rule) over the hub's fetched value over none. The environment name
//! resolves the same way. sentry is error-only by construction: the compiled features carry
//! no tracing/logs bridge, so only the panic hook and explicit error captures leave the
//! process — the AGENTS.md error-only rule holds without a filter layer.

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;

/// The main binary's log line: `YYYY-MM-DD HH:MM:SS UTC` then the fields.
fn log(args: fmt::Arguments<'_>) {
    let stamp = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC");
    println!("{stamp} {args}");
}

/// The remote config the hub serves a proven bridge (09-06). Both fields optional: the hub
/// may carry no RUSTRAK keys, and a null field means "nothing to configure" — the bridge
/// boots without Rustrak.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteConfig {
    pub rustrak_dsn: Option<String>,
    pub rustrak_environment: Option<String>,
}

/// The config-fetch seam, injected like the Announcer (D-036); tests script the answers.
pub trait ConfigFetcher: Send + Sync + 'static {
    /// POST the config request. `Ok(Some(..))` for a served config; `Ok(None)` when the hub
    /// answered anything else (401 pre-pair, 404 unpaired, 5xx); `Err` for transport or
    /// parse failures. The caller logs once either way — the trait never logs.
    fn fetch(
        &self,
        hub_origin: &str,
        bridge_id: &str,
        token: &str,
    ) -> impl Future<Output = Result<Option<RemoteConfig>, String>> + Send;
}

/// The production impl: one POST per fetch over the workspace reqwest (rustls, D-005's pin;
/// no new dependency beyond sentry itself).
pub struct HubConfig {
    client: reqwest::Client,
}

impl HubConfig {
    /// One client for the bridge's life: reqwest pools connections; the 30 s timeout mirrors
    /// the Announcer's — a hung hub costs at most one boot delay of 30 s, never a stuck loop.
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .expect("reqwest client builds without hooks"),
        }
    }
}

impl Default for HubConfig {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize)]
struct ConfigView {
    rustrak_dsn: Option<String>,
    rustrak_environment: Option<String>,
}

impl ConfigFetcher for HubConfig {
    fn fetch(
        &self,
        hub_origin: &str,
        bridge_id: &str,
        token: &str,
    ) -> impl Future<Output = Result<Option<RemoteConfig>, String>> + Send {
        let url = format!("{hub_origin}/api/me/mt5/paired/{bridge_id}/config");
        let body = serde_json::json!({ "token": token });
        let client = self.client.clone();
        async move {
            let answer = client
                .post(url)
                .json(&body)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !answer.status().is_success() {
                return Ok(None);
            }
            let view: ConfigView = answer.json().await.map_err(|e| e.to_string())?;
            Ok(Some(RemoteConfig {
                // A blank field is no configuration, same as the hub's own empty-is-absent rule.
                rustrak_dsn: view.rustrak_dsn.filter(|s| !s.trim().is_empty()),
                rustrak_environment: view.rustrak_environment.filter(|s| !s.trim().is_empty()),
            }))
        }
    }
}

/// The boot-time fetch: idle when unpaired (one quiet line, the announce loop's shape),
/// exactly one log line on any failure, no retry. `None` unless the hub served a config to
/// a proven bridge.
pub async fn fetch_at_boot<F: ConfigFetcher>(
    fetcher: &F,
    hub_origin: Option<&str>,
    bridge_id: Option<&str>,
    token: Option<&str>,
) -> Option<RemoteConfig> {
    let (hub, id, token) = match (hub_origin, bridge_id, token) {
        (Some(h), Some(i), Some(t)) => (h, i, t),
        _ => {
            log(format_args!(
                "config idle: HUB_ORIGIN or BRIDGE_ID unset (not paired)"
            ));
            return None;
        }
    };
    match fetcher.fetch(hub, id, token).await {
        Ok(Some(rc)) => Some(rc),
        Ok(None) => {
            log(format_args!(
                "config: the hub served no config for this bridge"
            ));
            None
        }
        Err(e) => {
            log(format_args!("config fetch failed: {e}"));
            None
        }
    }
}

/// Scrubs every stored secret's occurrences out of the event's free text before it leaves
/// the process (09-06 AC-5). Covers the fields the bridge's own captures carry: the message
/// (`capture_message`) and each exception's value (the panic hook). Extra attrs are
/// structured keys the bridge never writes, so nothing there can quote a secret verbatim.
fn redact_event(event: &mut sentry::protocol::Event<'static>, needles: &[String]) {
    for n in needles {
        if n.len() < 8 {
            continue; // a short needle would mangle unrelated text without protecting much
        }
        if let Some(msg) = event.message.take() {
            event.message = Some(msg.replace(n.as_str(), "[redacted]"));
        }
        for exc in &mut event.exception {
            if let Some(v) = exc.value.take() {
                exc.value = Some(v.replace(n.as_str(), "[redacted]"));
            }
        }
    }
}

/// Installs the AC-5 scrubber onto any options builder — `init_sentry` and the pipeline
/// test share it, so the test wires exactly what production wires.
fn install_redaction(options: &mut sentry::ClientOptions, secrets: &[String]) {
    let needles: Vec<String> = secrets.to_vec();
    options.before_send = Some(Arc::new(move |mut event| {
        redact_event(&mut event, &needles);
        Some(event)
    }));
}

/// The sentry init, error-only (09-06): panic hook + explicit error captures, no logs or
/// metrics bridge compiled in. `None` when there is no DSN (an offline boot — expected
/// pre-pair; the pair flow's restart re-fetches).
pub fn init_sentry(
    dsn: Option<String>,
    environment: Option<String>,
    secrets: &[String],
) -> Option<sentry::ClientInitGuard> {
    let dsn = dsn.filter(|s| !s.trim().is_empty())?;
    let mut options = sentry::ClientOptions::default();
    options.release = sentry::release_name!();
    options.environment = Some(
        environment
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "local".to_string())
            .into(),
    );
    install_redaction(&mut options, secrets);
    Some(sentry::init((Some(dsn), options)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// A scripted fetcher: pops the next answer per call (default a served config), counts.
    struct Fake {
        script: Mutex<VecDeque<Result<Option<RemoteConfig>, String>>>,
        calls: Mutex<usize>,
    }

    impl Fake {
        fn new(script: Vec<Result<Option<RemoteConfig>, String>>) -> Self {
            Self {
                script: Mutex::new(script.into()),
                calls: Mutex::new(0),
            }
        }

        fn calls(&self) -> usize {
            *self.calls.lock().unwrap()
        }
    }

    impl ConfigFetcher for Fake {
        fn fetch(
            &self,
            _hub_origin: &str,
            _bridge_id: &str,
            _token: &str,
        ) -> impl Future<Output = Result<Option<RemoteConfig>, String>> + Send {
            *self.calls.lock().unwrap() += 1;
            let next = self
                .script
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(Some(RemoteConfig {
                    rustrak_dsn: Some("https://ingest.example/9".to_string()),
                    rustrak_environment: Some("production".to_string()),
                })));
            async move { next }
        }
    }

    fn served() -> RemoteConfig {
        RemoteConfig {
            rustrak_dsn: Some("https://ingest.example/9".to_string()),
            rustrak_environment: Some("production".to_string()),
        }
    }

    /// 09-06 AC-3: what the hub serves reaches the caller, fields intact.
    #[tokio::test]
    async fn serves_what_the_hub_sent() {
        let f = Fake::new(vec![]);
        let rc = fetch_at_boot(&f, Some("https://hub.example"), Some("id-1"), Some("tok"))
            .await
            .expect("a config");
        assert_eq!(rc, served());
        assert_eq!(f.calls(), 1);
    }

    /// 09-06 AC-3: unpaired idles with no fetch at all — the boot continues without Rustrak.
    #[tokio::test]
    async fn unpaired_idles_without_a_fetch() {
        for (hub, id) in [(None, Some("id")), (Some("https://hub"), None)] {
            let f = Fake::new(vec![]);
            let rc = fetch_at_boot(&f, hub, id, Some("tok")).await;
            assert!(rc.is_none(), "{hub:?} {id:?}: no config");
            assert_eq!(f.calls(), 0, "{hub:?} {id:?}: no fetch was made");
        }
    }

    /// 09-06 AC-3: a hub refusal is one quiet None — no retry loop (the announce loop owns
    /// retries; this fetch happens once).
    #[tokio::test]
    async fn a_hub_refusal_is_one_quiet_none() {
        let f = Fake::new(vec![Ok(None)]);
        let rc = fetch_at_boot(&f, Some("https://hub"), Some("id"), Some("tok")).await;
        assert!(rc.is_none());
        assert_eq!(f.calls(), 1, "exactly one attempt");
    }

    /// 09-06 AC-3: a transport or parse failure is one logged None, no retry.
    #[tokio::test]
    async fn a_transport_failure_is_one_quiet_none() {
        let f = Fake::new(vec![Err("connection refused".to_string())]);
        let rc = fetch_at_boot(&f, Some("https://hub"), Some("id"), Some("tok")).await;
        assert!(rc.is_none());
        assert_eq!(f.calls(), 1, "exactly one attempt");
    }

    /// 09-06 AC-5: the mask runs on the exact stage production wires — `install_redaction`
    /// is what `init_sentry` installs as `before_send`, and the test drives that closure
    /// directly. sentry 0.49's in-memory helper takes no options, so this closure-level
    /// capture is the strongest pipeline proof its API offers; the live-ingest proof is
    /// AC-4's real event in the mt5-bridge project.
    #[test]
    fn the_before_send_stage_masks_the_stored_secrets() {
        let token = "bridge-secret-token-123";
        let dsn_value = "https://ingest-secret.example/42";
        let mut options = sentry::ClientOptions::default();
        install_redaction(&mut options, &[token.to_string(), dsn_value.to_string()]);
        let scrub = options.before_send.expect("the scrubber is installed");
        let mut event = sentry::protocol::Event::new();
        event.message = Some(format!("boot panic: token={token} dsn={dsn_value}"));
        let out = scrub(event).expect("the event is kept");
        let text = format!("{:?}", out.message);
        assert!(!text.contains(token), "the token never lands: {text}");
        assert!(!text.contains(dsn_value), "the DSN never lands: {text}");
        assert!(text.contains("[redacted]"), "the mask ran: {text}");
    }

    /// The redaction covers the panic-hook shape too: an exception value, not a message.
    #[test]
    fn the_panic_hook_shape_is_masked() {
        let token = "bridge-secret-token-123";
        let mut event = sentry::protocol::Event::new();
        event.exception = sentry::protocol::Values::from(vec![sentry::protocol::Exception {
            ty: "Panic".into(),
            value: Some(format!("unwinding with token={token} in scope")),
            ..Default::default()
        }]);
        redact_event(&mut event, &[token.to_string()]);
        let text = format!("{event:?}");
        assert!(!text.contains(token), "the token never lands: {text}");
        assert!(text.contains("[redacted]"), "the mask ran: {text}");
    }
}
