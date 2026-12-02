//! Deriv candle client (15-08 Task 2). Ported from the hub's `sources/deriv.rs`: the same
//! `ticks_history` request shape, the same candle parse (`epoch`, `open`, `high`, `low`, `close`,
//! volume 0), the same window plan and window count. A bar is closed when a newer candle is in the
//! same reply (the newest candle is still forming), so the clock is not read.

use serde_json::{json, Value};

use crate::pool::RpcPool;

pub const ALL_TFS: [&str; 7] = ["M1", "M5", "M15", "M30", "H1", "H4", "D1"];
/// Deriv returns at most this many candles per reply.
pub const WINDOW: i64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub ts: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: f64,
    pub complete: bool,
}

pub fn tf_name(s: &str) -> Option<&'static str> {
    ALL_TFS.iter().copied().find(|t| *t == s)
}

/// Candle length in seconds (the hub's `Tf::secs`).
pub fn granularity(tf: &str) -> Option<i64> {
    match tf {
        "M1" => Some(60),
        "M5" => Some(300),
        "M15" => Some(900),
        "M30" => Some(1800),
        "H1" => Some(3600),
        "H4" => Some(14_400),
        "D1" => Some(86_400),
        _ => None,
    }
}

fn as_f64(v: &Value) -> Result<f64, String> {
    match v {
        Value::Number(n) => n.as_f64().ok_or_else(|| "bad number".to_string()),
        Value::String(s) => s.parse().map_err(|_| format!("could not convert string to float: '{s}'")),
        _ => Err("bad number".into()),
    }
}

/// `_deriv_bars`: an `error` reply raises with Deriv's message. Candles come back oldest first.
/// The last candle is the forming one, so every earlier candle is complete.
pub fn bars_of(r: &Value) -> Result<Vec<Bar>, String> {
    if let Some(err) = r.get("error").filter(|e| !e.is_null()) {
        let msg = err.get("message").and_then(Value::as_str).unwrap_or("Deriv error");
        return Err(msg.to_string());
    }
    let Some(candles) = r.get("candles").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut out: Vec<Bar> = candles
        .iter()
        .map(|c| {
            Ok(Bar {
                ts: as_f64(&c["epoch"])? as i64,
                o: as_f64(&c["open"])?,
                h: as_f64(&c["high"])?,
                l: as_f64(&c["low"])?,
                c: as_f64(&c["close"])?,
                v: 0.0,
                complete: false,
            })
        })
        .collect::<Result<_, String>>()?;
    out.sort_by_key(|b| b.ts);
    let n = out.len();
    for (i, b) in out.iter_mut().enumerate() {
        b.complete = i + 1 < n;
    }
    Ok(out)
}

/// Back-to-back windows of `WINDOW` candles ending at `end`, newest first. Pure.
pub fn window_plan(end: i64, g: i64, n: usize) -> Vec<(i64, i64)> {
    let span = WINDOW * g;
    (0..n as i64).map(|k| (end - (k + 1) * span + g, end - k * span)).collect()
}

/// How many windows to ask for next: `max(1, min(10, ceil((limit - got) / 1000)))`. Pure.
pub fn windows_needed(limit: i64, got: usize) -> usize {
    let missing = (limit - got as i64).max(0);
    let n = (missing + WINDOW - 1) / WINDOW;
    n.clamp(1, 10) as usize
}

/// The market groups the hub serves (the hub's `group_of`): forex, commodities, crypto, indices.
pub fn in_hub_groups(market: &str) -> bool {
    matches!(market, "forex" | "commodities" | "cryptocurrency" | "indices")
}

/// The symbols to sync when none are configured: every active symbol in the hub's groups, as the
/// hub's `symbols()` lists them (`underlying_symbol`, filtered by `market`). Pure.
pub fn symbols_from_active(r: &Value) -> Result<Vec<String>, String> {
    if let Some(err) = r.get("error").filter(|e| !e.is_null()) {
        return Err(err.get("message").and_then(Value::as_str).unwrap_or("Deriv error").to_string());
    }
    let rows = r.get("active_symbols").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<String> = rows
        .iter()
        .filter(|row| row.get("market").and_then(Value::as_str).is_some_and(in_hub_groups))
        .filter_map(|row| row.get("underlying_symbol").and_then(Value::as_str).map(str::to_string))
        .collect();
    out.sort();
    out.dedup();
    if out.is_empty() {
        return Err("Deriv returned no symbols in the hub's groups".into());
    }
    Ok(out)
}

/// The symbols to add and to drop when the active list changes (15-08 AC-3, refresh when no list is configured).
/// `added` are listed now but not synced; `removed` are synced now but no longer listed. Pure.
pub fn diff_symbols(current: &[String], listed: &[String]) -> (Vec<String>, Vec<String>) {
    let added = listed.iter().filter(|s| !current.contains(s)).cloned().collect();
    let removed = current.iter().filter(|s| !listed.contains(s)).cloned().collect();
    (added, removed)
}

/// Asks Deriv for its active symbols (one request, `active_symbols: brief`).
pub async fn active_symbols(pool: &RpcPool) -> Result<Vec<String>, String> {
    let r = pool.request(json!({"active_symbols": "brief"})).await?;
    symbols_from_active(&r)
}

/// Keeps only the candles that have closed (the forming one is never written, 15-08 AC-5).
pub fn closed_only(bars: &[Bar]) -> Vec<Bar> {
    bars.iter().copied().filter(|b| b.complete).collect()
}

/// One request for the newest `count` candles (the sync asks for 2: the closed one and the forming one).
pub async fn fetch(pool: &RpcPool, symbol: &str, tf: &str, count: i64) -> Result<Vec<Bar>, String> {
    let g = granularity(tf).ok_or_else(|| format!("unknown timeframe {tf}"))?;
    let r = pool
        .request(json!({"ticks_history": symbol, "style": "candles", "granularity": g,
                        "count": count.min(WINDOW), "end": "latest", "adjust_start_time": 1}))
        .await?;
    bars_of(&r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_candle_is_forming_and_the_rest_are_complete() {
        let r = json!({"candles": [
            {"epoch": 1_796_066_160, "open": 2.0, "high": 2.0, "low": 2.0, "close": 2.0},
            {"epoch": 1_796_066_100, "open": 1.0, "high": 1.0, "low": 1.0, "close": 1.0}
        ]});
        let bars = bars_of(&r).unwrap();
        assert_eq!(bars[0].ts, 1_796_066_100, "oldest first");
        assert!(bars[0].complete && !bars[1].complete);
        assert_eq!(bars[0].v, 0.0, "Deriv volume is always 0");
    }

    #[test]
    fn an_error_reply_raises_with_deriv_message() {
        let r = json!({"error": {"message": "Market is closed"}});
        assert_eq!(bars_of(&r).unwrap_err(), "Market is closed");
    }

    #[test]
    fn window_count_and_plan_match_the_hub_rule() {
        assert_eq!(windows_needed(1, 0), 1);
        assert_eq!(windows_needed(2500, 0), 3);
        assert_eq!(windows_needed(50_000, 0), 10, "capped at ten");
        let plan = window_plan(10_000, 60, 2);
        assert_eq!(plan[0], (10_000 - 1000 * 60 + 60, 10_000));
    }

    #[test]
    fn active_symbols_keep_only_the_hub_groups() {
        let r = json!({"active_symbols": [
            {"underlying_symbol": "frxEURUSD", "market": "forex"},
            {"underlying_symbol": "OTC_NDX", "market": "indices"},
            {"underlying_symbol": "R_100", "market": "synthetic_index"}
        ]});
        assert_eq!(symbols_from_active(&r).unwrap(), vec!["OTC_NDX", "frxEURUSD"]);
    }

    #[test]
    fn diff_finds_new_and_gone_symbols() {
        let cur = vec!["frxEURUSD".to_string(), "OTC_NDX".to_string()];
        let listed = vec!["OTC_NDX".to_string(), "OTC_DJI".to_string()];
        let (added, removed) = diff_symbols(&cur, &listed);
        assert_eq!(added, vec!["OTC_DJI"]);
        assert_eq!(removed, vec!["frxEURUSD"]);
    }

    #[test]
    fn granularity_covers_every_timeframe() {
        for tf in ALL_TFS {
            assert!(granularity(tf).is_some(), "{tf}");
        }
    }
}

#[cfg(test)]
mod closed_only_guard {
    use super::*;

    // Must-not-break check for 15-08: the forming candle (complete == false) is never written.
    #[test]
    fn closed_only_drops_the_forming_bar() {
        let closed = Bar { ts: 1, o: 1.0, h: 2.0, l: 0.5, c: 1.5, v: 10.0, complete: true };
        let forming = Bar { ts: 2, o: 1.5, h: 1.6, l: 1.4, c: 1.55, v: 3.0, complete: false };
        let out = closed_only(&[closed, forming]);
        assert_eq!(out.len(), 1, "forming bar must not survive closed_only");
        assert_eq!(out[0].ts, 1);
        assert!(out.iter().all(|b| b.complete));
    }
}
