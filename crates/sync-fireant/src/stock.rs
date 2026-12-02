//! Stock daily bars (15-02): the FireAnt stock universe, a paged backfill, and the daily refresh.
//!
//! Writes go through the same shared-ring sink as MXV: `bars:shared:D1:{symbol}`, accumulate
//! and dedupe by ts. No other key. Off unless `STOCK_SYNC_ENABLED=1`.

use std::collections::BTreeMap;
use std::sync::Arc;

use chrono::{NaiveDate, TimeZone};

use crate::fireant::{Bar, FireAntApi, FireAntError, Instrument};
use crate::mxv::poller::ErrorSink;
use crate::mxv::redis_sink::{Candle, RedisSink, Sink};

/// Days of history a backfill asks for (AC-2).
pub const BACKFILL_DAYS: i64 = 500;
/// Page size per history request. Unmeasured: the checkpoint sets the real one (AC-5).
pub const PAGE_LIMIT: usize = 100;
/// Trading days refreshed each night (AC-3).
pub const REFRESH_DAYS: usize = 5;
/// Vietnam is UTC+7 with no daylight saving.
pub const VN_OFFSET_SECS: i32 = 7 * 3600;
/// The exchanges the stock universe covers (AC-1).
pub const STOCK_EXCHANGES: [&str; 3] = ["HSX", "HNX", "UPCOM"];

/// Stock job settings. Read from the environment, never logged.
#[derive(Debug, Clone, PartialEq)]
pub struct StockConfig {
    pub enabled: bool,
    /// Local hour (Asia/Ho_Chi_Minh) the nightly pass starts.
    pub hour: u32,
}

impl StockConfig {
    /// Pure parse, so the rules are testable without touching the process environment.
    pub fn from_values(enabled: Option<&str>, hour: Option<&str>) -> Result<Self, String> {
        let enabled = matches!(enabled.map(str::trim), Some("1") | Some("true"));
        let hour = match hour.map(str::trim) {
            None | Some("") => 16,
            Some(h) => h
                .parse::<u32>()
                .ok()
                .filter(|h| *h < 24)
                .ok_or_else(|| format!("STOCK_SYNC_HOUR must be 0..23, got {h:?}"))?,
        };
        Ok(Self { enabled, hour })
    }

    pub fn from_env() -> Result<Self, String> {
        Self::from_values(
            std::env::var("STOCK_SYNC_ENABLED").ok().as_deref(),
            std::env::var("STOCK_SYNC_HOUR").ok().as_deref(),
        )
    }
}

/// The stock tickers on the covered exchanges, sorted and unique (AC-1). An empty result is an
/// error, not an empty success.
pub fn stock_universe(rows: &[Instrument]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = rows
        .iter()
        .filter(|r| r.kind.eq_ignore_ascii_case("stock"))
        .filter(|r| STOCK_EXCHANGES.contains(&r.exchange.as_str()))
        .map(|r| r.symbol.clone())
        .collect();
    out.sort();
    out.dedup();
    if out.is_empty() {
        return Err("stock universe is empty: /instruments returned no stock rows".into());
    }
    Ok(out)
}

/// Merges pages into one oldest-first series, deduplicated by date (AC-2).
pub fn merge_oldest_first(pages: Vec<Vec<Bar>>) -> Vec<Bar> {
    let mut by_date: BTreeMap<NaiveDate, Bar> = BTreeMap::new();
    for bar in pages.into_iter().flatten() {
        by_date.entry(bar.date).or_insert(bar);
    }
    by_date.into_values().collect()
}

/// Daily bars to the shared-ring candle shape: ts is 00:00 UTC of the bar date.
pub fn to_candles(bars: &[Bar]) -> Vec<Candle> {
    bars.iter()
        .map(|b| Candle {
            ts: b
                .date
                .and_hms_opt(0, 0, 0)
                .map(|d| d.and_utc().timestamp())
                .unwrap_or_default(),
            o: b.open,
            h: b.high,
            l: b.low,
            c: b.close,
            v: b.volume,
        })
        .collect()
}

/// Pages back from `end` until `BACKFILL_DAYS` of history or an empty page (AC-2). No page
/// is requested twice: the offset advances by what each page returned.
pub async fn backfill(
    api: &FireAntApi,
    symbol: &str,
    end: NaiveDate,
) -> Result<Vec<Bar>, FireAntError> {
    let start = end - chrono::Duration::days(BACKFILL_DAYS);
    let mut pages = Vec::new();
    let mut offset = 0usize;
    let mut total = 0usize;
    while total < BACKFILL_DAYS as usize {
        let page = api
            .history_page(symbol, start, end, offset, PAGE_LIMIT)
            .await?;
        let n = page.len();
        pages.push(page);
        if n == 0 {
            break;
        }
        offset += n;
        total += n;
    }
    let mut merged = merge_oldest_first(pages);
    let keep = BACKFILL_DAYS as usize;
    if merged.len() > keep {
        merged.drain(..merged.len() - keep);
    }
    Ok(merged)
}

/// The nightly refresh: the last `REFRESH_DAYS` trading rows. The sink drops any date already
/// stored, so only newer dates are appended (AC-3).
pub async fn refresh(
    api: &FireAntApi,
    symbol: &str,
    today: NaiveDate,
) -> Result<Vec<Bar>, FireAntError> {
    // Ten calendar days covers five trading days across a weekend and a holiday.
    let start = today - chrono::Duration::days(10);
    let rows = api
        .history_page(symbol, start, today, 0, PAGE_LIMIT)
        .await?;
    let mut merged = merge_oldest_first(vec![rows]);
    if merged.len() > REFRESH_DAYS {
        merged.drain(..merged.len() - REFRESH_DAYS);
    }
    Ok(merged)
}

/// The next nightly start after `now`, at `hour` Vietnam time (AC-3 scheduling).
pub fn next_run_utc(
    now: chrono::DateTime<chrono::Utc>,
    hour: u32,
) -> chrono::DateTime<chrono::Utc> {
    let vn = chrono::FixedOffset::east_opt(VN_OFFSET_SECS).expect("valid offset");
    let local = now.with_timezone(&vn);
    let mut day = local.date_naive();
    let at = |d: NaiveDate| {
        vn.from_local_datetime(&d.and_hms_opt(hour, 0, 0).expect("hour in range"))
            .single()
            .expect("fixed offset is unambiguous")
    };
    let mut target = at(day);
    if target <= local {
        day = day.succ_opt().expect("date in range");
        target = at(day);
    }
    target.with_timezone(&chrono::Utc)
}

/// One ticker's fetch: the paged backfill on the first pass, the nightly refresh after that.
async fn fetch_one(
    api: &FireAntApi,
    symbol: &str,
    today: NaiveDate,
    backfill_all: bool,
) -> Result<Vec<Bar>, FireAntError> {
    if backfill_all {
        backfill(api, symbol, today).await
    } else {
        refresh(api, symbol, today).await
    }
}

/// One pass over the universe. `backfill_all` runs the paged history for every ticker (the
/// first pass); otherwise each ticker gets the nightly refresh. One retry per ticker, then the
/// failure goes to the error sink and the pass continues (AC-3, AC-4). Returns tickers written.
pub async fn run_pass(
    api: &FireAntApi,
    sink: &dyn Sink,
    errors: &dyn ErrorSink,
    today: NaiveDate,
    backfill_all: bool,
) -> Result<usize, String> {
    let rows = match api.instruments().await {
        Ok(rows) => rows,
        Err(e) => {
            errors.capture(&e, "stock instruments");
            api.instruments().await.map_err(|e| e.to_string())?
        }
    };
    let universe = stock_universe(&rows)?;
    eprintln!("stock: universe {} tickers", universe.len());
    let mut written = 0usize;
    for symbol in &universe {
        let bars = match fetch_one(api, symbol, today, backfill_all).await {
            Ok(b) => Ok(b),
            Err(_) => fetch_one(api, symbol, today, backfill_all).await,
        };
        match bars {
            Ok(bars) => {
                let candles = to_candles(&bars);
                match sink.write_bars(symbol, &candles).await {
                    Ok(()) => written += 1,
                    Err(e) => errors.capture(
                        &FireAntError::Transport(e.to_string()),
                        &format!("stock={symbol} write_bars"),
                    ),
                }
            }
            Err(e) => errors.capture(&e, &format!("stock={symbol}")),
        }
    }
    Ok(written)
}

/// The nightly loop: first pass backfills, every later pass refreshes. Runs until the process
/// stops. Started only when `STOCK_SYNC_ENABLED=1`.
pub async fn run_daily(
    api: Arc<FireAntApi>,
    sink: Arc<RedisSink>,
    errors: Arc<dyn ErrorSink>,
    cfg: StockConfig,
) {
    let mut first = true;
    loop {
        let now = chrono::Utc::now();
        let wait = (next_run_utc(now, cfg.hour) - now)
            .to_std()
            .unwrap_or_default();
        tokio::time::sleep(wait).await;
        let today = chrono::Utc::now().date_naive();
        match run_pass(&api, sink.as_ref(), errors.as_ref(), today, first).await {
            Ok(n) => eprintln!("stock: pass wrote {n} tickers (backfill={first})"),
            Err(e) => eprintln!("stock: pass failed: {e}"),
        }
        first = false;
    }
}
