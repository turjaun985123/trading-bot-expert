//! Maximum drawdown computed from an equity curve.
//!
//! Drawdown is the peak-to-trough decline of equity before a new peak is
//! reached. This module reports the worst such decline in absolute terms
//! (currency units of the curve) and as a fraction of the peak value,
//! together with the bar indices of the peak and trough so callers can
//! locate the episode in time.
//!
//! The module is market-agnostic: it operates on a plain `&[f64]` equity
//! series (oldest first) and makes no assumptions about the instrument,
//! venue, or bar interval. Non-finite samples (`NaN`, infinities) are
//! ignored for peak/trough tracking so a single bad sample cannot poison
//! the result; their indices are preserved in reported positions.
//! Empty or single-point curves have no drawdown and never panic.
//!
//! This is a measurement utility only. It makes no claim about future
//! performance, profitability, or strategy quality.

/// The worst peak-to-trough decline found in an equity curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaxDrawdown {
    /// Index of the peak that precedes the worst trough.
    pub peak_index: usize,
    /// Index of the trough of the worst decline.
    pub trough_index: usize,
    /// Equity value at `peak_index`.
    pub peak_value: f64,
    /// Equity value at `trough_index`.
    pub trough_value: f64,
    /// `peak_value - trough_value`; always greater than or equal to zero.
    pub absolute_drawdown: f64,
    /// `absolute_drawdown / peak_value` in `[0.0, 1.0]` for positive peaks.
    ///
    /// Zero when the peak is not positive (a fractional decline from a
    /// zero or negative peak is not meaningful) or when there is no
    /// decline. It can exceed `1.0` only if equity goes negative from a
    /// positive peak, in which case the true ratio is reported.
    pub fraction: f64,
    /// Bars from peak to trough: `trough_index - peak_index`.
    pub peak_to_trough_bars: usize,
}

impl MaxDrawdown {
    /// The drawdown expressed as a percentage of the peak (e.g. `25.0`
    /// for a quarter of peak equity lost).
    pub fn percent(&self) -> f64 {
        self.fraction * 100.0
    }

    /// True when equity never declined below a prior peak.
    pub fn is_zero(&self) -> bool {
        self.absolute_drawdown <= 0.0
    }

    /// First index after the trough at which equity recovers to at least
    /// the peak value, or `None` if the curve never recovers (or the
    /// supplied curve is shorter than the trough position).
    pub fn recovery_index(&self, equity: &[f64]) -> Option<usize> {
        let start = self.trough_index.checked_add(1)?;
        equity
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, value)| value.is_finite() && **value >= self.peak_value)
            .map(|(index, _)| index)
    }

    /// Bars spent under water: from the peak until recovery, or until the
    /// last sample of `equity` if recovery never happens. Zero when there
    /// is no drawdown or the curve ends at or before the peak.
    pub fn underwater_bars(&self, equity: &[f64]) -> usize {
        if self.is_zero() || equity.is_empty() {
            return 0;
        }
        let end = match self.recovery_index(equity) {
            Some(index) => index,
            None => equity.len() - 1,
        };
        end.saturating_sub(self.peak_index)
    }
}

/// Computes the maximum drawdown of `equity` (oldest sample first).
///
/// Returns `None` when the curve contains fewer than two finite samples,
/// because no decline can be observed. Otherwise returns the worst
/// peak-to-trough episode; a monotonically non-decreasing curve yields a
/// zero drawdown anchored at the first finite sample.
///
/// When several episodes tie for the largest absolute decline, the
/// earliest trough is reported.
pub fn max_drawdown(equity: &[f64]) -> Option<MaxDrawdown> {
    let mut peak_index: Option<usize> = None;
    let mut peak_value = 0.0_f64;
    let mut best: Option<MaxDrawdown> = None;
    let mut finite_count = 0_usize;

    for (index, &value) in equity.iter().enumerate() {
        if !value.is_finite() {
            continue;
        }
        finite_count = finite_count.saturating_add(1);

        match peak_index {
            None => {
                peak_index = Some(index);
                peak_value = value;
                best = Some(MaxDrawdown {
                    peak_index: index,
                    trough_index: index,
                    peak_value: value,
                    trough_value: value,
                    absolute_drawdown: 0.0,
                    fraction: 0.0,
                    peak_to_trough_bars: 0,
                });
            }
            Some(current_peak) => {
                if value >= peak_value {
                    peak_index = Some(index);
                    peak_value = value;
                } else {
                    let absolute = peak_value - value;
                    let is_worse = match best {
                        Some(existing) => absolute > existing.absolute_drawdown,
                        None => true,
                    };
                    if is_worse {
                        let fraction = if peak_value > 0.0 {
                            absolute / peak_value
                        } else {
                            0.0
                        };
                        best = Some(MaxDrawdown {
                            peak_index: current_peak,
                            trough_index: index,
                            peak_value,
                            trough_value: value,
                            absolute_drawdown: absolute,
                            fraction,
                            peak_to_trough_bars: index.saturating_sub(current_peak),
                        });
                    }
                }
            }
        }
    }

    if finite_count < 2 {
        return None;
    }
    best
}

/// Maximum drawdown as a fraction of peak equity, or `0.0` when the
/// curve is too short to measure.
pub fn max_drawdown_fraction(equity: &[f64]) -> f64 {
    match max_drawdown(equity) {
        Some(drawdown) => drawdown.fraction,
        None => 0.0,
    }
}

/// Maximum drawdown as a percentage of peak equity, or `0.0` when the
/// curve is too short to measure.
pub fn max_drawdown_percent(equity: &[f64]) -> f64 {
    max_drawdown_fraction(equity) * 100.0
}

/// Maximum drawdown in the curve's own units, or `0.0` when the curve is
/// too short to measure.
pub fn max_drawdown_absolute(equity: &[f64]) -> f64 {
    match max_drawdown(equity) {
        Some(drawdown) => drawdown.absolute_drawdown,
        None => 0.0,
    }
}

/// Per-bar drawdown series: for each sample, its fractional decline from
/// the highest finite equity seen up to and including that sample.
///
/// Values are in `[-1.0, 0.0]` for non-negative equity (`0.0` at a new
/// peak, `-0.25` when equity sits 25% below the running peak). Samples
/// before the first finite value, non-finite samples, and samples under
/// a non-positive peak report `0.0`. The returned vector has the same
/// length as `equity`.
pub fn drawdown_series(equity: &[f64]) -> Vec<f64> {
    let mut series = Vec::with_capacity(equity.len());
    let mut running_peak: Option<f64> = None;

    for &value in equity {
        if !value.is_finite() {
            series.push(0.0);
            continue;
        }
        let peak = match running_peak {
            Some(peak) if peak >= value => peak,
            _ => {
                running_peak = Some(value);
                value
            }
        };
        if peak > 0.0 && value < peak {
            series.push(-((peak - value) / peak));
        } else {
            series.push(0.0);
        }
    }

    series
}

/// Fractional drawdown of the last finite sample from the running peak,
/// as a non-negative fraction. Zero for empty, single-point, or
/// at-peak curves.
pub fn current_drawdown_fraction(equity: &[f64]) -> f64 {
    let mut peak: Option<f64> = None;
    let mut last: Option<f64> = None;

    for &value in equity {
        if !value.is_finite() {
            continue;
        }
        last = Some(value);
        peak = Some(match peak {
            Some(current) if current >= value => current,
            _ => value,
        });
    }

    match (peak, last) {
        (Some(peak_value), Some(last_value)) if peak_value > 0.0 && last_value < peak_value => {
            (peak_value - last_value) / peak_value
        }
        _ => 0.0,
    }
}

/// Longest run of consecutive bars spent below the running peak.
///
/// A bar counts as under water when its finite equity is strictly below
/// the highest finite equity seen before it. Non-finite samples break a
/// run. Returns zero for curves that never decline.
pub fn longest_underwater_bars(equity: &[f64]) -> usize {
    let mut running_peak: Option<f64> = None;
    let mut current_run = 0_usize;
    let mut longest_run = 0_usize;

    for &value in equity {
        if !value.is_finite() {
            current_run = 0;
            continue;
        }
        match running_peak {
            None => running_peak = Some(value),
            Some(peak) if value >= peak => {
                running_peak = Some(value);
                current_run = 0;
            }
            Some(_) => {
                current_run = current_run.saturating_add(1);
                if current_run > longest_run {
                    longest_run = current_run;
                }
            }
        }
    }

    longest_run
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPSILON: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPSILON,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn finds_worst_peak_to_trough_episode() {
        // Peak 120 at index 2, trough 90 at index 4: 30 absolute, 25%.
        // The later dip to 100 from 130 is smaller in absolute terms.
        let equity = [100.0, 110.0, 120.0, 100.0, 90.0, 130.0, 100.0];
        let drawdown = max_drawdown(&equity).expect("curve is long enough");
        assert_eq!(drawdown.peak_index, 2);
        assert_eq!(drawdown.trough_index, 4);
        assert_close(drawdown.peak_value, 120.0);
        assert_close(drawdown.trough_value, 90.0);
        assert_close(drawdown.absolute_drawdown, 30.0);
        assert_close(drawdown.fraction, 0.25);
        assert_close(drawdown.percent(), 25.0);
        assert_eq!(drawdown.peak_to_trough_bars, 2);
        assert!(!drawdown.is_zero());
    }

    #[test]
    fn monotonic_and_short_curves_have_no_drawdown() {
        let rising = [100.0, 101.0, 102.0, 103.0];
        let drawdown = max_drawdown(&rising).expect("curve is long enough");
        assert!(drawdown.is_zero());
        assert_close(drawdown.fraction, 0.0);
        assert_close(max_drawdown_percent(&rising), 0.0);
        assert_eq!(longest_underwater_bars(&rising), 0);

        assert!(max_drawdown(&[]).is_none());
        assert!(max_drawdown(&[100.0]).is_none());
        assert_close(max_drawdown_fraction(&[]), 0.0);
        assert_close(max_drawdown_absolute(&[100.0]), 0.0);
        assert!(drawdown_series(&[]).is_empty());
    }

    #[test]
    fn recovery_and_underwater_duration() {
        let equity = [100.0, 120.0, 90.0, 110.0, 125.0, 80.0];
        let drawdown = max_drawdown(&equity).expect("curve is long enough");
        // Worst decline is 125 -> 80, which never recovers in this curve.
        assert_eq!(drawdown.peak_index, 4);
        assert_eq!(drawdown.trough_index, 5);
        assert_eq!(drawdown.recovery_index(&equity), None);
        assert_eq!(drawdown.underwater_bars(&equity), 1);

        let recovering = [100.0, 120.0, 90.0, 110.0, 121.0];
        let first = max_drawdown(&recovering).expect("curve is long enough");
        assert_eq!(first.recovery_index(&recovering), Some(4));
        assert_eq!(first.underwater_bars(&recovering), 3);
        assert_eq!(longest_underwater_bars(&recovering), 2);
    }

    #[test]
    fn series_and_current_drawdown_track_running_peak() {
        let equity = [100.0, 120.0, 90.0, 96.0];
        let series = drawdown_series(&equity);
        assert_eq!(series.len(), equity.len());
        assert_close(series[0], 0.0);
        assert_close(series[1], 0.0);
        assert_close(series[2], -0.25);
        assert_close(series[3], -0.2);
        assert_close(current_drawdown_fraction(&equity), 0.2);
        assert_close(current_drawdown_fraction(&[]), 0.0);
    }

    #[test]
    fn non_finite_and_negative_equity_are_handled() {
        let equity = [100.0, f64::NAN, 50.0, f64::INFINITY, 80.0];
        let drawdown = max_drawdown(&equity).expect("finite samples exist");
        assert_eq!(drawdown.peak_index, 0);
        assert_eq!(drawdown.trough_index, 2);
        assert_close(drawdown.fraction, 0.5);

        // Equity falling below zero reports a fraction above 1.0.
        let wiped = [100.0, -20.0];
        let drawdown = max_drawdown(&wiped).expect("curve is long enough");
        assert_close(drawdown.absolute_drawdown, 120.0);
        assert_close(drawdown.fraction, 1.2);

        // A non-positive peak yields a zero fraction, not a panic or NaN.
        let negative = [-50.0, -100.0];
        let drawdown = max_drawdown(&negative).expect("curve is long enough");
        assert_close(drawdown.absolute_drawdown, 50.0);
        assert_close(drawdown.fraction, 0.0);
    }
}
