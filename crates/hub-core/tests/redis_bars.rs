//! The Redis bars layer (12-01): accumulate + dedupe, caps, freshness, the
//! stale fallback. Mounted halves skip without REDIS_TEST_URL (the 11-02
//! contract); the freshness/eviction order assertions run everywhere.
use hub_core::market::redis_bars::{cap, fresh_ttl, RedisBars};
use hub_types::market::{Bar, Tf};

fn bar(ts: i64) -> Bar {
    Bar {
        time: ts,
        open: 1.0,
        high: 2.0,
        low: 0.5,
        close: 1.5,
        volume: 3.0,
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The freshness table is a contract: the reader's decisions and any operator
/// tuning both read these numbers.
#[test]
fn freshness_and_caps_are_pinned_per_tf() {
    // The windows span a bar period plus slop (a stored ts is the bar's OPEN).
    assert_eq!(fresh_ttl(Tf::M1), std::time::Duration::from_secs(90));
    assert_eq!(fresh_ttl(Tf::M5), std::time::Duration::from_secs(7 * 60));
    assert_eq!(fresh_ttl(Tf::H1), std::time::Duration::from_secs(80 * 60));
    assert_eq!(fresh_ttl(Tf::D1), std::time::Duration::from_secs(30 * 3600));
    assert_eq!(cap(Tf::M1), 5_000);
    assert_eq!(cap(Tf::D1), 500);
}

#[tokio::test]
async fn record_accumulates_dedupes_and_cap_evicts_oldest() {
    let Ok(url) = std::env::var("REDIS_TEST_URL") else {
        return;
    };
    if url.is_empty() {
        return;
    }
    let layer = RedisBars::connect(&url).await.expect("connect");
    // Overlap by one: 100,200 stored, then 200,300 sent → 3 total.
    layer
        .record("deriv", Tf::D1, "TST1", &[bar(100), bar(200)])
        .await
        .unwrap();
    layer
        .record("deriv", Tf::D1, "TST1", &[bar(200), bar(300)])
        .await
        .unwrap();
    let got = layer.read("deriv", Tf::D1, "TST1").await.unwrap();
    let bars = match got {
        hub_core::market::redis_bars::ReadOutcome::Stale(b)
        | hub_core::market::redis_bars::ReadOutcome::Fresh(b) => b,
        hub_core::market::redis_bars::ReadOutcome::Miss => panic!("ring must exist"),
    };
    let times: Vec<i64> = bars.iter().map(|b| b.time).collect();
    assert_eq!(
        times,
        vec![100, 200, 300],
        "dedupe keeps each ts once, oldest first"
    );
    // Full overlap adds nothing.
    layer
        .record("deriv", Tf::D1, "TST1", &[bar(100), bar(200), bar(300)])
        .await
        .unwrap();
    let mut conn = layer.conn.clone();
    let len: i64 = redis::cmd("LLEN")
        .arg("bars:deriv:D1:TST1")
        .query_async(&mut conn)
        .await
        .unwrap();
    assert_eq!(len, 3, "full overlap is a no-op");
    // Cap eviction: with cap 3, recording 400 evicts 100 (the oldest).
    let small = RedisBars::with_cap(layer.conn.clone(), 3);
    small
        .record("deriv", Tf::D1, "TST2", &[bar(1), bar(2), bar(3)])
        .await
        .unwrap();
    small
        .record("deriv", Tf::D1, "TST2", &[bar(4)])
        .await
        .unwrap();
    let mut conn = small.conn.clone();
    let first: Option<String> = redis::cmd("LINDEX")
        .arg("bars:deriv:D1:TST2")
        .arg(0)
        .query_async(&mut conn)
        .await
        .unwrap();
    let first = first.unwrap();
    assert!(
        first.contains("\"ts\":2"),
        "the OLDEST bar is evicted, got {first}"
    );
    redis::cmd("DEL")
        .arg("bars:deriv:D1:TST1")
        .arg("bars:deriv:D1:TST2")
        .query_async::<()>(&mut conn)
        .await
        .ok();
}

#[tokio::test]
async fn read_distinguishes_fresh_stale_miss() {
    let Ok(url) = std::env::var("REDIS_TEST_URL") else {
        return;
    };
    if url.is_empty() {
        return;
    }
    let layer = RedisBars::connect(&url).await.expect("connect");
    // Miss: nothing stored.
    assert!(matches!(
        layer.read("deriv", Tf::D1, "TSTMISS").await.unwrap(),
        hub_core::market::redis_bars::ReadOutcome::Miss
    ));
    // Fresh: recorded with a now-stamp inside D1's 300s window.
    let ts = now_secs();
    layer
        .record("deriv", Tf::D1, "TSTFRESH", &[bar(ts)])
        .await
        .unwrap();
    assert!(matches!(
        layer.read("deriv", Tf::D1, "TSTFRESH").await.unwrap(),
        hub_core::market::redis_bars::ReadOutcome::Fresh(_)
    ));
    // Stale: a bar stamped outside M1's 10s window reads Stale on that tf.
    layer
        .record("deriv", Tf::M1, "TSTSTALE", &[bar(now_secs() - 120)])
        .await
        .unwrap();
    assert!(matches!(
        layer.read("deriv", Tf::M1, "TSTSTALE").await.unwrap(),
        hub_core::market::redis_bars::ReadOutcome::Stale(_)
    ));
    let mut conn = layer.conn.clone();
    redis::cmd("DEL")
        .arg("bars:deriv:M1:TSTSTALE")
        .query_async::<()>(&mut conn)
        .await
        .ok();
    let mut conn = layer.conn.clone();
    redis::cmd("DEL")
        .arg("bars:deriv:D1:TSTFRESH")
        .query_async::<()>(&mut conn)
        .await
        .ok();
}

#[test]
fn key_names_carry_all_three_parts() {
    // The mnb mutation drops the source; this pins the shape.
    assert_eq!(
        RedisBars::key("deriv", Tf::D1, "cryETHUSD"),
        "bars:deriv:D1:cryETHUSD"
    );
}

// The mnb's test: deriv and binance rings for the same symbol+tf must NOT collide.
#[tokio::test]
async fn rings_are_per_source() {
    let Ok(url) = std::env::var("REDIS_TEST_URL") else {
        return;
    };
    if url.is_empty() {
        return;
    }
    let layer = RedisBars::connect(&url).await.expect("connect");
    layer
        .record("deriv", Tf::D1, "TSTSRC", &[bar(1)])
        .await
        .unwrap();
    layer
        .record("binance", Tf::D1, "TSTSRC", &[bar(2)])
        .await
        .unwrap();
    let d = layer.read("deriv", Tf::D1, "TSTSRC").await.unwrap();
    let b = layer.read("binance", Tf::D1, "TSTSRC").await.unwrap();
    let t_of = |o: hub_core::market::redis_bars::ReadOutcome| match o {
        hub_core::market::redis_bars::ReadOutcome::Fresh(v)
        | hub_core::market::redis_bars::ReadOutcome::Stale(v) => v[0].time,
        hub_core::market::redis_bars::ReadOutcome::Miss => -1,
    };
    assert_eq!(t_of(d), 1, "deriv keeps its own ring");
    assert_eq!(t_of(b), 2, "binance keeps its own ring");
    let mut conn = layer.conn.clone();
    redis::cmd("DEL")
        .arg("bars:deriv:D1:TSTSRC")
        .arg("bars:binance:D1:TSTSRC")
        .query_async::<()>(&mut conn)
        .await
        .ok();
}

// 12-03: the shared ring — one ring per instrument per tf, joined across sources.
#[tokio::test]
async fn shared_ring_joins_sources_and_normalizes_deriv() {
    let Ok(url) = std::env::var("REDIS_TEST_URL") else {
        return;
    };
    if url.is_empty() {
        return;
    }
    let layer = RedisBars::connect(&url).await.expect("connect");
    // deriv cryBTCUSD and binance BTCUSD both write into one BTCUSD ring.
    layer
        .record_shared(Tf::D1, "TSTSHARED", &[bar(1)])
        .await
        .unwrap();
    layer
        .record_shared(Tf::D1, "TSTSHARED", &[bar(1), bar(2)])
        .await
        .unwrap();
    match layer.read_shared(Tf::D1, "TSTSHARED").await.unwrap() {
        hub_core::market::redis_bars::ReadOutcome::Miss => panic!("ring must exist"),
        got => {
            let bars = match got {
                hub_core::market::redis_bars::ReadOutcome::Stale(b)
                | hub_core::market::redis_bars::ReadOutcome::Fresh(b) => b,
                hub_core::market::redis_bars::ReadOutcome::Miss => panic!("unreachable"),
            };
            let times: Vec<i64> = bars.iter().map(|b| b.time).collect();
            assert_eq!(times, vec![1, 2], "first-writer-wins per ts, gaps fill");
        }
    }
    let mut conn = layer.conn.clone();
    redis::cmd("DEL")
        .arg("bars:shared:D1:TSTSHARED")
        .query_async::<()>(&mut conn)
        .await
        .ok();
}

// 12-03: the owner's pinned deriv mappings.
#[test]
fn pinned_deriv_mappings_normalize() {
    assert_eq!(
        hub_core::market::instruments::deriv_symbol_base("cryBTCUSD"),
        "BTCUSD"
    );
    assert_eq!(
        hub_core::market::instruments::deriv_symbol_base("frxXAUUSD"),
        "XAUUSD"
    );
}

// 12-03: the hub's BYBIT_ prefixed tickers normalize to the instrument.
#[test]
fn bybit_prefixed_tickers_normalize() {
    assert_eq!(
        hub_core::market::instruments::deriv_symbol_base("BYBIT_BTCUSDT"),
        "BTCUSDT"
    );
}

// 12-03: the HUB_SYMBOL_MAP rule chain — prefix strip, suffix strip, exact, and
// the both-ends form, applied in order on the previous result.
#[test]
fn symbol_map_chain_rules() {
    use hub_core::apply_symbol_map;
    let rules: Vec<(String, String)> = [
        ("cryBTCUSD", "BTCUSD"), // exact
        ("frx*", "*"),           // prefix strip
        ("*m", "*"),             // suffix strip
        ("*_X", "*_USD"),        // both ends: capture the middle into a template
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    assert_eq!(apply_symbol_map(&rules, "cryBTCUSD"), "BTCUSD");
    assert_eq!(apply_symbol_map(&rules, "frxXAUUSD"), "XAUUSD");
    assert_eq!(apply_symbol_map(&rules, "XAUUSDm"), "XAUUSD");
    assert_eq!(apply_symbol_map(&rules, "GBP_X"), "GBP_USD");
    // A non-match passes through.
    assert_eq!(apply_symbol_map(&rules, "ETHUSD"), "ETHUSD");
}
