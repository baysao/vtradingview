//! sync-dnse: DNSE OpenAPI stock bars into `bars:shared:{tf}:{symbol}` (15-03).
//! Config: SYNC_DNSE_ACCOUNTS, REDIS_URL. Symbols and their cap come from Redis (`symbols:dnse`,
//! `symbols:limit:dnse`); a change restarts the live session within a few seconds. Values are never printed.
//! One process runs the 1-minute WebSocket session (with gap backfill on reconnect) and a
//! daily D1 refresh through the REST token bucket. The first account is used; see the plan.

use std::process::ExitCode;
use std::sync::Arc;

use sync_dnse::catalog;
use sync_dnse::config::parse_accounts;
use sync_dnse::session::{backfill_gap, refresh_daily, refresh_intraday, run_session, EmptyStreaks, SessionEnd, DAILY_EVERY, INTRADAY, INTRADAY_EVERY};
use sync_dnse::subscriptions::{Bucket, Throttle};

const MAX_BACKOFF_SECS: u64 = 60;
/// How often the catalog is re-read while a session runs (a change restarts the session).
const CATALOG_EVERY_S: u64 = 3;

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
    let mut symbols: Vec<String> = match catalog::load(&mut conn).await {
        Ok(v) => v,
        Err(e) => {
            eprintln!("sync-dnse: catalog read failed at start ({e}); polling nothing until it answers");
            Vec::new()
        }
    };
    if symbols.is_empty() {
        eprintln!("sync-dnse: no symbols selected; set {} to poll", catalog::limit_key());
    }
    eprintln!(
        "sync-dnse: starting, {} symbol(s), {} account(s) configured (values not printed)",
        symbols.len(),
        accounts.len()
    );

    // The daily pass reads the catalog each time it runs (every DAILY_EVERY).
    let daily_http = http.clone();
    let daily_account = Arc::clone(&account);
    let mut daily_conn = conn.clone();
    tokio::spawn(async move {
        let mut bucket = Bucket::new(2.0, 2.0, chrono::Utc::now().timestamp());
        loop {
            let daily_symbols = match catalog::load(&mut daily_conn).await {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("sync-dnse: catalog read failed for the D1 pass ({e}); skipping it");
                    Vec::new()
                }
            };
            let n = refresh_daily(&daily_http, &daily_account, &daily_symbols, &mut daily_conn, &mut bucket).await;
            eprintln!("sync-dnse: D1 pass wrote {n} bars");
            tokio::time::sleep(DAILY_EVERY).await;
        }
    });

    // Intraday pass: M5, M15 and H1 over REST, every INTRADAY_EVERY, for the catalog's symbols.
    let intra_http = http.clone();
    let intra_account = Arc::clone(&account);
    let mut intra_conn = conn.clone();
    tokio::spawn(async move {
        let mut streaks = EmptyStreaks::default();
        let mut bucket = Bucket::new(2.0, 2.0, chrono::Utc::now().timestamp());
        loop {
            let intra_symbols = match catalog::load(&mut intra_conn).await {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("sync-dnse: catalog read failed for the intraday pass ({e}); skipping it");
                    Vec::new()
                }
            };
            for (tf, days) in INTRADAY {
                let n = refresh_intraday(&intra_http, &intra_account, &intra_symbols, &mut intra_conn, &mut bucket, tf, days, &mut streaks).await;
                eprintln!("sync-dnse: {tf} pass wrote {n} bars");
            }
            tokio::time::sleep(INTRADAY_EVERY).await;
        }
    });

    enum Step {
        Ended(SessionEnd),
        Changed(Vec<String>),
    }
    let mut catalog_conn = conn.clone();
    let mut throttle = Throttle::default();
    let mut backoff = 1u64;
    let mut first = true;
    loop {
        if !first && !symbols.is_empty() {
            match backfill_gap(&http, &account, &symbols, &mut conn).await {
                Ok(n) => eprintln!("sync-dnse: gap backfill wrote {n} bars"),
                Err(e) => eprintln!("sync-dnse: gap backfill failed: {e}"),
            }
        }
        first = false;
        if symbols.is_empty() {
            // Nothing selected: wait, then re-read the catalog. No socket is opened.
            tokio::time::sleep(std::time::Duration::from_secs(CATALOG_EVERY_S)).await;
            match catalog::load(&mut catalog_conn).await {
                Ok(v) => symbols = v,
                Err(e) => eprintln!("sync-dnse: catalog read failed ({e})"),
            }
            continue;
        }
        let step = {
            let session = run_session(&account, &symbols, &mut conn, &mut throttle);
            tokio::pin!(session);
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(CATALOG_EVERY_S));
            tick.tick().await;
            loop {
                tokio::select! {
                    end = &mut session => break Step::Ended(end),
                    _ = tick.tick() => match catalog::load(&mut catalog_conn).await {
                        Ok(v) if v != symbols => break Step::Changed(v),
                        Ok(_) => {}
                        Err(e) => eprintln!("sync-dnse: catalog read failed ({e}); keeping the live session"),
                    },
                }
            }
        };
        match step {
            Step::Changed(v) => {
                eprintln!("sync-dnse: catalog changed to {} symbol(s); restarting the session", v.len());
                symbols = v;
                backoff = 1;
            }
            Step::Ended(SessionEnd::Fatal(e)) => {
                eprintln!("sync-dnse: stopped: {e}");
                return ExitCode::from(1);
            }
            Step::Ended(SessionEnd::Transient(e)) => {
                eprintln!("sync-dnse: session ended ({e}); retrying in {backoff}s");
                tokio::time::sleep(std::time::Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(MAX_BACKOFF_SECS);
            }
        }
    }
}
