//! 15-17: the Redis read-through bar cache. A hit makes no origin call, the key lives one
//! timeframe, one normalized symbol is one entry across brokers, concurrent misses make one call,
//! a failure stores nothing, zoom-out pages and bridges skip the cache. Requires REDIS_TEST_URL
//! (scratch Redis, `mise exec -- redis-server --port 16380`); without it each case returns early.
use futures_util::future::BoxFuture;
use hub_core::config::Config;
use hub_core::market::origin::{OriginFetch, OriginRequest};
use hub_core::sources::Endpoints;
use hub_core::AppState;
use hub_types::market::{Bar, Tf};
use redis::AsyncCommands;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn redis_url() -> Option<String> {
    let base = std::env::var("REDIS_TEST_URL").ok().filter(|s| !s.is_empty())?;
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

/// A counting origin. Each symbol answers bars whose close is the sum of its bytes, so two
/// symbols never return the same body.
#[derive(Default)]
struct Fake {
    calls: AtomicUsize,
    per_wire: Mutex<HashMap<String, usize>>,
    delay_ms: u64,
    fail: bool,
}

fn mark(ticker: &str) -> f64 {
    ticker.bytes().fold(0.0, |a, b| a + b as f64)
}

impl OriginFetch for Fake {
    fn fetch<'a>(
        &'a self,
        _st: &'a AppState,
        r: &'a OriginRequest,
    ) -> BoxFuture<'a, Result<Vec<Bar>, String>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self.per_wire.lock().unwrap().entry(r.wire.clone()).or_default() += 1;
            if self.delay_ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(self.delay_ms)).await;
            }
            if self.fail {
                return Err("fake origin down: http 503".to_string());
            }
            let c = mark(&r.ticker);
            Ok((0..3)
                .map(|i| Bar {
                    time: 1_700_000_000 + i * r.tf.secs(),
                    open: c,
                    high: c,
                    low: c,
                    close: c,
                    volume: 1.0,
                })
                .collect())
        })
    }
}

struct Harness {
    port: u16,
    fake: Arc<Fake>,
    conn: redis::aio::ConnectionManager,
}

async fn harness(fake: Fake, clear: &[&str]) -> Option<Harness> {
    let url = redis_url()?;
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url)
        .await
        .expect("connect");
    let mut conn = layer.conn.clone();
    for sym in clear {
        for tf in Tf::ALL {
            let _: Result<i64, _> = conn.del(format!("bars:v2:{}:{sym}", tf.as_str())).await;
        }
    }
    let mut cfg = Config::from_lookup(|_| None).unwrap();
    cfg.redis_url = Some(url);
    let biquote = hub_core::feeds::biquote::BiquoteClient::new("http://127.0.0.1:9");
    let mut state = AppState::build_with_biquote(cfg, endpoints(), Some(biquote), Some(layer));
    let fake = Arc::new(fake);
    state.origin = fake.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { hub_core::serve(listener, state).await.unwrap() });
    Some(Harness { port, fake, conn })
}

async fn get(port: u16, path: &str) -> (u16, Value) {
    let resp = reqwest::get(format!("http://127.0.0.1:{port}{path}")).await.unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap_or(Value::Null))
}

async fn ttl(conn: &mut redis::aio::ConnectionManager, key: &str) -> i64 {
    redis::cmd("TTL").arg(key).query_async(conn).await.unwrap()
}

#[tokio::test]
async fn ac1_second_load_is_a_hit_with_no_origin_call() {
    let Some(mut h) = harness(Fake::default(), &["ZZC1"]).await else { return };
    let _: i64 = h.conn.sadd("symbols:dnse", "ZZC1").await.unwrap();
    let path = "/api/bars?source=dnse&symbol=ZZC1&tf=M1";
    let (s1, b1) = get(h.port, path).await;
    let (s2, b2) = get(h.port, path).await;
    assert_eq!((s1, s2), (200, 200), "{b1} {b2}");
    assert_eq!(b1, b2);
    assert_eq!(b1.as_array().unwrap().len(), 3);
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 1);
    let kind: String = redis::cmd("TYPE").arg("bars:v2:M1:ZZC1").query_async(&mut h.conn).await.unwrap();
    assert_eq!(kind, "string");
}

#[tokio::test]
async fn ac2_ttl_is_one_timeframe_and_expiry_refetches() {
    let Some(mut h) = harness(Fake::default(), &["XAUUSD"]).await else { return };
    for (i, tf) in Tf::ALL.iter().enumerate() {
        let (s, b) = get(h.port, &format!("/api/bars?source=biquote&symbol=XAUUSD&tf={}", tf.as_str())).await;
        assert_eq!(s, 200, "{b}");
        let key = format!("bars:v2:{}:XAUUSD", tf.as_str());
        let t = ttl(&mut h.conn, &key).await;
        let secs = tf.secs();
        assert!(t > secs - 5 && t <= secs, "{key} TTL {t}, want ({}, {secs}]", secs - 5);
        assert_eq!(h.fake.calls.load(Ordering::SeqCst), i + 1);
    }
    let before = h.fake.calls.load(Ordering::SeqCst);
    let _: bool = redis::cmd("PEXPIRE").arg("bars:v2:M1:XAUUSD").arg(1).query_async(&mut h.conn).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let (s, _) = get(h.port, "/api/bars?source=biquote&symbol=XAUUSD&tf=M1").await;
    assert_eq!(s, 200);
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), before + 1, "an expired key must go to the origin");
}

#[tokio::test]
async fn ac3_one_normalized_symbol_one_entry_distinct_symbols_never_share() {
    let Some(h) = harness(Fake::default(), &["ZZC3", "ZZC3B", "ETHUSDT", "LTCUSDT"]).await else { return };
    let mut conn = h.conn.clone();
    let _: i64 = conn.sadd("symbols:dnse", "ZZC3").await.unwrap();
    // dnse fills D1, a fireant request for the same symbol inside the TTL is a hit.
    let (s, a) = get(h.port, "/api/bars?source=dnse&symbol=ZZC3&tf=D1").await;
    assert_eq!(s, 200, "{a}");
    let (s, b) = get(h.port, "/api/bars?source=fireant&symbol=ZZC3&tf=D1").await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(a, b);
    assert_eq!(h.fake.per_wire.lock().unwrap().get("fireant").copied().unwrap_or(0), 0);
    // binance and bybit share ETHUSDT (cache_instrument names it the same).
    let (s, e1) = get(h.port, "/api/bars?source=binance&symbol=ETHUSDT&tf=M1").await;
    assert_eq!(s, 200, "{e1}");
    let (s, e2) = get(h.port, "/api/bars?source=bybit&symbol=ETHUSDT&tf=M1").await;
    assert_eq!(s, 200, "{e2}");
    assert_eq!(e1, e2);
    assert_eq!(h.fake.per_wire.lock().unwrap().get("bybit").copied().unwrap_or(0), 0);
    // A different symbol is its own entry with its own bars.
    let (s, l) = get(h.port, "/api/bars?source=binance&symbol=LTCUSDT&tf=M1").await;
    assert_eq!(s, 200);
    assert_ne!(l, e1, "two symbols must never share an entry");
    let _: i64 = conn.sadd("symbols:dnse", "ZZC3B").await.unwrap();
    let (_, c) = get(h.port, "/api/bars?source=dnse&symbol=ZZC3B&tf=D1").await;
    assert_ne!(c, a);
}

#[tokio::test]
async fn ac4_concurrent_misses_make_one_origin_call() {
    let fake = Fake { delay_ms: 200, ..Fake::default() };
    let Some(h) = harness(fake, &["ZZC4"]).await else { return };
    let mut conn = h.conn.clone();
    let _: i64 = conn.sadd("symbols:dnse", "ZZC4").await.unwrap();
    let port = h.port;
    let mut joins = Vec::new();
    for _ in 0..20 {
        joins.push(tokio::spawn(async move { get(port, "/api/bars?source=dnse&symbol=ZZC4&tf=M5").await }));
    }
    let mut bodies = Vec::new();
    for j in joins {
        let (s, b) = j.await.unwrap();
        assert_eq!(s, 200);
        bodies.push(b);
    }
    assert!(bodies.windows(2).all(|w| w[0] == w[1]));
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn ac5_every_wire_reaches_its_origin_and_failures_store_nothing() {
    let Some(h) = harness(Fake::default(), &["ZZC5", "ZL", "SOLUSDT", "ZZC5F", "R_100"]).await else { return };
    let mut conn = h.conn.clone();
    let _: i64 = conn.sadd("symbols:dnse", "ZZC5").await.unwrap();
    let cases = [
        ("binance", "/api/bars?source=binance&symbol=SOLUSDT&tf=M15"),
        ("bybit", "/api/bars?source=bybit&symbol=SOLUSDT&tf=M30"),
        ("deriv", "/api/bars?source=deriv&symbol=R_100&tf=M1"),
        ("biquote", "/api/bars?source=biquote&symbol=XAUUSD&tf=H4&to=1700000000000"),
        ("dnse", "/api/bars?source=dnse&symbol=ZZC5&tf=H1"),
        ("fireant", "/api/bars?source=fireant&symbol=ZZC5F&tf=D1"),
        ("mxv", "/api/bars?source=mxv&symbol=ZL&tf=D1"),
    ];
    for (wire, path) in cases {
        let (s, b) = get(h.port, path).await;
        assert_eq!(s, 200, "{wire}: {b}");
        assert_eq!(h.fake.per_wire.lock().unwrap().get(wire).copied(), Some(1), "{wire}");
    }

    let fail = Fake { fail: true, ..Fake::default() };
    let Some(mut f) = harness(fail, &["ZZC5X"]).await else { return };
    let _: i64 = f.conn.sadd("symbols:dnse", "ZZC5X").await.unwrap();
    let (s, b) = get(f.port, "/api/bars?source=dnse&symbol=ZZC5X&tf=M1").await;
    assert_eq!(s, 502);
    assert_eq!(b["error"], "fake origin down: http 503", "the cause must be verbatim");
    let exists: bool = f.conn.exists("bars:v2:M1:ZZC5X").await.unwrap();
    assert!(!exists, "a failed fetch must store nothing");
}

#[tokio::test]
async fn ac5_refused_timeframes_never_call_the_origin() {
    let Some(h) = harness(Fake::default(), &[]).await else { return };
    let mut conn = h.conn.clone();
    let _: i64 = conn.sadd("symbols:dnse", "ZZC5H").await.unwrap();
    for (path, needle) in [
        ("/api/bars?source=fireant&symbol=FPT&tf=M1", "daily bars only"),
        ("/api/bars?source=mxv&symbol=ZL&tf=H1", "daily bars only"),
        ("/api/bars?source=dnse&symbol=ZZC5H&tf=H4", "no H4"),
    ] {
        let (s, b) = get(h.port, path).await;
        assert_eq!(s, 502, "{path}");
        assert!(b["error"].as_str().unwrap().contains(needle), "{path}: {b}");
    }
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ac6_zoom_out_and_bridges_skip_the_cache() {
    let Some(mut h) = harness(Fake::default(), &["ZZC6"]).await else { return };
    let _: i64 = h.conn.sadd("symbols:dnse", "ZZC6").await.unwrap();
    let path = "/api/bars?source=dnse&symbol=ZZC6&tf=M1&to=1700000000000";
    get(h.port, path).await;
    get(h.port, path).await;
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 2, "a `to` page always goes to the origin");
    let exists: bool = h.conn.exists("bars:v2:M1:ZZC6").await.unwrap();
    assert!(!exists, "a `to` page stores nothing");
    let (s, _) = get(h.port, "/api/bars?source=mt5&bridge=local&symbol=ZZC6&tf=M1").await;
    assert_ne!(s, 200, "no local bridge is configured in the test");
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 2, "the bridge path never calls the bar origin");
}

#[tokio::test]
async fn ac8_status_counts_and_no_demand_writes() {
    let Some(mut h) = harness(Fake::default(), &["ZZC8"]).await else { return };
    let _: i64 = h.conn.sadd("symbols:dnse", "ZZC8").await.unwrap();
    let _: i64 = h.conn.zrem("demand:shared", "M1:ZZC8").await.unwrap();
    let path = "/api/bars?source=dnse&symbol=ZZC8&tf=M1";
    get(h.port, path).await;
    get(h.port, path).await;
    let (_, st) = get(h.port, "/api/status").await;
    assert_eq!(st["redis_bars"]["misses"], 1, "{st}");
    assert_eq!(st["redis_bars"]["hits"], 1, "{st}");
    assert_eq!(st["redis_bars"]["stale_served"], 0, "{st}");
    let score: Option<f64> = h.conn.zscore("demand:shared", "M1:ZZC8").await.unwrap();
    assert!(score.is_none(), "a view must not write demand any more");
}
