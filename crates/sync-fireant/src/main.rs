//! sync-fireant: the MXV price sync service.
//!
//! Polls FireAnt's documented REST API for the 29 base commodity chains and writes
//! all 44 MXV codes into Redis under the pinned mapping (11-02's hub reads only Redis).

use std::sync::Arc;

use sync_fireant::config;
use sync_fireant::mxv::poller;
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
    // 15-02: the stock daily job runs beside the MXV poller, and only when switched on.
    let backfill_mode = std::env::args().position(|a| a == "--backfill-mxv" || a == "--backfill-all");
    if let Some(pos) = backfill_mode {
        let all = std::env::args().nth(pos).as_deref() == Some("--backfill-all");
        let days = std::env::args()
            .nth(pos + 1)
            .and_then(|v| v.parse().ok())
            .unwrap_or(sync_fireant::mxv::backfill::DEFAULT_DAYS);
        let code = runtime.block_on(backfill_once(&cfg, days, all));
        drop(guard);
        std::process::exit(code);
    }
    let stock_cfg = match stock::StockConfig::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sync-fireant: config error: {e}");
            std::process::exit(1);
        }
    };
    runtime.block_on(async move {
        if stock_cfg.enabled {
            if let Some(job) = stock_job(&cfg, stock_cfg.clone()).await {
                tokio::spawn(job);
            }
        }
        if let Err(e) = poller::run(Arc::new(cfg)).await {
            tracing::error!(target: "server", error = %e, "poller stopped");
            sentry::capture_error(&e);
        }
    });
    drop(guard);
}

/// Builds the stock job from the same accounts and Redis as the MXV poller. `None` when the
/// Redis connection fails; the MXV service still runs.
async fn stock_job(
    cfg: &config::Config,
    stock_cfg: stock::StockConfig,
) -> Option<impl std::future::Future<Output = ()>> {
    let account = cfg.accounts.first()?.clone();
    let api = Arc::new(sync_fireant::fireant::FireAntApi::new(
        account.username,
        account.password,
    ));
    let sink = match sync_fireant::mxv::redis_sink::RedisSink::connect(&cfg.redis_url).await {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("sync-fireant: stock job not started, redis: {e}");
            return None;
        }
    };
    let errors: Arc<dyn sync_fireant::mxv::poller::ErrorSink> =
        Arc::new(sync_fireant::mxv::poller::SentryErrorSink);
    Some(stock::run_daily(api, sink, errors, stock_cfg))
}

/// The backfill modes: `--backfill-mxv` crawls the 29 MXV chains, `--backfill-all` crawls every
/// instrument FireAnt lists. One pass, printed to stdout, then exit.
async fn backfill_once(cfg: &config::Config, days: i64, all: bool) -> i32 {
    let Some(account) = cfg.accounts.first() else {
        eprintln!("sync-fireant: backfill needs one account in SYNC_FIREANT_ACCOUNTS");
        return 1;
    };
    let api = sync_fireant::fireant::FireAntApi::new(account.username.clone(), account.password.clone());
    let symbols: Vec<String> = if all {
        match api.instruments().await {
            Ok(list) => {
                let mut seen = std::collections::BTreeSet::new();
                list.into_iter().map(|i| i.symbol).filter(|s| seen.insert(s.clone())).collect()
            }
            Err(e) => {
                eprintln!("sync-fireant: instruments: {e}");
                return 1;
            }
        }
    } else {
        sync_fireant::mxv::mapping::CHAIN_TABLE.iter().map(|c| c.code.to_string()).collect()
    };
    println!("backfill: {} symbol(s), {days} day(s) each", symbols.len());
    let sink = match sync_fireant::mxv::redis_sink::RedisSink::connect(&cfg.redis_url).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sync-fireant: redis: {e}");
            return 1;
        }
    };
    // --backfill-all never merges into an existing ring; the MXV chains are its own rings.
    for line in sync_fireant::mxv::backfill::run(&api, &sink, days, &symbols, all).await {
        println!("{line}");
    }
    0
}
