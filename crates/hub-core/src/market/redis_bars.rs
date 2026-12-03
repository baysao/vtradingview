//! The smart tick cache's Redis layer (phase 12): every bar the hub touches lands
//! here keyed `bars:{source}:{tf}:{symbol}`, and reads serve the ring when fresh
//! enough — an upstream rate limit or outage degrades to slightly-old candles,
//! never a 502.
//!
//! Semantics (the v0.1.2 accumulate pattern, generalized):
//! - `record` dedupes by the last stored ts and appends only newer candles, then
//!   LTRIMs to the tf's cap. A DEL would erase history; there is none.
//! - `read` returns Fresh (newest bar inside the tf's freshness window), Stale
//!   (a ring exists but aged out), or Miss (nothing stored).
//! - Freshness thresholds and caps are tunable consts, pinned by this plan and
//!   adjusted against real traffic.
//!
//! `REDIS_URL` absent = the layer does not mount (routes behave as today).

use hub_types::market::{Bar, Tf};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;

/// One stored candle ({ts,o,h,l,c,v} — the same shape sync-fireant writes).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredCandle {
    pub ts: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: f64,
    /// False for a bar still forming (sync-dnse writes it). Missing means closed, so older entries read as before.
    #[serde(default = "complete_default")]
    pub complete: bool,
}

fn complete_default() -> bool {
    true
}

/// Parses stored ring entries into bars, oldest first, skipping any bar still forming (15-04 AC-2:
/// readers never see a forming bar as closed history). Pure.
pub fn closed_from_raw(raw: &[String]) -> Result<Vec<Bar>, String> {
    let mut bars = Vec::with_capacity(raw.len());
    for j in raw {
        let c: StoredCandle = serde_json::from_str(j).map_err(|e| format!("stored bar did not parse: {e}"))?;
        if !c.complete {
            continue;
        }
        bars.push(Bar { time: c.ts, open: c.o, high: c.h, low: c.l, close: c.c, volume: c.v });
    }
    Ok(bars)
}

/// The bars whose end (open + one bar) is at or before `now_s`. Pure. A bar still forming is dropped.
pub fn closed_bars(bars: &[Bar], tf: Tf, now_s: i64) -> Vec<Bar> {
    let dur = tf.secs();
    bars.iter().copied().filter(|b| b.time + dur <= now_s).collect()
}

/// The tf-keyed tuning table (11-03's CONTEXT: caps sized by tf, "smart sizing").
pub fn fresh_ttl(tf: Tf) -> std::time::Duration {
    // Freshness is relative to the tf's own candle length: a stored bar's ts is its
    // OPEN, so a just-closed M1 candle is already ~60s old the moment it lands. The
    // window must span a bar period plus slop, or the ring reads Stale forever and
    // the cache never hits (measured live on deriv M1, 12-02).
    match tf {
        Tf::M1 => std::time::Duration::from_secs(90),
        Tf::M5 => std::time::Duration::from_secs(7 * 60),
        Tf::M15 => std::time::Duration::from_secs(20 * 60),
        Tf::M30 => std::time::Duration::from_secs(40 * 60),
        Tf::H1 => std::time::Duration::from_secs(80 * 60),
        Tf::H4 => std::time::Duration::from_secs(5 * 3600),
        Tf::D1 => std::time::Duration::from_secs(30 * 3600),
    }
}

pub fn cap(tf: Tf) -> i64 {
    match tf {
        Tf::M1 | Tf::M5 => 5_000,
        Tf::M15 | Tf::M30 | Tf::H1 => 2_000,
        Tf::H4 | Tf::D1 => 500,
    }
}

/// The cached-read outcome: Fresh within the window, Stale once it passes, Miss
/// when nothing is stored.
#[derive(Debug, Clone, PartialEq)]
pub enum ReadOutcome {
    Fresh(Vec<Bar>),
    Stale(Vec<Bar>),
    Miss,
}

/// The sorted set the syncs read for demand (15-03 Decision 5). Members are `{tf}:{symbol}`.
pub const DEMAND_KEY: &str = "demand:shared";

/// The sources the four shared-ring syncs serve (binance, bybit, deriv, biquote).
pub const DEMAND_SOURCES: [&str; 5] = ["binance", "bybit", "deriv", "biquote", "dnse"];

/// A DNSE ticker as the sync accepts it: 1 to 12 ASCII letters or digits (the same rule as the
/// catalog's `select`).
pub fn is_dnse_ticker(symbol: &str) -> bool {
    (1..=12).contains(&symbol.len()) && symbol.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The symbol a sync keys its demand on. The hub's bybit ticker may carry the `BYBIT_` prefix,
/// but the bybit sync is configured with bare symbols, so the prefix is dropped here.
pub fn demand_symbol<'a>(source: &str, symbol: &'a str) -> &'a str {
    if source == "bybit" {
        symbol.strip_prefix("BYBIT_").unwrap_or(symbol)
    } else {
        symbol
    }
}

/// The member a view writes and a sync reads: `{tf}:{symbol}`.
pub fn demand_member(tf: Tf, symbol: &str) -> String {
    format!("{}:{symbol}", tf.as_str())
}

/// The Redis-backed bars cache. Cheap to clone (a connection manager reconnects
/// itself).
#[derive(Clone)]
pub struct RedisBars {
    pub conn: ConnectionManager,
    /// Test-only cap override: a unit test cannot push 5,000 candles to prove the
    /// eviction order, so the constructor takes the cap the tests exercise with.
    cap_override: Option<i64>,
}

impl RedisBars {
    /// Connects eagerly; a failure here is a boot failure (same contract as
    /// MxvSource: never half-mount).
    pub async fn connect(url: &str) -> Result<Self, redis::RedisError> {
        let client = redis::Client::open(url)?;
        Ok(Self {
            conn: client.get_connection_manager().await?,
            cap_override: None,
        })
    }

    /// The test constructor: the same layer with a small cap so eviction is
    /// observable without 5,000 records.
    pub fn with_cap(conn: ConnectionManager, cap: i64) -> Self {
        Self {
            conn,
            cap_override: Some(cap),
        }
    }

    fn cap_of(&self, tf: Tf) -> i64 {
        self.cap_override.unwrap_or_else(|| cap(tf))
    }

    pub fn key(source: &str, tf: Tf, symbol: &str) -> String {
        format!("bars:{source}:{}:{symbol}", tf.as_str())
    }

    /// The shared ring (12-03): one ring per instrument per tf, joined across
    /// sources. deriv symbols normalize through the frx/cry strip; bybit and
    /// binance tickers are already canonical. First-writer-wins per ts via the
    /// record dedupe — gaps fill from whichever source answers.
    pub fn shared_key(tf: Tf, instrument: &str) -> String {
        format!("bars:shared:{}:{instrument}", tf.as_str())
    }

    /// Records a view for the demand reconciler (15-05 Decision 5): `ZADD demand:shared "{tf}:{symbol}"
    /// <now>`. Only the four shared-ring sources write demand. Best effort: a failure is logged and
    /// never fails the caller's request.
    pub async fn touch_demand(&self, source: &str, tf: Tf, symbol: &str) {
        if !DEMAND_SOURCES.contains(&source) {
            return;
        }
        let member = demand_member(tf, demand_symbol(source, symbol));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut conn = self.conn.clone();
        let res: Result<i64, redis::RedisError> = conn.zadd(DEMAND_KEY, member.as_str(), now).await;
        if let Err(e) = res {
            tracing::warn!("demand write failed for {source} {symbol} {}: {e}", tf.as_str());
        }
        // Last access time (unix seconds) for the sync catalog's priority order (symbols:access:{source}).
        let access: Result<i64, redis::RedisError> = conn
            .zadd(format!("symbols:access:{source}"), demand_symbol(source, symbol), now)
            .await;
        if let Err(e) = access {
            tracing::warn!("access write failed for {source} {symbol}: {e}");
        }
        // A DNSE ticker the pool does not hold yet joins the pool (symbols:dnse). The catalog ranks
        // by the access stamp just written, so the sync fetches it first. Only the sync's own ticker
        // shape is accepted, so arbitrary text typed into a chart cannot enter the pool.
        if source == "dnse" && is_dnse_ticker(symbol) {
            let added: Result<i64, redis::RedisError> = conn.sadd("symbols:dnse", symbol).await;
            match added {
                Ok(1) => tracing::info!("added new DNSE symbol {symbol} to the symbol pool"),
                Ok(_) => {}
                Err(e) => tracing::warn!("pool add failed for dnse {symbol}: {e}"),
            }
        }
    }

    /// Appends only candles newer than the last stored ts (the accumulate rule),
    /// then trims to the cap. An all-overlap call is a no-op.
    pub async fn record(
        &self,
        source: &str,
        tf: Tf,
        symbol: &str,
        bars: &[Bar],
    ) -> Result<(), redis::RedisError> {
        let key = Self::key(source, tf, symbol);
        self.record_key(&key, tf, bars).await
    }

    /// Records into the shared series (15-18: the sorted set `bar_cache` owns; a bar is replaced
    /// by time, never duplicated).
    pub async fn record_shared(
        &self,
        tf: Tf,
        instrument: &str,
        bars: &[Bar],
    ) -> Result<(), redis::RedisError> {
        let cap = self.cap_override.unwrap_or(crate::market::bar_cache::CAP);
        crate::market::bar_cache::merge(&self.conn, tf, instrument, bars, crate::market::bar_cache::Mode::Stream, cap)
            .await
            .map(|_| ())
    }

    /// Records into the shared ring only the bars whose end has passed: a history reply's
    /// newest bar is often still forming, and the ring must hold closed bars only (15-04 AC-2).
    pub async fn record_shared_closed(
        &self,
        tf: Tf,
        instrument: &str,
        bars: &[Bar],
    ) -> Result<(), redis::RedisError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let closed = closed_bars(bars, tf, now);
        self.record_shared(tf, instrument, &closed).await
    }

    async fn record_key(&self, key: &str, tf: Tf, bars: &[Bar]) -> Result<(), redis::RedisError> {
        if bars.is_empty() {
            return Ok(());
        }
        let key = key.to_string();
        let mut conn = self.conn.clone();
        let last_ts: Option<i64> = redis::cmd("LINDEX")
            .arg(&key)
            .arg(-1)
            .query_async::<Option<String>>(&mut conn)
            .await
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str::<StoredCandle>(&j).ok().map(|c| c.ts));
        let skip = match last_ts {
            Some(ts) => bars.iter().take_while(|b| b.time <= ts).count(),
            None => 0,
        };
        if skip >= bars.len() {
            return Ok(());
        }
        let fresh: Vec<String> = bars[skip..]
            .iter()
            .map(|b| {
                serde_json::to_string(&StoredCandle {
                    ts: b.time,
                    o: b.open,
                    h: b.high,
                    l: b.low,
                    c: b.close,
                    v: b.volume,
                    complete: true,
                })
                .unwrap_or_default()
            })
            .collect();
        let cap = self.cap_of(tf);
        redis::pipe()
            .cmd("RPUSH")
            .arg(&key)
            .arg(&fresh)
            .ignore()
            .cmd("LTRIM")
            .arg(&key)
            .arg(-cap)
            .arg(-1)
            .ignore()
            .query_async::<()>(&mut conn)
            .await
    }

    /// Reads the ring: Fresh within the tf window, Stale once aged, Miss when
    /// nothing is stored. Bars come back oldest-first (the wire shape).
    pub async fn read(&self, source: &str, tf: Tf, symbol: &str) -> Result<ReadOutcome, String> {
        self.read_key(&Self::key(source, tf, symbol), tf).await
    }

    /// Reads the shared series for an instrument: closed bars only (the set also holds the forming
    /// bar a chart load fetched), the newest `cap(tf)` of them, Fresh or Stale by the newest's age.
    pub async fn read_shared(&self, tf: Tf, instrument: &str) -> Result<ReadOutcome, String> {
        let stored = crate::market::bar_cache::tail(&self.conn, tf, instrument, cap(tf) as usize)
            .await
            .map_err(|e| format!("redis bars read failed: {e}"))?;
        Ok(classify(closed_bars(&stored, tf, now_s()), tf))
    }

    async fn read_key(&self, key: &str, tf: Tf) -> Result<ReadOutcome, String> {
        let mut conn = self.conn.clone();
        let raw: Vec<String> = conn
            .lrange(key, 0, -1)
            .await
            .map_err(|e| format!("redis bars read failed: {e}"))?;
        if raw.is_empty() {
            return Ok(ReadOutcome::Miss);
        }
        Ok(classify(closed_from_raw(&raw)?, tf))
    }
}

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Fresh when the newest bar is inside the tf's window, Stale after, Miss when empty.
fn classify(bars: Vec<Bar>, tf: Tf) -> ReadOutcome {
    let Some(newest) = bars.last().map(|b| b.time) else {
        return ReadOutcome::Miss;
    };
    if now_s() - newest <= fresh_ttl(tf).as_secs() as i64 {
        ReadOutcome::Fresh(bars)
    } else {
        ReadOutcome::Stale(bars)
    }
}

#[cfg(test)]
mod closed_filter_tests {
    use super::*;

    fn bar(time: i64) -> Bar {
        Bar { time, open: 1.0, high: 1.0, low: 1.0, close: 1.0, volume: 0.0 }
    }

    #[test]
    fn the_forming_newest_bar_is_dropped() {
        // M1: a bar opening at 100 closes at 160. At now=150 it is still forming.
        let bars = vec![bar(40), bar(100)];
        let kept = closed_bars(&bars, Tf::M1, 150);
        assert_eq!(kept.iter().map(|b| b.time).collect::<Vec<_>>(), vec![40]);
    }

    #[test]
    fn a_bar_closes_exactly_at_its_end() {
        let kept = closed_bars(&[bar(100)], Tf::M1, 160);
        assert_eq!(kept.len(), 1);
    }
}

#[cfg(test)]
mod forming_read_tests {
    use super::*;

    #[test]
    fn a_forming_entry_is_skipped_and_a_plain_entry_reads_closed() {
        let raw = vec![
            r#"{"ts":100,"o":1,"h":1,"l":1,"c":1,"v":0}"#.to_string(),
            r#"{"ts":160,"o":2,"h":2,"l":2,"c":2,"v":0,"complete":false}"#.to_string(),
        ];
        let bars = closed_from_raw(&raw).unwrap();
        assert_eq!(bars.iter().map(|b| b.time).collect::<Vec<_>>(), vec![100]);
    }
}

#[cfg(test)]
mod demand_tests {
    use super::*;

    #[test]
    fn a_view_is_written_as_tf_colon_symbol() {
        assert_eq!(demand_member(Tf::M1, "BTCUSDT"), "M1:BTCUSDT");
        assert_eq!(DEMAND_KEY, "demand:shared");
    }

    #[test]
    fn only_bybit_drops_its_hub_prefix() {
        assert_eq!(demand_symbol("bybit", "BYBIT_BTCUSDT"), "BTCUSDT");
        assert_eq!(demand_symbol("bybit", "BTCUSDT"), "BTCUSDT");
        assert_eq!(demand_symbol("deriv", "frxXAUUSD"), "frxXAUUSD");
    }

    #[test]
    fn the_four_sync_sources_write_demand_and_others_do_not() {
        for s in ["binance", "bybit", "deriv", "biquote"] {
            assert!(DEMAND_SOURCES.contains(&s), "{s}");
        }
        assert!(!DEMAND_SOURCES.contains(&"mxv"));
        assert!(!DEMAND_SOURCES.contains(&"mt5"));
    }
}

#[cfg(test)]
mod dnse_pool_shape_tests {
    use super::is_dnse_ticker;

    #[test]
    fn dnse_ticker_shape_matches_the_sync_catalog_rule() {
        assert!(is_dnse_ticker("PNJ"));
        assert!(is_dnse_ticker("CFPT2631"));
        assert!(!is_dnse_ticker(""));
        assert!(!is_dnse_ticker("ABCDEFGHIJKLM"));
        assert!(!is_dnse_ticker("FPT/USD"));
        assert!(!is_dnse_ticker("FPT USD"));
    }
}
