//! 15-09: /api/bars reads the shared ring only. Per-source keys (`bars:deriv:*`) are no
//! longer written, so a per-source ring must never answer a request. This seeds a fresh
//! per-source ring with a distinctive close and an empty shared ring, then asserts that
//! the price never reaches the response. The upstream is unreachable on purpose, so the
//! only way the sentinel could appear is the retired per-source read.
//! Requires REDIS_TEST_URL; without it the case returns early.
mod common;

use hub_core::config::Config;
use hub_core::sources::Endpoints;
use hub_core::AppState;
use hub_types::market::{Bar, Tf};

const SENTINEL: f64 = 987654.5;

fn redis_url() -> Option<String> {
    let base = std::env::var("REDIS_TEST_URL")
        .ok()
        .filter(|s| !s.is_empty())?;
    let db = (std::process::id() as u32 % 15) + 1;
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

async fn spawn(state: AppState) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { hub_core::serve(listener, state).await.unwrap() });
    port
}

#[tokio::test]
async fn a_per_source_ring_never_answers_bars() {
    let Some(url) = redis_url() else {
        return;
    };
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url)
        .await
        .expect("connect");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let mut conn = layer.conn.clone();
    // 16-02: the catalog gate refuses an unlisted symbol, so the requested one is listed.
    common::seed_catalog(&mut conn, "deriv", &["frxXAUUSD"]).await;
    // Retired per-source key holds a fresh sentinel bar; the shared key is empty.
    redis::cmd("DEL")
        .arg("bars:shared:M30:XAUUSD")
        .query_async::<()>(&mut conn)
        .await
        .ok();
    layer
        .record(
            "deriv",
            Tf::M30,
            "frxXAUUSD",
            &[Bar {
                time: now - 1800,
                open: SENTINEL,
                high: SENTINEL,
                low: SENTINEL,
                close: SENTINEL,
                volume: 1.0,
            }],
        )
        .await
        .unwrap();

    let mut cfg = Config::from_lookup(|_| None).unwrap();
    cfg.http_port = 8773;
    cfg.redis_url = Some(url);
    let state = AppState::build_with_biquote(cfg, endpoints(), None, Some(layer));
    let port = spawn(state).await;
    let body = reqwest::get(format!(
        "http://127.0.0.1:{port}/api/bars?source=deriv&symbol=frxXAUUSD&tf=M30"
    ))
    .await
    .unwrap()
    .text()
    .await
    .unwrap();
    assert!(
        !body.contains("987654.5"),
        "the retired per-source ring answered /api/bars: {body}"
    );

    redis::cmd("DEL")
        .arg("bars:deriv:M30:frxXAUUSD")
        .query_async::<()>(&mut conn)
        .await
        .ok();
}
