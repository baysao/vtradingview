//! The broker-to-symbol relation the search bar reads (15-17, D-051c). The hub builds the
//! `/api/instruments` body from the `symbols:*` sets once at boot and then on a timer
//! (`SYMBOLS_INTERVAL`, default 3600 s), and stores it in one key, `symbols:relation`. A request
//! reads that key with one GET. A build that finds no synced symbols never overwrites the key.

use crate::catalog::Catalog;
use crate::market::redis_bars::RedisBars;
use hub_types::market::InstrumentsResponse;

pub const KEY: &str = "symbols:relation";

/// The rebuild interval in seconds: `SYMBOLS_INTERVAL`, else 3600 (the symbols-loop default).
pub fn interval_secs() -> u64 {
    std::env::var("SYMBOLS_INTERVAL")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(3600)
}

/// The stored body, or `None` when the key is absent or unreadable.
pub async fn load(layer: &RedisBars) -> Option<String> {
    let mut conn = layer.conn.clone();
    match redis::cmd("GET").arg(KEY).query_async::<Option<String>>(&mut conn).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(target: "server", every = 30, "symbol relation unreadable: {e}");
            None
        }
    }
}

/// Writes the body with no expiry: the timer owns the key.
pub async fn store(layer: &RedisBars, resp: &InstrumentsResponse) -> Option<String> {
    let body = serde_json::to_string(resp).ok()?;
    let mut conn = layer.conn.clone();
    let res: Result<(), redis::RedisError> = redis::cmd("SET")
        .arg(KEY)
        .arg(&body)
        .query_async(&mut conn)
        .await;
    if let Err(e) = res {
        tracing::warn!(target: "server", every = 30, "symbol relation write failed: {e}");
    }
    Some(body)
}

/// Builds and stores the relation. Returns false (and keeps the previous key) when the build
/// found no synced symbols.
pub async fn rebuild(layer: &RedisBars, catalog: &Catalog) -> bool {
    match crate::routes::market::build_relation(layer, catalog).await {
        Some(resp) => store(layer, &resp).await.is_some(),
        None => false,
    }
}
