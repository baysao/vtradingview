//! AC-3 + AC-4: one cycle writes bars/quote/meta for base codes AND aliases; a
//! failing chain reports one error event and leaves previous Redis data untouched.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::NaiveDate;
use sync_commodity::fireant::{Bar, FireAnt, FireAntError, Quote};
use sync_commodity::mapping::{all_codes, CHAIN_TABLE};
use sync_commodity::poller::{ErrorSink, Poller};
use sync_commodity::redis_sink::{Candle, Meta, Sink};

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

/// A recording sink: every write lands here; "no-overwrite" means a failing chain
/// produces ZERO writes for that chain.
#[derive(Default)]
struct FakeSink {
    bars: Arc<Mutex<Vec<(String, usize)>>>,
    quotes: Arc<Mutex<Vec<String>>>,
    metas: Arc<Mutex<Vec<String>>>,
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
    fn write_quote(&self, code: &str, _last: f64, _ts: i64) -> WriteFut {
        let code = code.to_string();
        let quotes = Arc::clone(&self.quotes);
        Box::pin(async move {
            quotes.lock().unwrap().push(code);
            Ok(())
        })
    }
    fn write_meta(&self, code: &str, _meta: &Meta) -> WriteFut {
        let code = code.to_string();
        let metas = Arc::clone(&self.metas);
        Box::pin(async move {
            metas.lock().unwrap().push(code);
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
async fn one_cycle_writes_all_57_codes() {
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

    let bars: Vec<String> = sink
        .bars
        .lock()
        .unwrap()
        .iter()
        .map(|(c, _)| c.clone())
        .collect();
    let quotes: Vec<String> = sink.quotes.lock().unwrap().clone();
    let metas: Vec<String> = sink.metas.lock().unwrap().clone();

    let expected: Vec<String> = all_codes().map(str::to_string).collect();
    assert_eq!(bars.len(), expected.len(), "bars written for every code");
    assert_eq!(
        quotes.len(),
        expected.len(),
        "quotes written for every code"
    );
    assert_eq!(metas.len(), expected.len(), "metas written for every code");
    for code in &expected {
        assert!(bars.contains(code), "no bars for {code}");
        assert!(quotes.contains(code), "no quote for {code}");
        assert!(metas.contains(code), "no meta for {code}");
    }
}

#[tokio::test]
async fn alias_meta_names_its_base_chain() {
    let sink = Arc::new(FakeSink::default());
    let poller = Poller {
        clients: vec![Arc::new(FakeFireAnt {
            fail_times: Arc::new(AtomicUsize::new(0)),
        })],
        sink: sink.clone(),
        errors: Arc::new(FakeErrors::default()),
    };
    poller.run_cycle().await;
    let metas = sink.metas.lock().unwrap();
    assert!(metas.iter().any(|c| c == "MQC"), "alias MQC got a meta row");
    assert!(metas.iter().any(|c| c == "MZL"), "alias MZL got a meta row");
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
    assert_eq!(events.len(), 1, "exactly one Rustrak-class event captured");
    assert!(
        events[0].0.contains("chain=ZL"),
        "the event names the failing chain: {}",
        events[0].0
    );

    // No-overwrite: ZL produced zero writes anywhere.
    let bars = sink.bars.lock().unwrap();
    assert!(
        !bars.iter().any(|(c, _)| c == "ZL"),
        "ZL bars must not be written after failure"
    );
    let quotes = sink.quotes.lock().unwrap();
    assert!(
        !quotes.iter().any(|c| c == "ZL"),
        "ZL quote must not be written after failure"
    );
}

#[tokio::test]
async fn empty_bars_still_write_meta_only() {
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
    assert_eq!(
        ok,
        CHAIN_TABLE.len(),
        "empty bars is not a failure; meta still written"
    );
    let bars = sink.bars.lock().unwrap();
    assert!(
        bars.is_empty(),
        "no bars written when the source served none"
    );
    let metas = sink.metas.lock().unwrap();
    assert_eq!(
        metas.len(),
        all_codes().count(),
        "meta written for every code"
    );
}
