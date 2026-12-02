//! The biquote feed (phase 13): REST OHLC from https://biquote.io — 2,093
//! symbols (gold, forex, crypto, commodities, indices, stocks), no API key,
//! no websocket, no quote endpoint (bars only; DISCOVERY.md has the measured
//! limits and retention).
//!
//! - `BiquoteClient::ohlc` fetches and normalizes one page: bars come back
//!   newest-first upstream and are reversed to the hub's oldest-first wire
//!   shape; `complete = isOpen != true`; volume carries `tickVolume` (the
//!   upstream's `volume` field is always 0).
//! - The catalog ships pinned (`biquote_catalog.json`, captured 2026-12-01);
//!   symbol entries feed /api/symbols the way the mt5 merge does.
//! - The poller (Task 2) drives `ohlc` per active subscription and writes the
//!   phase-12 RedisBars layer; this file holds only the fetch half.

use crate::market::FeedError;
use hub_types::market::{Bar, Tf};
use hub_types::ws::ServerMsg;
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::broadcast;

/// The upstream base (the ref impl's endpoint, symbol substituted).
pub const BIQUOTE_URL: &str = "https://biquote.io/api";

/// The wire value a subscribe carries (`"source":"biquote"`). Like mxv's
/// `MXV_WIRE`, detection happens in ws.rs's `parse_subscribe` before the
/// from_wire fallback (D-009's unknown-means-Binance parity untouched).
pub const BIQUOTE_WIRE: &str = "biquote";

/// The pinned poll cadence (DISCOVERY.md: sustained floor ~1.1 req/s per
/// caller, latency ~0.8 s; one open chart is ~0.2 req/s at 5 s).
pub const POLL_EVERY: Duration = Duration::from_secs(5);
/// The upstream serves at most ~500-1000 bars per call (measured: 1d caps at
/// 500); the client asks for 1000 and takes what comes.
pub const MAX_BARS: usize = 1000;
/// The pinned catalog snapshot (captured 2026-12-01): one row per symbol,
/// [name, description, exchange, type, digits, currency].
const CATALOG_JSON: &str = include_str!("biquote_catalog.json");

/// `Tf` → the upstream's `interval` spelling (the ref impl's map; every hub
/// tf has an exact upstream interval).
pub fn interval(tf: Tf) -> &'static str {
    match tf {
        Tf::M1 => "1m",
        Tf::M5 => "5m",
        Tf::M15 => "15m",
        Tf::M30 => "30m",
        Tf::H1 => "1h",
        Tf::H4 => "4h",
        Tf::D1 => "1d",
    }
}

/// One upstream bar row (private DTO; the field names are the upstream's).
#[derive(Debug, serde::Deserialize)]
struct RawBar {
    #[serde(rename = "openTime")]
    open_time: String,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    #[serde(default)]
    volume: f64,
    /// The upstream's key is camelCase (`tickVolume`); volume is always 0.
    #[serde(rename = "tickVolume", default)]
    tick_volume: f64,
    /// Read at normalization time: the caller derives `complete = !is_open`.
    #[serde(rename = "isOpen", default)]
    is_open: bool,
}

#[derive(Debug, serde::Deserialize)]
struct RawOhlc {
    #[allow(dead_code)]
    symbol: String,
    #[allow(dead_code)]
    interval: String,
    bars: Vec<RawBar>,
}

/// `2026-11-30T19:15:00Z` (or with millis) → epoch SECONDS — the hub wire's
/// bar-open unit (`Bar.time`, hub-types market.rs: epoch seconds; every other
/// feed divides its ms by 1000 before storing).
fn parse_time(rfc3339: &str) -> Result<i64, FeedError> {
    // The upstream sends a fixed `YYYY-MM-DDTHH:MM:SSZ`; parse it directly to
    // avoid a chrono dependency here. `parse_from_rfc3339` (the ref impl's
    // route) equals this for Z-suffixed stamps.
    let bytes = rfc3339.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| -> Option<i64> { rfc3339.get(r.clone())?.parse::<i64>().ok() };
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' {
        return Err(FeedError::new(format!("bad openTime {rfc3339:?}")));
    }
    let year = digits(0..4).ok_or_else(|| FeedError::new("bad openTime year"))?;
    let month = digits(5..7).ok_or_else(|| FeedError::new("bad openTime month"))?;
    let day = digits(8..10).ok_or_else(|| FeedError::new("bad openTime day"))?;
    let hour = digits(11..13).ok_or_else(|| FeedError::new("bad openTime hour"))?;
    let min = digits(14..16).ok_or_else(|| FeedError::new("bad openTime minute"))?;
    let sec = digits(17..19).ok_or_else(|| FeedError::new("bad openTime second"))?;
    // days_from_civil (Howard Hinnant) — the same shape logbus uses.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Ok(days * 86_400 + hour * 3600 + min * 60 + sec)
}

/// The REST client (fetch half only; the poller and wiring live with their
/// tasks). Cheap to clone.
#[derive(Clone)]
pub struct BiquoteClient {
    http: reqwest::Client,
    endpoint: String,
}

impl Default for BiquoteClient {
    fn default() -> Self {
        Self::new(BIQUOTE_URL)
    }
}

impl BiquoteClient {
    pub fn new(endpoint: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent("vtradingview-hub")
            .build()
            .expect("reqwest client builds with static settings");
        Self {
            http,
            endpoint: endpoint.trim_end_matches('/').to_string(),
        }
    }

    /// One OHLC page, oldest-first (the hub's wire shape). `complete` is
    /// `isOpen != true`; volume carries `tickVolume` (upstream `volume` is
    /// always 0 — ticks are the only flow biquote publishes).
    pub async fn ohlc(&self, symbol: &str, tf: Tf, limit: usize) -> Result<Vec<Bar>, FeedError> {
        let limit = limit.min(MAX_BARS);
        let url = format!(
            "{}/{}/ohlc?interval={}&limit={limit}",
            self.endpoint,
            symbol,
            interval(tf),
        );
        let resp = self.http.get(&url).send().await.map_err(|e| {
            if e.is_timeout() {
                FeedError::new("biquote: request timed out".to_string())
            } else {
                FeedError::new(format!("biquote: {e}"))
            }
        })?;
        let status = resp.status();
        if !status.is_success() {
            // The verbatim status (D-032's error rule for genuine misses).
            return Err(FeedError::new(format!(
                "Biquote candle HTTP {}",
                status.as_u16()
            )));
        }
        let raw: RawOhlc = resp
            .json()
            .await
            .map_err(|e| FeedError::new(format!("biquote: bad response: {e}")))?;
        let mut bars = Vec::with_capacity(raw.bars.len());
        for b in raw.bars {
            let time = parse_time(&b.open_time)?;
            let _ = b.is_open; // `complete` is derived by the poller from the live edge.
            bars.push(Bar {
                time,
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                volume: if b.tick_volume != 0.0 {
                    b.tick_volume
                } else {
                    b.volume
                },
            });
        }
        // Upstream sends newest-first; the hub's wire (and RedisBars.record)
        // is oldest-first.
        bars.reverse();
        Ok(bars)
    }

    /// Whether the hub's symbol set carries this ticker.
    pub fn has(symbol: &str) -> bool {
        catalog().iter().any(|row| row[0] == symbol)
    }

    /// The catalog as instrument-join rows: {code, name, group} — the picker
    /// leg's input (13-01). The group is the catalog's `type` lowercased
    /// (stock, forex, crypto, commodity, index, future).
    pub fn instrument_rows() -> Vec<crate::market::instruments::BiquoteInstrument> {
        catalog()
            .iter()
            .map(|row| {
                let group = row[3].as_str().unwrap_or("stock").to_ascii_lowercase();
                crate::market::instruments::BiquoteInstrument {
                    code: row[0].as_str().unwrap_or_default().to_string(),
                    name: row[1].as_str().unwrap_or_default().to_string(),
                    group,
                }
            })
            .collect()
    }

    /// The full pinned catalog as /api/symbols entries (raw JSON like the
    /// mt5/mxv merges): one row per symbol with source "biquote".
    pub fn symbol_entries() -> Vec<serde_json::Value> {
        catalog()
            .iter()
            .map(|row| {
                serde_json::json!({
                    "name": row[0],
                    "desc": row[1],
                    "exchange": row[2],
                    "type": row[3],
                    "digits": row[4],
                    "currency": row[5],
                    "source": "biquote",
                })
            })
            .collect()
    }
}

/// The poller map: one entry per `(symbol, tf)` want, shared through the Arc.
type PollerMap =
    std::sync::Arc<std::sync::Mutex<HashMap<(String, Tf), std::sync::Arc<PollerEntry>>>>;

/// The poller registry (13-01, the BridgePollers shape): one 5 s task per
/// `(symbol, tf)` want, shared by every chart subscribing to it, stopped by
/// the last unsubscribe. The frames are the same `ServerMsg::Bar` text the
/// other feeds send; the task also records each fetch into the phase-12
/// RedisBars rings (per-source + shared), so /api/bars and ws history read
/// the same accumulation.
#[derive(Clone, Default)]
pub struct BiquotePollers {
    map: PollerMap,
}

struct PollerEntry {
    tx: broadcast::Sender<super::state::Frame>,
    task: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    subs: std::sync::atomic::AtomicUsize,
}

/// One viewer's biquote stream. Dropping it decrements the want's refcount;
/// the last drop stops the poller.
pub struct BiquoteSub {
    key: (String, Tf),
    pollers: BiquotePollers,
    rx: broadcast::Receiver<super::state::Frame>,
}

impl BiquoteSub {
    /// The next frame, or `None` when the poller stopped. A slow viewer skips.
    pub async fn next(&mut self) -> Option<super::state::Frame> {
        loop {
            match self.rx.recv().await {
                Ok(f) => return Some(f),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

impl Drop for BiquoteSub {
    fn drop(&mut self) {
        self.pollers.unsubscribe(&self.key);
    }
}

/// True when sync-biquote owns the fetch (15-05, BIQUOTE_SYNC=1): the hub starts no poll loop
/// and charts read the shared ring. Off by default, so the hub is unchanged until the owner turns it on.
pub fn sync_owned_from(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("1") | Some("true"))
}

pub fn sync_owned() -> bool {
    sync_owned_from(std::env::var("BIQUOTE_SYNC").ok().as_deref())
}

impl BiquotePollers {
    /// Join the want's poller, starting it when this is the first viewer.
    /// `cache` (the phase-12 layer + the symbol-map resolution) records every
    /// fetch; `None` (no Redis) still polls, it only skips the recording.
    pub fn subscribe(
        &self,
        symbol: &str,
        tf: Tf,
        cache: Option<(crate::market::redis_bars::RedisBars, String)>,
    ) -> BiquoteSub {
        let key = (symbol.to_string(), tf);
        let mut map = self.map.lock().unwrap_or_else(|p| p.into_inner());
        let entry = map
            .entry(key.clone())
            .or_insert_with(|| {
                std::sync::Arc::new(PollerEntry {
                    tx: broadcast::channel(64).0,
                    task: std::sync::Mutex::new(None),
                    subs: std::sync::atomic::AtomicUsize::new(0),
                })
            })
            .clone();
        entry.subs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut task = entry.task.lock().unwrap_or_else(|p| p.into_inner());
        if task.is_none() && !sync_owned() {
            *task = Some(poll_loop(
                symbol.to_string(),
                tf,
                entry.tx.clone(),
                cache.clone(),
            ));
        }
        BiquoteSub {
            key,
            pollers: self.clone(),
            rx: entry.tx.subscribe(),
        }
    }

    /// One viewer fewer; the last one stops the task and drops the entry.
    fn unsubscribe(&self, key: &(String, Tf)) {
        let mut map = self.map.lock().unwrap_or_else(|p| p.into_inner());
        let Some(entry) = map.get(key) else {
            return;
        };
        if entry.subs.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            if let Some(task) = entry.task.lock().unwrap_or_else(|p| p.into_inner()).take() {
                task.abort();
            }
            map.remove(key);
        }
    }
}

/// The poller loop: fetch, record into the rings, broadcast the newest bar
/// when it changed, and keep going through errors (stale-on-error is the
/// reader's job; a failed tick never kills the stream).
fn poll_loop(
    symbol: String,
    tf: Tf,
    tx: broadcast::Sender<super::state::Frame>,
    cache: Option<(crate::market::redis_bars::RedisBars, String)>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let client = BiquoteClient::default();
        let mut last_broadcast = 0i64;
        let mut tick = tokio::time::interval(POLL_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            match client.ohlc(&symbol, tf, 2).await {
                Ok(bars) => {
                    if let Some((layer, instrument)) = &cache {
                        layer.record_shared_closed(tf, instrument, &bars).await.ok();
                    }
                    // The newest bar (the poller fetches 2 so a just-closed bar
                    // and the forming one both arrive) is what charts redraw.
                    if let Some(bar) = bars.last().filter(|b| b.time != last_broadcast) {
                        last_broadcast = bar.time;
                        let sent = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as i64)
                            .unwrap_or(0);
                        let _ = tx.send(super::hub::frame(&ServerMsg::Bar {
                            bar: *bar,
                            sent,
                            trade_ms: None,
                            lag_ms: None,
                        }));
                    }
                }
                Err(e) => {
                    tracing::warn!(target: "feed", every = 30, "biquote poll {symbol} {} failed: {e}", tf.as_str());
                }
            }
        }
    })
}

/// The parsed catalog, computed once. Rows: [name, desc, exchange, type,
/// digits, currency].
fn catalog() -> &'static Vec<[serde_json::Value; 6]> {
    use std::sync::OnceLock;
    static CATALOG: OnceLock<Vec<[serde_json::Value; 6]>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str::<Vec<Vec<serde_json::Value>>>(CATALOG_JSON)
            .expect("the pinned catalog parses")
            .into_iter()
            .map(|row| {
                let mut cells: [serde_json::Value; 6] = Default::default();
                for (i, cell) in row.into_iter().take(6).enumerate() {
                    cells[i] = cell;
                }
                cells
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_maps_every_tf() {
        assert_eq!(interval(Tf::M1), "1m");
        assert_eq!(interval(Tf::D1), "1d");
        for tf in Tf::ALL {
            assert!(!interval(tf).is_empty());
        }
    }

    #[test]
    fn sync_flag_is_off_unless_set_to_one() {
        assert!(!sync_owned_from(None));
        assert!(!sync_owned_from(Some("0")));
        assert!(sync_owned_from(Some("1")));
        assert!(sync_owned_from(Some(" true ")));
    }

    #[test]
    fn time_parses_the_upstream_stamp() {
        // 2026-11-30T19:15:00Z = 1_796_066_100 epoch SECONDS (the hub wire's
        // bar-open unit; every other feed stores seconds too).
        assert_eq!(parse_time("2026-11-30T19:15:00Z").unwrap(), 1_796_066_100);
        assert!(parse_time("nonsense").is_err());
    }

    #[test]
    fn catalog_carries_the_pinned_rows() {
        let entries = BiquoteClient::symbol_entries();
        assert!(entries.len() >= 2000, "pinned catalog: {}", entries.len());
        assert!(BiquoteClient::has("XAUUSD"));
        assert!(BiquoteClient::has("EURUSD"));
        assert!(!BiquoteClient::has("NOT_A_SYMBOL_ZZ"));
        let xau = entries
            .iter()
            .find(|e| e["name"] == "XAUUSD")
            .expect("XAUUSD in the catalog");
        assert_eq!(xau["source"], "biquote");
    }
}

#[cfg(test)]
mod raw_bar_tests {
    /// The upstream's bar JSON uses camelCase keys; `tickVolume` must parse
    /// (the live deploy's volume=0.0 regression, caught 2026-12-01).
    #[test]
    fn tick_volume_parses_from_the_camel_case_key() {
        let raw: super::RawBar = serde_json::from_str(
            r#"{"openTime":"2026-11-30T21:34:00Z","open":1.0,"high":2.0,"low":0.5,
                "close":1.5,"volume":0,"tickVolume":36,"isOpen":false}"#,
        )
        .expect("the upstream shape parses");
        assert_eq!(raw.tick_volume, 36.0);
        assert_eq!(raw.volume, 0.0);
        assert!(!raw.is_open);
    }
}
