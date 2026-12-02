//! Per-source request budget (15-04 AC-4): a token bucket shared by every history caller of one
//! source. A 429 halves the rate for 60 s, then the base rate is restored. Millisecond clock is
//! injected so the rules are tested without sleeping.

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
        Budget {
            base: rate_per_s,
            rate: rate_per_s,
            burst,
            tokens: burst,
            last_ms: now_ms,
            halved_until_ms: None,
        }
    }

    fn refill(&mut self, now_ms: i64) {
        if let Some(until) = self.halved_until_ms {
            if now_ms >= until {
                self.rate = self.base;
                self.halved_until_ms = None;
            }
        }
        let elapsed_s = if now_ms > self.last_ms {
            (now_ms - self.last_ms) as f64 / 1000.0
        } else {
            0.0
        };
        let refilled = self.tokens + elapsed_s * self.rate;
        self.tokens = if refilled > self.burst { self.burst } else { refilled };
        self.last_ms = now_ms;
    }

    /// Takes one token when one is available.
    pub fn try_take(&mut self, now_ms: i64) -> bool {
        self.refill(now_ms);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    /// Milliseconds until the next token is due (0 when one is ready now).
    pub fn wait_ms(&self) -> i64 {
        if self.tokens >= 1.0 {
            0
        } else {
            ((1.0 - self.tokens) / self.rate * 1000.0).ceil() as i64
        }
    }

    /// A 429 halves the rate for 60 s, then the base rate is restored.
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
    fn burst_is_spent_then_refill_follows_the_rate() {
        let mut b = Budget::new(2.0, 2.0, 0);
        assert!(b.try_take(0));
        assert!(b.try_take(0));
        assert!(!b.try_take(0));
        assert!(b.wait_ms() > 0);
        assert!(b.try_take(500), "2/s gives one token every 500 ms");
    }

    #[test]
    fn a_429_halves_the_rate_for_sixty_seconds_then_restores_it() {
        let mut b = Budget::new(4.0, 4.0, 0);
        b.on_rate_limited(0);
        assert_eq!(b.rate(), 2.0);
        b.try_take(59_000);
        assert_eq!(b.rate(), 2.0, "still halved before 60 s");
        b.try_take(60_000);
        assert_eq!(b.rate(), 4.0, "restored at 60 s");
    }

    #[test]
    fn tokens_never_exceed_the_burst() {
        let mut b = Budget::new(10.0, 3.0, 0);
        b.try_take(10_000);
        let mut taken = 0;
        while b.try_take(10_000) {
            taken += 1;
        }
        assert!(taken <= 2, "the burst caps the stored tokens");
    }
}
