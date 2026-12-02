//! DNSE 1-minute WebSocket stream (15-03 Task 3). Protocol from the reference
//! `runtime/dnse-stream.mjs`: welcome, then auth (hex HMAC over `key:timestamp:nonce`), then
//! subscribe per channel. Bars arrive as `T` = "b" (forming, `ohlc.{res}.json`) or "bc"
//! (closed, `ohlc_closed.{res}.json`). Pure parsing is tested here; the socket loop is
//! exercised only by the live checkpoint (waiver: no live key in CI).

use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;

use crate::rest::Bar;

/// Wire resolution code for a timeframe name (same mapping as the REST client).
pub fn wire_resolution(tf: &str) -> Option<&'static str> {
    crate::client::resolution(tf)
}

/// Timeframe name for a wire resolution code (inverse of `wire_resolution`).
pub fn tf_for_resolution(res: &str) -> Option<&'static str> {
    match res {
        "1" => Some("M1"),
        "5" => Some("M5"),
        "15" => Some("M15"),
        "30" => Some("M30"),
        "1H" => Some("H1"),
        "1D" => Some("D1"),
        _ => None,
    }
}

/// Seconds in one bar of a timeframe. Used to decide when a candle is really complete.
pub fn tf_seconds(tf: &str) -> Option<i64> {
    match tf {
        "M1" => Some(60),
        "M5" => Some(300),
        "M15" => Some(900),
        "M30" => Some(1800),
        "H1" => Some(3600),
        "D1" => Some(86_400),
        _ => None,
    }
}

/// Auth signature: hex HMAC-SHA256 over `key:timestamp:nonce` (reference `createHmac` call).
pub fn auth_signature(secret: &str, key: &str, timestamp: i64, nonce: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(format!("{key}:{timestamp}:{nonce}").as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// The auth message sent after `welcome`.
pub fn auth_message(key: &str, signature: &str, timestamp: i64, nonce: &str) -> Value {
    json!({"action": "auth", "api_key": key, "signature": signature, "timestamp": timestamp, "nonce": nonce})
}

/// A subscribe or unsubscribe message for `(channel name, symbols)` pairs.
pub fn channels_message(action: &str, channels: &[(String, Vec<String>)]) -> Value {
    json!({
        "action": action,
        "channels": channels
            .iter()
            .map(|(name, symbols)| json!({"name": name, "symbols": symbols}))
            .collect::<Vec<_>>(),
    })
}

/// The two channel names for one symbol at one wire resolution: (forming, closed).
pub fn channel_names(res: &str) -> (String, String) {
    (format!("ohlc.{res}.json"), format!("ohlc_closed.{res}.json"))
}

/// One parsed stream bar, validated the way the reference validates it.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamBar {
    pub symbol: String,
    pub tf: &'static str,
    pub bar: Bar,
    /// True only when the message is "bc" AND the bar's end has passed (AC-5).
    pub complete: bool,
}

/// Parses one stream message. Returns None for anything that is not a valid bar, including
/// control frames. `now` is epoch seconds, injected for tests.
pub fn parse_bar_frame(msg: &Value, now: i64) -> Option<StreamBar> {
    let kind = msg.get("T").and_then(Value::as_str)?;
    if kind != "b" && kind != "bc" {
        return None;
    }
    let symbol = msg.get("symbol").and_then(Value::as_str)?.to_string();
    let res = msg.get("resolution").and_then(Value::as_str)?;
    let tf = tf_for_resolution(res)?;
    let num = |k: &str| -> Option<f64> {
        let v = msg.get(k)?;
        let n = match v {
            Value::Number(n) => n.as_f64()?,
            Value::String(s) if !s.is_empty() => s.parse::<f64>().ok()?,
            _ => return None,
        };
        n.is_finite().then_some(n)
    };
    let ts = num("time")? as i64;
    let (o, h, l, c, v) = (num("open")?, num("high")?, num("low")?, num("close")?, num("volume")?);
    if ts <= 0 || l <= 0.0 || h < o || h < c || l > o || l > c || v < 0.0 {
        return None;
    }
    let dur = tf_seconds(tf)?;
    Some(StreamBar {
        symbol,
        tf,
        bar: Bar { ts, o, h, l, c, v },
        complete: kind == "bc" && ts + dur <= now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(t: &str, time: i64) -> Value {
        json!({"T": t, "symbol": "FPT", "resolution": "1", "time": time,
               "open": 10.0, "high": 11.0, "low": 9.5, "close": 10.5, "volume": 100.0})
    }

    #[test]
    fn auth_signature_matches_the_reference_hmac() {
        assert_eq!(
            auth_signature("secret", "KEY", 1_700_000_000, "123"),
            "de8389b4ab114f94f405ddf715e99269529df575b33c85dde1f727f404a207d4"
        );
    }

    #[test]
    fn channel_names_use_the_wire_resolution() {
        assert_eq!(
            channel_names("1H"),
            ("ohlc.1H.json".to_string(), "ohlc_closed.1H.json".to_string())
        );
    }

    #[test]
    fn closed_bar_before_its_end_is_not_complete() {
        // Minute starts at 1000, ends at 1060. At now=1030 the "bc" frame is not complete.
        let b = parse_bar_frame(&frame("bc", 1000), 1030).unwrap();
        assert_eq!(b.tf, "M1");
        assert!(!b.complete);
    }

    #[test]
    fn closed_bar_after_its_end_is_complete() {
        let b = parse_bar_frame(&frame("bc", 1000), 1061).unwrap();
        assert!(b.complete);
    }

    #[test]
    fn forming_bar_is_never_complete() {
        let b = parse_bar_frame(&frame("b", 1000), 5000).unwrap();
        assert!(!b.complete);
    }

    #[test]
    fn impossible_ohlc_is_dropped() {
        let mut m = frame("b", 1000);
        m["high"] = json!(9.0); // high below open and close
        assert!(parse_bar_frame(&m, 0).is_none());
    }

    #[test]
    fn control_frames_are_ignored() {
        assert!(parse_bar_frame(&json!({"action": "ping"}), 0).is_none());
    }
}
