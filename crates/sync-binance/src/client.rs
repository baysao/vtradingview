//! Binance klines client (15-06 Task 1). Ported from the hub's `sources/binance.rs`: the same
//! interval map, the same symbol mapping (`bsym_of`), the same kline row parse. The crypto list is
//! the one in hub-types (`BINANCE_CRYPTO`).

use std::time::Duration;

use hub_types::market::BINANCE_CRYPTO;

pub const ALL_TFS: [&str; 7] = ["M1", "M5", "M15", "M30", "H1", "H4", "D1"];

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

/// The default symbol set: every crypto ticker the hub serves.
pub fn default_symbols() -> Vec<String> {
    BINANCE_CRYPTO.iter().map(|(t, _)| (*t).to_string()).collect()
}

pub fn tf_name(s: &str) -> Option<&'static str> {
    ALL_TFS.iter().copied().find(|t| *t == s)
}

pub fn tf_seconds(tf: &str) -> Option<i64> {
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

/// `interval` spelling (the hub's map).
pub fn interval(tf: &str) -> Option<&'static str> {
    match tf {
        "M1" => Some("1m"),
        "M5" => Some("5m"),
        "M15" => Some("15m"),
        "M30" => Some("30m"),
        "H1" => Some("1h"),
        "H4" => Some("4h"),
        "D1" => Some("1d"),
        _ => None,
    }
}

/// Uppercase, strip an `EXCHANGE:` prefix, map gold to PAXG, and any other `XXXUSD` to `XXXUSDT`
/// (the hub's `bsym_of`).
pub fn bsym_of(symbol: &str) -> String {
    let up = symbol.to_uppercase();
    let s = up.rsplit(':').next().unwrap_or("").to_string();
    if s == "XAUUSD" {
        return "PAXGUSDT".to_string();
    }
    if s.ends_with("USD") {
        format!("{s}T")
    } else {
        s
    }
}

fn num(v: &serde_json::Value) -> Result<f64, String> {
    match v {
        serde_json::Value::String(s) => s.parse::<f64>().map_err(|_| format!("bad number '{s}'")),
        serde_json::Value::Number(n) => n.as_f64().ok_or_else(|| "bad number".to_string()),
        _ => Err("bad kline cell".into()),
    }
}

/// Parses kline rows (oldest first, as Binance sends them).
pub fn parse_klines(rows: &serde_json::Value) -> Result<Vec<Bar>, String> {
    let arr = rows.as_array().ok_or_else(|| "klines reply is not a list".to_string())?;
    let mut out = Vec::with_capacity(arr.len());
    for k in arr {
        let cell = |i: usize| k.get(i).ok_or_else(|| "kline row too short".to_string());
        let open_ms = cell(0)?.as_i64().ok_or_else(|| "bad kline time".to_string())?;
        let ts = open_ms / 1000;
        out.push(Bar {
            ts,
            o: num(cell(1)?)?,
            h: num(cell(2)?)?,
            l: num(cell(3)?)?,
            c: num(cell(4)?)?,
            v: num(cell(5)?)?,
            complete: false,
        });
    }
    // Oldest first: a bar is closed when a newer bar is in the reply. The newest row is forming.
    // The clock is not read (a clock ahead of the exchange would write a forming bar as closed).
    let n = out.len();
    for (i, b) in out.iter_mut().enumerate() {
        b.complete = i + 1 < n;
    }
    Ok(out)
}

/// Keeps only the bars that have closed. The forming bar is never written (15-06 AC-5).
pub fn closed_only(bars: &[Bar]) -> Vec<Bar> {
    bars.iter().copied().filter(|b| b.complete).collect()
}

/// One klines request. Errors are the status (and Retry-After when given) or the transport cause.
pub async fn fetch(
    http: &reqwest::Client,
    base: &str,
    symbol: &str,
    tf: &str,
    limit: usize,
) -> Result<Vec<Bar>, String> {
    let itv = interval(tf).ok_or_else(|| format!("unknown timeframe {tf}"))?;
    let url = format!(
        "{}/api/v3/klines?symbol={}&interval={}&limit={}",
        base.trim_end_matches('/'),
        bsym_of(symbol),
        itv,
        limit.min(1000)
    );
    let resp = http
        .get(&url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| if e.is_timeout() { "timeout".to_string() } else { format!("transport: {e}") })?;
    let status = resp.status().as_u16();
    if status == 429 || status == 418 {
        let retry = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(60);
        return Err(format!("http {status} retry-after={retry}"));
    }
    if !(200..300).contains(&status) {
        return Err(format!("http {status}"));
    }
    let rows: serde_json::Value = resp.json().await.map_err(|e| format!("decode: {e}"))?;
    parse_klines(&rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_default_set_is_the_hub_crypto_list() {
        assert_eq!(default_symbols().len(), 9);
        assert_eq!(default_symbols()[0], "BTCUSD");
    }

    #[test]
    fn symbol_mapping_matches_the_hub() {
        assert_eq!(bsym_of("BINANCE:ETHUSD"), "ETHUSDT");
        assert_eq!(bsym_of("xauusd"), "PAXGUSDT");
    }

    #[test]
    fn klines_parse_in_order_and_mark_the_forming_row() {
        // open 1_796_066_100 (ms 1_796_066_100_000), one minute long.
        let rows = json!([
            [1_796_066_100_000i64, "10.0", "11.0", "9.0", "10.5", "3.0", 0, "x", 1, "x", "x", "x"],
            [1_796_066_160_000i64, "10.5", "12.0", "10.0", "11.0", "4.0", 0, "x", 1, "x", "x", "x"]
        ]);
        // now is inside the second bar, so only the first is closed.
        let bars = parse_klines(&rows).unwrap();
        assert_eq!(bars[0].ts, 1_796_066_100);
        assert!(bars[0].complete);
        assert!(!bars[1].complete, "the forming row is not complete");
    }

    #[test]
    fn closed_only_never_keeps_the_forming_row() {
        let rows = json!([
            [1_796_066_100_000i64, "10.0", "11.0", "9.0", "10.5", "3.0", 0, "x", 1, "x", "x", "x"],
            [1_796_066_160_000i64, "10.5", "12.0", "10.0", "11.0", "4.0", 0, "x", 1, "x", "x", "x"]
        ]);
        let closed = closed_only(&parse_klines(&rows).unwrap());
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].ts, 1_796_066_100);
    }

    #[test]
    fn a_short_row_is_refused() {
        assert!(parse_klines(&json!([[1_796_066_100_000i64]])).is_err());
    }
}
