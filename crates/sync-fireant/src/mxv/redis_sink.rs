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

/// Union of the stored ring and a backfill, oldest first, one candle per ts. Incoming wins on a
/// clash; the newest `cap` candles are kept. Pure, so the merge rule is tested without Redis.
pub fn merge_candles(existing: &[Candle], incoming: &[Candle], cap: usize) -> Vec<Candle> {
    let mut by_ts: std::collections::BTreeMap<i64, Candle> = std::collections::BTreeMap::new();
    for c in existing {
        by_ts.insert(c.ts, c.clone());
    }
    for c in incoming {
        by_ts.insert(c.ts, c.clone());
    }
    let mut out: Vec<Candle> = by_ts.into_values().collect();
    if out.len() > cap {
        out.drain(..out.len() - cap);
    }
    out
}

impl RedisSink {
    /// One-shot backfill write (not the poll path). Reads the ring, merges it with `incoming`,
    /// and replaces the list in one MULTI/EXEC, so a reader never sees the list half written.
    /// Returns how many candles the ring holds afterwards.
    pub async fn merge_backfill(&self, code: &str, incoming: &[Candle]) -> Result<usize, redis::RedisError> {
        let key = shared_d1_key(code);
        let mut conn = self.conn.clone();
        let raw: Vec<String> = redis::cmd("LRANGE")
            .arg(&key)
            .arg(0)
            .arg(-1)
            .query_async(&mut conn)
            .await?;
        let existing: Vec<Candle> = raw
            .iter()
            .filter_map(|j| serde_json::from_str::<Candle>(j).ok())
            .collect();
        let merged = merge_candles(&existing, incoming, BARS_CAP);
        if merged.is_empty() {
            return Ok(0);
        }
        let jsons: Vec<String> = merged
            .iter()
            .map(|c| serde_json::to_string(c).unwrap_or_default())
            .collect();
        redis::pipe()
            .atomic()
            .cmd("DEL")
            .arg(&key)
            .ignore()
            .cmd("RPUSH")
            .arg(&key)
            .arg(&jsons)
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

    #[test]
    fn union_is_oldest_first_and_incoming_wins_a_clash() {
        let existing = [c(100, 1.0), c(200, 2.0)];
        let incoming = [c(50, 0.5), c(200, 9.0), c(300, 3.0)];
        let out = merge_candles(&existing, &incoming, 500);
        let ts: Vec<i64> = out.iter().map(|x| x.ts).collect();
        assert_eq!(ts, vec![50, 100, 200, 300]);
        assert_eq!(out[2].c, 9.0, "incoming wins on the same ts");
    }

    #[test]
    fn keeps_only_the_newest_cap_candles() {
        let incoming: Vec<Candle> = (0..10).map(|i| c(i, i as f64)).collect();
        let out = merge_candles(&[], &incoming, 3);
        let ts: Vec<i64> = out.iter().map(|x| x.ts).collect();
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
