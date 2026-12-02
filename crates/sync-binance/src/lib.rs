//! sync-binance (15-06): Binance klines fetched at each bar close for the configured crypto
//! symbols, closed bars written to `bars:shared:{tf}:{symbol}` only. The hub reads history from
//! the ring behind SYNC_BINANCE=1; the live aggTrade path stays in the hub.

pub mod budget;
pub mod catalog;
pub mod client;
pub mod config;
pub mod demand;
pub mod jobs;
pub mod schedule;
pub mod sink;
