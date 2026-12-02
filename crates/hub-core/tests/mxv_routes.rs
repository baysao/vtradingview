//! 11-02: the mxv source end to end — symbols merge, bars over Redis, ws Origin guard
//! (DEBT-060), the alias resolution, and the unmounted-source negatives.
//!
//! A live loopback Redis carries the fixtures when `REDIS_TEST_URL` is set (the dev box
//! runs one for sync-fireant); without it the Redis-dependent cases skip, and every
//! negative case (unmounted source, Origin guard, guard classes) still runs.

#[path = "common/hosted.rs"]
mod hosted;

use futures_util::{SinkExt, StreamExt};
use hub_core::config::Config;
use hub_core::sources::Endpoints;
use hub_core::AppState;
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

async fn get_json(port: u16, path: &str, origin: Option<&str>) -> (u16, Value) {
    let mut req = reqwest::Client::new().get(format!("http://127.0.0.1:{port}{path}"));
    if let Some(o) = origin {
        req = req.header("Origin", o);
    }
    let resp = req.send().await.unwrap();
    let status = resp.status().as_u16();
    let body = resp.json::<Value>().await.unwrap_or(Value::Null);
    (status, body)
}

fn redis_url() -> Option<String> {
    std::env::var("REDIS_TEST_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

async fn maybe_mxv() -> Option<hub_core::feeds::mxv::MxvSource> {
    match redis_url() {
        Some(url) => hub_core::feeds::mxv::MxvSource::connect(&url).await.ok(),
        None => None,
    }
}

/// Seeds one bar for ZL in the shared ring (aliases read through their base, so only the base key matters).
async fn seed(_st: &hub_core::feeds::mxv::MxvSource) {
    let candle = serde_json::json!({
        "ts": 1_764_374_400i64, // 2025-11-28 00:00 UTC
        "o": 55.1, "h": 56.2, "l": 54.9, "c": 55.8, "v": 1234,
    })
    .to_string();
    let client = redis::Client::open(redis_url().unwrap()).unwrap();
    let mut conn = client.get_connection_manager().await.unwrap();
    let _: () = redis::pipe()
        .cmd("DEL")
        .arg("bars:shared:D1:ZL")
        .ignore()
        .cmd("RPUSH")
        .arg("bars:shared:D1:ZL")
        .arg(&candle)
        .ignore()
        .query_async::<()>(&mut conn)
        .await
        .expect("seed redis");
}

#[tokio::test]
async fn symbols_merge_and_absence() {
    // Unmounted: no mxv symbols, 200 regardless.
    let st = AppState::build_with(cfg_on(0, None), endpoints());
    let port = spawn(st).await;
    let (status, body) = get_json(port, "/api/symbols", None).await;
    assert_eq!(status, 200);
    let tickers: Vec<String> = body["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e.get("ticker").and_then(|t| t.as_str()).map(String::from))
        .collect();
    assert!(
        !tickers.iter().any(|t| t == "ZL"),
        "mxv absent when REDIS_URL unset"
    );

    // Mounted (needs the loopback Redis): 57 mxv entries present.
    let Some(mxv) = maybe_mxv().await else {
        eprintln!("skipping mounted half (no REDIS_TEST_URL)");
        return;
    };
    seed(&mxv).await;
    let st = AppState::build_with_mxv(cfg_on(0, redis_url()), endpoints(), Some(mxv));
    let port = spawn(st).await;
    let (status, body) = get_json(port, "/api/symbols", None).await;
    assert_eq!(status, 200);
    let mxv_entries: Vec<&Value> = body["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e.get("source").and_then(|s| s.as_str()) == Some("mxv"))
        .collect();
    assert_eq!(mxv_entries.len(), 57, "57 mxv entries merged");
    // No ticker collides with the existing free-feed set.
    let all: Vec<String> = body["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e.get("ticker").and_then(|t| t.as_str()).map(String::from))
        .collect();
    let mut sorted = all.clone();
    sorted.sort();
    let n = sorted.len();
    sorted.dedup();
    assert_eq!(sorted.len(), n, "a ticker collides");
}

#[tokio::test]
async fn bars_over_redis_with_alias() {
    let Some(mxv) = maybe_mxv().await else {
        eprintln!("skipping (no REDIS_TEST_URL)");
        return;
    };
    seed(&mxv).await;
    let st = AppState::build_with_mxv(cfg_on(0, redis_url()), endpoints(), Some(mxv));
    let port = spawn(st).await;

    // The base code serves the ring.
    let (status, body) = get_json(port, "/api/bars?source=mxv&symbol=ZL&tf=D1", None).await;
    assert_eq!(status, 200, "bars status: {body}");
    let bars = body.as_array().expect("a bare JSON array");
    assert_eq!(bars.len(), 1);
    assert_eq!(bars[0]["close"], 55.8);
    assert_eq!(bars[0]["time"], 1_764_374_400i64);

    // MZL is an alias of ZL (sync-fireant mapping: ZL aliases ["ZLE", "MZL"]), so it serves the SAME
    // ring: the seeded ZL bar, byte for byte.
    let (status, body) = get_json(port, "/api/bars?source=mxv&symbol=MZL&tf=D1", None).await;
    assert_eq!(status, 200);
    let bars = body.as_array().expect("a bare JSON array");
    assert_eq!(bars.len(), 1, "the alias reads ZL's ring");
    assert_eq!(bars[0]["close"], 55.8);
    assert_eq!(bars[0]["time"], 1_764_374_400i64);

    // Unknown code: 502 with the exact text.
    let (status, body) = get_json(port, "/api/bars?source=mxv&symbol=NOPE&tf=D1", None).await;
    assert_eq!(status, 502);
    assert_eq!(body["error"], "unknown mxv code 'NOPE'");
}

#[tokio::test]
async fn ws_origin_guard_debt060() {
    // Hosted mode requires a matching Origin on the ws upgrade (DEBT-060). The harness
    // builds the hosted state over the in-memory Idp; the ws upgrade runs against a
    // loopback bind whose public origin is the harness's.
    use hosted::IdpKind;

    let Some(db) = hosted::db_common::TestDb::start(hosted::db_common::Engine::Pgsqlite).await
    else {
        eprintln!("skipping (no pgsqlite)");
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let origin = format!("http://127.0.0.1:{port}");
    let h = hosted::Harness::hosted(&db, &[], &origin, IdpKind::Memory).await;
    // Mount the harness's app on our port (the harness carries its own Router).
    let app = h.app.clone();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let url = format!("ws://127.0.0.1:{port}/ws");

    // Missing Origin: refused (403 before any session resolution).
    let missing = tokio_tungstenite::connect_async(&url).await;
    assert!(missing.is_err(), "missing Origin must refuse");

    // Mismatched Origin: refused.
    let mut req =
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(url.clone())
            .unwrap();
    req.headers_mut().insert(
        "Origin",
        axum::http::HeaderValue::from_static("https://evil.example"),
    );
    assert!(
        tokio_tungstenite::connect_async(req).await.is_err(),
        "mismatched Origin must refuse"
    );

    // The matching Origin (the served origin itself): the upgrade proceeds past the guard
    // (the permit/admit layer is the next authority, same as every local-mode socket).
    let mut req =
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(url)
            .unwrap();
    req.headers_mut().insert(
        "Origin",
        axum::http::HeaderValue::from_str(&origin).unwrap(),
    );
    let opened = tokio_tungstenite::connect_async(req).await;
    assert!(
        opened.is_ok(),
        "matching Origin must pass the guard: {opened:?}"
    );
    drop(opened);
}

#[tokio::test]
async fn ws_origin_local_mode_unaffected() {
    // Auth off: no Origin needed (loopback-only by construction, D-001).
    let st = AppState::build_with(cfg_on(0, None), endpoints());
    let port = spawn(st).await;
    let url = format!("ws://127.0.0.1:{port}/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    // A subscribe parses; the socket stays open (the fake upstream 404s, the error frame
    // is the feed's own business, not the Origin guard's).
    let _ = ws
        .send(Message::Text(r#"{"symbol":"BTCUSDT","tf":"M1"}"#.into()))
        .await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), ws.next()).await;
}

// ---- tiny helpers ----

/// Direct guard-class coverage (DEBT-060's two additions), no server needed.
#[test]
fn guard_classes_fec0_and_nat64() {
    use hub_core::bridges::guard::refused_reason;
    use std::net::IpAddr;
    let fec0: IpAddr = "fec0::1".parse().unwrap();
    assert_eq!(
        refused_reason(fec0, true),
        Some("site-local (fec0::/10) address")
    );
    // feff (not febf — that sits inside fe80::/10 link-local, checked earlier): the far
    // end of the mask fec0::/10's o[1]&0xC0==0xC0 covers.
    let feff: IpAddr = "feff::1".parse().unwrap();
    assert_eq!(
        refused_reason(feff, true),
        Some("site-local (fec0::/10) address")
    );
    // fd00:: stays unique-local (the existing class must not regress).
    let fd: IpAddr = "fd00::1".parse().unwrap();
    assert_eq!(refused_reason(fd, true), Some("unique-local address"));
    let nat: IpAddr = "64:ff9b::10.0.0.1".parse().unwrap();
    assert_eq!(
        refused_reason(nat, true),
        Some("NAT64 (64:ff9b::/96) address")
    );
}

/// 15-01 AC-1: every timeframe other than D1 is refused with the cause, on /api/bars.
#[tokio::test]
async fn non_d1_is_refused_with_the_cause() {
    let Some(mxv) = maybe_mxv().await else {
        eprintln!("skipping (no REDIS_TEST_URL)");
        return;
    };
    let st = AppState::build_with_mxv(cfg_on(0, redis_url()), endpoints(), Some(mxv));
    let port = spawn(st).await;
    for tf in ["M1", "M5", "M15", "M30", "H1", "H4"] {
        let (status, body) = get_json(
            port,
            &format!("/api/bars?source=mxv&symbol=ZL&tf={tf}"),
            None,
        )
        .await;
        assert_eq!(status, 502, "{tf} must be refused");
        assert_eq!(
            body["error"],
            format!("MXV has daily bars only; tf {tf} is not available")
        );
    }
}
