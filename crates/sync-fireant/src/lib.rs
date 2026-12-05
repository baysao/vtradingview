//! sync-fireant library: the FireAnt client and config (shared by the FireAnt sources),
//! the Redis sink, and the stock daily job. Exposed so integration tests drive the seams
//! with fakes.

pub mod config;
pub mod errors;
pub mod fireant;
pub mod redis_sink;
pub mod sentry;
pub mod stock;
