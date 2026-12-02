//! sync-biquote (15-05): biquote OHLC bars fetched at each bar close for the configured symbols,
//! written to `bars:shared:{tf}:{symbol}` only. The hub stops its own poll behind BIQUOTE_SYNC=1.

pub mod budget;
pub mod catalog;
pub mod client;
pub mod config;
pub mod demand;
pub mod jobs;
pub mod schedule;
pub mod sink;
