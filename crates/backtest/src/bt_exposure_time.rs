//! Time-in-market exposure for a backtest.
//!
//! Exposure answers "for what share of the test window was a position
//! open?" Position intervals are half-open `[start_ms, end_ms)` spans in
//! milliseconds. Intervals are clipped to the backtest window and merged
//! before measuring, so overlapping positions (for example a long and a
//! short held at once, or pyramided entries) never double-count time and
//! exposure can never exceed 100 percent. Malformed intervals whose end
//! is not after their start are ignored and counted, never panicking.
//!
//! This module is pure logic: no network, file, or clock access.

/// Which side of the market a position interval was on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PositionSide {
    /// A long position.
    Long,
    /// A short position.
    Short,
}

impl PositionSide {
    /// Short lowercase label for reports, such as `"long"`.
    pub fn label(self) -> &'static str {
        match self {
            PositionSide::Long => "long",
            PositionSide::Short => "short",
        }
    }

    /// True when this side is long.
    pub fn is_long(self) -> bool {
        matches!(self, PositionSide::Long)
    }

    /// True when this side is short.
    pub fn is_short(self) -> bool {
        matches!(self, PositionSide::Short)
    }
}

/// One continuous stretch with a position open, half-open in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PositionInterval {
    /// Inclusive start timestamp in milliseconds.
    pub start_ms: i64,
    /// Exclusive end timestamp in milliseconds.
    pub end_ms: i64,
    /// Side of the position held during this interval.
    pub side: PositionSide,
}

impl PositionInterval {
    /// Creates an interval on the given side.
    pub fn new(start_ms: i64, end_ms: i64, side: PositionSide) -> Self {
        PositionInterval {
            start_ms,
            end_ms,
            side,
        }
    }

    /// Creates a long interval.
    pub fn long(start_ms: i64, end_ms: i64) -> Self {
        PositionInterval::new(start_ms, end_ms, PositionSide::Long)
    }

    /// Creates a short interval.
    pub fn short(start_ms: i64, end_ms: i64) -> Self {
        PositionInterval::new(start_ms, end_ms, PositionSide::Short)
    }

    /// True when the end is strictly after the start.
    pub fn is_valid(self) -> bool {
        self.end_ms > self.start_ms
    }

    /// Length in milliseconds; zero for malformed intervals.
    pub fn duration_ms(self) -> i64 {
        if self.is_valid() {
            self.end_ms.saturating_sub(self.start_ms)
        } else {
            0
        }
    }

    /// This interval clipped to `window`, or `None` when nothing of it
    /// lies inside the window (including malformed intervals).
    pub fn clipped(self, window: ExposureWindow) -> Option<PositionInterval> {
        if !self.is_valid() || !window.is_valid() {
            return None;
        }
        let start_ms = self.start_ms.max(window.start_ms);
        let end_ms = self.end_ms.min(window.end_ms);
        if end_ms > start_ms {
            Some(PositionInterval::new(start_ms, end_ms, self.side))
        } else {
            None
        }
    }
}

/// The backtest window exposure is measured against, half-open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ExposureWindow {
    /// Inclusive window start in milliseconds.
    pub start_ms: i64,
    /// Exclusive window end in milliseconds.
    pub end_ms: i64,
}

impl ExposureWindow {
    /// Creates a window from `start_ms` (inclusive) to `end_ms` (exclusive).
    pub fn new(start_ms: i64, end_ms: i64) -> Self {
        ExposureWindow { start_ms, end_ms }
    }

    /// True when the end is strictly after the start.
    pub fn is_valid(self) -> bool {
        self.end_ms > self.start_ms
    }

    /// Window length in milliseconds; zero for malformed windows.
    pub fn duration_ms(self) -> i64 {
        if self.is_valid() {
            self.end_ms.saturating_sub(self.start_ms)
        } else {
            0
        }
    }
}

/// A side-agnostic half-open time span, used for merged exposure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TimeSpan {
    /// Inclusive start timestamp in milliseconds.
    pub start_ms: i64,
    /// Exclusive end timestamp in milliseconds.
    pub end_ms: i64,
}

impl TimeSpan {
    /// Creates a span from `start_ms` (inclusive) to `end_ms` (exclusive).
    pub fn new(start_ms: i64, end_ms: i64) -> Self {
        TimeSpan { start_ms, end_ms }
    }

    /// True when the end is strictly after the start.
    pub fn is_valid(self) -> bool {
        self.end_ms > self.start_ms
    }

    /// Length in milliseconds; zero for malformed spans.
    pub fn duration_ms(self) -> i64 {
        if self.is_valid() {
            self.end_ms.saturating_sub(self.start_ms)
        } else {
            0
        }
    }
}

/// Summary of time-in-market exposure over one window.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ExposureReport {
    /// Window length in milliseconds (zero when the window is malformed).
    pub window_ms: i64,
    /// Milliseconds with any position open, overlaps counted once.
    pub exposed_ms: i64,
    /// Milliseconds with no position open (`window_ms - exposed_ms`).
    pub flat_ms: i64,
    /// Milliseconds long, overlaps within longs counted once.
    pub long_ms: i64,
    /// Milliseconds short, overlaps within shorts counted once.
    pub short_ms: i64,
    /// Exposed share of the window in `0.0..=1.0`.
    pub exposure_fraction: f64,
    /// Exposed share of the window in `0.0..=100.0`.
    pub exposure_percent: f64,
    /// Long share of the window in `0.0..=100.0`.
    pub long_percent: f64,
    /// Short share of the window in `0.0..=100.0`.
    pub short_percent: f64,
    /// Number of disjoint exposed stretches after clipping and merging.
    pub merged_interval_count: usize,
    /// Number of intervals supplied by the caller.
    pub input_interval_count: usize,
    /// Supplied intervals ignored because their end was not after start.
    pub invalid_interval_count: usize,
    /// Longest single merged exposed stretch in milliseconds.
    pub longest_interval_ms: i64,
    /// Mean merged exposed stretch in milliseconds; zero when none.
    pub average_interval_ms: f64,
}

impl ExposureReport {
    /// True when a position was open for the entire valid window.
    pub fn is_fully_exposed(self) -> bool {
        self.window_ms > 0 && self.exposed_ms >= self.window_ms
    }

    /// True when no position was open at any point in the window.
    pub fn is_never_exposed(self) -> bool {
        self.exposed_ms <= 0
    }

    /// Flat (no position) share of the window in `0.0..=100.0`.
    pub fn flat_percent(self) -> f64 {
        percent_of(self.flat_ms, self.window_ms)
    }
}

/// Share of `whole_ms` covered by `part_ms`, as a fraction in `0.0..=1.0`.
///
/// A non-positive whole or part yields zero; a part larger than the whole
/// is clamped to one.
pub fn fraction_of(part_ms: i64, whole_ms: i64) -> f64 {
    if part_ms <= 0 || whole_ms <= 0 {
        return 0.0;
    }
    let fraction = part_ms as f64 / whole_ms as f64;
    fraction.clamp(0.0, 1.0)
}

/// Share of `whole_ms` covered by `part_ms`, as a percent in `0.0..=100.0`.
pub fn percent_of(part_ms: i64, whole_ms: i64) -> f64 {
    fraction_of(part_ms, whole_ms) * 100.0
}

/// Clips every valid interval to `window` and drops the side, keeping
/// input order. Intervals outside the window contribute nothing.
pub fn clipped_spans(intervals: &[PositionInterval], window: ExposureWindow) -> Vec<TimeSpan> {
    intervals
        .iter()
        .filter_map(|interval| interval.clipped(window))
        .map(|interval| TimeSpan::new(interval.start_ms, interval.end_ms))
        .collect()
}

/// Like [`clipped_spans`], but only for intervals on `side`.
pub fn clipped_spans_for_side(
    intervals: &[PositionInterval],
    window: ExposureWindow,
    side: PositionSide,
) -> Vec<TimeSpan> {
    intervals
        .iter()
        .filter(|interval| interval.side == side)
        .filter_map(|interval| interval.clipped(window))
        .map(|interval| TimeSpan::new(interval.start_ms, interval.end_ms))
        .collect()
}

/// Merges overlapping or touching spans into disjoint spans sorted by
/// start. Malformed spans are dropped.
pub fn merge_time_spans(spans: &[TimeSpan]) -> Vec<TimeSpan> {
    let mut sorted: Vec<TimeSpan> = spans
        .iter()
        .copied()
        .filter(|span| span.is_valid())
        .collect();
    sorted.sort_by_key(|span| (span.start_ms, span.end_ms));
    let mut merged: Vec<TimeSpan> = Vec::new();
    for span in sorted {
        if let Some(last) = merged.last_mut() {
            if span.start_ms <= last.end_ms {
                last.end_ms = last.end_ms.max(span.end_ms);
                continue;
            }
        }
        merged.push(span);
    }
    merged
}

/// Total milliseconds covered by `spans`, overlaps counted once.
pub fn total_span_ms(spans: &[TimeSpan]) -> i64 {
    merge_time_spans(spans)
        .iter()
        .fold(0i64, |total, span| total.saturating_add(span.duration_ms()))
}

/// Builds the full exposure report for `intervals` inside `window`.
///
/// Long and short time are merged separately, so `long_ms + short_ms` can
/// exceed `exposed_ms` when both sides were open at once; `exposed_ms`
/// itself is the union and never exceeds the window.
pub fn exposure_report(intervals: &[PositionInterval], window: ExposureWindow) -> ExposureReport {
    let window_ms = window.duration_ms();
    let invalid_interval_count = intervals
        .iter()
        .filter(|interval| !interval.is_valid())
        .count();
    let merged = merge_time_spans(&clipped_spans(intervals, window));
    let exposed_ms = merged
        .iter()
        .fold(0i64, |total, span| total.saturating_add(span.duration_ms()))
        .min(window_ms);
    let long_ms = total_span_ms(&clipped_spans_for_side(
        intervals,
        window,
        PositionSide::Long,
    ))
    .min(window_ms);
    let short_ms = total_span_ms(&clipped_spans_for_side(
        intervals,
        window,
        PositionSide::Short,
    ))
    .min(window_ms);
    let longest_interval_ms = merged
        .iter()
        .map(|span| span.duration_ms())
        .max()
        .unwrap_or(0);
    let average_interval_ms = if merged.is_empty() {
        0.0
    } else {
        exposed_ms as f64 / merged.len() as f64
    };
    ExposureReport {
        window_ms,
        exposed_ms,
        flat_ms: window_ms.saturating_sub(exposed_ms).max(0),
        long_ms,
        short_ms,
        exposure_fraction: fraction_of(exposed_ms, window_ms),
        exposure_percent: percent_of(exposed_ms, window_ms),
        long_percent: percent_of(long_ms, window_ms),
        short_percent: percent_of(short_ms, window_ms),
        merged_interval_count: merged.len(),
        input_interval_count: intervals.len(),
        invalid_interval_count,
        longest_interval_ms,
        average_interval_ms,
    }
}

/// Time-in-market exposure as a percent of the window, in `0.0..=100.0`.
pub fn exposure_percent(intervals: &[PositionInterval], window: ExposureWindow) -> f64 {
    exposure_report(intervals, window).exposure_percent
}

/// Time-in-market exposure as a fraction of the window, in `0.0..=1.0`.
pub fn exposure_fraction(intervals: &[PositionInterval], window: ExposureWindow) -> f64 {
    exposure_report(intervals, window).exposure_fraction
}

/// Flat (no position) share of the window as a percent, in `0.0..=100.0`.
/// A malformed window yields zero rather than a misleading 100.
pub fn flat_percent(intervals: &[PositionInterval], window: ExposureWindow) -> f64 {
    exposure_report(intervals, window).flat_percent()
}

/// Number of bars flagged as holding a position.
pub fn exposed_bar_count(in_position: &[bool]) -> usize {
    in_position.iter().filter(|held| **held).count()
}

/// Bar-based exposure fraction: held bars over total bars, in `0.0..=1.0`.
/// An empty series yields zero.
pub fn bar_exposure_fraction(in_position: &[bool]) -> f64 {
    if in_position.is_empty() {
        return 0.0;
    }
    exposed_bar_count(in_position) as f64 / in_position.len() as f64
}

/// Bar-based exposure percent: held bars over total bars, in `0.0..=100.0`.
/// An empty series yields zero.
pub fn bar_exposure_percent(in_position: &[bool]) -> f64 {
    bar_exposure_fraction(in_position) * 100.0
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
    fn empty_input_is_never_exposed() {
        let window = ExposureWindow::new(0, 1_000);
        let report = exposure_report(&[], window);
        assert_eq!(report.window_ms, 1_000);
        assert_eq!(report.exposed_ms, 0);
        assert_eq!(report.flat_ms, 1_000);
        assert_close(report.exposure_percent, 0.0);
        assert_close(report.flat_percent(), 100.0);
        assert!(report.is_never_exposed());
        assert!(!report.is_fully_exposed());
    }

    #[test]
    fn half_the_window_is_fifty_percent() {
        let window = ExposureWindow::new(0, 1_000);
        let intervals = [PositionInterval::long(100, 600)];
        let report = exposure_report(&intervals, window);
        assert_eq!(report.exposed_ms, 500);
        assert_eq!(report.long_ms, 500);
        assert_eq!(report.short_ms, 0);
        assert_close(report.exposure_fraction, 0.5);
        assert_close(report.exposure_percent, 50.0);
        assert_close(exposure_percent(&intervals, window), 50.0);
        assert_close(flat_percent(&intervals, window), 50.0);
    }

    #[test]
    fn overlapping_intervals_are_not_double_counted() {
        let window = ExposureWindow::new(0, 1_000);
        let intervals = [
            PositionInterval::long(0, 600),
            PositionInterval::long(400, 1_000),
        ];
        let report = exposure_report(&intervals, window);
        assert_eq!(report.exposed_ms, 1_000);
        assert_eq!(report.merged_interval_count, 1);
        assert_close(report.exposure_percent, 100.0);
        assert!(report.is_fully_exposed());
    }

    #[test]
    fn intervals_are_clipped_to_the_window() {
        let window = ExposureWindow::new(500, 1_500);
        let intervals = [
            PositionInterval::long(0, 750),
            PositionInterval::short(2_000, 3_000),
            PositionInterval::long(1_250, 9_999),
        ];
        let report = exposure_report(&intervals, window);
        assert_eq!(report.exposed_ms, 500);
        assert_eq!(report.short_ms, 0);
        assert_eq!(report.merged_interval_count, 2);
        assert_close(report.exposure_percent, 50.0);
    }

    #[test]
    fn malformed_intervals_and_window_are_safe() {
        let window = ExposureWindow::new(0, 1_000);
        let intervals = [
            PositionInterval::long(500, 500),
            PositionInterval::short(800, 200),
            PositionInterval::long(0, 250),
        ];
        let report = exposure_report(&intervals, window);
        assert_eq!(report.invalid_interval_count, 2);
        assert_eq!(report.input_interval_count, 3);
        assert_eq!(report.exposed_ms, 250);
        let bad_window = ExposureWindow::new(1_000, 1_000);
        let bad = exposure_report(&intervals, bad_window);
        assert_eq!(bad.window_ms, 0);
        assert_eq!(bad.exposed_ms, 0);
        assert_close(bad.exposure_percent, 0.0);
        assert_close(bad.flat_percent(), 0.0);
    }

    #[test]
    fn long_and_short_breakdown_with_simultaneous_sides() {
        let window = ExposureWindow::new(0, 1_000);
        let intervals = [
            PositionInterval::long(0, 500),
            PositionInterval::short(250, 750),
        ];
        let report = exposure_report(&intervals, window);
        assert_eq!(report.long_ms, 500);
        assert_eq!(report.short_ms, 500);
        assert_eq!(report.exposed_ms, 750);
        assert_close(report.long_percent, 50.0);
        assert_close(report.short_percent, 50.0);
        assert_close(report.exposure_percent, 75.0);
        assert_eq!(PositionSide::Long.label(), "long");
        assert!(PositionSide::Short.is_short());
    }

    #[test]
    fn unsorted_and_touching_intervals_merge_with_stats() {
        let window = ExposureWindow::new(0, 2_000);
        let intervals = [
            PositionInterval::long(1_500, 2_000),
            PositionInterval::long(100, 300),
            PositionInterval::long(300, 500),
        ];
        let report = exposure_report(&intervals, window);
        assert_eq!(report.merged_interval_count, 2);
        assert_eq!(report.exposed_ms, 900);
        assert_eq!(report.longest_interval_ms, 500);
        assert_close(report.average_interval_ms, 450.0);
        assert_close(report.exposure_percent, 45.0);
    }

    #[test]
    fn bar_exposure_counts_held_bars() {
        assert_close(bar_exposure_percent(&[]), 0.0);
        assert_close(bar_exposure_fraction(&[true, false, true, false]), 0.5);
        assert_close(bar_exposure_percent(&[true, true, false, false]), 50.0);
        assert_close(bar_exposure_percent(&[true, true]), 100.0);
        assert_eq!(exposed_bar_count(&[true, false, true]), 2);
    }

    #[test]
    fn percent_of_guards_and_clamps() {
        assert_close(percent_of(0, 1_000), 0.0);
        assert_close(percent_of(500, 0), 0.0);
        assert_close(percent_of(-10, 1_000), 0.0);
        assert_close(percent_of(2_000, 1_000), 100.0);
        assert_close(fraction_of(250, 1_000), 0.25);
        assert_eq!(
            total_span_ms(&[TimeSpan::new(0, 10), TimeSpan::new(5, 15)]),
            15
        );
    }
}
