//! Wilder's Average True Range (ATR) from OHLC bars.
//!
//! Step 5 uses ATR14 as a volatility gate for the RSI + regime-filter
//! strategy family: entries are only allowed while `ATR14 / close`
//! stays at or below a threshold (0.004 in the grid). ATR is a
//! volatility measure only; it says nothing about direction and
//! carries no profitability claim.
//!
//! Definitions used here (Wilder, 1978):
//!
//! - True range of bar `i > 0` is the largest of `high - low`,
//!   `|high - prev_close|` and `|low - prev_close|`, so overnight /
//!   inter-bar gaps count toward volatility.
//! - Bar 0 has no previous close, so its true range is `high - low`.
//! - The first ATR, at index `period - 1`, is the simple mean of the
//!   first `period` true ranges (the seed).
//! - After the seed, Wilder smoothing applies:
//!   `ATR_i = (ATR_{i-1} * (period - 1) + TR_i) / period`.
//!   This is an exponential average with alpha `1 / period`, slower
//!   than a standard EMA of the same period.
//!
//! Semantics shared by every function in this module:
//!
//! - Output index `i` only uses bars up to and including `i`, so a
//!   signal derived from it is known at the close of bar `i` and can
//!   be filled at the open of bar `i + 1` without look-ahead.
//! - Indices before the seed (`i + 1 < period`) are `None` (warm-up),
//!   never a partial-window mean.
//! - A period of zero is invalid and yields `None` everywhere.
//! - An invalid bar (any of high/low/close non-finite, or
//!   `high < low`) breaks the recursion: Wilder smoothing has
//!   infinite memory, so instead of letting one bad bar poison the
//!   whole tail, the state resets and a fresh seed of `period`
//!   consecutive valid bars is required before ATR is `Some` again.
//! - When slice lengths differ, only the shortest length is used;
//!   extra trailing values are ignored.

/// Default ATR period used by the Step 5 volatility gate.
pub const ATR_DEFAULT_PERIOD: usize = 14;

/// Default maximum `ATR / close` ratio for the Step 5 volatility
/// gate: entries require the ratio to be at or below this value.
pub const ATR_GATE_MAX_RATIO: f64 = 0.004;

/// Returns true when a bar's high/low/close are usable: all finite
/// and `high >= low`. The close is not required to lie inside
/// `[low, high]`; the true-range formula stays well defined if a
/// data source reports it outside.
fn bar_is_valid(high: f64, low: f64, close: f64) -> bool {
    high.is_finite() && low.is_finite() && close.is_finite() && high >= low
}

/// Computes the true range of one bar.
///
/// `prev_close` is the previous bar's close, or `None` for the first
/// bar, in which case the true range is just `high - low`. Returns
/// `None` when any input is non-finite or `high < low`.
pub fn true_range(high: f64, low: f64, prev_close: Option<f64>) -> Option<f64> {
    if !high.is_finite() || !low.is_finite() || high < low {
        return None;
    }
    let range = high - low;
    match prev_close {
        None => Some(range),
        Some(prev) if prev.is_finite() => {
            Some(range.max((high - prev).abs()).max((low - prev).abs()))
        }
        Some(_) => None,
    }
}

/// Computes the true-range series for parallel high/low/close slices.
///
/// The returned vector has the length of the shortest input slice.
/// Entry `i` is `None` when bar `i` is invalid or the previous bar's
/// close was non-finite.
pub fn true_range_series(highs: &[f64], lows: &[f64], closes: &[f64]) -> Vec<Option<f64>> {
    let n = highs.len().min(lows.len()).min(closes.len());
    let mut out = Vec::with_capacity(n);
    let mut prev_close: Option<f64> = None;
    for i in 0..n {
        if bar_is_valid(highs[i], lows[i], closes[i]) {
            out.push(true_range(highs[i], lows[i], prev_close));
            prev_close = Some(closes[i]);
        } else {
            out.push(None);
            // The next bar has no trustworthy previous close.
            prev_close = None;
        }
    }
    out
}

/// Streaming Wilder ATR state, fed one closed bar at a time.
///
/// Equivalent to [`atr_wilder_series`] but incremental, for replay
/// loops that advance bar by bar. An invalid bar resets the state
/// (see the module docs), so `period` fresh valid bars are needed
/// before [`WilderAtr::value`] is `Some` again.
#[derive(Debug, Clone)]
pub struct WilderAtr {
    period: usize,
    prev_close: Option<f64>,
    seed_sum: f64,
    seed_count: usize,
    current: Option<f64>,
}

impl WilderAtr {
    /// Creates a Wilder ATR with the given period, or `None` when
    /// `period` is zero.
    pub fn new(period: usize) -> Option<Self> {
        if period == 0 {
            return None;
        }
        Some(Self {
            period,
            prev_close: None,
            seed_sum: 0.0,
            seed_count: 0,
            current: None,
        })
    }

    /// Creates a Wilder ATR with the default period of 14.
    pub fn default_period() -> Self {
        // 14 is non-zero, so construction cannot fail.
        Self::new(ATR_DEFAULT_PERIOD).expect("default ATR period is non-zero")
    }

    /// Returns the period this instance was created with.
    pub fn period(&self) -> usize {
        self.period
    }

    /// Returns the current ATR, or `None` during warm-up / after a
    /// reset caused by an invalid bar.
    pub fn value(&self) -> Option<f64> {
        self.current
    }

    /// Returns true once the seed is complete and ATR is available.
    pub fn is_ready(&self) -> bool {
        self.current.is_some()
    }

    /// Clears all state, as if no bars had been seen.
    pub fn reset(&mut self) {
        self.prev_close = None;
        self.seed_sum = 0.0;
        self.seed_count = 0;
        self.current = None;
    }

    /// Feeds one closed bar and returns the ATR after including it,
    /// or `None` while warming up or when the bar is invalid.
    pub fn update(&mut self, high: f64, low: f64, close: f64) -> Option<f64> {
        if !bar_is_valid(high, low, close) {
            self.reset();
            return None;
        }
        let tr = true_range(high, low, self.prev_close)
            .expect("validated bar with finite prev close has a true range");
        self.prev_close = Some(close);
        match self.current {
            Some(prev_atr) => {
                let period = self.period as f64;
                let atr = (prev_atr * (period - 1.0) + tr) / period;
                self.current = Some(atr);
                Some(atr)
            }
            None => {
                self.seed_sum += tr;
                self.seed_count += 1;
                if self.seed_count == self.period {
                    let atr = self.seed_sum / self.period as f64;
                    self.current = Some(atr);
                    Some(atr)
                } else {
                    None
                }
            }
        }
    }
}

/// Computes the Wilder ATR series for parallel high/low/close slices.
///
/// The returned vector has the length of the shortest input slice.
/// Entry `i` is `Some(atr)` once `period` consecutive valid bars
/// have been seen (first at index `period - 1` for clean data);
/// otherwise it is `None`. A zero period yields `None` everywhere.
pub fn atr_wilder_series(
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    period: usize,
) -> Vec<Option<f64>> {
    let n = highs.len().min(lows.len()).min(closes.len());
    let mut out = Vec::with_capacity(n);
    let Some(mut atr) = WilderAtr::new(period) else {
        out.resize(n, None);
        return out;
    };
    for i in 0..n {
        out.push(atr.update(highs[i], lows[i], closes[i]));
    }
    out
}

/// Computes `atr / close`, the scale-free volatility ratio the
/// Step 5 gate compares against [`ATR_GATE_MAX_RATIO`].
///
/// Returns `None` when either input is non-finite or `close` is not
/// strictly positive (a ratio against a zero or negative price is
/// meaningless for gating).
pub fn atr_ratio(atr: f64, close: f64) -> Option<f64> {
    if atr.is_finite() && close.is_finite() && close > 0.0 {
        Some(atr / close)
    } else {
        None
    }
}

/// Computes the `ATR / close` ratio series for the given period.
///
/// Entry `i` is `None` wherever the ATR is still warming up, the bar
/// is invalid, or the close is not strictly positive.
pub fn atr_ratio_series(
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    period: usize,
) -> Vec<Option<f64>> {
    let atr = atr_wilder_series(highs, lows, closes, period);
    atr.iter()
        .zip(closes.iter())
        .map(|(value, &close)| value.and_then(|a| atr_ratio(a, close)))
        .collect()
}

/// Returns true when the volatility gate is open: ATR is available
/// and `atr / close <= max_ratio`.
///
/// A missing ATR (warm-up or invalid data) closes the gate, so no
/// entry is taken on unknown volatility. This is a filter on market
/// conditions only; an open gate is not a profit signal.
pub fn volatility_gate_open(atr: Option<f64>, close: f64, max_ratio: f64) -> bool {
    match atr.and_then(|a| atr_ratio(a, close)) {
        Some(ratio) => ratio <= max_ratio,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn true_range_covers_range_and_gaps() {
        // No previous close: plain high-low.
        assert_close(true_range(110.0, 100.0, None).unwrap(), 10.0);
        // Previous close inside the range: plain high-low.
        assert_close(true_range(110.0, 100.0, Some(105.0)).unwrap(), 10.0);
        // Gap up: previous close far below the low.
        assert_close(true_range(120.0, 115.0, Some(100.0)).unwrap(), 20.0);
        // Gap down: previous close far above the high.
        assert_close(true_range(90.0, 85.0, Some(100.0)).unwrap(), 15.0);
    }

    #[test]
    fn true_range_rejects_invalid_inputs() {
        assert_eq!(true_range(99.0, 100.0, None), None); // high < low
        assert_eq!(true_range(f64::NAN, 100.0, None), None);
        assert_eq!(true_range(110.0, f64::INFINITY, None), None);
        assert_eq!(true_range(110.0, 100.0, Some(f64::NAN)), None);
    }

    #[test]
    fn constant_range_bars_give_constant_atr() {
        // Every bar spans 100..=110 and closes mid-range, so every
        // true range is exactly 10 and ATR must stay at 10.
        let n = 40;
        let highs = vec![110.0; n];
        let lows = vec![100.0; n];
        let closes = vec![105.0; n];
        let atr = atr_wilder_series(&highs, &lows, &closes, ATR_DEFAULT_PERIOD);
        assert_eq!(atr.len(), n);
        for (i, value) in atr.iter().enumerate() {
            if i + 1 < ATR_DEFAULT_PERIOD {
                assert_eq!(*value, None, "index {i} should be warm-up");
            } else {
                assert_close(value.unwrap(), 10.0);
            }
        }
    }

    #[test]
    fn seed_is_simple_mean_then_wilder_smoothing() {
        // Hand-computed, period 3:
        // TR = [2, 3, 3, 1]; seed at index 2 = 8/3;
        // index 3 = (8/3 * 2 + 1) / 3 = 19/9.
        let highs = [10.0, 12.0, 13.0, 12.0];
        let lows = [8.0, 9.0, 10.0, 11.0];
        let closes = [9.0, 11.0, 12.0, 11.5];
        let tr = true_range_series(&highs, &lows, &closes);
        assert_close(tr[0].unwrap(), 2.0);
        assert_close(tr[1].unwrap(), 3.0);
        assert_close(tr[2].unwrap(), 3.0);
        assert_close(tr[3].unwrap(), 1.0);

        let atr = atr_wilder_series(&highs, &lows, &closes, 3);
        assert_eq!(atr[0], None);
        assert_eq!(atr[1], None);
        assert_close(atr[2].unwrap(), 8.0 / 3.0);
        assert_close(atr[3].unwrap(), 19.0 / 9.0);
    }

    #[test]
    fn zero_period_and_empty_input_yield_none() {
        let highs = [10.0, 11.0];
        let lows = [9.0, 10.0];
        let closes = [9.5, 10.5];
        assert_eq!(
            atr_wilder_series(&highs, &lows, &closes, 0),
            vec![None, None]
        );
        assert!(atr_wilder_series(&[], &[], &[], 14).is_empty());
        assert!(WilderAtr::new(0).is_none());
    }

    #[test]
    fn mismatched_slice_lengths_truncate_to_shortest() {
        let highs = [10.0, 11.0, 12.0];
        let lows = [9.0, 10.0];
        let closes = [9.5, 10.5, 11.5];
        assert_eq!(true_range_series(&highs, &lows, &closes).len(), 2);
        assert_eq!(atr_wilder_series(&highs, &lows, &closes, 2).len(), 2);
    }

    #[test]
    fn streaming_matches_series() {
        // Deterministic pseudo-random walk, no external crates.
        let mut state = 0x2545_u64;
        let mut next = move || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((state >> 33) % 1000) as f64 / 100.0
        };
        let mut highs = Vec::new();
        let mut lows = Vec::new();
        let mut closes = Vec::new();
        let mut price = 100.0;
        for _ in 0..200 {
            let drift = next() - 5.0;
            let open = price;
            price = (price + drift).max(1.0);
            highs.push(open.max(price) + next());
            lows.push(open.min(price) - next());
            closes.push(price);
        }
        let series = atr_wilder_series(&highs, &lows, &closes, ATR_DEFAULT_PERIOD);
        let mut streaming = WilderAtr::default_period();
        assert_eq!(streaming.period(), ATR_DEFAULT_PERIOD);
        for i in 0..highs.len() {
            let value = streaming.update(highs[i], lows[i], closes[i]);
            match (value, series[i]) {
                (None, None) => assert!(!streaming.is_ready()),
                (Some(a), Some(b)) => assert_close(a, b),
                _ => panic!("streaming/series mismatch at index {i}"),
            }
        }
        assert!(streaming.is_ready());
    }

    #[test]
    fn invalid_bar_resets_and_requires_fresh_seed() {
        let mut atr = WilderAtr::new(3).unwrap();
        assert_eq!(atr.update(110.0, 100.0, 105.0), None);
        assert_eq!(atr.update(110.0, 100.0, 105.0), None);
        assert_close(atr.update(110.0, 100.0, 105.0).unwrap(), 10.0);
        // A NaN bar wipes the state instead of poisoning the tail.
        assert_eq!(atr.update(f64::NAN, 100.0, 105.0), None);
        assert_eq!(atr.value(), None);
        assert_eq!(atr.update(110.0, 100.0, 105.0), None);
        assert_eq!(atr.update(110.0, 100.0, 105.0), None);
        assert_close(atr.update(110.0, 100.0, 105.0).unwrap(), 10.0);
    }

    #[test]
    fn period_one_atr_equals_true_range() {
        let highs = [10.0, 20.0];
        let lows = [8.0, 18.0];
        let closes = [9.0, 19.0];
        let atr = atr_wilder_series(&highs, &lows, &closes, 1);
        assert_close(atr[0].unwrap(), 2.0);
        // Gap up: |20 - 9| = 11 dominates the 2-wide range.
        assert_close(atr[1].unwrap(), 11.0);
    }

    #[test]
    fn ratio_and_volatility_gate() {
        assert_close(atr_ratio(4.0, 1000.0).unwrap(), 0.004);
        assert_eq!(atr_ratio(4.0, 0.0), None);
        assert_eq!(atr_ratio(4.0, -1000.0), None);
        assert_eq!(atr_ratio(f64::NAN, 1000.0), None);

        // At the threshold the gate is open; above it, closed.
        assert!(volatility_gate_open(Some(4.0), 1000.0, ATR_GATE_MAX_RATIO));
        assert!(!volatility_gate_open(Some(4.1), 1000.0, ATR_GATE_MAX_RATIO));
        // Unknown volatility (warm-up) closes the gate.
        assert!(!volatility_gate_open(None, 1000.0, ATR_GATE_MAX_RATIO));
    }

    #[test]
    fn ratio_series_aligns_with_atr_series() {
        let n = 20;
        let highs = vec![1004.0; n];
        let lows = vec![1000.0; n];
        let closes = vec![1002.0; n];
        let ratio = atr_ratio_series(&highs, &lows, &closes, ATR_DEFAULT_PERIOD);
        assert_eq!(ratio.len(), n);
        assert_eq!(ratio[ATR_DEFAULT_PERIOD - 2], None);
        // ATR is 4 on a 1002 close.
        assert_close(ratio[ATR_DEFAULT_PERIOD - 1].unwrap(), 4.0 / 1002.0);
    }
}
