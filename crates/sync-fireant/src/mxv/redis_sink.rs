//! The Redis sink: writes daily bars to the shared ring and nothing else.
//!
//! - `bars:shared:D1:{base}` — RPUSH list of JSON candles {ts,o,h,l,c,v}, capped at 500.
//!
//! No quote, meta or per-source key is written. The hub reads the same shared key through
//! `RedisBars::read_shared`. Writes never delete: on any error the caller leaves prior data alone.

use redis::aio::ConnectionManager;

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
