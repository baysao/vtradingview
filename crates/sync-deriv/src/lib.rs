//! sync-deriv (15-08): Deriv candles fetched at each bar close for the configured symbols, closed
//! candles written to `bars:shared:{tf}:{instrument}` only. The instrument comes from the hub's
//! `deriv_symbol_base` (hub-types), so the sync and the hub agree on the key. The hub keeps its
//! live ticks path.

pub mod budget;
pub mod catalog;
pub mod client;
pub mod config;
pub mod demand;
pub mod jobs;
pub mod pool;
pub mod schedule;
pub mod sink;
