//! Live half of the 15 demand round trip (DEBT-078, D-041): the sync reads the hub's member from
//! `demand:shared`, fetches it while the lease is fresh, and stops once it expires. Needs REDIS_TEST_URL.
use sync_binance::demand::{reconcile, DEMAND_KEY};

#[tokio::test]
async fn a_fresh_view_is_demanded_then_expires_after_the_lease() {
    let url = std::env::var("REDIS_TEST_URL").expect("REDIS_TEST_URL must be set for the live demand test");
    let client = redis::Client::open(url.as_str()).unwrap();
    let mut conn = redis::aio::ConnectionManager::new(client).await.unwrap();
    let member = "M1:ZZDEMANDRT";
    let want = ("M1".to_string(), "ZZDEMANDRT".to_string());
    let now: i64 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let _: i64 = redis::cmd("ZADD").arg(DEMAND_KEY).arg(now).arg(member).query_async(&mut conn).await.unwrap();

    let fresh = reconcile(&mut conn, now, 60).await.unwrap();
    assert!(fresh.contains(&want), "fresh view must be demanded: {fresh:?}");

    let later = reconcile(&mut conn, now + 61, 60).await.unwrap();
    assert!(!later.contains(&want), "expired view must not be demanded: {later:?}");

    let _: i64 = redis::cmd("ZREM").arg(DEMAND_KEY).arg(member).query_async(&mut conn).await.unwrap();
}
