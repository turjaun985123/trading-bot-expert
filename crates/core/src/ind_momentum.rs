//! Rate of change (ROC) and momentum indicators.
//!
//! Momentum measures the absolute change in a value over a fixed lookback
//! period: `value[t] - value[t - period]`. Rate of change expresses the
//! same move relative to the earlier value, conventionally as a percentage:
//! `100 * (value[t] - value[t - period]) / value[t - period]`.
//!
//! This module is market-agnostic and standalone: it operates on plain
//! `f64` series (typically closing prices) with no I/O, no network access,
//! and no external crates. It makes no claim about predictive accuracy;
//! these are descriptive transforms of past data only.
//!
//! Series functions return one entry per input element, using `None` for
//! warm-up positions and for positions where the result is undefined
//! (non-finite inputs, or a zero denominator for ROC). They never panic on
//! empty or short inputs.

use std::collections::VecDeque;

/// Configuration for momentum / ROC calculations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MomentumConfig {
    /// Lookback period in bars. Must be at least 1.
    pub period: usize,
}

impl MomentumConfig {
    /// Creates a config, returning `None` when `period` is zero.
    #[must_use]
    pub fn new(period: usize) -> Option<Self> {
        if period == 0 {
            None
        } else {
            Some(Self { period })
        }
    }

    /// Returns `true` when the config can produce values.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.period >= 1
    }

    /// Number of warm-up bars before the first defined value.
    #[must_use]
    pub fn warm_up(&self) -> usize {
        self.period
    }
}

impl Default for MomentumConfig {
    fn default() -> Self {
        Self { period: 10 }
    }
}

/// Direction implied by the sign of a momentum / ROC reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MomentumDirection {
    /// Strictly positive reading.
    Rising,
    /// Strictly negative reading.
    Falling,
    /// Zero, or within the caller-supplied flat band.
    Flat,
}

/// Classifies a reading, treating magnitudes up to `flat_band` as flat.
///
/// A non-finite reading or a negative/non-finite `flat_band` yields
/// [`MomentumDirection::Flat`], so callers never act on garbage input.
#[must_use]
pub fn direction(value: f64, flat_band: f64) -> MomentumDirection {
    if !value.is_finite() || !flat_band.is_finite() || flat_band < 0.0 {
        return MomentumDirection::Flat;
    }
    if value > flat_band {
        MomentumDirection::Rising
    } else if value < -flat_band {
        MomentumDirection::Falling
    } else {
        MomentumDirection::Flat
    }
}

/// Momentum at a single pair of points: `current - past`.
///
/// Returns `None` when either input is non-finite or the result overflows
/// to a non-finite value.
#[must_use]
pub fn momentum_value(current: f64, past: f64) -> Option<f64> {
    if !current.is_finite() || !past.is_finite() {
        return None;
    }
    let result = current - past;
    if result.is_finite() {
        Some(result)
    } else {
        None
    }
}

/// Rate of change as a percentage at a single pair of points.
///
/// Returns `None` when either input is non-finite, `past` is zero, or the
/// result is non-finite.
#[must_use]
pub fn roc_value(current: f64, past: f64) -> Option<f64> {
    if !current.is_finite() || !past.is_finite() || past == 0.0 {
        return None;
    }
    let result = 100.0 * (current - past) / past;
    if result.is_finite() {
        Some(result)
    } else {
        None
    }
}

/// Rate of change as a plain ratio (`0.05` means +5%).
///
/// Returns `None` under the same conditions as [`roc_value`].
#[must_use]
pub fn roc_ratio_value(current: f64, past: f64) -> Option<f64> {
    roc_value(current, past).map(|percent| percent / 100.0)
}

/// Log return over the lookback: `ln(current / past)`.
///
/// Returns `None` when either input is non-finite or not strictly positive.
#[must_use]
pub fn log_momentum_value(current: f64, past: f64) -> Option<f64> {
    if !current.is_finite() || !past.is_finite() || current <= 0.0 || past <= 0.0 {
        return None;
    }
    let result = (current / past).ln();
    if result.is_finite() {
        Some(result)
    } else {
        None
    }
}

fn series_with<F>(values: &[f64], period: usize, f: F) -> Vec<Option<f64>>
where
    F: Fn(f64, f64) -> Option<f64>,
{
    let mut out = vec![None; values.len()];
    if period == 0 || values.len() <= period {
        return out;
    }
    for (index, slot) in out.iter_mut().enumerate().skip(period) {
        let past_index = match index.checked_sub(period) {
            Some(i) => i,
            None => continue,
        };
        *slot = f(values[index], values[past_index]);
    }
    out
}

/// Momentum series: `values[t] - values[t - period]` for each `t`.
///
/// The first `period` entries are `None`. A zero `period`, an empty input,
/// or an input no longer than `period` yields all-`None` (or empty) output
/// rather than panicking.
#[must_use]
pub fn momentum_series(values: &[f64], period: usize) -> Vec<Option<f64>> {
    series_with(values, period, momentum_value)
}

/// ROC series in percent; see [`roc_value`] for the undefined cases.
#[must_use]
pub fn roc_series(values: &[f64], period: usize) -> Vec<Option<f64>> {
    series_with(values, period, roc_value)
}

/// ROC series as a plain ratio; see [`roc_ratio_value`].
#[must_use]
pub fn roc_ratio_series(values: &[f64], period: usize) -> Vec<Option<f64>> {
    series_with(values, period, roc_ratio_value)
}

/// Log-momentum series; see [`log_momentum_value`].
#[must_use]
pub fn log_momentum_series(values: &[f64], period: usize) -> Vec<Option<f64>> {
    series_with(values, period, log_momentum_value)
}

fn latest_with<F>(values: &[f64], period: usize, f: F) -> Option<f64>
where
    F: Fn(f64, f64) -> Option<f64>,
{
    if period == 0 || values.len() <= period {
        return None;
    }
    let last = values.len().checked_sub(1)?;
    let past = last.checked_sub(period)?;
    f(values[last], values[past])
}

/// Most recent momentum value, or `None` if not yet defined.
#[must_use]
pub fn momentum_latest(values: &[f64], period: usize) -> Option<f64> {
    latest_with(values, period, momentum_value)
}

/// Most recent ROC value in percent, or `None` if not yet defined.
#[must_use]
pub fn roc_latest(values: &[f64], period: usize) -> Option<f64> {
    latest_with(values, period, roc_value)
}

/// Smoothed momentum: simple moving average of the momentum series.
///
/// `smooth_period` is the averaging window over defined momentum values.
/// Entries are `None` until `smooth_period` consecutive defined momentum
/// values are available; a `None` inside the window resets the average
/// rather than silently skipping bad data.
#[must_use]
pub fn smoothed_momentum_series(
    values: &[f64],
    period: usize,
    smooth_period: usize,
) -> Vec<Option<f64>> {
    let raw = momentum_series(values, period);
    let mut out = vec![None; raw.len()];
    if smooth_period == 0 || raw.len() < smooth_period {
        return out;
    }
    let mut window: VecDeque<f64> = VecDeque::with_capacity(smooth_period);
    let mut sum = 0.0_f64;
    for (index, entry) in raw.iter().enumerate() {
        match entry {
            Some(value) => {
                window.push_back(*value);
                sum += *value;
                if window.len() > smooth_period {
                    if let Some(old) = window.pop_front() {
                        sum -= old;
                    }
                }
                if window.len() == smooth_period {
                    #[allow(clippy::cast_precision_loss)]
                    let mean = sum / smooth_period as f64;
                    if mean.is_finite() {
                        out[index] = Some(mean);
                    }
                }
            }
            None => {
                window.clear();
                sum = 0.0;
            }
        }
    }
    out
}

/// Acceleration: change in momentum between consecutive bars.
///
/// Equivalent to a period-1 momentum of the momentum series. Useful for
/// spotting momentum that is itself speeding up or slowing down.
#[must_use]
pub fn momentum_acceleration_series(values: &[f64], period: usize) -> Vec<Option<f64>> {
    let raw = momentum_series(values, period);
    let mut out = vec![None; raw.len()];
    for index in 1..raw.len() {
        if let (Some(current), Some(previous)) = (raw[index], raw[index - 1]) {
            out[index] = momentum_value(current, previous);
        }
    }
    out
}

/// Streaming momentum / ROC calculator.
///
/// Feed values one at a time with [`MomentumState::push`]; each call
/// returns the reading for that bar once enough history exists. Memory use
/// is bounded by `period + 1` values regardless of stream length.
#[derive(Debug, Clone)]
pub struct MomentumState {
    /// Lookback period in bars.
    pub period: usize,
    /// Retained recent values, oldest first, capped at `period + 1`.
    pub history: VecDeque<f64>,
    /// Total number of values pushed so far.
    pub count: u64,
}

impl MomentumState {
    /// Creates a state, returning `None` when `period` is zero.
    #[must_use]
    pub fn new(period: usize) -> Option<Self> {
        if period == 0 {
            None
        } else {
            Some(Self {
                period,
                history: VecDeque::with_capacity(period.saturating_add(1)),
                count: 0,
            })
        }
    }

    /// Creates a state from a validated config.
    #[must_use]
    pub fn from_config(config: MomentumConfig) -> Option<Self> {
        Self::new(config.period)
    }

    /// Clears all history, as if newly constructed.
    pub fn reset(&mut self) {
        self.history.clear();
        self.count = 0;
    }

    /// Pushes one value and returns `(momentum, roc_percent)` for this bar.
    ///
    /// Both entries are `None` during warm-up. Momentum may be defined
    /// while ROC is `None` when the lookback value is zero.
    pub fn push(&mut self, value: f64) -> (Option<f64>, Option<f64>) {
        self.count = self.count.saturating_add(1);
        self.history.push_back(value);
        let cap = self.period.saturating_add(1);
        while self.history.len() > cap {
            self.history.pop_front();
        }
        if self.history.len() <= self.period {
            return (None, None);
        }
        let past = match self.history.front() {
            Some(v) => *v,
            None => return (None, None),
        };
        (momentum_value(value, past), roc_value(value, past))
    }

    /// Returns `true` once enough values have been pushed to produce output.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.history.len() > self.period
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a defined value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    #[test]
    fn momentum_and_roc_series_basic() {
        let values = [100.0, 102.0, 104.0, 110.0, 99.0];
        let momentum = momentum_series(&values, 2);
        assert_eq!(momentum.len(), values.len());
        assert!(momentum[0].is_none());
        assert!(momentum[1].is_none());
        assert_close(momentum[2], 4.0);
        assert_close(momentum[3], 8.0);
        assert_close(momentum[4], -5.0);

        let roc = roc_series(&values, 2);
        assert_close(roc[2], 4.0);
        assert_close(roc[4], 100.0 * -5.0 / 104.0);
        assert_close(roc_ratio_series(&values, 2)[2], 0.04);
        assert_close(momentum_latest(&values, 2), -5.0);
        assert_close(roc_latest(&values, 2), 100.0 * -5.0 / 104.0);
    }

    #[test]
    fn empty_short_and_zero_period_inputs_do_not_panic() {
        assert!(momentum_series(&[], 10).is_empty());
        assert_eq!(roc_series(&[1.0, 2.0], 10), vec![None, None]);
        assert_eq!(momentum_series(&[1.0, 2.0, 3.0], 0), vec![None; 3]);
        assert!(momentum_latest(&[], 1).is_none());
        assert!(roc_latest(&[5.0], 1).is_none());
        assert!(MomentumConfig::new(0).is_none());
        assert!(MomentumState::new(0).is_none());
        assert_eq!(MomentumConfig::default().warm_up(), 10);
    }

    #[test]
    fn undefined_cases_yield_none() {
        assert!(roc_value(10.0, 0.0).is_none());
        assert!(momentum_value(f64::NAN, 1.0).is_none());
        assert!(roc_value(1.0, f64::INFINITY).is_none());
        assert!(log_momentum_value(-1.0, 1.0).is_none());
        assert_close(log_momentum_value(std::f64::consts::E, 1.0), 1.0);
        let series = roc_series(&[0.0, 5.0, 10.0], 1);
        assert!(series[1].is_none());
        assert_close(series[2], 100.0);
    }

    #[test]
    fn streaming_state_matches_series() {
        let values = [10.0, 11.0, 12.0, 15.0, 14.0, 20.0];
        let expected_momentum = momentum_series(&values, 3);
        let expected_roc = roc_series(&values, 3);
        let mut state = MomentumState::new(3).expect("valid period");
        for (index, value) in values.iter().enumerate() {
            let (momentum, roc) = state.push(*value);
            assert_eq!(momentum.is_some(), expected_momentum[index].is_some());
            assert_eq!(roc.is_some(), expected_roc[index].is_some());
            if let Some(expected) = expected_momentum[index] {
                assert_close(momentum, expected);
            }
            if let Some(expected) = expected_roc[index] {
                assert_close(roc, expected);
            }
        }
        assert!(state.is_ready());
        assert_eq!(state.count, 6);
        state.reset();
        assert!(!state.is_ready());
        assert_eq!(state.count, 0);
    }

    #[test]
    fn smoothed_and_acceleration_series() {
        let values = [100.0, 101.0, 103.0, 106.0, 110.0];
        // Momentum (period 1): _, 1, 2, 3, 4. SMA-2 of that: _, _, 1.5, 2.5, 3.5.
        let smoothed = smoothed_momentum_series(&values, 1, 2);
        assert!(smoothed[0].is_none());
        assert!(smoothed[1].is_none());
        assert_close(smoothed[2], 1.5);
        assert_close(smoothed[3], 2.5);
        assert_close(smoothed[4], 3.5);
        assert_eq!(smoothed_momentum_series(&values, 1, 0), vec![None; 5]);

        let acceleration = momentum_acceleration_series(&values, 1);
        assert!(acceleration[0].is_none());
        assert!(acceleration[1].is_none());
        assert_close(acceleration[2], 1.0);
        assert_close(acceleration[4], 1.0);
    }

    #[test]
    fn direction_classification() {
        assert_eq!(direction(2.0, 0.5), MomentumDirection::Rising);
        assert_eq!(direction(-2.0, 0.5), MomentumDirection::Falling);
        assert_eq!(direction(0.5, 0.5), MomentumDirection::Flat);
        assert_eq!(direction(f64::NAN, 0.5), MomentumDirection::Flat);
        assert_eq!(direction(2.0, -1.0), MomentumDirection::Flat);
    }
}
