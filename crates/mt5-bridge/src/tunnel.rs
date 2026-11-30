//! The tunnel child: spawn cloudflared, discover the trycloudflare URL from its stderr, publish
//! and respawn. Side-band to the four routes: the parity surface answers whether or not
//! cloudflared ever comes up. The seam is injected like `Mcp` (D-036); no real process under
//! test (L-016).

use std::fmt;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitStatus;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

/// The main binary's log line: `YYYY-MM-DD HH:MM:SS UTC` then the fields.
fn log(args: fmt::Arguments<'_>) {
    let stamp = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC");
    println!("{stamp} {args}");
}

/// What lands in `.bridge_tunnel` and on the watch channel. `url` empty = not connected.
/// `last_error` is the announce loop's 422 record; the file is shared status between the two
/// side-band tasks, and the manager reads it for the status card. The token never lands here.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TunnelState {
    /// "" while undiscovered or after a child death; the canonical URL otherwise.
    pub url: String,
    /// Unix seconds of the last transition.
    pub updated_at: i64,
    /// Child exits since the last successful discovery.
    pub respawns: u64,
    /// The hub's refusal from the announce loop; cleared on a successful announce.
    #[serde(default)]
    pub last_error: Option<String>,
}

/// The seam D-036 survives through: supervision injects like Mcp does. Production impl wraps
/// tokio::process; tests script discovery lines and exits. No new runtime dependency.
pub trait TunnelProc: Send + Sync + 'static {
    /// Spawn one cloudflared pointed at the target origin. The impl owns stderr capture.
    fn spawn(
        &self,
        exe: &str,
        target: &str,
    ) -> impl Future<Output = std::io::Result<TunnelChild>> + Send;
}

/// One child: its wait handle and its line-delimited stderr. Any exit is a respawn, never a
/// fault escalation.
pub struct TunnelChild {
    /// Resolves when the child exits (or the wait fails, which respawns the same way).
    pub wait: Pin<Box<dyn Future<Output = std::io::Result<ExitStatus>> + Send>>,
    /// Line-delimited stderr; the URL appears here within seconds of a healthy start.
    pub stderr: mpsc::UnboundedReceiver<String>,
}

/// First `https://<host>.trycloudflare.com` in the line. Substring scan, no regex crate: from
/// the first "https://", take host chars while `[a-z0-9-]`, require a non-empty host and the
/// ".trycloudflare.com" suffix. A trailing slash or path is not returned.
pub fn discover_url(line: &str) -> Option<String> {
    let rest = &line[line.find("https://")? + "https://".len()..];
    let host_end = rest
        .find(|c: char| !matches!(c, 'a'..='z' | '0'..='9' | '-'))
        .unwrap_or(rest.len());
    if host_end == 0 {
        return None;
    }
    let host = &rest[..host_end];
    rest[host_end..]
        .starts_with(".trycloudflare.com")
        .then(|| format!("https://{host}.trycloudflare.com"))
}

/// Respawn backoff: 1s, 2s, 5s, 15s, then the 60s cap. `respawns` is the count after the
/// increment (1-based); a fresh discovery resets it to 0.
const TUNNEL_BACKOFF_SECS: [u64; 5] = [1, 2, 5, 15, 60];

fn backoff_secs(respawns: u64) -> u64 {
    TUNNEL_BACKOFF_SECS[(respawns.saturating_sub(1) as usize).min(TUNNEL_BACKOFF_SECS.len() - 1)]
}

/// `.bridge_tunnel` beside `.bridge_offset`.
pub fn tunnel_file(state_dir: &Path) -> PathBuf {
    state_dir.join(".bridge_tunnel")
}

/// Load-or-default, the `.bridge_offset` contract: missing or malformed keeps the default.
pub fn load_tunnel(file: &Path) -> TunnelState {
    std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Write the state file, then publish on the watch (the offset task's order: write, then send;
/// write failures logged, never fatal).
fn publish(
    tx: &watch::Sender<TunnelState>,
    file: &Path,
    url: String,
    respawns: u64,
    last_error: Option<String>,
) {
    let state = TunnelState {
        url,
        updated_at: chrono::Utc::now().timestamp(),
        respawns,
        last_error,
    };
    if let Err(e) = serde_json::to_vec(&state)
        .map_err(|e| e.to_string())
        .and_then(|bytes| std::fs::write(file, bytes).map_err(|e| e.to_string()))
    {
        log(format_args!("bridge_tunnel write failed: {e}"));
    }
    let _ = tx.send(state);
}

/// The spawn's argv: `cloudflared tunnel --url <origin>` where the origin carries its scheme
/// exactly once. `target` arrives scheme-formatted from `supervise` (`http://{SocketAddr}`); a
/// second `http://` prefix here produced `--url http://http://127.0.0.1:8797` live — cloudflared
/// still announced the edge URL (so `.bridge_tunnel` looked healthy) while every proxied request
/// 502'd (the owner's host, 2026-11-29). The pure builder exists so the real argv has a test.
pub fn tunnel_args(target: &str) -> Vec<String> {
    vec![
        "tunnel".to_string(),
        "--url".to_string(),
        target.to_string(),
    ]
}

/// The real cloudflared child.
pub struct Cloudflared;

impl TunnelProc for Cloudflared {
    fn spawn(
        &self,
        exe: &str,
        target: &str,
    ) -> impl Future<Output = std::io::Result<TunnelChild>> + Send {
        let exe = exe.to_owned();
        let args = tunnel_args(target);
        async move {
            let mut child = Command::new(&exe)
                .args(&args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                // The supervisor owns the child's whole life; a dropped handle kills it.
                .kill_on_drop(true)
                .spawn()?;
            let stderr = child
                .stderr
                .take()
                .ok_or_else(|| std::io::Error::other("cloudflared produced no stderr pipe"))?;
            let (tx, rx) = mpsc::unbounded_channel();
            // Pump stderr into a line channel; the URL is a plain substring scan away.
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
            Ok(TunnelChild {
                wait: Pin::from(Box::new(async move { child.wait().await })),
                stderr: rx,
            })
        }
    }
}

/// The supervisor loop. One task for the bridge's whole life; the child dies with the task
/// (kill-on-drop). Backoff 1/2/5/15/60s, reset on a fresh discovery. `exe: None` idles after
/// one quiet line — the bridge keeps serving without a tunnel, never refusing startup.
pub async fn supervise<P: TunnelProc>(
    proc: P,
    exe: Option<PathBuf>,
    target: SocketAddr,
    state_dir: PathBuf,
    tx: watch::Sender<TunnelState>,
) {
    let Some(exe) = exe else {
        log(format_args!(
            "tunnel idle: CLOUDFLARED_EXE is unset, serving without a tunnel"
        ));
        return;
    };
    let file = tunnel_file(&state_dir);
    let target = format!("http://{target}");
    let mut respawns: u64 = 0;
    loop {
        let child = match proc.spawn(exe.to_string_lossy().as_ref(), &target).await {
            Ok(child) => Some(child),
            Err(e) => {
                log(format_args!("tunnel spawn failed: {e}"));
                None
            }
        };
        if let Some(mut child) = child {
            loop {
                tokio::select! {
                    line = child.stderr.recv() => match line {
                        Some(line) => {
                            if let Some(url) = discover_url(&line) {
                                respawns = 0;
                                // Fresh tunnel, fresh record: a cleared last_error spoke for the
                                // previous URL.
                                publish(&tx, &file, url, 0, None);
                            }
                        }
                        None => break,
                    },
                    exit = &mut child.wait => {
                        match exit {
                            Ok(status) => log(format_args!("tunnel child exited: {status}")),
                            Err(e) => log(format_args!("tunnel wait failed: {e}")),
                        }
                        // The child is gone: leave to the respawn half of the outer loop.
                        break;
                    },
                }
            }
        }
        respawns += 1;
        // A child death is not connected: clear the URL, keep the announce loop's last_error.
        publish(
            &tx,
            &file,
            String::new(),
            respawns,
            load_tunnel(&file).last_error,
        );
        log(format_args!(
            "respawning the tunnel in {} s (respawns {respawns})",
            backoff_secs(respawns)
        ));
        tokio::time::sleep(Duration::from_secs(backoff_secs(respawns))).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    #[test]
    fn discover_url_fixture_table() {
        // A real banner line.
        assert_eq!(
            discover_url("|  https://three-random-words.trycloudflare.com                |")
                .as_deref(),
            Some("https://three-random-words.trycloudflare.com")
        );
        // A line with the URL mid-text.
        assert_eq!(
            discover_url(
                "2026-11-28T14:00:01Z INF Route propagating, it may take a moment \
                 https://abc-def-ghi.trycloudflare.com will be available"
            )
            .as_deref(),
            Some("https://abc-def-ghi.trycloudflare.com")
        );
        // An http:// line (no https:// anywhere).
        assert_eq!(
            discover_url("plain http://host.example.org is refused"),
            None
        );
        // A different domain.
        assert_eq!(discover_url("see https://example.com/docs"), None);
        // An empty host.
        assert_eq!(discover_url("https://.trycloudflare.com"), None);
        // A trailing slash is canonicalized away.
        assert_eq!(
            discover_url("https://foo-bar.trycloudflare.com/").as_deref(),
            Some("https://foo-bar.trycloudflare.com")
        );
        // No URL at all.
        assert_eq!(discover_url("no url at all"), None);
    }

    #[test]
    fn backoff_progression_is_capped() {
        assert_eq!(backoff_secs(1), 1);
        assert_eq!(backoff_secs(2), 2);
        assert_eq!(backoff_secs(3), 5);
        assert_eq!(backoff_secs(4), 15);
        assert_eq!(backoff_secs(5), 60);
        assert_eq!(backoff_secs(9), 60, "the cap");
    }

    #[test]
    fn the_spawn_argv_carries_the_scheme_exactly_once() {
        // The live bug this pins: supervise hands `http://{SocketAddr}` over and the real spawn
        // prefixed a second scheme — `--url http://http://127.0.0.1:8797` — which announced a
        // healthy-looking tunnel that 502'd every origin request.
        assert_eq!(
            tunnel_args("http://127.0.0.1:8797"),
            vec![
                "tunnel".to_string(),
                "--url".to_string(),
                "http://127.0.0.1:8797".to_string()
            ]
        );
    }

    /// An ExitStatus without a real process (`std::process::ExitStatus` has no stable
    /// constructor outside the per-platform ExitStatusExt).
    fn fake_exit() -> ExitStatus {
        #[cfg(windows)]
        {
            use std::os::windows::process::ExitStatusExt;
            ExitStatus::from_raw(0)
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            ExitStatus::from_raw(0)
        }
    }

    /// A scripted process: each spawn returns the next child; children emit their lines and
    /// exit on schedule, or hold stderr open forever. No real process (L-016).
    struct ScriptedChild {
        lines: Vec<String>,
        /// None = stderr stays open and the child never exits.
        die_after: Option<Duration>,
    }

    struct FakeProc {
        children: Mutex<VecDeque<ScriptedChild>>,
    }

    impl TunnelProc for FakeProc {
        async fn spawn(&self, _exe: &str, _target: &str) -> std::io::Result<TunnelChild> {
            let next = self
                .children
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(ScriptedChild {
                    lines: vec![],
                    die_after: Some(Duration::ZERO),
                });
            let (tx, rx) = mpsc::unbounded_channel();
            for line in next.lines {
                tx.send(line).unwrap();
            }
            let wait: Pin<Box<dyn Future<Output = std::io::Result<ExitStatus>> + Send>> =
                match next.die_after {
                    // The dying future owns the stderr end: the channel stays open until the
                    // exit, so the supervisor's None-break never beats the death.
                    Some(after) => {
                        let keep_stderr_open = tx;
                        Pin::from(Box::new(async move {
                            if after > Duration::ZERO {
                                tokio::time::sleep(after).await;
                            }
                            drop(keep_stderr_open);
                            Ok(fake_exit())
                        }))
                    }
                    // The never-resolving future owns the stderr end: the channel stays open
                    // for the child's whole life.
                    None => Pin::from(Box::new(async move {
                        let keep_stderr_open = tx;
                        std::future::pending::<()>().await;
                        drop(keep_stderr_open);
                        Ok(fake_exit())
                    })),
                };
            Ok(TunnelChild { wait, stderr: rx })
        }
    }

    fn banner_line(host: &str) -> String {
        format!("|  https://{host}.trycloudflare.com                |")
    }

    /// The publish order, the respawns counter and the reset: child 1 discovers then dies,
    /// child 2 dies undiscovered, child 3 discovers and stays. Paused clock: the backoff
    /// sleeps take no real time.
    #[tokio::test(start_paused = true)]
    async fn the_supervisor_publishes_respawns_and_resets() {
        let dir = std::env::temp_dir().join(format!("mt5b-tunnel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = tunnel_file(&dir);
        let proc = FakeProc {
            children: Mutex::new(VecDeque::from(vec![
                ScriptedChild {
                    lines: vec![banner_line("first")],
                    die_after: Some(Duration::from_millis(100)),
                },
                ScriptedChild {
                    lines: vec![],
                    die_after: Some(Duration::ZERO),
                },
                ScriptedChild {
                    lines: vec![banner_line("second")],
                    die_after: None,
                },
            ])),
        };
        let (tx, mut rx) = watch::channel(TunnelState::default());
        tokio::spawn(supervise(
            proc,
            Some(PathBuf::from("cloudflared")),
            SocketAddr::from(([127, 0, 0, 1], 8797)),
            dir.clone(),
            tx,
        ));

        // Discovery 1: {url, respawns: 0}, on the watch and in the file.
        rx.changed().await.unwrap();
        let state = rx.borrow_and_update().clone();
        assert_eq!(state.url, "https://first.trycloudflare.com");
        assert_eq!(state.respawns, 0);
        assert_eq!(state.updated_at, chrono::Utc::now().timestamp());
        assert_eq!(load_tunnel(&file), state);

        // Exit 1: not connected, respawns 1 (the 1 s backoff follows, virtual).
        rx.changed().await.unwrap();
        let state = rx.borrow_and_update().clone();
        assert_eq!(state.url, "");
        assert_eq!(state.respawns, 1);

        // Exit 2: child 2 spawned after the 1 s backoff and died undiscovered; respawns 2.
        rx.changed().await.unwrap();
        let state = rx.borrow_and_update().clone();
        assert_eq!(state.url, "");
        assert_eq!(state.respawns, 2);

        // Discovery 2: child 3, after the 2 s backoff; the counter reset.
        rx.changed().await.unwrap();
        let state = rx.borrow_and_update().clone();
        assert_eq!(state.url, "https://second.trycloudflare.com");
        assert_eq!(state.respawns, 0);
        assert_eq!(
            load_tunnel(&file),
            state,
            "the file matches the final state"
        );

        std::fs::remove_dir_all(&dir).ok();
    }
}
