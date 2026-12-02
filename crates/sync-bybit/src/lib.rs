//! sync-bybit (15-07): Bybit klines fetched at each bar close for the configured linear symbols,
//! closed bars written to `bars:shared:{tf}:{symbol}` only. The hub keeps its own live
//! publicTrade and tickers paths. Spot, inverse, mark and index klines are not written here.

pub mod budget;
pub mod catalog;
pub mod client;
pub mod config;
pub mod demand;
pub mod jobs;
pub mod schedule;
pub mod sink;
