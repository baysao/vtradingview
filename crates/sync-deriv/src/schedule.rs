//! Close-driven schedule (15-06 AC-2, same rule as biquote): each (symbol, tf) fetches once at the next bar close plus
//! a jitter, not on a fixed tick. Pure and fake-clock testable: `now` is epoch seconds.

use crate::client::granularity as tf_seconds;

/// Default jitter after a close, in seconds (AC-2).
pub const JITTER_SECS: i64 = 2;

/// The first bar close strictly after `now`. Bars are aligned to multiples of the timeframe.
pub fn next_close(now: i64, tf: &str) -> Option<i64> {
    let dur = tf_seconds(tf)?;
    Some((now.div_euclid(dur) + 1) * dur)
}

/// When to fetch next: the next close plus the jitter.
pub fn next_fetch(now: i64, tf: &str) -> Option<i64> {
    next_close(now, tf).map(|c| c + JITTER_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m1_fetches_once_per_minute_after_the_close() {
        // 19:15:30 is inside the 19:15 bar, which closes at 19:16:00 (1796066160).
        assert_eq!(next_close(1_796_066_130, "M1"), Some(1_796_066_160));
        assert_eq!(next_fetch(1_796_066_130, "M1"), Some(1_796_066_162));
    }

    #[test]
    fn a_time_exactly_on_a_close_waits_for_the_next_one() {
        assert_eq!(next_close(1_796_066_160, "M1"), Some(1_796_066_220));
    }

    #[test]
    fn d1_is_at_most_one_fetch_per_day() {
        let a = next_fetch(1_796_066_130, "D1").unwrap();
        let b = next_fetch(a, "D1").unwrap();
        assert_eq!(b - a, 86_400);
    }

    #[test]
    fn unknown_tf_has_no_schedule() {
        assert_eq!(next_close(0, "M7"), None);
    }
}
