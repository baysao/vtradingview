//! `/api/status`, `/api/symbols`, `/api/instruments`, `/api/bars`.

use super::auth::auth_error;
use super::mt5::bridge_key;
use super::{api_error, json_ok};
use crate::auth::{AuthError, Viewer};
use crate::bars_cache::Freshness;
use crate::bridges::client::BarsQuery as BridgeBarsQuery;
use crate::bridges::crypto;
use crate::bridges::guard::vet_url;
use crate::bridges::store;
use crate::market::BarsQuery;
use crate::AppState;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use hub_types::market::{Bar, Broker, Instrument, Variant};
use serde_json::json;
use indexmap::IndexMap;
use std::collections::HashMap;
use uuid::Uuid;

pub async fn status(State(st): State<AppState>) -> Response {
    // The cache counters (12-02) ride the status body when the layer is mounted.
    let mut body = serde_json::to_value(st.catalog.status()).unwrap_or_default();
    if let Some(obj) = body.as_object_mut() {
        let cm = &st.cache_metrics;
        obj.insert(
            "redis_bars".to_string(),
            serde_json::json!({
                "hits": cm.hits.load(std::sync::atomic::Ordering::Relaxed),
                "misses": cm.misses.load(std::sync::atomic::Ordering::Relaxed),
                "stale_served": cm.stale_served.load(std::sync::atomic::Ordering::Relaxed),
            }),
        );
        // The Redis-backed sources' lights (13-01): the picker's footer dot
        // reads status[b.id]; without a block the chip always paints "bad".
        // mxv rode the same gap since 11-03 (its dot never lit).
        let mxv_ok = st.mxv.is_some();
        obj.insert(
            "mxv".to_string(),
            serde_json::json!({
                "ok": mxv_ok,
                "msg": if mxv_ok { "redis feed".to_string() } else { "not mounted (no REDIS_URL)".to_string() },
                "cache": {
                    "hits": cm.mxv_hits.load(std::sync::atomic::Ordering::Relaxed),
                    "misses": cm.mxv_misses.load(std::sync::atomic::Ordering::Relaxed),
                    "stale_served": cm.mxv_stale_served.load(std::sync::atomic::Ordering::Relaxed),
                },
            }),
        );
        let bq_ok = st.biquote.is_some();
        obj.insert(
            "biquote".to_string(),
            serde_json::json!({
                "ok": bq_ok,
                "msg": if bq_ok { format!("{} symbols", crate::feeds::biquote::BiquoteClient::symbol_entries().len()) } else { "not mounted (no REDIS_URL, or BIQUOTE_ENABLED=0)".to_string() },
            }),
        );
    }
    json_ok(&body)
}

/// `GET /api/symbols`: today's anonymous body when there is nothing to merge (G1, byte for
/// byte), and for a signed-in owner each tested bridge's cached symbols appended as D-032a's
/// entries (`source: "mt5"`, the bridge id per entry, D-032b: the cache, never a live call).
pub async fn symbols(
    State(st): State<AppState>,
    viewer: Option<axum::Extension<Viewer>>,
) -> Response {
    let owner = viewer.as_ref().and_then(|e| match &e.0 {
        Viewer::Member(m) => Some(m.user.id),
        Viewer::Anonymous => None,
    });
    // The mxv catalog (11-02): public market data, every mode, mounted only when REDIS_URL
    // is set. Present even signed-out — a chart of ZL works anonymously like Binance's.
    let mut extra = match &st.mxv {
        Some(_) => crate::feeds::mxv::MxvSource::symbol_entries(),
        None => Vec::new(),
    };
    // The biquote catalog (13-01): the same public-data rule (2,093 pinned rows).
    if st.biquote.is_some() {
        extra.extend(crate::feeds::biquote::BiquoteClient::symbol_entries());
    }
    // The DNSE catalog: the synced set `symbols:dnse` (empty or unreadable adds nothing).
    if let Some(layer) = &st.redis_bars {
        extra.extend(dnse_symbol_entries(layer).await);
    }
    if let Some(user) = owner {
        if !st.cfg.auth.is_local() {
            extra.extend(bridge_symbol_entries(&st, user).await);
        }
    }
    if extra.is_empty() {
        // The anonymous path is today's code path, untouched (AC-4's anonymous half).
        return json_ok(&st.catalog.symbols());
    }
    json_ok(&st.catalog.symbols_with(extra))
}

/// The synced DNSE symbol names (`symbols:dnse`), sorted. Empty when the set is empty or unreadable.
async fn dnse_names(layer: &crate::market::redis_bars::RedisBars) -> Vec<String> {
    let mut conn = layer.conn.clone();
    let members: Result<Vec<String>, redis::RedisError> = redis::cmd("SMEMBERS")
        .arg("symbols:dnse")
        .query_async(&mut conn)
        .await;
    match members {
        Ok(mut names) => {
            names.sort();
            names
        }
        Err(e) => {
            tracing::warn!(target: "server", "dnse catalog unreadable: {e}");
            Vec::new()
        }
    }
}

/// The DNSE symbol entries for `/api/symbols` (the picker's catalog).
async fn dnse_symbol_entries(layer: &crate::market::redis_bars::RedisBars) -> Vec<serde_json::Value> {
    dnse_names(layer)
        .await
        .into_iter()
        .map(|s| {
            serde_json::json!({
                "name": s,
                "desc": s,
                "exchange": "DNSE",
                "type": "stock",
                "source": DNSE_WIRE,
            })
        })
        .collect()
}

/// The session owner's cached bridge symbols, as D-032a's entries: the bridge's `/symbols`
/// row verbatim plus `source: "mt5"` and the bridge id. A bridge with no cached answer
/// (never successfully tested) contributes nothing; a storage error degrades to the
/// anonymous shape with a warning rather than breaking the picker.
async fn bridge_symbol_entries(st: &AppState, user: Uuid) -> Vec<serde_json::Value> {
    let auth = match st.auth.as_ref() {
        Some(a) => a,
        None => return Vec::new(),
    };
    let rows = match store::list_for(auth.bridge_pool(), user).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(target: "server", "symbols merge: {e}");
            return Vec::new();
        }
    };
    rows.iter()
        .flat_map(|b| {
            b.symbols_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                .and_then(|v| v.as_array().cloned())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|row| {
                            Some(json!({
                                "name": row.get("name")?,
                                "desc": row.get("desc")?,
                                "path": row.get("path")?,
                                "digits": row.get("digits")?,
                                "source": "mt5",
                                "bridge": b.id.to_string(),
                            }))
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
        .collect()
}

/// A Redis-synced source that joins the search bar. `groups` maps a Redis group set to the
/// instrument group it shows under; a symbol in no group gets `default_group`.
struct SyncedFeed {
    wire: &'static str,
    name: &'static str,
    set: &'static str,
    groups: &'static [(&'static str, &'static str)],
    default_group: &'static str,
}

const SYNCED_FEEDS: [SyncedFeed; 3] = [
    SyncedFeed {
        wire: DNSE_WIRE,
        name: "DNSE",
        set: "symbols:dnse",
        groups: &[],
        default_group: "stock",
    },
    SyncedFeed {
        wire: "fireant",
        name: "FireAnt",
        set: "symbols:fireant",
        groups: &[],
        default_group: "stock",
    },
    SyncedFeed {
        wire: "bybit",
        name: "Bybit",
        set: "symbols:bybit",
        groups: &[
            ("symbols:group:bybit:BYBIT:linear", "bybit-perp"),
            ("symbols:group:bybit:BYBIT:inverse", "bybit-perp"),
            ("symbols:group:bybit:BYBIT:spot", "bybit-spot"),
        ],
        default_group: "bybit-perp",
    },
];

/// One synced symbol on the search bar: its group, and the exchange and kind from its Redis meta
/// hash (`symbols:meta:{src}:{SYM}`). A symbol with no meta hash gets empty exchange and kind.
struct SyncedItem {
    name: String,
    group: String,
    exchange: String,
    kind: String,
}

/// The symbols of one synced feed, sorted by name. Empty when the set is unreadable.
async fn synced_items(layer: &crate::market::redis_bars::RedisBars, feed: &SyncedFeed) -> Vec<SyncedItem> {
    let mut conn = layer.conn.clone();
    let members: Vec<String> = match redis::cmd("SMEMBERS").arg(feed.set).query_async(&mut conn).await {
        Ok(m) => m,
        Err(e) => {
            tracing::warn!(target: "server", "{} catalog unreadable: {e}", feed.wire);
            return Vec::new();
        }
    };
    let mut group_of: HashMap<String, &str> = HashMap::new();
    for (key, group) in feed.groups {
        let ms: Vec<String> = redis::cmd("SMEMBERS")
            .arg(*key)
            .query_async(&mut conn)
            .await
            .unwrap_or_default();
        for m in ms {
            group_of.entry(m).or_insert(group);
        }
    }
    // One pipelined round trip for every member's meta hash (exchange, kind).
    let mut pipe = redis::pipe();
    for m in &members {
        pipe.cmd("HMGET")
            .arg(format!("symbols:meta:{}:{}", feed.wire, m))
            .arg("exchange")
            .arg("kind");
    }
    let meta: Vec<(Option<String>, Option<String>)> = pipe
        .query_async(&mut conn)
        .await
        .unwrap_or_else(|_| vec![(None, None); members.len()]);
    let mut out: Vec<SyncedItem> = members
        .into_iter()
        .zip(meta)
        .map(|(m, (exchange, kind))| {
            let group = group_of.get(&m).copied().unwrap_or(feed.default_group).to_string();
            SyncedItem {
                name: m,
                group,
                exchange: exchange.unwrap_or_default(),
                kind: kind.unwrap_or_default(),
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub async fn instruments(State(st): State<AppState>) -> Response {
    let Some(layer) = &st.redis_bars else {
        return json_ok(&*st.catalog.instruments());
    };
    let mut feeds = Vec::new();
    for feed in SYNCED_FEEDS.iter() {
        let items = synced_items(layer, feed).await;
        if !items.is_empty() {
            feeds.push((feed, items));
        }
    }
    if feeds.is_empty() {
        return json_ok(&*st.catalog.instruments());
    }
    // The search bar reads this list, so each synced set joins it here: a broker chip per feed,
    // and one instrument per symbol (a symbol another feed already lists gains the variant).
    let mut resp = (*st.catalog.instruments()).clone();
    for (feed, _) in &feeds {
        if !resp.brokers.iter().any(|b| b.id == feed.wire) {
            resp.brokers.push(Broker {
                id: feed.wire.to_string(),
                name: feed.name.to_string(),
            });
        }
    }
    let mut index: HashMap<String, usize> = resp
        .instruments
        .iter()
        .enumerate()
        .map(|(i, x)| (x.key.clone(), i))
        .collect();
    for (feed, items) in feeds {
        for item in items {
            let name = item.name;
            let variant = Variant {
                ticker: name.clone(),
                label: String::new(),
            };
            let i = match index.get(&name) {
                Some(&i) => {
                    let list = resp.instruments[i].brokers.entry(feed.wire.to_string()).or_default();
                    if !list.iter().any(|v| v.ticker == name) {
                        list.push(variant);
                    }
                    i
                }
                None => {
                    let mut brokers = IndexMap::new();
                    brokers.insert(feed.wire.to_string(), vec![variant]);
                    index.insert(name.clone(), resp.instruments.len());
                    resp.instruments.push(Instrument {
                        key: name.clone(),
                        name: name.clone(),
                        group: item.group.clone(),
                        brokers,
                        exchanges: Vec::new(),
                        kinds: Vec::new(),
                    });
                    resp.instruments.len() - 1
                }
            };
            let inst = &mut resp.instruments[i];
            if !item.exchange.is_empty() && !inst.exchanges.contains(&item.exchange) {
                inst.exchanges.push(item.exchange);
            }
            if !item.kind.is_empty() && !inst.kinds.contains(&item.kind) {
                inst.kinds.push(item.kind);
            }
        }
    }
    resp.facets = Some(facets_of(&resp.instruments));
    json_ok(&resp)
}

/// Counts instruments per group, per exchange and per broker. A symbol with two exchanges counts once
/// under each; a symbol listed by two brokers counts once under each broker.
fn facets_of(instruments: &[Instrument]) -> hub_types::market::Facets {
    let mut f = hub_types::market::Facets::default();
    for i in instruments {
        *f.groups.entry(i.group.clone()).or_insert(0) += 1;
        for e in &i.exchanges {
            *f.exchanges.entry(e.clone()).or_insert(0) += 1;
        }
        for b in i.brokers.keys() {
            *f.brokers.entry(b.clone()).or_insert(0) += 1;
        }
    }
    f
}

/// A bare JSON array of bars, oldest first; any failure is 502 `{"error": ...}` (Python
/// parity). `source=mt5` with a `bridge` id (or `local` when auth is off, D-033) reads the
/// bridge's own `/bars` through the pinned client; every other query is today's cache path,
/// untouched (D-009 parity).
pub async fn bars(
    State(st): State<AppState>,
    viewer: Option<axum::Extension<Viewer>>,
    Query(p): Query<HashMap<String, String>>,
) -> Response {
    if let Some(raw) = p.get("bridge").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        return bars_bridge(&st, viewer, raw, &p).await;
    }
    // The mxv path (11-02): source=mxv with a known code reads Redis only. Unknown codes
    // fall through to the regular path (D-009's unknown-means-off parity).
    if p.get("source").map(|s| s.as_str()) == Some("mxv") {
        return bars_mxv(&st, &p).await;
    }
    // The biquote path (13-01): the cache-first flow with the REST poller as the
    // upstream of last resort.
    if p.get("source").map(|s| s.as_str()) == Some(DNSE_WIRE) {
        return bars_dnse(&st, &p).await;
    }
    if p.get("source").map(|s| s.as_str()) == Some(crate::feeds::biquote::BIQUOTE_WIRE) {
        return bars_biquote(&st, &p).await;
    }
    let q = match BarsQuery::from_params(&p) {
        Ok(q) => q,
        Err(e) => return api_error(StatusCode::BAD_GATEWAY, &e.0),
    };
    // The view is demand for the syncs (15-05): a symbol nobody views is not fetched.
    if let Some(layer) = &st.redis_bars {
        layer
            .touch_demand(q.source.as_str(), q.tf, q.symbol.as_str())
            .await;
    }
    // The smart tick cache (12-02): a fresh ring answers without the upstream; an
    // upstream failure serves the stale ring instead of the 502; a successful fetch
    // records into the ring (write-through).
    if let Some(layer) = &st.redis_bars {
        // The shared ring (12-03) is the only cache read. Per-source keys are no longer
        // written, so a second read of them could only add a round trip or serve legacy data.
        let instrument = st.cache_instrument(q.source, q.symbol.as_str());
        if let Ok(crate::market::redis_bars::ReadOutcome::Fresh(bars)) =
            layer.read_shared(q.tf, &instrument).await
        {
            st.cache_metrics
                .hits
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return json_ok(&bars);
        }
        st.cache_metrics
            .misses
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // Stale/Miss fall through to the upstream path below.
    }
    match st.bars.get(&q, Freshness::Cached).await {
        Ok(bars) => {
            if let Some(layer) = &st.redis_bars {
                let instrument = st.cache_instrument(q.source, q.symbol.as_str());
                layer.record_shared_closed(q.tf, &instrument, &bars).await.ok();
            }
            json_ok(&*bars)
        }
        Err(e) => {
            tracing::warn!(target: "server", every = 30, "{} {} {}: bars request failed: {}", q.source, q.symbol, q.tf, e);
            // Stale-on-error (12-02): an aged ring is better than a 502.
            if let Some(layer) = &st.redis_bars {
                let instrument = st.cache_instrument(q.source, q.symbol.as_str());
                if let Ok(crate::market::redis_bars::ReadOutcome::Stale(bars)) =
                    layer.read_shared(q.tf, &instrument).await
                {
                    st.cache_metrics
                        .stale_served
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    return with_stale_age(json_ok(&bars), bars.last().map(|b| b.time));
                }
            }
            api_error(StatusCode::BAD_GATEWAY, &e.0)
        }
    }
}

/// The mxv bars path (11-02): no Ticker validation (the codes are the mapping's), limit
/// capped at the Redis ring (500), errors carry the exact cause verbatim (D-032e).
async fn bars_mxv(st: &AppState, p: &HashMap<String, String>) -> Response {
    let Some(source) = &st.mxv else {
        return api_error(StatusCode::BAD_GATEWAY, "mxv is not mounted (no REDIS_URL)");
    };
    let code = p
        .get("symbol")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("ZL");
    if !crate::feeds::mxv::MxvSource::has(code) {
        return api_error(
            StatusCode::BAD_GATEWAY,
            &format!("unknown mxv code '{code}'"),
        );
    }
    let tf_raw = p.get("tf").map(|s| s.as_str()).unwrap_or("D1");
    let Some(tf) = hub_types::market::Tf::parse(tf_raw) else {
        return api_error(StatusCode::BAD_GATEWAY, &format!("'{tf_raw}'"));
    };
    // 15-01: MXV has daily bars only. Refuse the other timeframes with the cause, before any
    // read, so an intraday label can never sit on daily candles.
    if let Some(msg) = crate::feeds::mxv::tf_refusal(tf) {
        return api_error(StatusCode::BAD_GATEWAY, &msg);
    }
    let limit = p
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(500)
        .clamp(1, 500);
    // D1 through the shared ring (Fresh / Stale / Miss): `bars:shared:D1:{base}`, the key the
    // sync writes. A Miss falls through to `source.bars`, which reads the same key.
    if let Some(layer) = &st.redis_bars {
        use crate::market::redis_bars::ReadOutcome;
        let base = crate::feeds::mxv::MxvSource::base_code(code);
        let counters = &st.cache_metrics;
        match layer.read_shared(tf, base).await {
            Ok(ReadOutcome::Fresh(bars)) => {
                counters
                    .mxv_hits
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return mxv_bars_response(bars, limit, None);
            }
            Ok(ReadOutcome::Stale(bars)) => {
                // A stale ring is served with its age in a header: the body shape is unchanged.
                counters
                    .mxv_stale_served
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let age = bars.last().map(|b| now - b.time).unwrap_or(0);
                return mxv_bars_response(bars, limit, Some(age));
            }
            _ => {
                counters
                    .mxv_misses
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
    match source.bars(code, limit).await {
        Ok(bars) => json_ok(&bars),
        Err(e) => api_error(StatusCode::BAD_GATEWAY, &e),
    }
}

/// The MXV bar array (the MxvBar shape, oldest first) with the newest `limit` bars. A stale
/// ring also carries `x-bars-age-s`, the seconds since its newest bar.
/// Stale-on-error responses carry `x-bars-age-s`, the seconds since the newest bar (AC-9 of 15-06,
/// AC-10 of 15-07, AC-11 of 15-08). The MXV path sets it through mxv_bars_response; this is the same
/// header for the other sources' stale fallbacks.
fn with_stale_age(mut resp: Response, newest_bar_time: Option<i64>) -> Response {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if let Some(t) = newest_bar_time {
        if let Ok(v) = axum::http::HeaderValue::from_str(&(now - t).to_string()) {
            resp.headers_mut().insert("x-bars-age-s", v);
        }
    }
    resp
}

#[cfg(test)]
mod stale_header_tests {
    use super::*;

    #[test]
    fn stale_non_mxv_carries_age_header() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let bars = vec![Bar { time: now - 120, open: 1.0, high: 1.0, low: 1.0, close: 1.0, volume: 1.0 }];
        let resp = with_stale_age(json_ok(&bars), bars.last().map(|b| b.time));
        let age: i64 = resp
            .headers()
            .get("x-bars-age-s")
            .expect("stale non-MXV response must carry x-bars-age-s")
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((age - 120).abs() <= 2, "age {age} should be about 120 s");
    }
}

fn mxv_bars_response(
    bars: Vec<hub_types::market::Bar>,
    limit: usize,
    stale_age_s: Option<i64>,
) -> Response {
    let start = bars.len().saturating_sub(limit);
    let mut resp = json_ok(&bars[start..].to_vec());
    if let Some(age) = stale_age_s {
        if let Ok(v) = axum::http::HeaderValue::from_str(&age.to_string()) {
            resp.headers_mut().insert("x-bars-age-s", v);
        }
    }
    resp
}

/// The biquote bars path (13-01): the 12-cache flow with the REST poller as the
/// upstream of last resort — a fresh ring answers without the upstream, a miss
/// fetches once and records, an upstream failure serves the stale ring (never a
/// 502 while a ring exists; the plan's must-not-break). A genuine miss with no
/// mounted client (or an unknown symbol) carries the cause verbatim (D-032e).
async fn bars_biquote(st: &AppState, p: &HashMap<String, String>) -> Response {
    let Some(client) = &st.biquote else {
        return api_error(
            StatusCode::BAD_GATEWAY,
            "biquote is not mounted (no REDIS_URL, or BIQUOTE_ENABLED=0)",
        );
    };
    let symbol = p
        .get("symbol")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("XAUUSD");
    if !crate::feeds::biquote::BiquoteClient::has(symbol) {
        return api_error(
            StatusCode::BAD_GATEWAY,
            &format!("unknown biquote symbol '{symbol}'"),
        );
    }
    let tf_raw = p.get("tf").map(|s| s.as_str()).unwrap_or("M1");
    let Some(tf) = hub_types::market::Tf::parse(tf_raw) else {
        return api_error(StatusCode::BAD_GATEWAY, &format!("'{tf_raw}'"));
    };
    let limit = p
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(500)
        .clamp(1, 1000);
    // The view is demand for the biquote sync (15-05).
    if let Some(layer) = &st.redis_bars {
        layer
            .touch_demand(crate::feeds::biquote::BIQUOTE_WIRE, tf, symbol)
            .await;
    }
    if let Some(layer) = &st.redis_bars {
        // The shared ring first (12-03's read order), then the per-source ring.
        if let Ok(crate::market::redis_bars::ReadOutcome::Fresh(bars)) =
            layer.read_shared(tf, symbol).await
        {
            st.cache_metrics
                .hits
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return json_ok(&tail(bars, limit));
        }
        match layer
            .read(crate::feeds::biquote::BIQUOTE_WIRE, tf, symbol)
            .await
        {
            Ok(crate::market::redis_bars::ReadOutcome::Fresh(bars)) => {
                st.cache_metrics
                    .hits
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return json_ok(&tail(bars, limit));
            }
            _ => {
                st.cache_metrics
                    .misses
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
    // A miss: one upstream fetch, recorded into both rings.
    match client.ohlc(symbol, tf, limit).await {
        Ok(bars) => {
            if let Some(layer) = &st.redis_bars {
                layer.record_shared_closed(tf, symbol, &bars).await.ok();
            }
            json_ok(&bars)
        }
        Err(e) => {
            tracing::warn!(target: "server", every = 30, "biquote bars {symbol} {tf} failed: {e}");
            // Stale-on-error (the 12-02 pattern, the plan's AC-4): an aged ring
            // is better than a 502.
            if let Some(layer) = &st.redis_bars {
                if let Ok(crate::market::redis_bars::ReadOutcome::Stale(bars)) =
                    layer.read_shared(tf, symbol).await
                {
                    st.cache_metrics
                        .stale_served
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let newest = bars.last().map(|b| b.time);
                    return with_stale_age(json_ok(&tail(bars, limit)), newest);
                }
            }
            api_error(StatusCode::BAD_GATEWAY, &e.0)
        }
    }
}

/// The wire name of the DNSE source (sync-dnse writes `bars:shared:{tf}:{symbol}`).
const DNSE_WIRE: &str = "dnse";

/// The DNSE bars path. The hub has no DNSE upstream: sync-dnse writes the shared ring, and a view
/// is demand for it. A symbol outside the synced set (`symbols:dnse`) is refused, and a symbol with
/// no ring yet says so (404). No bar is ever made up.
async fn bars_dnse(st: &AppState, p: &HashMap<String, String>) -> Response {
    let Some(layer) = &st.redis_bars else {
        return api_error(StatusCode::SERVICE_UNAVAILABLE, "dnse bars need REDIS_URL");
    };
    let symbol = p
        .get("symbol")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("");
    if symbol.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "symbol is required");
    }
    let tf_raw = p.get("tf").map(|s| s.as_str()).unwrap_or("M1");
    let Some(tf) = hub_types::market::Tf::parse(tf_raw) else {
        return api_error(StatusCode::BAD_REQUEST, &format!("'{tf_raw}'"));
    };
    let limit = p
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(500)
        .clamp(1, 1000);
    let mut conn = layer.conn.clone();
    let known: Result<bool, redis::RedisError> = redis::cmd("SISMEMBER")
        .arg("symbols:dnse")
        .arg(symbol)
        .query_async(&mut conn)
        .await;
    match known {
        Ok(true) => {}
        Ok(false) => {
            return api_error(StatusCode::NOT_FOUND, &format!("unknown dnse symbol '{symbol}'"));
        }
        Err(e) => {
            return api_error(StatusCode::SERVICE_UNAVAILABLE, &format!("dnse catalog unreadable: {e}"));
        }
    }
    // The view is demand for the DNSE sync (15-05).
    layer.touch_demand(DNSE_WIRE, tf, symbol).await;
    match layer.read_shared(tf, symbol).await {
        Ok(crate::market::redis_bars::ReadOutcome::Fresh(bars)) => {
            st.cache_metrics
                .hits
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            json_ok(&tail(bars, limit))
        }
        Ok(crate::market::redis_bars::ReadOutcome::Stale(bars)) => {
            st.cache_metrics
                .stale_served
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let newest = bars.last().map(|b| b.time);
            with_stale_age(json_ok(&tail(bars, limit)), newest)
        }
        Ok(crate::market::redis_bars::ReadOutcome::Miss) => {
            st.cache_metrics
                .misses
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            api_error(
                StatusCode::NOT_FOUND,
                &format!("no dnse bars recorded yet for '{symbol}' {}", tf.as_str()),
            )
        }
        Err(e) => api_error(StatusCode::SERVICE_UNAVAILABLE, &format!("dnse ring unreadable: {e}")),
    }
}

/// The newest `limit` bars of an oldest-first page (the ring may hold more than
/// the query asked for).
fn tail(bars: Vec<hub_types::market::Bar>, limit: usize) -> Vec<hub_types::market::Bar> {
    if bars.len() <= limit {
        bars
    } else {
        bars[bars.len() - limit..].to_vec()
    }
}

/// The bridge path (AC-3's REST half): signed-out is 401 before the id is parsed (the 05-02
/// AC-6 ordering), a foreign or unknown id is 404 before anything is dialed (G5), the stored
/// URL re-vets with the registration's rules, the rows map field-for-field onto `Bar`, and
/// every failure carries the exact cause verbatim (D-032e).
async fn bars_bridge(
    st: &AppState,
    viewer: Option<axum::Extension<Viewer>>,
    raw: &str,
    p: &HashMap<String, String>,
) -> Response {
    // tf and limit keep their existing bounds and error texts; the symbol is the bridge's own
    // (never a Binance ticker validation — bridge symbols are the terminal's).
    let tf_raw = p
        .get("tf")
        .map(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("M1");
    let Some(tf) = hub_types::market::Tf::parse(tf_raw) else {
        return api_error(StatusCode::BAD_GATEWAY, &format!("'{tf_raw}'"));
    };
    let symbol = p
        .get("symbol")
        .map(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("XAUUSD");
    let limit = p
        .get("limit")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1000)
        .clamp(1, 5000);
    let to = p.get("to").and_then(|s| s.parse::<i64>().ok());

    let (bridge_id, vetted, token) = if raw == "local" {
        // The env-configured local bridge (D-033): auth off only. The vet re-runs at call
        // time, so the loopback exception (and only it) bites here.
        let local = match (&st.bridges.local, st.cfg.auth.is_local()) {
            (Some(l), true) => l,
            _ => return api_error(StatusCode::NOT_FOUND, "not found"),
        };
        let vetted = match vet_url(&local.url, false).await {
            Ok(v) => v,
            Err(e) => return api_error(StatusCode::BAD_GATEWAY, &e.to_string()),
        };
        (
            crate::bridges::LOCAL_SEMAPHORE_ID,
            vetted,
            local.token.expose().to_string(),
        )
    } else {
        let user = match viewer.as_ref().and_then(|e| match &e.0 {
            Viewer::Member(m) => Some(m.user.id),
            Viewer::Anonymous => None,
        }) {
            Some(u) => u,
            None => return api_error(StatusCode::UNAUTHORIZED, "sign-in required"),
        };
        let Ok(id) = Uuid::parse_str(raw) else {
            return api_error(StatusCode::NOT_FOUND, "not found");
        };
        let auth = st.auth.as_ref().expect("mounted only when hosted");
        let row = match store::get_owned(auth.bridge_pool(), user, id).await {
            Ok(Some(r)) => r,
            Ok(None) => return api_error(StatusCode::NOT_FOUND, "not found"),
            Err(e) => return auth_error(AuthError::Unavailable(format!("mt5 store: {e}"))),
        };
        let token = match crypto::open(&bridge_key(st), &row.token_enc) {
            Ok(t) => t,
            Err(_) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "the bridge token seal is unreadable",
                )
            }
        };
        let vetted = match vet_url(&row.url, true).await {
            Ok(v) => v,
            Err(e) => return api_error(StatusCode::BAD_GATEWAY, &e.to_string()),
        };
        (id, vetted, token)
    };
    let bq = BridgeBarsQuery {
        symbol,
        tf: tf.as_str(),
        limit,
        to,
    };
    match st
        .bridges
        .client
        .bars(&bridge_id, &vetted, &token, bq)
        .await
    {
        Ok(v) => match serde_json::from_value::<Vec<Bar>>(v) {
            Ok(bars) => json_ok(&bars),
            Err(e) => api_error(
                StatusCode::BAD_GATEWAY,
                &format!("the bridge answered a shape /bars does not send: {e}"),
            ),
        },
        Err(e) => api_error(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_rows_map_field_for_field() {
        // The bridge's /bars row (bridge/mt5_bridge.py:141 to_bar) onto Bar, every field named.
        let row: serde_json::Value = serde_json::json!({
            "time": 1_700_000_000, "open": 2071.5, "high": 2072.0, "low": 2070.9,
            "close": 2071.8, "volume": 321.0
        });
        let bar: Bar = serde_json::from_value(row).unwrap();
        assert_eq!(bar.time, 1_700_000_000, "time");
        assert_eq!(bar.open, 2071.5, "open");
        assert_eq!(bar.high, 2072.0, "high");
        assert_eq!(bar.low, 2070.9, "low");
        assert_eq!(bar.close, 2071.8, "close");
        assert_eq!(bar.volume, 321.0, "volume");
    }
}
