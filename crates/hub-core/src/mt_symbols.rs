//! The MT5 symbol-name map (12-02): broker_slug + symbol → canonical instrument, from
//! metatraderVPS/metatrader-broker-symbols. The bars cache keys on the canonical
//! instrument, so ActivTrades GOLD and Afterprime XAUUSD share one XAUUSD ring.
//!
//! The scheduler (spawn_refresh) fetches the three data URLs daily and replaces the
//! mt_symbols table wholesale; a fetch failure keeps yesterday's rows (the map is
//! derived data, never critical path).
//!
//! Traps the source's README names, respected here: the lookup is by (broker_slug,
//! symbol) — never suffix stripping, which would map a dated contract (XAUUSDZ6) or
//! a cent account (EURUSD.c) into the wrong ring. A miss falls back to the symbol
//! as-is; a chart never fails because the map lacks a row.

use crate::db::Db;
use serde::Deserialize;

/// The three data files (the owner pinned these URLs, 2026-11-30).
pub const SYMBOLS_CSV_URL: &str =
    "https://raw.githubusercontent.com/metatraderVPS/metatrader-broker-symbols/refs/heads/main/data/symbols.csv";

/// Owner-pinned deriv mappings (2026-12-01): the CSV lacks Deriv MT5's crypto
/// names (cryBTCUSD, cryETHUSD — no cry* rows contributed), and the frx/cry
/// prefix strip lives in instruments.rs; these explicit pairs survive a CSV
/// refresh and cover the owner's two live charts by name.
pub const PINNED_MAPPINGS: &[(&str, &str, &str)] = &[
    ("deriv", "cryBTCUSD", "BTCUSD"),
    ("deriv", "frxXAUUSD", "XAUUSD"),
];

/// One CSV row (only the columns the map uses).
#[derive(Debug, Deserialize)]
struct SymbolRow {
    broker_slug: String,
    symbol: String,
    canonical: String,
    digits: Option<String>,
    contract_size: Option<String>,
}

/// Replaces the mt_symbols table from the CSV. One transaction: readers never see a
/// half-refreshed map.
pub async fn refresh(db: &Db, http: &reqwest::Client) -> Result<usize, String> {
    let body: String = http
        .get(SYMBOLS_CSV_URL)
        .send()
        .await
        .map_err(|e| format!("fetch failed: {e}"))?
        .text()
        .await
        .map_err(|e| format!("read failed: {e}"))?;
    let mut rows = Vec::new();
    let mut rdr = csv::Reader::from_reader(body.as_bytes());
    for r in rdr.deserialize::<SymbolRow>() {
        let r = r.map_err(|e| format!("row parse failed: {e}"))?;
        rows.push(r);
    }
    let now = crate::db::now_micros();
    let mut tx = db.pool().begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM mt_symbols")
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    for r in &rows {
        sqlx::query(
            "INSERT INTO mt_symbols (broker_slug, symbol, canonical, digits, contract_size, refreshed_at) VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&r.broker_slug)
        .bind(&r.symbol)
        .bind(&r.canonical)
        .bind(r.digits.as_deref().and_then(|d| d.parse::<i64>().ok()))
        .bind(r.contract_size.as_deref().and_then(|c| c.parse::<f64>().ok()))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(rows.len())
}

/// The canonical instrument for a broker symbol: the map's answer, else the symbol
/// unchanged (a miss never invents a name).
pub async fn canonical(db: &Db, broker_slug: &str, symbol: &str) -> Option<String> {
    // The pinned pairs win first: they cover rows the CSV lacks (Deriv's crypto
    // family) and survive every refresh.
    if let Some((_, _, canonical)) = PINNED_MAPPINGS
        .iter()
        .find(|(b, s, _)| *b == broker_slug && *s == symbol)
    {
        return Some(canonical.to_string());
    }
    sqlx::query_scalar::<_, String>(
        "SELECT canonical FROM mt_symbols WHERE broker_slug = $1 AND symbol = $2",
    )
    .bind(broker_slug)
    .bind(symbol)
    .fetch_optional(db.pool())
    .await
    .ok()
    .flatten()
}
