//! sync-commodity library: the mapping, FireAnt client, Redis sink, poll loop.
//! Exposed so integration tests drive the seams with fakes.

pub mod config;
pub mod fireant;
pub mod mapping;
pub mod poller;
pub mod redis_sink;
pub mod sentry;
