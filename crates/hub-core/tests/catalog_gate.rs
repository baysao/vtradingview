//! 16-02: the catalog gate. `/api/bars` and `/ws` refuse a (source, symbol) the hub's symbol
//! catalog does not list, before the bar cache, the demand write or any upstream call.
//! Requires REDIS_TEST_URL (the suite's own database, as the other Redis suites); without it
//! each case returns early. `live_catalog_all_listed` is ignored: run it with `-- --ignored`
//! against the dev hub (`LIVE_HUB_URL`) and the dev catalog (REDIS_TEST_URL, database 0, read
//! only).
mod common;

use futures_util::future::BoxFuture;
use futures_util::{SinkExt, StreamExt};
use hub_core::config::Config;
use hub_core::market::bar_cache;
use hub_core::market::catalog_gate::{check, Listing, GATED};
use hub_core::market::origin::{OriginFetch, OriginRequest};
use hub_core::market::redis_bars::{demand_member, RedisBars, DEMAND_KEY};
use hub_core::sources::Endpoints;
use hub_core::AppState;
use hub_types::market::{Bar, BybitSymbol, DerivSymbol, Source, SymbolEntry, SymbolGroup, Tf};
use redis::AsyncCommands;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

fn redis_url() -> Option<String> {
    let base = std::env::var("REDIS_TEST_URL")
        .ok()
        .filter(|s| !s.is_empty())?;
    let db = (std::process::id() % 15) + 1;
    Some(format!("{base}/{db}"))
}

fn endpoints() -> Endpoints {
    Endpoints {
        binance_rest: "http://127.0.0.1:9".into(),
        bybit_rest: "http://127.0.0.1:9".into(),
        deriv_ws: "ws://127.0.0.1:9".into(),
        binance_ws: "ws://127.0.0.1:9".into(),
        bybit_ws: "ws://127.0.0.1:9/ws/".into(),
        ..Endpoints::default()
    }
}

/// A counting origin: every call is one more, and each answers three closed bars.
#[derive(Default)]
struct Fake {
    calls: AtomicUsize,
}

impl OriginFetch for Fake {
    fn fetch<'a>(
        &'a self,
        _st: &'a AppState,
        r: &'a OriginRequest,
    ) -> BoxFuture<'a, Result<Vec<Bar>, String>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let s = r.tf.secs();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let from = now - now.rem_euclid(s) - 3 * s;
            Ok((0..3)
                .map(|i| Bar {
                    time: from + i * s,
                    open: 1.0,
                    high: 1.0,
                    low: 1.0,
                    close: 1.0,
                    volume: 1.0,
                })
                .collect())
        })
    }
}

/// One closed bar at `time`, for the ring the ws case seeds.
fn bar(time: i64) -> Bar {
    Bar {
        time,
        open: 1.0,
        high: 1.0,
        low: 1.0,
        close: 1.0,
        volume: 1.0,
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The catalog sets are one key per source, so the cases that empty or corrupt one run one at a
/// time, each on a freshly seeded fixture.
static SETS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Harness {
    port: u16,
    fake: Arc<Fake>,
    layer: RedisBars,
    conn: redis::aio::ConnectionManager,
    /// Open upstreams in the test hub.
    upstreams: Box<dyn Fn() -> usize + Send + Sync>,
}

/// The fixture catalog in its three real shapes, with each row's meta hash: bare bybit wire
/// tickers (the `.MARK` and `.INDEX` variants are never members), case-sensitive deriv tickers,
/// verbatim dnse and fireant names. `(source, symbol, exchange, kind)`.
const META: [(&str, &str, &str, &str); 8] = [
    ("bybit", "BTCUSDT", "BYBIT", "linear"),
    ("bybit", "S_BTCUSDT", "BYBIT", "spot"),
    ("bybit", "I_BTCUSD", "BYBIT", "inverse"),
    ("bybit", "BTC-27MAR26", "BYBIT", "linear"),
    ("deriv", "frxXAUUSD", "DERIV", "commodities"),
    ("deriv", "OTC_NDX", "DERIV", "indices"),
    ("dnse", "FPT", "HSX", "stock"),
    ("fireant", "FPT", "HSX", "stock"),
];

fn bybit(ticker: &str, group: SymbolGroup) -> SymbolEntry {
    SymbolEntry::Bybit(BybitSymbol {
        ticker: ticker.to_string(),
        name: format!("Bybit - {ticker}"),
        source: Source::Bybit,
        group,
        digits: 2,
    })
}

fn deriv(ticker: &str, group: SymbolGroup) -> SymbolEntry {
    SymbolEntry::Deriv(DerivSymbol {
        ticker: ticker.to_string(),
        name: format!("{ticker} (Deriv)"),
        source: Source::Deriv,
        group,
        digits: 2,
        open: true,
    })
}

async fn spawn(state: AppState) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { hub_core::serve(listener, state).await.unwrap() });
    port
}

async fn get(port: u16, path: &str) -> (u16, Value) {
    let resp = reqwest::get(format!("http://127.0.0.1:{port}{path}"))
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap_or(Value::Null))
}

/// A test hub on the suite's database with the fixture catalog, its lists loaded the way
/// `Catalog::spawn_refresh` loads them, and the counting origin. The fixture goes in through raw
/// commands, never the collector: the gate is not checked against a catalog its own writer built.
async fn fixture() -> Option<Harness> {
    let url = redis_url()?;
    let layer = RedisBars::connect(&url).await.expect("connect");
    let mut conn = layer.conn.clone();
    for key in [
        "symbols:bybit",
        "symbols:deriv",
        "symbols:dnse",
        "symbols:fireant",
        "symbols:relation",
    ] {
        let _: Result<i64, _> = redis::cmd("DEL").arg(key).query_async(&mut conn).await;
    }
    // Bar rings an earlier run left under the fixture's instruments would mix with the fake's.
    for key in keys_matching(&mut conn, "bars:*").await {
        let under_fixture = ["FPT", "XAUUSD", "BTCUSDT", "BTC-27MAR26", "PAXGUSDT"]
            .iter()
            .any(|&s| key.contains(s));
        if under_fixture {
            let _: Result<i64, _> = redis::cmd("DEL").arg(&key).query_async(&mut conn).await;
        }
    }
    for (source, symbol, exchange, kind) in META {
        common::seed_catalog(&mut conn, source, &[symbol]).await;
        let _: Result<(), _> = redis::cmd("HSET")
            .arg(format!("symbols:meta:{source}:{symbol}"))
            .arg("exchange")
            .arg(exchange)
            .arg("kind")
            .arg(kind)
            .query_async(&mut conn)
            .await;
    }
    let mut cfg = Config::from_lookup(|_| None).unwrap();
    cfg.redis_url = Some(url);
    let mut state = AppState::build_with_biquote(cfg, endpoints(), None, Some(layer.clone()));
    state.catalog.set_bybit(vec![
        bybit("BYBIT_BTCUSDT", SymbolGroup::BybitPerp),
        bybit("BYBIT_BTCUSDT.MARK", SymbolGroup::BybitMark),
        bybit("BYBIT_BTCUSDT.INDEX", SymbolGroup::BybitIndex),
        bybit("BYBIT_S_BTCUSDT", SymbolGroup::BybitSpot),
        bybit("BYBIT_I_BTCUSD", SymbolGroup::BybitInverse),
        bybit("BYBIT_I_BTCUSD.MARK", SymbolGroup::BybitMark),
        bybit("BYBIT_I_BTCUSD.INDEX", SymbolGroup::BybitIndex),
        bybit("BYBIT_BTC-27MAR26", SymbolGroup::BybitFutures),
    ]);
    state.catalog.set_deriv(vec![
        deriv("frxXAUUSD", SymbolGroup::Commodity),
        deriv("OTC_NDX", SymbolGroup::Indices),
    ]);
    let fake = Arc::new(Fake::default());
    state.origin = fake.clone();
    let feeds = state.feeds.clone();
    let port = spawn(state).await;
    let upstreams: Box<dyn Fn() -> usize + Send + Sync> =
        Box::new(move || feeds.view(false).upstreams.len());
    Some(Harness {
        port,
        fake,
        layer,
        conn,
        upstreams,
    })
}

/// Every `(source, ticker)` the search bar offers for a gated source: the `/api/instruments`
/// variants and the `/api/symbols` entries.
async fn offered(hub: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let instruments = get_json(&format!("{hub}/api/instruments")).await;
    for inst in instruments["instruments"].as_array().expect("instruments") {
        for (source, variants) in inst["brokers"].as_object().expect("brokers") {
            if !GATED.contains(&source.as_str()) {
                continue;
            }
            for variant in variants.as_array().expect("variants") {
                out.push((
                    source.clone(),
                    variant["ticker"].as_str().expect("ticker").to_string(),
                ));
            }
        }
    }
    let symbols = get_json(&format!("{hub}/api/symbols")).await;
    for entry in symbols["symbols"].as_array().expect("symbols") {
        let source = entry["source"].as_str().expect("source");
        let ticker = entry["ticker"]
            .as_str()
            .or_else(|| entry["name"].as_str())
            .expect("ticker");
        if GATED.contains(&source) {
            out.push((source.to_string(), ticker.to_string()));
        }
    }
    out
}

async fn get_json(url: &str) -> Value {
    reqwest::get(url).await.unwrap().json().await.unwrap()
}

async fn keys_matching(conn: &mut redis::aio::ConnectionManager, pattern: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = 0u64;
    loop {
        let (next, found): (u64, Vec<String>) = redis::cmd("SCAN")
            .arg(cursor)
            .arg("MATCH")
            .arg(pattern)
            .arg("COUNT")
            .arg(1000)
            .query_async(conn)
            .await
            .unwrap();
        out.extend(found);
        cursor = next;
        if cursor == 0 {
            return out;
        }
    }
}

/// Drops the bar cache of the deriv M1 request: the cache keys the deriv base, `XAUUSD`.
async fn clear_deriv_cache(conn: &mut redis::aio::ConnectionManager) {
    let _: Result<i64, _> = redis::cmd("DEL")
        .arg(bar_cache::key(Tf::M1, "XAUUSD"))
        .arg(bar_cache::fresh_key(Tf::M1, "XAUUSD"))
        .arg(bar_cache::span_key(Tf::M1, "XAUUSD"))
        .query_async(conn)
        .await;
}

async fn is_member(conn: &mut redis::aio::ConnectionManager, key: &str, member: &str) -> bool {
    redis::cmd("SISMEMBER")
        .arg(key)
        .arg(member)
        .query_async(conn)
        .await
        .unwrap()
}

/// AC-1 and the must-not-break check: every variant ticker the search bar offers is Listed,
/// exhaustive over the fixture catalog (the synthesized `.MARK` and `.INDEX` variants included).
#[tokio::test]
async fn ac1_every_variant_the_search_bar_offers_is_listed() {
    let _guard = SETS.lock().await;
    let Some(h) = fixture().await else {
        return;
    };
    let tickers = offered(&format!("http://127.0.0.1:{}", h.port)).await;
    let mut refused = Vec::new();
    for (source, ticker) in &tickers {
        if check(Some(&h.layer), source, ticker).await != Listing::Listed {
            refused.push(format!("{source} {ticker}"));
        }
    }
    for wanted in [
        "bybit BYBIT_BTCUSDT.MARK",
        "bybit BYBIT_BTCUSDT.INDEX",
        "bybit BYBIT_I_BTCUSD.MARK",
        "bybit BYBIT_I_BTCUSD.INDEX",
        "bybit BYBIT_S_BTCUSDT",
        "deriv frxXAUUSD",
        "dnse FPT",
        "fireant FPT",
        "binance BTCUSD",
    ] {
        assert!(
            tickers.iter().any(|(s, t)| format!("{s} {t}") == wanted),
            "the search bar does not offer {wanted}; it offered {tickers:?}"
        );
    }
    assert!(
        refused.is_empty(),
        "the gate refuses {} of {} tickers the search bar offers: {refused:?}",
        refused.len(),
        tickers.len()
    );
}

/// AC-2: an unlisted symbol is refused with its exact cause before the cache, the demand write
/// and the origin (the counting origin never runs).
#[tokio::test]
async fn ac2_unlisted_is_refused_before_cache_demand_and_origin() {
    let _guard = SETS.lock().await;
    let Some(h) = fixture().await else {
        return;
    };
    let unlisted = [
        ("dnse", "ZZGATEDN", "M1"),
        ("fireant", "ZZGATEFA", "D1"),
        ("bybit", "ZZGATEUSDT", "M1"),
        ("deriv", "ZZGATE", "M1"),
        ("binance", "DOTUSD", "M1"),
    ];
    for (source, sym, tf) in unlisted {
        let path = format!("/api/bars?source={source}&symbol={sym}&tf={tf}");
        let (status, body) = get(h.port, &path).await;
        assert_eq!(status, 404, "{path}: {body}");
        assert_eq!(
            body,
            json!({"error": format!("unknown {source} symbol '{sym}'")}),
            "{path}"
        );
    }
    assert_eq!(
        h.fake.calls.load(Ordering::SeqCst),
        0,
        "a refused request reached the origin"
    );

    // Nothing was written: no bar cache key, no demand member, no access stamp.
    let mut conn = h.conn.clone();
    let mut left = keys_matching(&mut conn, "*ZZGATE*").await;
    left.extend(keys_matching(&mut conn, "*DOTUSD*").await);
    assert!(
        left.is_empty(),
        "a refused request left keys behind: {left:?}"
    );
    for member in [
        "M1:ZZGATEDN",
        "D1:ZZGATEFA",
        "M1:ZZGATEUSDT",
        "M1:ZZGATE",
        "M1:DOTUSD",
    ] {
        let score: Option<f64> = conn.zscore(DEMAND_KEY, member).await.unwrap();
        assert!(score.is_none(), "{member} reached {DEMAND_KEY}");
    }
    for (source, sym, _) in unlisted {
        let score: Option<f64> = conn
            .zscore(format!("symbols:access:{source}"), sym)
            .await
            .unwrap();
        assert!(
            score.is_none(),
            "{sym} was stamped in symbols:access:{source}"
        );
    }

    // A listed symbol of every shape is served as before.
    for path in [
        "/api/bars?source=dnse&symbol=FPT&tf=M1",
        "/api/bars?source=fireant&symbol=FPT&tf=D1",
        "/api/bars?source=bybit&symbol=BYBIT_BTCUSDT.MARK&tf=M1",
        "/api/bars?source=bybit&symbol=BYBIT_S_BTCUSDT&tf=M1",
        "/api/bars?source=bybit&symbol=BYBIT_BTC-27MAR26&tf=M1",
        "/api/bars?source=deriv&symbol=frxXAUUSD&tf=M1",
        "/api/bars?source=binance&symbol=BTCUSD&tf=M1",
        "/api/bars?source=binance&symbol=XAUUSD&tf=M1",
        "/api/bars?source=binance&symbol=BTCUSDT&tf=M1",
    ] {
        let (status, body) = get(h.port, path).await;
        assert_eq!(status, 200, "{path}: {body}");
        assert_eq!(body.as_array().map(Vec::len), Some(3), "{path}");
    }
}

type Client =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The next text frame as JSON, skipping pings and pongs; panics on a close or a timeout.
async fn next_json(ws: &mut Client, within: Duration) -> Value {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        match tokio::time::timeout_at(deadline, ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => return serde_json::from_str(&t).unwrap(),
            Ok(Some(Ok(_))) => continue,
            other => panic!("waiting for a frame: {other:?}"),
        }
    }
}

/// True when nothing arrives on the socket within `within` (no second frame, no close).
async fn silent(ws: &mut Client, within: Duration) -> bool {
    tokio::time::timeout(within, ws.next()).await.is_err()
}

/// AC-3: an unlisted `/ws` subscribe gets one error frame with the exact text, opens no upstream
/// and writes no demand, and the socket stays open (a listed subscribe then streams history).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac3_unlisted_ws_gets_one_error_frame_and_the_socket_stays_open() {
    let _guard = SETS.lock().await;
    let Some(h) = fixture().await else {
        return;
    };
    let url = format!("ws://127.0.0.1:{}/ws", h.port);
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    for (source, sym) in [
        ("bybit", "BYBIT_ZZGATEUSDT"),
        ("deriv", "ZZGATE"),
        ("binance", "DOTUSD"),
    ] {
        let text = format!(r#"{{"source":"{source}","symbol":"{sym}","tf":"M1"}}"#);
        ws.send(Message::Text(text.into())).await.unwrap();
        let frame = next_json(&mut ws, Duration::from_secs(5)).await;
        assert_eq!(frame["type"], "error", "{frame}");
        assert_eq!(frame["msg"], format!("unknown {source} symbol '{sym}'"));
        assert!(frame.get("kind").is_none_or(Value::is_null), "{frame}");
        // Exactly one frame, and the socket is still open.
        assert!(
            silent(&mut ws, Duration::from_millis(400)).await,
            "more than the error frame followed for {source} {sym}"
        );
    }
    assert_eq!(
        h.fake.calls.load(Ordering::SeqCst),
        0,
        "a refused subscribe reached the origin"
    );
    assert_eq!((h.upstreams)(), 0, "a refused subscribe opened an upstream");
    let mut conn = h.conn.clone();
    for member in ["M1:ZZGATEUSDT", "M1:ZZGATE", "M1:DOTUSD"] {
        let score: Option<f64> = conn.zscore(DEMAND_KEY, member).await.unwrap();
        assert!(score.is_none(), "{member} reached {DEMAND_KEY}");
    }

    // The same socket then streams a listed symbol. The ws path reads the shared ring before any
    // upstream, and a Fresh ring is the history: two closed bars a minute apart.
    let now = unix_now();
    let instrument = hub_core::apply_symbol_map(&[], "BYBIT_BTCUSDT");
    h.layer
        .record_shared_closed(Tf::M1, &instrument, &[bar(now - 120), bar(now - 60)])
        .await
        .unwrap();
    let listed = r#"{"source":"bybit","symbol":"BYBIT_BTCUSDT","tf":"M1"}"#;
    ws.send(Message::Text(listed.into())).await.unwrap();
    let history = next_json(&mut ws, Duration::from_secs(5)).await;
    assert_eq!(history["type"], "history", "{history}");
    assert_eq!(history["bars"].as_array().map(Vec::len), Some(2));
}

/// AC-4: each catalog state has its own status and exact text.
#[tokio::test]
async fn ac4_catalog_states_carry_their_exact_causes() {
    let _guard = SETS.lock().await;
    let Some(h) = fixture().await else {
        return;
    };
    let path = "/api/bars?source=deriv&symbol=frxXAUUSD&tf=M1";

    // Listed: served by the origin (the earlier cases left their bars in the suite's cache).
    let mut conn = h.conn.clone();
    clear_deriv_cache(&mut conn).await;
    let (status, body) = get(h.port, path).await;
    assert_eq!(
        (status, body.as_array().map(Vec::len)),
        (200, Some(3)),
        "{body}"
    );
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 1);

    // The set is empty (the collector has not filled it yet): 503, never "unknown".
    clear_deriv_cache(&mut conn).await;
    let _: Result<i64, _> = redis::cmd("DEL")
        .arg("symbols:deriv")
        .query_async(&mut conn)
        .await;
    let (status, body) = get(h.port, path).await;
    assert_eq!(
        (status, body),
        (503, json!({"error": "deriv catalog is not loaded yet"}))
    );
    assert_eq!(
        h.fake.calls.load(Ordering::SeqCst),
        1,
        "a 503 reached the origin"
    );

    // Redis answers an error (the key is not a set any more): 503 with the cause, fail closed.
    let _: Result<(), _> = redis::cmd("SET")
        .arg("symbols:deriv")
        .arg("not a set")
        .query_async(&mut conn)
        .await;
    let (status, body) = get(h.port, path).await;
    assert_eq!(status, 503, "{body}");
    let error = body["error"].as_str().unwrap_or_default();
    assert!(
        error.starts_with("deriv catalog unreadable: ") && error.contains("WRONGTYPE"),
        "the cause is not verbatim: {body}"
    );
    assert_eq!(
        h.fake.calls.load(Ordering::SeqCst),
        1,
        "a 503 reached the origin"
    );

    // Restored: served again.
    let _: Result<i64, _> = redis::cmd("DEL")
        .arg("symbols:deriv")
        .query_async(&mut conn)
        .await;
    common::seed_catalog(&mut conn, "deriv", &["frxXAUUSD", "OTC_NDX"]).await;
    clear_deriv_cache(&mut conn).await;
    let (status, _) = get(h.port, path).await;
    assert_eq!(status, 200);
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 2);

    // No Redis layer: the bundled Binance list still gates, dnse keeps its own 503, the shape
    // check still comes first for fireant.
    let cfg = Config::from_lookup(|_| None).unwrap();
    let mut state = AppState::build_with_biquote(cfg, endpoints(), None, None);
    let bare = Arc::new(Fake::default());
    state.origin = bare.clone();
    let port = spawn(state).await;
    for (path, status, error) in [
        (
            "/api/bars?source=binance&symbol=DOTUSD&tf=M1",
            404,
            "unknown binance symbol 'DOTUSD'",
        ),
        (
            "/api/bars?source=dnse&symbol=FPT&tf=M1",
            503,
            "dnse bars need REDIS_URL",
        ),
        (
            "/api/bars?source=fireant&symbol=not-a-ticker&tf=D1",
            400,
            "invalid fireant symbol 'not-a-ticker'",
        ),
    ] {
        let (got, body) = get(port, path).await;
        assert_eq!((got, body), (status, json!({"error": error})), "{path}");
    }

    // Without a catalog to read, bybit, deriv and fireant pass to the origin as before.
    for path in [
        "/api/bars?source=binance&symbol=BTCUSD&tf=M1",
        "/api/bars?source=bybit&symbol=ZZGATEUSDT&tf=M1",
        "/api/bars?source=deriv&symbol=frxXAUUSD&tf=M1",
        "/api/bars?source=fireant&symbol=ZZGATEFA&tf=D1",
    ] {
        let (status, body) = get(port, path).await;
        assert_eq!(
            (status, body.as_array().map(Vec::len)),
            (200, Some(3)),
            "{path}: {body}"
        );
    }
    assert_eq!(bare.calls.load(Ordering::SeqCst), 4);
}

/// AC-6: a view no longer adds its DNSE ticker to the catalog (`touch_demand`'s auto-add is
/// gone); the demand write itself stays.
#[tokio::test]
async fn ac6_a_dnse_view_no_longer_joins_the_catalog() {
    let _guard = SETS.lock().await;
    let Some(h) = fixture().await else {
        return;
    };
    let mut conn = h.conn.clone();
    assert!(!is_member(&mut conn, "symbols:dnse", "ZZGATEDEM").await);
    h.layer.touch_demand("dnse", Tf::M1, "ZZGATEDEM").await;
    assert!(
        !is_member(&mut conn, "symbols:dnse", "ZZGATEDEM").await,
        "a view must not add its symbol to the catalog"
    );
    let member = demand_member(Tf::M1, "ZZGATEDEM");
    let demand: Option<f64> = conn.zscore(DEMAND_KEY, &member).await.unwrap();
    assert!(demand.is_some(), "the demand write itself stays");
    let _: Result<i64, _> = conn.zrem(DEMAND_KEY, &member).await;
    let _: Result<i64, _> = conn.zrem("symbols:access:dnse", "ZZGATEDEM").await;
}

/// AC-1 at live size, on the running dev hub: every ticker its search bar offers is Listed in
/// the dev catalog. Ignored by default: it needs the dev hub (`LIVE_HUB_URL`, default
/// `http://127.0.0.1:8770`) and reads the dev catalog in database 0 (read only).
#[tokio::test]
#[ignore]
async fn live_catalog_all_listed() {
    let base = std::env::var("REDIS_TEST_URL").expect("REDIS_TEST_URL names the dev Redis");
    let hub = std::env::var("LIVE_HUB_URL").unwrap_or_else(|_| "http://127.0.0.1:8770".to_string());
    let layer = RedisBars::connect(&format!("{base}/0"))
        .await
        .expect("connect");
    let tickers = offered(&hub).await;
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    let mut refused = Vec::new();
    for (source, ticker) in &tickers {
        *counts.entry(source.clone()).or_default() += 1;
        if check(Some(&layer), source, ticker).await != Listing::Listed {
            refused.push(format!("{source} {ticker}"));
        }
    }
    println!(
        "catalog gate, live catalog: {} offered tickers, per source {counts:?}, {} refused",
        tickers.len(),
        refused.len()
    );
    assert!(
        tickers.len() > 6_000,
        "the live catalog was not read: {} tickers",
        tickers.len()
    );
    assert!(
        refused.is_empty(),
        "the gate refuses live tickers the search bar offers: {}",
        refused
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    );
}
