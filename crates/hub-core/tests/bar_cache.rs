//! 15-18: the sorted-set bar store. A head load fills `bars:shared:{tf}:{sym}` and the fresh
//! marker; a hit makes no origin call; once the marker is gone the origin is asked only for the
//! bars since the newest stored bar and the forming bar is replaced; zoom-out pages are served
//! from the stored run or fetched and merged. Requires REDIS_TEST_URL (scratch Redis,
//! `mise exec -- redis-server --port 16380`); without it each case returns early.
mod common;

use futures_util::future::BoxFuture;
use hub_core::config::Config;
use hub_core::market::bar_cache::{self, BarCache, Mode};
use hub_core::market::origin::{OriginFetch, OriginRequest};
use hub_core::sources::Endpoints;
use hub_core::AppState;
use hub_types::market::{Bar, Tf};
use redis::AsyncCommands;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// The open time of the bar forming now.
fn aligned(tf: Tf) -> i64 {
    let n = now_s();
    n - n.rem_euclid(tf.secs())
}

/// A scripted origin. Full window: 3 bars ending at the forming bar. `since`: every bar from
/// `since` to the forming bar. `to`: 3 bars ending at the bar open at or before `to`. Each close
/// is the ticker's byte sum plus `bump`, so two symbols never answer the same bars and a refetch
/// can be told apart.
#[derive(Default)]
struct Fake {
    calls: AtomicUsize,
    per_wire: Mutex<HashMap<String, usize>>,
    sinces: Mutex<Vec<Option<i64>>>,
    tos: Mutex<Vec<Option<i64>>>,
    returned: AtomicUsize,
    bump: AtomicUsize,
    delay_ms: u64,
    fail: AtomicBool,
}

fn mark(ticker: &str) -> f64 {
    ticker.bytes().fold(0.0, |a, b| a + b as f64)
}

fn bar(t: i64, c: f64) -> Bar {
    Bar { time: t, open: c, high: c, low: c, close: c, volume: 1.0 }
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
            self.sinces.lock().unwrap().push(r.since);
            self.tos.lock().unwrap().push(r.to_ms);
            if self.delay_ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(self.delay_ms)).await;
            }
            if self.fail.load(Ordering::SeqCst) {
                return Err("fake origin down: http 503".to_string());
            }
            let s = r.tf.secs();
            let c = mark(&r.ticker) + self.bump.load(Ordering::SeqCst) as f64;
            let (from, to) = match (r.to_ms, r.since) {
                (Some(ms), _) => {
                    let end = (ms / 1000) - (ms / 1000).rem_euclid(s);
                    (end - 2 * s, end)
                }
                (None, Some(t)) => (t, aligned(r.tf)),
                (None, None) => (aligned(r.tf) - 2 * s, aligned(r.tf)),
            };
            let bars: Vec<Bar> = (0..)
                .map(|i| from + i * s)
                .take_while(|t| *t <= to)
                .map(|t| bar(t, c))
                .collect();
            self.returned.store(bars.len(), Ordering::SeqCst);
            Ok(bars)
        })
    }
}

struct Harness {
    port: u16,
    fake: Arc<Fake>,
    conn: redis::aio::ConnectionManager,
}

async fn clear(conn: &mut redis::aio::ConnectionManager, syms: &[&str]) {
    for sym in syms {
        for tf in Tf::ALL {
            let _: Result<i64, _> = redis::cmd("DEL")
                .arg(bar_cache::key(tf, sym))
                .arg(bar_cache::fresh_key(tf, sym))
                .arg(bar_cache::span_key(tf, sym))
                .query_async(conn)
                .await;
        }
    }
}

async fn harness(fake: Fake, syms: &[&str]) -> Option<Harness> {
    let url = redis_url()?;
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url)
        .await
        .expect("connect");
    let mut conn = layer.conn.clone();
    clear(&mut conn, syms).await;
    // 16-02: the catalog gate refuses an unlisted symbol, so every wire this suite requests is
    // listed first (the dnse names as before; the other wires are the suite's fixed fixtures).
    common::seed_catalog(&mut conn, "dnse", syms).await;
    common::seed_catalog(&mut conn, "bybit", &["SOLUSDT", "ETHUSDT"]).await;
    common::seed_catalog(&mut conn, "deriv", &["R_100"]).await;
    common::seed_catalog(&mut conn, "fireant", &["ZZW5F", "FPT", "ZZC9"]).await;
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

async fn card(conn: &mut redis::aio::ConnectionManager, key: &str) -> i64 {
    redis::cmd("ZCARD").arg(key).query_async(conn).await.unwrap()
}

async fn lo(conn: &mut redis::aio::ConnectionManager, tf: Tf, sym: &str) -> Option<i64> {
    redis::cmd("HGET").arg(bar_cache::span_key(tf, sym)).arg("lo").query_async(conn).await.unwrap()
}

fn times(v: &Value) -> Vec<i64> {
    v.as_array().unwrap().iter().map(|b| b["time"].as_i64().unwrap()).collect()
}

#[tokio::test]
async fn ac1_head_miss_fills_a_sorted_set_with_scores_and_ttls() {
    let Some(mut h) = harness(Fake::default(), &["ZZC1"]).await else { return };
    let (s, b) = get(h.port, "/api/bars?source=dnse&symbol=ZZC1&tf=M1").await;
    assert_eq!(s, 200, "{b}");
    let key = bar_cache::key(Tf::M1, "ZZC1");
    let kind: String = redis::cmd("TYPE").arg(&key).query_async(&mut h.conn).await.unwrap();
    assert_eq!(kind, "zset");
    assert_eq!(card(&mut h.conn, &key).await, 3);
    let raw: Vec<(String, f64)> = redis::cmd("ZRANGE").arg(&key).arg(0).arg(-1).arg("WITHSCORES").query_async(&mut h.conn).await.unwrap();
    for (member, score) in &raw {
        assert_eq!(bar_cache::decode(member).unwrap().time as f64, *score, "{member}");
    }
    let t = ttl(&mut h.conn, &bar_cache::fresh_key(Tf::M1, "ZZC1")).await;
    assert!(t > 55 && t <= 60, "marker TTL {t}");
    for k in [key.clone(), bar_cache::span_key(Tf::M1, "ZZC1")] {
        let t = ttl(&mut h.conn, &k).await;
        assert!(t > bar_cache::IDLE_SECS - 5 && t <= bar_cache::IDLE_SECS, "{k} TTL {t}");
    }
    assert_eq!(lo(&mut h.conn, Tf::M1, "ZZC1").await, Some(times(&b)[0]));
}

#[tokio::test]
async fn ac1_marker_ttl_is_one_timeframe_for_every_tf() {
    let Some(mut h) = harness(Fake::default(), &["XAUUSD"]).await else { return };
    for tf in Tf::ALL {
        let (s, b) = get(h.port, &format!("/api/bars?source=biquote&symbol=XAUUSD&tf={}", tf.as_str())).await;
        assert_eq!(s, 200, "{b}");
        let secs = tf.secs();
        let t = ttl(&mut h.conn, &bar_cache::fresh_key(tf, "XAUUSD")).await;
        assert!(t > secs - 5 && t <= secs, "{} marker TTL {t}", tf.as_str());
    }
}

#[tokio::test]
async fn ac2_marker_present_is_a_hit_with_no_origin_call() {
    let Some(h) = harness(Fake::default(), &["ZZC2"]).await else { return };
    let path = "/api/bars?source=dnse&symbol=ZZC2&tf=M1";
    let (_, b1) = get(h.port, path).await;
    let (s, b2) = get(h.port, path).await;
    assert_eq!(s, 200);
    assert_eq!(b1, b2);
    let t = times(&b2);
    assert!(t.windows(2).all(|w| w[0] < w[1]), "ascending: {t:?}");
    let (_, b3) = get(h.port, &format!("{path}&limit=2")).await;
    assert_eq!(times(&b3), t[1..].to_vec(), "the newest `limit` bars");
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn ac3_marker_gone_fetches_since_the_newest_bar_and_replaces_the_forming_bar() {
    let Some(mut h) = harness(Fake::default(), &["ZZC3"]).await else { return };
    let path = "/api/bars?source=dnse&symbol=ZZC3&tf=M1";
    let (_, b1) = get(h.port, path).await;
    let first = times(&b1);
    let newest = *first.last().unwrap();
    let _: i64 = h.conn.del(bar_cache::fresh_key(Tf::M1, "ZZC3")).await.unwrap();
    h.fake.bump.store(100, Ordering::SeqCst);
    let (s, b2) = get(h.port, path).await;
    assert_eq!(s, 200, "{b2}");
    assert_eq!(h.fake.sinces.lock().unwrap().clone(), vec![None, Some(newest)], "the refresh asks since the newest stored bar");
    let key = bar_cache::key(Tf::M1, "ZZC3");
    let at: i64 = redis::cmd("ZCOUNT").arg(&key).arg(newest).arg(newest).query_async(&mut h.conn).await.unwrap();
    assert_eq!(at, 1, "one member per bar time");
    let base = mark("ZZC3");
    let served: HashMap<i64, f64> = b2.as_array().unwrap().iter().map(|b| (b["time"].as_i64().unwrap(), b["close"].as_f64().unwrap())).collect();
    assert_eq!(served[&newest], base + 100.0, "the forming bar is replaced");
    assert_eq!(served[&first[0]], base, "older bars stay as stored");
    let returned = h.fake.returned.load(Ordering::SeqCst) as i64;
    assert_eq!(card(&mut h.conn, &key).await, 2 + returned, "old bars kept, new bars appended");
    assert!(ttl(&mut h.conn, &bar_cache::fresh_key(Tf::M1, "ZZC3")).await > 55, "the marker is set again");
}

#[tokio::test]
async fn ac4_concurrent_refreshes_make_one_origin_call() {
    let fake = Fake { delay_ms: 200, ..Fake::default() };
    let Some(h) = harness(fake, &["ZZC4"]).await else { return };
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
async fn ac5_a_gap_over_the_window_refetches_in_full_and_replaces_the_run() {
    let Some(mut h) = harness(Fake::default(), &["ZZC5"]).await else { return };
    let cache = BarCache::new(h.conn.clone());
    let old = aligned(Tf::M1) - 2_000 * 60;
    cache.put(Tf::M1, "ZZC5", &[bar(old, 1.0), bar(old + 60, 1.0)]).await.unwrap();
    let _: i64 = h.conn.del(bar_cache::fresh_key(Tf::M1, "ZZC5")).await.unwrap();
    let (s, b) = get(h.port, "/api/bars?source=dnse&symbol=ZZC5&tf=M1").await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(h.fake.sinces.lock().unwrap().clone(), vec![None], "2,000 bars behind: the full window");
    assert_eq!(card(&mut h.conn, &bar_cache::key(Tf::M1, "ZZC5")).await, 3, "only the new run is kept");
    assert_eq!(lo(&mut h.conn, Tf::M1, "ZZC5").await, Some(times(&b)[0]));
}

#[tokio::test]
async fn ac5_every_wire_reaches_its_origin() {
    let Some(h) = harness(Fake::default(), &["ZZW5", "ZL", "SOLUSDT", "ZZW5F", "R_100", "XAUUSD"]).await else { return };
    let cases = [
        ("binance", "/api/bars?source=binance&symbol=SOLUSDT&tf=M15"),
        ("bybit", "/api/bars?source=bybit&symbol=SOLUSDT&tf=M30"),
        ("deriv", "/api/bars?source=deriv&symbol=R_100&tf=M1"),
        ("biquote", "/api/bars?source=biquote&symbol=XAUUSD&tf=H4"),
        ("dnse", "/api/bars?source=dnse&symbol=ZZW5&tf=H1"),
        ("fireant", "/api/bars?source=fireant&symbol=ZZW5F&tf=D1"),
    ];
    for (wire, path) in cases {
        let (s, b) = get(h.port, path).await;
        assert_eq!(s, 200, "{wire}: {b}");
        assert_eq!(h.fake.per_wire.lock().unwrap().get(wire).copied(), Some(1), "{wire}");
    }
}

#[tokio::test]
async fn ac5_refused_timeframes_never_call_the_origin() {
    let Some(h) = harness(Fake::default(), &["ZZR5"]).await else { return };
    for (path, needle) in [
        ("/api/bars?source=fireant&symbol=FPT&tf=M1", "daily bars only"),
        ("/api/bars?source=dnse&symbol=ZZR5&tf=H4", "no H4"),
    ] {
        let (s, b) = get(h.port, path).await;
        assert_eq!(s, 502, "{path}");
        assert!(b["error"].as_str().unwrap().contains(needle), "{path}: {b}");
    }
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ac6_zoom_out_pages_are_served_from_the_run_or_fetched_and_merged() {
    let entries = hub_core::feeds::biquote::BiquoteClient::symbol_entries();
    let bq_sym = entries[0]["name"].as_str().unwrap().to_string();
    assert_ne!(bq_sym, "XAUUSD", "ac1 owns XAUUSD");
    let Some(mut h) = harness(Fake::default(), &["ZZC6", bq_sym.as_str()]).await else { return };
    let base = "/api/bars?source=dnse&symbol=ZZC6&tf=M1&limit=3";
    let (_, head) = get(h.port, base).await;
    let t = times(&head);
    let key = bar_cache::key(Tf::M1, "ZZC6");

    // (a) inside the stored run: no origin call.
    let (s, a) = get(h.port, &format!("{base}&to={}", t[2] * 1000)).await;
    assert_eq!(s, 200);
    assert_eq!(times(&a), t);
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 1);

    // (b) the bar just before the run: one call with that `to`, merged, `lo` lowered.
    let to_b = (t[0] - 60) * 1000;
    let (s, b) = get(h.port, &format!("{base}&to={to_b}")).await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 2);
    assert_eq!(h.fake.tos.lock().unwrap().last().copied().flatten(), Some(to_b));
    assert_eq!(times(&b), vec![t[0] - 180, t[0] - 120, t[0] - 60]);
    assert_eq!(card(&mut h.conn, &key).await, 6);
    assert_eq!(lo(&mut h.conn, Tf::M1, "ZZC6").await, Some(t[0] - 180));
    let (_, again) = get(h.port, &format!("{base}&to={to_b}")).await;
    assert_eq!(again, b);
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), 2, "the merged page is now a hit");

    // (c) far below the run: served, not merged.
    let to_c = (t[0] - 3_600) * 1000;
    let (s, c) = get(h.port, &format!("{base}&to={to_c}")).await;
    assert_eq!(s, 200);
    assert_eq!(times(&c).len(), 3);
    assert_eq!(card(&mut h.conn, &key).await, 6, "a page that does not reach the run is not stored");
    assert_eq!(lo(&mut h.conn, Tf::M1, "ZZC6").await, Some(t[0] - 180));

    // (d) biquote has no `to`: the set answers, the origin is never asked.
    let bq = format!("/api/bars?source=biquote&symbol={bq_sym}&tf=M1");
    let (_, bq_head) = get(h.port, &bq).await;
    let calls = h.fake.calls.load(Ordering::SeqCst);
    let first = times(&bq_head)[0];
    let (s, d) = get(h.port, &format!("{bq}&to={}", (first - 600) * 1000)).await;
    assert_eq!((s, d.as_array().map(|v| v.len())), (200, Some(0)), "{d}");
    let (_, d2) = get(h.port, &format!("{bq}&to={}", first * 1000)).await;
    assert_eq!(times(&d2), vec![first]);
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), calls);

    // Bridges never touch the store or the origin.
    let (s, _) = get(h.port, "/api/bars?source=mt5&bridge=local&symbol=ZZC6&tf=M1").await;
    assert_ne!(s, 200, "no local bridge is configured in the test");
    assert_eq!(h.fake.calls.load(Ordering::SeqCst), calls);
}

#[tokio::test]
async fn ac7_a_failed_refresh_is_a_502_verbatim_and_keeps_the_set() {
    let Some(mut h) = harness(Fake::default(), &["ZZC7"]).await else { return };
    let path = "/api/bars?source=dnse&symbol=ZZC7&tf=M1";
    get(h.port, path).await;
    let key = bar_cache::key(Tf::M1, "ZZC7");
    let before: Vec<String> = h.conn.zrange(&key, 0, -1).await.unwrap();
    let _: i64 = h.conn.del(bar_cache::fresh_key(Tf::M1, "ZZC7")).await.unwrap();
    h.fake.fail.store(true, Ordering::SeqCst);
    let (s, b) = get(h.port, path).await;
    assert_eq!(s, 502);
    assert_eq!(b["error"], "fake origin down: http 503", "the cause must be verbatim");
    let after: Vec<String> = h.conn.zrange(&key, 0, -1).await.unwrap();
    assert_eq!(after, before, "a failed fetch writes nothing");
    let marker: bool = h.conn.exists(bar_cache::fresh_key(Tf::M1, "ZZC7")).await.unwrap();
    assert!(!marker, "no marker after a failure");
}

#[tokio::test]
async fn ac8_the_cap_keeps_the_newest_and_raises_lo() {
    let Some(url) = redis_url() else { return };
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url).await.expect("connect");
    let mut conn = layer.conn.clone();
    clear(&mut conn, &["ZZC8"]).await;
    let bars: Vec<Bar> = (1..=4).map(|i| bar(i * 60, 1.0)).collect();
    bar_cache::merge(&conn, Tf::M1, "ZZC8", &bars, Mode::Full, 5).await.unwrap();
    let more: Vec<Bar> = (4..=8).map(|i| bar(i * 60, 2.0)).collect();
    bar_cache::merge(&conn, Tf::M1, "ZZC8", &more, Mode::Since, 5).await.unwrap();
    let kept = bar_cache::tail(&conn, Tf::M1, "ZZC8", 100).await.unwrap();
    assert_eq!(kept.iter().map(|b| b.time).collect::<Vec<_>>(), vec![240, 300, 360, 420, 480]);
    assert_eq!(lo(&mut conn, Tf::M1, "ZZC8").await, Some(240));
    // A stream write keeps one member per time and never runs past the cap.
    layer.record_shared(Tf::M1, "ZZC8", &[bar(480, 3.0), bar(540, 3.0)]).await.unwrap();
    let kept = bar_cache::tail(&conn, Tf::M1, "ZZC8", 100).await.unwrap();
    assert_eq!(kept.len(), 6, "the layer's default cap is 20,000");
    assert_eq!(kept.iter().filter(|b| b.time == 480).count(), 1);
    assert_eq!(kept.iter().find(|b| b.time == 480).unwrap().close, 3.0);
}

#[tokio::test]
async fn ac8_status_counts_and_no_demand_writes() {
    let Some(mut h) = harness(Fake::default(), &["ZZS8"]).await else { return };
    let _: i64 = h.conn.zrem("demand:shared", "M1:ZZS8").await.unwrap();
    let path = "/api/bars?source=dnse&symbol=ZZS8&tf=M1";
    get(h.port, path).await;
    get(h.port, path).await;
    let (_, st) = get(h.port, "/api/status").await;
    assert_eq!(st["redis_bars"]["misses"], 1, "{st}");
    assert_eq!(st["redis_bars"]["hits"], 1, "{st}");
    assert_eq!(st["redis_bars"]["stale_served"], 0, "{st}");
    let score: Option<f64> = h.conn.zscore("demand:shared", "M1:ZZS8").await.unwrap();
    assert!(score.is_none(), "a view must not write demand");
}

#[tokio::test]
async fn ac9_one_normalized_symbol_one_set_distinct_symbols_never_share() {
    let Some(h) = harness(Fake::default(), &["ZZC9", "ZZC9B", "ETHUSDT", "LTCUSDT"]).await else { return };
    let (s, a) = get(h.port, "/api/bars?source=dnse&symbol=ZZC9&tf=D1").await;
    assert_eq!(s, 200, "{a}");
    let (s, b) = get(h.port, "/api/bars?source=fireant&symbol=ZZC9&tf=D1").await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(a, b);
    assert_eq!(h.fake.per_wire.lock().unwrap().get("fireant").copied().unwrap_or(0), 0);
    let (_, e1) = get(h.port, "/api/bars?source=binance&symbol=ETHUSDT&tf=M1").await;
    let (_, e2) = get(h.port, "/api/bars?source=bybit&symbol=ETHUSDT&tf=M1").await;
    assert_eq!(e1, e2);
    assert_eq!(h.fake.per_wire.lock().unwrap().get("bybit").copied().unwrap_or(0), 0);
    let (_, l) = get(h.port, "/api/bars?source=binance&symbol=LTCUSDT&tf=M1").await;
    assert_ne!(l, e1, "two symbols must never share a set");
    let (_, c) = get(h.port, "/api/bars?source=dnse&symbol=ZZC9B&tf=D1").await;
    assert_ne!(c, a);
}
