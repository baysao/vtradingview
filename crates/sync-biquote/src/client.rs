//! Biquote OHLC client (15-05 Task 1). Ported from the hub's `feeds/biquote.rs`: the same interval
//! map, the same openTime parse, the same newest-first to oldest-first order. Closed bars only are
//! returned by `closed_only`.

use std::time::Duration;

pub const ALL_TFS: [&str; 7] = ["M1", "M5", "M15", "M30", "H1", "H4", "D1"];
pub const MAX_BARS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub ts: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: f64,
    /// False for the bar still forming (biquote's `isOpen`).
    pub complete: bool,
}

/// The timeframe names this service accepts, as `&'static str`.
pub fn tf_name(s: &str) -> Option<&'static str> {
    ALL_TFS.iter().copied().find(|t| *t == s)
}

/// Seconds in one bar of a timeframe.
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

/// The upstream's `interval` spelling (the hub's map).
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

/// `YYYY-MM-DDTHH:MM:SSZ` to epoch seconds (the hub's days_from_civil, unchanged).
pub fn parse_time(s: &str) -> Result<i64, String> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' {
        return Err(format!("bad openTime {s:?}"));
    }
    let d = |r: std::ops::Range<usize>| -> Result<i64, String> {
        s.get(r).and_then(|x| x.parse::<i64>().ok()).ok_or_else(|| format!("bad openTime {s:?}"))
    };
    let (year, month, day) = (d(0..4)?, d(5..7)?, d(8..10)?);
    let (hour, min, sec) = (d(11..13)?, d(14..16)?, d(17..19)?);
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Ok(days * 86_400 + hour * 3600 + min * 60 + sec)
}

/// Parses an upstream page (newest first) into bars oldest first, with `complete = !isOpen`.
pub fn parse_page(body: &serde_json::Value) -> Result<Vec<Bar>, String> {
    let rows = body
        .get("bars")
        .and_then(|b| b.as_array())
        .ok_or_else(|| "biquote reply has no bars array".to_string())?;
    let num = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_f64());
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let open_time = row
            .get("openTime")
            .and_then(|x| x.as_str())
            .ok_or_else(|| "biquote bar has no openTime".to_string())?;
        let volume = match num(row, "tickVolume") {
            Some(v) if v != 0.0 => v,
            _ => num(row, "volume").unwrap_or(0.0),
        };
        out.push(Bar {
            ts: parse_time(open_time)?,
            o: num(row, "open").ok_or("biquote bar has no open")?,
            h: num(row, "high").ok_or("biquote bar has no high")?,
            l: num(row, "low").ok_or("biquote bar has no low")?,
            c: num(row, "close").ok_or("biquote bar has no close")?,
            v: volume,
            complete: row.get("isOpen").and_then(|x| x.as_bool()) != Some(true),
        });
    }
    out.reverse();
    Ok(out)
}

/// Keeps only the bars that have closed.
pub fn closed_only(bars: &[Bar]) -> Vec<Bar> {
    bars.iter().copied().filter(|b| b.complete).collect()
}

/// One upstream request. The error text is the status or the transport cause, never a secret.
pub async fn fetch(
    http: &reqwest::Client,
    base: &str,
    symbol: &str,
    tf: &str,
    limit: usize,
) -> Result<Vec<Bar>, String> {
    let itv = interval(tf).ok_or_else(|| format!("unknown timeframe {tf}"))?;
    let url = format!(
        "{}/{}/ohlc?interval={}&limit={}",
        base.trim_end_matches('/'),
        symbol,
        itv,
        limit.min(MAX_BARS)
    );
    let resp = http
        .get(&url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "timeout".to_string()
            } else {
                format!("transport: {e}")
            }
        })?;
    let status = resp.status();
    if status.as_u16() == 429 {
        return Err("rate limited (429)".into());
    }
    if !status.is_success() {
        return Err(format!("http {}", status.as_u16()));
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| format!("decode: {e}"))?;
    parse_page(&body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_time_matches_the_utc_epoch() {
        assert_eq!(parse_time("2026-11-30T19:15:00Z").unwrap(), 1_796_066_100);
    }

    #[test]
    fn bad_open_time_is_refused() {
        assert!(parse_time("nope").is_err());
    }

    #[test]
    fn page_is_oldest_first_with_complete_from_is_open() {
        let body = json!({"bars": [
            {"openTime": "2026-11-30T19:16:00Z", "open": 2.0, "high": 2.0, "low": 2.0, "close": 2.0, "isOpen": true},
            {"openTime": "2026-11-30T19:15:00Z", "open": 1.0, "high": 1.0, "low": 1.0, "close": 1.0, "isOpen": false, "tickVolume": 7.0}
        ]});
        let bars = parse_page(&body).unwrap();
        assert_eq!(bars[0].ts, 1_796_066_100, "oldest first");
        assert!(bars[0].complete);
        assert_eq!(bars[0].v, 7.0, "tickVolume wins when set");
        assert!(!bars[1].complete, "the forming bar is not complete");
    }

    #[test]
    fn closed_only_drops_the_forming_bar() {
        let body = json!({"bars": [
            {"openTime": "2026-11-30T19:16:00Z", "open": 2.0, "high": 2.0, "low": 2.0, "close": 2.0, "isOpen": true},
            {"openTime": "2026-11-30T19:15:00Z", "open": 1.0, "high": 1.0, "low": 1.0, "close": 1.0, "isOpen": false}
        ]});
        let closed = closed_only(&parse_page(&body).unwrap());
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].ts, 1_796_066_100);
    }

    #[test]
    fn intervals_cover_every_timeframe() {
        for tf in ALL_TFS {
            assert!(interval(tf).is_some() && tf_seconds(tf).is_some(), "{tf}");
        }
    }
}
