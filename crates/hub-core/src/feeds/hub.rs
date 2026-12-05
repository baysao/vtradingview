//! The thin async shell around `HubState`: subscribe, socket permits, the sweeper, health.

use super::state::{Frame, HubState, Limits, Refusal};
use super::upstream;
use crate::bars_cache::{BarsCache, Freshness};
use crate::clock::Clock;
use crate::market::{BarsQuery, Ticker};
use crate::sources::{self, Endpoints, UpstreamKey};
use hub_types::health::HealthResponse;
use hub_types::market::{Source, Tf};
use hub_types::ws::ServerMsg;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::time::Instant;

/// What a browser asked for, already parsed (source fallback applied, tf validated).
#[derive(Clone, Debug)]
pub struct Wanted {
    pub source: Source,
    pub symbol: String,
    pub tf: Tf,
    /// 07-03 (D-032a): the `bridge` field, verbatim. `None` is every pre-07-03 subscribe: the
    /// Binance path bit for bit. The string is validated at subscribe time, where the state
    /// can check it (a uuid the session owns, or `local` when auth is off), not in the pure
    /// parser.
    pub bridge: Option<String>,
    /// 13-01: the subscribe said `source:"biquote"`. D-009 parity: unknown sources still
    /// fall back to Binance; only ws.rs's biquote branch reads this.
    pub biquote: bool,
}

#[derive(Clone)]
pub struct FeedHub {
    inner: Arc<Inner>,
}

/// Closed bars waiting for the shared-ring write (instrument, tf, bar). Bounded; dropped when full.
type LiveTx = tokio::sync::mpsc::Sender<(String, Tf, hub_types::market::Bar)>;

/// Closed bars dropped because the write-behind queue was full (15-04 AC-1: never block the feed).
pub static LIVE_DROPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct Inner {
    state: Mutex<HubState>,
    /// The live write-behind (SHARED_CACHE_LIVE=1 and a Redis layer): present or absent for the process.
    live_tx: Option<LiveTx>,
    bars: BarsCache,
    /// The smart tick cache (12-02): present iff REDIS_URL was set at boot.
    redis_bars: Option<crate::market::redis_bars::RedisBars>,
    /// The symbol-map rules (12-03): the config chain for the shared-ring key.
    symbol_map: Vec<(String, String)>,
    clock: Clock,
    endpoints: Endpoints,
}

/// Serializes once; every viewer gets a reference-counted copy.
pub fn frame(msg: &ServerMsg) -> Frame {
    Frame::from(
        serde_json::to_string(msg)
            .unwrap_or_else(|_| r#"{"type":"error","msg":"serialize"}"#.to_string()),
    )
}

impl FeedHub {
    pub fn new(
        limits: Limits,
        bars: BarsCache,
        clock: Clock,
        endpoints: Endpoints,
        redis_bars: Option<crate::market::redis_bars::RedisBars>,
        symbol_map: Vec<(String, String)>,
    ) -> FeedHub {
        let live = std::env::var("SHARED_CACHE_LIVE").as_deref() == Ok("1");
        let mut state = HubState::new(limits);
        state.set_collect_closed(live && redis_bars.is_some());
        let live_tx = match (live, redis_bars.clone()) {
            (true, Some(layer)) => {
                let (tx, mut rx) = tokio::sync::mpsc::channel::<(String, Tf, hub_types::market::Bar)>(1024);
                tokio::spawn(async move {
                    while let Some((instrument, tf, bar)) = rx.recv().await {
                        if let Err(e) = layer.record_shared(tf, &instrument, &[bar]).await {
                            tracing::warn!(target: "feed", every = 30, "shared ring write failed: {e}");
                        }
                    }
                });
                Some(tx)
            }
            _ => None,
        };
        FeedHub {
            inner: Arc::new(Inner {
                state: Mutex::new(state),
                live_tx,
                bars,
                redis_bars,
                symbol_map,
                clock,
                endpoints,
            }),
        }
    }

    /// Hands closed bars to the write-behind. Never blocks: a full queue drops the bar and counts it.
    pub(crate) fn publish_closed(&self, closed: Vec<super::state::ClosedBar>) {
        let Some(tx) = &self.inner.live_tx else { return };
        for c in closed {
            let base = crate::apply_symbol_map(&self.inner.symbol_map, c.symbol.as_str());
            let instrument = match c.source {
                Source::Deriv => crate::market::instruments::deriv_symbol_base(&base),
                _ => base,
            };
            if tx.try_send((instrument, c.tf, c.bar)).is_err() {
                LIVE_DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, HubState> {
        self.inner.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn clock(&self) -> &Clock {
        &self.inner.clock
    }

    /// Counts a socket for the client IP (RAII). `loopback_peer` exempts it while auth is off.
    pub fn admit_socket(&self, ip: IpAddr, loopback_peer: bool) -> Result<SocketPermit, Refusal> {
        let counted = self.lock().admit_socket(ip, loopback_peer)?;
        Ok(SocketPermit {
            hub: self.clone(),
            ip: counted.then_some(ip),
        })
    }

    /// History, capacity, join and seed in one call. History is fetched before the join, so a
    /// symbol whose history fails never takes a capacity slot.
    /// The stored shared ring for a ticker, when it is Stale (aged but present). Used only on
    /// upstream failure (15-04 AC-5). Fresh rings are handled before the upstream call.
    async fn stale_ring(&self, source: Source, tf: Tf, ticker: &Ticker) -> Option<Vec<hub_types::market::Bar>> {
        let layer = self.inner.redis_bars.as_ref()?;
        let base = crate::apply_symbol_map(&self.inner.symbol_map, ticker.as_str());
        let instrument = match source {
            Source::Deriv => crate::market::instruments::deriv_symbol_base(&base),
            _ => base,
        };
        match layer.read_shared(tf, &instrument).await {
            Ok(crate::market::redis_bars::ReadOutcome::Stale(ring)) => Some(ring),
            _ => None,
        }
    }

    pub async fn subscribe(&self, want: Wanted) -> Result<Subscription, Refusal> {
        let source = want.source;
        let history_err =
            |e: String| Refusal::History(format!("{} history failed: {e}", source.display()));
        let ticker = Ticker::parse(source, &want.symbol).map_err(|e| history_err(e.0))?;
        // The catalog gate (16-02): a symbol the catalog does not list is refused before the
        // demand write, the cache and the upstream.
        let listing = crate::market::catalog_gate::check(
            self.inner.redis_bars.as_ref(),
            source.as_str(),
            &want.symbol,
        )
        .await;
        if let Some((_, text)) = listing.refusal(source.as_str(), &want.symbol) {
            return Err(Refusal::Unlisted(text));
        }
        // An open live subscription is a view: it is demand for the syncs (15-05).
        if let Some(layer) = &self.inner.redis_bars {
            layer
                .touch_demand(source.as_str(), want.tf, ticker.as_str())
                .await;
        }
        let key = UpstreamKey {
            source,
            symbol: ticker.clone(),
        };
        let fresh = if self.lock().has_series(&key, want.tf) {
            Freshness::Cached
        } else {
            Freshness::Fresh
        };
        let q = BarsQuery::new(source, ticker.clone(), want.tf, 1000, None);
        // The smart tick cache (12-02): a Fresh ring seeds the chart without the
        // upstream; a Miss goes upstream and records back into the ring.
        if let Some(layer) = &self.inner.redis_bars {
            let instrument = crate::apply_symbol_map(&self.inner.symbol_map, ticker.as_str());
            let instrument = match source {
                Source::Deriv => crate::market::instruments::deriv_symbol_base(&instrument),
                _ => instrument,
            };
            if let Ok(crate::market::redis_bars::ReadOutcome::Fresh(ring)) =
                layer.read_shared(want.tf, &instrument).await
            {
                let plan = sources::live_plan(&key, &self.inner.endpoints);
                let joined = self.lock().join(
                    &key,
                    plan.rules,
                    want.tf,
                    ring.last().copied(),
                    Instant::now(),
                )?;
                if let Some(start) = joined.start {
                    let hub = self.clone();
                    tokio::spawn(upstream::run(hub, start, plan));
                    tracing::info!(target: "feed", src = %source, "{key}: upstream opened (cache seed)");
                }
                let symbol = match source {
                    Source::Binance => ticker.as_str().to_string(),
                    Source::Bybit | Source::Deriv => want.symbol.clone(),
                };
                let history = frame(&ServerMsg::History {
                    bars: ring,
                    source: source.as_str().to_string(),
                    symbol,
                    tf: want.tf.as_str().to_string(),
                });
                return Ok(Subscription {
                    hub: self.clone(),
                    key,
                    epoch: joined.epoch,
                    tf: want.tf,
                    rx: joined.rx,
                    history: Some(history),
                    notice: joined.notice,
                });
            }
        }
        let bars = match self.inner.bars.get(&q, fresh).await {
            Ok(bars) => bars,
            Err(e) => match self.stale_ring(source, want.tf, &ticker).await {
                // Stale-on-error (15-04 AC-5): the aged shared ring seeds the subscribe.
                Some(ring) => {
                    tracing::warn!(target: "feed", src = %source, "{key}: upstream failed, serving stale ring: {}", e.0);
                    Arc::new(ring)
                }
                None => return Err(history_err(e.0)),
            },
        };
        if let Some(layer) = &self.inner.redis_bars {
            let base = crate::apply_symbol_map(&self.inner.symbol_map, ticker.as_str());
            let instrument = match source {
                Source::Deriv => crate::market::instruments::deriv_symbol_base(&base),
                _ => base,
            };
            layer.record_shared_closed(want.tf, &instrument, &bars).await.ok();
        }
        let plan = sources::live_plan(&key, &self.inner.endpoints);
        let joined = self.lock().join(
            &key,
            plan.rules,
            want.tf,
            bars.last().copied(),
            Instant::now(),
        )?;
        if let Some(start) = joined.start {
            let hub = self.clone();
            tokio::spawn(upstream::run(hub, start, plan));
            tracing::info!(target: "feed", src = %source, "{key}: upstream opened");
        }
        // Binance reports the mapped symbol, Bybit and Deriv echo the request (Python parity).
        let symbol = match source {
            Source::Binance => ticker.as_str().to_string(),
            Source::Bybit | Source::Deriv => want.symbol.clone(),
        };
        let history = frame(&ServerMsg::History {
            bars: bars.to_vec(),
            source: source.as_str().to_string(),
            symbol,
            tf: want.tf.as_str().to_string(),
        });
        Ok(Subscription {
            hub: self.clone(),
            key,
            epoch: joined.epoch,
            tf: want.tf,
            rx: joined.rx,
            history: Some(history),
            notice: joined.notice,
        })
    }

    /// `/api/health`.
    pub fn health(&self) -> HealthResponse {
        let now = self.inner.clock.true_now_ms() as i64;
        let view = self.lock().view(now, false);
        HealthResponse {
            clock_offset_ms: self.inner.clock.offset_ms(),
            feeds: view
                .upstreams
                .into_iter()
                .map(|u| (u.key.to_string(), u.health))
                .collect(),
        }
    }

    /// A copy of the feed state for the feed log (01-03).
    pub fn view(&self, with_lags: bool) -> super::state::FeedView {
        let now = self.inner.clock.true_now_ms() as i64;
        self.lock().view(now, with_lags)
    }

    /// Removes upstreams whose grace ran out, every second.
    pub fn spawn_sweeper(&self) -> tokio::task::JoinHandle<()> {
        let hub = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tick.tick().await;
                for k in hub.lock().sweep(Instant::now()) {
                    tracing::info!(target: "feed", src = %k.source, "{k}: upstream closed after 60 s without viewers");
                }
            }
        })
    }
}

/// Proof that a socket was admitted; dropping it frees the per-IP slot.
pub struct SocketPermit {
    hub: FeedHub,
    ip: Option<IpAddr>,
}

impl Drop for SocketPermit {
    fn drop(&mut self) {
        if let Some(ip) = self.ip {
            self.hub.lock().release_socket(ip);
        }
    }
}

/// One viewer's stream: `history` first, the link notice if the link is down, then live frames.
/// Dropping it leaves the series.
pub struct Subscription {
    hub: FeedHub,
    key: UpstreamKey,
    epoch: u64,
    tf: Tf,
    rx: broadcast::Receiver<Frame>,
    history: Option<Frame>,
    notice: Option<Frame>,
}

impl Subscription {
    /// The next frame, or `None` when the upstream is gone. A slow viewer skips frames.
    pub async fn next(&mut self) -> Option<Frame> {
        if let Some(h) = self.history.take() {
            return Some(h);
        }
        if let Some(n) = self.notice.take() {
            return Some(n);
        }
        loop {
            match self.rx.recv().await {
                Ok(f) => return Some(f),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.hub
            .lock()
            .leave(&self.key, self.epoch, self.tf, Instant::now());
    }
}
