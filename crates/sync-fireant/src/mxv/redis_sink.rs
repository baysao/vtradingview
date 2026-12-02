//! The Redis sink: writes daily bars to the shared ring and nothing else.
//!
//! - `bars:shared:D1:{base}` — RPUSH list of JSON candles {ts,o,h,l,c,v}, capped at 500.
//!
//! No quote, meta or per-source key is written. The hub reads the same shared key through
//! `RedisBars::read_shared`. Writes never delete: on any error the caller leaves prior data alone.

use redis::aio::ConnectionManager;

const BARS_CAP: usize = 500;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Candle {
    pub ts: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: i64,
}

/// The shared-key name for a base code's daily ring.
pub fn shared_d1_key(base: &str) -> String {
    format!("bars:shared:D1:{base}")
}

/// The seam tests inject fakes into. Returns are boxed so the trait is dyn-compatible.
pub trait Sink: Send + Sync {
    fn write_bars(
        &self,
        code: &str,
        candles: &[Candle],
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), redis::RedisError>> + Send + '_>,
    >;
}

/// The production sink over a reconnecting connection manager.
pub struct RedisSink {
    pub conn: ConnectionManager,
}

impl RedisSink {
    pub async fn connect(url: &str) -> Result<Self, redis::RedisError> {
        let client = redis::Client::open(url)?;
        Ok(Self {
            conn: client.get_connection_manager().await?,
        })
    }
}

impl Sink for RedisSink {
    fn write_bars(
        &self,
        code: &str,
        candles: &[Candle],
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), redis::RedisError>> + Send + '_>,
    > {
        let code = code.to_string();
        let candles: Vec<Candle> = candles.to_vec();
        Box::pin(async move {
            if candles.is_empty() {
                return Ok(());
            }
            let jsons: Vec<String> = candles
                .iter()
                .map(|c| serde_json::to_string(c).unwrap_or_default())
                .collect();
            // Accumulate, never replace: the poll re-sends a trailing window every cycle, so
            // dedupe by the last stored ts, then trim to the cap. A DEL would erase history.
            let key = shared_d1_key(&code);
            let mut conn = self.conn.clone();
            let last_ts: Option<i64> = redis::cmd("LINDEX")
                .arg(&key)
                .arg(-1)
                .query_async::<Option<String>>(&mut conn)
                .await
                .ok()
                .flatten()
                .and_then(|j| {
                    serde_json::from_str::<serde_json::Value>(&j)
                        .ok()
                        .and_then(|v| v.get("ts").and_then(|t| t.as_i64()))
                });
            let skip = match last_ts {
                Some(ts) => candles.iter().take_while(|c| c.ts <= ts).count(),
                None => 0,
            };
            if skip >= jsons.len() {
                return Ok(());
            }
            redis::pipe()
                .cmd("RPUSH")
                .arg(&key)
                .arg(&jsons[skip..])
                .ignore()
                .cmd("LTRIM")
                .arg(&key)
                .arg(-(BARS_CAP as isize))
                .arg(-1)
                .ignore()
                .query_async::<()>(&mut conn)
                .await
        })
    }
}

/// Union of the stored ring (raw JSON rows, kept verbatim) and a backfill, oldest first, one row
/// per ts. Incoming wins on a clash. A stored row that does not parse as a candle is kept as-is,
/// never dropped: a backfill must not delete history it cannot read. Keeps the newest `cap` rows.
pub fn merge_raw(existing: &[String], incoming: &[Candle], cap: usize) -> Vec<String> {
    let mut keyed: std::collections::BTreeMap<i64, String> = std::collections::BTreeMap::new();
    let mut unkeyed: Vec<String> = Vec::new();
    for raw in existing {
        match serde_json::from_str::<serde_json::Value>(raw)
            .ok()
            .and_then(|v| v.get("ts").and_then(|t| t.as_i64()))
        {
            Some(ts) => {
                keyed.insert(ts, raw.clone());
            }
            None => unkeyed.push(raw.clone()),
        }
    }
    for c in incoming {
        keyed.insert(c.ts, serde_json::to_string(c).unwrap_or_default());
    }
    let mut out = unkeyed;
    out.extend(keyed.into_values());
    if out.len() > cap {
        out.drain(..out.len() - cap);
    }
    out
}

impl RedisSink {
    /// One-shot backfill write (not the poll path). Reads the ring as raw rows, merges them with
    /// `incoming`, and replaces the list in one MULTI/EXEC, so a reader never sees it half written.
    /// Returns how many rows the ring holds afterwards.
    pub async fn merge_backfill(&self, code: &str, incoming: &[Candle]) -> Result<usize, redis::RedisError> {
        let key = shared_d1_key(code);
        let mut conn = self.conn.clone();
        let existing: Vec<String> = redis::cmd("LRANGE")
            .arg(&key)
            .arg(0)
            .arg(-1)
            .query_async(&mut conn)
            .await?;
        let merged = merge_raw(&existing, incoming, BARS_CAP);
        if merged.is_empty() {
            return Ok(0);
        }
        redis::pipe()
            .atomic()
            .cmd("DEL")
            .arg(&key)
            .ignore()
            .cmd("RPUSH")
            .arg(&key)
            .arg(&merged)
            .ignore()
            .query_async::<()>(&mut conn)
            .await?;
        Ok(merged.len())
    }
}

#[cfg(test)]
mod merge_tests {
    use super::*;

    fn c(ts: i64, close: f64) -> Candle {
        Candle { ts, o: close, h: close, l: close, c: close, v: 1 }
    }

    fn ts_of(row: &str) -> i64 {
        serde_json::from_str::<serde_json::Value>(row).unwrap()["ts"].as_i64().unwrap()
    }

    #[test]
    fn union_is_oldest_first_and_incoming_wins_a_clash() {
        let existing = vec![c(100, 1.0), c(200, 2.0)]
            .iter()
            .map(|x| serde_json::to_string(x).unwrap())
            .collect::<Vec<_>>();
        let incoming = [c(50, 0.5), c(200, 9.0), c(300, 3.0)];
        let out = merge_raw(&existing, &incoming, 500);
        let ts: Vec<i64> = out.iter().map(|r| ts_of(r)).collect();
        assert_eq!(ts, vec![50, 100, 200, 300]);
        assert!(out[2].contains("\"c\":9.0"), "incoming wins on the same ts: {}", out[2]);
    }

    #[test]
    fn a_stored_row_with_a_float_volume_is_kept_not_dropped() {
        let existing = vec![
            r#"{"ts":100,"o":1.0,"h":1.0,"l":1.0,"c":1.0,"v":3600.0}"#.to_string(),
            "not json at all".to_string(),
        ];
        let out = merge_raw(&existing, &[c(200, 2.0)], 500);
        assert_eq!(out.len(), 3, "no stored row may be lost: {out:?}");
        assert!(out.iter().any(|r| r.contains("3600.0")));
        assert!(out.iter().any(|r| r == "not json at all"));
    }

    #[test]
    fn keeps_only_the_newest_cap_rows() {
        let incoming: Vec<Candle> = (0..10).map(|i| c(i, i as f64)).collect();
        let out = merge_raw(&[], &incoming, 3);
        let ts: Vec<i64> = out.iter().map(|r| ts_of(r)).collect();
        assert_eq!(ts, vec![7, 8, 9]);
    }
}

impl RedisSink {
    /// True when the shared D1 ring for `code` already has data. Used by the all-symbols backfill,
    /// which must not merge into a ring another source (deriv, binance) already writes.
    pub async fn ring_exists(&self, code: &str) -> Result<bool, redis::RedisError> {
        let mut conn = self.conn.clone();
        redis::cmd("EXISTS").arg(shared_d1_key(code)).query_async::<bool>(&mut conn).await
    }
}
