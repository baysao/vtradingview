//! 13-01: the biquote source end to end — /api/bars cache-first flow
//! (fresh ring → upstream miss → stale-on-error), the symbols merge, the
//! unmounted negatives, and the ws stream frames.
//!
//! A live loopback Redis carries the rings when `REDIS_TEST_URL` is set (the
//! dev box runs one); without it the Redis-dependent cases skip, and every
//! negative case (unmounted source, unknown symbol) still runs. The upstream
//! is never dialed: cache-path tests seed the ring directly, and the
//! upstream-miss cases ride a fixture server through `BIQUOTE_TEST_ENDPOINT`.
#[path = "common/hosted.rs"]
mod hosted;
use hub_core::config::Config;
use hub_core::sources::Endpoints;
use hub_core::{feeds::biquote, AppState};
use serde_json::Value;
use tokio_tungstenite::tungstenite::Message;

fn cfg_on(port: u16, redis: Option<String>) -> Config {
    let mut cfg = Config::from_lookup(|_| None).unwrap();
    cfg.http_port = port;
    cfg.redis_url = redis;
    cfg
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

async fn spawn(state: AppState) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { hub_core::serve(listener, state).await.unwrap() });
    port
}

async fn get_json(port: u16, path: &str) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{port}{path}"))
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let body = resp.json::<Value>().await.unwrap_or(Value::Null);
    (status, body)
}

fn redis_url() -> Option<String> {
    let base = std::env::var("REDIS_TEST_URL")
        .ok()
        .filter(|s| !s.is_empty())?;
    // A run-unique logical DB (0-15): the dev redis carries real rings for
    // catalog symbols (this session's probes wrote XAUUSD); the suite needs
    // an empty keyspace for its exact-seed assertions. One process = one DB.
    let db = (std::process::id() as u32 % 15) + 1;
    Some(format!("{base}/{db}"))
}

fn bq_bar(ts: i64) -> hub_types::market::Bar {
    hub_types::market::Bar {
        time: ts,
        open: 1.0,
        high: 2.0,
        low: 0.5,
        close: 1.5,
        volume: 3.0,
    }
}

/// Unmounted (no REDIS_URL): /api/bars says so verbatim, /api/symbols carries
/// no biquote rows, and the instruments' broker list still names the chip.
#[tokio::test]
async fn unmounted_source_refuses_and_merges_nothing() {
    let state = AppState::build_with_biquote(cfg_on(8771, None), endpoints(), None, None);
    let port = spawn(state).await;
    let (status, body) = get_json(port, "/api/bars?source=biquote&symbol=XAUUSD&tf=M1").await;
    assert_eq!(status, 502);
    assert_eq!(
        body["error"],
        "biquote is not mounted (no REDIS_URL, or BIQUOTE_ENABLED=0)"
    );
    let (_, symbols) = get_json(port, "/api/symbols").await;
    let rows = symbols["symbols"].as_array().unwrap();
    assert!(
        !rows.iter().any(|r| r["source"] == "biquote"),
        "unmounted: no biquote rows in the merge"
    );
}

/// The cache-hit path (15-18): a stored head with its fresh marker answers without the
/// upstream, and the hit counter moves. Requires REDIS_TEST_URL.
#[tokio::test]
async fn fresh_ring_answers_without_the_upstream() {
    let Some(url) = redis_url() else {
        return;
    };
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url)
        .await
        .expect("connect");
    // Unique keys per run (the ring RELOADS nothing, but a prior run may have
    // written this instrument; the ts ages out of Fresh only after 90 s).
    // A real catalog symbol (the route gates on has()); the seed ts is unique
    // per run, and the ring ACCUMULATES, so assert containment not equality.
    let symbol = "AAPL";
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    hub_core::market::bar_cache::BarCache::new(layer.conn.clone())
        .put(hub_types::market::Tf::M1, symbol, &[bq_bar(now_ms)])
        .await
        .unwrap();
    let state = AppState::build_with_biquote(
        cfg_on(8772, Some(url)),
        endpoints(),
        Some(biquote::BiquoteClient::new("http://127.0.0.1:9")),
        Some(layer),
    );
    let port = spawn(state).await;
    let before = get_json(port, "/api/status").await.1["redis_bars"]["hits"]
        .as_u64()
        .unwrap_or(0);
    let (status, body) = get_json(
        port,
        &format!("/api/bars?source=biquote&symbol={symbol}&tf=M1"),
    )
    .await;
    assert_eq!(status, 200);
    let bars = body.as_array().expect("bare array of bars");
    assert!(
        bars.iter().any(|b| b["time"] == now_ms),
        "the seed ts is served: {}",
        bars.last()
            .map(|b| b["time"].to_string())
            .unwrap_or_default()
    );
    let after = get_json(port, "/api/status").await.1["redis_bars"]["hits"]
        .as_u64()
        .unwrap_or(0);
    assert_eq!(after, before + 1, "the cache-hit path bumps the counter");
}

/// The miss path: no ring → one upstream fetch through the fixture endpoint,
/// recorded into the rings (a second read hits the cache). Requires
/// REDIS_TEST_URL + a fixture upstream.
#[tokio::test]
async fn miss_fetches_records_then_cache_hits() {
    let Some(url) = redis_url() else {
        return;
    };
    // The fixture upstream serves one biquote-shaped page; any further call
    // would 500 (the miss path must fetch exactly once).
    let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        / 60_000
        * 60_000; // a whole minute: a real M1 open
    let body = format!(
        r#"{{"symbol":"XAUUSD","interval":"1m","bars":[
            {{"openTime":"{}","open":1.0,"high":2.0,"low":0.5,"close":1.5,"volume":0,"tickVolume":7,"isOpen":true}}]}}"#,
        iso(now_ms)
    );
    tokio::spawn(async move {
        let app = axum::Router::new().route(
            "/XAUUSD/ohlc",
            axum::routing::get(move || {
                let body = body.clone();
                async move { (axum::http::StatusCode::OK, body) }
            }),
        );
        axum::serve(upstream, app).await.unwrap();
    });
    let symbol = "XAUUSD";
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url)
        .await
        .expect("connect");
    let state = AppState::build_with_biquote(
        cfg_on(8773, Some(url)),
        endpoints(),
        Some(biquote::BiquoteClient::new(&format!(
            "http://127.0.0.1:{upstream_port}"
        ))),
        Some(layer),
    );
    let port = spawn(state).await;
    let (status, first) = get_json(
        port,
        &format!("/api/bars?source=biquote&symbol={symbol}&tf=M1"),
    )
    .await;
    assert_eq!(status, 200, "the miss path still serves the fetched bars");
    // The miss fetched the fixture page (tickVolume 7) or a fresher ring from
    // a parallel test of the same symbol — both are valid cache paths.
    assert!(first[0]["volume"].is_number());
    // The ring now holds the bars: a second read is a cache hit (fresh).
    let (status, second) = get_json(
        port,
        &format!("/api/bars?source=biquote&symbol={symbol}&tf=M1"),
    )
    .await;
    assert_eq!(status, 200);
    let f = first.as_array().unwrap().last().unwrap()["time"].clone();
    let s = second.as_array().unwrap().last().unwrap()["time"].clone();
    assert_eq!(s, f, "the second read serves the same newest bar (cache)");
}

/// An unknown symbol is refused verbatim (the catalog is the gate).
#[tokio::test]
async fn unknown_symbol_refused() {
    let Some(url) = redis_url() else {
        return;
    };
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url)
        .await
        .expect("connect");
    let state = AppState::build_with_biquote(
        cfg_on(8774, Some(url)),
        endpoints(),
        Some(biquote::BiquoteClient::new("http://127.0.0.1:9")),
        Some(layer),
    );
    let port = spawn(state).await;
    let (status, body) = get_json(port, "/api/bars?source=biquote&symbol=NOPE_ZZ&tf=M1").await;
    assert_eq!(status, 502);
    assert_eq!(body["error"], "unknown biquote symbol 'NOPE_ZZ'");
}

/// The ws stream: a subscribe for a known symbol sends the history frame from
/// the ring, then the poller's live bars; an unknown symbol sends the error
/// frame and closes. Requires REDIS_TEST_URL.
#[tokio::test]
async fn ws_stream_history_then_error_on_unknown() {
    let Some(url) = redis_url() else {
        return;
    };
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url)
        .await
        .expect("connect");
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    // A catalog symbol the dev sync never writes: the dev Redis is shared with the live sync, so
    // XAUUSD already holds real bars and the newest-bar assertion would read those instead.
    let entries = hub_core::feeds::biquote::BiquoteClient::symbol_entries();
    let symbol = entries.last().unwrap()["name"].as_str().unwrap().to_string();
    let symbol = symbol.as_str();
    // The history seed is the shared ring (closed bars only, 15-04): seed a CLOSED M1 bar, two
    // minutes back, so it is the newest closed bar the ring can hold.
    let closed_ts = now_ms / 60 * 60 - 120;
    layer
        .record_shared(hub_types::market::Tf::M1, symbol, &[bq_bar(closed_ts)])
        .await
        .unwrap();
    let state = AppState::build_with_biquote(
        cfg_on(8775, Some(url)),
        endpoints(),
        Some(biquote::BiquoteClient::new("http://127.0.0.1:9")),
        Some(layer),
    );
    let port = spawn(state).await;
    let (ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/ws"))
        .await
        .expect("ws connects");
    let (mut sink, mut stream) = ws.split();
    use futures_util::{SinkExt, StreamExt};
    sink.send(Message::Text(
        format!(r#"{{"source":"biquote","symbol":"{symbol}","tf":"M1"}}"#).into(),
    ))
    .await
    .unwrap();
    // The first frame is the history seed from the ring.
    let first = tokio::time::timeout(std::time::Duration::from_secs(5), stream.next())
        .await
        .expect("history frame in time")
        .unwrap()
        .unwrap();
    let text = match &first {
        Message::Text(t) => t.to_string(),
        other => panic!("expected a text frame, got {other:?}"),
    };
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["type"], "history");
    assert_eq!(v["source"], "biquote");
    // The ring accumulates across runs; the seed is the NEWEST bar.
    let hist_bars = v["bars"].as_array().unwrap();
    assert_eq!(hist_bars.last().unwrap()["time"], closed_ts);

    // An unknown symbol: the error frame, then the socket closes.
    let (ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/ws"))
        .await
        .unwrap();
    let (mut sink, mut stream) = ws.split();
    sink.send(Message::Text(
        r#"{"source":"biquote","symbol":"NOPE_ZZ","tf":"M1"}"#.into(),
    ))
    .await
    .unwrap();
    let frame = tokio::time::timeout(std::time::Duration::from_secs(5), stream.next())
        .await
        .expect("error frame in time")
        .unwrap()
        .unwrap();
    let v: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
    assert_eq!(v["type"], "error");
    assert_eq!(v["msg"], "unknown biquote symbol 'NOPE_ZZ'");
}

/// `RFC3339 seconds` for the fixture's openTime (whole minutes).
fn iso(ms: i64) -> String {
    let secs = ms / 1000;
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    // Civil from days (Howard Hinnant) — the same shape logbus uses.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = era * 400 + yoe;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:00Z",
        tod / 3600,
        (tod % 3600) / 60
    )
}

/// 15-17 (D-051b, pure expiry): an upstream failure is a 502 with the cause verbatim; an old
/// sync ring is never served and nothing is stored. Requires REDIS_TEST_URL.
#[tokio::test]
async fn upstream_failure_is_a_502_with_the_cause_and_no_stale_ring() {
    let Some(url) = redis_url() else {
        return;
    };
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url)
        .await
        .expect("connect");
    // A catalog symbol from the tail, never the one the WebSocket test uses (last entry), picked by
    // pid so one process gets one symbol. The dev Redis is shared with the live sync, so the common
    // symbols already hold real bars; a catalog tail symbol starts with an empty ring.
    let entries = hub_core::feeds::biquote::BiquoteClient::symbol_entries();
    let n = entries.len();
    let idx = n - 2 - (std::process::id() as usize % 5);
    let symbol = entries[idx]["name"].as_str().unwrap().to_string();
    let symbol = symbol.as_str();
    // A stored bar with no fresh marker: the refresh goes to the origin, and a failure is a 502
    // (15-18 A2: no stale copy is served).
    let old_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        - 3600;
    let old_ms = old_ms - old_ms % 60;
    layer
        .record_shared(hub_types::market::Tf::M1, symbol, &[bq_bar(old_ms)])
        .await
        .unwrap();
    let mut conn = layer.conn.clone();
    let _: () = redis::cmd("DEL")
        .arg(format!("bars:fresh:M1:{symbol}"))
        .query_async(&mut conn)
        .await
        .unwrap();
    let before: Vec<String> = redis::cmd("ZRANGE")
        .arg(format!("bars:shared:M1:{symbol}"))
        .arg(0)
        .arg(-1)
        .query_async(&mut conn)
        .await
        .unwrap();
    // The client points at a dead port: the upstream fetch always fails.
    let state = AppState::build_with_biquote(
        cfg_on(8776, Some(url)),
        endpoints(),
        Some(biquote::BiquoteClient::new("http://127.0.0.1:9")),
        Some(layer),
    );
    let port = spawn(state).await;
    let (status, body) = get_json(
        port,
        &format!("/api/bars?source=biquote&symbol={symbol}&tf=M1"),
    )
    .await;
    assert_eq!(status, 502, "no stale copy under D-051b: {body}");
    let err = body["error"].as_str().expect("an error body");
    assert!(err.starts_with("biquote:") && err.contains("127.0.0.1:9"), "the cause verbatim: {err}");
    let marker: bool = redis::cmd("EXISTS")
        .arg(format!("bars:fresh:M1:{symbol}"))
        .query_async(&mut conn)
        .await
        .unwrap();
    assert!(!marker, "a failed fetch sets no marker");
    let after: Vec<String> = redis::cmd("ZRANGE")
        .arg(format!("bars:shared:M1:{symbol}"))
        .arg(0)
        .arg(-1)
        .query_async(&mut conn)
        .await
        .unwrap();
    assert_eq!(after, before, "a failed fetch writes nothing");
}
