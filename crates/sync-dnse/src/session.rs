//! The live loops for sync-dnse (15-03 Tasks 2 to 3): one WebSocket session for the 1-minute
//! stream, the gap backfill over REST after a reconnect, and the daily D1 refresh through the
//! REST token bucket. Written against the reference protocol; exercised only by the live
//! checkpoint (waiver: no live key in CI).

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use crate::client::fetch_ohlc;
use crate::config::Account;
use crate::signing::new_nonce;
use crate::sink::{tail_ts, upsert_live};
use crate::stream::{
    auth_message, auth_signature, channel_names, channels_message, parse_bar_frame, tf_seconds,
};
use crate::subscriptions::{Bucket, Throttle};

pub const WS_URL: &str = "wss://ws-openapi.dnse.com.vn/v1/stream?encoding=json";
/// Reference heartbeat: no frame for 75 s means the socket is dead.
pub const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(75);
/// Reference keepalive interval.
pub const PING_EVERY: Duration = Duration::from_secs(25);
/// Forming bars reach the ring at most once per symbol per second (15-03 Task 4).
pub const FORMING_GAP_MS: i64 = 1000;
/// Daily refresh period.
pub const DAILY_EVERY: Duration = Duration::from_secs(6 * 3600);
/// Intraday REST pass (M5, M15, H1): every cycle, the window of each timeframe, for every symbol.
pub const INTRADAY_EVERY: Duration = Duration::from_secs(300);
pub const INTRADAY: [(&str, i64); 4] = [("M5", 3), ("M15", 7), ("M30", 14), ("H1", 30)];
/// Trading days refreshed each pass.
pub const REFRESH_WINDOW_DAYS: i64 = 10;

/// Why a session ended. Fatal means the credentials were refused: stop, do not retry.
#[derive(Debug, PartialEq, Eq)]
pub enum SessionEnd {
    Fatal(String),
    Transient(String),
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

async fn send_json(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    value: &Value,
) -> Result<(), String> {
    ws.send(Message::Text(value.to_string().into()))
        .await
        .map_err(|e| format!("send: {e}"))
}

/// One WebSocket session on the 1-minute channels for `symbols`. Returns when the socket fails,
/// the heartbeat lapses, the store fails, or DNSE refuses the credentials.
pub async fn run_session(
    account: &Account,
    symbols: &[String],
    conn: &mut ConnectionManager,
    throttle: &mut Throttle,
) -> SessionEnd {
    let (mut ws, _) = match tokio_tungstenite::connect_async(WS_URL).await {
        Ok(pair) => pair,
        Err(e) => return SessionEnd::Transient(format!("connect: {e}")),
    };
    let (forming, closed) = channel_names("1");
    let mut subscribed = false;
    let mut last_seen = tokio::time::Instant::now();
    let mut ticker = tokio::time::interval(PING_EVERY);
    ticker.tick().await;
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if last_seen.elapsed() > HEARTBEAT_TIMEOUT {
                    return SessionEnd::Transient("heartbeat timeout".into());
                }
                if let Err(e) = send_json(&mut ws, &json!({"action": "ping"})).await {
                    return SessionEnd::Transient(e);
                }
            }
            frame = ws.next() => {
                let text = match frame {
                    None => return SessionEnd::Transient("stream closed".into()),
                    Some(Err(e)) => return SessionEnd::Transient(format!("socket: {e}")),
                    Some(Ok(Message::Text(t))) => t,
                    Some(Ok(Message::Close(_))) => {
                        return SessionEnd::Transient("closed by server".into())
                    }
                    Some(Ok(_)) => continue,
                };
                last_seen = tokio::time::Instant::now();
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                let action = v
                    .get("action")
                    .or_else(|| v.get("a"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                match action {
                    "welcome" => {
                        let ts = now_secs();
                        let nonce = match new_nonce() {
                            Ok(n) => n,
                            Err(e) => return SessionEnd::Transient(format!("nonce: {e}")),
                        };
                        let sig = auth_signature(&account.secret, &account.key, ts, &nonce);
                        let msg = auth_message(&account.key, &sig, ts, &nonce);
                        if let Err(e) = send_json(&mut ws, &msg).await {
                            return SessionEnd::Transient(e);
                        }
                    }
                    "auth_success" if !subscribed => {
                        let msg = channels_message(
                            "subscribe",
                            &[
                                (forming.clone(), symbols.to_vec()),
                                (closed.clone(), symbols.to_vec()),
                            ],
                        );
                        if let Err(e) = send_json(&mut ws, &msg).await {
                            return SessionEnd::Transient(e);
                        }
                        subscribed = true;
                        eprintln!("sync-dnse: stream authenticated, subscribed to {} symbol(s)", symbols.len());
                    }
                    "auth_error" | "error" => {
                        return SessionEnd::Fatal(format!("DNSE refused the session ({action})"));
                    }
                    "ping" => {
                        if let Err(e) = send_json(&mut ws, &json!({"action": "pong"})).await {
                            return SessionEnd::Transient(e);
                        }
                    }
                    _ => {}
                }
                let now = now_secs();
                if let Some(bar) = parse_bar_frame(&v, now) {
                    if !bar.complete && !throttle.allow(&bar.symbol, now_ms(), FORMING_GAP_MS) {
                        continue;
                    }
                    if let Err(e) = upsert_live(conn, bar.tf, &bar.symbol, &bar.bar, bar.complete).await {
                        return SessionEnd::Transient(format!("redis: {e}"));
                    }
                }
            }
        }
    }
}

/// After a reconnect: fetch the 1-minute REST bars since each symbol's stored tail and write
/// them through the same tail rule, so nothing is written twice (AC-6). Returns bars written.
pub async fn backfill_gap(
    http: &reqwest::Client,
    account: &Account,
    symbols: &[String],
    conn: &mut ConnectionManager,
) -> Result<usize, String> {
    let now = now_secs();
    let mut written = 0usize;
    for symbol in symbols {
        let tail = tail_ts(conn, "M1", symbol).await.map_err(|e| format!("redis: {e}"))?;
        let from = tail.unwrap_or(now - 3600);
        let bars = fetch_ohlc(http, account, symbol, "M1", "STOCK", from, now).await?;
        let dur = tf_seconds("M1").unwrap_or(60);
        for bar in &bars {
            let complete = bar.ts + dur <= now;
            upsert_live(conn, "M1", symbol, bar, complete)
                .await
                .map_err(|e| format!("redis: {e}"))?;
            written += 1;
        }
        eprintln!("sync-dnse: gap backfill {symbol} from {from}, {} bars read", bars.len());
    }
    Ok(written)
}

/// Daily D1 refresh for every symbol, paced by the REST token bucket. A 429 halves the rate
/// (AC-11). Returns bars written.
pub async fn refresh_daily(
    http: &reqwest::Client,
    account: &Account,
    symbols: &[String],
    conn: &mut ConnectionManager,
    bucket: &mut Bucket,
) -> usize {
    let mut written = 0usize;
    let now = now_secs();
    let from = now - REFRESH_WINDOW_DAYS * 86_400;
    for symbol in symbols {
        while !bucket.try_take(now_secs()) {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        match fetch_ohlc(http, account, symbol, "D1", "STOCK", from, now).await {
            Ok(bars) => {
                let now = now_secs();
                let dur = tf_seconds("D1").unwrap_or(86_400);
                for bar in &bars {
                    let complete = bar.ts + dur <= now;
                    match upsert_live(conn, "D1", symbol, bar, complete).await {
                        Ok(_) => written += 1,
                        Err(e) => eprintln!("sync-dnse: D1 write failed for {symbol}: {e}"),
                    }
                }
            }
            Err(e) => {
                if e.contains("429") {
                    bucket.on_rate_limited(now_secs());
                }
                eprintln!("sync-dnse: D1 refresh failed for {symbol}: {e}");
            }
        }
    }
    written
}

/// REST refresh of one intraday timeframe over the last `window_days` for every symbol (the stream
/// cannot carry these: DNSE caps a normal user at 200 channels, and M1 alone uses them all).
/// Returns bars written. Bars are upserted through the same tail rule as the live feed.
/// Symbols that returned no bars this many fetches in a row are skipped by the intraday passes
/// until the process restarts. DNSE has no data for some catalog codes (warrants, bonds).
pub const DROP_AFTER_EMPTY: u32 = 3;

/// Consecutive empty fetches per symbol. In memory only: a restart tries every symbol again.
#[derive(Debug, Default)]
pub struct EmptyStreaks {
    empty: std::collections::HashMap<String, u32>,
}

impl EmptyStreaks {
    pub fn is_dropped(&self, symbol: &str) -> bool {
        self.empty.get(symbol).copied().unwrap_or(0) >= DROP_AFTER_EMPTY
    }
    /// Records one fetch. Returns true on the fetch that crosses the drop threshold.
    pub fn record(&mut self, symbol: &str, bars: usize) -> bool {
        if bars > 0 {
            self.empty.remove(symbol);
            return false;
        }
        let n = self.empty.entry(symbol.to_string()).or_insert(0);
        *n += 1;
        *n == DROP_AFTER_EMPTY
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn refresh_intraday(
    http: &reqwest::Client,
    account: &Account,
    symbols: &[String],
    conn: &mut ConnectionManager,
    bucket: &mut Bucket,
    tf: &str,
    window_days: i64,
    streaks: &mut EmptyStreaks,
) -> usize {
    let dur = match tf {
        "M5" => 300,
        "M15" => 900,
        "M30" => 1800,
        "H1" => 3600,
        _ => return 0,
    };
    let mut written = 0usize;
    let now = now_secs();
    let from = now - window_days * 86_400;
    for symbol in symbols {
        if streaks.is_dropped(symbol) {
            continue;
        }
        while !bucket.try_take(now_secs()) {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        match fetch_ohlc(http, account, symbol, tf, "STOCK", from, now).await {
            Ok(bars) => {
                let now = now_secs();
                // Diagnostic: every symbol's count, so a silent empty fetch shows up in the log.
                eprintln!("sync-dnse: {tf} {symbol} fetched {} bar(s)", bars.len());
                if streaks.record(symbol, bars.len()) {
                    eprintln!("sync-dnse: {symbol} returned no bars {DROP_AFTER_EMPTY} times in a row; skipping it until restart");
                }
                for bar in &bars {
                    let complete = bar.ts + dur <= now;
                    match upsert_live(conn, tf, symbol, bar, complete).await {
                        Ok(_) => written += 1,
                        Err(e) => eprintln!("sync-dnse: {tf} write failed for {symbol}: {e}"),
                    }
                }
                // The provider has no 4H: build it from these H1 bars on UTC 4-hour boundaries.
                if tf == "H1" {
                    for h4 in h4_from_h1(&bars) {
                        let complete = h4.ts + 14_400 <= now;
                        match upsert_live(conn, "H4", symbol, &h4, complete).await {
                            Ok(_) => written += 1,
                            Err(e) => eprintln!("sync-dnse: H4 write failed for {symbol}: {e}"),
                        }
                    }
                }
            }
            Err(e) => {
                if e.contains("429") {
                    bucket.on_rate_limited(now_secs());
                }
                eprintln!("sync-dnse: {tf} refresh failed for {symbol}: {e}");
            }
        }
    }
    written
}

/// 4-hour bars from ascending H1 bars: bucket start on a UTC 4-hour boundary, open of the first
/// H1, high and low across the bucket, close of the last H1, summed volume.
pub fn h4_from_h1(h1: &[crate::rest::Bar]) -> Vec<crate::rest::Bar> {
    const H4: i64 = 14_400;
    let mut out: Vec<crate::rest::Bar> = Vec::new();
    for b in h1 {
        let start = b.ts - b.ts.rem_euclid(H4);
        match out.last_mut() {
            Some(cur) if cur.ts == start => {
                if b.h > cur.h {
                    cur.h = b.h;
                }
                if b.l < cur.l {
                    cur.l = b.l;
                }
                cur.c = b.c;
                cur.v += b.v;
            }
            _ => out.push(crate::rest::Bar { ts: start, o: b.o, h: b.h, l: b.l, c: b.c, v: b.v }),
        }
    }
    out
}

#[cfg(test)]
mod h4_tests {
    use super::h4_from_h1;
    use crate::rest::Bar;

    fn h1(ts: i64, o: f64, h: f64, l: f64, c: f64, v: f64) -> Bar {
        Bar { ts, o, h, l, c, v }
    }

    #[test]
    fn four_h1_bars_make_one_h4_on_a_utc_boundary() {
        // 2026-12-03 00:00 UTC is a 4-hour boundary (epoch divisible by 14400).
        let base = 1_796_169_600;
        assert_eq!(base % 14_400, 0);
        let bars = vec![
            h1(base, 10.0, 11.0, 9.0, 10.5, 1.0),
            h1(base + 3600, 10.5, 12.0, 10.0, 11.5, 2.0),
            h1(base + 7200, 11.5, 11.8, 8.5, 9.0, 3.0),
            h1(base + 10800, 9.0, 9.5, 8.8, 9.2, 4.0),
            h1(base + 14400, 9.2, 9.9, 9.1, 9.8, 5.0),
        ];
        let h4 = h4_from_h1(&bars);
        assert_eq!(h4.len(), 2);
        assert_eq!((h4[0].ts, h4[0].o, h4[0].h, h4[0].l, h4[0].c, h4[0].v), (base, 10.0, 12.0, 8.5, 9.2, 10.0));
        assert_eq!((h4[1].ts, h4[1].o, h4[1].c, h4[1].v), (base + 14400, 9.2, 9.8, 5.0));
    }
}

#[cfg(test)]
mod streak_tests {
    use super::{EmptyStreaks, DROP_AFTER_EMPTY};

    #[test]
    fn drops_after_the_threshold_of_empty_fetches_and_reports_the_crossing_once() {
        let mut st = EmptyStreaks::default();
        for i in 1..DROP_AFTER_EMPTY {
            assert!(!st.record("CFPT2631", 0), "fetch {i} is below the threshold");
            assert!(!st.is_dropped("CFPT2631"));
        }
        assert!(st.record("CFPT2631", 0));
        assert!(st.is_dropped("CFPT2631"));
        assert!(!st.record("CFPT2631", 0), "the crossing is reported once");
    }

    #[test]
    fn a_bar_resets_the_streak_and_other_symbols_are_unaffected() {
        let mut st = EmptyStreaks::default();
        st.record("PNJ", 0);
        st.record("PNJ", 0);
        assert!(!st.record("PNJ", 137));
        st.record("PNJ", 0);
        st.record("PNJ", 0);
        assert!(!st.is_dropped("PNJ"), "two empties after a bar are not three in a row");
        assert!(!st.is_dropped("FPT"));
    }
}
