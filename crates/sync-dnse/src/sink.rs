//! The shared-ring writer for DNSE. Copies the `redis_bars` rules (dedupe by last ts, RPUSH,
//! LTRIM to cap) without depending on hub-core. Writes closed bars only. Never DEL.

use redis::aio::ConnectionManager;
use redis::AsyncCommands;

use crate::rest::Bar;

/// The shared key for one timeframe and symbol.
pub fn shared_key(tf: &str, symbol: &str) -> String {
    format!("bars:shared:{tf}:{symbol}")
}

/// Caps copied from `redis_bars::cap`.
pub fn cap(tf: &str) -> i64 {
    match tf {
        "M1" | "M5" => 5_000,
        "M15" | "M30" | "H1" => 2_000,
        _ => 500,
    }
}

/// The bars strictly newer than the stored tail. `incoming` must be oldest first.
pub fn newer_than(last_ts: Option<i64>, incoming: &[Bar]) -> Vec<Bar> {
    incoming
        .iter()
        .filter(|b| last_ts.is_none_or(|t| b.ts > t))
        .cloned()
        .collect()
}

/// Appends the newer closed bars and trims to the cap.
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
        .map(|b| {
            serde_json::json!({"ts": b.ts, "o": b.o, "h": b.h, "l": b.l, "c": b.c, "v": b.v})
                .to_string()
        })
        .collect();
    let n = jsons.len();
    redis::pipe()
        .cmd("RPUSH")
        .arg(&key)
        .arg(&jsons)
        .ignore()
        .cmd("LTRIM")
        .arg(&key)
        .arg(-cap(tf))
        .arg(-1)
        .ignore()
        .query_async::<()>(conn)
        .await?;
    Ok(n)
}

/// What a live bar does to the ring: append a newer bar, replace the tail in place for the same
/// ts, or drop a bar older than the tail (AC-4 of 15-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TailAction {
    Append,
    ReplaceTail,
    Drop,
}

pub fn tail_action(last_ts: Option<i64>, ts: i64) -> TailAction {
    match last_ts {
        None => TailAction::Append,
        Some(t) if ts > t => TailAction::Append,
        Some(t) if ts == t => TailAction::ReplaceTail,
        Some(_) => TailAction::Drop,
    }
}

/// The ts of the newest stored bar for a symbol, if any.
pub async fn tail_ts(
    conn: &mut ConnectionManager,
    tf: &str,
    symbol: &str,
) -> Result<Option<i64>, redis::RedisError> {
    let last: Option<String> = conn.lindex(shared_key(tf, symbol), -1).await?;
    Ok(last.and_then(|j| {
        serde_json::from_str::<serde_json::Value>(&j)
            .ok()
            .and_then(|v| v.get("ts").and_then(|t| t.as_i64()))
    }))
}

fn bar_json(b: &Bar, complete: bool) -> String {
    serde_json::json!({"ts": b.ts, "o": b.o, "h": b.h, "l": b.l, "c": b.c, "v": b.v, "complete": complete})
        .to_string()
}

/// Applies one live bar (forming or closed) with the tail rule. `complete` is stored as given;
/// the caller sets it only when the bar's end has passed. Never deletes the key.
pub async fn upsert_live(
    conn: &mut ConnectionManager,
    tf: &str,
    symbol: &str,
    bar: &Bar,
    complete: bool,
) -> Result<TailAction, redis::RedisError> {
    let key = shared_key(tf, symbol);
    let last_ts = tail_ts(conn, tf, symbol).await?;
    let action = tail_action(last_ts, bar.ts);
    let json = bar_json(bar, complete);
    match action {
        TailAction::Append => {
            redis::pipe()
                .cmd("RPUSH").arg(&key).arg(&json).ignore()
                .cmd("LTRIM").arg(&key).arg(-cap(tf)).arg(-1).ignore()
                .query_async::<()>(conn)
                .await?;
        }
        TailAction::ReplaceTail => {
            let _: () = conn.lset(&key, -1, json).await?;
        }
        TailAction::Drop => {}
    }
    Ok(action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_tail_rule_appends_replaces_or_drops() {
        assert_eq!(tail_action(None, 5), TailAction::Append);
        assert_eq!(tail_action(Some(100), 160), TailAction::Append);
        assert_eq!(tail_action(Some(100), 100), TailAction::ReplaceTail);
        assert_eq!(tail_action(Some(100), 40), TailAction::Drop);
    }

    fn bar(ts: i64) -> Bar {
        Bar { ts, o: 1.0, h: 1.0, l: 1.0, c: 1.0, v: 1.0 }
    }

    #[test]
    fn key_is_the_shared_family_only() {
        assert_eq!(shared_key("D1", "FPT"), "bars:shared:D1:FPT");
    }

    #[test]
    fn caps_match_the_hub_ring_sizes() {
        assert_eq!(cap("M1"), 5_000);
        assert_eq!(cap("H1"), 2_000);
        assert_eq!(cap("D1"), 500);
    }

    #[test]
    fn only_bars_after_the_tail_are_kept() {
        let got = newer_than(Some(200), &[bar(100), bar(200), bar(300)]);
        assert_eq!(got.iter().map(|b| b.ts).collect::<Vec<_>>(), vec![300]);
    }

    #[test]
    fn empty_ring_keeps_everything() {
        assert_eq!(newer_than(None, &[bar(1), bar(2)]).len(), 2);
    }
}
