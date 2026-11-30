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
    /// The periodic replay interval in seconds: how often the current URL re-announces even when
    /// unchanged, keeping the hub's row fresh and clearing a refusal a flaky dial left behind.
    pub refresh_secs: u64,
}

/// Retry backoff: 5s, 15s, 60s, then the 300s cap. `attempt` is 1-based; a 2xx resets it (the
/// next URL change starts fresh).
const ANNOUNCE_BACKOFF_SECS: [u64; 4] = [5, 15, 60, 300];

/// How often the current URL replays to the hub even when nothing changed: the replay keeps the
/// hub's row fresh (a flaky dial can leave it stale) and clears a refusal the bounded retry gave
/// up on (the owner's 2026-11-30 ask: "every message is fresh and clear"). The hub answers an
/// unchanged URL with a 200 replay — no tunnel network call.
pub const REFRESH_ANNOUNCE_SECS: u64 = 1800;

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
                // The hub's dial of a JUST-PUBLISHED quick-tunnel URL can land before the edge
                // route is live — measured twice live (2026-11-29/30): the same URL announces
                // 200 within a minute. Bounded retry with the same backoff; the refusal is
                // recorded each attempt so the card shows the last cause. After the cap, the
                // next URL change or a bridge restart retries again.
                let cause = format!("hub refused the tunnel URL {url} (422)");
                record(file, Some(cause.clone()));
                log(format_args!(
                    "{cause}; attempt {attempt}, retrying in {} s",
                    backoff_secs(attempt)
                ));
                // The cap is high because the failure is edge-routing flakiness, not a bad URL:
                // the same URL answered 502 five times from the host vantage while serving 401
                // from two others (2026-11-30). Eight attempts span ~16 minutes of backoff.
                if attempt >= 8 {
                    return Outcome::Refused;
                }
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
/// change, plus a periodic replay of the current URL. Empty URLs (a dead tunnel) pass through
/// unannounced. 401/404 ends the loop.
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
    // The periodic replay keeps every message fresh: the hub's row is re-pointed even when a
    // flaky dial left it stale (the hub answers an unchanged URL with a 200 replay — no network
    // call), and a successful replay clears the state file's last refusal (the owner's 2026-11-30
    // ask: "every message is fresh and clear"). A stable tunnel stops announcing its URL;
    // without this tick its record would age out and the stale refusal would sit forever.
    let mut refresh = tokio::time::interval(Duration::from_secs(cfg.refresh_secs));
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // Interval's first tick completes immediately: consume it, or the select below would
    // announce the current URL again right after the seed (the ordering chaos the tests caught).
    refresh.tick().await;
    loop {
        tokio::select! {
            changed = rx.changed() => {
                if changed.is_err() {
                    return; // the supervisor is gone: the bridge is shutting down
                }
                // borrow_and_update FIRST: without it the unchanged-url `continue` below leaves
                // the change unseen, changed() fires again instantly, and the select spins —
                // the periodic tick would starve (the tests caught exactly that).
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
            _ = refresh.tick() => {
                let url = rx.borrow().url.clone();
                if url.is_empty() {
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
            // Large enough that no clock advance in these tests fires a periodic tick: the
            // announces under test come from the seed and the watch changes only.
            refresh_secs: 3600,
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

    /// A 422 on a JUST-PUBLISHED URL is usually the tunnel not edge-ready yet: bounded retry
    /// with backoff, the refusal recorded per attempt, and the success clears it. Measured live
    /// 2026-11-29/30: the same URL announced 422 then 200 within a minute.
    #[tokio::test(start_paused = true)]
    async fn a_422_retries_with_backoff_and_clears_on_success() {
        let file = temp_file("refused");
        let fake = Fake::new(vec![Ok(422), Ok(200)]);
        let calls = fake.calls();
        let (_, rx) = watch_at("https://bad.trycloudflare.com");
        tokio::spawn(run(fake, cfg(&file), rx));

        wait_calls(&calls, 1).await;
        let recorded = load_tunnel(&file);
        assert_eq!(
            recorded.last_error.as_deref(),
            Some("hub refused the tunnel URL https://bad.trycloudflare.com (422)")
        );
        assert_eq!(recorded.url, "", "the tunnel's fields stay untouched");

        tokio::time::advance(Duration::from_secs(5)).await;
        wait_calls(&calls, 2).await;
        // The record lands a beat after the call resolves: poll for it instead of racing.
        for _ in 0..40 {
            if load_tunnel(&file).last_error.is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(
            load_tunnel(&file).last_error,
            None,
            "success clears the record"
        );
    }

    /// The periodic replay: a stable tunnel re-announces its current URL on the tick — the hub's
    /// row stays fresh and a stale refusal clears even when no URL change ever arrives. Real
    /// time: the paused clock's auto-advance fights the interval here, and one second is short
    /// enough to run plainly.
    #[tokio::test]
    async fn the_periodic_replay_refreshes_a_stale_tunnel_record() {
        let file = temp_file("stale");
        std::fs::write(
            &file,
            r#"{"url":"https://stable.trycloudflare.com","updated_at":1,"respawns":0,"last_error":null}"#,
        )
        .unwrap();
        let fake = Fake::new(vec![Ok(200), Ok(200)]);
        let calls = fake.calls();
        // Keep the sender alive: a dropped sender closes the watch, and the run loop exits on
        // the closed watch before the periodic tick could ever fire.
        let (_keep_tx, rx) = watch_at("https://stable.trycloudflare.com");
        let mut test_cfg = cfg(&file);
        test_cfg.refresh_secs = 1;
        tokio::spawn(run(fake, test_cfg, rx));

        wait_calls(&calls, 1).await; // the seed announce (its success clears the file)
                                     // A flaky dial's leftover: the refusal sits in the file after the seed's record.
        tokio::time::sleep(Duration::from_millis(100)).await;
        std::fs::write(
            &file,
            r#"{"url":"https://stable.trycloudflare.com","updated_at":2,"respawns":0,"last_error":"hub refused the tunnel URL https://stable.trycloudflare.com (422)"}"#,
        )
        .unwrap();
        // The periodic replay (the 1 s tick) announces the unchanged URL: the hub's 200 replay
        // clears the planted refusal — the message the panel shows is fresh again.
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if load_tunnel(&file).last_error.is_none() {
                break;
            }
        }
        assert!(
            calls.lock().unwrap().len() >= 2,
            "the periodic replay announced"
        );
        assert_eq!(
            load_tunnel(&file).last_error,
            None,
            "the replay cleared the stale refusal"
        );
        assert_eq!(
            load_tunnel(&file).url,
            "https://stable.trycloudflare.com",
            "the tunnel's fields stay untouched"
        );
    }

    /// Eight refused attempts exhaust the bounded retry: the refusal stands until the next URL
    /// change or a bridge restart retries the seed.
    #[tokio::test(start_paused = true)]
    async fn a_422_gives_up_after_eight_attempts() {
        let file = temp_file("refused");
        let fake = Fake::new(vec![Ok(422); 8]);
        let calls = fake.calls();
        let (_, rx) = watch_at("https://bad.trycloudflare.com");
        tokio::spawn(run(fake, cfg(&file), rx));

        wait_calls(&calls, 1).await;
        for (n, secs) in [5u64, 15, 60, 300, 300, 300, 300].into_iter().enumerate() {
            tokio::time::advance(Duration::from_secs(secs)).await;
            wait_calls(&calls, n + 2).await;
        }
        tokio::time::advance(Duration::from_secs(300)).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(calls.lock().unwrap().len(), 8, "the cap stops the retries");
        assert!(load_tunnel(&file)
            .last_error
            .as_deref()
            .unwrap()
            .contains("(422)"));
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
