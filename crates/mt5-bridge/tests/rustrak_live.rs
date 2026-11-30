//! The live Rustrak self-check (09-06, AC-4, `#[ignore]`): inits sentry from
//! `RUSTRAK_DSN_MT5_BRIDGE` and captures one message to the production ingest
//! (sendme.giaodich.online). Run explicitly once, with the variable set:
//!
//! ```text
//! RUSTRAK_DSN_MT5_BRIDGE=<dsn> cargo test -p mt5-bridge --test rustrak_live -- --ignored
//! ```
//!
//! AGENTS.md's done bar: the event appears as an issue in the service's own project
//! (`vtradingview:mt5-bridge`); the issue id is recorded in docs/rustrak-projects.md and in
//! DEBT-053's evidence. The DSN never enters code, docs or logs — it lives in `.env`
//! (git-ignored) and the host's `/etc/vtv/env`.

#![cfg(test)]

#[test]
#[ignore = "sends a real event to the production ingest; run with RUSTRAK_DSN_MT5_BRIDGE set"]
fn a_live_self_check_event_reaches_the_ingest() {
    let dsn = std::env::var("RUSTRAK_DSN_MT5_BRIDGE").expect("RUSTRAK_DSN_MT5_BRIDGE set");
    assert!(!dsn.trim().is_empty(), "the DSN variable carries a value");
    let mut options = sentry::ClientOptions::default();
    options.release = sentry::release_name!();
    options.environment = Some(
        std::env::var("RUSTRAK_ENVIRONMENT")
            .unwrap_or_else(|_| "local".to_string())
            .into(),
    );
    // Held to the end of the test: the drop flushes the transport's queue.
    let _guard = sentry::init((Some(dsn), options));
    sentry::capture_message("bridge rustrak self-check", sentry::Level::Error);
    // The ureq transport sends on its own thread; give it its window before the guard's
    // drop, so the process never exits under an unsent event.
    std::thread::sleep(std::time::Duration::from_secs(2));
}
