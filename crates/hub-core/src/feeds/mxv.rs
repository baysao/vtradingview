//! The MXV commodity source (11-02): reads what sync-fireant writes into Redis
//! (docs/commodity-sync.md is the key contract).
//!
//! - `bars:shared:D1:{base}` — LIST of JSON candles {ts,o,h,l,c,v}, oldest to newest, capped 500.
//!   The only key MXV uses. The sync writes it; the hub reads it through `RedisBars::read_shared`.
//!
//! The 57 tradable codes come from sync-fireant's pinned mapping (one table for both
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
        sync_fireant::mxv::mapping::resolve(code)
            .map(|c| c.code)
            .unwrap_or(code)
    }

    /// Whether the hub's symbol set carries this code.
    pub fn has(code: &str) -> bool {
        sync_fireant::mxv::mapping::resolve(code).is_some()
    }

    /// The full 57-code catalog as /api/symbols entries (raw JSON like the mt5 merge):
    /// base rows name the chain, alias rows name their base.
    pub fn symbol_entries() -> Vec<serde_json::Value> {
        sync_fireant::mxv::mapping::CHAIN_TABLE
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
        let key = format!("bars:shared:D1:{}", Self::base_code(code));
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

    /// The newest stored bar for a code (through its base chain): the /wait long-poll's trigger.
    pub async fn latest(&self, code: &str) -> Result<Option<MxvBar>, String> {
        Ok(self.bars(code, 1).await?.pop())
    }
}

/// The stored candle shape sync-fireant writes ({ts,o,h,l,c,v}).
#[derive(serde::Deserialize)]
struct StoredCandle {
    ts: i64,
    o: f64,
    h: f64,
    l: f64,
    c: f64,
    v: i64,
}

/// MXV serves daily bars only (15-01). Any other timeframe is refused with the cause, never
/// relabelled. `None` = the request may be served.
pub fn tf_refusal(tf: hub_types::market::Tf) -> Option<String> {
    use hub_types::market::Tf;
    if tf == Tf::D1 {
        None
    } else {
        Some(format!(
            "MXV has daily bars only; tf {} is not available",
            tf.as_str()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_d1_passes_the_tf_rule() {
        use hub_types::market::Tf;
        for tf in [Tf::M1, Tf::M5, Tf::M15, Tf::M30, Tf::H1, Tf::H4] {
            assert_eq!(
                tf_refusal(tf).as_deref(),
                Some(
                    format!(
                        "MXV has daily bars only; tf {} is not available",
                        tf.as_str()
                    )
                    .as_str()
                ),
                "{tf:?} must be refused with the cause"
            );
        }
        assert!(tf_refusal(Tf::D1).is_none(), "D1 is served");
    }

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
