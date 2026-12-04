//! sync-fireant: the FireAnt stock daily-bar sync service.
//!
//! Polls FireAnt's documented REST API for the stock universe (HSX/HNX/UPCOM) and writes
//! daily bars into Redis shared rings when `STOCK_SYNC_ENABLED=1`.

use std::sync::Arc;

use sync_fireant::config;
use sync_fireant::errors::{ErrorSink, SentryErrorSink};
use sync_fireant::sentry;
use sync_fireant::stock;

fn main() {
    let _ = dotenvy::dotenv();

    let cfg = match config::Config::from_env() {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("sync-fireant: config error: {e}");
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
    let stock_cfg = match stock::StockConfig::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sync-fireant: config error: {e}");
            std::process::exit(1);
        }
    };
    runtime.block_on(async move {
        if stock_cfg.enabled {
            if let Some(job) = stock_job(&cfg, stock_cfg).await {
                job.await;
            } else {
                eprintln!("sync-fireant: stock sync enabled but the job did not start (redis?)");
            }
        } else {
            eprintln!("sync-fireant: STOCK_SYNC_ENABLED not set; nothing to run");
        }
    });
    drop(guard);
}

/// Builds the stock job from the accounts and Redis in the environment. `None` when the
/// Redis connection fails; the service then exits with a message.
async fn stock_job(
    cfg: &config::Config,
    stock_cfg: stock::StockConfig,
) -> Option<impl std::future::Future<Output = ()>> {
    let account = cfg.accounts.first()?.clone();
    let api = Arc::new(sync_fireant::fireant::FireAntApi::new(
        account.username,
        account.password,
    ));
    let sink = match sync_fireant::redis_sink::RedisSink::connect(&cfg.redis_url).await {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("sync-fireant: stock job not started, redis: {e}");
            return None;
        }
    };
    let errors: Arc<dyn ErrorSink> = Arc::new(SentryErrorSink);
    Some(stock::run_daily(api, sink, errors, stock_cfg))
}
