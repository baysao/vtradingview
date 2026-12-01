//! `hub-server`: the Rust replacement for `python hub/server.py`. One port (default 8770) serves
//! the hub pages, `/api/*` and the live feed at `/ws`, bound to 127.0.0.1 (local mode, D-001).
//!
//! Start-up order: `.env` files (never overriding real environment variables), config, state,
//! logging (stdout plus the in-process log ring behind `/api/logs`), background tasks, listen.

use hub_core::config::Config;
use hub_core::logbus::RingLayer;
use hub_core::AppState;
use std::net::SocketAddr;
use std::process::ExitCode;
use tracing_subscriber::filter::{filter_fn, LevelFilter};
use tracing_subscriber::prelude::*;

/// Stdout shows what Python printed: `server` and `feed` lines at info and above, everything else
/// at warn and above, message only (no timestamp or level, like Python's `print`).
fn stdout_filter(meta: &tracing::Metadata<'_>) -> bool {
    match meta.target() {
        "server" | "feed" => *meta.level() <= tracing::Level::INFO,
        _ => *meta.level() <= tracing::Level::WARN,
    }
}

/// Rustrak error tracking (AGENTS.md): events go to the project whose DSN is in
/// `RUSTRAK_DSN_HUB_SERVER`. Without it the guard does nothing, so local runs stay offline.
/// `before_send` runs the ring's static `redact` over the message and extras —
/// the ErrorLayer's tracing events bypass the ring otherwise (DEBT-058).
fn init_sentry() -> sentry::ClientInitGuard {
    let dsn = std::env::var("RUSTRAK_DSN_HUB_SERVER")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let mut options = sentry::ClientOptions::default();
    options.release = sentry::release_name!();
    options.environment = Some(
        std::env::var("RUSTRAK_ENVIRONMENT")
            .unwrap_or_else(|_| "local".to_string())
            .into(),
    );
    // The scrub helper for the event path (the DEBT-058 check greps this name
    // in both the manager and hub-server capture paths).
    fn scrub_event_text(text: &str) -> String {
        hub_core::logbus::redact(text)
    }
    options.before_send = Some(std::sync::Arc::new(move |mut event| {
        let _ = scrub_event_text;
        if let Some(msg) = event.message.take() {
            event.message = Some(scrub_event_text(&msg));
        }
        for (_, extra) in event.extra.iter_mut() {
            if let serde_json::Value::String(s) = extra {
                *extra = serde_json::Value::String(scrub_event_text(s));
            }
        }
        Some(event)
    }));
    sentry::init((dsn, options))
}

#[tokio::main]
async fn main() -> ExitCode {
    // One explicit rustls provider for the whole process (ring). See the rustls note in Cargo.toml.
    let _ = rustls::crypto::ring::default_provider().install_default();
    // Repo `.env` first, then `hub/.env`, as Python reads them; existing variables win.
    for path in [".env", "hub/.env"] {
        let _ = dotenvy::from_path(path);
    }
    // Held for the whole run: dropping it flushes queued events.
    let _sentry = init_sentry();
    let cfg = match Config::from_env() {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("hub-server: {e}");
            return ExitCode::FAILURE;
        }
    };
    let addr = cfg.bind_addr();
    let port = cfg.http_port;
    let state = match AppState::start(cfg).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("hub-server: {e}");
            return ExitCode::FAILURE;
        }
    };

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .without_time()
                .with_level(false)
                .with_target(false)
                .with_filter(filter_fn(stdout_filter)),
        )
        .with(RingLayer::new(state.logs.clone()).with_filter(LevelFilter::DEBUG))
        // Error events only: info lines would become breadcrumbs, and that path overflowed the stack here.
        .with(sentry::integrations::tracing::ErrorLayer::new().with_filter(LevelFilter::ERROR))
        .init();

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!(target: "server", "cannot listen on {addr}: {e} (is another hub already running?)");
            return ExitCode::FAILURE;
        }
    };
    let _background = state.spawn_background();
    tracing::info!(
        target: "server",
        "VTradingView: open http://localhost:{port}/hub.html  (data on ws://localhost:{port}/ws)"
    );

    let app = hub_core::app(state).into_make_service_with_connect_info::<SocketAddr>();
    let served = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;
    match served {
        Ok(()) => {
            tracing::info!(target: "server", "Chart server stopped");
            ExitCode::SUCCESS
        }
        Err(e) => {
            tracing::error!(target: "server", "server error: {e}");
            ExitCode::FAILURE
        }
    }
}
