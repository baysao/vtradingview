//! sync-binance: fetches each configured (symbol, tf) at its bar close and writes the closed klines to
//! `bars:shared:{tf}:{symbol}` (15-06). One weight budget for the source; 429 halves it for 60 s,
//! 418 stops every request until Retry-After. Config: SYNC_BINANCE_SYMBOLS, SYNC_BINANCE_TFS,
//! SYNC_BINANCE_URL, REDIS_URL. Final failures go to stderr; Rustrak is not wired in this crate yet.

use std::process::ExitCode;
use std::time::Duration;

use sync_binance::budget::Budget;
use sync_binance::catalog;
use sync_binance::jobs::{self, Job};
use sync_binance::client::{closed_only, fetch};
use sync_binance::config::from_env;
use sync_binance::demand;
use sync_binance::schedule::{next_fetch, JITTER_SECS};
use sync_binance::sink::write_closed;

/// Klines per request: the last closed bar and the one still forming.
const LIMIT: usize = 2;
/// Weight per klines request with limit 2: measured live 2 per call (X-MBX-USED-WEIGHT-1M, 2026-12-02).
const COST: f64 = 2.0;
/// Source budget in weight per second, and the burst.
const WEIGHT_PER_S: f64 = 5.0;

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The Retry-After seconds carried in a fetch error, when present.
fn retry_after(e: &str) -> Option<i64> {
    e.split("retry-after=").nth(1)?.trim().parse::<i64>().ok()
}

#[tokio::main]
async fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    let cfg = match from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sync-binance: config error: {e}");
            return ExitCode::from(1);
        }
    };
    let redis_url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".into());
    let client = match redis::Client::open(redis_url.as_str()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sync-binance: redis url rejected: {e}");
            return ExitCode::from(1);
        }
    };
    let connect = tokio::time::timeout(Duration::from_secs(5), client.get_connection_manager()).await;
    let mut conn = match connect {
        Ok(Ok(c)) => c,
        _ => {
            eprintln!("sync-binance: redis did not answer at REDIS_URL");
            return ExitCode::from(1);
        }
    };
    let http = reqwest::Client::builder()
        .user_agent("vtradingview-sync-binance")
        .build()
        .expect("reqwest client builds");
    let mut budget = Budget::new(WEIGHT_PER_S, WEIGHT_PER_S * 2.0, now_ms());

    let now = now_secs();
    let mut jobs: Vec<Job> = Vec::new();
    let mut symbols: Vec<String> = match catalog::load(&mut conn).await {
        Ok(v) => v,
        Err(e) => {
            eprintln!("sync-binance: catalog read failed at start ({e}); polling nothing until it answers");
            Vec::new()
        }
    };
    if symbols.is_empty() {
        eprintln!("sync-binance: no symbols selected; set {} to poll", catalog::limit_key());
    }
    let (added, removed) = jobs::reconcile(&mut jobs, &symbols, &cfg.tfs, now);
    eprintln!("sync-binance: catalog {} symbol(s) x {} timeframe(s): +{added} -{removed} job(s)", symbols.len(), cfg.tfs.len());
    eprintln!(
        "sync-binance: demand lease {} s, reconcile every {} s",
        cfg.demand_lease_secs, cfg.demand_reconcile_secs
    );

    let mut next_reconcile = now;
    loop {
        let now = now_secs();
        if now >= next_reconcile {
            next_reconcile = now + cfg.demand_reconcile_secs;
            match catalog::load(&mut conn).await {
                Ok(v) => {
                    if v != symbols {
                        symbols = v;
                        let (added, removed) = jobs::reconcile(&mut jobs, &symbols, &cfg.tfs, now);
                        eprintln!("sync-binance: catalog now {} symbol(s): +{added} -{removed} job(s)", symbols.len());
                    }
                }
                Err(e) => eprintln!("sync-binance: catalog read failed ({e}); keeping the last selection"),
            }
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
                Err(e) => eprintln!("sync-binance: demand read failed ({e}); keeping the last demanded set"),
            }
        }
        let due: Vec<usize> = (0..jobs.len()).filter(|&i| jobs[i].demanded && jobs[i].next_at <= now).collect();
        if due.is_empty() {
            let soonest = jobs.iter().filter(|j| j.demanded).map(|j| j.next_at).min().unwrap_or(now + cfg.demand_reconcile_secs);
            let wait = (soonest - now).min(cfg.demand_reconcile_secs).max(1);
            tokio::time::sleep(Duration::from_secs(wait as u64)).await;
            continue;
        }
        for i in due {
            while !budget.try_take(now_ms(), COST) {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            let job = &mut jobs[i];
            match fetch(&http, &cfg.url, &job.symbol, job.tf, LIMIT).await {
                Ok(bars) => {
                    job.retried = false;
                    let closed = closed_only(&bars);
                    match write_closed(&mut conn, job.tf, &job.symbol, &closed).await {
                        Ok(n) if n > 0 => eprintln!("sync-binance: {} {} wrote {n} bar(s)", job.symbol, job.tf),
                        Ok(_) => {}
                        Err(e) => eprintln!("sync-binance: {} {} redis write failed: {e}", job.symbol, job.tf),
                    }
                    job.next_at = next_fetch(now_secs(), job.tf).unwrap_or(now_secs() + 60);
                }
                Err(e) if e.starts_with("http 418") => {
                    let wait = retry_after(&e).unwrap_or(60);
                    budget.ban_until(now_ms() + wait * 1000);
                    eprintln!("sync-binance: banned by Binance (418); no requests for {wait} s");
                    job.next_at = now_secs() + wait;
                }
                Err(e) if e.starts_with("http 429") => {
                    budget.on_rate_limited(now_ms());
                    eprintln!("sync-binance: rate limited (429); source budget halved for 60 s");
                    job.next_at = now_secs() + JITTER_SECS + 1;
                }
                Err(e) => {
                    if !job.retried {
                        job.retried = true;
                        job.next_at = now_secs() + JITTER_SECS;
                    } else {
                        job.retried = false;
                        eprintln!("sync-binance: {} {} failed twice ({e}); waiting for the next close", job.symbol, job.tf);
                        job.next_at = next_fetch(now_secs(), job.tf).unwrap_or(now_secs() + 60);
                    }
                }
            }
        }
    }
}
