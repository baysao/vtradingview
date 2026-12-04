//! The shared Redis sink accumulates and dedupes by ts. The ring ACCUMULATES: the sink must
//! not DEL; a re-write of already-stored days adds nothing, and only genuinely new candles
//! append. Runs against a loopback redis when REDIS_TEST_URL is set; otherwise each case
//! returns early (a skip, not a pass).

use sync_fireant::redis_sink::{Candle, RedisSink, Sink};

#[tokio::test]
async fn redis_sink_accumulates_and_dedupes_by_ts() {
    let Ok(url) = std::env::var("REDIS_TEST_URL") else {
        return;
    };
    if url.is_empty() {
        return;
    }
    let sink = RedisSink::connect(&url).await.expect("connect");
    let key = "bars:shared:D1:TESTACC";
    let candle = |ts: i64| Candle {
        ts,
        o: 1.0,
        h: 2.0,
        l: 0.5,
        c: 1.5,
        v: 3,
    };
    let mut conn = sink.conn.clone();
    redis::cmd("DEL")
        .arg(key)
        .query_async::<()>(&mut conn)
        .await
        .ok();
    sink.write_bars("TESTACC", &[candle(100), candle(200)])
        .await
        .expect("write 1");
    sink.write_bars("TESTACC", &[candle(200), candle(300)])
        .await
        .expect("write 2");
    let len: i64 = redis::cmd("LLEN")
        .arg(key)
        .query_async(&mut conn)
        .await
        .expect("llen");
    assert_eq!(
        len, 3,
        "dedupe: overlapping ts=200 stored once, ts=300 appended"
    );
    sink.write_bars("TESTACC", &[candle(100), candle(200), candle(300)])
        .await
        .expect("write 3");
    let len: i64 = redis::cmd("LLEN")
        .arg(key)
        .query_async(&mut conn)
        .await
        .expect("llen 2");
    assert_eq!(len, 3, "full overlap adds nothing");
    redis::cmd("DEL")
        .arg(key)
        .query_async::<()>(&mut conn)
        .await
        .ok();
}
