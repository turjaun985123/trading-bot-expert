//! Drawdown series and maximum drawdown from equity points.
//!
//! Pure, standalone logic for the backtest crate: given an ordered equity
//! curve (for example from a BTCUSDT 15m MA-crossover backtest), this module
//! computes the running drawdown at every point, the worst peak-to-trough
//! decline, the distinct underwater episodes, and a small summary.
//!
//! Conventions:
//! - Drawdown is reported as a positive magnitude: `peak - equity` in
//!   absolute terms and `(peak - equity) / peak` as a fraction
//!   (`0.25` means 25% below the running peak). Use
//!   [`DrawdownPoint::drawdown_percent`] for the percentage form.
//! - The running peak only moves on a strictly greater equity, so the
//!   earliest index attaining a peak is retained.
//! - Points whose equity is not finite (`NaN`, infinities) are skipped:
//!   they emit no [`DrawdownPoint`] and do not move the peak. Indices in
//!   results always refer to positions in the original input slice.
//! - When the running peak is zero or negative the fraction is reported
//!   as `0.0` (a percentage of a non-positive peak is meaningless), while
//!   the absolute drawdown is still reported.
//! - Empty or single-point inputs never panic; they yield empty series,
//!   `None`, or a zeroed summary as appropriate.
//!
//! No network, file I/O, API keys, or order placement live here; this is
//! measurement only and makes no profit or accuracy claim.

/// One point on an equity curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquityPoint {
    /// Timestamp of the point, milliseconds since the Unix epoch.
    pub timestamp_ms: i64,
    /// Account equity at that time, in quote-currency units.
    pub equity: f64,
}

impl EquityPoint {
    /// Creates an equity point.
    pub fn new(timestamp_ms: i64, equity: f64) -> Self {
        Self {
            timestamp_ms,
            equity,
        }
    }

    /// Returns `true` when the equity value is finite and usable.
    pub fn is_valid(&self) -> bool {
        self.equity.is_finite()
    }
}

/// Drawdown state at a single equity point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawdownPoint {
    /// Index of the point in the original input slice.
    pub index: usize,
    /// Timestamp copied from the input point.
    pub timestamp_ms: i64,
    /// Equity at this point.
    pub equity: f64,
    /// Running peak equity up to and including this point.
    pub peak_equity: f64,
    /// Index of the point that set the running peak.
    pub peak_index: usize,
    /// Absolute drawdown: `peak_equity - equity`, never negative.
    pub drawdown_abs: f64,
    /// Fractional drawdown: `drawdown_abs / peak_equity` when the peak is
    /// positive, otherwise `0.0`. May exceed `1.0` if equity went negative.
    pub drawdown_fraction: f64,
}

impl DrawdownPoint {
    /// Returns `true` when equity is below the running peak.
    pub fn is_underwater(&self) -> bool {
        self.drawdown_abs > 0.0
    }

    /// Drawdown expressed as a percentage (`25.0` means 25% below peak).
    pub fn drawdown_percent(&self) -> f64 {
        self.drawdown_fraction * 100.0
    }

    /// Number of input positions since the peak was set.
    pub fn points_since_peak(&self) -> usize {
        self.index.saturating_sub(self.peak_index)
    }
}

/// The worst peak-to-trough decline in an equity curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaxDrawdown {
    /// Index of the peak that precedes the trough.
    pub peak_index: usize,
    /// Index of the trough (deepest point below that peak).
    pub trough_index: usize,
    /// Timestamp of the peak point.
    pub peak_timestamp_ms: i64,
    /// Timestamp of the trough point.
    pub trough_timestamp_ms: i64,
    /// Equity at the peak.
    pub peak_equity: f64,
    /// Equity at the trough.
    pub trough_equity: f64,
    /// Absolute decline: `peak_equity - trough_equity`.
    pub drawdown_abs: f64,
    /// Fractional decline relative to the peak (see [`DrawdownPoint`]).
    pub drawdown_fraction: f64,
    /// Index of the first point after the trough whose equity reached the
    /// peak again, or `None` if the curve never recovered.
    pub recovery_index: Option<usize>,
    /// Timestamp of the recovery point, when recovered.
    pub recovery_timestamp_ms: Option<i64>,
}

impl MaxDrawdown {
    /// Drawdown expressed as a percentage (`25.0` means 25% below peak).
    pub fn drawdown_percent(&self) -> f64 {
        self.drawdown_fraction * 100.0
    }

    /// Returns `true` when equity later returned to the peak level.
    pub fn is_recovered(&self) -> bool {
        self.recovery_index.is_some()
    }

    /// Input positions from peak to trough.
    pub fn decline_points(&self) -> usize {
        self.trough_index.saturating_sub(self.peak_index)
    }

    /// Input positions from peak to recovery, when recovered.
    pub fn recovery_points(&self) -> Option<usize> {
        self.recovery_index
            .map(|recovery| recovery.saturating_sub(self.peak_index))
    }
}

/// One continuous underwater episode: peak, trough, and optional recovery.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawdownEpisode {
    /// Index of the peak that starts the episode.
    pub peak_index: usize,
    /// Index of the deepest point in the episode.
    pub trough_index: usize,
    /// Index where equity first reached the peak again, or `None` when the
    /// episode is still open at the end of the curve.
    pub recovery_index: Option<usize>,
    /// Equity at the peak.
    pub peak_equity: f64,
    /// Equity at the trough.
    pub trough_equity: f64,
    /// Absolute decline at the trough.
    pub drawdown_abs: f64,
    /// Fractional decline at the trough.
    pub drawdown_fraction: f64,
}

impl DrawdownEpisode {
    /// Drawdown expressed as a percentage (`25.0` means 25% below peak).
    pub fn drawdown_percent(&self) -> f64 {
        self.drawdown_fraction * 100.0
    }

    /// Returns `true` when the episode ended in a recovery.
    pub fn is_recovered(&self) -> bool {
        self.recovery_index.is_some()
    }

    /// Input positions spent underwater, peak excluded, recovery excluded.
    /// For an unrecovered episode this counts through the last point.
    pub fn underwater_points(&self, last_index: usize) -> usize {
        let end = self.recovery_index.unwrap_or(last_index.saturating_add(1));
        end.saturating_sub(self.peak_index).saturating_sub(1)
    }
}

/// Aggregate drawdown statistics for an equity curve.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DrawdownSummary {
    /// Number of valid (finite-equity) points considered.
    pub point_count: usize,
    /// Number of points below their running peak.
    pub underwater_points: usize,
    /// Fraction of points underwater, in `0.0..=1.0`.
    pub underwater_fraction: f64,
    /// Longest run of consecutive underwater points.
    pub longest_underwater_run: usize,
    /// Mean fractional drawdown across all points (peak points count 0).
    pub average_drawdown_fraction: f64,
    /// Number of distinct underwater episodes.
    pub episode_count: usize,
    /// Worst peak-to-trough decline, if any decline occurred.
    pub max_drawdown: Option<MaxDrawdown>,
    /// Drawdown state at the final valid point, if any point exists.
    pub current: Option<DrawdownPoint>,
}

impl DrawdownSummary {
    /// Returns `true` when no valid points were considered.
    pub fn is_empty(&self) -> bool {
        self.point_count == 0
    }

    /// Returns `true` when the final point is below its running peak.
    pub fn is_currently_underwater(&self) -> bool {
        self.current.is_some_and(|point| point.is_underwater())
    }
}

/// Returns `value` when finite, otherwise saturates to `f64::MAX` with the
/// sign of `value` (used so extreme finite inputs cannot yield infinity).
pub fn saturate_finite(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else if value.is_nan() {
        0.0
    } else if value > 0.0 {
        f64::MAX
    } else {
        f64::MIN
    }
}

/// Fractional drawdown for a peak/equity pair; `0.0` for non-positive peaks
/// or when equity is at or above the peak.
pub fn drawdown_fraction(peak_equity: f64, equity: f64) -> f64 {
    if !peak_equity.is_finite() || !equity.is_finite() || peak_equity <= 0.0 {
        return 0.0;
    }
    let decline = peak_equity - equity;
    if decline <= 0.0 {
        0.0
    } else {
        saturate_finite(decline / peak_equity)
    }
}

/// Computes the drawdown state at every valid point of `points`, in order.
///
/// Non-finite equity points are skipped (see module docs); emitted indices
/// refer to the original slice.
pub fn drawdown_series(points: &[EquityPoint]) -> Vec<DrawdownPoint> {
    let mut series = Vec::with_capacity(points.len());
    let mut peak_equity = f64::NEG_INFINITY;
    let mut peak_index = 0_usize;
    for (index, point) in points.iter().enumerate() {
        if !point.is_valid() {
            continue;
        }
        if point.equity > peak_equity {
            peak_equity = point.equity;
            peak_index = index;
        }
        let decline = peak_equity - point.equity;
        let drawdown_abs = if decline > 0.0 {
            saturate_finite(decline)
        } else {
            0.0
        };
        series.push(DrawdownPoint {
            index,
            timestamp_ms: point.timestamp_ms,
            equity: point.equity,
            peak_equity,
            peak_index,
            drawdown_abs,
            drawdown_fraction: drawdown_fraction(peak_equity, point.equity),
        });
    }
    series
}

/// Convenience wrapper over [`drawdown_series`] for bare equity values;
/// timestamps are set to the point index.
pub fn drawdown_series_from_equities(equities: &[f64]) -> Vec<DrawdownPoint> {
    let points: Vec<EquityPoint> = equities
        .iter()
        .enumerate()
        .map(|(index, equity)| EquityPoint::new(index as i64, *equity))
        .collect();
    drawdown_series(&points)
}

/// Finds the worst peak-to-trough decline in `points`.
///
/// "Worst" is the largest fractional drawdown; ties keep the earliest
/// trough, and a curve whose peak is never positive falls back to the
/// largest absolute decline. Returns `None` when there are fewer than two
/// valid points or equity never declines.
pub fn max_drawdown(points: &[EquityPoint]) -> Option<MaxDrawdown> {
    max_drawdown_of_series(&drawdown_series(points))
}

/// Convenience wrapper over [`max_drawdown`] for bare equity values.
pub fn max_drawdown_from_equities(equities: &[f64]) -> Option<MaxDrawdown> {
    max_drawdown_of_series(&drawdown_series_from_equities(equities))
}

/// Finds the worst decline within an already-computed drawdown series.
pub fn max_drawdown_of_series(series: &[DrawdownPoint]) -> Option<MaxDrawdown> {
    let mut worst: Option<&DrawdownPoint> = None;
    for point in series {
        if !point.is_underwater() {
            continue;
        }
        let replace = match worst {
            None => true,
            Some(current) => {
                (point.drawdown_fraction, point.drawdown_abs)
                    > (current.drawdown_fraction, current.drawdown_abs)
            }
        };
        if replace {
            worst = Some(point);
        }
    }
    let trough = worst?;
    let peak = series.iter().find(|point| point.index == trough.peak_index);
    let recovery = series
        .iter()
        .find(|point| point.index > trough.index && point.equity >= trough.peak_equity);
    Some(MaxDrawdown {
        peak_index: trough.peak_index,
        trough_index: trough.index,
        peak_timestamp_ms: peak.map_or(trough.timestamp_ms, |point| point.timestamp_ms),
        trough_timestamp_ms: trough.timestamp_ms,
        peak_equity: trough.peak_equity,
        trough_equity: trough.equity,
        drawdown_abs: trough.drawdown_abs,
        drawdown_fraction: trough.drawdown_fraction,
        recovery_index: recovery.map(|point| point.index),
        recovery_timestamp_ms: recovery.map(|point| point.timestamp_ms),
    })
}

/// Drawdown state at the final valid point, or `None` for empty input.
pub fn current_drawdown(points: &[EquityPoint]) -> Option<DrawdownPoint> {
    drawdown_series(points).into_iter().last()
}

/// Splits `points` into distinct underwater episodes, in order.
///
/// An episode starts at a peak, runs through every point below it, and
/// ends at the first point that reaches the peak again; a final episode
/// that never recovers has `recovery_index == None`.
pub fn drawdown_episodes(points: &[EquityPoint]) -> Vec<DrawdownEpisode> {
    episodes_of_series(&drawdown_series(points))
}

/// Splits an already-computed drawdown series into underwater episodes.
pub fn episodes_of_series(series: &[DrawdownPoint]) -> Vec<DrawdownEpisode> {
    let mut episodes = Vec::new();
    let mut open: Option<DrawdownEpisode> = None;
    for point in series {
        if point.is_underwater() {
            match &mut open {
                None => {
                    open = Some(DrawdownEpisode {
                        peak_index: point.peak_index,
                        trough_index: point.index,
                        recovery_index: None,
                        peak_equity: point.peak_equity,
                        trough_equity: point.equity,
                        drawdown_abs: point.drawdown_abs,
                        drawdown_fraction: point.drawdown_fraction,
                    });
                }
                Some(episode) => {
                    if point.drawdown_abs > episode.drawdown_abs {
                        episode.trough_index = point.index;
                        episode.trough_equity = point.equity;
                        episode.drawdown_abs = point.drawdown_abs;
                        episode.drawdown_fraction = point.drawdown_fraction;
                    }
                }
            }
        } else if let Some(mut episode) = open.take() {
            episode.recovery_index = Some(point.index);
            episodes.push(episode);
        }
    }
    if let Some(episode) = open {
        episodes.push(episode);
    }
    episodes
}

/// Longest run of consecutive underwater points in `series`.
pub fn longest_underwater_run(series: &[DrawdownPoint]) -> usize {
    let mut longest = 0_usize;
    let mut run = 0_usize;
    for point in series {
        if point.is_underwater() {
            run = run.saturating_add(1);
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    longest
}

/// Computes aggregate drawdown statistics for `points`.
pub fn summarize(points: &[EquityPoint]) -> DrawdownSummary {
    summarize_series(&drawdown_series(points))
}

/// Computes aggregate drawdown statistics for a precomputed series.
pub fn summarize_series(series: &[DrawdownPoint]) -> DrawdownSummary {
    if series.is_empty() {
        return DrawdownSummary::default();
    }
    let point_count = series.len();
    let underwater_points = series.iter().filter(|point| point.is_underwater()).count();
    let fraction_sum: f64 = series.iter().map(|point| point.drawdown_fraction).sum();
    DrawdownSummary {
        point_count,
        underwater_points,
        underwater_fraction: underwater_points as f64 / point_count as f64,
        longest_underwater_run: longest_underwater_run(series),
        average_drawdown_fraction: saturate_finite(fraction_sum / point_count as f64),
        episode_count: episodes_of_series(series).len(),
        max_drawdown: max_drawdown_of_series(series),
        current: series.last().copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(equities: &[f64]) -> Vec<EquityPoint> {
        equities
            .iter()
            .enumerate()
            .map(|(index, equity)| EquityPoint::new((index as i64) * 900_000, *equity))
            .collect()
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn series_tracks_running_peak_and_drawdown() {
        let series = drawdown_series(&points(&[100.0, 120.0, 90.0, 110.0, 130.0]));
        assert_eq!(series.len(), 5);
        assert_close(series[0].drawdown_abs, 0.0);
        assert_close(series[1].peak_equity, 120.0);
        assert_eq!(series[2].peak_index, 1);
        assert_close(series[2].drawdown_abs, 30.0);
        assert_close(series[2].drawdown_fraction, 0.25);
        assert_close(series[2].drawdown_percent(), 25.0);
        assert!(series[2].is_underwater());
        assert_eq!(series[3].points_since_peak(), 2);
        assert_close(series[4].drawdown_abs, 0.0);
        assert_eq!(series[4].peak_index, 4);
    }

    #[test]
    fn max_drawdown_reports_peak_trough_and_recovery() {
        let curve = points(&[100.0, 120.0, 90.0, 110.0, 125.0, 100.0]);
        let worst = max_drawdown(&curve).expect("a decline exists");
        assert_eq!(worst.peak_index, 1);
        assert_eq!(worst.trough_index, 2);
        assert_eq!(worst.peak_timestamp_ms, 900_000);
        assert_eq!(worst.trough_timestamp_ms, 1_800_000);
        assert_close(worst.drawdown_abs, 30.0);
        assert_close(worst.drawdown_fraction, 0.25);
        assert_eq!(worst.recovery_index, Some(4));
        assert!(worst.is_recovered());
        assert_eq!(worst.decline_points(), 1);
        assert_eq!(worst.recovery_points(), Some(3));
    }

    #[test]
    fn unrecovered_drawdown_has_no_recovery() {
        let worst = max_drawdown_from_equities(&[100.0, 80.0, 90.0]).expect("decline");
        assert_eq!(worst.trough_index, 1);
        assert_close(worst.drawdown_fraction, 0.2);
        assert_eq!(worst.recovery_index, None);
        assert!(!worst.is_recovered());
        assert_eq!(worst.recovery_points(), None);
    }

    #[test]
    fn monotonic_and_empty_inputs_have_no_drawdown() {
        assert!(max_drawdown(&points(&[100.0, 110.0, 120.0])).is_none());
        assert!(max_drawdown(&[]).is_none());
        assert!(max_drawdown_from_equities(&[100.0]).is_none());
        assert!(drawdown_series(&[]).is_empty());
        assert!(current_drawdown(&[]).is_none());
        let summary = summarize(&[]);
        assert!(summary.is_empty());
        assert_eq!(summary.point_count, 0);
        assert!(summary.max_drawdown.is_none());
    }

    #[test]
    fn episodes_split_on_recovery() {
        let curve = points(&[100.0, 90.0, 95.0, 100.0, 130.0, 104.0, 120.0]);
        let episodes = drawdown_episodes(&curve);
        assert_eq!(episodes.len(), 2);
        assert_eq!(episodes[0].peak_index, 0);
        assert_eq!(episodes[0].trough_index, 1);
        assert_eq!(episodes[0].recovery_index, Some(3));
        assert_close(episodes[0].drawdown_fraction, 0.1);
        assert_eq!(episodes[0].underwater_points(6), 2);
        assert_eq!(episodes[1].peak_index, 4);
        assert_eq!(episodes[1].trough_index, 5);
        assert_eq!(episodes[1].recovery_index, None);
        assert_close(episodes[1].drawdown_percent(), 20.0);
        assert_eq!(episodes[1].underwater_points(6), 2);
    }

    #[test]
    fn summary_aggregates_underwater_stats() {
        let summary = summarize(&points(&[100.0, 90.0, 80.0, 100.0, 90.0]));
        assert_eq!(summary.point_count, 5);
        assert_eq!(summary.underwater_points, 3);
        assert_close(summary.underwater_fraction, 0.6);
        assert_eq!(summary.longest_underwater_run, 2);
        assert_eq!(summary.episode_count, 2);
        assert_close(summary.average_drawdown_fraction, (0.1 + 0.2 + 0.1) / 5.0);
        assert!(summary.is_currently_underwater());
        let worst = summary.max_drawdown.expect("decline exists");
        assert_eq!(worst.trough_index, 2);
    }

    #[test]
    fn non_finite_points_are_skipped_with_original_indices() {
        let curve = points(&[100.0, f64::NAN, 50.0, f64::INFINITY, 100.0]);
        let series = drawdown_series(&curve);
        assert_eq!(series.len(), 3);
        assert_eq!(series[1].index, 2);
        assert_close(series[1].drawdown_fraction, 0.5);
        let worst = max_drawdown(&curve).expect("decline exists");
        assert_eq!(worst.recovery_index, Some(4));
        let current = current_drawdown(&curve).expect("points exist");
        assert_close(current.drawdown_abs, 0.0);
    }

    #[test]
    fn non_positive_peak_reports_absolute_only() {
        assert_close(drawdown_fraction(0.0, -10.0), 0.0);
        assert_close(drawdown_fraction(-50.0, -75.0), 0.0);
        assert_close(drawdown_fraction(100.0, 100.0), 0.0);
        assert_close(drawdown_fraction(100.0, -50.0), 1.5);
        let worst = max_drawdown_from_equities(&[-10.0, -40.0]).expect("decline");
        assert_close(worst.drawdown_abs, 30.0);
        assert_close(worst.drawdown_fraction, 0.0);
    }

    #[test]
    fn equal_peak_keeps_earliest_peak_index() {
        let series = drawdown_series_from_equities(&[100.0, 90.0, 100.0, 80.0]);
        assert_eq!(series[3].peak_index, 0);
        assert_close(series[3].drawdown_fraction, 0.2);
        assert_eq!(longest_underwater_run(&series), 1);
    }
}
