//! The MXV commodity source (11-02): reads what sync-commodity writes into Redis
//! (docs/commodity-sync.md is the key contract).
//!
//! - `mxv:bars:{code}`  — LIST of JSON candles {ts,o,h,l,c,v}, oldest→newest, capped 500
//! - `mxv:quote:{code}` — JSON {last, ts}
//! - `mxv:meta:{code}`  — JSON {base_chain, contract_code, exchange, synced_at}
//!
//! The 57 tradable codes come from sync-commodity's pinned mapping (one table for both
//! crates); the 28 aliases resolve to their base chain before any read. The hub never
//! calls FireAnt. `REDIS_URL` absent = the source does not mount at all.

use redis::aio::ConnectionManager;
use redis::AsyncCommands;

/// The wire value a subscribe carries (`"source":"mxv"`). `Source` keeps its three free
/// feeds (D-009's unknown-means-Binance parity untouched); mxv detection lives in
/// ws.rs's `parse_subscribe`, which marks the want before the from_wire fallback.
pub const MXV_WIRE: &str = "mxv";

/// One mxv bar as the wire sends it: the same field set the other feeds' frames carry.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MxvBar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

/// A quote snapshot as stored by sync-commodity.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct MxvQuote {
    pub last: f64,
    pub ts: i64,
}

/// The Redis-backed source. Cheap to clone (a connection manager reconnects itself).
#[derive(Clone)]
pub struct MxvSource {
    conn: ConnectionManager,
}

impl MxvSource {
    /// Connects eagerly; a failure here is a boot failure (the operator set REDIS_URL to
    /// something unreachable — surface it, never half-mount).
    pub async fn connect(url: &str) -> Result<Self, redis::RedisError> {
        let client = redis::Client::open(url)?;
        Ok(Self {
            conn: client.get_connection_manager().await?,
        })
    }

    /// Resolves an alias to its base chain's code (a base code maps to itself).
    pub fn base_code(code: &str) -> &str {
        sync_commodity::mapping::resolve(code)
            .map(|c| c.code)
            .unwrap_or(code)
    }

    /// Whether the hub's symbol set carries this code.
    pub fn has(code: &str) -> bool {
        sync_commodity::mapping::resolve(code).is_some()
    }

    /// The full 57-code catalog as /api/symbols entries (raw JSON like the mt5 merge):
    /// base rows name the chain, alias rows name their base.
    pub fn symbol_entries() -> Vec<serde_json::Value> {
        sync_commodity::mapping::CHAIN_TABLE
            .iter()
            .flat_map(|c| {
                let base = serde_json::json!({
                    "ticker": c.code,
                    "name": c.name,
                    "source": "mxv",
                    "digits": 2,
                });
                let aliases = c.aliases.iter().map(|a| {
                    serde_json::json!({
                        "ticker": a,
                        "name": format!("{} ({})", c.name, c.code),
                        "source": "mxv",
                        "digits": 2,
                    })
                });
                std::iter::once(base).chain(aliases)
            })
            .collect()
    }

    /// The stored bars for a code (through its base chain), oldest first.
    pub async fn bars(&self, code: &str, limit: usize) -> Result<Vec<MxvBar>, String> {
        let key = format!("mxv:bars:{}", Self::base_code(code));
        let mut conn = self.conn.clone();
        let n: isize = conn.llen(&key).await.map_err(|e| e.to_string())?;
        let start = (n.saturating_sub(limit as isize)).max(0);
        let raw: Vec<String> = conn
            .lrange(&key, start, -1)
            .await
            .map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(raw.len());
        for line in raw {
            match serde_json::from_str::<StoredCandle>(&line) {
                Ok(c) => out.push(MxvBar {
                    time: c.ts,
                    open: c.o,
                    high: c.h,
                    low: c.l,
                    close: c.c,
                    volume: c.v as f64,
                }),
                Err(e) => return Err(format!("stored candle did not parse: {e}")),
            }
        }
        Ok(out)
    }

    /// The quote for a code (through its base chain); the /wait long-poll's trigger value.
    pub async fn quote(&self, code: &str) -> Result<MxvQuote, String> {
        let key = format!("mxv:quote:{}", Self::base_code(code));
        let mut conn = self.conn.clone();
        let raw: Option<String> = conn.get(&key).await.map_err(|e| e.to_string())?;
        raw.as_deref()
            .map(serde_json::from_str::<MxvQuote>)
            .transpose()
            .map_err(|e| format!("stored quote did not parse: {e}"))?
            .ok_or_else(|| "no quote stored yet".to_string())
    }
}

/// The stored candle shape sync-commodity writes ({ts,o,h,l,c,v}).
#[derive(serde::Deserialize)]
struct StoredCandle {
    ts: i64,
    o: f64,
    h: f64,
    l: f64,
    c: f64,
    v: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_resolve_through_the_mapping() {
        assert_eq!(MxvSource::base_code("MQI"), "SI");
        assert_eq!(MxvSource::base_code("SI"), "SI");
        assert_eq!(MxvSource::base_code("ZL"), "ZL");
    }

    #[test]
    fn has_covers_the_tradable_set() {
        assert!(MxvSource::has("ZL"));
        assert!(MxvSource::has("MQI"));
        assert!(!MxvSource::has("BTCUSD"));
        assert!(!MxvSource::has(""));
    }

    #[test]
    fn symbol_entries_carry_all_57_codes() {
        let entries = MxvSource::symbol_entries();
        assert_eq!(entries.len(), 57);
        for e in &entries {
            assert_eq!(e.get("source").and_then(|s| s.as_str()), Some("mxv"));
            assert!(e.get("ticker").and_then(|t| t.as_str()).is_some());
        }
        // No ticker collides with the free feeds' common symbols (a spot-check set).
        let tickers: Vec<String> = entries
            .iter()
            .filter_map(|e| e.get("ticker").and_then(|t| t.as_str()).map(String::from))
            .collect();
        for taken in ["BTCUSDT", "BTCUSD", "ETHUSDT", "frxXAUUSD", "XAUUSD"] {
            assert!(!tickers.contains(&taken.to_string()), "{taken} collides");
        }
    }
}
