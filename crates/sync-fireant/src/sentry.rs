//! Rustrak (Sentry-compatible) error reporting, error-only by construction.
//!
//! Mirrors mt5-bridge's wiring: ring provider installed once at boot, panic hook +
//! explicit error captures, no logs/metrics tracing bridge compiled in. The scrubber
//! masks any secret occurrence out of the event's free text before it leaves the process.

use std::sync::Arc;

/// The sentry init, error-only. `None` when there is no DSN (an offline boot; the
/// service still runs, failures just stay local). ClientOptions is #[non_exhaustive]:
/// built through its methods, not a struct literal.
pub fn init(
    dsn: Option<String>,
    environment: Option<String>,
    secrets: &[String],
) -> Option<sentry::ClientInitGuard> {
    // One-time: the provider must be installed before any TLS client dials out.
    let _ = rustls::crypto::ring::default_provider().install_default();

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

/// Captures one error event with a context prefix (the poller's chain/account line).
pub fn capture_error(message: &str) {
    tracing::error!(target: "server", "{message}");
    sentry::capture_message(message, sentry::Level::Error);
}

/// Scrubs every secret's occurrences out of the event's free text before send.
fn install_redaction(options: &mut sentry::ClientOptions, secrets: &[String]) {
    let needles: Vec<String> = secrets.to_vec();
    options.before_send = Some(Arc::new(move |mut event| {
        for n in &needles {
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
        Some(event)
    }));
}
