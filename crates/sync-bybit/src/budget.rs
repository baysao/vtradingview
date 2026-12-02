//! The source budget in request WEIGHT (15-06 AC-7). Binance charges weight per request, so a
//! klines call with a small limit costs 1. A 429 halves the rate for 60 s; a 418 is a ban that
//! holds until Retry-After (the caller sets `ban_until_ms`). Millisecond clock injected.

#[derive(Debug, Clone)]
pub struct Budget {
    base: f64,
    rate: f64,
    burst: f64,
    tokens: f64,
    last_ms: i64,
    halved_until_ms: Option<i64>,
    ban_until_ms: Option<i64>,
}

impl Budget {
    pub fn new(weight_per_s: f64, burst: f64, now_ms: i64) -> Budget {
        Budget {
            base: weight_per_s,
            rate: weight_per_s,
            burst,
            tokens: burst,
            last_ms: now_ms,
            halved_until_ms: None,
            ban_until_ms: None,
        }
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

    /// Takes `cost` weight when the bucket has it and no ban is active.
    pub fn try_take(&mut self, now_ms: i64, cost: f64) -> bool {
        if self.ban_until_ms.is_some_and(|until| now_ms < until) {
            return false;
        }
        self.refill(now_ms);
        if self.tokens >= cost {
            self.tokens -= cost;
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

    /// No requests until `until_ms` (a 418 ban).
    pub fn ban_until(&mut self, until_ms: i64) {
        self.ban_until_ms = Some(until_ms);
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weight_is_spent_per_request() {
        let mut b = Budget::new(2.0, 2.0, 0);
        assert!(b.try_take(0, 1.0) && b.try_take(0, 1.0));
        assert!(!b.try_take(0, 1.0));
        assert!(b.try_take(500, 1.0));
    }

    #[test]
    fn a_429_halves_for_sixty_seconds() {
        let mut b = Budget::new(4.0, 4.0, 0);
        b.on_rate_limited(0);
        assert_eq!(b.rate(), 2.0);
        b.try_take(60_000, 0.0);
        assert_eq!(b.rate(), 4.0);
    }

    #[test]
    fn a_418_ban_stops_every_request_until_it_ends() {
        let mut b = Budget::new(10.0, 10.0, 0);
        b.ban_until(30_000);
        assert!(!b.try_take(10_000, 1.0));
        assert!(b.try_take(30_000, 1.0));
    }
}
