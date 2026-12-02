//! Symbol catalog from Redis (owner decision, 2026-12-02). The list is `symbols:dnse` (a SET,
//! written by the symbols seed or loop). The poll cap is `symbols:limit:dnse` (a number, set live
//! in Redis, no restart). A missing cap means poll nothing: a 2093-symbol catalog is never fetched
//! unbounded by accident.

use redis::aio::ConnectionManager;
use redis::AsyncCommands;

pub const SOURCE: &str = "dnse";

pub fn set_key() -> String {
    format!("symbols:{SOURCE}")
}

pub fn limit_key() -> String {
    format!("symbols:limit:{SOURCE}")
}

/// The cap from its raw Redis value. `None` (key absent) means no cap was set. Empty, zero and
/// whole numbers are accepted; anything else is an error and the previous cap is kept.
pub fn parse_limit(raw: Option<&str>) -> Result<Option<usize>, String> {
    match raw.map(str::trim) {
        None | Some("") => Ok(None),
        Some(s) => s
            .parse::<usize>()
            .map(Some)
            .map_err(|_| format!("symbols:limit:{SOURCE} must be a whole number, got {s:?}")),
    }
}

/// The symbols to poll: sorted, de-duplicated, then the first `limit`. No cap means none.
pub fn select(symbols: &[String], limit: Option<usize>) -> Vec<String> {
    let Some(n) = limit else { return Vec::new() };
    // DNSE tickers are 1 to 12 ASCII letters or digits; anything else never reaches the socket.
    let mut out: Vec<String> = symbols
        .iter()
        .filter(|s| (1..=12).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric()))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out.truncate(n);
    out
}

/// Reads the cap and the set in one round trip each. Errors are returned, never guessed.
pub async fn load(conn: &mut ConnectionManager) -> Result<Vec<String>, String> {
    let raw: Option<String> = conn.get(limit_key()).await.map_err(|e| format!("GET {}: {e}", limit_key()))?;
    let limit = parse_limit(raw.as_deref())?;
    let members: Vec<String> = conn.smembers(set_key()).await.map_err(|e| format!("SMEMBERS {}: {e}", set_key()))?;
    Ok(select(&members, limit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_empty_cap_is_none() {
        assert_eq!(parse_limit(None).unwrap(), None);
        assert_eq!(parse_limit(Some("  ")).unwrap(), None);
    }

    #[test]
    fn cap_is_a_whole_number_and_zero_is_allowed() {
        assert_eq!(parse_limit(Some("25")).unwrap(), Some(25));
        assert_eq!(parse_limit(Some("0")).unwrap(), Some(0));
        assert!(parse_limit(Some("-1")).is_err());
        assert!(parse_limit(Some("ten")).is_err());
    }

    #[test]
    fn no_cap_polls_nothing() {
        let all = vec!["XAUUSD".to_string(), "EURUSD".to_string()];
        assert!(select(&all, None).is_empty());
    }

    #[test]
    fn cap_takes_the_first_n_sorted_and_deduped() {
        let all = vec!["ZZZ".into(), "AAA".into(), "AAA".into(), "MMM".into()];
        assert_eq!(select(&all, Some(2)), vec!["AAA", "MMM"]);
        assert_eq!(select(&all, Some(0)), Vec::<String>::new());
        assert_eq!(select(&all, Some(99)), vec!["AAA", "MMM", "ZZZ"]);
    }

    #[test]
    fn a_malformed_ticker_never_reaches_the_socket() {
        let all = vec!["FPT".to_string(), "BAD-ONE".to_string(), "".to_string(), "ABCDEFGHIJKLM".to_string()];
        assert_eq!(select(&all, Some(99)), vec!["FPT"]);
    }
}
