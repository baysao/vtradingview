//! The poll loop: one cycle per interval, chains assigned round-robin across accounts,
//! alias expansion on write, Rustrak capture on failure, old Redis keys never touched.

use std::sync::Arc;

use crate::config::Config;
use crate::fireant::{FireAnt, FireAntError};
use crate::mapping::{self, CHAIN_TABLE};
use crate::redis_sink::{Candle, Meta, Sink};

/// Failure reporting seam — the sentry capture in production, a recorder in tests.
pub trait ErrorSink: Send + Sync {
    fn capture(&self, error: &FireAntError, context: &str);
}

pub struct SentryErrorSink;

impl ErrorSink for SentryErrorSink {
    fn capture(&self, error: &FireAntError, context: &str) {
        // Credentials never ride the message: FireAntError texts carry statuses and
        // snippets only; the context names the chain/account index.
        let message = format!("sync-commodity [{context}]: {error}");
        // stderr mirrors the capture so journctl shows the failure without a Rustrak
        // round-trip (the 11-03 diagnosis needed exactly this).
        eprintln!("{message}");
        crate::sentry::capture_error(&message);
    }
}

/// One account-backed client per account, built by main/tests.
pub type ClientBox = Arc<dyn FireAnt>;

pub struct Poller {
    pub clients: Vec<ClientBox>,
    pub sink: Arc<dyn Sink>,
    pub errors: Arc<dyn ErrorSink>,
}

impl Poller {
    /// Runs one cycle over all chains, then returns. `run_forever` calls this on the
    /// interval. Account assignment: chain i → client `i mod clients.len()`.
    pub async fn run_cycle(&self) -> usize {
        let now = chrono::Utc::now();
        let to = now.date_naive();
        let from = to - chrono::Duration::days(7);
        let synced_at = now.timestamp();
        let mut ok = 0usize;

        for (index, chain) in CHAIN_TABLE.iter().enumerate() {
            if self.clients.is_empty() {
                break;
            }
            let client = &self.clients[index % self.clients.len()];
            let context = format!(
                "chain={} account_index={}",
                chain.code,
                index % self.clients.len()
            );
            match client.bars(chain.code, from, to).await {
                Ok(bars) => {
                    let candles: Vec<Candle> = bars
                        .iter()
                        .map(|b| Candle {
                            ts: b
                                .date
                                .and_hms_opt(0, 0, 0)
                                .map(|d| d.and_utc().timestamp())
                                .unwrap_or_default(),
                            o: b.open,
                            h: b.high,
                            l: b.low,
                            c: b.close,
                            v: b.volume,
                        })
                        .collect();
                    if !candles.is_empty() {
                        let last = candles.last().expect("non-empty checked").clone();
                        if let Err(e) = self.sink.write_bars(chain.code, &candles).await {
                            self.errors.capture(
                                &FireAntError::Transport(e.to_string()),
                                &format!("{context} write_bars"),
                            );
                            continue;
                        }
                        if let Err(e) = self.sink.write_quote(chain.code, last.c, last.ts).await {
                            self.errors.capture(
                                &FireAntError::Transport(e.to_string()),
                                &format!("{context} write_quote"),
                            );
                            continue;
                        }
                    }
                    let meta = Meta {
                        base_chain: chain.code,
                        contract_code: chain.code,
                        exchange: chain.exchange,
                        synced_at,
                    };
                    if let Err(e) = self.sink.write_meta(chain.code, &meta).await {
                        self.errors.capture(
                            &FireAntError::Transport(e.to_string()),
                            &format!("{context} write_meta"),
                        );
                        continue;
                    }
                    // Alias expansion: every alias code mirrors the base stream's keys.
                    for alias in chain.aliases {
                        if !candles.is_empty() {
                            let last = candles.last().expect("non-empty checked").clone();
                            if let Err(e) = self.sink.write_bars(alias, &candles).await {
                                self.errors.capture(
                                    &FireAntError::Transport(e.to_string()),
                                    &format!("{context} alias={alias} write_bars"),
                                );
                                continue;
                            }
                            if let Err(e) = self.sink.write_quote(alias, last.c, last.ts).await {
                                self.errors.capture(
                                    &FireAntError::Transport(e.to_string()),
                                    &format!("{context} alias={alias} write_quote"),
                                );
                                continue;
                            }
                        }
                        let alias_meta = Meta {
                            base_chain: chain.code,
                            contract_code: alias,
                            exchange: chain.exchange,
                            synced_at,
                        };
                        if let Err(e) = self.sink.write_meta(alias, &alias_meta).await {
                            self.errors.capture(
                                &FireAntError::Transport(e.to_string()),
                                &format!("{context} alias={alias} write_meta"),
                            );
                            continue;
                        }
                    }
                    ok += 1;
                }
                Err(e) => self.errors.capture(&e, &context),
            }
        }
        ok
    }

    /// The service loop: interval-driven cycles until cancelled.
    pub async fn run_forever(&self, interval: std::time::Duration) {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            self.run_cycle().await;
        }
    }
}

/// Production entry: build clients from config accounts, connect Redis, loop.
pub async fn run(cfg: Arc<Config>) -> Result<(), String> {
    let clients: Vec<ClientBox> = cfg
        .accounts
        .iter()
        .map(|a| {
            Arc::new(crate::fireant::FireAntApi::new(
                a.username.clone(),
                a.password.clone(),
            )) as ClientBox
        })
        .collect();
    let sink = crate::redis_sink::RedisSink::connect(&cfg.redis_url)
        .await
        .map_err(|e| format!("redis connect failed: {e}"))?;
    let poller = Poller {
        clients,
        sink: Arc::new(sink),
        errors: Arc::new(SentryErrorSink),
    };
    poller
        .run_forever(std::time::Duration::from_secs(cfg.poll_interval_secs))
        .await;
    Ok(())
}

/// Count helper for tests: the number of codes one cycle covers (44).
pub fn codes_per_cycle() -> usize {
    mapping::all_codes().count()
}
