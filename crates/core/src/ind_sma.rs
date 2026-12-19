//! Simple moving average (SMA) indicator.
//!
//! The SMA is the unweighted mean of the most recent `period` values.
//! This module provides both a batch function over a slice and a
//! streaming type that updates in O(1) per value using a ring buffer
//! and a running sum.
//!
//! Conventions used throughout:
//! - A `period` of zero is invalid; constructors and batch functions
//!   return `None` / empty results instead of panicking.
//! - Outputs are aligned with the input: positions that do not yet
//!   have a full window of data yield `None`.
//! - Non-finite inputs (`NaN`, infinities) are treated as missing:
//!   they occupy a slot in the window but poison the average for as
//!   long as they remain in it, mirroring how a gap in market data
//!   should invalidate the indicator rather than silently skew it.
//!
//! The SMA is a lagging, descriptive statistic. It makes no claim
//! about future prices and carries no accuracy or profit guarantee.

/// Computes the simple moving average of `values` with window `period`.
///
/// Returns a vector the same length as `values`. Entry `i` is the mean
/// of `values[i + 1 - period..=i]`, or `None` when `i + 1 < period`
/// (not enough data yet) or when any value in the window is non-finite.
///
/// Returns an empty vector when `period == 0` or `values` is empty.
pub fn sma(values: &[f64], period: usize) -> Vec<Option<f64>> {
    if period == 0 || values.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(values.len());
    let mut sum = 0.0_f64;
    let mut non_finite = 0_usize;
    for (i, &value) in values.iter().enumerate() {
        if value.is_finite() {
            sum += value;
        } else {
            non_finite = non_finite.saturating_add(1);
        }
        if i >= period {
            let leaving = values[i - period];
            if leaving.is_finite() {
                sum -= leaving;
            } else {
                non_finite = non_finite.saturating_sub(1);
            }
        }
        if i + 1 >= period && non_finite == 0 {
            out.push(Some(sum / period as f64));
        } else {
            out.push(None);
        }
    }
    out
}

/// Computes only the most recent SMA value for `values`.
///
/// Equivalent to the last element of [`sma`], but stops early when
/// there is not enough data. Returns `None` when `period == 0`, when
/// `values.len() < period`, or when the final window contains a
/// non-finite value.
pub fn sma_last(values: &[f64], period: usize) -> Option<f64> {
    if period == 0 || values.len() < period {
        return None;
    }
    let window = &values[values.len() - period..];
    let mut sum = 0.0_f64;
    for &value in window {
        if !value.is_finite() {
            return None;
        }
        sum += value;
    }
    Some(sum / period as f64)
}

/// Streaming simple moving average with O(1) updates.
///
/// Feed values one at a time with [`Sma::push`]; once `period` values
/// have been seen, each push returns the mean of the latest window.
/// Memory use is O(period) for the ring buffer.
#[derive(Debug, Clone)]
pub struct Sma {
    period: usize,
    buffer: Vec<f64>,
    index: usize,
    count: usize,
    sum: f64,
    non_finite: usize,
}

impl Sma {
    /// Creates a streaming SMA with the given window length.
    ///
    /// Returns `None` when `period == 0`.
    pub fn new(period: usize) -> Option<Self> {
        if period == 0 {
            return None;
        }
        Some(Self {
            period,
            buffer: vec![0.0; period],
            index: 0,
            count: 0,
            sum: 0.0,
            non_finite: 0,
        })
    }

    /// Returns the window length this SMA was created with.
    pub fn period(&self) -> usize {
        self.period
    }

    /// Returns how many values have been pushed since creation or the
    /// last [`Sma::reset`], capped at `period` once the window is full
    /// only in the sense that older values are evicted; the raw count
    /// keeps growing and saturates at `usize::MAX`.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Returns `true` once at least `period` values have been pushed,
    /// i.e. when [`Sma::push`] and [`Sma::value`] can yield `Some`
    /// (subject to non-finite values in the window).
    pub fn is_ready(&self) -> bool {
        self.count >= self.period
    }

    /// Pushes one value and returns the current SMA, or `None` while
    /// the window is not yet full or contains a non-finite value.
    pub fn push(&mut self, value: f64) -> Option<f64> {
        if self.count >= self.period {
            let leaving = self.buffer[self.index];
            if leaving.is_finite() {
                self.sum -= leaving;
            } else {
                self.non_finite = self.non_finite.saturating_sub(1);
            }
        }
        self.buffer[self.index] = value;
        if value.is_finite() {
            self.sum += value;
        } else {
            self.non_finite = self.non_finite.saturating_add(1);
        }
        self.index += 1;
        if self.index == self.period {
            self.index = 0;
        }
        self.count = self.count.saturating_add(1);
        self.value()
    }

    /// Returns the current SMA without pushing a new value.
    ///
    /// `None` while the window is not yet full or contains a
    /// non-finite value.
    pub fn value(&self) -> Option<f64> {
        if self.count >= self.period && self.non_finite == 0 {
            Some(self.sum / self.period as f64)
        } else {
            None
        }
    }

    /// Clears all pushed values, returning to the just-created state
    /// while keeping the same period.
    pub fn reset(&mut self) {
        for slot in &mut self.buffer {
            *slot = 0.0;
        }
        self.index = 0;
        self.count = 0;
        self.sum = 0.0;
        self.non_finite = 0;
    }
}

/// Detects the relationship between a fast and a slow SMA at the most
/// recent point where both are defined.
///
/// This is a purely descriptive classification of two averages; it is
/// not a trading signal and implies nothing about future movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmaRelation {
    /// Fast average is above the slow average by more than `epsilon`.
    FastAbove,
    /// Fast average is below the slow average by more than `epsilon`.
    FastBelow,
    /// The two averages are within `epsilon` of each other.
    Aligned,
}

/// Classifies the latest fast-vs-slow SMA relationship for `values`.
///
/// `fast_period` and `slow_period` are the two window lengths and
/// `epsilon` is the absolute tolerance for [`SmaRelation::Aligned`]
/// (negative values are treated as zero). Returns `None` when either
/// average is undefined for the final window.
pub fn sma_relation(
    values: &[f64],
    fast_period: usize,
    slow_period: usize,
    epsilon: f64,
) -> Option<SmaRelation> {
    let fast = sma_last(values, fast_period)?;
    let slow = sma_last(values, slow_period)?;
    let tolerance = if epsilon.is_finite() && epsilon > 0.0 {
        epsilon
    } else {
        0.0
    };
    let diff = fast - slow;
    if diff > tolerance {
        Some(SmaRelation::FastAbove)
    } else if diff < -tolerance {
        Some(SmaRelation::FastBelow)
    } else {
        Some(SmaRelation::Aligned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected Some value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    #[test]
    fn batch_sma_matches_hand_computed_values() {
        let values = [1.0, 2.0, 3.0, 4.0, 5.0];
        let out = sma(&values, 3);
        assert_eq!(out.len(), values.len());
        assert_eq!(out[0], None);
        assert_eq!(out[1], None);
        assert_close(out[2], 2.0);
        assert_close(out[3], 3.0);
        assert_close(out[4], 4.0);
    }

    #[test]
    fn batch_sma_handles_degenerate_inputs() {
        assert!(sma(&[], 3).is_empty());
        assert!(sma(&[1.0, 2.0], 0).is_empty());
        let short = sma(&[1.0, 2.0], 5);
        assert_eq!(short, vec![None, None]);
        assert_eq!(sma_last(&[1.0, 2.0], 5), None);
        assert_eq!(sma_last(&[1.0, 2.0], 0), None);
        assert_close(sma_last(&[1.0, 2.0, 3.0, 4.0], 2), 3.5);
    }

    #[test]
    fn streaming_sma_agrees_with_batch() {
        let values = [10.0, 11.0, 12.0, 9.0, 14.0, 14.0, 7.0];
        let batch = sma(&values, 4);
        let mut stream = Sma::new(4).expect("valid period");
        assert_eq!(stream.period(), 4);
        assert!(!stream.is_ready());
        for (i, &value) in values.iter().enumerate() {
            let got = stream.push(value);
            match (got, batch[i]) {
                (None, None) => {}
                (Some(a), Some(b)) => {
                    assert!((a - b).abs() < 1e-9, "index {i}: {a} vs {b}");
                }
                other => panic!("mismatch at index {i}: {other:?}"),
            }
        }
        assert!(stream.is_ready());
        assert_eq!(stream.count(), values.len());
        assert_close(stream.value(), 11.0);
    }

    #[test]
    fn streaming_sma_rejects_zero_period_and_resets() {
        assert!(Sma::new(0).is_none());
        let mut stream = Sma::new(2).expect("valid period");
        assert_eq!(stream.push(2.0), None);
        assert_close(stream.push(4.0), 3.0);
        stream.reset();
        assert_eq!(stream.count(), 0);
        assert!(!stream.is_ready());
        assert_eq!(stream.value(), None);
        assert_eq!(stream.push(10.0), None);
        assert_close(stream.push(20.0), 15.0);
    }

    #[test]
    fn non_finite_values_poison_window_until_evicted() {
        let values = [1.0, f64::NAN, 3.0, 4.0, 5.0];
        let out = sma(&values, 2);
        assert_eq!(out[0], None);
        assert_eq!(out[1], None);
        assert_eq!(out[2], None);
        assert_close(out[3], 3.5);
        assert_close(out[4], 4.5);
        assert_eq!(sma_last(&[1.0, f64::INFINITY], 2), None);

        let mut stream = Sma::new(2).expect("valid period");
        assert_eq!(stream.push(f64::NAN), None);
        assert_eq!(stream.push(2.0), None);
        assert_close(stream.push(4.0), 3.0);
    }

    #[test]
    fn relation_classifies_fast_vs_slow() {
        let rising = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        assert_eq!(
            sma_relation(&rising, 2, 4, 1e-9),
            Some(SmaRelation::FastAbove)
        );
        let falling = [6.0, 5.0, 4.0, 3.0, 2.0, 1.0];
        assert_eq!(
            sma_relation(&falling, 2, 4, 1e-9),
            Some(SmaRelation::FastBelow)
        );
        let flat = [3.0, 3.0, 3.0, 3.0];
        assert_eq!(
            sma_relation(&flat, 2, 4, 1e-9),
            Some(SmaRelation::Aligned)
        );
        assert_eq!(sma_relation(&flat, 2, 10, 1e-9), None);
        assert_eq!(sma_relation(&rising, 0, 4, 1e-9), None);
    }
}
