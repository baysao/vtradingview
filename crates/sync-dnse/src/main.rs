//! sync-dnse: DNSE OpenAPI stock bars into `bars:shared:{tf}:{symbol}` (15-03).
//! Config: SYNC_DNSE_ACCOUNTS, SYNC_DNSE_SYMBOLS, REDIS_URL. Values are never printed.
//! One process runs the 1-minute WebSocket session (with gap backfill on reconnect) and a
//! daily D1 refresh through the REST token bucket. The first account is used; see the plan.

use std::process::ExitCode;
use std::sync::Arc;

use sync_dnse::config::{parse_accounts, parse_symbols};
use sync_dnse::session::{backfill_gap, refresh_daily, run_session, SessionEnd, DAILY_EVERY};
use sync_dnse::subscriptions::{Bucket, Throttle};

const MAX_BACKOFF_SECS: u64 = 60;

#[tokio::main]
async fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    let accounts = match parse_accounts(&std::env::var("SYNC_DNSE_ACCOUNTS").unwrap_or_default()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("sync-dnse: config error: {e}");
            return ExitCode::from(1);
        }
    };
    let symbols = match parse_symbols(&std::env::var("SYNC_DNSE_SYMBOLS").unwrap_or_default()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sync-dnse: config error: {e}");
            return ExitCode::from(1);
        }
    };
    let redis_url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".into());
    let client = match redis::Client::open(redis_url.as_str()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sync-dnse: redis url rejected: {e}");
            return ExitCode::from(1);
        }
    };
    let connect = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        client.get_connection_manager(),
    )
    .await;
    let mut conn = match connect {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            eprintln!("sync-dnse: redis connect failed: {e}");
            return ExitCode::from(1);
        }
        Err(_) => {
            eprintln!("sync-dnse: redis did not answer within 5 s at REDIS_URL");
            return ExitCode::from(1);
        }
    };
    let account = Arc::new(accounts[0].clone());
    let http = reqwest::Client::new();
    eprintln!(
        "sync-dnse: starting, {} symbol(s), {} account(s) configured (values not printed)",
        symbols.len(),
        accounts.len()
    );

    let daily_http = http.clone();
    let daily_account = Arc::clone(&account);
    let daily_symbols = symbols.clone();
    let mut daily_conn = conn.clone();
    tokio::spawn(async move {
        let mut bucket = Bucket::new(2.0, 2.0, chrono::Utc::now().timestamp());
        loop {
            let n = refresh_daily(&daily_http, &daily_account, &daily_symbols, &mut daily_conn, &mut bucket).await;
            eprintln!("sync-dnse: D1 pass wrote {n} bars");
            tokio::time::sleep(DAILY_EVERY).await;
        }
    });

    let mut throttle = Throttle::default();
    let mut backoff = 1u64;
    let mut first = true;
    loop {
        if !first {
            match backfill_gap(&http, &account, &symbols, &mut conn).await {
                Ok(n) => eprintln!("sync-dnse: gap backfill wrote {n} bars"),
                Err(e) => eprintln!("sync-dnse: gap backfill failed: {e}"),
            }
        }
        first = false;
        match run_session(&account, &symbols, &mut conn, &mut throttle).await {
            SessionEnd::Fatal(e) => {
                eprintln!("sync-dnse: stopped: {e}");
                return ExitCode::from(1);
            }
            SessionEnd::Transient(e) => {
                eprintln!("sync-dnse: session ended ({e}); retrying in {backoff}s");
                tokio::time::sleep(std::time::Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(MAX_BACKOFF_SECS);
            }
        }
    }
}
