//! Exponential moving average (EMA) series for closed-bar indicator work.
//!
//! Definition used throughout this module:
//!
//! * Smoothing factor `k = 2 / (period + 1)`.
//! * The EMA is seeded at the first valid close: `ema_0 = close_0`.
//! * Each later valid close updates it as
//!   `ema_t = close_t * k + ema_{t-1} * (1 - k)`.
//! * Warmup availability rule: although the seeded value exists internally
//!   from the first bar, it is only *reported* once `period` valid bars have
//!   been seen. In a batch series with no invalid bars, indices
//!   `0..period - 1` are therefore `None` and index `period - 1` is the
//!   first `Some` value. A period of 1 is available immediately and tracks
//!   the close exactly (`k = 1`).
//!
//! This seeding choice is deliberately simple and deterministic. It is not
//! the SMA-seeded variant some charting packages use, so early values (once
//! reported) still carry some influence from the first close; that influence
//! decays by a factor of `(1 - k)` per bar. Consumers that need a longer
//! stabilisation window should simply start consuming later — for example,
//! an EMA200 regime slope over 96 bars needs 200 bars before the first
//! reported value and 96 further bars before that slope can be computed.
//!
//! Non-finite closes (`NaN`, infinities) are rejected: they produce `None`
//! for that bar, do not update the EMA state, and do not count toward
//! warmup. A period of 0 is invalid everywhere.
//!
//! This module only computes an indicator. It makes no claim about the
//! profitability or predictive value of any strategy built on it.

/// Returns the EMA smoothing factor `k = 2 / (period + 1)`.
///
/// Returns `None` for a period of 0, which has no meaningful smoothing
/// factor. For period 1 the factor is exactly 1.0; it decreases toward 0 as
/// the period grows.
#[must_use]
pub fn ema_smoothing_factor(period: usize) -> Option<f64> {
    if period == 0 {
        None
    } else {
        Some(2.0 / (period as f64 + 1.0))
    }
}

/// Returns the number of valid bars required before an EMA value is
/// reported for `period`, or `None` if the period is 0.
///
/// The warmup length equals the period itself: an EMA200 first reports on
/// its 200th valid bar.
#[must_use]
pub fn ema_warmup_bars(period: usize) -> Option<usize> {
    if period == 0 {
        None
    } else {
        Some(period)
    }
}

/// Returns the zero-based index of the first reported EMA value in a series
/// with no invalid bars, or `None` if the period is 0.
///
/// This is `period - 1`: index 0 for period 1, index 199 for period 200.
#[must_use]
pub fn ema_first_available_index(period: usize) -> Option<usize> {
    period.checked_sub(1)
}

/// Reports whether an EMA of `period` is available at zero-based `index`
/// in a series with no invalid bars.
///
/// Availability starts at index `period - 1` and holds for every later
/// index. Always `false` for a period of 0.
#[must_use]
pub fn ema_is_available_at(index: usize, period: usize) -> bool {
    match ema_first_available_index(period) {
        Some(first) => index >= first,
        None => false,
    }
}

/// Streaming EMA state: feed closes one bar at a time, in order.
///
/// The state is seeded at the first valid close and updated with
/// `k = 2 / (period + 1)`. Values are withheld (`None`) until `period`
/// valid bars have been seen, per the module-level warmup rule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ema {
    period: usize,
    smoothing: f64,
    value: Option<f64>,
    valid_bars: usize,
}

impl Ema {
    /// Creates an EMA for `period`, or `None` if the period is 0.
    #[must_use]
    pub fn new(period: usize) -> Option<Self> {
        ema_smoothing_factor(period).map(|smoothing| Self {
            period,
            smoothing,
            value: None,
            valid_bars: 0,
        })
    }

    /// Returns the period this EMA was created with.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Returns the smoothing factor `k = 2 / (period + 1)`.
    #[must_use]
    pub fn smoothing_factor(&self) -> f64 {
        self.smoothing
    }

    /// Returns how many valid (finite) closes have been fed so far.
    #[must_use]
    pub fn valid_bars(&self) -> usize {
        self.valid_bars
    }

    /// Returns `true` once warmup is complete, i.e. at least `period`
    /// valid bars have been seen and [`Ema::value`] reports a value.
    #[must_use]
    pub fn is_warm(&self) -> bool {
        self.valid_bars >= self.period
    }

    /// Returns the current EMA value if warmup is complete, else `None`.
    ///
    /// The seeded internal value is intentionally not exposed before
    /// warmup finishes, so callers cannot accidentally trade on it.
    #[must_use]
    pub fn value(&self) -> Option<f64> {
        if self.is_warm() {
            self.value
        } else {
            None
        }
    }

    /// Feeds one closed bar and returns the EMA value if it is available.
    ///
    /// The first valid close seeds the EMA. Later valid closes apply
    /// `ema = close * k + ema * (1 - k)`. The result is `None` until
    /// `period` valid bars have been seen. A non-finite close is rejected:
    /// it returns `None` and leaves the state (including the warmup count)
    /// unchanged.
    pub fn update(&mut self, close: f64) -> Option<f64> {
        if !close.is_finite() {
            return None;
        }
        self.value = Some(match self.value {
            None => close,
            Some(previous) => close * self.smoothing + previous * (1.0 - self.smoothing),
        });
        self.valid_bars = self.valid_bars.saturating_add(1);
        self.value()
    }

    /// Clears all state, keeping the period, as if newly created.
    ///
    /// The next valid close re-seeds the EMA and warmup starts again.
    pub fn reset(&mut self) {
        self.value = None;
        self.valid_bars = 0;
    }
}

/// Computes the EMA series for `closes`, one entry per input bar.
///
/// Entry `i` is `None` while warming up (fewer than `period` valid bars up
/// to and including bar `i`) or when `closes[i]` is non-finite; otherwise
/// it is the EMA after bar `i`. With no invalid bars this means indices
/// below `period - 1` are `None` and every later index is `Some`.
///
/// The EMA is seeded at the first valid close with `k = 2 / (period + 1)`.
/// A period of 0 yields an all-`None` series of the same length as the
/// input. The computation is causal: entry `i` depends only on closes up
/// to and including bar `i`, never on later bars.
#[must_use]
pub fn ema_series(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut ema = match Ema::new(period) {
        Some(ema) => ema,
        None => return vec![None; closes.len()],
    };
    closes.iter().map(|&close| ema.update(close)).collect()
}

/// Returns the final reported EMA value for `closes`, or `None` if warmup
/// never completes (fewer than `period` valid bars) or the period is 0.
///
/// Equivalent to the last `Some` entry of [`ema_series`], without building
/// the whole series. Note the last bar itself may be non-finite while an
/// earlier value was reported; that earlier value is what is returned.
#[must_use]
pub fn ema_last(closes: &[f64], period: usize) -> Option<f64> {
    let mut ema = Ema::new(period)?;
    let mut last = None;
    for &close in closes {
        if let Some(value) = ema.update(close) {
            last = Some(value);
        }
    }
    last
}

/// Returns the change in an EMA series over the last `lookback` bars:
/// `series[last] - series[last - lookback]`.
///
/// Both endpoints must be reported values (`Some`); otherwise the result
/// is `None`. A `lookback` of 0 or one reaching before the start of the
/// series also yields `None`. This is the raw difference, not normalised
/// per bar; divide by `lookback` if a per-bar slope is needed. For an
/// EMA200 regime check over 96 bars, call this on the EMA200 series with
/// `lookback = 96`.
#[must_use]
pub fn ema_slope(series: &[Option<f64>], lookback: usize) -> Option<f64> {
    if lookback == 0 || lookback >= series.len() {
        return None;
    }
    let last = series.len() - 1;
    match (series[last], series[last - lookback]) {
        (Some(current), Some(earlier)) => Some(current - earlier),
        _ => None,
    }
}

/// Reports whether an EMA series is rising over the last `lookback` bars.
///
/// Returns `Some(true)` if [`ema_slope`] is positive, `Some(false)` if it
/// is zero or negative, and `None` when the slope cannot be computed
/// because an endpoint is still warming up or out of range.
#[must_use]
pub fn ema_is_rising(series: &[Option<f64>], lookback: usize) -> Option<bool> {
    ema_slope(series, lookback).map(|slope| slope > 0.0)
}

#[cfg(test)]
mod tests {
    use super::{
        ema_first_available_index, ema_is_available_at, ema_is_rising, ema_last, ema_series,
        ema_slope, ema_smoothing_factor, ema_warmup_bars, Ema,
    };

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_series_close(actual: &[Option<f64>], expected: &[Option<f64>]) {
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(expected.iter()) {
            match (a, e) {
                (None, None) => {}
                (Some(a), Some(e)) => assert_close(*a, *e),
                _ => panic!("expected {e:?}, got {a:?}"),
            }
        }
    }

    #[test]
    fn smoothing_factor_matches_two_over_period_plus_one() {
        assert_close(ema_smoothing_factor(1).unwrap(), 1.0);
        assert_close(ema_smoothing_factor(3).unwrap(), 0.5);
        assert_close(ema_smoothing_factor(9).unwrap(), 0.2);
        assert_close(ema_smoothing_factor(200).unwrap(), 2.0 / 201.0);
        assert_eq!(ema_smoothing_factor(0), None);
    }

    #[test]
    fn warmup_rule_first_value_at_period_minus_one() {
        assert_eq!(ema_warmup_bars(200), Some(200));
        assert_eq!(ema_first_available_index(200), Some(199));
        assert_eq!(ema_first_available_index(1), Some(0));
        assert_eq!(ema_warmup_bars(0), None);
        assert_eq!(ema_first_available_index(0), None);
        assert!(!ema_is_available_at(198, 200));
        assert!(ema_is_available_at(199, 200));
        assert!(ema_is_available_at(10_000, 200));
        assert!(ema_is_available_at(0, 1));
        assert!(!ema_is_available_at(0, 0));
    }

    #[test]
    fn series_seeded_at_first_close_and_withheld_during_warmup() {
        // Period 3, k = 0.5: seed 10, then 11, 12.5, 14.25 internally;
        // only indices >= 2 are reported.
        let series = ema_series(&[10.0, 12.0, 14.0, 16.0], 3);
        assert_series_close(&series, &[None, None, Some(12.5), Some(14.25)]);
    }

    #[test]
    fn period_one_tracks_close_immediately() {
        let series = ema_series(&[5.0, 7.5, 6.0], 1);
        assert_series_close(&series, &[Some(5.0), Some(7.5), Some(6.0)]);
    }

    #[test]
    fn constant_closes_give_constant_ema() {
        let series = ema_series(&[42.0; 10], 5);
        assert_series_close(
            &series,
            &[
                None,
                None,
                None,
                None,
                Some(42.0),
                Some(42.0),
                Some(42.0),
                Some(42.0),
                Some(42.0),
                Some(42.0),
            ],
        );
    }

    #[test]
    fn streaming_matches_batch_and_reports_state() {
        let closes = [100.0, 102.0, 101.0, 105.0, 103.0, 108.0];
        let batch = ema_series(&closes, 4);
        let mut ema = Ema::new(4).unwrap();
        assert_eq!(ema.period(), 4);
        assert_close(ema.smoothing_factor(), 0.4);
        assert!(!ema.is_warm());
        assert_eq!(ema.value(), None);
        let streamed: Vec<Option<f64>> = closes.iter().map(|&c| ema.update(c)).collect();
        assert_series_close(&streamed, &batch);
        assert!(ema.is_warm());
        assert_eq!(ema.valid_bars(), closes.len());
        assert_close(ema.value().unwrap(), batch[5].unwrap());
        assert_close(ema_last(&closes, 4).unwrap(), batch[5].unwrap());
    }

    #[test]
    fn insufficient_bars_never_report() {
        let series = ema_series(&[10.0, 11.0], 200);
        assert_series_close(&series, &[None, None]);
        assert_eq!(ema_last(&[10.0, 11.0], 200), None);
        assert_eq!(ema_last(&[], 14), None);
        assert!(ema_series(&[], 14).is_empty());
    }

    #[test]
    fn zero_period_is_invalid_everywhere() {
        assert!(Ema::new(0).is_none());
        assert_series_close(&ema_series(&[1.0, 2.0], 0), &[None, None]);
        assert_eq!(ema_last(&[1.0, 2.0], 0), None);
    }

    #[test]
    fn non_finite_closes_are_rejected_without_touching_state() {
        let mut ema = Ema::new(2).unwrap();
        assert_eq!(ema.update(f64::NAN), None);
        assert_eq!(ema.valid_bars(), 0);
        assert_eq!(ema.update(10.0), None); // seed, still warming up
        assert_eq!(ema.update(f64::INFINITY), None);
        assert_eq!(ema.valid_bars(), 1);
        // k = 2/3: 13 * 2/3 + 10 * 1/3 = 12.
        assert_close(ema.update(13.0).unwrap(), 12.0);
        let series = ema_series(&[10.0, f64::NAN, 13.0], 2);
        assert_series_close(&series, &[None, None, Some(12.0)]);
    }

    #[test]
    fn reset_reseeds_and_restarts_warmup() {
        let mut ema = Ema::new(2).unwrap();
        ema.update(10.0);
        assert!(ema.update(13.0).is_some());
        ema.reset();
        assert_eq!(ema.valid_bars(), 0);
        assert!(!ema.is_warm());
        assert_eq!(ema.value(), None);
        assert_eq!(ema.update(20.0), None);
        // k = 2/3: 23 * 2/3 + 20 * 1/3 = 22.
        assert_close(ema.update(23.0).unwrap(), 22.0);
    }

    #[test]
    fn slope_and_rising_need_both_endpoints_reported() {
        let series = ema_series(&[10.0, 12.0, 14.0, 16.0], 3);
        assert_close(ema_slope(&series, 1).unwrap(), 1.75);
        assert_eq!(ema_is_rising(&series, 1), Some(true));
        // Lookback 2 reaches index 1, which is still warming up.
        assert_eq!(ema_slope(&series, 2), None);
        assert_eq!(ema_is_rising(&series, 2), None);
        assert_eq!(ema_slope(&series, 0), None);
        assert_eq!(ema_slope(&series, 99), None);
        assert_eq!(ema_slope(&[], 1), None);

        let falling = ema_series(&[16.0, 14.0, 12.0, 10.0], 3);
        assert_eq!(ema_is_rising(&falling, 1), Some(false));
        let flat = ema_series(&[10.0; 6], 3);
        assert_close(ema_slope(&flat, 2).unwrap(), 0.0);
        assert_eq!(ema_is_rising(&flat, 2), Some(false));
    }

    #[test]
    fn ema200_slope_over_96_bars_needs_296_bars() {
        // Rising closes: first EMA200 value at index 199, so a 96-bar
        // slope first becomes computable at index 295 (296 bars total).
        let closes: Vec<f64> = (0..296).map(|i| 100.0 + i as f64).collect();
        let series = ema_series(&closes, 200);
        assert_eq!(series[198], None);
        assert!(series[199].is_some());
        assert_eq!(ema_is_rising(&series[..295], 96), None);
        assert_eq!(ema_is_rising(&series, 96), Some(true));
        assert!(ema_slope(&series, 96).unwrap() > 0.0);
    }

    #[test]
    fn ema_lags_a_rising_series_and_stays_below_latest_close() {
        let closes: Vec<f64> = (0..50).map(|i| 100.0 + 2.0 * i as f64).collect();
        let series = ema_series(&closes, 10);
        let last = series[49].unwrap();
        assert!(last < closes[49]);
        assert!(last > closes[40]);
        // Monotone input gives a monotone reported EMA.
        for pair in series[9..].windows(2) {
            assert!(pair[1].unwrap() > pair[0].unwrap());
        }
    }
}
