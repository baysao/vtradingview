//! Source budget (15-05 AC-6): one token bucket for the biquote source. A 429 halves the rate for
//! 60 s, then restores it. Same rules as the hub's `market/budget.rs`; millisecond clock injected.

#[derive(Debug, Clone)]
pub struct Budget {
    base: f64,
    rate: f64,
    burst: f64,
    tokens: f64,
    last_ms: i64,
    halved_until_ms: Option<i64>,
}

impl Budget {
    pub fn new(rate_per_s: f64, burst: f64, now_ms: i64) -> Budget {
        Budget { base: rate_per_s, rate: rate_per_s, burst, tokens: burst, last_ms: now_ms, halved_until_ms: None }
    }

    fn refill(&mut self, now_ms: i64) {
        if let Some(until) = self.halved_until_ms {
            if now_ms >= until {
                self.rate = self.base;
                self.halved_until_ms = None;
            }
        }
        let elapsed_s = if now_ms > self.last_ms { (now_ms - self.last_ms) as f64 / 1000.0 } else { 0.0 };
        let refilled = self.tokens + elapsed_s * self.rate;
        self.tokens = if refilled > self.burst { self.burst } else { refilled };
        self.last_ms = now_ms;
    }

    pub fn try_take(&mut self, now_ms: i64) -> bool {
        self.refill(now_ms);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    pub fn on_rate_limited(&mut self, now_ms: i64) {
        self.refill(now_ms);
        self.rate = self.base / 2.0;
        self.halved_until_ms = Some(now_ms + 60_000);
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_is_spent_then_refills() {
        let mut b = Budget::new(2.0, 2.0, 0);
        assert!(b.try_take(0) && b.try_take(0));
        assert!(!b.try_take(0));
        assert!(b.try_take(500));
    }

    #[test]
    fn a_429_halves_for_sixty_seconds_then_restores() {
        let mut b = Budget::new(4.0, 4.0, 0);
        b.on_rate_limited(0);
        assert_eq!(b.rate(), 2.0);
        b.try_take(59_000);
        assert_eq!(b.rate(), 2.0);
        b.try_take(60_000);
        assert_eq!(b.rate(), 4.0);
    }
}
