//! Settings (15-08 AC-1). `SYNC_DERIV_SYMBOLS` is required: the symbol set is the owner's list
//! (demand is dropped, as for the other syncs). `SYNC_DERIV_TFS` defaults to every timeframe.
//! `SYNC_DERIV_POOL` is the socket cap. Its default (2) is a placeholder until the checkpoint
//! measures it; zero or a bad value refuses start, naming the item.

use crate::client::{tf_name, ALL_TFS};
use crate::pool::DERIV_URL;

pub const DEFAULT_POOL: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub url: String,
    pub tfs: Vec<&'static str>,
    /// Empty means "all active symbols" (resolved at start).
    pub symbols: Vec<String>,
    pub pool: usize,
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
}
