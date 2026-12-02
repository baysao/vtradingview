//! One-shot history crawl (`sync-fireant --backfill-mxv [days]` or `--backfill-all [days]`). One
//! historical-quotes call per symbol over `days` back, merged into each symbol's shared ring. It
//! does not poll and exits when the list is done.

use std::time::Duration;

use chrono::Utc;

use crate::fireant::{FireAnt, FireAntApi};
use crate::mxv::redis_sink::{Candle, RedisSink};

/// Days of history asked for when no count is given. The ring keeps 500 candles.
pub const DEFAULT_DAYS: i64 = 500;
/// Pause between symbols, so one account stays under the FireAnt rate limit.
pub const PAUSE: Duration = Duration::from_secs(3);

/// Crawls every symbol once. Returns one line per symbol: what was fetched and what the ring holds.
/// A failed symbol is reported and skipped; it does not stop the crawl.
pub async fn run(
    api: &FireAntApi,
    sink: &RedisSink,
    days: i64,
    symbols: &[String],
    skip_existing: bool,
) -> Vec<String> {
    let to = Utc::now().date_naive();
    let from = to - chrono::Duration::days(days);
    let mut lines = Vec::with_capacity(symbols.len());
    for symbol in symbols {
        if skip_existing && sink.ring_exists(symbol).await.unwrap_or(true) {
            lines.push(format!("{symbol}: skipped, a ring already exists (another source may own it)"));
            continue;
        }
        let line = match api.bars(symbol, from, to).await {
            Ok(bars) => {
                let candles: Vec<Candle> = bars
                    .iter()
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
                    .collect();
                match sink.merge_backfill(symbol, &candles).await {
                    Ok(held) => format!("{symbol}: fetched {}, ring holds {held}", candles.len()),
                    Err(e) => format!("{symbol}: fetched {}, write failed: {e}", candles.len()),
                }
            }
            Err(e) => format!("{symbol}: fetch failed: {e}"),
        };
        lines.push(line);
        tokio::time::sleep(PAUSE).await;
    }
    lines
}
