//! Settings (15-07 AC-1). `SYNC_BYBIT_SYMBOLS` is required: there is no shared Bybit list to
//! default to, and an empty list refuses start. `SYNC_BYBIT_TFS` defaults to all seven timeframes.

use crate::client::{tf_name, ALL_TFS};

pub const DEFAULT_URL: &str = "https://api.bybit.com";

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
            .ok_or_else(|| format!("SYNC_BYBIT_TFS item {} ({raw:?}) is not a timeframe", i + 1))?;
        if !out.contains(&tf) {
            out.push(tf);
        }
    }
    Ok(out)
}

/// Hub ticker forms, uppercased, deduplicated, sorted: `BTCUSDT` (linear trade), `S_BTCUSDT` (spot),
/// `I_BTCUSD` (inverse), `BTCUSDT.MARK`, `BTCUSDT.INDEX`. A leading `BYBIT_` is stripped, since the
/// shared key adds it back. Every category and kind is accepted (scope decision, 15-07).
pub fn parse_symbols(spec: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = spec
        .split(',')
        .map(|s| s.trim().to_ascii_uppercase())
        .map(|s| s.strip_prefix("BYBIT_").map(str::to_string).unwrap_or(s))
        .filter(|s| !s.is_empty())
        .collect();
    if out.is_empty() {
        return Err("SYNC_BYBIT_SYMBOLS is empty: no symbols to sync".into());
    }
    if let Some(bad) = out.iter().find(|s| s.len() > 40 || !s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))) {
        return Err(format!("SYNC_BYBIT_SYMBOLS has an invalid symbol {bad:?}"));
    }
    out.sort();
    out.dedup();
    Ok(out)
}

pub fn from_env() -> Result<Config, String> {
    Ok(Config {
        url: std::env::var("SYNC_BYBIT_URL").unwrap_or_else(|_| DEFAULT_URL.to_string()),
        tfs: parse_tfs(&std::env::var("SYNC_BYBIT_TFS").unwrap_or_default())?,
        symbols: parse_symbols(&std::env::var("SYNC_BYBIT_SYMBOLS").unwrap_or_default())?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_symbols_refuse_start() {
        assert!(parse_symbols(" , ").is_err());
    }

    #[test]
    fn hub_ticker_forms_are_accepted_and_the_prefix_is_stripped() {
        assert_eq!(
            parse_symbols("BYBIT_S_BTCUSDT, btcusdt.mark, I_BTCUSD.INDEX").unwrap(),
            vec!["BTCUSDT.MARK", "I_BTCUSD.INDEX", "S_BTCUSDT"]
        );
    }
}
