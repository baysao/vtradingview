//! sync-biquote: fetches each configured (symbol, tf) at its bar close and writes the closed bars to
//! `bars:shared:{tf}:{symbol}` (15-05). One source budget; a 429 halves it for 60 s.
//! Config: BIQUOTE_SYNC_TFS, BIQUOTE_URL, REDIS_URL. Symbols and their cap come from Redis
//! (`symbols:biquote`, `symbols:limit:biquote`), re-read every reconcile tick.
//! Final failures are written to stderr. Rustrak reporting is not wired in this crate yet.

use std::process::ExitCode;
use std::time::Duration;

use sync_biquote::budget::Budget;
use sync_biquote::catalog;
use sync_biquote::client::{closed_only, fetch};
use sync_biquote::config::from_env;
use sync_biquote::demand;
use sync_biquote::jobs::{self, Job};
use sync_biquote::schedule::{next_fetch, JITTER_SECS};
use sync_biquote::sink::write_closed;

/// Bars requested per fetch: the last closed one and the one still forming.
const LIMIT: usize = 2;
/// Source budget: requests per second, and the burst.
const RPS: f64 = 2.0;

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
            eprintln!("sync-biquote: config error: {e}");
            return ExitCode::from(1);
        }
    };
    let redis_url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".into());
    let client = match redis::Client::open(redis_url.as_str()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sync-biquote: redis url rejected: {e}");
            return ExitCode::from(1);
        }
    };
    let connect = tokio::time::timeout(Duration::from_secs(5), client.get_connection_manager()).await;
    let mut conn = match connect {
        Ok(Ok(c)) => c,
        _ => {
            eprintln!("sync-biquote: redis did not answer at REDIS_URL");
            return ExitCode::from(1);
        }
    };
    let http = reqwest::Client::builder()
        .user_agent("vtradingview-sync-biquote")
        .build()
        .expect("reqwest client builds");
    let mut budget = Budget::new(RPS, RPS * 2.0, now_ms());

    let now = now_secs();
    let mut jobs: Vec<Job> = Vec::new();
    let mut symbols: Vec<String> = match catalog::load(&mut conn).await {
        Ok(v) => v,
        Err(e) => {
            eprintln!("sync-biquote: catalog read failed at start ({e}); polling nothing until it answers");
            Vec::new()
        }
    };
    if symbols.is_empty() {
        eprintln!("sync-biquote: no symbols selected ({} unset or empty); set {} to poll", catalog::limit_key(), catalog::limit_key());
    }
    let (added, removed) = jobs::reconcile(&mut jobs, &symbols, &cfg.tfs, now);
    eprintln!("sync-biquote: catalog {} symbol(s) x {} timeframe(s): +{added} -{removed} job(s)", symbols.len(), cfg.tfs.len());
    eprintln!(
        "sync-biquote: demand lease {} s, reconcile every {} s",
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
                        eprintln!("sync-biquote: catalog now {} symbol(s): +{added} -{removed} job(s)", symbols.len());
                    }
                }
                Err(e) => eprintln!("sync-biquote: catalog read failed ({e}); keeping the last selection"),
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
                Err(e) => eprintln!("sync-biquote: demand read failed ({e}); keeping the last demanded set"),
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
            // One budget token per fetch; wait briefly when the bucket is empty.
            while !budget.try_take(now_ms()) {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            let job = &mut jobs[i];
            match fetch(&http, &cfg.url, &job.symbol, job.tf, LIMIT).await {
                Ok(bars) => {
                    job.retried = false;
                    let closed = closed_only(&bars);
                    match write_closed(&mut conn, job.tf, &job.symbol, &closed).await {
                        Ok(n) if n > 0 => eprintln!("sync-biquote: {} {} wrote {n} bar(s)", job.symbol, job.tf),
                        Ok(_) => {}
                        Err(e) => eprintln!("sync-biquote: {} {} redis write failed: {e}", job.symbol, job.tf),
                    }
                    job.next_at = next_fetch(now_secs(), job.tf).unwrap_or(now_secs() + 60);
                }
                Err(e) if e.contains("429") => {
                    budget.on_rate_limited(now_ms());
                    eprintln!("sync-biquote: rate limited; source budget halved for 60 s");
                    job.next_at = now_secs() + JITTER_SECS + 1;
                }
                Err(e) => {
                    if !job.retried {
                        // A 5xx or timeout retries once at the next jitter slot (AC-6).
                        job.retried = true;
                        job.next_at = now_secs() + JITTER_SECS;
                    } else {
                        job.retried = false;
                        eprintln!("sync-biquote: {} {} failed twice ({e}); waiting for the next close", job.symbol, job.tf);
                        job.next_at = next_fetch(now_secs(), job.tf).unwrap_or(now_secs() + 60);
                    }
                }
            }
        }
    }
}
