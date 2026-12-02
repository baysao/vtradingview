//! `SYNC_DNSE_ACCOUNTS`: `key:secret|key:secret` (15-03 Decision 2, assumed format).
//! Values are never printed: errors name the entry index and the rule, never the text.

use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    pub key: String,
    pub secret: String,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account")
            .field("key", &"<redacted>")
            .field("secret", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountsError {
    pub index: usize,
    pub reason: &'static str,
}

impl fmt::Display for AccountsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SYNC_DNSE_ACCOUNTS entry {}: {}", self.index, self.reason)
    }
}

/// Parses `key:secret|key:secret`. An empty spec, a missing colon, or an empty part refuses start.
pub fn parse_accounts(spec: &str) -> Result<Vec<Account>, AccountsError> {
    if spec.trim().is_empty() {
        return Err(AccountsError {
            index: 0,
            reason: "no accounts configured",
        });
    }
    spec.split('|')
        .enumerate()
        .map(|(index, pair)| {
            let (key, secret) = pair.split_once(':').ok_or(AccountsError {
                index,
                reason: "missing colon between key and secret",
            })?;
            if key.trim().is_empty() || secret.trim().is_empty() {
                return Err(AccountsError {
                    index,
                    reason: "empty key or secret",
                });
            }
            Ok(Account {
                key: key.trim().to_string(),
                secret: secret.trim().to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_two_accounts() {
        let a = parse_accounts("k1:s1|k2:s2").unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[1].key, "k2");
    }

    #[test]
    fn malformed_entry_names_its_index_not_its_value() {
        let e = parse_accounts("k1:s1|broken").unwrap_err();
        assert_eq!(e.index, 1);
        assert!(!e.to_string().contains("broken"));
    }

    #[test]
    fn empty_spec_is_refused() {
        assert!(parse_accounts("  ").is_err());
    }

    #[test]
    fn debug_never_shows_the_secret() {
        let a = parse_accounts("apikey:topsecret").unwrap().remove(0);
        let shown = format!("{a:?}");
        assert!(!shown.contains("topsecret") && !shown.contains("apikey"));
    }
}

/// `SYNC_DNSE_SYMBOLS`: comma-separated tickers, e.g. `FPT,VIC,HPG`. Uppercased, deduplicated,
/// sorted. Each ticker is 1 to 12 ASCII letters or digits; anything else refuses start.
pub fn parse_symbols(spec: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for raw in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let sym = raw.to_ascii_uppercase();
        if sym.len() > 12 || !sym.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(format!("SYNC_DNSE_SYMBOLS has an invalid ticker at position {}", out.len() + 1));
        }
        out.push(sym);
    }
    out.sort();
    out.dedup();
    if out.is_empty() {
        return Err("SYNC_DNSE_SYMBOLS is empty: no tickers to sync".into());
    }
    Ok(out)
}

#[cfg(test)]
mod symbol_tests {
    use super::*;

    #[test]
    fn symbols_are_uppercased_deduped_and_sorted() {
        assert_eq!(parse_symbols("vic, FPT,fpt").unwrap(), vec!["FPT", "VIC"]);
    }

    #[test]
    fn empty_or_invalid_symbols_refuse_start() {
        assert!(parse_symbols(" , ").is_err());
        assert!(parse_symbols("FPT,BAD-ONE").is_err());
    }
}
