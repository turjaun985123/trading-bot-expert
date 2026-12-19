//! Streaming simple moving average (SMA) over a fixed-size ring buffer.
//!
//! Feeds one value at a time (e.g. BTCUSDT 15m closes for a 9/21 MA
//! crossover) in O(1) time and O(period) memory, with no reallocation
//! after construction. Returns `None` during warmup until `period`
//! values have been seen. Pure indicator math only: no market data,
//! keys, orders, or profit claims.

/// Streaming SMA with warmup handling.
///
/// A `period` of zero is clamped to one (no panic). Non-finite inputs
/// (`NaN`, infinities) are ignored so they cannot poison the running sum.
#[derive(Debug, Clone)]
pub struct SmaStream {
    period: usize,
    buf: Vec<f64>,
    next: usize,
    seen: usize,
    sum: f64,
}

impl SmaStream {
    /// Create a stream averaging the last `period` values (`0` becomes `1`).
    pub fn new(period: usize) -> Self {
        let period = period.max(1);
        Self {
            period,
            buf: vec![0.0; period],
            next: 0,
            seen: 0,
            sum: 0.0,
        }
    }

    /// The effective period (after clamping zero to one).
    pub fn period(&self) -> usize {
        self.period
    }

    /// Total finite values accepted since construction or last reset.
    pub fn seen(&self) -> usize {
        self.seen
    }

    /// Values currently held in the ring buffer, capped at `period`.
    pub fn len(&self) -> usize {
        self.seen.min(self.period)
    }

    /// Whether no value has been accepted yet.
    pub fn is_empty(&self) -> bool {
        self.seen == 0
    }

    /// Whether warmup is complete and [`Self::value`] is `Some`.
    pub fn is_ready(&self) -> bool {
        self.seen >= self.period
    }

    /// Values still needed before the first average, `0` once ready.
    pub fn warmup_remaining(&self) -> usize {
        self.period.saturating_sub(self.seen)
    }

    /// Current average, or `None` during warmup.
    pub fn value(&self) -> Option<f64> {
        if self.is_ready() {
            Some(self.sum / self.period as f64)
        } else {
            None
        }
    }

    /// Push one value; returns the updated average, or `None` in warmup.
    ///
    /// Non-finite values are ignored and the previous average is returned.
    pub fn push(&mut self, value: f64) -> Option<f64> {
        if !value.is_finite() {
            return self.value();
        }
        if self.seen >= self.period {
            self.sum += value - self.buf[self.next];
        } else {
            self.sum += value;
        }
        self.buf[self.next] = value;
        self.next = (self.next + 1) % self.period;
        self.seen = self.seen.saturating_add(1);
        self.value()
    }

    /// Clear all state, returning to warmup with the same period.
    pub fn reset(&mut self) {
        for slot in &mut self.buf {
            *slot = 0.0;
        }
        self.next = 0;
        self.seen = 0;
        self.sum = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let actual = actual.expect("expected a ready SMA value");
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    #[test]
    fn warmup_returns_none_until_period_reached() {
        let mut sma = SmaStream::new(3);
        assert_eq!(sma.push(1.0), None);
        assert_eq!(sma.push(2.0), None);
        assert!(!sma.is_ready());
        assert_eq!(sma.warmup_remaining(), 1);
        assert_close(sma.push(3.0), 2.0);
        assert!(sma.is_ready());
        assert_eq!(sma.warmup_remaining(), 0);
    }

    #[test]
    fn ring_buffer_slides_and_evicts_oldest() {
        let mut sma = SmaStream::new(3);
        for v in [1.0, 2.0, 3.0] {
            sma.push(v);
        }
        assert_close(sma.push(4.0), 3.0);
        assert_close(sma.push(10.0), 17.0 / 3.0);
        assert_eq!(sma.len(), 3);
        assert_eq!(sma.seen(), 5);
    }

    #[test]
    fn period_one_tracks_latest_value() {
        let mut sma = SmaStream::new(1);
        assert_close(sma.push(42.5), 42.5);
        assert_close(sma.push(7.25), 7.25);
    }

    #[test]
    fn zero_period_is_clamped_without_panic() {
        let mut sma = SmaStream::new(0);
        assert_eq!(sma.period(), 1);
        assert!(sma.is_empty());
        assert_close(sma.push(9.0), 9.0);
    }

    #[test]
    fn non_finite_inputs_are_ignored() {
        let mut sma = SmaStream::new(2);
        assert_eq!(sma.push(f64::NAN), None);
        assert_eq!(sma.push(2.0), None);
        assert_eq!(sma.seen(), 1);
        sma.push(4.0);
        assert_close(sma.push(f64::INFINITY), 3.0);
        assert_eq!(sma.seen(), 2);
    }

    #[test]
    fn reset_returns_to_warmup() {
        let mut sma = SmaStream::new(2);
        sma.push(1.0);
        sma.push(3.0);
        sma.reset();
        assert!(sma.is_empty());
        assert_eq!(sma.value(), None);
        assert_eq!(sma.push(10.0), None);
        assert_close(sma.push(20.0), 15.0);
    }

    #[test]
    fn fast_9_and_slow_21_warm_up_at_different_times() {
        let mut fast = SmaStream::new(9);
        let mut slow = SmaStream::new(21);
        for i in 1..=21 {
            let close = i as f64;
            let f = fast.push(close);
            let s = slow.push(close);
            if i < 9 {
                assert_eq!(f, None);
            }
            if i < 21 {
                assert_eq!(s, None);
            }
        }
        assert_close(fast.value(), 17.0);
        assert_close(slow.value(), 11.0);
    }
}
