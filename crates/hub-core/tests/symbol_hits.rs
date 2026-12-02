//! Each view stamps the symbol with the unix time of its last access (symbols:access:{source}).
//! Needs REDIS_TEST_URL; without it the case returns early.
use hub_core::market::redis_bars::RedisBars;
use hub_types::market::Tf;
use redis::AsyncCommands;

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64()
}

#[tokio::test]
async fn a_view_stamps_the_last_access_time() {
    let Some(url) = std::env::var("REDIS_TEST_URL").ok().filter(|s| !s.is_empty()) else {
        return;
    };
    let layer = RedisBars::connect(&url).await.expect("connect");
    let mut conn = layer.conn.clone();
    let symbol = "ZZACCESSTS";
    let _: Result<i64, _> = conn.zrem("symbols:access:biquote", symbol).await;
    let before = now().floor();
    layer.touch_demand("biquote", Tf::M1, symbol).await;
    let after = now().ceil();
    let score: f64 = conn.zscore("symbols:access:biquote", symbol).await.expect("zscore");
    let _: Result<i64, _> = conn.zrem("symbols:access:biquote", symbol).await;
    assert!(score >= before && score <= after, "score {score} not in [{before}, {after}]");
}
