//! Bybit kline client (15-07 Task 1). Ported from the hub's `sources/bybit.rs`: the same interval
//! map, the same ticker parse (`S_` spot, `I_` inverse, `.MARK`, `.INDEX`), the same volume rule
//! (mark and index rows have no volume cell, so 0), and the same `retCode` error check.
//! Bybit returns rows newest first; `parse_klines` returns them oldest first.

use std::time::Duration;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Trade,
    Mark,
    Index,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Linear,
    Spot,
    Inverse,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Linear => "linear",
            Category::Spot => "spot",
            Category::Inverse => "inverse",
        }
    }
}

/// A parsed ticker. Accepts the hub's spelling with or without the `BYBIT_` prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticker {
    pub category: Category,
    pub symbol: String,
    pub kind: Kind,
}

impl Ticker {
    pub fn parse(raw: &str) -> Ticker {
        let mut t = raw.strip_prefix("BYBIT_").unwrap_or(raw);
        let mut kind = Kind::Trade;
        if let Some(rest) = t.strip_suffix(".MARK") {
            t = rest;
            kind = Kind::Mark;
        } else if let Some(rest) = t.strip_suffix(".INDEX") {
            t = rest;
            kind = Kind::Index;
        }
        let mut category = Category::Linear;
        if let Some(rest) = t.strip_prefix("S_") {
            t = rest;
            category = Category::Spot;
        } else if let Some(rest) = t.strip_prefix("I_") {
            t = rest;
            category = Category::Inverse;
        }
        Ticker { category, symbol: t.to_string(), kind }
    }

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

/// Bybit's `interval` spelling (the hub's map).
pub fn interval(tf: &str) -> Option<&'static str> {
    match tf {
        "M1" => Some("1"),
        "M5" => Some("5"),
        "M15" => Some("15"),
        "M30" => Some("30"),
        "H1" => Some("60"),
        "H4" => Some("240"),
        "D1" => Some("D"),
        _ => None,
    }
}

fn num(s: &str) -> Result<f64, String> {
    s.parse::<f64>().map_err(|_| format!("bad number '{s}'"))
}

/// Parses a kline reply (newest first, string cells) into bars oldest first.
/// Mark and index rows have five cells, so volume is 0.
///
/// A bar is complete when a newer bar is present in the same reply. The newest row is always
/// still forming. This does not read the local clock: a clock that runs ahead would otherwise
/// write a forming bar as closed. (The dev Windows clock was measured 58 s behind Bybit.)
pub fn parse_klines(rows: &[Vec<String>]) -> Result<Vec<Bar>, String> {
    let mut out = Vec::with_capacity(rows.len());
    for k in rows {
        let field = |i: usize| k.get(i).map(String::as_str).ok_or_else(|| "kline row too short".to_string());
        let open_ms: i64 = field(0)?.parse().map_err(|_| "bad kline time".to_string())?;
        out.push(Bar {
            ts: open_ms / 1000,
            o: num(field(1)?)?,
            h: num(field(2)?)?,
            l: num(field(3)?)?,
            c: num(field(4)?)?,
            v: if k.len() > 5 { num(&k[5])? } else { 0.0 },
            complete: false,
        });
    }
    out.reverse();
    // Oldest first now: every bar except the last (newest) has a newer bar after it, so it is closed.
    let n = out.len();
    for (i, b) in out.iter_mut().enumerate() {
        b.complete = i + 1 < n;
    }
    Ok(out)
}

/// Keeps only the bars that have closed (15-07 AC-4: the forming bar is never written).
pub fn closed_only(bars: &[Bar]) -> Vec<Bar> {
    bars.iter().copied().filter(|b| b.complete).collect()
}

#[derive(serde::Deserialize)]
struct Envelope {
    #[serde(rename = "retCode")]
    ret_code: i64,
    #[serde(rename = "retMsg", default)]
    ret_msg: String,
    result: Option<KlineList>,
}

#[derive(serde::Deserialize)]
struct KlineList {
    list: Vec<Vec<String>>,
}

/// One kline request. Errors: "http 403", "http 429", "retCode N: msg", or a transport cause.
pub async fn fetch(
    http: &reqwest::Client,
    base: &str,
    ticker: &Ticker,
    tf: &str,
    limit: usize,
) -> Result<Vec<Bar>, String> {
    let itv = interval(tf).ok_or_else(|| format!("unknown timeframe {tf}"))?;
    let ep = match ticker.kind {
        Kind::Trade => "kline",
        Kind::Mark => "mark-price-kline",
        Kind::Index => "index-price-kline",
    };
    let url = format!(
        "{}/v5/market/{ep}?category={}&symbol={}&interval={}&limit={}",
        base.trim_end_matches('/'),
        ticker.category.as_str(),
        ticker.symbol,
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
    if status == 429 || status == 403 {
        return Err(format!("http {status}"));
    }
    if !(200..300).contains(&status) {
        return Err(format!("http {status}"));
    }
    let env: Envelope = resp.json().await.map_err(|e| format!("decode: {e}"))?;
    if env.ret_code != 0 {
        return Err(format!("retCode {}: {}", env.ret_code, env.ret_msg));
    }
    let list = env.result.ok_or_else(|| "empty result".to_string())?.list;
    parse_klines(&list)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ts_ms: &str, c: &str, vol: Option<&str>) -> Vec<String> {
        let mut r = vec![ts_ms.into(), "10".into(), "11".into(), "9".into(), c.into()];
        if let Some(v) = vol {
            r.push(v.into());
        }
        r
    }

    #[test]
    fn ticker_parses_every_hub_form() {
        assert_eq!(Ticker::parse("BYBIT_BTCUSDT").kind, Kind::Trade);
        let spot = Ticker::parse("BYBIT_S_BTCUSDT.MARK");
        assert_eq!((spot.category, spot.kind, spot.symbol.as_str()), (Category::Spot, Kind::Mark, "BTCUSDT"));
        let inv = Ticker::parse("I_BTCUSD.INDEX");
        assert_eq!((inv.category, inv.kind), (Category::Inverse, Kind::Index));
    }


    #[test]
    fn rows_are_reversed_to_oldest_first_and_mark_rows_have_zero_volume() {
        let rows = vec![
            row("1796066160000", "11", None),
            row("1796066100000", "10", Some("7")),
        ];
        let bars = parse_klines(&rows).unwrap();
        assert_eq!(bars[0].ts, 1_796_066_100, "oldest first");
        assert_eq!(bars[0].v, 7.0);
        assert_eq!(bars[1].v, 0.0, "a mark row has no volume cell");
    }

    #[test]
    fn a_bar_with_a_newer_bar_after_it_is_closed_without_the_clock() {
        // Newest row is forming; the one before it is closed because a newer bar exists.
        let rows = vec![row("1796066160000", "11", Some("1")), row("1796066100000", "10", Some("7"))];
        let bars = parse_klines(&rows).unwrap();
        assert!(bars[0].complete && !bars[1].complete);
    }

    #[test]
    fn closed_only_drops_the_forming_bar() {
        let rows = vec![row("1796066160000", "11", Some("1")), row("1796066100000", "10", Some("7"))];
        let closed = closed_only(&parse_klines(&rows).unwrap());
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].ts, 1_796_066_100);
    }

    #[test]
    fn interval_map_covers_every_timeframe() {
        for tf in ALL_TFS {
            assert!(interval(tf).is_some() && tf_seconds(tf).is_some(), "{tf}");
        }
    }
}
