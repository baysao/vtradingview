//! The origin fetch behind a bar-cache miss (15-17, D-051a): the hub calls the source itself for
//! every wire. deriv, bybit and binance go through the existing REST sources (with their per-source
//! budget), biquote through its REST client, dnse through `sync_dnse::client::fetch_ohlc`, fireant
//! and mxv through the sync-fireant client. Only those public client functions are imported; the
//! syncs' sinks, sessions and demand code are not.
//!
//! D-052: fireant and mxv serve D1 only, and dnse has no H4. Those requests are refused with the
//! cause before any call.

use crate::bars_cache::Freshness;
use crate::market::BarsQuery;
use crate::AppState;
use futures_util::future::BoxFuture;
use hub_types::market::{Bar, Tf};
use std::sync::Arc;

/// How many bars a miss asks the origin for. One stored answer then serves every `limit`.
pub const MISS_LIMIT: usize = 1000;

/// One origin request, built by the route after validation.
#[derive(Clone, Debug)]
pub struct OriginRequest {
    /// `deriv`, `bybit`, `binance`, `biquote`, `dnse`, `fireant` or `mxv`.
    pub wire: String,
    pub ticker: String,
    pub tf: Tf,
    /// Newest bar wanted, epoch milliseconds (zoom-out).
    pub to_ms: Option<i64>,
    /// Oldest bar wanted, epoch seconds (15-18 head refresh: the newest stored bar). `None`: the
    /// origin's full window.
    pub since: Option<i64>,
    /// The parsed query for deriv, bybit and binance.
    pub regular: Option<BarsQuery>,
}

/// The seam the route calls on a miss. Production uses [`LiveOrigin`]; tests count calls.
pub trait OriginFetch: Send + Sync + 'static {
    fn fetch<'a>(
        &'a self,
        st: &'a AppState,
        r: &'a OriginRequest,
    ) -> BoxFuture<'a, Result<Vec<Bar>, String>>;
}

/// Bars from `t` to `now_s`, both ends counted: ceil((now - t) / tf) + 1. Unclamped.
pub fn bars_since(now_s: i64, t: i64, tf: Tf) -> i64 {
    let s = tf.secs();
    (now_s - t).max(0).div_euclid(s) + i64::from((now_s - t).max(0).rem_euclid(s) != 0) + 1
}

/// The bar count a count-only origin is asked for: the full window, or the bars since `since`.
pub fn want(since: Option<i64>, tf: Tf) -> usize {
    match since {
        Some(t) => bars_since(now_s(), t, tf).clamp(1, MISS_LIMIT as i64) as usize,
        None => MISS_LIMIT,
    }
}

/// The refusal for a timeframe the source does not have (D-052), or `None`.
pub fn unsupported(wire: &str, tf: Tf) -> Option<String> {
    match wire {
        "mxv" => crate::feeds::mxv::tf_refusal(tf),
        "fireant" if tf != Tf::D1 => Some(format!(
            "FireAnt has daily bars only; tf {} is not available",
            tf.as_str()
        )),
        "dnse" if tf == Tf::H4 => Some("DNSE has no H4 bars; tf H4 is not available".to_string()),
        _ => None,
    }
}

/// The production origin. Credentials are read once from the environment at boot and never logged.
pub struct LiveOrigin {
    http: reqwest::Client,
    dnse: Option<sync_dnse::config::Account>,
    fireant: Option<Arc<sync_fireant::fireant::FireAntApi>>,
}

impl LiveOrigin {
    /// The first account of `SYNC_DNSE_ACCOUNTS` and of `SYNC_FIREANT_ACCOUNTS` (the variables
    /// the syncs read). A missing or invalid value leaves that source without credentials.
    pub fn from_env() -> Self {
        let dnse = std::env::var("SYNC_DNSE_ACCOUNTS")
            .ok()
            .and_then(|s| sync_dnse::config::parse_accounts(&s).ok())
            .and_then(|v| v.into_iter().next());
        let fireant = std::env::var("SYNC_FIREANT_ACCOUNTS")
            .ok()
            .and_then(|s| sync_fireant::config::parse_accounts(&s).ok())
            .and_then(|v| v.into_iter().next())
            .map(|a| Arc::new(sync_fireant::fireant::FireAntApi::new(a.username, a.password)));
        Self {
            http: reqwest::Client::new(),
            dnse,
            fireant,
        }
    }

    async fn regular(st: &AppState, r: &OriginRequest) -> Result<Vec<Bar>, String> {
        let q = r
            .regular
            .as_ref()
            .ok_or_else(|| format!("no query for source {}", r.wire))?;
        let n = if r.to_ms.is_some() { MISS_LIMIT } else { want(r.since, r.tf) };
        let wide = BarsQuery::new(q.source, q.symbol.clone(), q.tf, n as i64, r.to_ms);
        st.bars
            .get(&wide, Freshness::Fresh)
            .await
            .map(|b| (*b).clone())
            .map_err(|e| e.0)
    }

    async fn dnse(&self, r: &OriginRequest) -> Result<Vec<Bar>, String> {
        let account = self
            .dnse
            .as_ref()
            .ok_or_else(|| "dnse credentials not set (SYNC_DNSE_ACCOUNTS)".to_string())?;
        let to = r.to_ms.map(|ms| ms / 1000).unwrap_or_else(now_s);
        // A trading day is shorter than 24 h: ask for four times the span so 1,000 bars fit.
        let from = r.since.unwrap_or(to - r.tf.secs() * MISS_LIMIT as i64 * 4);
        let raw = sync_dnse::client::fetch_ohlc(
            &self.http,
            account,
            &r.ticker,
            r.tf.as_str(),
            "STOCK",
            from,
            to,
        )
        .await
        .map_err(|e| format!("dnse {} {}: {e}", r.ticker, r.tf.as_str()))?;
        let bars = raw
            .into_iter()
            .map(|b| Bar {
                time: b.ts,
                open: b.o,
                high: b.h,
                low: b.l,
                close: b.c,
                volume: b.v,
            })
            .collect();
        Ok(tail(sorted(bars), MISS_LIMIT))
    }

    async fn fireant(&self, r: &OriginRequest) -> Result<Vec<Bar>, String> {
        use sync_fireant::fireant::FireAnt;
        let api = self
            .fireant
            .as_ref()
            .ok_or_else(|| "fireant credentials not set (SYNC_FIREANT_ACCOUNTS)".to_string())?;
        let to = r
            .to_ms
            .and_then(|ms| chrono::DateTime::from_timestamp(ms / 1000, 0))
            .unwrap_or_else(chrono::Utc::now)
            .date_naive();
        // Calendar days cover weekends and holidays: 1,000 trading rows fit in 1,500 days.
        let from = r
            .since
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
            .map(|d| d.date_naive())
            .unwrap_or(to - chrono::Duration::days(1500));
        let rows = if r.wire == "mxv" {
            let base = crate::feeds::mxv::MxvSource::base_code(&r.ticker);
            api.bars(base, from, to).await
        } else {
            api.history_page(&r.ticker, from, to, 0, MISS_LIMIT).await
        }
        .map_err(|e| format!("{} {} D1: {e}", r.wire, r.ticker))?;
        let bars = rows
            .into_iter()
            .map(|b| Bar {
                time: b
                    .date
                    .and_hms_opt(0, 0, 0)
                    .map(|d| d.and_utc().timestamp())
                    .unwrap_or_default(),
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                volume: b.volume as f64,
            })
            .collect();
        Ok(tail(sorted(bars), MISS_LIMIT))
    }
}

impl OriginFetch for LiveOrigin {
    fn fetch<'a>(
        &'a self,
        st: &'a AppState,
        r: &'a OriginRequest,
    ) -> BoxFuture<'a, Result<Vec<Bar>, String>> {
        Box::pin(async move {
            if let Some(msg) = unsupported(&r.wire, r.tf) {
                return Err(msg);
            }
            match r.wire.as_str() {
                "biquote" => {
                    let client = st.biquote.as_ref().ok_or_else(|| {
                        "biquote is not mounted (no REDIS_URL, or BIQUOTE_ENABLED=0)".to_string()
                    })?;
                    client
                        .ohlc(&r.ticker, r.tf, want(r.since, r.tf))
                        .await
                        .map_err(|e| e.0)
                }
                "dnse" => self.dnse(r).await,
                "fireant" | "mxv" => self.fireant(r).await,
                _ => Self::regular(st, r).await,
            }
        })
    }
}

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Oldest first, one bar per open time.
fn sorted(mut bars: Vec<Bar>) -> Vec<Bar> {
    bars.sort_by_key(|b| b.time);
    bars.dedup_by_key(|b| b.time);
    bars
}

/// The newest `limit` bars of an oldest-first list.
pub fn tail(bars: Vec<Bar>, limit: usize) -> Vec<Bar> {
    if bars.len() <= limit {
        bars
    } else {
        bars[bars.len() - limit..].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fireant_and_mxv_refuse_intraday() {
        for tf in Tf::ALL {
            let fa = unsupported("fireant", tf);
            let mx = unsupported("mxv", tf);
            if tf == Tf::D1 {
                assert!(fa.is_none() && mx.is_none());
            } else {
                assert!(fa.unwrap().contains(tf.as_str()));
                assert!(mx.unwrap().contains(tf.as_str()));
            }
        }
    }

    #[test]
    fn dnse_refuses_h4_only() {
        for tf in Tf::ALL {
            assert_eq!(unsupported("dnse", tf).is_some(), tf == Tf::H4, "{}", tf.as_str());
        }
    }

    #[test]
    fn regular_sources_serve_every_tf() {
        for wire in ["deriv", "bybit", "binance", "biquote"] {
            for tf in Tf::ALL {
                assert!(unsupported(wire, tf).is_none());
            }
        }
    }

    #[test]
    fn bars_since_counts_both_ends_and_rounds_up() {
        assert_eq!(bars_since(1_000, 1_000, Tf::M1), 1);
        assert_eq!(bars_since(1_060, 1_000, Tf::M1), 2);
        assert_eq!(bars_since(1_061, 1_000, Tf::M1), 3);
        assert_eq!(bars_since(1_000 + 86_400 * 3, 1_000, Tf::D1), 4);
        assert_eq!(bars_since(900, 1_000, Tf::M1), 1, "a clock behind the bar asks for the bar");
    }

    #[test]
    fn want_is_clamped_to_the_window() {
        assert_eq!(want(None, Tf::M1), MISS_LIMIT);
        assert_eq!(want(Some(0), Tf::M1), MISS_LIMIT);
        assert_eq!(want(Some(now_s()), Tf::M1), 1);
    }

    #[test]
    fn sorted_dedups_and_orders() {
        let b = |t| Bar { time: t, open: 1.0, high: 1.0, low: 1.0, close: 1.0, volume: 0.0 };
        let out = sorted(vec![b(3), b(1), b(3), b(2)]);
        assert_eq!(out.iter().map(|x| x.time).collect::<Vec<_>>(), vec![1, 2, 3]);
    }
}
