//! One cycle writes daily bars to the shared ring for each base code, and nothing else.
//! Aliases write no key (they resolve to their base on read). A failing chain reports one
//! error event and leaves previous Redis data untouched.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::NaiveDate;
use sync_fireant::fireant::{Bar, FireAnt, FireAntError, Quote};
use sync_fireant::mxv::mapping::CHAIN_TABLE;
use sync_fireant::mxv::poller::{ErrorSink, Poller};
use sync_fireant::mxv::redis_sink::{Candle, Sink};

type BarsFut = Pin<Box<dyn Future<Output = Result<Vec<Bar>, FireAntError>> + Send>>;
type QuoteFut = Pin<Box<dyn Future<Output = Result<Quote, FireAntError>> + Send>>;
type WriteFut = Pin<Box<dyn Future<Output = Result<(), redis::RedisError>> + Send>>;

/// A fake FireAnt: the first `fail_times` bars() calls error, then all succeed.
struct FakeFireAnt {
    fail_times: Arc<AtomicUsize>,
}

impl FireAnt for FakeFireAnt {
    fn bars(&self, _code: &str, _from: NaiveDate, _to: NaiveDate) -> BarsFut {
        let fail_times = Arc::new(AtomicUsize::new(self.fail_times.load(Ordering::SeqCst)));
        Box::pin(async move {
            if fail_times.load(Ordering::SeqCst) > 0 {
                fail_times.store(0, Ordering::SeqCst);
                return Err(FireAntError::Status(
                    reqwest::StatusCode::SERVICE_UNAVAILABLE,
                    "fake down".into(),
                ));
            }
            let date = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
            Ok(vec![Bar {
                date,
                open: 1.0,
                high: 2.0,
                low: 0.5,
                close: 1.5,
                volume: 10,
            }])
        })
    }

    fn quote(&self, _code: &str) -> QuoteFut {
        Box::pin(async {
            Ok(Quote {
                last: 1.5,
                ts: 1_764_288_000,
            })
        })
    }
}

/// A recording sink: every bar write lands here. There is no other write path to record.
#[derive(Default)]
struct FakeSink {
    bars: Arc<Mutex<Vec<(String, usize)>>>,
}

impl Sink for FakeSink {
    fn write_bars(&self, code: &str, candles: &[Candle]) -> WriteFut {
        let code = code.to_string();
        let n = candles.len();
        let bars = Arc::clone(&self.bars);
        Box::pin(async move {
            bars.lock().unwrap().push((code, n));
            Ok(())
        })
    }
}

#[derive(Default)]
struct FakeErrors(Mutex<Vec<(String, String)>>);

impl ErrorSink for FakeErrors {
    fn capture(&self, error: &FireAntError, context: &str) {
        self.0
            .lock()
            .unwrap()
            .push((context.to_string(), error.to_string()));
    }
}

#[tokio::test]
async fn one_cycle_writes_bars_for_each_base_code_only() {
    let sink = Arc::new(FakeSink::default());
    let poller = Poller {
        clients: vec![Arc::new(FakeFireAnt {
            fail_times: Arc::new(AtomicUsize::new(0)),
        })],
        sink: sink.clone(),
        errors: Arc::new(FakeErrors::default()),
    };
    let ok = poller.run_cycle().await;
    assert_eq!(ok, CHAIN_TABLE.len(), "every chain reports success");

    let written: Vec<String> = sink
        .bars
        .lock()
        .unwrap()
        .iter()
        .map(|(c, _)| c.clone())
        .collect();
    let base: Vec<String> = CHAIN_TABLE.iter().map(|c| c.code.to_string()).collect();
    assert_eq!(
        written.len(),
        base.len(),
        "one write per base code, no alias writes"
    );
    for code in &base {
        assert!(written.contains(code), "no bars for {code}");
    }
}

#[tokio::test]
async fn empty_bars_write_nothing_and_still_succeed() {
    struct EmptyFake;
    impl FireAnt for EmptyFake {
        fn bars(&self, _code: &str, _from: NaiveDate, _to: NaiveDate) -> BarsFut {
            Box::pin(async { Ok(vec![]) })
        }
        fn quote(&self, _code: &str) -> QuoteFut {
            Box::pin(async { Err(FireAntError::Parse("no bars".into())) })
        }
    }
    let sink = Arc::new(FakeSink::default());
    let poller = Poller {
        clients: vec![Arc::new(EmptyFake)],
        sink: sink.clone(),
        errors: Arc::new(FakeErrors::default()),
    };
    let ok = poller.run_cycle().await;
    assert_eq!(ok, CHAIN_TABLE.len(), "empty bars is not a failure");
    assert!(
        sink.bars.lock().unwrap().is_empty(),
        "no bars written when the source served none"
    );
}

#[tokio::test]
async fn failing_chain_captures_error_and_skips_writes() {
    let sink = Arc::new(FakeSink::default());
    let errors = Arc::new(FakeErrors::default());
    // Exactly ONE bars() call fails (chain 0, ZL); the rest succeed.
    struct OneFailFake {
        remaining: Arc<AtomicUsize>,
    }
    impl FireAnt for OneFailFake {
        fn bars(&self, _code: &str, _from: NaiveDate, _to: NaiveDate) -> BarsFut {
            let remaining = Arc::clone(&self.remaining);
            Box::pin(async move {
                if remaining.fetch_sub(1, Ordering::SeqCst) == 1 {
                    return Err(FireAntError::Status(
                        reqwest::StatusCode::SERVICE_UNAVAILABLE,
                        "fake down".into(),
                    ));
                }
                let date = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
                Ok(vec![Bar {
                    date,
                    open: 1.0,
                    high: 2.0,
                    low: 0.5,
                    close: 1.5,
                    volume: 10,
                }])
            })
        }
        fn quote(&self, _code: &str) -> QuoteFut {
            Box::pin(async { Ok(Quote { last: 1.5, ts: 0 }) })
        }
    }
    let poller = Poller {
        clients: vec![Arc::new(OneFailFake {
            remaining: Arc::new(AtomicUsize::new(1)),
        })],
        sink: sink.clone(),
        errors: errors.clone(),
    };
    let ok = poller.run_cycle().await;
    assert_eq!(
        ok,
        CHAIN_TABLE.len() - 1,
        "one chain failed, the rest succeeded"
    );

    let events = errors.0.lock().unwrap();
    assert_eq!(events.len(), 1, "exactly one error event captured");
    assert!(
        events[0].0.contains("chain=ZL"),
        "the event names the failing chain: {}",
        events[0].0
    );

    // No-overwrite: ZL produced zero writes.
    let bars = sink.bars.lock().unwrap();
    assert!(
        !bars.iter().any(|(c, _)| c == "ZL"),
        "ZL bars must not be written after failure"
    );
}

// The ring ACCUMULATES. The sink must not DEL; a re-poll of already-stored days adds nothing,
// and only genuinely new candles append. Runs against a loopback redis when REDIS_TEST_URL is
// set; otherwise it returns early (a skip, not a pass).
#[tokio::test]
async fn redis_sink_accumulates_and_dedupes_by_ts() {
    let Ok(url) = std::env::var("REDIS_TEST_URL") else {
        return;
    };
    if url.is_empty() {
        return;
    }
    let sink = sync_fireant::mxv::redis_sink::RedisSink::connect(&url)
        .await
        .expect("connect");
    let key = "bars:shared:D1:TESTACC";
    let candle = |ts: i64| sync_fireant::mxv::redis_sink::Candle {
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
