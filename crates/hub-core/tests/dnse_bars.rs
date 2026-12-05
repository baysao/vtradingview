//! DNSE bars (15-17): a symbol outside `symbols:dnse` is refused before any origin call; a known
//! symbol reads the bar cache and, on a miss, the origin (never the old sync ring). Requires REDIS_TEST_URL; without it the case returns early.
mod common;

use hub_core::config::Config;
use hub_core::sources::Endpoints;
use hub_core::AppState;
use hub_types::market::{Bar, Tf};
use redis::AsyncCommands;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The test origin: one sentinel bar, and a call count.
struct Sentinel(Arc<AtomicUsize>);

impl hub_core::market::origin::OriginFetch for Sentinel {
    fn fetch<'a>(
        &'a self,
        _st: &'a AppState,
        _r: &'a hub_core::market::origin::OriginRequest,
    ) -> futures_util::future::BoxFuture<'a, Result<Vec<Bar>, String>> {
        Box::pin(async move {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(vec![Bar { time: 1_700_000_000, open: SENTINEL, high: SENTINEL, low: SENTINEL, close: SENTINEL, volume: 1.0 }])
        })
    }
}

const SENTINEL: f64 = 123456.5;

fn redis_url() -> Option<String> {
    let base = std::env::var("REDIS_TEST_URL").ok().filter(|s| !s.is_empty())?;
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
async fn dnse_bars_come_only_from_the_shared_ring() {
    let Some(url) = redis_url() else {
        return;
    };
    let layer = hub_core::market::redis_bars::RedisBars::connect(&url)
        .await
        .expect("connect");
    let mut conn = layer.conn.clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let symbol = "ZZTESTDNSE";
    common::seed_catalog(&mut conn, "dnse", &[symbol]).await;
    let _: Result<i64, _> = conn.del("bars:shared:M1:ZZTESTDNSE").await;
    let _: Result<i64, _> = conn.del("bars:fresh:M1:ZZTESTDNSE").await;
    let _: Result<i64, _> = conn.del("bars:span:M1:ZZTESTDNSE").await;

    let mut cfg = Config::from_lookup(|_| None).unwrap();
    cfg.http_port = 8774;
    cfg.redis_url = Some(url.clone());
    let mut state = AppState::build_with_biquote(cfg, endpoints(), None, Some(layer));
    let calls = Arc::new(AtomicUsize::new(0));
    state.origin = Arc::new(Sentinel(calls.clone()));
    let port = spawn(state).await;
    let get = |sym: &str| {
        format!("http://127.0.0.1:{port}/api/bars?source=dnse&symbol={sym}&tf=M1")
    };

    // A symbol outside the synced set is refused before any origin call.
    let resp = reqwest::get(get("ZZNOTDNSE")).await.unwrap();
    assert_eq!(resp.status(), 404);
    assert!(resp.text().await.unwrap().contains("unknown dnse symbol"));
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // 15-18: a stored closed bar without a fresh marker: the origin is asked since that bar and
    // its answer is merged and served.
    let layer2 = hub_core::market::redis_bars::RedisBars::connect(&url).await.expect("connect");
    layer2
        .record_shared_closed(
            Tf::M1,
            symbol,
            &[Bar { time: now - 60, open: 1.0, high: 1.0, low: 1.0, close: 1.0, volume: 1.0 }],
        )
        .await
        .unwrap();
    let resp = reqwest::get(get(symbol)).await.unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("123456.5"), "the origin did not answer: {body}");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let _: Result<i64, _> = conn.del("symbols:relation").await;

    // The listing carries the DNSE symbol with its source.
    let listing = reqwest::get(format!("http://127.0.0.1:{port}/api/symbols"))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(listing.contains("ZZTESTDNSE") && listing.contains("\"source\":\"dnse\""), "listing: {listing}");

    // The search bar's list carries the DNSE broker and symbol too.
    let instruments = reqwest::get(format!("http://127.0.0.1:{port}/api/instruments"))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(instruments.contains("ZZTESTDNSE") && instruments.contains("\"dnse\""), "instruments: {instruments}");

    let _: Result<i64, _> = conn.srem("symbols:dnse", symbol).await;
    let _: Result<i64, _> = conn.del("bars:shared:M1:ZZTESTDNSE").await;
    let _: Result<i64, _> = conn.del("bars:fresh:M1:ZZTESTDNSE").await;
    let _: Result<i64, _> = conn.del("bars:span:M1:ZZTESTDNSE").await;
}
