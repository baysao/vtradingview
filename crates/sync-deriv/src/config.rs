//! Settings (15-08 AC-1). `SYNC_DERIV_SYMBOLS` is required: the symbol set is the owner's list
//! (demand is dropped, as for the other syncs). `SYNC_DERIV_TFS` defaults to every timeframe.
//! `SYNC_DERIV_POOL` is the socket cap. Its default (2) is a placeholder until the checkpoint
//! measures it; zero or a bad value refuses start, naming the item.

use crate::client::{tf_name, ALL_TFS};
use crate::pool::DERIV_URL;

pub const DEFAULT_POOL: usize = 2;

/// A view keeps its symbol demanded for this many seconds (15-05 AC-3).
pub const DEFAULT_DEMAND_LEASE_SECS: i64 = 60;
/// How often the demand set is re-read (15-05 AC-3: a view adds a symbol within one cycle).
pub const DEFAULT_DEMAND_RECONCILE_SECS: i64 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub url: String,
    pub tfs: Vec<&'static str>,
    /// Empty means "all active symbols" (resolved at start).
    pub symbols: Vec<String>,
    pub pool: usize,
    pub demand_lease_secs: i64,
    pub demand_reconcile_secs: i64,
}

/// A whole number of seconds from `spec`; empty means `default`. Zero or a negative value refuses start.
pub fn parse_secs(name: &str, spec: &str, default: i64) -> Result<i64, String> {
    if spec.trim().is_empty() {
        return Ok(default);
    }
    match spec.trim().parse::<i64>() {
        Ok(n) if n >= 1 => Ok(n),
        _ => Err(format!("{name} must be a whole number of seconds, 1 or more, got {spec:?}")),
    }
}

pub fn parse_tfs(spec: &str) -> Result<Vec<&'static str>, String> {
    if spec.trim().is_empty() {
        return Ok(ALL_TFS.to_vec());
    }
    let mut out = Vec::new();
    for (i, raw) in spec.split(',').map(str::trim).enumerate() {
        let tf = tf_name(&raw.to_ascii_uppercase())
            .ok_or_else(|| format!("SYNC_DERIV_TFS item {} ({raw:?}) is not a timeframe", i + 1))?;
        if !out.contains(&tf) {
            out.push(tf);
        }
    }
    Ok(out)
}

/// Deriv symbols keep their case (frxEURUSD), so only blanks are dropped; dedupe and sort.
/// An empty spec returns an empty list: main then uses every active symbol in the hub's groups.
pub fn parse_symbols(spec: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = spec.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if out.is_empty() {
        return Ok(out);
    }
    if let Some(bad) = out.iter().find(|s| s.len() > 40 || !s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')) {
        return Err(format!("SYNC_DERIV_SYMBOLS has an invalid symbol {bad:?}"));
    }
    out.sort();
    out.dedup();
    Ok(out)
}

pub fn parse_pool(spec: &str) -> Result<usize, String> {
    if spec.trim().is_empty() {
        return Ok(DEFAULT_POOL);
    }
    match spec.trim().parse::<usize>() {
        Ok(n) if n >= 1 => Ok(n),
        _ => Err(format!("SYNC_DERIV_POOL must be a whole number of 1 or more, got {spec:?}")),
    }
}

pub fn from_env() -> Result<Config, String> {
    Ok(Config {
        url: std::env::var("SYNC_DERIV_URL").unwrap_or_else(|_| DERIV_URL.to_string()),
        tfs: parse_tfs(&std::env::var("SYNC_DERIV_TFS").unwrap_or_default())?,
        symbols: parse_symbols(&std::env::var("SYNC_DERIV_SYMBOLS").unwrap_or_default())?,
        pool: parse_pool(&std::env::var("SYNC_DERIV_POOL").unwrap_or_default())?,
        demand_lease_secs: parse_secs(
            "SYNC_DERIV_DEMAND_LEASE_SECS",
            &std::env::var("SYNC_DERIV_DEMAND_LEASE_SECS").unwrap_or_default(),
            DEFAULT_DEMAND_LEASE_SECS,
        )?,
        demand_reconcile_secs: parse_secs(
            "SYNC_DERIV_DEMAND_RECONCILE_SECS",
            &std::env::var("SYNC_DERIV_DEMAND_RECONCILE_SECS").unwrap_or_default(),
            DEFAULT_DEMAND_RECONCILE_SECS,
        )?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_pool_refuses_start() {
        assert!(parse_pool("0").is_err());
        assert_eq!(parse_pool("").unwrap(), DEFAULT_POOL);
    }

    #[test]
    fn symbols_keep_their_case_and_empty_means_all_active() {
        assert_eq!(parse_symbols("frxEURUSD, OTC_NDX").unwrap(), vec!["OTC_NDX", "frxEURUSD"]);
        assert!(parse_symbols(" , ").unwrap().is_empty());
    }

    #[test]
    fn a_bad_tf_is_named_by_position() {
        let e = parse_tfs("M1,M7").unwrap_err();
        assert!(e.contains("item 2") && e.contains("M7"), "{e}");
    }

    #[test]
    fn demand_timing_defaults_are_60_and_3_seconds() {
        assert_eq!(parse_secs("X", "", DEFAULT_DEMAND_LEASE_SECS).unwrap(), 60);
        assert_eq!(parse_secs("X", "", DEFAULT_DEMAND_RECONCILE_SECS).unwrap(), 3);
        assert_eq!(parse_secs("X", "120", DEFAULT_DEMAND_LEASE_SECS).unwrap(), 120);
        assert!(parse_secs("X", "0", DEFAULT_DEMAND_LEASE_SECS).is_err());
    }
}
