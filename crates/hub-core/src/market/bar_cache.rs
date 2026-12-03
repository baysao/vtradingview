//! The Redis read-through bar cache (15-17, D-051): one string key per timeframe and normalized
//! symbol, `bars:v2:{tf}:{symbol}`, holding the origin's last answer as JSON. The key expires one
//! timeframe length after it is written (M1 60 s ... D1 86,400 s). There is no stale copy: once the
//! key expires, the next request goes to the origin (D-051b).
//!
//! The prefix is new on purpose: the older `bars:shared:*` and `bars:{source}:*` keys are Redis
//! LISTs, and a string write to those names would fail with WRONGTYPE.

use hub_types::market::{Bar, Tf};
use redis::aio::ConnectionManager;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

pub const PREFIX: &str = "bars:v2";

/// The cache key for one timeframe and normalized symbol.
pub fn key(tf: Tf, symbol: &str) -> String {
    format!("{PREFIX}:{}:{symbol}", tf.as_str())
}

/// The key's life in seconds: exactly one timeframe length (D-051b).
pub fn ttl_secs(tf: Tf) -> u64 {
    tf.secs() as u64
}

/// Whether a request was answered from Redis or from the origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Hit,
    Miss,
}

type Locks = Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>;

/// The cache handle. Cheap to clone: the connection manager reconnects itself, and the lock map
/// is shared so concurrent misses for one key make one origin call.
#[derive(Clone)]
pub struct BarCache {
    conn: ConnectionManager,
    locks: Locks,
}

impl BarCache {
    pub fn new(conn: ConnectionManager) -> Self {
        Self {
            conn,
            locks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// The stored bars, or `None` when the key is absent or expired.
    pub async fn get(&self, tf: Tf, symbol: &str) -> Result<Option<Vec<Bar>>, String> {
        let mut conn = self.conn.clone();
        let raw: Option<String> = redis::cmd("GET")
            .arg(key(tf, symbol))
            .query_async(&mut conn)
            .await
            .map_err(|e| format!("bar cache read failed: {e}"))?;
        match raw {
            None => Ok(None),
            Some(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| format!("bar cache decode failed: {e}")),
        }
    }

    /// Stores the bars with `EX` = one timeframe length.
    pub async fn put(&self, tf: Tf, symbol: &str, bars: &[Bar]) -> Result<(), String> {
        let body = serde_json::to_string(bars).map_err(|e| format!("bar cache encode failed: {e}"))?;
        let mut conn = self.conn.clone();
        let _: () = redis::cmd("SET")
            .arg(key(tf, symbol))
            .arg(body)
            .arg("EX")
            .arg(ttl_secs(tf))
            .query_async(&mut conn)
            .await
            .map_err(|e| format!("bar cache write failed: {e}"))?;
        Ok(())
    }

    /// A Redis read error counts as a miss: an unreachable cache must not stop the chart.
    async fn lookup(&self, tf: Tf, symbol: &str) -> Option<Vec<Bar>> {
        match self.get(tf, symbol).await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(target: "server", every = 30, "{e}");
                None
            }
        }
    }

    /// Answers from Redis, or runs `fetch` once per key and stores a non-empty Ok answer.
    /// Concurrent callers for the same key wait on one lock and then read what the first stored.
    /// A failed fetch stores nothing and returns the origin's error text unchanged.
    pub async fn get_or_fetch<F, Fut>(
        &self,
        tf: Tf,
        symbol: &str,
        fetch: F,
    ) -> Result<(Vec<Bar>, Outcome), String>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Vec<Bar>, String>>,
    {
        if let Some(bars) = self.lookup(tf, symbol).await {
            return Ok((bars, Outcome::Hit));
        }
        let k = key(tf, symbol);
        let lock = {
            let mut map = self.locks.lock().unwrap_or_else(|p| p.into_inner());
            map.entry(k.clone()).or_default().clone()
        };
        let out = async {
            let _guard = lock.lock().await;
            if let Some(bars) = self.lookup(tf, symbol).await {
                return Ok((bars, Outcome::Hit));
            }
            let bars = fetch().await?;
            if !bars.is_empty() {
                if let Err(e) = self.put(tf, symbol, &bars).await {
                    tracing::warn!(target: "server", every = 30, "{e}");
                }
            }
            Ok((bars, Outcome::Miss))
        }
        .await;
        {
            // The map and this call hold the only references: nobody else waits on this key.
            let mut map = self.locks.lock().unwrap_or_else(|p| p.into_inner());
            if Arc::strong_count(&lock) == 2 {
                map.remove(&k);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names_tf_then_symbol() {
        assert_eq!(key(Tf::M1, "FPT"), "bars:v2:M1:FPT");
        assert_eq!(key(Tf::D1, "XAUUSD"), "bars:v2:D1:XAUUSD");
    }

    #[test]
    fn ttl_is_one_timeframe() {
        let want = [60, 300, 900, 1800, 3600, 14400, 86400];
        for (tf, secs) in Tf::ALL.iter().zip(want) {
            assert_eq!(ttl_secs(*tf), secs, "{}", tf.as_str());
        }
    }
}
