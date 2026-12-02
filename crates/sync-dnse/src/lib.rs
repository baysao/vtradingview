//! sync-dnse (15-03): DNSE OpenAPI stock bars into the shared ring `bars:shared:{tf}:{symbol}`.
//! Closed and forming bars. The forming candle replaces the ring tail in place (AC-4); it is
//! stored with complete=false until its end has passed (AC-5).

pub mod catalog;
pub mod client;
pub mod config;
pub mod rest;
pub mod signing;
pub mod session;
pub mod sink;
pub mod subscriptions;
pub mod stream;
