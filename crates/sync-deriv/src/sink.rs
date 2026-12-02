//! The shared-ring writer for deriv (15-06 AC-4, AC-5). Only `bars:shared:{tf}:{symbol}` is written.
//! Rules match the hub's `redis_bars`: dedupe by last ts, RPUSH, LTRIM to cap(tf). Never DEL.

use redis::aio::ConnectionManager;
use redis::AsyncCommands;

use crate::client::Bar;

pub fn shared_key(tf: &str, symbol: &str) -> String {
    format!("bars:shared:{tf}:{symbol}")
}

/// Caps copied from the hub's `redis_bars::cap`.
pub fn cap(tf: &str) -> i64 {
    match tf {
        "M1" | "M5" => 5_000,
        "M15" | "M30" | "H1" => 2_000,
        _ => 500,
    }
}

/// The bars strictly newer than the stored tail. Input is oldest first.
pub fn newer_than(last_ts: Option<i64>, incoming: &[Bar]) -> Vec<Bar> {
    incoming.iter().filter(|b| last_ts.is_none_or(|t| b.ts > t)).copied().collect()
}

/// Appends the closed bars newer than the tail, then trims. Returns how many were written.
pub async fn write_closed(
    conn: &mut ConnectionManager,
    tf: &str,
    symbol: &str,
    bars: &[Bar],
) -> Result<usize, redis::RedisError> {
    let key = shared_key(tf, symbol);
    let last: Option<String> = conn.lindex(&key, -1).await?;
    let last_ts = last.and_then(|j| {
        serde_json::from_str::<serde_json::Value>(&j)
            .ok()
            .and_then(|v| v.get("ts").and_then(|t| t.as_i64()))
    });
    let fresh = newer_than(last_ts, bars);
    if fresh.is_empty() {
        return Ok(0);
    }
    let jsons: Vec<String> = fresh
        .iter()
        .map(|b| serde_json::json!({"ts": b.ts, "o": b.o, "h": b.h, "l": b.l, "c": b.c, "v": b.v}).to_string())
        .collect();
    let n = jsons.len();
    redis::pipe()
        .cmd("RPUSH").arg(&key).arg(&jsons).ignore()
        .cmd("LTRIM").arg(&key).arg(-cap(tf)).arg(-1).ignore()
        .query_async::<()>(conn)
        .await?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_windows_leave_the_ring_unchanged() {
        // 15-08 AC-7 (amended by D-042): an empty response writes nothing and never LTRIMs to empty.
        assert!(newer_than(Some(100), &[]).is_empty());
        assert!(newer_than(None, &[]).is_empty());
    }


    fn bar(ts: i64) -> Bar {
        Bar { ts, o: 1.0, h: 1.0, l: 1.0, c: 1.0, v: 0.0, complete: true }
    }

    #[test]
    fn key_is_the_shared_family_only() {
        assert_eq!(shared_key("H1", "XAUUSD"), "bars:shared:H1:XAUUSD");
    }

    #[test]
    fn a_repeated_fetch_adds_nothing() {
        let page = [bar(100), bar(160)];
        assert_eq!(newer_than(Some(160), &page).len(), 0, "same bars again: nothing new");
    }

    #[test]
    fn only_the_new_bar_is_appended() {
        let page = [bar(100), bar(160)];
        let new: Vec<i64> = newer_than(Some(100), &page).iter().map(|b| b.ts).collect();
        assert_eq!(new, vec![160]);
        assert_eq!(cap("M1"), 5_000);
        assert_eq!(cap("D1"), 500);
    }

    #[test]
    fn caps_match_the_hub_rule() {
        // Pinned to hub-core market::redis_bars::cap (M1/M5 5000; M15/M30/H1 2000; H4/D1 500).
        assert_eq!(cap("M5"), 5_000);
        assert_eq!(cap("H1"), 2_000);
        assert_eq!(cap("H4"), 500);
        assert_eq!(cap("D1"), 500);
    }
}
