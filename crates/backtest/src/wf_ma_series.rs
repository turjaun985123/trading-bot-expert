//! Simple moving average (SMA) series for walk-forward backtesting.
//!
//! The walk-forward grid (fast 5/9/12/21, slow 21/30/50/100,
//! fast < slow) needs one SMA per closed bar per candidate period.
//! The sliding window here is O(n) per series regardless of period:
//! each step adds the incoming value and subtracts the outgoing one.
//!
//! Semantics shared by every function in this module:
//!
//! - Output index `i` is the mean of `values[i + 1 - period..=i]`, so
//!   it only uses bars up to and including `i`. A signal derived from
//!   index `i` is therefore known at the close of bar `i` and can be
//!   filled at the open of bar `i + 1` without look-ahead.
//! - Indices before the first full window (`i + 1 < period`) are
//!   `None` (warm-up), never a partial-window mean.
//! - A period of zero is invalid and yields `None` everywhere.
//! - A non-finite input (NaN or infinite) poisons only the windows
//!   that contain it; once it slides out, later windows are valid
//!   again instead of the whole tail turning into NaN.
//!
//! The window sum is recomputed exactly once per `period` steps to
//! bound floating-point drift; total work stays O(n) amortised.

use std::cmp::Ordering;

/// Computes the SMA series for `values` with the given `period` in O(n).
///
/// The returned vector has the same length as `values`. Entry `i` is
/// `Some(mean)` once at least `period` values have been seen and every
/// value in the current window is finite; otherwise it is `None`.
pub fn sma_series(values: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; values.len()];
    if period == 0 {
        return out;
    }
    let mut window_sum = 0.0_f64;
    let mut non_finite = 0_usize;
    for (i, &value) in values.iter().enumerate() {
        if value.is_finite() {
            window_sum += value;
        } else {
            non_finite += 1;
        }
        if i >= period {
            let outgoing = values[i - period];
            if outgoing.is_finite() {
                window_sum -= outgoing;
            } else {
                non_finite -= 1;
            }
        }
        if i + 1 >= period && non_finite == 0 {
            if (i + 1).is_multiple_of(period) {
                // Periodic exact refresh bounds sliding-sum drift.
                window_sum = values[i + 1 - period..=i].iter().sum();
            }
            out[i] = Some(window_sum / period as f64);
        }
    }
    out
}

/// Computes fast and slow SMA series over the same `values` for the
/// walk-forward grid; callers choose `fast_period < slow_period`.
pub fn sma_pair_series(
    values: &[f64],
    fast_period: usize,
    slow_period: usize,
) -> (Vec<Option<f64>>, Vec<Option<f64>>) {
    (
        sma_series(values, fast_period),
        sma_series(values, slow_period),
    )
}

/// Relation between a fast and a slow SMA at one bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaRelation {
    /// Fast SMA is strictly above the slow SMA.
    FastAbove,
    /// Fast SMA is strictly below the slow SMA.
    FastBelow,
    /// Both SMAs are present and exactly equal.
    Equal,
    /// At least one SMA is still warming up or invalid.
    InsufficientData,
}

/// Classifies one fast/slow SMA pair.
///
/// Non-finite inputs are treated as [`MaRelation::InsufficientData`]
/// rather than being ordered, since NaN comparisons are meaningless.
pub fn ma_relation(fast: Option<f64>, slow: Option<f64>) -> MaRelation {
    match (fast, slow) {
        (Some(f), Some(s)) if f.is_finite() && s.is_finite() => match f.partial_cmp(&s) {
            Some(Ordering::Greater) => MaRelation::FastAbove,
            Some(Ordering::Less) => MaRelation::FastBelow,
            _ => MaRelation::Equal,
        },
        _ => MaRelation::InsufficientData,
    }
}

/// Computes the fast/slow relation for every bar in `values`.
///
/// Entry `i` depends only on bars up to and including `i`, matching
/// the closed-bar signal convention: a position change implied by
/// entry `i` must be filled no earlier than bar `i + 1`.
pub fn ma_relation_series(
    values: &[f64],
    fast_period: usize,
    slow_period: usize,
) -> Vec<MaRelation> {
    let (fast, slow) = sma_pair_series(values, fast_period, slow_period);
    fast.iter()
        .zip(slow.iter())
        .map(|(&f, &s)| ma_relation(f, s))
        .collect()
}

/// Incremental sliding-window SMA for streaming closed bars:
/// equivalent to [`sma_series`] on the prefix pushed so far, but
/// O(1) amortised per push and O(period) memory.
#[derive(Debug, Clone)]
pub struct SmaWindow {
    period: usize,
    ring: Vec<f64>,
    head: usize,
    filled: usize,
    pushes: usize,
    window_sum: f64,
    non_finite: usize,
}

impl SmaWindow {
    /// Creates a window for `period`; returns `None` if `period == 0`.
    pub fn new(period: usize) -> Option<Self> {
        if period == 0 {
            return None;
        }
        Some(Self {
            period,
            ring: Vec::with_capacity(period),
            head: 0,
            filled: 0,
            pushes: 0,
            window_sum: 0.0,
            non_finite: 0,
        })
    }

    /// The configured window period.
    pub fn period(&self) -> usize {
        self.period
    }

    /// Number of values currently held, capped at the period.
    pub fn len(&self) -> usize {
        self.filled
    }

    /// Whether no value has been pushed since creation or reset.
    pub fn is_empty(&self) -> bool {
        self.filled == 0
    }
    /// Whether a full window is available (see [`SmaWindow::current`]).
    pub fn is_ready(&self) -> bool {
        self.filled == self.period && self.non_finite == 0
    }

    /// Current SMA, or `None` during warm-up / with non-finite input.
    pub fn current(&self) -> Option<f64> {
        if self.is_ready() {
            Some(self.window_sum / self.period as f64)
        } else {
            None
        }
    }

    /// Pushes one closed-bar value and returns the updated SMA.
    pub fn push(&mut self, value: f64) -> Option<f64> {
        if self.filled == self.period {
            let outgoing = self.ring[self.head];
            if outgoing.is_finite() {
                self.window_sum -= outgoing;
            } else {
                self.non_finite -= 1;
            }
            self.ring[self.head] = value;
        } else {
            self.ring.push(value);
            self.filled += 1;
        }
        if value.is_finite() {
            self.window_sum += value;
        } else {
            self.non_finite += 1;
        }
        self.head = (self.head + 1) % self.period;
        self.pushes += 1;
        if self.is_ready() && self.pushes.is_multiple_of(self.period) {
            // Periodic exact refresh bounds sliding-sum drift.
            self.window_sum = self.ring.iter().sum();
        }
        self.current()
    }

    /// Clears all pushed values, keeping the configured period.
    pub fn reset(&mut self) {
        self.ring.clear();
        self.head = 0;
        self.filled = 0;
        self.pushes = 0;
        self.window_sum = 0.0;
        self.non_finite = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a ready SMA value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    #[test]
    fn basic_series_warms_up_then_averages() {
        let series = sma_series(&[1.0, 2.0, 3.0, 4.0, 5.0], 3);
        assert_eq!(series.len(), 5);
        assert_eq!(series[0], None);
        assert_eq!(series[1], None);
        assert_close(series[2], 2.0);
        assert_close(series[3], 3.0);
        assert_close(series[4], 4.0);
    }

    #[test]
    fn period_one_is_identity() {
        let values = [10.0, 10.5, 9.25, 100.0];
        let series = sma_series(&values, 1);
        for (actual, &expected) in series.iter().zip(values.iter()) {
            assert_close(*actual, expected);
        }
    }

    #[test]
    fn period_longer_than_input_never_readies() {
        let series = sma_series(&[1.0, 2.0], 21);
        assert_eq!(series, vec![None, None]);
        assert!(sma_series(&[], 9).is_empty());
    }

    #[test]
    fn zero_period_is_all_none() {
        assert_eq!(sma_series(&[1.0, 2.0, 3.0], 0), vec![None; 3]);
        assert!(SmaWindow::new(0).is_none());
    }

    #[test]
    fn constant_series_averages_to_the_constant() {
        let values = vec![42.5_f64; 500];
        let series = sma_series(&values, 100);
        assert_eq!(series[98], None);
        for entry in &series[99..] {
            assert_close(*entry, 42.5);
        }
    }

    #[test]
    fn non_finite_poisons_only_containing_windows() {
        let values = [1.0, 2.0, f64::NAN, 4.0, 5.0, 6.0, f64::INFINITY, 8.0];
        let series = sma_series(&values, 3);
        assert_eq!(series[2], None);
        assert_eq!(series[3], None);
        assert_eq!(series[4], None);
        assert_close(series[5], 5.0);
        assert_eq!(series[6], None);
        assert_eq!(series[7], None);
    }

    #[test]
    fn sliding_window_matches_naive_recomputation() {
        // Deterministic pseudo-random walk; no external crates needed.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut price = 100.0_f64;
        let values: Vec<f64> = (0..2_000)
            .map(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let step = ((state >> 33) % 200) as f64 / 100.0 - 1.0;
                price = (price + step).max(1.0);
                price
            })
            .collect();
        for period in [5_usize, 9, 12, 21, 30, 50, 100] {
            let series = sma_series(&values, period);
            for (i, entry) in series.iter().enumerate() {
                if i + 1 < period {
                    assert_eq!(*entry, None);
                } else {
                    let naive = values[i + 1 - period..=i].iter().sum::<f64>() / period as f64;
                    assert_close(*entry, naive);
                }
            }
        }
    }

    #[test]
    fn window_matches_series_and_resets() {
        let values = [3.0, 1.0, 4.0, 1.0, 5.0, 9.0, 2.0, 6.0];
        let series = sma_series(&values, 4);
        let mut window = SmaWindow::new(4).expect("non-zero period");
        assert!(window.is_empty());
        assert_eq!(window.period(), 4);
        for (i, &value) in values.iter().enumerate() {
            let current = window.push(value);
            match (current, series[i]) {
                (Some(a), Some(b)) => assert!((a - b).abs() < 1e-9),
                (None, None) => {}
                other => panic!("mismatch at {i}: {other:?}"),
            }
        }
        assert_eq!(window.len(), 4);
        assert!(window.is_ready());
        window.reset();
        assert!(window.is_empty());
        assert_eq!(window.current(), None);
        assert_eq!(window.push(8.0), None);
    }

    #[test]
    fn relation_series_tracks_crossover_without_lookahead() {
        // Falling then rising closes: fast SMA starts below slow and
        // crosses above only after the rise is inside both windows.
        let values = [10.0, 9.0, 8.0, 7.0, 8.0, 10.0, 13.0, 17.0];
        let relations = ma_relation_series(&values, 2, 4);
        assert_eq!(relations.len(), values.len());
        assert_eq!(relations[0], MaRelation::InsufficientData);
        assert_eq!(relations[2], MaRelation::InsufficientData);
        assert_eq!(relations[3], MaRelation::FastBelow);
        assert_eq!(relations[7], MaRelation::FastAbove);
        assert_eq!(ma_relation(Some(1.0), Some(1.0)), MaRelation::Equal);
        assert_eq!(
            ma_relation(Some(f64::NAN), Some(1.0)),
            MaRelation::InsufficientData
        );
        assert_eq!(ma_relation(None, Some(1.0)), MaRelation::InsufficientData);
    }
}
