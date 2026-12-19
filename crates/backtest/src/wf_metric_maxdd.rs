//! Maximum drawdown of a walk-forward out-of-sample equity series.
//!
//! In the Step 4 walk-forward evaluation, each fold's test window produces
//! an equity series (oldest first) under the recorded-data replay: signals
//! are taken on closed bars, fills happen at the next open, and fees plus
//! slippage are charged per side. This module measures the worst
//! peak-to-trough decline of such a series so folds (and the compounded
//! out-of-sample curve) can be compared on a risk basis, not only on
//! final return.
//!
//! Definitions used here:
//!
//! * The running peak at index `i` is the maximum finite equity value at
//!   any index `<= i`.
//! * The drawdown at index `i` is the fractional decline from that peak:
//!   `(peak - equity[i]) / peak` for a positive peak.
//! * The maximum drawdown is the largest such fraction over the series.
//!   Selection is by fraction, not by absolute currency amount, so a
//!   25% decline early in the curve outranks a larger absolute but
//!   smaller fractional decline later. Ties keep the earliest episode.
//!
//! Non-finite samples (`NaN`, infinities) are ignored for peak and trough
//! tracking; their positions still count in reported indices, so indices
//! always refer to positions in the caller's original slice. Empty and
//! single-point series have zero drawdown and never panic.
//!
//! This is a measurement utility only. A drawdown figure describes what
//! happened on recorded data under stated cost assumptions; it is not a
//! claim about future performance, profitability, or strategy quality.

/// The worst peak-to-trough decline found in an equity series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WfMaxDrawdown {
    /// Index of the peak preceding the worst trough.
    pub peak_index: usize,
    /// Index of the trough of the worst decline.
    pub trough_index: usize,
    /// Equity value at `peak_index`.
    pub peak_value: f64,
    /// Equity value at `trough_index`.
    pub trough_value: f64,
    /// `peak_value - trough_value`; always greater than or equal to zero.
    pub absolute: f64,
    /// Fractional decline from the peak, e.g. `0.25` for a quarter lost.
    ///
    /// For a positive peak this is `absolute / peak_value`. It exceeds
    /// `1.0` only when equity goes negative from a positive peak, in
    /// which case the true ratio is reported. For a negative peak the
    /// denominator is `peak_value.abs()`. For a zero peak with a
    /// negative trough it is defined as `1.0` (total-loss convention),
    /// since no finite ratio exists.
    pub fraction: f64,
}

impl WfMaxDrawdown {
    /// The zero drawdown reported for empty or never-declining series.
    pub fn zero() -> Self {
        Self {
            peak_index: 0,
            trough_index: 0,
            peak_value: 0.0,
            trough_value: 0.0,
            absolute: 0.0,
            fraction: 0.0,
        }
    }

    /// The drawdown as a percentage of the peak (e.g. `25.0`).
    pub fn percent(&self) -> f64 {
        self.fraction * 100.0
    }

    /// Bars from peak to trough: `trough_index - peak_index`.
    pub fn duration_bars(&self) -> usize {
        self.trough_index.saturating_sub(self.peak_index)
    }

    /// True when equity never declined below a prior peak.
    pub fn is_zero(&self) -> bool {
        self.absolute <= 0.0
    }

    /// First index after the trough at which equity recovers to at least
    /// the peak value, or `None` if the series never recovers within
    /// the supplied slice. Non-finite samples cannot count as recovery.
    pub fn recovery_index(&self, equity: &[f64]) -> Option<usize> {
        let start = self.trough_index.checked_add(1)?;
        equity
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, value)| value.is_finite() && **value >= self.peak_value)
            .map(|(index, _)| index)
    }

    /// Bars from trough to recovery, or `None` if never recovered.
    pub fn recovery_bars(&self, equity: &[f64]) -> Option<usize> {
        self.recovery_index(equity)
            .map(|index| index.saturating_sub(self.trough_index))
    }
}

/// Fractional decline from `peak` down to `value`, per the conventions
/// documented on [`WfMaxDrawdown::fraction`]. Never negative.
fn decline_fraction(peak: f64, value: f64) -> f64 {
    let absolute = peak - value;
    if absolute <= 0.0 {
        return 0.0;
    }
    if peak > 0.0 {
        absolute / peak
    } else if peak < 0.0 {
        absolute / peak.abs()
    } else {
        // Zero peak, negative value: no finite ratio exists.
        1.0
    }
}

/// Maximum drawdown of `equity` (oldest first), selected by fractional
/// decline with the earliest episode winning ties.
///
/// When the series never declines, the result is zero drawdown anchored
/// at the first finite sample (peak and trough both at that index), so
/// callers can still read a meaningful `peak_value`. For an empty or
/// all-non-finite series the result is [`WfMaxDrawdown::zero`].
pub fn max_drawdown(equity: &[f64]) -> WfMaxDrawdown {
    let mut best: Option<WfMaxDrawdown> = None;
    let mut peak_index = 0_usize;
    let mut peak_value = f64::NEG_INFINITY;

    for (index, &value) in equity.iter().enumerate() {
        if !value.is_finite() {
            continue;
        }
        if value > peak_value {
            peak_value = value;
            peak_index = index;
        }
        let fraction = decline_fraction(peak_value, value);
        let is_worse = match best {
            None => true,
            Some(current) => fraction > current.fraction,
        };
        if is_worse {
            best = Some(WfMaxDrawdown {
                peak_index,
                trough_index: index,
                peak_value,
                trough_value: value,
                absolute: peak_value - value,
                fraction,
            });
        }
    }

    best.unwrap_or_else(WfMaxDrawdown::zero)
}

/// Drawdown fraction at every index, aligned with `equity`.
///
/// Entries before the first finite sample, and non-finite samples
/// themselves, report `0.0`. A new peak reports `0.0`.
pub fn drawdown_series(equity: &[f64]) -> Vec<f64> {
    let mut series = Vec::with_capacity(equity.len());
    let mut peak_value = f64::NEG_INFINITY;
    for &value in equity {
        if !value.is_finite() {
            series.push(0.0);
            continue;
        }
        if value > peak_value {
            peak_value = value;
        }
        series.push(decline_fraction(peak_value, value));
    }
    series
}

/// Drawdown fraction at the last finite sample, i.e. how far the series
/// currently sits below its running peak. `0.0` for empty input.
pub fn current_drawdown(equity: &[f64]) -> f64 {
    drawdown_series(equity)
        .into_iter()
        .zip(equity.iter())
        .rev()
        .find(|(_, value)| value.is_finite())
        .map(|(fraction, _)| fraction)
        .unwrap_or(0.0)
}

/// Number of finite samples sitting strictly below the running peak
/// ("underwater" bars). Non-finite samples are not counted.
pub fn underwater_bars(equity: &[f64]) -> usize {
    let mut peak_value = f64::NEG_INFINITY;
    let mut count = 0_usize;
    for &value in equity {
        if !value.is_finite() {
            continue;
        }
        if value > peak_value {
            peak_value = value;
        } else if value < peak_value {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn empty_and_single_point_have_zero_drawdown() {
        let empty = max_drawdown(&[]);
        assert!(empty.is_zero());
        assert_eq!(empty.peak_index, 0);
        assert_eq!(empty.trough_index, 0);
        assert_close(empty.fraction, 0.0);

        let single = max_drawdown(&[100.0]);
        assert!(single.is_zero());
        assert_close(single.peak_value, 100.0);
        assert_eq!(single.duration_bars(), 0);
    }

    #[test]
    fn monotonic_rise_has_zero_drawdown() {
        let equity = [100.0, 105.0, 110.0, 110.0, 130.0];
        let dd = max_drawdown(&equity);
        assert!(dd.is_zero());
        assert_close(dd.fraction, 0.0);
        assert_close(dd.percent(), 0.0);
        assert_eq!(underwater_bars(&equity), 0);
        assert_close(current_drawdown(&equity), 0.0);
    }

    #[test]
    fn simple_peak_to_trough_is_measured() {
        // Peak 120 at index 1, trough 90 at index 2: 30 lost, 25%.
        let equity = [100.0, 120.0, 90.0, 110.0];
        let dd = max_drawdown(&equity);
        assert_eq!(dd.peak_index, 1);
        assert_eq!(dd.trough_index, 2);
        assert_close(dd.peak_value, 120.0);
        assert_close(dd.trough_value, 90.0);
        assert_close(dd.absolute, 30.0);
        assert_close(dd.fraction, 0.25);
        assert_close(dd.percent(), 25.0);
        assert_eq!(dd.duration_bars(), 1);
    }

    #[test]
    fn selection_is_by_fraction_not_absolute_amount() {
        // 200 -> 150 loses 50 (25%); later 1000 -> 800 loses 200 (20%).
        // The earlier, fractionally worse episode must win.
        let equity = [200.0, 150.0, 1000.0, 800.0];
        let dd = max_drawdown(&equity);
        assert_eq!(dd.peak_index, 0);
        assert_eq!(dd.trough_index, 1);
        assert_close(dd.absolute, 50.0);
        assert_close(dd.fraction, 0.25);
    }

    #[test]
    fn ties_keep_the_earliest_episode() {
        // Two separate 20% declines; the first one is reported.
        let equity = [100.0, 80.0, 100.0, 80.0, 100.0];
        let dd = max_drawdown(&equity);
        assert_eq!(dd.peak_index, 0);
        assert_eq!(dd.trough_index, 1);
        assert_close(dd.fraction, 0.2);
    }

    #[test]
    fn recovery_index_and_bars_are_found() {
        let equity = [100.0, 120.0, 90.0, 110.0, 121.0, 130.0];
        let dd = max_drawdown(&equity);
        assert_eq!(dd.recovery_index(&equity), Some(4));
        assert_eq!(dd.recovery_bars(&equity), Some(2));

        // Never recovering within the slice reports None.
        let unrecovered = [100.0, 120.0, 90.0, 110.0];
        let dd = max_drawdown(&unrecovered);
        assert_eq!(dd.recovery_index(&unrecovered), None);
        assert_eq!(dd.recovery_bars(&unrecovered), None);
    }

    #[test]
    fn series_current_and_underwater_agree() {
        let equity = [100.0, 120.0, 90.0, 110.0, 60.0];
        let series = drawdown_series(&equity);
        assert_eq!(series.len(), equity.len());
        assert_close(series[0], 0.0);
        assert_close(series[1], 0.0);
        assert_close(series[2], 0.25);
        assert_close(series[3], 10.0 / 120.0);
        assert_close(series[4], 0.5);
        assert_close(current_drawdown(&equity), 0.5);
        assert_eq!(underwater_bars(&equity), 3);
        assert_close(max_drawdown(&equity).fraction, 0.5);
    }

    #[test]
    fn non_finite_samples_are_ignored_but_keep_indices() {
        let equity = [100.0, f64::NAN, 120.0, f64::INFINITY, 60.0];
        let dd = max_drawdown(&equity);
        assert_eq!(dd.peak_index, 2);
        assert_eq!(dd.trough_index, 4);
        assert_close(dd.fraction, 0.5);
        let series = drawdown_series(&equity);
        assert_close(series[1], 0.0);
        assert_close(series[3], 0.0);
        assert_eq!(underwater_bars(&equity), 1);

        let all_bad = max_drawdown(&[f64::NAN, f64::NEG_INFINITY]);
        assert!(all_bad.is_zero());
        assert_close(current_drawdown(&[f64::NAN]), 0.0);
    }

    #[test]
    fn negative_trough_reports_fraction_above_one() {
        // 100 -> -50 loses 150, i.e. 150% of the peak.
        let dd = max_drawdown(&[100.0, 40.0, -50.0]);
        assert_eq!(dd.peak_index, 0);
        assert_eq!(dd.trough_index, 2);
        assert_close(dd.absolute, 150.0);
        assert_close(dd.fraction, 1.5);
    }

    #[test]
    fn zero_peak_convention_is_total_loss() {
        let dd = max_drawdown(&[0.0, -10.0]);
        assert_eq!(dd.peak_index, 0);
        assert_eq!(dd.trough_index, 1);
        assert_close(dd.absolute, 10.0);
        assert_close(dd.fraction, 1.0);
    }
}
