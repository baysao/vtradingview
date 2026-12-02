//! sync-fireant library: the FireAnt client and config (shared by every FireAnt source),
//! then one module per source. `mxv` is the commodity feed; a stock source goes beside it.
//! Exposed so integration tests drive the seams with fakes.

pub mod config;
pub mod fireant;
pub mod mxv;
pub mod sentry;
pub mod stock;
