//! Live half of the 15 demand round trip (DEBT-078, D-041): the hub's view write lands in
//! `demand:shared` under the member the sync reads. Needs REDIS_TEST_URL (fails loudly if unset).
use hub_core::market::redis_bars::{RedisBars, DEMAND_KEY};
use hub_types::market::Tf;

#[tokio::test]
async fn a_view_writes_the_member_and_score_the_sync_reads() {
    let url = std::env::var("REDIS_TEST_URL").expect("REDIS_TEST_URL must be set for the live demand test");
    let symbol = "ZZDEMANDRT";
    let bars = RedisBars::connect(&url).await.expect("connect");
    bars.touch_demand("binance", Tf::M1, symbol).await;

    let client = redis::Client::open(url.as_str()).unwrap();
    let mut conn = client.get_multiplexed_async_connection().await.unwrap();
    let member = format!("{}:{symbol}", Tf::M1.as_str());
    let score: Option<f64> = redis::cmd("ZSCORE").arg(DEMAND_KEY).arg(&member)
        .query_async(&mut conn).await.unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as f64;
    let score = score.expect("hub view must write the demand member");
    assert!((now - score).abs() < 30.0, "score {score} is not the view time {now}");
    let _: i64 = redis::cmd("ZREM").arg(DEMAND_KEY).arg(&member).query_async(&mut conn).await.unwrap();
}
