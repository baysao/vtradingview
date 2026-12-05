//! The catalog gate (16-02): `/api/bars` and `/ws` refuse a `(source, symbol)` the hub's symbol
//! catalog does not list, before the bar cache, the demand write or any upstream call. Owner rule
//! (2026-12-04): the server serves only what the search bar offers, and the search bar is built
//! from this catalog.
//!
//! The catalog is the one the 16-01 collector writes: `symbols:{src}` in Redis, and the bundled
//! `BINANCE_CRYPTO` list for Binance, which needs no Redis. The gate only reads it. See
//! `docs/hub-symbols.md`, "Request gate".

use crate::market::redis_bars::RedisBars;
use crate::sources::binance::{bsym_of, CRYPTO};
use axum::http::StatusCode;

/// The wires the gate checks. biquote keeps its own bundled-table gate; the per-user bridge and
/// the order-flow routes are outside it.
pub const GATED: [&str; 5] = ["dnse", "fireant", "bybit", "deriv", "binance"];

/// The set member a request ticker names. Pure.
///
/// - bybit: the request carries the hub's `BYBIT_` prefix and may name a price variant
///   (`BYBIT_ETHUSDT.MARK`); the set stores the bare wire ticker (`ETHUSDT`). The `.MARK` and
///   `.INDEX` variants are synthesized by `/api/instruments` and are never members.
/// - binance: the mapped upstream ticker, so `BTCUSD` and `BTCUSDT` are one market.
/// - every other wire: the ticker verbatim (Deriv's are case-sensitive: `frxXAUUSD`).
pub fn catalog_member(wire: &str, raw: &str) -> String {
    let raw = raw.trim();
    match wire {
        "bybit" => {
            let bare = raw.strip_prefix("BYBIT_").unwrap_or(raw);
            let bare = bare
                .strip_suffix(".MARK")
                .or_else(|| bare.strip_suffix(".INDEX"))
                .unwrap_or(bare);
            bare.to_string()
        }
        "binance" => bsym_of(raw),
        _ => raw.to_string(),
    }
}

/// The outcome of one catalog check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listing {
    /// The catalog lists the symbol.
    Listed,
    /// The catalog is filled and does not list the symbol.
    Unlisted,
    /// The catalog set is empty: the collector has not filled it yet.
    NotLoaded,
    /// Redis answered an error.
    Unreadable(String),
    /// No Redis layer is mounted, so there is no catalog to read. Local mode and the fixture
    /// suites pass; the REST path keeps dnse's own 503 in front of the gate.
    NoCatalog,
}

impl Listing {
    /// The refusal for `/api/bars`: the status and the cause. `None` lets the request through.
    /// The `/ws` path sends the same text, so the two cannot drift.
    pub fn refusal(&self, wire: &str, sym: &str) -> Option<(StatusCode, String)> {
        match self {
            Listing::Listed | Listing::NoCatalog => None,
            Listing::Unlisted => Some((
                StatusCode::NOT_FOUND,
                format!("unknown {wire} symbol '{sym}'"),
            )),
            Listing::NotLoaded => Some((
                StatusCode::SERVICE_UNAVAILABLE,
                format!("{wire} catalog is not loaded yet"),
            )),
            Listing::Unreadable(e) => Some((
                StatusCode::SERVICE_UNAVAILABLE,
                format!("{wire} catalog unreadable: {e}"),
            )),
        }
    }
}

/// Checks `(wire, raw)` against the catalog: the bundled list for Binance, otherwise one
/// pipelined round trip (`SISMEMBER` and `SCARD` on `symbols:{wire}`). A wire outside
/// [`GATED`] is not this gate's business and passes.
pub async fn check(redis: Option<&RedisBars>, wire: &str, raw: &str) -> Listing {
    if !GATED.contains(&wire) {
        return Listing::NoCatalog;
    }
    let member = catalog_member(wire, raw);
    if wire == "binance" {
        return if CRYPTO.iter().any(|&(t, _)| bsym_of(t) == member) {
            Listing::Listed
        } else {
            Listing::Unlisted
        };
    }
    let Some(layer) = redis else {
        return Listing::NoCatalog;
    };
    let key = format!("symbols:{wire}");
    let mut conn = layer.conn.clone();
    let answer: Result<(bool, i64), redis::RedisError> = redis::pipe()
        .cmd("SISMEMBER")
        .arg(&key)
        .arg(&member)
        .cmd("SCARD")
        .arg(&key)
        .query_async(&mut conn)
        .await;
    match answer {
        Ok((true, _)) => Listing::Listed,
        Ok((false, 0)) => Listing::NotLoaded,
        Ok((false, _)) => Listing::Unlisted,
        Err(e) => Listing::Unreadable(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bybit_members_are_the_bare_wire_tickers() {
        for (raw, want) in [
            ("BYBIT_ETHUSDT.MARK", "ETHUSDT"),
            ("BYBIT_ETHUSDT.INDEX", "ETHUSDT"),
            ("BYBIT_S_BTCUSDT", "S_BTCUSDT"),
            ("BYBIT_I_BTCUSD.INDEX", "I_BTCUSD"),
            ("BYBIT_BTC-27MAR26", "BTC-27MAR26"),
            ("BYBIT_DOGEUSDT-29JAN27", "DOGEUSDT-29JAN27"),
            ("BTCUSDT", "BTCUSDT"),
            ("  BYBIT_BTCUSDT.MARK\n", "BTCUSDT"),
            ("BYBIT_S_LTCUSDC", "S_LTCUSDC"),
        ] {
            assert_eq!(catalog_member("bybit", raw), want, "{raw:?}");
        }
    }

    #[test]
    fn the_lookup_never_changes_case() {
        // Deriv's members are case-sensitive (`frxXAUUSD`), so the gate uppercases nothing: a
        // ticker that is not a listed spelling stays unlisted instead of being rewritten.
        assert_eq!(
            catalog_member("bybit", "bybit_ethusdt.mark"),
            "bybit_ethusdt.mark"
        );
        assert_eq!(catalog_member("deriv", "FRXXAUUSD"), "FRXXAUUSD");
    }

    #[test]
    fn binance_members_are_the_mapped_upstream_tickers() {
        for (raw, want) in [
            ("BTCUSD", "BTCUSDT"),
            (" btcusd ", "BTCUSDT"),
            ("BTCUSDT", "BTCUSDT"),
            ("BINANCE:ETHUSD", "ETHUSDT"),
            ("XAUUSD", "PAXGUSDT"),
            ("PAXGUSD", "PAXGUSDT"),
        ] {
            assert_eq!(catalog_member("binance", raw), want, "{raw:?}");
        }
    }

    #[test]
    fn other_wires_keep_the_ticker_verbatim() {
        assert_eq!(catalog_member("deriv", "frxXAUUSD"), "frxXAUUSD");
        assert_eq!(catalog_member("dnse", " FPT "), "FPT");
        assert_eq!(catalog_member("fireant", "FPT "), "FPT");
    }

    #[tokio::test]
    async fn binance_is_gated_by_the_bundled_list_without_redis() {
        for raw in [
            "BTCUSD",
            "btcusd",
            "BTCUSDT",
            "BINANCE:ETHUSD",
            "XAUUSD",
            " PAXGUSD ",
        ] {
            assert_eq!(
                check(None, "binance", raw).await,
                Listing::Listed,
                "{raw:?}"
            );
        }
        for raw in ["DOTUSD", "BTC", "btc usd", ""] {
            assert_eq!(
                check(None, "binance", raw).await,
                Listing::Unlisted,
                "{raw:?}"
            );
        }
    }

    #[tokio::test]
    async fn without_redis_the_other_wires_pass() {
        for wire in ["dnse", "fireant", "bybit", "deriv"] {
            assert_eq!(
                check(None, wire, "NOPE").await,
                Listing::NoCatalog,
                "{wire}"
            );
        }
        // A wire outside the gate is never refused by it.
        assert_eq!(check(None, "biquote", "XAUUSD").await, Listing::NoCatalog);
    }

    #[test]
    fn every_outcome_has_its_own_status_and_text() {
        let refusal = |l: Listing| l.refusal("deriv", "R_10");
        assert_eq!(refusal(Listing::Listed), None);
        assert_eq!(refusal(Listing::NoCatalog), None);
        assert_eq!(
            refusal(Listing::Unlisted),
            Some((
                StatusCode::NOT_FOUND,
                "unknown deriv symbol 'R_10'".to_string()
            ))
        );
        assert_eq!(
            refusal(Listing::NotLoaded),
            Some((
                StatusCode::SERVICE_UNAVAILABLE,
                "deriv catalog is not loaded yet".to_string()
            ))
        );
        assert_eq!(
            refusal(Listing::Unreadable("connection reset".into())),
            Some((
                StatusCode::SERVICE_UNAVAILABLE,
                "deriv catalog unreadable: connection reset".to_string()
            ))
        );
        // dnse's text is the one it had before the gate (tests/dnse_bars.rs pins it).
        assert_eq!(
            Listing::Unlisted.refusal("dnse", "FPT"),
            Some((
                StatusCode::NOT_FOUND,
                "unknown dnse symbol 'FPT'".to_string()
            ))
        );
    }
}
