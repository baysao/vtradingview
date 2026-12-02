//! AC-1: the mapping is pinned and total. Every code from the CONTEXT.md table
//! resolves to exactly one chain; unknown codes return None.

use sync_fireant::mxv::mapping::{
    all_codes, resolve, CHAIN_TABLE, TOTAL_ALIASES, TOTAL_CHAINS, TOTAL_CODES,
};

/// The 57 tradable codes: 29 base chains + 28 distinct alias codes from the owner's
/// table (whose "44" counts single-code cells naming the base itself).
const PINNED_CODES: &[&str] = &[
    "ZL", "ZLE", "MZL", "ZS", "ZSE", "MZS", "XB", "ZM", "ZME", "MZM", "ZW", "ZWA", "MZW", "XW",
    "ZC", "ZCE", "MZC", "XC", "KE", "KWE", "KC", "KCE", "SB", "SBE", "CT", "CTE", "CC", "CCE",
    "LRC", "QW", "HG", "CPE", "MHG", "MQC", "CP2CO", "SI", "SIE", "MQI", "SIL", "SI5CO", "PL",
    "PLE", "PL1NY", "ALI", "TRU", "ZFT", "MPO", "FEF", "LEDZ", "LDKZ", "LZHZ", "LALZ", "LNIZ",
    "LTIZ", "SSC", "SSR", "LHC",
];

#[test]
fn table_is_29_chains_and_57_codes() {
    assert_eq!(CHAIN_TABLE.len(), TOTAL_CHAINS);
    assert_eq!(CHAIN_TABLE.len(), 29);
    assert_eq!(all_codes().count(), TOTAL_CODES);
    assert_eq!(all_codes().count(), 57);
    // The distinct alias set: 28 (the table's "44" counts single-code cells naming the base).
    let mut aliases: usize = 0;
    for c in CHAIN_TABLE {
        aliases += c.aliases.len();
    }
    assert_eq!(aliases, TOTAL_ALIASES);
    assert_eq!(aliases, 28);
}

#[test]
fn every_pinned_code_resolves() {
    for (i, code) in PINNED_CODES.iter().enumerate() {
        let chain = resolve(code).unwrap_or_else(|| panic!("code #{i} ({code}) does not resolve"));
        let expected = chain.code == *code || chain.aliases.contains(code);
        assert!(
            expected,
            "{code} resolves but is not listed under its chain"
        );
    }
}

#[test]
fn the_pinned_set_equals_the_table_set_exactly() {
    let mut table_codes: Vec<&str> = all_codes().collect();
    table_codes.sort_unstable();
    let mut pinned: Vec<&str> = PINNED_CODES.to_vec();
    pinned.sort_unstable();
    assert_eq!(
        table_codes, pinned,
        "table and CONTEXT.md pin must be identical sets"
    );
}

#[test]
fn alias_resolves_to_its_base_chain() {
    // MQI is silver's alias, per the pinned table (COMEX row 14).
    let chain = resolve("MQI").unwrap();
    assert_eq!(chain.code, "SI");
    // MZL mirrors soybean oil.
    assert_eq!(resolve("MZL").unwrap().code, "ZL");
    // CP2CO mirrors copper.
    assert_eq!(resolve("CP2CO").unwrap().code, "HG");
}

/// Every alias with the chain it MUST belong to (the owner's table, row by row).
/// Swapping one alias between chains trips this — the must-not-break guard.
const EXPECTED: &[(&str, &str)] = &[
    ("ZLE", "ZL"),
    ("MZL", "ZL"),
    ("ZSE", "ZS"),
    ("MZS", "ZS"),
    ("XB", "ZS"),
    ("ZME", "ZM"),
    ("MZM", "ZM"),
    ("ZWA", "ZW"),
    ("MZW", "ZW"),
    ("XW", "ZW"),
    ("ZCE", "ZC"),
    ("MZC", "ZC"),
    ("XC", "ZC"),
    ("KWE", "KE"),
    ("KCE", "KC"),
    ("SBE", "SB"),
    ("CTE", "CT"),
    ("CCE", "CC"),
    ("CPE", "HG"),
    ("MHG", "HG"),
    ("MQC", "HG"),
    ("CP2CO", "HG"),
    ("SIE", "SI"),
    ("MQI", "SI"),
    ("SIL", "SI"),
    ("SI5CO", "SI"),
    ("PLE", "PL"),
    ("PL1NY", "PL"),
];

#[test]
fn every_alias_resolves_to_its_named_chain() {
    for (code, base) in EXPECTED {
        let chain = resolve(code).unwrap_or_else(|| panic!("{code} does not resolve"));
        assert_eq!(
            chain.code, *base,
            "alias {code} must belong to {base}, found {}",
            chain.code
        );
    }
}

#[test]
fn unknown_code_returns_none() {
    assert!(resolve("NOPE").is_none());
    assert!(resolve("").is_none());
    assert!(resolve("XAUUSD").is_none());
}

#[test]
fn base_codes_are_unique_across_the_table() {
    let mut codes: Vec<&str> = CHAIN_TABLE.iter().map(|c| c.code).collect();
    let n = codes.len();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), n, "a base code appears twice in the table");
}

#[test]
fn every_code_is_unique_across_the_table() {
    let mut codes: Vec<&str> = all_codes().collect();
    let n = codes.len();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), n, "a code appears under two chains");
}
