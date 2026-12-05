//! The hub-owned symbol catalog (16-01): one background collector fetches every source's symbol
//! list and writes the `symbols:*` sets, the `symbols:meta:*` hashes and the `symbols:group:*`
//! sets the hub's own readers serve (`/api/symbols`, `/api/instruments`, the search bar).
//!
//! Safe-write rule (non-negotiable): a write builds `symbols:{src}:staging` and RENAMEs it over the
//! live set, so a reader sees the old set or the new one, never a partial one. An empty fetch is
//! refused: it never clears a set (a cleared set loses a broker from the search bar and 404s every
//! bars request for its symbols).
//!
//! The layout is the one the retired bash collectors wrote (`mise-tasks/symbols-{seed,refresh,
//! meta}`): exchange upper-cased, kind lower-cased, groups keyed `symbols:group:{src}:{EXCH}:{KIND}`.

use crate::sources::{binance, Sources};
use hub_types::market::{SymbolEntry, SymbolGroup};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::task::JoinHandle;

/// Every source the collector owns, in write order.
pub const SOURCES: [&str; 6] = ["biquote", "binance", "bybit", "deriv", "dnse", "fireant"];

/// The bundled statics: the biquote catalog (13-01, captured 2026-12-01) and the curated DNSE
/// stock list (16-01 Task 2 decision, option-b: seeded from the 2,133-name catalog minus covered
/// warrants and bonds; see docs/hub-symbols.md).
const BIQUOTE_CATALOG: &str = include_str!("feeds/biquote_catalog.json");
const DNSE_CATALOG: &str = include_str!("feeds/dnse_catalog.json");

/// One catalog row: the set member plus the two fields its meta hash carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub symbol: String,
    pub exchange: String,
    pub kind: String,
}

impl Row {
    fn new(symbol: impl Into<String>, exchange: impl Into<String>, kind: impl Into<String>) -> Row {
        Row {
            symbol: symbol.into(),
            exchange: exchange.into().to_uppercase(),
            kind: kind.into().to_lowercase(),
        }
    }
}

/// The set a fetch asks to write, or `None` when the fetch came back empty. Pure: the refusal is
/// the safe-write rule, and this is where it is decided (the caller then never touches Redis).
pub fn set_to_write(names: &[String]) -> Option<&[String]> {
    (!names.is_empty()).then_some(names)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------- static fetchers (pure)

/// The biquote rows: the first column of the pinned catalog, with the row's exchange and type as
/// the meta fields (the bash seed wrote only the set; the meta is additive and unused by readers).
pub fn biquote_rows() -> Result<Vec<Row>, String> {
    let raw: Vec<Vec<serde_json::Value>> =
        serde_json::from_str(BIQUOTE_CATALOG).map_err(|e| format!("biquote catalog: {e}"))?;
    Ok(raw
        .iter()
        .filter_map(|r| {
            let symbol = r.first()?.as_str()?;
            let exchange = r.get(2).and_then(|v| v.as_str()).unwrap_or("");
            let kind = r.get(3).and_then(|v| v.as_str()).unwrap_or("");
            Some(Row::new(symbol, exchange, kind))
        })
        .collect())
}

/// The DNSE rows: `[symbol, exchange, kind]` from the curated bundled list.
pub fn dnse_rows() -> Result<Vec<Row>, String> {
    let raw: Vec<(String, String, String)> =
        serde_json::from_str(DNSE_CATALOG).map_err(|e| format!("dnse catalog: {e}"))?;
    Ok(raw
        .into_iter()
        .map(|(symbol, exchange, kind)| Row::new(symbol, exchange, kind))
        .collect())
}

/// The binance rows: the hub's pinned crypto tickers (the same list the old seed extracted).
pub fn binance_rows() -> Vec<Row> {
    binance::crypto_symbols()
        .iter()
        .map(|e| Row::new(e.ticker(), "BINANCE", SymbolGroup::Crypto.as_str()))
        .collect()
}

/// The bybit rows: every trading market, with the `.MARK` and `.INDEX` variants dropped (the old
/// collector wrote base rows only) and the category as the kind (`linear`, `spot`, `inverse`).
/// The hub's `BYBIT_` namespace prefix is stripped: the set members are the bare wire tickers the
/// retired collector wrote, which is what `symbols:access:bybit` is keyed by (the hub strips the
/// prefix when it stamps a view) and what the sync's priority ranking matches against.
pub fn bybit_rows(list: &[SymbolEntry]) -> Vec<Row> {
    list.iter()
        .filter_map(|e| {
            let ticker = e.ticker();
            if ticker.ends_with(".MARK") || ticker.ends_with(".INDEX") {
                return None;
            }
            let kind = match e.group() {
                SymbolGroup::BybitSpot => "spot",
                SymbolGroup::BybitInverse => "inverse",
                _ => "linear",
            };
            Some(Row::new(
                ticker.strip_prefix("BYBIT_").unwrap_or(ticker),
                "BYBIT",
                kind,
            ))
        })
        .collect()
}

/// The deriv rows: the four markets, with the market name the old collector wrote (the hub's group
/// names are singular; the Redis layout uses the provider's plurals).
pub fn deriv_rows(list: &[SymbolEntry]) -> Vec<Row> {
    list.iter()
        .map(|e| {
            let kind = match e.group() {
                SymbolGroup::Commodity => "commodities",
                SymbolGroup::Forex => "forex",
                SymbolGroup::Indices => "indices",
                SymbolGroup::Crypto => "cryptocurrency",
                other => other.as_str(),
            };
            Row::new(e.ticker(), "DERIV", kind)
        })
        .collect()
}

// ---------------------------------------------------------------- the collector

/// The background writer. Cheap to clone (a connection manager reconnects itself).
#[derive(Clone)]
pub struct Collector {
    conn: ConnectionManager,
    sources: Arc<Sources>,
}

impl Collector {
    pub fn new(conn: ConnectionManager, sources: Arc<Sources>) -> Collector {
        Collector { conn, sources }
    }

    /// First pass immediately, then every `interval`. Spawned, never awaited: boot never blocks on
    /// an upstream (AC-7).
    pub fn spawn(self, interval: Duration) -> JoinHandle<()> {
        tokio::spawn(async move {
            self.wait_until_ready().await;
            self.ensure_caps().await;
            loop {
                self.refresh_all().await;
                tokio::time::sleep(interval).await;
            }
        })
    }

    /// Waits until Redis answers PING. The serve group starts the hub as soon as redis's port
    /// opens, but redis may still be loading its RDB (`BusyLoadingError`); a first pass that
    /// failed there would not retry for a full interval, so the collector waits instead.
    async fn wait_until_ready(&self) {
        let mut conn = self.conn.clone();
        loop {
            let pong: Result<String, redis::RedisError> =
                redis::cmd("PING").query_async(&mut conn).await;
            if pong.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Every source, one at a time. One source's failure logs and never stops the others.
    pub async fn refresh_all(&self) {
        for source in SOURCES {
            if let Err(e) = self.refresh(source).await {
                tracing::warn!(target: "server", "symbol_catalog: {source} refresh failed: {e}");
            }
        }
    }

    /// Fetch one source and write its set and meta. `Ok(())` also covers a skipped source (no
    /// credentials) and an empty fetch (refused, the old set kept).
    pub async fn refresh(&self, source: &str) -> Result<(), String> {
        let Some(rows) = self.fetch(source).await? else {
            return Ok(()); // skipped: the reason was logged where it was decided
        };
        if rows.is_empty() {
            tracing::warn!(target: "server", "symbol_catalog: {source}: refused, empty fetch (previous set kept)");
            return Ok(());
        }
        let names: Vec<String> = rows.iter().map(|r| r.symbol.clone()).collect();
        let written = self.replace_set(source, &names).await?;
        self.write_meta(source, &rows).await?;
        tracing::info!(target: "server", "symbol_catalog: {source}: {written} symbol(s)");
        Ok(())
    }

    async fn fetch(&self, source: &str) -> Result<Option<Vec<Row>>, String> {
        Ok(match source {
            "biquote" => Some(biquote_rows()?),
            "binance" => Some(binance_rows()),
            "dnse" => Some(dnse_rows()?),
            "bybit" => {
                let list = self
                    .sources
                    .bybit_symbols()
                    .await
                    .map_err(|e| e.to_string())?;
                Some(bybit_rows(&list))
            }
            "deriv" => {
                let list = self
                    .sources
                    .deriv_symbols()
                    .await
                    .map_err(|e| e.to_string())?;
                Some(deriv_rows(&list))
            }
            "fireant" => fireant_rows().await?,
            other => return Err(format!("unknown source {other}")),
        })
    }

    /// Replaces `symbols:{source}`: staging + RENAME, batches of 500, an empty list refused. Returns
    /// the live set's cardinality.
    pub async fn replace_set(&self, source: &str, names: &[String]) -> Result<usize, String> {
        let Some(names) = set_to_write(names) else {
            tracing::warn!(target: "server", "symbol_catalog: {source}: refused, empty fetch (previous set kept)");
            return Ok(0);
        };
        let key = format!("symbols:{source}");
        let staging = format!("{key}:staging");
        let mut conn = self.conn.clone();
        let _: usize = conn
            .del(&staging)
            .await
            .map_err(|e| format!("DEL {staging}: {e}"))?;
        for batch in names.chunks(500) {
            let _: usize = redis::cmd("SADD")
                .arg(&staging)
                .arg(batch)
                .query_async(&mut conn)
                .await
                .map_err(|e| format!("SADD {staging}: {e}"))?;
        }
        let _: () = conn
            .rename(&staging, &key)
            .await
            .map_err(|e| format!("RENAME {staging} {key}: {e}"))?;
        let _: () = conn
            .set(format!("{key}:updated_at"), unix_now())
            .await
            .map_err(|e| format!("SET {key}:updated_at: {e}"))?;
        conn.scard(&key)
            .await
            .map_err(|e| format!("SCARD {key}: {e}"))
    }

    /// Writes the meta hashes and the group sets, then deletes what the list dropped (the retired
    /// symbols-meta rule). One pipelined round trip for the writes and the deletes.
    pub async fn write_meta(&self, source: &str, rows: &[Row]) -> Result<(), String> {
        let mut conn = self.conn.clone();
        let meta_prefix = format!("symbols:meta:{source}:");
        let group_prefix = format!("symbols:group:{source}:");
        let old_meta = scan_keys(&mut conn, &format!("{meta_prefix}*")).await?;
        let old_groups = scan_keys(&mut conn, &format!("{group_prefix}*")).await?;

        let mut pipe = redis::pipe();
        let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut keep_meta: HashSet<String> = HashSet::new();
        for row in rows {
            if row.symbol.is_empty() {
                continue;
            }
            // Key by the member verbatim: the reader looks up `symbols:meta:{src}:{member}`, and
            // Deriv's tickers are lower-case (the retired script upper-cased the key, which left
            // its deriv hashes unreachable).
            let symbol = row.symbol.clone();
            let exchange = row.exchange.to_uppercase();
            let kind = row.kind.to_lowercase();
            let key = format!("{meta_prefix}{symbol}");
            pipe.cmd("HSET")
                .arg(&key)
                .arg("exchange")
                .arg(&exchange)
                .arg("kind")
                .arg(&kind)
                .ignore();
            keep_meta.insert(key);
            groups
                .entry(format!("{exchange}:{kind}"))
                .or_default()
                .push(symbol);
        }
        let mut keep_groups: HashSet<String> = HashSet::new();
        for (group, members) in &groups {
            let key = format!("{group_prefix}{group}");
            keep_groups.insert(key.clone());
            pipe.cmd("DEL").arg(format!("{key}:staging")).ignore();
            for chunk in members.chunks(500) {
                pipe.cmd("SADD")
                    .arg(format!("{key}:staging"))
                    .arg(chunk)
                    .ignore();
            }
            pipe.cmd("RENAME")
                .arg(format!("{key}:staging"))
                .arg(&key)
                .ignore();
        }
        for key in old_meta.into_iter().filter(|k| !keep_meta.contains(k)) {
            pipe.cmd("DEL").arg(key).ignore();
        }
        for key in old_groups.into_iter().filter(|k| !keep_groups.contains(k)) {
            pipe.cmd("DEL").arg(key).ignore();
        }
        pipe.query_async::<()>(&mut conn)
            .await
            .map_err(|e| format!("meta/group pipeline for {source}: {e}"))
    }

    /// Creates `symbols:limit:{source}` at 0 only when it is missing (SETNX): a live cap is never
    /// overwritten (AC-5).
    pub async fn ensure_caps(&self) {
        let mut conn = self.conn.clone();
        for source in SOURCES {
            let key = format!("symbols:limit:{source}");
            match conn.set_nx(&key, 0).await {
                Ok(true) => {
                    tracing::info!(target: "server", "symbol_catalog: cap {key} created at 0")
                }
                Ok(false) => {}
                Err(e) => {
                    tracing::warn!(target: "server", "symbol_catalog: cap {key} not created: {e}")
                }
            }
        }
    }
}

/// The FireAnt rows: login + `/instruments` through the sync crate's client, first account only
/// (the retired script's rule). Absent credentials skip the source with one warn line.
async fn fireant_rows() -> Result<Option<Vec<Row>>, String> {
    let spec = match std::env::var("SYNC_FIREANT_ACCOUNTS") {
        Ok(v) if !v.trim().is_empty() => v,
        _ => {
            tracing::warn!(target: "server", "symbol_catalog: fireant skipped: SYNC_FIREANT_ACCOUNTS is not set");
            return Ok(None);
        }
    };
    let accounts = sync_fireant::config::parse_accounts(&spec)
        .map_err(|e| format!("fireant accounts: {e}"))?;
    let Some(first) = accounts.first() else {
        tracing::warn!(target: "server", "symbol_catalog: fireant skipped: no account in SYNC_FIREANT_ACCOUNTS");
        return Ok(None);
    };
    let api =
        sync_fireant::fireant::FireAntApi::new(first.username.clone(), first.password.clone());
    let rows = api
        .instruments()
        .await
        .map_err(|e| format!("fireant instruments: {e}"))?;
    Ok(Some(
        rows.into_iter()
            .map(|i| Row::new(i.symbol, i.exchange, i.kind))
            .collect(),
    ))
}

/// Every key matching `pattern`, by SCAN (never KEYS: a single-writer admin task, but the server
/// may hold thousands of keys).
async fn scan_keys(conn: &mut ConnectionManager, pattern: &str) -> Result<Vec<String>, String> {
    let mut cursor: u64 = 0;
    let mut out = Vec::new();
    loop {
        let (next, keys): (u64, Vec<String>) = redis::cmd("SCAN")
            .arg(cursor)
            .arg("MATCH")
            .arg(pattern)
            .arg("COUNT")
            .arg(1000)
            .query_async(conn)
            .await
            .map_err(|e| format!("SCAN {pattern}: {e}"))?;
        out.extend(keys);
        cursor = next;
        if cursor == 0 {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::Endpoints;
    use hub_types::market::{BybitSymbol, DerivSymbol, Source};

    fn bybit(ticker: &str, group: SymbolGroup) -> SymbolEntry {
        SymbolEntry::Bybit(BybitSymbol {
            ticker: ticker.to_string(),
            name: ticker.to_string(),
            source: Source::Bybit,
            group,
            digits: 2,
        })
    }

    fn deriv(ticker: &str, group: SymbolGroup) -> SymbolEntry {
        SymbolEntry::Deriv(DerivSymbol {
            ticker: ticker.to_string(),
            name: ticker.to_string(),
            source: Source::Deriv,
            group,
            digits: 4,
            open: true,
        })
    }

    #[test]
    fn an_empty_fetch_is_refused() {
        assert!(set_to_write(&[]).is_none(), "empty must never write");
        let names = vec!["FPT".to_string()];
        assert_eq!(set_to_write(&names).map(<[String]>::len), Some(1));
    }

    #[test]
    fn the_dnse_catalog_is_curated() {
        const INDICES: [&str; 6] = ["HNX", "HNX30", "UPCOM", "VN30", "VNINDEX", "VNXALLSHARE"];
        let rows = dnse_rows().expect("bundled dnse catalog parses");
        assert!(rows.len() > 1000, "the list is the VN stock universe");
        for wanted in ["FPT", "HPG", "ACB", "VNM"] {
            assert!(rows.iter().any(|r| r.symbol == wanted), "missing {wanted}");
        }
        // Covered warrants and bonds carry 4+ trailing digits and are 8+ characters long; the
        // curated list excludes them (16-01 Task 2 decision).
        for row in &rows {
            let digits_tail = row
                .symbol
                .chars()
                .rev()
                .take_while(char::is_ascii_digit)
                .count();
            assert!(
                !(row.symbol.len() >= 8 && digits_tail >= 4),
                "non-stock slipped in: {}",
                row.symbol
            );
            // The index codes that stay in the list are the one exception (16-02): `index`.
            let want = if INDICES.contains(&row.symbol.as_str()) {
                "index"
            } else {
                "stock"
            };
            assert_eq!(row.kind, want, "{} kind", row.symbol);
            // DNSE's board codes are mapped to the standard exchange names, so a symbol listed
            // by both brokers merges under one exchange instead of showing STO beside HSX.
            assert!(
                ["HSX", "HNX", "UPCOM"].contains(&row.exchange.as_str()),
                "{} exchange {}",
                row.symbol,
                row.exchange
            );
        }
    }

    #[test]
    fn the_biquote_catalog_parses_to_rows() {
        let rows = biquote_rows().expect("bundled biquote catalog parses");
        assert_eq!(rows.len(), 2093, "the pinned catalog's row count");
        assert!(rows.iter().all(|r| !r.symbol.is_empty()));
    }

    #[test]
    fn bybit_rows_drop_the_mark_and_index_variants() {
        let list = vec![
            bybit("BYBIT_BTCUSDT", SymbolGroup::BybitPerp),
            bybit("BYBIT_BTCUSDT.MARK", SymbolGroup::BybitMark),
            bybit("BYBIT_BTCUSDT.INDEX", SymbolGroup::BybitIndex),
            bybit("BYBIT_S_ETHUSDT", SymbolGroup::BybitSpot),
            bybit("BYBIT_I_XRPUSD", SymbolGroup::BybitInverse),
        ];
        let rows = bybit_rows(&list);
        assert_eq!(
            rows.len(),
            3,
            "base rows only, as the retired collector wrote"
        );
        // The set members are the bare wire tickers: `symbols:access:bybit` is keyed that way, so
        // a prefixed member would never match its view score.
        assert_eq!(rows[0], Row::new("BTCUSDT", "BYBIT", "linear"));
        assert_eq!(rows[1], Row::new("S_ETHUSDT", "BYBIT", "spot"));
        assert_eq!(rows[2], Row::new("I_XRPUSD", "BYBIT", "inverse"));
    }

    #[test]
    fn deriv_rows_keep_the_providers_market_names() {
        let list = vec![
            deriv("frxXAUUSD", SymbolGroup::Commodity),
            deriv("frxEURUSD", SymbolGroup::Forex),
            deriv("cryBTCUSD", SymbolGroup::Crypto),
            deriv("OTC_SPC", SymbolGroup::Indices),
        ];
        let rows = deriv_rows(&list);
        let kinds: Vec<&str> = rows.iter().map(|r| r.kind.as_str()).collect();
        assert_eq!(
            kinds,
            vec!["commodities", "forex", "cryptocurrency", "indices"]
        );
        assert!(rows.iter().all(|r| r.exchange == "DERIV"));
    }

    // ------------------------------------------------------------ Redis-backed cases

    async fn test_conn() -> Option<ConnectionManager> {
        let base = std::env::var("REDIS_TEST_URL")
            .ok()
            .filter(|s| !s.is_empty())?;
        let db = (std::process::id() % 15) + 1;
        let client = redis::Client::open(format!("{base}/{db}")).ok()?;
        client.get_connection_manager().await.ok()
    }

    fn collector(conn: ConnectionManager) -> Collector {
        Collector::new(conn, Arc::new(Sources::new(Endpoints::default())))
    }

    async fn members(conn: &ConnectionManager, key: &str) -> Vec<String> {
        let mut c = conn.clone();
        let mut m: Vec<String> = c.smembers(key).await.unwrap_or_default();
        m.sort();
        m
    }

    #[tokio::test]
    async fn replace_set_refuses_empty_and_keeps_the_old_set() {
        let Some(conn) = test_conn().await else {
            return;
        };
        let src = "t-refuse";
        let c = collector(conn.clone());
        let _: usize = conn.clone().del(format!("symbols:{src}")).await.unwrap();
        c.replace_set(src, &["AAA".into(), "BBB".into()])
            .await
            .unwrap();
        let written = c.replace_set(src, &[]).await.unwrap();
        assert_eq!(written, 0, "an empty fetch writes nothing");
        assert_eq!(
            members(&conn, &format!("symbols:{src}")).await,
            vec!["AAA", "BBB"]
        );
    }

    #[tokio::test]
    async fn replace_set_swaps_and_stamps_updated_at() {
        let Some(conn) = test_conn().await else {
            return;
        };
        let src = "t-swap";
        let c = collector(conn.clone());
        let _: usize = conn.clone().del(format!("symbols:{src}")).await.unwrap();
        c.replace_set(src, &["AAA".into(), "BBB".into()])
            .await
            .unwrap();
        let n = c
            .replace_set(src, &["CCC".into(), "DDD".into(), "EEE".into()])
            .await
            .unwrap();
        assert_eq!(n, 3);
        assert_eq!(
            members(&conn, &format!("symbols:{src}")).await,
            vec!["CCC", "DDD", "EEE"]
        );
        let stamp: Option<i64> = conn
            .clone()
            .get(format!("symbols:{src}:updated_at"))
            .await
            .unwrap();
        assert!(stamp.unwrap_or(0) > 0, "updated_at stamped");
    }

    #[tokio::test]
    async fn setnx_never_overwrites_a_live_cap() {
        let Some(conn) = test_conn().await else {
            return;
        };
        let c = collector(conn.clone());
        let key = "symbols:limit:biquote";
        let _: () = conn.clone().set(key, 100).await.unwrap();
        c.ensure_caps().await;
        let kept: i64 = conn.clone().get(key).await.unwrap();
        assert_eq!(kept, 100, "a live cap survives");
        let _: usize = conn.clone().del(key).await.unwrap();
        c.ensure_caps().await;
        let created: i64 = conn.clone().get(key).await.unwrap();
        assert_eq!(created, 0, "a missing cap is created at 0");
    }

    #[tokio::test]
    async fn meta_keys_keep_the_member_case() {
        let Some(conn) = test_conn().await else {
            return;
        };
        let src = "t-case";
        let c = collector(conn.clone());
        c.write_meta(src, &[Row::new("frxXAUUSD", "deriv", "commodities")])
            .await
            .unwrap();
        // The reader looks up the member verbatim; an upper-cased key would be unreachable.
        let exchange: Option<String> = conn
            .clone()
            .hget(format!("symbols:meta:{src}:frxXAUUSD"), "exchange")
            .await
            .unwrap();
        assert_eq!(exchange.as_deref(), Some("DERIV"));
    }

    #[tokio::test]
    async fn meta_and_groups_are_written_and_dropped_symbols_are_deleted() {
        let Some(conn) = test_conn().await else {
            return;
        };
        let src = "t-meta";
        let c = collector(conn.clone());
        let rows = vec![
            Row::new("AAA", "sto", "stock"),
            Row::new("BBB", "sto", "stock"),
            Row::new("CCC", "upx", "stock"),
        ];
        c.write_meta(src, &rows).await.unwrap();
        let meta: Option<String> = conn
            .clone()
            .hget(format!("symbols:meta:{src}:AAA"), "exchange")
            .await
            .unwrap();
        assert_eq!(meta.as_deref(), Some("STO"));
        assert_eq!(
            members(&conn, &format!("symbols:group:{src}:STO:stock")).await,
            vec!["AAA", "BBB"]
        );
        assert_eq!(
            members(&conn, &format!("symbols:group:{src}:UPX:stock")).await,
            vec!["CCC"]
        );

        // The next list drops BBB and the whole UPX group: both must go.
        c.write_meta(src, &[Row::new("AAA", "sto", "stock")])
            .await
            .unwrap();
        let gone: bool = conn
            .clone()
            .exists(format!("symbols:meta:{src}:BBB"))
            .await
            .unwrap();
        assert!(!gone, "a dropped symbol's meta is deleted");
        let group_gone: bool = conn
            .clone()
            .exists(format!("symbols:group:{src}:UPX:stock"))
            .await
            .unwrap();
        assert!(!group_gone, "a dropped group is deleted");
        assert_eq!(
            members(&conn, &format!("symbols:group:{src}:STO:stock")).await,
            vec!["AAA"]
        );
    }
}
