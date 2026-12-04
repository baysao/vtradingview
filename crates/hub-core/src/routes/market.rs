//! `/api/status`, `/api/symbols`, `/api/instruments`, `/api/bars`.

use super::auth::auth_error;
use super::mt5::bridge_key;
use super::{api_error, json_ok};
use crate::auth::{AuthError, Viewer};
use crate::market::bar_cache::Outcome;
use crate::market::origin::{tail, OriginRequest};
use std::sync::atomic::Ordering;
use crate::bridges::client::BarsQuery as BridgeBarsQuery;
use crate::bridges::crypto;
use crate::bridges::guard::vet_url;
use crate::bridges::store;
use crate::market::BarsQuery;
use crate::AppState;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use hub_types::market::{Bar, Broker, Instrument, Tf, Variant};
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

/// `GET /api/instruments`: the stored relation (`symbols:relation`, 15-17) with one GET. When the
/// key is missing the hub builds it once, stores it and serves it; without Redis, the catalog.
pub async fn instruments(State(st): State<AppState>) -> Response {
    let Some(layer) = &st.redis_bars else {
        return json_ok(&*st.catalog.instruments());
    };
    if let Some(body) = crate::market::relation::load(layer).await {
        return raw_json(body);
    }
    match build_relation(layer, &st.catalog).await {
        Some(resp) => {
            crate::market::relation::store(layer, &resp).await;
            json_ok(&resp)
        }
        None => json_ok(&*st.catalog.instruments()),
    }
}

/// A stored JSON body with the API headers of `json_ok`.
fn raw_json(body: String) -> Response {
    use axum::http::{header, HeaderValue};
    use axum::response::IntoResponse;
    let mut resp = (StatusCode::OK, body).into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// The `/api/instruments` body built from the catalog and the `symbols:*` sets, or `None` when no
/// synced feed has symbols (the caller then keeps the stored relation, or serves the catalog).
pub(crate) async fn build_relation(
    layer: &crate::market::redis_bars::RedisBars,
    catalog: &crate::catalog::Catalog,
) -> Option<hub_types::market::InstrumentsResponse> {
    let mut feeds = Vec::new();
    for feed in SYNCED_FEEDS.iter() {
        let items = synced_items(layer, feed).await;
        if !items.is_empty() {
            feeds.push((feed, items));
        }
    }
    if feeds.is_empty() {
        return None;
    }
    // The search bar reads this list, so each synced set joins it here: a broker chip per feed,
    // and one instrument per symbol (a symbol another feed already lists gains the variant).
    let mut resp = (*catalog.instruments()).clone();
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
            // Bybit members join through the same mapping the catalog build uses
            // (instrument_key): it reads the hub's `BYBIT_`-prefixed namespace, so a raw
            // member (`BTCUSDT`, `S_BTCUSDT`) gets the prefix back first; `BTCUSDT` and
            // `BYBIT_BTCUSDT` both land on instrument `BTCUSD`. The variant's ticker is the
            // prefixed wire ticker (what the chart subscribes with), matching the catalog
            // build's `ticker: s.ticker()`. Members with no mapping (USDC perpetuals, dated
            // non-traded) are skipped, as the catalog build does.
            let (name, label, wire) = if feed.wire == "bybit" {
                let ticker = if item.name.starts_with("BYBIT_") {
                    item.name.clone()
                } else {
                    format!("BYBIT_{}", item.name)
                };
                let entry = hub_types::market::SymbolEntry::Bybit(hub_types::market::BybitSymbol {
                    ticker: ticker.clone(),
                    name: item.name.clone(),
                    source: hub_types::market::Source::Bybit,
                    group: hub_types::market::SymbolGroup::BybitPerp,
                    digits: 2,
                });
                match crate::market::instruments::instrument_key(&entry) {
                    Some((key, label)) => (key, label.unwrap_or_default(), ticker.clone()),
                    None => continue,
                }
            } else {
                (item.name.clone(), String::new(), item.name.clone())
            };
            let variant = Variant {
                ticker: wire.clone(),
                label,
            };
            let i = match index.get(&name) {
                Some(&i) => {
                    let list = resp.instruments[i].brokers.entry(feed.wire.to_string()).or_default();
                    if !list.iter().any(|v| v.ticker == variant.ticker) {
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
            // The catalog also serves mark and index prices for the trade symbols (linear and
            // inverse perps, not spot, not dated). The Redis set holds only the trade names,
            // so synthesize the two price variants here; instrument_key supplies the label.
            if feed.wire == "bybit" {
                let bt = crate::sources::bybit::BybitTicker::parse(&wire);
                if bt.kind == crate::sources::bybit::Kind::Trade
                    && bt.category != crate::sources::bybit::Category::Spot
                    && !bt.symbol.contains('-')
                {
                    for suffix in [".MARK", ".INDEX"] {
                        let t2 = format!("{}{}", wire, suffix);
                        let entry2 = hub_types::market::SymbolEntry::Bybit(hub_types::market::BybitSymbol {
                            ticker: t2.clone(),
                            name: item.name.clone(),
                            source: hub_types::market::Source::Bybit,
                            group: hub_types::market::SymbolGroup::BybitPerp,
                            digits: 2,
                        });
                        if let Some((k2, l2)) = crate::market::instruments::instrument_key(&entry2) {
                            if k2 != name {
                                continue;
                            }
                            let list2 = resp.instruments[i].brokers.entry(feed.wire.to_string()).or_default();
                            if !list2.iter().any(|v| v.ticker == t2) {
                                list2.push(Variant {
                                    ticker: t2,
                                    label: l2.unwrap_or_default(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    // The catalog orders a broker's variants by variant_rank then label; the relation joins a
    // Redis SET whose order is lost, so sort the joined bybit variants the same way (ticker as
    // the deterministic tie-break).
    for inst in resp.instruments.iter_mut() {
        if let Some(vs) = inst.brokers.get_mut("bybit") {
            vs.sort_by(|a, b| {
                crate::market::instruments::variant_rank(&a.label)
                    .cmp(&crate::market::instruments::variant_rank(&b.label))
                    .then_with(|| a.label.cmp(&b.label))
                    .then_with(|| a.ticker.cmp(&b.ticker))
            });
        }
    }
    resp.facets = Some(facets_of(&resp.instruments));
    Some(resp)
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

/// A bare JSON array of bars, oldest first; a failure is `{"error": ...}` with the cause verbatim
/// (D-032e). `source=mt5` with a `bridge` id (or `local` when auth is off, D-033) reads the
/// bridge's own `/bars`: per user, never cached (15-17 A3). Every other source reads the Redis bar
/// cache first and, on a miss, the origin; the answer is stored under the normalized symbol for
/// one timeframe length (15-17, D-051). A zoom-out page (`to`) skips the cache (A1).
pub async fn bars(
    State(st): State<AppState>,
    viewer: Option<axum::Extension<Viewer>>,
    Query(p): Query<HashMap<String, String>>,
) -> Response {
    if let Some(raw) = p.get("bridge").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        return bars_bridge(&st, viewer, raw, &p).await;
    }
    let (req, limit) = match origin_request(&st, &p).await {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    if let Some(msg) = crate::market::origin::unsupported(&req.wire, req.tf) {
        return api_error(StatusCode::BAD_GATEWAY, &msg);
    }
    let Some(cache) = st.bar_cache.as_ref() else {
        return match st.origin.fetch(&st, &req).await {
            Ok(bars) => json_ok(&tail(bars, limit)),
            Err(e) => {
                tracing::warn!(target: "server", every = 30, "{} {} {}: bars request failed: {}", req.wire, req.ticker, req.tf, e);
                api_error(StatusCode::BAD_GATEWAY, &e)
            }
        };
    };
    let name = st.cache_name(&req);
    let counters = &st.cache_metrics;
    let state = &st;
    let fetch = |since: Option<i64>| {
        let mut r = req.clone();
        r.since = since;
        async move { state.origin.fetch(state, &r).await }
    };
    let res = match req.to_ms {
        None => cache.head(req.tf, &name, limit, fetch).await,
        // Biquote takes no `to` (15-18 F3): its pages come from the set only.
        Some(to_ms) => {
            cache
                .page(req.tf, &name, to_ms.div_euclid(1000), limit, req.wire != "biquote", || fetch(None))
                .await
        }
    };
    match res {
        Ok((bars, Outcome::Hit)) => {
            counters.hits.fetch_add(1, Ordering::Relaxed);
            json_ok(&tail(bars, limit))
        }
        Ok((bars, Outcome::Miss)) => {
            counters.misses.fetch_add(1, Ordering::Relaxed);
            json_ok(&tail(bars, limit))
        }
        Err(e) => {
            counters.misses.fetch_add(1, Ordering::Relaxed);
            tracing::warn!(target: "server", every = 30, "{} {} {}: bars request failed: {}", req.wire, req.ticker, req.tf, e);
            api_error(StatusCode::BAD_GATEWAY, &e)
        }
    }
}

/// The wire name of the DNSE source.
const DNSE_WIRE: &str = "dnse";

// The refusal is the HTTP response itself, returned straight out of the handler.
#[allow(clippy::result_large_err)]
fn parse_tf(p: &HashMap<String, String>, default: &str, status: StatusCode) -> Result<Tf, Response> {
    let raw = p.get("tf").map(|s| s.as_str()).filter(|s| !s.is_empty()).unwrap_or(default);
    Tf::parse(raw).ok_or_else(|| api_error(status, &format!("'{raw}'")))
}

fn parse_limit(p: &HashMap<String, String>, default: usize, max: usize) -> usize {
    p.get("limit")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(default)
        .clamp(1, max)
}

/// `to` in epoch milliseconds, with the Python error text (the regular path's wording).
// The refusal is the HTTP response itself, returned straight out of the handler.
#[allow(clippy::result_large_err)]
fn parse_to(p: &HashMap<String, String>) -> Result<Option<i64>, Response> {
    match p.get("to").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(v) => v.parse::<f64>().map(|f| Some(f as i64)).map_err(|_| {
            api_error(
                StatusCode::BAD_GATEWAY,
                &format!("invalid literal for int() with base 10: '{v}'"),
            )
        }),
    }
}

/// Validates the query and builds the origin request, keeping each source's earlier refusals
/// (status and text): mxv and biquote 502, dnse 400/404/503, fireant 400.
// The refusal is the HTTP response itself, returned straight out of the handler.
#[allow(clippy::result_large_err)]
async fn origin_request(
    st: &AppState,
    p: &HashMap<String, String>,
) -> Result<(OriginRequest, usize), Response> {
    let wire = p.get("source").map(|s| s.trim()).unwrap_or("");
    let symbol = p.get("symbol").map(|s| s.trim()).filter(|s| !s.is_empty());
    let special = |wire: &str, ticker: &str, tf: Tf, to_ms: Option<i64>| OriginRequest {
        wire: wire.to_string(),
        ticker: ticker.to_string(),
        tf,
        to_ms,
        since: None,
        regular: None,
    };
    match wire {
        "mxv" => {
            let code = symbol.unwrap_or("ZL");
            if !crate::feeds::mxv::MxvSource::has(code) {
                return Err(api_error(StatusCode::BAD_GATEWAY, &format!("unknown mxv code '{code}'")));
            }
            let tf = parse_tf(p, "D1", StatusCode::BAD_GATEWAY)?;
            let base = crate::feeds::mxv::MxvSource::base_code(code);
            Ok((special("mxv", base, tf, parse_to(p)?), parse_limit(p, 500, 500)))
        }
        crate::feeds::biquote::BIQUOTE_WIRE => {
            if st.biquote.is_none() {
                return Err(api_error(
                    StatusCode::BAD_GATEWAY,
                    "biquote is not mounted (no REDIS_URL, or BIQUOTE_ENABLED=0)",
                ));
            }
            let sym = symbol.unwrap_or("XAUUSD");
            if !crate::feeds::biquote::BiquoteClient::has(sym) {
                return Err(api_error(StatusCode::BAD_GATEWAY, &format!("unknown biquote symbol '{sym}'")));
            }
            let tf = parse_tf(p, "M1", StatusCode::BAD_GATEWAY)?;
            Ok((special(wire, sym, tf, parse_to(p)?), parse_limit(p, 500, 1000)))
        }
        DNSE_WIRE => {
            let Some(layer) = &st.redis_bars else {
                return Err(api_error(StatusCode::SERVICE_UNAVAILABLE, "dnse bars need REDIS_URL"));
            };
            let Some(sym) = symbol else {
                return Err(api_error(StatusCode::BAD_REQUEST, "symbol is required"));
            };
            let tf = parse_tf(p, "M1", StatusCode::BAD_REQUEST)?;
            let mut conn = layer.conn.clone();
            let known: Result<bool, redis::RedisError> = redis::cmd("SISMEMBER")
                .arg("symbols:dnse")
                .arg(sym)
                .query_async(&mut conn)
                .await;
            match known {
                Ok(true) => {}
                Ok(false) => {
                    return Err(api_error(StatusCode::NOT_FOUND, &format!("unknown dnse symbol '{sym}'")));
                }
                Err(e) => {
                    return Err(api_error(StatusCode::SERVICE_UNAVAILABLE, &format!("dnse catalog unreadable: {e}")));
                }
            }
            Ok((special(DNSE_WIRE, sym, tf, parse_to(p)?), parse_limit(p, 500, 1000)))
        }
        "fireant" => {
            let Some(sym) = symbol else {
                return Err(api_error(StatusCode::BAD_REQUEST, "symbol is required"));
            };
            if !crate::market::redis_bars::is_dnse_ticker(sym) {
                return Err(api_error(StatusCode::BAD_REQUEST, &format!("invalid fireant symbol '{sym}'")));
            }
            let tf = parse_tf(p, "D1", StatusCode::BAD_REQUEST)?;
            Ok((special("fireant", sym, tf, parse_to(p)?), parse_limit(p, 500, 1000)))
        }
        _ => {
            let q = BarsQuery::from_params(p).map_err(|e| api_error(StatusCode::BAD_GATEWAY, &e.0))?;
            let limit = q.limit.max(1) as usize;
            Ok((
                OriginRequest {
                    wire: q.source.as_str().to_string(),
                    ticker: q.symbol.as_str().to_string(),
                    tf: q.tf,
                    to_ms: q.to_ms,
                    since: None,
                    regular: Some(q),
                },
                limit,
            ))
        }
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
