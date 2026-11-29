//! The view types the panel reads: pure data, no tauri.
//!
//! Split from `app.rs` so they are compiled and tested WITHOUT the `gui` feature: the JSON shape
//! the UI depends on is the part most likely to drift, and it must be covered by the plain
//! `cargo test` that CI runs on a machine with no webkit (AC-1).

use crate::commands::control::TaskState;
use crate::commands::status::{EdgeHealth, TaskReport};
use crate::commands::Failure;

/// A refusal the UI can render: the cause, and the next action when one exists.
#[derive(Debug, serde::Serialize)]
pub struct CommandError {
    pub cause: String,
    pub next_action: Option<String>,
}

/// Telemetry seam: every user-visible refusal is one line in the local log and one event in
/// Rustrak. The panic integration alone never sees a returned `Result::Err`, so without this the
/// operator's screen was the only record (the 2026-11-28 "Install or repair" error report).
fn capture_error(kind: &str, cause: &str, next_action: Option<&str>) {
    log::error!(
        "{kind}: {cause}{}",
        next_action.map(|a| format!(" — {a}")).unwrap_or_default()
    );
    sentry::with_scope(
        |scope| {
            scope.set_tag("failure_kind", kind);
            if let Some(a) = next_action {
                scope.set_extra("next_action", serde_json::Value::String(a.to_string()));
            }
        },
        || sentry::capture_message(cause, sentry::Level::Error),
    );
}

impl From<Failure> for CommandError {
    fn from(f: Failure) -> Self {
        let kind = match &f {
            Failure::Input(_) => "input",
            Failure::Hub { .. } => "hub",
            Failure::Transport(_) => "transport",
            Failure::Command { .. } => "command",
            Failure::Bridge(_) => "bridge",
            Failure::File(_) => "file",
        };
        let cause = f.cause();
        let next_action = f.next_action();
        capture_error(kind, &cause, next_action);
        Self {
            cause,
            next_action: next_action.map(str::to_string),
        }
    }
}

impl CommandError {
    pub fn new(cause: impl Into<String>, next_action: Option<&str>) -> Self {
        let cause = cause.into();
        // No Failure variant here: wiring-side refusals (the http client, the worker, a lost pair).
        capture_error("wiring", &cause, next_action);
        Self {
            cause,
            next_action: next_action.map(str::to_string),
        }
    }
}

/// The pair result as the page sees it. `revoke_code` is the ONE moment the secret crosses the IPC
/// boundary; the page shows it once, offers a copy gesture, and drops it.
#[derive(Debug, serde::Serialize)]
pub struct PairView {
    pub id: String,
    pub label: String,
    pub url: String,
    pub symbol_count: u64,
    pub connected: bool,
    pub revoke_code: String,
}

/// One task's line: the task name, what state it is in, and the cause when the query itself failed.
pub fn task_line(t: &TaskReport) -> String {
    match &t.error {
        Some(e) => format!("{}: unknown ({})", t.name, e),
        None => format!(
            "{}: {}",
            t.name,
            match t.state {
                TaskState::Running => "running",
                TaskState::Ready => "registered, not running",
                TaskState::Missing => "not registered",
            }
        ),
    }
}

/// The status the panel renders. Every field names its question (AC-6):
/// `local_detail` says what answered and how fast, `edge_detail` says whether the INTERNET sees the
/// bridge, the task line says whether the service is registered and running, and the tunnel fields
/// mirror the bridge's own `.bridge_tunnel` (AC-5: url, respawns and last_error verbatim).
#[derive(Debug, serde::Serialize)]
pub struct StatusView {
    pub local_ok: bool,
    pub local_detail: String,
    pub bridge_task: String,
    pub tunnel_url: Option<String>,
    pub tunnel_respawns: Option<u64>,
    pub tunnel_last_error: Option<String>,
    pub tunnel_detail: String,
    pub edge_ok: bool,
    pub edge_detail: String,
    /// Total sweep time, so the panel can date its own numbers.
    pub elapsed_ms: u64,
}

impl StatusView {
    pub fn from_report(r: &crate::commands::StatusReport) -> Self {
        Self {
            local_ok: r.local.as_ref().map(|a| a.ok()).unwrap_or(false),
            local_detail: match &r.local {
                Ok(a) => format!(
                    "answered {} in {}ms{}",
                    a.status,
                    a.elapsed_ms,
                    a.server().map(|s| format!(" — {s}")).unwrap_or_default()
                ),
                Err(c) => c.clone(),
            },
            bridge_task: task_line(&r.bridge_task),
            tunnel_url: r.tunnel.url.clone(),
            tunnel_respawns: r.tunnel.respawns,
            tunnel_last_error: r.tunnel.last_error.clone(),
            tunnel_detail: match (&r.tunnel.url, &r.tunnel.last_error) {
                (None, _) => "tunnel not started yet".to_string(),
                (Some(_), Some(_)) => format!(
                    "announced; {} restart(s); the hub refused the last announce",
                    r.tunnel.respawns.unwrap_or(0)
                ),
                (Some(_), None) => {
                    format!("announced; {} restart(s)", r.tunnel.respawns.unwrap_or(0))
                }
            },
            edge_ok: matches!(&r.edge, EdgeHealth::Answered(a) if a.ok()),
            edge_detail: match &r.edge {
                EdgeHealth::Answered(a) => format!("answered {} in {}ms", a.status, a.elapsed_ms),
                EdgeHealth::Unreachable(c) => c.clone(),
                EdgeHealth::NotConfigured => "not configured yet".to_string(),
            },
            elapsed_ms: r.elapsed_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::status::{HealthAnswer, StatusReport};

    fn report_local_ok() -> StatusReport {
        StatusReport {
            local: Ok(HealthAnswer {
                status: 200,
                body: r#"{"ok":true,"server":"Exness-MT5Real28"}"#.to_string(),
                elapsed_ms: 3,
            }),
            bridge_task: TaskReport {
                name: "VTVBridge",
                state: TaskState::Running,
                error: None,
            },
            tunnel: crate::commands::status::TunnelState {
                url: Some("https://x.trycloudflare.com".to_string()),
                updated_at: Some("2026-11-28T15:00:00Z".to_string()),
                respawns: Some(2),
                last_error: None,
            },
            edge: EdgeHealth::Answered(HealthAnswer {
                status: 200,
                body: "{}".to_string(),
                elapsed_ms: 40,
            }),
            elapsed_ms: 44,
        }
    }

    #[test]
    fn the_status_view_names_the_question_each_number_answers() {
        let v = StatusView::from_report(&report_local_ok());
        assert!(v.local_ok);
        assert_eq!(v.local_detail, "answered 200 in 3ms — Exness-MT5Real28");
        assert_eq!(v.bridge_task, "VTVBridge: running");
        assert_eq!(v.tunnel_url.as_deref(), Some("https://x.trycloudflare.com"));
        assert_eq!(v.tunnel_respawns, Some(2));
        assert!(v.tunnel_last_error.is_none());
        assert_eq!(v.tunnel_detail, "announced; 2 restart(s)");
        assert!(v.edge_ok);
        assert_eq!(v.elapsed_ms, 44);
    }

    #[test]
    fn a_refused_announce_is_visible_state_with_the_hubs_cause_verbatim() {
        // AC-5: a 422 lands in last_error and the panel must show the exact cause, never a silent
        // log line (the owner's Rustrak rule).
        let mut r = report_local_ok();
        r.tunnel.last_error = Some("url refused: private address".to_string());
        let v = StatusView::from_report(&r);
        assert_eq!(
            v.tunnel_last_error.as_deref(),
            Some("url refused: private address")
        );
        assert!(
            v.tunnel_detail.contains("refused the last announce"),
            "{v:?}"
        );
        // And the idle state names itself, so an absent file never reads as a failure.
        r.tunnel = crate::commands::status::TunnelState::default();
        let v = StatusView::from_report(&r);
        assert_eq!(v.tunnel_url, None);
        assert_eq!(v.tunnel_detail, "tunnel not started yet");
    }

    #[test]
    fn a_local_failure_carries_its_cause_into_the_view() {
        let mut r = report_local_ok();
        r.local = Err("no answer within 4s".to_string());
        let v = StatusView::from_report(&r);
        assert!(!v.local_ok);
        assert_eq!(v.local_detail, "no answer within 4s");
    }

    #[test]
    fn an_unqueryable_task_says_unknown_not_not_registered() {
        let line = task_line(&TaskReport {
            name: "VTVBridge",
            state: TaskState::Missing,
            error: Some("ERROR: Access is denied.".to_string()),
        });
        assert!(line.contains("unknown"), "{line}");
        assert!(!line.contains("not registered"), "{line}");
    }

    #[test]
    fn an_unreachable_edge_is_reported_verbatim() {
        let mut r = report_local_ok();
        r.edge = EdgeHealth::Unreachable("dns error".to_string());
        let v = StatusView::from_report(&r);
        assert!(!v.edge_ok);
        assert_eq!(v.edge_detail, "dns error");
    }

    #[test]
    fn a_failure_becomes_a_cause_and_a_next_action_for_the_ui() {
        let e: CommandError = Failure::Hub {
            status: 401,
            cause: "code unknown or expired".to_string(),
        }
        .into();
        assert_eq!(e.cause, "code unknown or expired");
        assert!(e.next_action.unwrap_or_default().contains("fresh one"));
    }

    #[test]
    fn a_command_error_reaches_the_sentry_client() {
        let events = sentry::test::with_captured_events(|| {
            let _e: CommandError = Failure::File("config.toml unreadable".to_string()).into();
        });
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].message.as_deref(), Some("config.toml unreadable"));
        assert_eq!(
            events[0].tags.get("failure_kind").map(String::as_str),
            Some("file")
        );
    }

    #[test]
    fn the_view_serializes_with_the_field_names_the_page_reads() {
        let v = StatusView::from_report(&report_local_ok());
        let json = serde_json::to_value(&v).expect("serialises");
        for key in [
            "local_ok",
            "local_detail",
            "bridge_task",
            "tunnel_url",
            "tunnel_respawns",
            "tunnel_last_error",
            "tunnel_detail",
            "edge_ok",
            "edge_detail",
            "elapsed_ms",
        ] {
            assert!(json.get(key).is_some(), "manager.js reads .{key}");
        }
    }
}
