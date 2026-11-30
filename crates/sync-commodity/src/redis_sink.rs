//! The Redis sink: the three key shapes 11-02's hub reads (docs/commodity-sync.md).
//!
//! - `mxv:bars:{code}`  — RPUSH list of JSON candles {ts,o,h,l,c,v}, capped at 500
//! - `mxv:quote:{code}` — JSON snapshot {last, ts}
//! - `mxv:meta:{code}`  — JSON {base_chain, contract_code, exchange, synced_at}

use redis::aio::ConnectionManager;
use redis::AsyncCommands;

const BARS_CAP: usize = 500;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Candle {
    pub ts: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: i64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Meta {
    pub base_chain: &'static str,
    pub contract_code: &'static str,
    pub exchange: &'static str,
    pub synced_at: i64,
}

/// The seam tests inject fakes into. Writes never delete: on any error the caller
/// leaves previous data untouched. Returns are boxed so the trait is dyn-compatible.
pub trait Sink: Send + Sync {
    fn write_bars(
        &self,
        code: &str,
        candles: &[Candle],
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), redis::RedisError>> + Send + '_>,
    >;
    fn write_quote(
        &self,
        code: &str,
        last: f64,
        ts: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), redis::RedisError>> + Send + '_>,
    >;
    fn write_meta(
        &self,
        code: &str,
        meta: &Meta,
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
            // Accumulate, never replace (11-03 owner decision): FireAnt serves only
            // ~20 trading days per contract, so the ring's value is what it keeps.
            // The poll re-sends the trailing 7 days every cycle; dedupe by the last
            // stored ts, then trim to the cap. A DEL here would erase history.
            let key = format!("mxv:bars:{code}");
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

    fn write_quote(
        &self,
        code: &str,
        last: f64,
        ts: i64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), redis::RedisError>> + Send + '_>,
    > {
        let code = code.to_string();
        Box::pin(async move {
            let key = format!("mxv:quote:{code}");
            let value = serde_json::json!({ "last": last, "ts": ts }).to_string();
            let mut conn = self.conn.clone();
            conn.set::<_, _, ()>(key, value).await
        })
    }

    fn write_meta(
        &self,
        code: &str,
        meta: &Meta,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), redis::RedisError>> + Send + '_>,
    > {
        let code = code.to_string();
        let meta = meta.clone();
        Box::pin(async move {
            let key = format!("mxv:meta:{code}");
            let value = serde_json::to_string(&meta).unwrap_or_default();
            let mut conn = self.conn.clone();
            conn.set::<_, _, ()>(key, value).await
        })
    }
}
