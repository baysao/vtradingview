//! DNSE OpenAPI client for `GET /price/ohlc` (15-03 Task 2). Documented API only: the reference
//! chart-API fallback is not used. Request building is pure so the signed shape is testable.

use std::time::Duration;

use crate::config::Account;
use crate::rest::{parse_ohlc, Bar};
use crate::signing::{new_nonce, sign, signature_header, API_VERSION};

pub const HOST: &str = "https://openapi.dnse.com.vn";
pub const PATH: &str = "/price/ohlc";

/// A fully built request: the URL with its query, and the headers to send.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
}

/// DNSE resolution code for a timeframe name. Unknown timeframes are refused, never guessed.
pub fn resolution(tf: &str) -> Option<&'static str> {
    match tf {
        "M1" => Some("1"),
        "M5" => Some("5"),
        "M15" => Some("15"),
        "M30" => Some("30"),
        "H1" => Some("1H"),
        "D1" => Some("1D"),
        _ => None,
    }
}

/// The RFC 1123 UTC date DNSE signs over, e.g. `Wed, 02 Dec 2026 10:00:00 +0000`.
pub fn http_date(now: chrono::DateTime<chrono::Utc>) -> String {
    now.format("%a, %d %b %Y %H:%M:%S +0000").to_string()
}

/// Builds the signed request. `from`/`to` are epoch seconds, as DNSE expects.
pub fn build_request(
    account: &Account,
    symbol: &str,
    tf: &str,
    market_type: &str,
    window: (i64, i64),
    date: &str,
    nonce: &str,
) -> Option<Built> {
    let (from, to) = window;
    let res = resolution(tf)?;
    let signature = sign(&account.secret, PATH, date, nonce);
    let url = format!(
        "{HOST}{PATH}?symbol={symbol}&resolution={res}&from={from}&to={to}&type={market_type}"
    );
    Some(Built {
        url,
        headers: vec![
            ("x-api-key", account.key.clone()),
            ("date", date.to_string()),
            (
                "x-signature",
                signature_header(&account.key, &signature, nonce),
            ),
            ("version", API_VERSION.to_string()),
        ],
    })
}

/// Fetches closed-and-forming bars for one symbol. The caller filters the forming tail out.
pub async fn fetch_ohlc(
    http: &reqwest::Client,
    account: &Account,
    symbol: &str,
    tf: &str,
    market_type: &str,
    from: i64,
    to: i64,
) -> Result<Vec<Bar>, String> {
    let nonce = new_nonce().map_err(|e| format!("nonce: {e}"))?;
    let date = http_date(chrono::Utc::now());
    let built = build_request(account, symbol, tf, market_type, (from, to), &date, &nonce)
        .ok_or_else(|| format!("unsupported timeframe {tf}"))?;
    let mut req = http.get(&built.url).timeout(Duration::from_secs(10));
    for (name, value) in &built.headers {
        req = req.header(*name, value);
    }
    let resp = req.send().await.map_err(|e| format!("transport: {e}"))?;
    let status = resp.status();
    if status.as_u16() == 429 {
        return Err("rate limited (429)".into());
    }
    if !status.is_success() {
        return Err(format!("http {}", status.as_u16()));
    }
    let body: serde_json::Value = resp.json().await.map_err(|e| format!("decode: {e}"))?;
    parse_ohlc(&body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn account() -> Account {
        Account {
            key: "KEY".into(),
            secret: "secret".into(),
        }
    }

    #[test]
    fn resolutions_follow_the_documented_codes() {
        assert_eq!(resolution("M1"), Some("1"));
        assert_eq!(resolution("H1"), Some("1H"));
        assert_eq!(resolution("D1"), Some("1D"));
        assert_eq!(resolution("M7"), None);
    }

    #[test]
    fn date_is_rfc1123_utc() {
        let t = chrono::Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap();
        assert_eq!(http_date(t), "Wed, 02 Dec 2026 10:00:00 +0000");
    }

    #[test]
    fn request_carries_query_and_signed_headers() {
        let built = build_request(
            &account(),
            "FPT",
            "M1",
            "STOCK",
            (1_000, 2_000),
            "Wed, 02 Dec 2026 10:00:00 +0000",
            "abc123",
        )
        .unwrap();
        assert_eq!(
            built.url,
            "https://openapi.dnse.com.vn/price/ohlc?symbol=FPT&resolution=1&from=1000&to=2000&type=STOCK"
        );
        let sig = built
            .headers
            .iter()
            .find(|(n, _)| *n == "x-signature")
            .map(|(_, v)| v.clone())
            .unwrap();
        assert!(sig.contains("signature=\"EXjuwGU4Gp1wdJ6B8lBWR6VuRdiKbNE0WZoZ17DHyKw%3D\""));
        assert!(sig.contains("keyId=\"KEY\""));
    }

    #[test]
    fn unknown_timeframe_builds_nothing() {
        assert!(build_request(&account(), "FPT", "M7", "STOCK", (1, 2), "d", "n").is_none());
    }
}
