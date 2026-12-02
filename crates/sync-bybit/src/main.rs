//! sync-bybit: fetches each configured (linear symbol, tf) at its bar close and writes the closed
//! klines to `bars:shared:{tf}:{symbol}` (15-07). One request budget; 429 halves it for 60 s;
//! 403 stops the source until the owner checks the block. Config: SYNC_BYBIT_SYMBOLS (required),
//! SYNC_BYBIT_TFS, SYNC_BYBIT_URL, REDIS_URL. Failures go to stderr; Rustrak is not wired yet.

use std::process::ExitCode;
use std::time::Duration;

use sync_bybit::budget::Budget;
use sync_bybit::catalog;
use sync_bybit::jobs::{self, Job};
use sync_bybit::client::{closed_only, fetch, Ticker};
use sync_bybit::config::from_env;
use sync_bybit::demand;
use sync_bybit::schedule::{next_fetch, JITTER_SECS};
use sync_bybit::sink::write_closed;

const LIMIT: usize = 2;
/// Requests per second for the source. Cost 1 per call until measured (see docs/bybit-sync.md).
const RPS: f64 = 5.0;

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[tokio::main]
async fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    let cfg = match from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sync-bybit: config error: {e}");
            return ExitCode::from(1);
        }
    };
    let redis_url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".into());
    let client = match redis::Client::open(redis_url.as_str()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sync-bybit: redis url rejected: {e}");
            return ExitCode::from(1);
        }
    };
    let connect = tokio::time::timeout(Duration::from_secs(5), client.get_connection_manager()).await;
    let mut conn = match connect {
        Ok(Ok(c)) => c,
        _ => {
            eprintln!("sync-bybit: redis did not answer at REDIS_URL");
            return ExitCode::from(1);
        }
    };
    let http = reqwest::Client::builder()
        .user_agent("vtradingview-sync-bybit")
        .build()
        .expect("reqwest client builds");
    let mut budget = Budget::new(RPS, RPS * 2.0, now_ms());

    let now = now_secs();
    let mut jobs: Vec<Job> = Vec::new();
    let mut symbols: Vec<String> = match catalog::load(&mut conn).await {
        Ok(v) => v,
        Err(e) => {
            eprintln!("sync-bybit: catalog read failed at start ({e}); polling nothing until it answers");
            Vec::new()
        }
    };
    if symbols.is_empty() {
        eprintln!("sync-bybit: no symbols selected; set {} to poll", catalog::limit_key());
    }
    let (added, removed) = jobs::reconcile(&mut jobs, &symbols, &cfg.tfs, now);
    eprintln!("sync-bybit: catalog {} symbol(s) x {} timeframe(s): +{added} -{removed} job(s)", symbols.len(), cfg.tfs.len());
    eprintln!(
        "sync-bybit: demand lease {} s, reconcile every {} s",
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
                        eprintln!("sync-bybit: catalog now {} symbol(s): +{added} -{removed} job(s)", symbols.len());
                    }
                }
                Err(e) => eprintln!("sync-bybit: catalog read failed ({e}); keeping the last selection"),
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
                Err(e) => eprintln!("sync-bybit: demand read failed ({e}); keeping the last demanded set"),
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
            let ticker = Ticker::parse(&job.symbol);
            match fetch(&http, &cfg.url, &ticker, job.tf, LIMIT).await {
                Ok(bars) => {
                    job.retried = false;
                    let closed = closed_only(&bars);
                    // The hub reads the ring under its own ticker form (BYBIT_<SYMBOL>), so the sync
                    // writes that same key. A plain key would never be read.
                    let instrument = format!("BYBIT_{}", job.symbol);
                    match write_closed(&mut conn, job.tf, &instrument, &closed).await {
                        Ok(n) if n > 0 => eprintln!("sync-bybit: {instrument} {} wrote {n} bar(s)", job.tf),
                        Ok(_) => {}
                        Err(e) => eprintln!("sync-bybit: {instrument} {} redis write failed: {e}", job.tf),
                    }
                    job.next_at = next_fetch(now_secs(), job.tf).unwrap_or(now_secs() + 60);
                }
                Err(e) if e == "http 403" => {
                    eprintln!("sync-bybit: HTTP 403 from Bybit; stopping the source until the block is checked");
                    return ExitCode::from(3);
                }
                Err(e) if e == "http 429" => {
                    budget.on_rate_limited(now_ms());
                    eprintln!("sync-bybit: rate limited (429); source budget halved for 60 s");
                    job.next_at = now_secs() + JITTER_SECS + 1;
                }
                Err(e) => {
                    if !job.retried {
                        eprintln!("sync-bybit: {} {} fetch failed ({e}); retrying once", job.symbol, job.tf);
                        job.retried = true;
                        job.next_at = now_secs() + JITTER_SECS;
                    } else {
                        job.retried = false;
                        eprintln!("sync-bybit: {} {} failed twice ({e}); waiting for the next close", job.symbol, job.tf);
                        job.next_at = next_fetch(now_secs(), job.tf).unwrap_or(now_secs() + 60);
                    }
                }
            }
        }
    }
}
