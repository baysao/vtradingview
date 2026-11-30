//! sync-commodity: the MXV price sync service.
//!
//! Polls FireAnt's documented REST API for the 29 base commodity chains and writes
//! all 44 MXV codes into Redis under the pinned mapping (11-02's hub reads only Redis).

use std::sync::Arc;

use sync_commodity::config;
use sync_commodity::poller;
use sync_commodity::sentry;

fn main() {
    let _ = dotenvy::dotenv();

    let cfg = match config::Config::from_env() {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("sync-commodity: config error: {e}");
            std::process::exit(1);
        }
    };

    // The scrub needles: the accounts env var's raw value (usernames AND passwords)
    // never reach Rustrak, whatever an error message quoted.
    let scrub_needles: Vec<String> = std::env::var("SYNC_FIREANT_ACCOUNTS")
        .ok()
        .map(|spec| {
            spec.split(['|', ':'])
                .filter(|p| !p.trim().is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let guard = sentry::init(
        cfg.rustrak_dsn.clone(),
        cfg.rustrak_environment.clone(),
        &scrub_needles,
    );

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(async move {
        if let Err(e) = poller::run(Arc::new(cfg)).await {
            tracing::error!(target: "server", error = %e, "poller stopped");
            sentry::capture_error(&e);
        }
    });
    drop(guard);
}
