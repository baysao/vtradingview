//! Re-announce the current tunnel URL to the hub: POST `/api/me/mt5/paired/{id}/announce`
//! (10-01's contract) with the bridge's own BRIDGE_TOKEN. Retry forever on transient answers;
//! stop only when the hub says this bridge no longer exists (401/404) — retrying against a
//! revoked row is noise, and the repair is re-pairing, not backoff. A 422 (the hub vetted the
//! URL and refused) lands in `.bridge_tunnel`'s last_error while serving continues.

use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::sync::watch;

use crate::tunnel::{load_tunnel, TunnelState};

/// The main binary's log line: `YYYY-MM-DD HH:MM:SS UTC` then the fields.
fn log(args: fmt::Arguments<'_>) {
    let stamp = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC");
    println!("{stamp} {args}");
}

/// The bridge token as an opaque value: `Debug` never shows it and it is never written to the
/// state file or a log line.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(****)")
    }
}

/// The announce seam: injected like Mcp (D-036); tests script the answers.
pub trait Announcer: Send + Sync + 'static {
    /// POST the announce body. `Ok(status)` for any HTTP answer; `Err` for transport.
    fn announce(
        &self,
        hub_origin: &str,
        bridge_id: &str,
        token: &str,
        tunnel_url: &str,
    ) -> impl Future<Output = Result<u16, String>> + Send;
}

/// The production impl: one POST per announce over the workspace reqwest (rustls, D-005's pin;
/// no new dependency).
pub struct HubAnnounce {
    client: reqwest::Client,
}

impl HubAnnounce {
    /// One client for the bridge's life: reqwest pools connections; the 30 s timeout turns a
    /// hung hub into a transport error (and a retry) instead of a stuck loop.
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .expect("reqwest client builds without hooks"),
        }
    }
}

impl Default for HubAnnounce {
    fn default() -> Self {
        Self::new()
    }
}

impl Announcer for HubAnnounce {
    fn announce(
        &self,
        hub_origin: &str,
        bridge_id: &str,
        token: &str,
        tunnel_url: &str,
    ) -> impl Future<Output = Result<u16, String>> + Send {
        let url = format!("{hub_origin}/api/me/mt5/paired/{bridge_id}/announce");
        let body = serde_json::json!({ "token": token, "url": tunnel_url });
        let client = self.client.clone();
        async move {
            let answer = client
                .post(url)
                .json(&body)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            Ok(answer.status().as_u16())
        }
    }
}

/// The loop's configuration; every identity key optional — absent means idle (unpaired is not
/// an error; no log spam beyond one quiet line).
#[derive(Clone, Debug)]
pub struct AnnounceConfig {
    /// HUB_ORIGIN (10-03's install writes it).
    pub hub_origin: Option<String>,
    /// BRIDGE_ID (10-03's pair writes it; absent until paired).
    pub bridge_id: Option<String>,
    /// The bridge's own BRIDGE_TOKEN, as a Secret: never logged, never in the state file.
    pub token: Option<Secret>,
    /// The `.bridge_tunnel` path: a 422 lands in the file's last_error. Interface deviation
    /// from the plan's sketch (which carried no path); without it AC-2's record is unsatisfiable.
    pub state_file: PathBuf,
}

/// Retry backoff: 5s, 15s, 60s, then the 300s cap. `attempt` is 1-based; a 2xx resets it (the
/// next URL change starts fresh).
const ANNOUNCE_BACKOFF_SECS: [u64; 4] = [5, 15, 60, 300];

fn backoff_secs(attempt: u64) -> u64 {
    ANNOUNCE_BACKOFF_SECS[(attempt.saturating_sub(1) as usize).min(ANNOUNCE_BACKOFF_SECS.len() - 1)]
}

/// Rewrite the file's last_error, keeping the tunnel's fields (the file is shared status
/// between the two side-band tasks; the announce loop never publishes on the watch).
fn record(file: &Path, last_error: Option<String>) {
    let mut state = load_tunnel(file);
    state.last_error = last_error;
    if let Err(e) = serde_json::to_vec(&state)
        .map_err(|e| e.to_string())
        .and_then(|bytes| std::fs::write(file, bytes).map_err(|e| e.to_string()))
    {
        log(format_args!("bridge_tunnel write failed: {e}"));
    }
}

/// One announce settled with capped-backoff retries on transient answers.
enum Outcome {
    /// 2xx: the hub row points at the URL.
    Announced,
    /// 422 recorded in the state file; the hub refused this URL.
    Refused,
    /// 401/404: the row is gone or unpaired; re-pairing is the repair.
    Unpaired,
}

async fn announce_with_retry<A: Announcer>(
    announcer: &A,
    hub: &str,
    id: &str,
    token: &str,
    url: &str,
    file: &Path,
) -> Outcome {
    let mut attempt: u64 = 0;
    loop {
        attempt += 1;
        match announcer.announce(hub, id, token, url).await {
            Ok(status) if (200..300).contains(&status) => {
                record(file, None);
                return Outcome::Announced;
            }
            Ok(status @ (401 | 404)) => {
                log(format_args!(
                    "hub says this bridge is unpaired ({status}); announce stops until re-pairing"
                ));
                return Outcome::Unpaired;
            }
            Ok(422) => {
                let cause = format!("hub refused the tunnel URL {url} (422)");
                record(file, Some(cause.clone()));
                log(format_args!("{cause}"));
                return Outcome::Refused;
            }
            // Anything unclassified (transport, 5xx, 503, a stray 4xx) is transient: capped
            // backoff, retry forever. The loop never spins hot.
            answer => {
                log(format_args!(
                    "announce attempt {attempt} transient: {answer:?}; retrying in {} s",
                    backoff_secs(attempt)
                ));
            }
        }
        tokio::time::sleep(Duration::from_secs(backoff_secs(attempt))).await;
    }
}

/// The re-announce loop: once at startup with the last-known file URL, then on every watch
/// change. Empty URLs (a dead tunnel) pass through unannounced. 401/404 ends the loop.
pub async fn run<A: Announcer>(
    announcer: A,
    cfg: AnnounceConfig,
    tunnel: watch::Receiver<TunnelState>,
) {
    let (Some(hub), Some(id), Some(token)) = (cfg.hub_origin, cfg.bridge_id, cfg.token) else {
        log(format_args!(
            "announce idle: HUB_ORIGIN or BRIDGE_ID unset (not paired)"
        ));
        return;
    };
    let mut rx = tunnel;
    // Seed: the last-known file URL from a previous run. The hub vets it honestly — a stale
    // URL answers 422 and lands in last_error; a live one replays 200.
    let seed = load_tunnel(&cfg.state_file).url;
    let mut last_announced = match seed.as_str() {
        "" => None,
        url => {
            match announce_with_retry(&announcer, &hub, &id, token.expose(), url, &cfg.state_file)
                .await
            {
                Outcome::Unpaired => return,
                _ => Some(url.to_string()),
            }
        }
    };
    loop {
        if rx.changed().await.is_err() {
            return; // the supervisor is gone: the bridge is shutting down
        }
        let url = rx.borrow_and_update().url.clone();
        if url.is_empty() || last_announced.as_deref() == Some(url.as_str()) {
            continue;
        }
        match announce_with_retry(&announcer, &hub, &id, token.expose(), &url, &cfg.state_file)
            .await
        {
            Outcome::Unpaired => return,
            _ => last_announced = Some(url),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    /// A scripted announcer: pops the next answer per call (default 200), records the calls.
    struct Fake {
        script: Arc<Mutex<VecDeque<Result<u16, String>>>>,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl Fake {
        fn new(script: Vec<Result<u16, String>>) -> Self {
            Self {
                script: Arc::new(Mutex::new(script.into())),
                calls: Arc::new(Mutex::new(vec![])),
            }
        }

        fn calls(&self) -> Arc<Mutex<Vec<String>>> {
            self.calls.clone()
        }
    }

    impl Announcer for Fake {
        fn announce(
            &self,
            hub_origin: &str,
            bridge_id: &str,
            _token: &str,
            tunnel_url: &str,
        ) -> impl Future<Output = Result<u16, String>> + Send {
            let calls = self.calls.clone();
            let script = self.script.clone();
            async move {
                calls
                    .lock()
                    .unwrap()
                    .push(format!("{hub_origin} {bridge_id} {tunnel_url}"));
                script.lock().unwrap().pop_front().unwrap_or(Ok(200))
            }
        }
    }

    fn cfg(file: &Path) -> AnnounceConfig {
        AnnounceConfig {
            hub_origin: Some("https://hub.example".to_string()),
            bridge_id: Some("bridge-1".to_string()),
            token: Some(Secret::new("tok")),
            state_file: file.to_path_buf(),
        }
    }

    fn unpaired(mut cfg: AnnounceConfig, key: &str) -> AnnounceConfig {
        if key == "hub" {
            cfg.hub_origin = None;
        } else {
            cfg.bridge_id = None;
        }
        cfg
    }

    /// A watch whose receiver counts `url` as a real change (tokio's watch does not treat the
    /// initial value as one).
    fn watch_at(url: &str) -> (watch::Sender<TunnelState>, watch::Receiver<TunnelState>) {
        let (tx, rx) = watch::channel(TunnelState::default());
        if !url.is_empty() {
            tx.send_modify(|s| s.url = url.to_string());
        }
        (tx, rx)
    }

    fn temp_file(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mt5b-announce-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(".bridge_tunnel")
    }

    /// Poll until the fake has recorded `n` calls (the loop runs in a spawned task).
    async fn wait_calls(calls: &Mutex<Vec<String>>, n: usize) {
        for _ in 0..300 {
            if calls.lock().unwrap().len() >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!(
            "only {} of {n} calls after 3 s",
            calls.lock().unwrap().len()
        );
    }

    /// AC-2: one announce per URL change (an empty state file seeds nothing).
    #[tokio::test]
    async fn announces_every_url_change() {
        let file = temp_file("changes");
        let fake = Fake::new(vec![]);
        let calls = fake.calls();
        let (tx, rx) = watch_at("https://a.trycloudflare.com");
        tokio::spawn(run(fake, cfg(&file), rx));

        wait_calls(&calls, 1).await;
        assert!(calls.lock().unwrap()[0].ends_with("https://a.trycloudflare.com"));
        tx.send_modify(|s| s.url = "https://b.trycloudflare.com".to_string());
        wait_calls(&calls, 2).await;
        assert!(calls.lock().unwrap()[1].ends_with("https://b.trycloudflare.com"));
        // No announce for a dead tunnel (url "").
        tx.send_modify(|s| s.url = String::new());
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(calls.lock().unwrap().len(), 2, "empty url passes through");
    }

    /// AC-2: the loop announces the last-known file URL at startup, before any watch change.
    #[tokio::test]
    async fn announces_the_last_known_file_url_at_startup() {
        let file = temp_file("seed");
        std::fs::write(
            &file,
            serde_json::to_vec(&TunnelState {
                url: "https://old.trycloudflare.com".to_string(),
                updated_at: 1,
                respawns: 0,
                last_error: None,
            })
            .unwrap(),
        )
        .unwrap();
        let fake = Fake::new(vec![]);
        let calls = fake.calls();
        let (tx, rx) = watch_at("");
        tokio::spawn(run(fake, cfg(&file), rx));

        wait_calls(&calls, 1).await;
        assert!(calls.lock().unwrap()[0].ends_with("https://old.trycloudflare.com"));
        tx.send_modify(|s| s.url = "https://fresh.trycloudflare.com".to_string());
        wait_calls(&calls, 2).await;
        assert!(calls.lock().unwrap()[1].ends_with("https://fresh.trycloudflare.com"));
    }

    /// AC-2: transport and 5xx answers retry with capped backoff until the hub answers 2xx.
    /// The advances pin the backoff progression (5s, then 15s).
    #[tokio::test(start_paused = true)]
    async fn retries_transients_with_capped_backoff() {
        let file = temp_file("transient");
        let fake = Fake::new(vec![Err("connection refused".to_string()), Ok(503)]);
        let calls = fake.calls();
        let (_, rx) = watch_at("https://x.trycloudflare.com");
        tokio::spawn(run(fake, cfg(&file), rx));

        wait_calls(&calls, 1).await;
        tokio::time::advance(Duration::from_secs(5)).await;
        wait_calls(&calls, 2).await;
        tokio::time::advance(Duration::from_secs(15)).await;
        wait_calls(&calls, 3).await;
        assert_eq!(load_tunnel(&file).last_error, None, "success clears");
    }

    /// AC-2: 401/404 stop the loop — exactly one announce, no retries, no log spam.
    #[tokio::test(start_paused = true)]
    async fn stops_on_401_and_404_without_retrying() {
        for status in [401u16, 404] {
            let file = temp_file("unpaired");
            let fake = Fake::new(vec![Ok(status)]);
            let calls = fake.calls();
            let (_, rx) = watch_at("https://gone.trycloudflare.com");
            let handle = tokio::spawn(run(fake, cfg(&file), rx));
            wait_calls(&calls, 1).await;
            // Give any (wrong) retry a chance to fire under the paused clock.
            tokio::time::advance(Duration::from_secs(700)).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert_eq!(
                calls.lock().unwrap().len(),
                1,
                "{status} must stop the loop"
            );
            let _ = handle.await;
        }
    }

    /// AC-2: a 422 lands in the state file's last_error while serving continues; the next
    /// successful announce clears it.
    #[tokio::test]
    async fn records_422_in_the_state_file_then_clears_on_success() {
        let file = temp_file("refused");
        let fake = Fake::new(vec![Ok(422)]);
        let calls = fake.calls();
        let (tx, rx) = watch_at("https://bad.trycloudflare.com");
        tokio::spawn(run(fake, cfg(&file), rx));

        wait_calls(&calls, 1).await;
        let recorded = load_tunnel(&file);
        assert_eq!(
            recorded.last_error.as_deref(),
            Some("hub refused the tunnel URL https://bad.trycloudflare.com (422)")
        );
        assert_eq!(recorded.url, "", "the tunnel's fields stay untouched");

        tx.send_modify(|s| s.url = "https://good.trycloudflare.com".to_string());
        wait_calls(&calls, 2).await;
        assert_eq!(
            load_tunnel(&file).last_error,
            None,
            "success clears the record"
        );
    }

    /// AC-2: absent HUB_ORIGIN or BRIDGE_ID idles quietly — the loop returns, nothing is sent.
    #[tokio::test]
    async fn idles_when_unpaired() {
        let file = temp_file("idle");
        for key in ["hub", "id"] {
            let fake = Fake::new(vec![]);
            let calls = fake.calls();
            let (_, rx) = watch_at("https://a.trycloudflare.com");
            let handle = tokio::spawn(run(fake, unpaired(cfg(&file), key), rx));
            tokio::time::timeout(Duration::from_secs(1), handle)
                .await
                .expect("the loop idles instead of running")
                .expect("the idle loop exits cleanly");
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(
                calls.lock().unwrap().is_empty(),
                "{key} absent: no announce"
            );
        }
    }
}
