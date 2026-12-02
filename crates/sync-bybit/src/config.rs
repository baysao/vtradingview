//! Settings (15-07 AC-1). `SYNC_BYBIT_SYMBOLS` is required: there is no shared Bybit list to
//! default to, and an empty list refuses start. `SYNC_BYBIT_TFS` defaults to all seven timeframes.

use crate::client::{tf_name, ALL_TFS};

pub const DEFAULT_URL: &str = "https://api.bybit.com";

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
        demand_lease_secs: parse_secs(
            "SYNC_BYBIT_DEMAND_LEASE_SECS",
            &std::env::var("SYNC_BYBIT_DEMAND_LEASE_SECS").unwrap_or_default(),
            DEFAULT_DEMAND_LEASE_SECS,
        )?,
        demand_reconcile_secs: parse_secs(
            "SYNC_BYBIT_DEMAND_RECONCILE_SECS",
            &std::env::var("SYNC_BYBIT_DEMAND_RECONCILE_SECS").unwrap_or_default(),
            DEFAULT_DEMAND_RECONCILE_SECS,
        )?,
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

    #[test]
    fn demand_timing_defaults_are_60_and_3_seconds() {
        assert_eq!(parse_secs("X", "", DEFAULT_DEMAND_LEASE_SECS).unwrap(), 60);
        assert_eq!(parse_secs("X", "", DEFAULT_DEMAND_RECONCILE_SECS).unwrap(), 3);
        assert_eq!(parse_secs("X", "120", DEFAULT_DEMAND_LEASE_SECS).unwrap(), 120);
        assert!(parse_secs("X", "0", DEFAULT_DEMAND_LEASE_SECS).is_err());
    }
}
