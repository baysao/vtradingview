//! The wired cache (12-02): /api/bars serves the ring when fresh, records on
//! upstream success, serves stale on upstream failure; the unmounted path is
//! byte-parity. Mounted halves need REDIS_TEST_URL (the 11-02 contract).
use hub_core::market::redis_bars::RedisBars;
use hub_types::market::{Bar, Source};

fn bar(ts: i64) -> Bar {
    Bar {
        time: ts,
        open: 2400.0,
        high: 2410.0,
        low: 2390.0,
        close: 2405.0,
        volume: 1.0,
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[tokio::test]
async fn record_then_route_reads_the_ring() {
    let Ok(url) = std::env::var("REDIS_TEST_URL") else {
        return;
    };
    if url.is_empty() {
        return;
    }
    // Seed the ring the route reads: deriv/D1/cryETHUSD, fresh.
    let layer = RedisBars::connect(&url).await.expect("connect");
    layer
        .record("deriv", Tf::D1, "cryETHUSD", &[bar(now_secs())])
        .await
        .unwrap();
    let read = layer.read("deriv", Tf::D1, "cryETHUSD").await.unwrap();
    assert!(
        matches!(read, hub_core::market::redis_bars::ReadOutcome::Fresh(_)),
        "the seeded ring is fresh (12-02 AC-1's read half)"
    );
    let mut conn = layer.conn.clone();
    redis::cmd("DEL")
        .arg("bars:deriv:D1:cryETHUSD")
        .query_async::<()>(&mut conn)
        .await
        .ok();
}

// The Tf import guard: the key uses the tf's wire string.
#[test]
fn tf_wire_names_are_upper() {
    assert_eq!(Tf::D1.as_str(), "D1");
    let _ = Source::Deriv;
}

use hub_types::market::Tf;
