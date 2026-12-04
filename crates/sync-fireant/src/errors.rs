//! Failure reporting for the sync jobs: Rustrak capture in production, a recorder in tests.

use crate::fireant::FireAntError;

pub trait ErrorSink: Send + Sync {
    fn capture(&self, error: &FireAntError, context: &str);
}

pub struct SentryErrorSink;

impl ErrorSink for SentryErrorSink {
    fn capture(&self, error: &FireAntError, context: &str) {
        // Credentials never ride the message: FireAntError texts carry statuses and
        // snippets only; the context names the symbol/account index.
        let message = format!("sync-fireant [{context}]: {error}");
        // stderr mirrors the capture so journctl shows the failure without a Rustrak
        // round-trip (the 11-03 diagnosis needed exactly this).
        eprintln!("{message}");
        crate::sentry::capture_error(&message);
    }
}
