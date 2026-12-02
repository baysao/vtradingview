//! The pinned MXV mapping: 29 base price chains, 57 tradable MXV codes.
//!
//! The owner's table (fireant.vn/b/dashboard) reads "44 codes gathered into 29 chains":
//! its per-row count covers the "MXV codes attached" cell AS WRITTEN, and for the 16
//! single-code chains that cell names the base code itself (LRC, QW, ALI, TRU, ZFT, MPO,
//! FEF, the LME rows). Distinct alias codes — the multi-code rows' extra contracts —
//! number 28, so the tradable set is 29 + 28 = 57. Only the 29 base chains are polled;
//! the 28 aliases resolve to their base chain's stream (micro/mini/nano share the price).

/// One base price chain and every MXV code that reads its stream.
#[derive(Debug)]
pub struct Chain {
    /// The base contract's MXV code, also the chain id.
    pub code: &'static str,
    pub name: &'static str,
    pub exchange: &'static str,
    /// MXV codes aliasing this chain's price stream (excludes `code` itself).
    pub aliases: &'static [&'static str],
}

/// The 29 chains in table order; the sum of `1 + aliases.len()` over all rows is 44.
pub static CHAIN_TABLE: &[Chain] = &[
    Chain {
        code: "ZL",
        name: "Soybean oil",
        exchange: "CBOT",
        aliases: &["ZLE", "MZL"],
    },
    Chain {
        code: "ZS",
        name: "Soybean",
        exchange: "CBOT",
        aliases: &["ZSE", "MZS", "XB"],
    },
    Chain {
        code: "ZM",
        name: "Soybean meal",
        exchange: "CBOT",
        aliases: &["ZME", "MZM"],
    },
    Chain {
        code: "ZW",
        name: "Wheat SRW Chicago",
        exchange: "CBOT",
        aliases: &["ZWA", "MZW", "XW"],
    },
    Chain {
        code: "ZC",
        name: "Corn",
        exchange: "CBOT",
        aliases: &["ZCE", "MZC", "XC"],
    },
    Chain {
        code: "KE",
        name: "Wheat Kansas HRW",
        exchange: "CBOT",
        aliases: &["KWE"],
    },
    Chain {
        code: "KC",
        name: "Coffee Arabica",
        exchange: "ICE US",
        aliases: &["KCE"],
    },
    Chain {
        code: "SB",
        name: "Sugar 11",
        exchange: "ICE US",
        aliases: &["SBE"],
    },
    Chain {
        code: "CT",
        name: "Cotton",
        exchange: "ICE US",
        aliases: &["CTE"],
    },
    Chain {
        code: "CC",
        name: "Cocoa",
        exchange: "ICE US",
        aliases: &["CCE"],
    },
    Chain {
        code: "LRC",
        name: "Coffee Robusta",
        exchange: "ICE Europe",
        aliases: &[],
    },
    Chain {
        code: "QW",
        name: "White sugar",
        exchange: "ICE Europe",
        aliases: &[],
    },
    Chain {
        code: "HG",
        name: "Copper",
        exchange: "COMEX",
        aliases: &["CPE", "MHG", "MQC", "CP2CO"],
    },
    Chain {
        code: "SI",
        name: "Silver",
        exchange: "COMEX",
        aliases: &["SIE", "MQI", "SIL", "SI5CO"],
    },
    Chain {
        code: "PL",
        name: "Platinum",
        exchange: "NYMEX",
        aliases: &["PLE", "PL1NY"],
    },
    Chain {
        code: "ALI",
        name: "Aluminium",
        exchange: "COMEX",
        aliases: &[],
    },
    Chain {
        code: "TRU",
        name: "Rubber RSS3",
        exchange: "OSE",
        aliases: &[],
    },
    Chain {
        code: "ZFT",
        name: "Rubber TSR20",
        exchange: "SICOM",
        aliases: &[],
    },
    Chain {
        code: "MPO",
        name: "Crude palm oil FCPO",
        exchange: "Bursa Malaysia",
        aliases: &[],
    },
    Chain {
        code: "FEF",
        name: "Iron ore IODEX",
        exchange: "SGX",
        aliases: &[],
    },
    Chain {
        code: "LEDZ",
        name: "Lead LME",
        exchange: "LME",
        aliases: &[],
    },
    Chain {
        code: "LDKZ",
        name: "Copper LME",
        exchange: "LME",
        aliases: &[],
    },
    Chain {
        code: "LZHZ",
        name: "Zinc LME",
        exchange: "LME",
        aliases: &[],
    },
    Chain {
        code: "LALZ",
        name: "Aluminium LME",
        exchange: "LME",
        aliases: &[],
    },
    Chain {
        code: "LNIZ",
        name: "Nickel LME",
        exchange: "LME",
        aliases: &[],
    },
    Chain {
        code: "LTIZ",
        name: "Tin LME",
        exchange: "LME",
        aliases: &[],
    },
    Chain {
        code: "SSC",
        name: "Scrap steel CFR Turkey",
        exchange: "LME",
        aliases: &[],
    },
    Chain {
        code: "SSR",
        name: "Rebar FOB Turkey",
        exchange: "LME",
        aliases: &[],
    },
    Chain {
        code: "LHC",
        name: "HRC FOB China",
        exchange: "LME",
        aliases: &[],
    },
];

/// Total tradable MXV codes across the table (29 base codes + 28 aliases) — must stay 57.
pub const TOTAL_CODES: usize = 57;

/// Distinct alias codes (the owner's "44" counts single-code cells naming the base).
pub const TOTAL_ALIASES: usize = 28;

pub const TOTAL_CHAINS: usize = 29;

/// Resolves any MXV code to its base chain (a code may BE the base chain's code).
pub fn resolve(code: &str) -> Option<&'static Chain> {
    CHAIN_TABLE
        .iter()
        .find(|c| c.code == code || c.aliases.contains(&code))
}

/// Every MXV code in the table: base codes first, then aliases, in table order.
pub fn all_codes() -> impl Iterator<Item = &'static str> {
    CHAIN_TABLE
        .iter()
        .flat_map(|c| std::iter::once(c.code).chain(c.aliases.iter().copied()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_shape_matches_the_pin() {
        assert_eq!(CHAIN_TABLE.len(), TOTAL_CHAINS);
        assert_eq!(all_codes().count(), TOTAL_CODES);
    }

    #[test]
    fn every_code_resolves_to_a_chain() {
        for code in all_codes() {
            let chain = resolve(code).unwrap_or_else(|| panic!("{code} does not resolve"));
            assert!(
                chain.code == code || chain.aliases.contains(&code),
                "{code} resolves to {chain:?} but is not listed under it"
            );
        }
    }
}
