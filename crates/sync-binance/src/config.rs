//! Settings (15-06 AC-1). Symbols default to the hub's crypto list (one list, in hub-types).
//! `SYNC_BINANCE_SYMBOLS` and `SYNC_BINANCE_TFS` override them.

use crate::client::{default_symbols, tf_name, ALL_TFS};

pub const DEFAULT_URL: &str = "https://api.binance.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub url: String,
    pub tfs: Vec<&'static str>,
    pub symbols: Vec<String>,
}

pub fn parse_tfs(spec: &str) -> Result<Vec<&'static str>, String> {
    if spec.trim().is_empty() {
        return Ok(ALL_TFS.to_vec());
    }
    let mut out = Vec::new();
    for (i, raw) in spec.split(',').map(str::trim).enumerate() {
        let tf = tf_name(&raw.to_ascii_uppercase())
            .ok_or_else(|| format!("SYNC_BINANCE_TFS item {} ({raw:?}) is not a timeframe", i + 1))?;
        if !out.contains(&tf) {
            out.push(tf);
        }
    }
    Ok(out)
}

pub fn parse_symbols(spec: &str) -> Result<Vec<String>, String> {
    if spec.trim().is_empty() {
        return Ok(default_symbols());
    }
    let mut out: Vec<String> = spec
        .split(',')
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(bad) = out.iter().find(|s| s.len() > 24 || !s.chars().all(|c| c.is_ascii_alphanumeric())) {
        return Err(format!("SYNC_BINANCE_SYMBOLS has an invalid symbol {bad:?}"));
    }
    out.sort();
    out.dedup();
    Ok(out)
}

pub fn from_env() -> Result<Config, String> {
    Ok(Config {
        url: std::env::var("SYNC_BINANCE_URL").unwrap_or_else(|_| DEFAULT_URL.to_string()),
        tfs: parse_tfs(&std::env::var("SYNC_BINANCE_TFS").unwrap_or_default())?,
        symbols: parse_symbols(&std::env::var("SYNC_BINANCE_SYMBOLS").unwrap_or_default())?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_symbols_mean_the_hub_crypto_list() {
        assert_eq!(parse_symbols("").unwrap().len(), 9);
    }

    #[test]
    fn a_bad_tf_is_named_by_position() {
        let e = parse_tfs("M1,X9").unwrap_err();
        assert!(e.contains("item 2") && e.contains("X9"), "{e}");
    }
}
