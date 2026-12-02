//! Subscription diff, REST token bucket and forming-write throttle (15-03 Task 4, demand
//! dropped). The symbol set comes from configuration, not from a Redis demand key, so no key
//! other than `bars:shared:{tf}:{symbol}` is read or written. Pure logic, tested with an
//! injected clock.

use std::collections::{BTreeSet, HashMap};

/// The change needed to go from `current` to `desired`: (to subscribe, to unsubscribe).
pub fn diff(current: &BTreeSet<String>, desired: &BTreeSet<String>) -> (Vec<String>, Vec<String>) {
    let subscribe = desired.difference(current).cloned().collect();
    let unsubscribe = current.difference(desired).cloned().collect();
    (subscribe, unsubscribe)
}

/// Token bucket for REST calls, shared by every caller of the source (AC-11).
#[derive(Debug, Clone)]
pub struct Bucket {
    base_rate: f64,
    rate: f64,
    burst: f64,
    tokens: f64,
    last: i64,
    halved_until: Option<i64>,
}

impl Bucket {
    pub fn new(rate: f64, burst: f64, now: i64) -> Self {
        Self { base_rate: rate, rate, burst, tokens: burst, last: now, halved_until: None }
    }

    /// Adds tokens for the time since the last call, and restores the rate when the halving ends.
    fn refill(&mut self, now: i64) {
        if let Some(until) = self.halved_until {
            if now >= until {
                self.rate = self.base_rate;
                self.halved_until = None;
            }
        }
        let elapsed = if now > self.last { (now - self.last) as f64 } else { 0.0 };
        let refilled = self.tokens + elapsed * self.rate;
        self.tokens = if refilled > self.burst { self.burst } else { refilled };
        self.last = now;
    }

    /// Takes one token if available. False means the caller must wait.
    pub fn try_take(&mut self, now: i64) -> bool {
        self.refill(now);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    /// A 429 halves the rate for 60 s, then the base rate is restored (AC-11).
    pub fn on_rate_limited(&mut self, now: i64) {
        self.refill(now);
        self.rate = self.base_rate / 2.0;
        self.halved_until = Some(now + 60);
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }
}

/// Allows at most one forming write per symbol per `min_gap_ms` (AC-2 of 15-03 Task 4).
#[derive(Debug, Default)]
pub struct Throttle {
    last: HashMap<String, i64>,
}

impl Throttle {
    /// True when a write for `symbol` may happen at `now_ms`. Records the write when it returns true.
    pub fn allow(&mut self, symbol: &str, now_ms: i64, min_gap_ms: i64) -> bool {
        match self.last.get(symbol) {
            Some(prev) if now_ms - prev < min_gap_ms => false,
            _ => {
                self.last.insert(symbol.to_string(), now_ms);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_gives_one_subscribe_and_one_unsubscribe_batch() {
        let cur: BTreeSet<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        let want: BTreeSet<String> = ["b", "c"].iter().map(|s| s.to_string()).collect();
        let (sub, unsub) = diff(&cur, &want);
        assert_eq!(sub, vec!["c".to_string()]);
        assert_eq!(unsub, vec!["a".to_string()]);
    }

    #[test]
    fn bucket_spends_its_burst_then_waits_for_refill() {
        let mut b = Bucket::new(2.0, 2.0, 0);
        assert!(b.try_take(0));
        assert!(b.try_take(0));
        assert!(!b.try_take(0));
        assert!(b.try_take(1));
    }

    #[test]
    fn a_429_halves_the_rate_for_sixty_seconds_then_restores_it() {
        let mut b = Bucket::new(2.0, 2.0, 0);
        b.on_rate_limited(0);
        assert_eq!(b.rate(), 1.0);
        b.try_take(30);
        assert_eq!(b.rate(), 1.0);
        b.try_take(60);
        assert_eq!(b.rate(), 2.0);
    }

    #[test]
    fn throttle_allows_one_write_per_gap() {
        let mut t = Throttle::default();
        assert!(t.allow("FPT", 0, 1000));
        assert!(!t.allow("FPT", 500, 1000));
        assert!(t.allow("FPT", 1000, 1000));
        assert!(t.allow("VIC", 500, 1000));
    }
}
