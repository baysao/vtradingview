//! sync-deriv: fetches each configured (symbol, tf) at its bar close and writes the closed candles
//! to `bars:shared:{tf}:{instrument}` (15-08). Sockets come from a small pool (SYNC_DERIV_POOL).
//! A rate-limit reply halves the request budget for 60 s. A "market closed" reply is normal on
//! weekends and waits for the next close. Config: SYNC_DERIV_SYMBOLS (optional: empty means all active), SYNC_DERIV_TFS,
//! SYNC_DERIV_POOL, SYNC_DERIV_URL, REDIS_URL. Failures go to stderr; Rustrak is not wired yet.

use std::process::ExitCode;
use std::time::Duration;

use hub_types::market::deriv_symbol_base;
use sync_deriv::budget::Budget;
use sync_deriv::client::diff_symbols;
use sync_deriv::client::{closed_only, fetch};
use sync_deriv::config::from_env;
use sync_deriv::demand;
use sync_deriv::pool::RpcPool;
use sync_deriv::schedule::{next_fetch, JITTER_SECS};
use sync_deriv::sink::write_closed;

/// Candles per request: the closed one and the one still forming.
const COUNT: i64 = 2;
/// Requests per second for the source. Cost 1 per call until measured (see docs/deriv-sync.md).
const RPS: f64 = 5.0;
/// How often the active list is re-read when no symbol list is configured (15-08 AC-3).
const REFRESH_EVERY_S: i64 = 3600;

struct Job {
    symbol: String,
    tf: &'static str,
    next_at: i64,
    retried: bool,
    /// Set by the demand reconciler: only demanded jobs are fetched (15-05 AC-3).
    demanded: bool,
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn is_rate_limit(e: &str) -> bool {
    e.to_ascii_lowercase().contains("rate limit")
}

fn is_market_closed(e: &str) -> bool {
    e.to_ascii_lowercase().contains("market is closed")
}

#[tokio::main]
async fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    // One crypto provider for the process (the repo rule: rustls ring, installed at startup).
    let _ = rustls::crypto::ring::default_provider().install_default();
    let cfg = match from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sync-deriv: config error: {e}");
            return ExitCode::from(1);
        }
    };
    let redis_url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".into());
    let client = match redis::Client::open(redis_url.as_str()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sync-deriv: redis url rejected: {e}");
            return ExitCode::from(1);
        }
    };
    let connect = tokio::time::timeout(Duration::from_secs(5), client.get_connection_manager()).await;
    let mut conn = match connect {
        Ok(Ok(c)) => c,
        _ => {
            eprintln!("sync-deriv: redis did not answer at REDIS_URL");
            return ExitCode::from(1);
        }
    };
    let pool = RpcPool::new(cfg.url.clone(), cfg.pool);
    let mut budget = Budget::new(RPS, RPS * 2.0, now_ms());

    // No configured list means every active symbol in the hub's groups (15-08 AC-1).
    let symbols = if cfg.symbols.is_empty() {
        match sync_deriv::client::active_symbols(&pool).await {
            Ok(list) => list,
            Err(e) => {
                eprintln!("sync-deriv: could not list active symbols: {e}");
                return ExitCode::from(1);
            }
        }
    } else {
        cfg.symbols.clone()
    };

    let now = now_secs();
    let mut jobs: Vec<Job> = Vec::new();
    for symbol in &symbols {
        for tf in &cfg.tfs {
            jobs.push(Job { symbol: symbol.clone(), tf, next_at: now, retried: false, demanded: false });
        }
    }
    eprintln!(
        "sync-deriv: {} job(s): {} symbol(s) x {} timeframe(s), pool {}",
        jobs.len(),
        symbols.len(),
        cfg.tfs.len(),
        cfg.pool
    );
    eprintln!(
        "sync-deriv: demand lease {} s, reconcile every {} s",
        cfg.demand_lease_secs, cfg.demand_reconcile_secs
    );

    let mut next_refresh = now + REFRESH_EVERY_S;
    let mut next_reconcile = now;
    loop {
        let now = now_secs();
        if now >= next_reconcile {
            next_reconcile = now + cfg.demand_reconcile_secs;
            match demand::reconcile(&mut conn, now, cfg.demand_lease_secs).await {
                Ok(set) => {
                    for job in jobs.iter_mut() {
                        let on = set.contains(&(job.tf.to_string(), job.symbol.clone()));
                        // A symbol that becomes demanded is due at once, not at its old close.
                        if on && !job.demanded {
                            job.next_at = now;
                            job.retried = false;
                        }
                        job.demanded = on;
                    }
                }
                Err(e) => eprintln!("sync-deriv: demand read failed ({e}); keeping the last demanded set"),
            }
        }
        if cfg.symbols.is_empty() && now >= next_refresh {
            next_refresh = now + REFRESH_EVERY_S;
            match sync_deriv::client::active_symbols(&pool).await {
                Ok(listed) => {
                    let mut current: Vec<String> = jobs.iter().map(|j| j.symbol.clone()).collect();
                    current.sort();
                    current.dedup();
                    let (added, removed) = diff_symbols(&current, &listed);
                    for symbol in &added {
                        for tf in &cfg.tfs {
                            jobs.push(Job { symbol: symbol.clone(), tf, next_at: now, retried: false, demanded: false });
                        }
                    }
                    jobs.retain(|j| !removed.contains(&j.symbol));
                    if !added.is_empty() || !removed.is_empty() {
                        eprintln!("sync-deriv: active list changed: +{} -{}", added.len(), removed.len());
                    }
                }
                Err(e) => eprintln!("sync-deriv: symbol refresh failed ({e}); keeping the current list"),
            }
        }
        let due: Vec<usize> = (0..jobs.len()).filter(|&i| jobs[i].demanded && jobs[i].next_at <= now).collect();
        if due.is_empty() {
            let soonest = jobs.iter().filter(|j| j.demanded).map(|j| j.next_at).min().unwrap_or(now + cfg.demand_reconcile_secs);
            let wait = (soonest - now).min(cfg.demand_reconcile_secs).max(1) as u64;
            tokio::time::sleep(Duration::from_secs(wait)).await;
            continue;
        }
        for i in due {
            while !budget.try_take(now_ms(), 1.0) {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            let job = &mut jobs[i];
            match fetch(&pool, &job.symbol, job.tf, COUNT).await {
                Ok(bars) => {
                    job.retried = false;
                    // The shared key is the hub's instrument (frx/cry stripped, index names mapped).
                    let instrument = deriv_symbol_base(&job.symbol);
                    let closed = closed_only(&bars);
                    match write_closed(&mut conn, job.tf, &instrument, &closed).await {
                        Ok(n) if n > 0 => eprintln!("sync-deriv: {instrument} {} wrote {n} bar(s)", job.tf),
                        Ok(_) => {}
                        Err(e) => eprintln!("sync-deriv: {instrument} {} redis write failed: {e}", job.tf),
                    }
                    job.next_at = next_fetch(now_secs(), job.tf).unwrap_or(now_secs() + 60);
                }
                Err(e) if is_rate_limit(&e) => {
                    budget.on_rate_limited(now_ms());
                    eprintln!("sync-deriv: rate limited by Deriv; source budget halved for 60 s");
                    job.next_at = now_secs() + JITTER_SECS + 1;
                }
                Err(e) if is_market_closed(&e) => {
                    job.next_at = next_fetch(now_secs(), job.tf).unwrap_or(now_secs() + 60);
                }
                Err(e) => {
                    if !job.retried {
                        eprintln!("sync-deriv: {} {} fetch failed ({e}); retrying once", job.symbol, job.tf);
                        job.retried = true;
                        job.next_at = now_secs() + JITTER_SECS;
                    } else {
                        job.retried = false;
                        eprintln!("sync-deriv: {} {} failed twice ({e}); waiting for the next close", job.symbol, job.tf);
                        job.next_at = next_fetch(now_secs(), job.tf).unwrap_or(now_secs() + 60);
                    }
                }
            }
        }
    }
}
