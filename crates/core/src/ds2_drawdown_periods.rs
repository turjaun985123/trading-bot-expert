//! Drawdown period detection from a close-price series.
//!
//! A drawdown period starts at a running peak, falls to a trough, and ends
//! when a later close first reaches or exceeds that peak (the recovery).
//! A period still underwater at the end of the series has no recovery.
//!
//! This module is descriptive only: it measures past peak-to-trough
//! declines in supplied closes. It makes no forecast and no claim about
//! any strategy's profitability. Closes are used as given, so callers are
//! responsible for fees, slippage, gaps, and corporate-action adjustments
//! being reflected (or not) in the input series.
//!
//! Entries that are non-finite or non-positive are skipped when locating
//! peaks, troughs, and recoveries; reported indices always refer to
//! positions in the original slice.

/// One peak-to-trough decline, with its recovery if one occurred.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawdownPeriod {
    /// Index of the running peak that started the decline.
    pub peak_index: usize,
    /// Close at `peak_index`.
    pub peak_value: f64,
    /// Index of the lowest close before recovery (or series end).
    pub trough_index: usize,
    /// Close at `trough_index`.
    pub trough_value: f64,
    /// Index of the first close at or above `peak_value` after the
    /// trough, or `None` if the series ends still underwater.
    pub recovery_index: Option<usize>,
    /// Depth as a positive fraction of the peak:
    /// `(peak_value - trough_value) / peak_value`, in `(0, 1)`.
    pub depth_fraction: f64,
}

impl DrawdownPeriod {
    /// Depth in percent of the peak (for example `25.0` for a quarter).
    pub fn depth_percent(&self) -> f64 {
        self.depth_fraction * 100.0
    }

    /// Depth in basis points of the peak (10_000 bps = 100%).
    pub fn depth_bps(&self) -> f64 {
        self.depth_fraction * 10_000.0
    }

    /// Bars from peak to trough.
    pub fn peak_to_trough_bars(&self) -> usize {
        self.trough_index - self.peak_index
    }

    /// Bars from trough to recovery, or `None` if unrecovered.
    pub fn trough_to_recovery_bars(&self) -> Option<usize> {
        self.recovery_index.map(|r| r - self.trough_index)
    }

    /// Bars from peak to recovery (total underwater span), or `None`
    /// if unrecovered.
    pub fn peak_to_recovery_bars(&self) -> Option<usize> {
        self.recovery_index.map(|r| r - self.peak_index)
    }

    /// Whether the series recovered to the peak within the input.
    pub fn is_recovered(&self) -> bool {
        self.recovery_index.is_some()
    }
}

/// Aggregate counts and depths over all drawdown periods in a series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawdownSummary {
    /// Number of drawdown periods detected.
    pub period_count: usize,
    /// Periods that recovered to their peak.
    pub recovered_count: usize,
    /// Periods still underwater at the end (0 or 1 by construction).
    pub unrecovered_count: usize,
    /// Deepest `depth_fraction` seen, or `0.0` if there were none.
    pub max_depth_fraction: f64,
    /// Mean `depth_fraction` over all periods, or `0.0` if none.
    pub mean_depth_fraction: f64,
    /// Longest peak-to-trough span in bars, or `0` if none.
    pub longest_peak_to_trough_bars: usize,
}

/// Returns `true` for closes usable in peak/trough detection.
fn is_valid(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

/// Builds a period from its parts, computing the depth fraction.
fn make_period(
    peak_index: usize,
    peak_value: f64,
    trough_index: usize,
    trough_value: f64,
    recovery_index: Option<usize>,
) -> DrawdownPeriod {
    DrawdownPeriod {
        peak_index,
        peak_value,
        trough_index,
        trough_value,
        recovery_index,
        depth_fraction: (peak_value - trough_value) / peak_value,
    }
}

/// Detects every drawdown period in `closes`, in chronological order.
///
/// The running peak only moves up. While underwater, the trough tracks
/// the lowest close; the first close at or above the peak closes the
/// period as recovered and becomes the new running peak. A flat close
/// equal to the peak while not underwater keeps the earliest peak index.
/// A decline still open at the end is returned with
/// `recovery_index: None`. Monotonic non-decreasing series, empty
/// series, and series with no valid closes yield an empty vector.
pub fn drawdown_periods(closes: &[f64]) -> Vec<DrawdownPeriod> {
    let mut periods = Vec::new();
    let mut peak: Option<(usize, f64)> = None;
    let mut trough: Option<(usize, f64)> = None;

    for (index, &value) in closes.iter().enumerate() {
        if !is_valid(value) {
            continue;
        }
        let Some((peak_index, peak_value)) = peak else {
            peak = Some((index, value));
            continue;
        };
        match trough {
            None => {
                if value > peak_value {
                    peak = Some((index, value));
                } else if value < peak_value {
                    trough = Some((index, value));
                }
            }
            Some((trough_index, trough_value)) => {
                if value >= peak_value {
                    periods.push(make_period(
                        peak_index,
                        peak_value,
                        trough_index,
                        trough_value,
                        Some(index),
                    ));
                    peak = Some((index, value));
                    trough = None;
                } else if value < trough_value {
                    trough = Some((index, value));
                }
            }
        }
    }

    if let (Some((peak_index, peak_value)), Some((trough_index, trough_value))) = (peak, trough) {
        periods.push(make_period(
            peak_index,
            peak_value,
            trough_index,
            trough_value,
            None,
        ));
    }
    periods
}

/// Returns the deepest drawdown period, or `None` if there is none.
///
/// Ties in depth resolve to the earliest peak.
pub fn max_drawdown_period(closes: &[f64]) -> Option<DrawdownPeriod> {
    let mut best: Option<DrawdownPeriod> = None;
    for period in drawdown_periods(closes) {
        let replace = match best {
            None => true,
            Some(current) => period.depth_fraction > current.depth_fraction,
        };
        if replace {
            best = Some(period);
        }
    }
    best
}

/// Returns up to `limit` deepest periods, deepest first.
///
/// Ties in depth resolve to the earlier peak first. `limit == 0`
/// returns an empty vector.
pub fn top_drawdown_periods(closes: &[f64], limit: usize) -> Vec<DrawdownPeriod> {
    let mut periods = drawdown_periods(closes);
    periods.sort_by(|a, b| {
        b.depth_fraction
            .total_cmp(&a.depth_fraction)
            .then_with(|| a.peak_index.cmp(&b.peak_index))
    });
    periods.truncate(limit);
    periods
}

/// Per-bar drawdown from the running peak, aligned with `closes`.
///
/// Each valid entry is `close / running_peak - 1.0`, so values lie in
/// `(-1, 0]`, with `0.0` at new peaks. Invalid entries (non-finite or
/// non-positive) yield `f64::NAN` and do not move the running peak.
pub fn drawdown_series(closes: &[f64]) -> Vec<f64> {
    let mut series = Vec::with_capacity(closes.len());
    let mut peak: Option<f64> = None;
    for &value in closes {
        if !is_valid(value) {
            series.push(f64::NAN);
            continue;
        }
        let running_peak = match peak {
            Some(p) if p >= value => p,
            _ => value,
        };
        peak = Some(running_peak);
        series.push(value / running_peak - 1.0);
    }
    series
}

/// Current drawdown depth as a positive fraction: how far the last
/// valid close sits below the running peak over the whole series.
///
/// Returns `Some(0.0)` when the last valid close is at the peak, and
/// `None` when the series has no valid closes.
pub fn current_drawdown_fraction(closes: &[f64]) -> Option<f64> {
    let mut peak: Option<f64> = None;
    let mut last: Option<f64> = None;
    for &value in closes {
        if !is_valid(value) {
            continue;
        }
        peak = Some(match peak {
            Some(p) if p >= value => p,
            _ => value,
        });
        last = Some(value);
    }
    match (peak, last) {
        (Some(peak_value), Some(last_value)) => Some((peak_value - last_value) / peak_value),
        _ => None,
    }
}

/// Summarizes all drawdown periods in `closes`.
///
/// With no periods, counts and depths are zero.
pub fn summarize_drawdowns(closes: &[f64]) -> DrawdownSummary {
    let periods = drawdown_periods(closes);
    let period_count = periods.len();
    let recovered_count = periods.iter().filter(|p| p.is_recovered()).count();
    let max_depth_fraction = periods
        .iter()
        .map(|p| p.depth_fraction)
        .fold(0.0_f64, f64::max);
    let mean_depth_fraction = if period_count == 0 {
        0.0
    } else {
        periods.iter().map(|p| p.depth_fraction).sum::<f64>() / period_count as f64
    };
    let longest_peak_to_trough_bars = periods
        .iter()
        .map(|p| p.peak_to_trough_bars())
        .max()
        .unwrap_or(0);
    DrawdownSummary {
        period_count,
        recovered_count,
        unrecovered_count: period_count - recovered_count,
        max_depth_fraction,
        mean_depth_fraction,
        longest_peak_to_trough_bars,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn empty_and_invalid_series_have_no_periods() {
        assert!(drawdown_periods(&[]).is_empty());
        assert!(drawdown_periods(&[f64::NAN, -1.0, 0.0, f64::INFINITY]).is_empty());
        assert!(max_drawdown_period(&[]).is_none());
        assert!(current_drawdown_fraction(&[f64::NAN]).is_none());
    }

    #[test]
    fn monotonic_rise_has_no_drawdown() {
        let closes = [10.0, 11.0, 11.0, 12.5, 20.0];
        assert!(drawdown_periods(&closes).is_empty());
        approx(current_drawdown_fraction(&closes).unwrap(), 0.0);
        for value in drawdown_series(&closes) {
            approx(value, 0.0);
        }
    }

    #[test]
    fn single_recovered_period_reports_peak_trough_recovery() {
        // Peak 120 at 1, trough 90 at 3, recovery at 5 (125 >= 120).
        let closes = [100.0, 120.0, 110.0, 90.0, 100.0, 125.0, 130.0];
        let periods = drawdown_periods(&closes);
        assert_eq!(periods.len(), 1);
        let period = periods[0];
        assert_eq!(period.peak_index, 1);
        assert_eq!(period.trough_index, 3);
        assert_eq!(period.recovery_index, Some(5));
        assert!(period.is_recovered());
        approx(period.depth_fraction, 0.25);
        approx(period.depth_percent(), 25.0);
        approx(period.depth_bps(), 2_500.0);
        assert_eq!(period.peak_to_trough_bars(), 2);
        assert_eq!(period.trough_to_recovery_bars(), Some(2));
        assert_eq!(period.peak_to_recovery_bars(), Some(4));
    }

    #[test]
    fn unrecovered_period_at_series_end_has_no_recovery() {
        let closes = [50.0, 80.0, 60.0, 70.0, 40.0];
        let periods = drawdown_periods(&closes);
        assert_eq!(periods.len(), 1);
        let period = periods[0];
        assert_eq!(period.peak_index, 1);
        assert_eq!(period.trough_index, 4);
        assert_eq!(period.recovery_index, None);
        assert!(!period.is_recovered());
        assert_eq!(period.trough_to_recovery_bars(), None);
        approx(period.depth_fraction, 0.5);
        approx(current_drawdown_fraction(&closes).unwrap(), 0.5);
    }

    #[test]
    fn exact_peak_touch_counts_as_recovery() {
        let closes = [100.0, 80.0, 100.0, 90.0, 110.0];
        let periods = drawdown_periods(&closes);
        assert_eq!(periods.len(), 2);
        assert_eq!(periods[0].recovery_index, Some(2));
        approx(periods[0].depth_fraction, 0.2);
        assert_eq!(periods[1].peak_index, 2);
        assert_eq!(periods[1].trough_index, 3);
        assert_eq!(periods[1].recovery_index, Some(4));
        approx(periods[1].depth_fraction, 0.1);
    }

    #[test]
    fn max_and_top_periods_rank_by_depth() {
        // Depths: 10% (100->90), 40% (110->66), 20% (120->96, open).
        let closes = [100.0, 90.0, 110.0, 66.0, 120.0, 96.0];
        let periods = drawdown_periods(&closes);
        assert_eq!(periods.len(), 3);
        let max = max_drawdown_period(&closes).unwrap();
        assert_eq!(max.peak_index, 2);
        approx(max.depth_fraction, 0.4);

        let top = top_drawdown_periods(&closes, 2);
        assert_eq!(top.len(), 2);
        approx(top[0].depth_fraction, 0.4);
        approx(top[1].depth_fraction, 0.2);
        assert!(top_drawdown_periods(&closes, 0).is_empty());
        assert_eq!(top_drawdown_periods(&closes, 99).len(), 3);
    }

    #[test]
    fn drawdown_series_tracks_running_peak() {
        let closes = [100.0, 120.0, 90.0, 120.0, 60.0];
        let series = drawdown_series(&closes);
        assert_eq!(series.len(), closes.len());
        approx(series[0], 0.0);
        approx(series[1], 0.0);
        approx(series[2], -0.25);
        approx(series[3], 0.0);
        approx(series[4], -0.5);
    }

    #[test]
    fn invalid_entries_are_skipped_but_indices_preserved() {
        let closes = [f64::NAN, 100.0, -5.0, 75.0, f64::INFINITY, 100.0];
        let periods = drawdown_periods(&closes);
        assert_eq!(periods.len(), 1);
        assert_eq!(periods[0].peak_index, 1);
        assert_eq!(periods[0].trough_index, 3);
        assert_eq!(periods[0].recovery_index, Some(5));
        approx(periods[0].depth_fraction, 0.25);

        let series = drawdown_series(&closes);
        assert!(series[0].is_nan());
        assert!(series[2].is_nan());
        approx(series[3], -0.25);
    }

    #[test]
    fn summary_aggregates_periods() {
        // 20% recovered, then 50% unrecovered from the new peak.
        let closes = [100.0, 80.0, 100.0, 50.0];
        let summary = summarize_drawdowns(&closes);
        assert_eq!(summary.period_count, 2);
        assert_eq!(summary.recovered_count, 1);
        assert_eq!(summary.unrecovered_count, 1);
        approx(summary.max_depth_fraction, 0.5);
        approx(summary.mean_depth_fraction, 0.35);
        assert_eq!(summary.longest_peak_to_trough_bars, 1);

        let flat = summarize_drawdowns(&[10.0, 10.0]);
        assert_eq!(flat.period_count, 0);
        approx(flat.max_depth_fraction, 0.0);
        approx(flat.mean_depth_fraction, 0.0);
    }
}
