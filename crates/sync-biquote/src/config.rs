//! Settings (15-05 AC-1). The symbol set is `BIQUOTE_SYNC_SYMBOLS` (demand is dropped, per the
//! owner); `BIQUOTE_SYNC_TFS` defaults to every timeframe biquote serves.

use crate::client::{tf_name, ALL_TFS};

pub const DEFAULT_URL: &str = "https://biquote.io/api";

/// A view keeps its symbol demanded for this many seconds (15-05 AC-3).
pub const DEFAULT_DEMAND_LEASE_SECS: i64 = 60;
/// How often the demand set is re-read (15-05 AC-3: a view adds a symbol within one cycle).
pub const DEFAULT_DEMAND_RECONCILE_SECS: i64 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub url: String,
    pub tfs: Vec<&'static str>,
    pub symbols: Vec<String>,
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

/// Parses a comma-separated tf list. Unknown items refuse start, named by position and text.
pub fn parse_tfs(spec: &str) -> Result<Vec<&'static str>, String> {
    if spec.trim().is_empty() {
        return Ok(ALL_TFS.to_vec());
    }
    let mut out = Vec::new();
    for (i, raw) in spec.split(',').map(str::trim).enumerate() {
        let tf = tf_name(&raw.to_ascii_uppercase())
            .ok_or_else(|| format!("BIQUOTE_SYNC_TFS item {} ({raw:?}) is not a timeframe", i + 1))?;
        if !out.contains(&tf) {
            out.push(tf);
        }
    }
    Ok(out)
}

/// Parses the symbol list: uppercased, deduplicated, sorted. Empty refuses start.
pub fn parse_symbols(spec: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = spec
        .split(',')
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .collect();
    if out.is_empty() {
        return Err("BIQUOTE_SYNC_SYMBOLS is empty: no symbols to sync".into());
    }
    if let Some(bad) = out
        .iter()
        .find(|s| s.len() > 24 || !s.chars().all(|c| c.is_ascii_alphanumeric()))
    {
        return Err(format!("BIQUOTE_SYNC_SYMBOLS has an invalid symbol {bad:?}"));
    }
    out.sort();
    out.dedup();
    Ok(out)
}

pub fn from_env() -> Result<Config, String> {
    let url = std::env::var("BIQUOTE_URL").unwrap_or_else(|_| DEFAULT_URL.to_string());
    let tfs = parse_tfs(&std::env::var("BIQUOTE_SYNC_TFS").unwrap_or_default())?;
    let symbols = parse_symbols(&std::env::var("BIQUOTE_SYNC_SYMBOLS").unwrap_or_default())?;
    let demand_lease_secs = parse_secs(
        "BIQUOTE_DEMAND_LEASE_SECS",
        &std::env::var("BIQUOTE_DEMAND_LEASE_SECS").unwrap_or_default(),
        DEFAULT_DEMAND_LEASE_SECS,
    )?;
    let demand_reconcile_secs = parse_secs(
        "BIQUOTE_DEMAND_RECONCILE_SECS",
        &std::env::var("BIQUOTE_DEMAND_RECONCILE_SECS").unwrap_or_default(),
        DEFAULT_DEMAND_RECONCILE_SECS,
    )?;
    Ok(Config { url, tfs, symbols, demand_lease_secs, demand_reconcile_secs })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_tfs_means_every_biquote_timeframe() {
        assert_eq!(parse_tfs("").unwrap(), ALL_TFS.to_vec());
    }

    #[test]
    fn a_bad_tf_is_named_by_position() {
        let e = parse_tfs("M1,M7").unwrap_err();
        assert!(e.contains("item 2") && e.contains("M7"), "{e}");
    }

    #[test]
    fn symbols_are_uppercased_deduped_and_sorted() {
        assert_eq!(parse_symbols("xauusd, EURUSD,xauusd").unwrap(), vec!["EURUSD", "XAUUSD"]);
    }

    #[test]
    fn empty_or_invalid_symbols_refuse_start() {
        assert!(parse_symbols(" , ").is_err());
        assert!(parse_symbols("GOLD-X").is_err());
    }

    #[test]
    fn demand_timing_defaults_are_60_and_3_seconds() {
        assert_eq!(parse_secs("X", "", DEFAULT_DEMAND_LEASE_SECS).unwrap(), 60);
        assert_eq!(parse_secs("X", "", DEFAULT_DEMAND_RECONCILE_SECS).unwrap(), 3);
        assert_eq!(parse_secs("X", "120", DEFAULT_DEMAND_LEASE_SECS).unwrap(), 120);
        assert!(parse_secs("X", "0", DEFAULT_DEMAND_LEASE_SECS).is_err());
    }
}
