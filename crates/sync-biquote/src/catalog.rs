//! Symbol catalog from Redis (owner decision, 2026-12-02). Priority: the most recently accessed symbols first
//! (ZSET `symbols:access:biquote`, score = unix seconds of the last view); never-viewed symbols follow in name order. The list is `symbols:biquote` (a SET,
//! written by the symbols seed or loop). The poll cap is `symbols:limit:biquote` (a number, set live
//! in Redis, no restart). A missing cap means poll nothing: a 2093-symbol catalog is never fetched
//! unbounded by accident.

use redis::aio::ConnectionManager;
use redis::AsyncCommands;

pub const SOURCE: &str = "biquote";

pub fn access_key() -> String {
    format!("symbols:access:{SOURCE}")
}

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

/// The symbols to poll, highest priority first: most recently accessed (largest unix time), then name order. Pure.
/// Duplicates are dropped. No cap means none.
pub fn rank(symbols: &[String], access: &[(String, f64)], limit: Option<usize>) -> Vec<String> {
    let Some(n) = limit else { return Vec::new() };
    let mut members: Vec<&String> = symbols.iter().filter(|s| !s.is_empty()).collect();
    members.sort();
    members.dedup();
    let score = |s: &String| access.iter().filter(|(h, _)| h == s).map(|(_, c)| *c).fold(0.0_f64, |m, x| if x > m { x } else { m });
    let mut ranked: Vec<(f64, &String)> = members.into_iter().map(|s| (score(s), s)).collect();
    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.cmp(b.1)));
    ranked.into_iter().take(n).map(|(_, s)| s.clone()).collect()
}

/// Reads the cap, the set and the access counts, then ranks them. Errors are returned, never guessed.
pub async fn load(conn: &mut ConnectionManager) -> Result<Vec<String>, String> {
    let raw: Option<String> = conn.get(limit_key()).await.map_err(|e| format!("GET {}: {e}", limit_key()))?;
    let limit = parse_limit(raw.as_deref())?;
    let members: Vec<String> = conn.smembers(set_key()).await.map_err(|e| format!("SMEMBERS {}: {e}", set_key()))?;
    let access: Vec<(String, f64)> = conn
        .zrange_withscores(access_key(), 0, -1)
        .await
        .map_err(|e| format!("ZRANGE {}: {e}", access_key()))?;
    Ok(rank(&members, &access, limit))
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
        assert!(rank(&all, &[], None).is_empty());
    }

    #[test]
    fn cap_takes_the_first_n_sorted_and_deduped() {
        let all = vec!["ZZZ".into(), "AAA".into(), "AAA".into(), "MMM".into()];
        assert_eq!(rank(&all, &[], Some(2)), vec!["AAA", "MMM"]);
        assert_eq!(rank(&all, &[], Some(0)), Vec::<String>::new());
        assert_eq!(rank(&all, &[], Some(99)), vec!["AAA", "MMM", "ZZZ"]);
    }

    #[test]
    fn most_recently_accessed_symbols_come_first() {
        let all = vec!["AAA".to_string(), "BBB".to_string(), "CCC".to_string()];
        let access = vec![("CCC".to_string(), 1_780_000_900.0), ("BBB".to_string(), 1_780_000_300.0)];
        assert_eq!(rank(&all, &access, Some(2)), vec!["CCC", "BBB"]);
        assert_eq!(rank(&all, &access, Some(3)), vec!["CCC", "BBB", "AAA"]);
    }

    #[test]
    fn an_access_for_a_symbol_outside_the_set_is_ignored() {
        let all = vec!["AAA".to_string()];
        let access = vec![("ZZZ".to_string(), 1_780_000_900.0)];
        assert_eq!(rank(&all, &access, Some(5)), vec!["AAA"]);
    }
}
