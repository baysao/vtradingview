//! 15-02 fixture tests: the stock universe, the merge and dedupe, the candle shape, the
//! Vietnam-time schedule and the config parse. No network: these are pure functions.

use chrono::{NaiveDate, TimeZone, Utc};
use sync_fireant::fireant::{Bar, Instrument};
use sync_fireant::stock::{
    merge_oldest_first, next_run_utc, stock_universe, to_candles, StockConfig,
};

fn inst(symbol: &str, exchange: &str, kind: &str) -> Instrument {
    Instrument {
        symbol: symbol.into(),
        exchange: exchange.into(),
        kind: kind.into(),
    }
}

fn bar(y: i32, m: u32, d: u32, close: f64) -> Bar {
    Bar {
        date: NaiveDate::from_ymd_opt(y, m, d).unwrap(),
        open: close,
        high: close,
        low: close,
        close,
        volume: 1,
    }
}

// AC-1: stocks only, on HSX, HNX and UPCOM; other types and exchanges are dropped.
#[test]
fn universe_keeps_only_stocks_on_the_covered_exchanges() {
    let rows = vec![
        inst("FPT", "HSX", "stock"),
        inst("VCB", "HSX", "stock"),
        inst("SHB", "HNX", "stock"),
        inst("ABC", "UPCOM", "stock"),
        inst("VN30F1M", "HSX", "futures"),
        inst("CW_FPT", "HSX", "warrant"),
        inst("VNINDEX", "HSX", "index"),
        inst("XYZ", "NYSE", "stock"),
        inst("FPT", "HSX", "stock"),
    ];
    let universe = stock_universe(&rows).expect("non-empty");
    assert_eq!(universe, vec!["ABC", "FPT", "SHB", "VCB"]);
}

// AC-1: a zero-count result is an error, never an empty success.
#[test]
fn empty_universe_is_an_error() {
    let rows = vec![inst("VN30F1M", "HSX", "futures")];
    assert!(stock_universe(&rows).is_err());
    assert!(stock_universe(&[]).is_err());
}

// AC-2: pages merge oldest first, and a date seen twice is stored once.
#[test]
fn merge_orders_oldest_first_and_dedupes_by_date() {
    let page_a = vec![bar(2026, 11, 30, 3.0), bar(2026, 12, 1, 4.0)];
    let page_b = vec![bar(2026, 11, 28, 1.0), bar(2026, 11, 30, 3.0)];
    let merged = merge_oldest_first(vec![page_a, page_b]);
    let dates: Vec<NaiveDate> = merged.iter().map(|b| b.date).collect();
    assert_eq!(
        dates,
        vec![
            NaiveDate::from_ymd_opt(2026, 11, 28).unwrap(),
            NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
        ],
        "no duplicate date, oldest first"
    );
}

// The shared-ring candle: ts is 00:00 UTC of the bar date, volume kept.
#[test]
fn candles_are_stamped_at_utc_midnight() {
    let c = to_candles(&[bar(2026, 11, 28, 1.5)]);
    assert_eq!(
        c[0].ts,
        Utc.with_ymd_and_hms(2026, 11, 28, 0, 0, 0)
            .unwrap()
            .timestamp()
    );
    assert_eq!(c[0].c, 1.5);
    assert_eq!(c[0].v, 1);
}

// AC-3: the nightly pass runs at the configured Vietnam hour (UTC+7, no DST).
#[test]
fn next_run_is_today_when_the_hour_is_still_ahead() {
    // 05:00 UTC = 12:00 Vietnam; the 16:00 Vietnam pass is today, at 09:00 UTC.
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 5, 0, 0).unwrap();
    assert_eq!(
        next_run_utc(now, 16),
        Utc.with_ymd_and_hms(2026, 12, 2, 9, 0, 0).unwrap()
    );
}

#[test]
fn next_run_rolls_to_tomorrow_once_the_hour_has_passed() {
    // 10:00 UTC = 17:00 Vietnam, past 16:00: the next pass is tomorrow at 09:00 UTC.
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap();
    assert_eq!(
        next_run_utc(now, 16),
        Utc.with_ymd_and_hms(2026, 12, 3, 9, 0, 0).unwrap()
    );
}

// Config: off by default, hour defaults to 16, a bad hour refuses start.
#[test]
fn config_is_off_by_default_and_validates_the_hour() {
    assert_eq!(
        StockConfig::from_values(None, None).unwrap(),
        StockConfig {
            enabled: false,
            hour: 16
        }
    );
    assert_eq!(
        StockConfig::from_values(Some("1"), Some("9")).unwrap(),
        StockConfig {
            enabled: true,
            hour: 9
        }
    );
    assert!(!StockConfig::from_values(Some("yes"), None).unwrap().enabled);
    assert!(StockConfig::from_values(None, Some("24")).is_err());
    assert!(StockConfig::from_values(None, Some("x")).is_err());
}
