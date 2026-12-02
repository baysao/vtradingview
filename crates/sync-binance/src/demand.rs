//! Demand reconciler (15-05 Task 3, mirrored in the other shared-ring syncs). The hub writes
//! `ZADD demand:shared "{tf}:{symbol}" <epoch-secs>` on each view. Each reconcile reads the live
//! entries in one ZRANGEBYSCORE, then trims the expired ones with ZREMRANGEBYSCORE. Only the
//! demanded (tf, symbol) pairs enter the schedule.

use std::collections::HashSet;

use redis::aio::ConnectionManager;
use redis::AsyncCommands;

/// The sorted set the hub writes views into (15-03 Decision 5).
pub const DEMAND_KEY: &str = "demand:shared";

/// The demanded (tf, symbol) pairs. An entry is live when its score is strictly newer than
/// `now - lease_secs`: a score exactly at the cutoff has expired. A member is `tf:symbol`, split
/// on the FIRST colon, so a symbol may itself contain colons. A member with no colon, or an empty
/// tf or symbol part, is skipped.
pub fn demanded(entries: &[(String, i64)], now: i64, lease_secs: i64) -> HashSet<(String, String)> {
    let cutoff = now - lease_secs;
    entries
        .iter()
        .filter(|(_, score)| *score > cutoff)
        .filter_map(|(member, _)| {
            let (tf, symbol) = member.split_once(':')?;
            if tf.is_empty() || symbol.is_empty() {
                return None;
            }
            Some((tf.to_string(), symbol.to_string()))
        })
        .collect()
}

/// One reconcile: the live entries in a single ZRANGEBYSCORE, then the expired ones trimmed with
/// ZREMRANGEBYSCORE (scores up to and including the cutoff). Returns the demanded pairs.
pub async fn reconcile(
    conn: &mut ConnectionManager,
    now: i64,
    lease_secs: i64,
) -> Result<HashSet<(String, String)>, String> {
    let cutoff = now - lease_secs;
    let raw: Vec<(String, f64)> = conn
        .zrangebyscore_withscores(DEMAND_KEY, format!("({cutoff}"), "+inf")
        .await
        .map_err(|e| format!("demand read failed: {e}"))?;
    let entries: Vec<(String, i64)> = raw.into_iter().map(|(m, s)| (m, s as i64)).collect();
    let _trimmed: i64 = conn
        .zrembyscore(DEMAND_KEY, "-inf", cutoff)
        .await
        .map_err(|e| format!("demand trim failed: {e}"))?;
    Ok(demanded(&entries, now, lease_secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(tf: &str, symbol: &str) -> (String, String) {
        (tf.to_string(), symbol.to_string())
    }

    #[test]
    fn a_fresh_entry_is_demanded() {
        let got = demanded(&[("M1:BTCUSDT".to_string(), 1_000)], 1_030, 60);
        assert_eq!(got, HashSet::from([pair("M1", "BTCUSDT")]));
    }

    #[test]
    fn an_entry_older_than_the_lease_is_not_demanded() {
        // Cutoff is 1000 - 60 = 940; a view stamped at 900 has lapsed. Removing the lease filter
        // would let this entry through and fail this test.
        let got = demanded(&[("M1:BTCUSDT".to_string(), 900)], 1_000, 60);
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn an_entry_exactly_at_the_cutoff_has_expired() {
        // Rule: the score must be strictly greater than now - lease. Score 940 == cutoff 940 expires.
        let got = demanded(&[("H1:ETHUSDT".to_string(), 940)], 1_000, 60);
        assert!(got.is_empty(), "{got:?}");
        let just_inside = demanded(&[("H1:ETHUSDT".to_string(), 941)], 1_000, 60);
        assert_eq!(just_inside, HashSet::from([pair("H1", "ETHUSDT")]));
    }

    #[test]
    fn a_malformed_member_is_skipped() {
        let entries = [
            ("NOCOLON".to_string(), 1_000),
            (":BTCUSDT".to_string(), 1_000),
            ("M1:".to_string(), 1_000),
            ("M5:ETHUSDT".to_string(), 1_000),
        ];
        let got = demanded(&entries, 1_030, 60);
        assert_eq!(got, HashSet::from([pair("M5", "ETHUSDT")]));
    }

    #[test]
    fn the_split_is_on_the_first_colon() {
        let got = demanded(&[("M1:A:B".to_string(), 1_000)], 1_030, 60);
        assert_eq!(got, HashSet::from([pair("M1", "A:B")]));
    }
}
