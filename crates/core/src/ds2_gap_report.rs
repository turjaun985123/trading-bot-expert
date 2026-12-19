//! Gap report over a recorded timestamp series.
//!
//! Step 5 compares strategies on 12 months of recorded BTCUSDT 15m candles; a
//! missing bar silently shifts indicator windows and fill timing, so the
//! dataset must state where its holes are before any walk-forward result is
//! trusted. For a fixed epoch-aligned grid this reports expected/present/
//! missing slot counts, gap count, the longest gap, and every gap location
//! with its expected (missing) slots. It only reports — nothing is filled or
//! fabricated, and an expected slot carries no price. Without an explicit
//! window the range runs earliest-to-latest on-grid timestamp; with one,
//! leading/trailing holes inside it are reported too. Duplicates, off-grid,
//! and out-of-window entries are counted, never silently dropped.

use std::collections::BTreeSet;
use std::fmt;

/// Fifteen minutes in milliseconds: the recorded-data interval.
pub const FIFTEEN_MIN_MS: i64 = 900_000;

/// Expected 15m slots in the Step 5 recorded year: 365 days * 96.
pub const RECORDED_YEAR_15M_SLOTS: usize = 35_040;

/// One contiguous run of missing expected slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GapLocation {
    /// Zero-based ordinal of this gap in time order.
    pub index: usize,
    /// Grid interval the report was built with, in milliseconds.
    pub interval_ms: i64,
    /// Open time of the first missing expected slot.
    pub first_missing_ms: i64,
    /// Open time of the last missing expected slot.
    pub last_missing_ms: i64,
    /// Number of consecutive missing expected slots in this gap.
    pub missing_slots: usize,
    /// Slot index of `first_missing_ms` within the expected window.
    pub first_slot_index: usize,
    /// Slot index of `last_missing_ms` within the expected window.
    pub last_slot_index: usize,
    /// Present timestamp before the gap; `None` if it leads the window.
    pub after_ms: Option<i64>,
    /// Present timestamp after the gap; `None` if it ends the window.
    pub before_ms: Option<i64>,
}

impl GapLocation {
    /// Returns `true` when `ts_ms` is one of this gap's missing slots.
    pub fn contains(&self, ts_ms: i64) -> bool {
        self.interval_ms > 0
            && ts_ms >= self.first_missing_ms
            && ts_ms <= self.last_missing_ms
            && (i128::from(ts_ms) - i128::from(self.first_missing_ms))
                .rem_euclid(i128::from(self.interval_ms))
                == 0
    }

    /// Lists up to `limit` expected (missing) slot timestamps in time
    /// order; `missing_slots` holds the true count. Reporting only.
    pub fn expected_slots(&self, limit: usize) -> Vec<i64> {
        let count = self.missing_slots.min(limit);
        let mut slots = Vec::with_capacity(count);
        let mut slot = self.first_missing_ms;
        for _ in 0..count {
            slots.push(slot);
            slot = slot.saturating_add(self.interval_ms);
        }
        slots
    }
}

/// Why a gap report could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapReportError {
    /// Interval was zero or negative.
    InvalidInterval,
    /// Window end was earlier than its start.
    InvalidWindow,
    /// A window bound was not aligned to the interval grid.
    WindowOffGrid,
}

impl fmt::Display for GapReportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidInterval => "interval_ms must be positive",
            Self::InvalidWindow => "window end is before its start",
            Self::WindowOffGrid => "window bound is not on the interval grid",
        })
    }
}

impl std::error::Error for GapReportError {}

/// Gap report for one timestamp series on one interval grid.
#[derive(Debug, Clone, PartialEq)]
pub struct GapReport {
    /// Grid interval in milliseconds.
    pub interval_ms: i64,
    /// First expected slot, if a window could be determined.
    pub window_start_ms: Option<i64>,
    /// Last expected slot (inclusive), if a window was determined.
    pub window_end_ms: Option<i64>,
    /// Timestamps supplied, including duplicates and off-grid ones.
    pub input_count: usize,
    /// Expected slots in the window, inclusive of both bounds.
    pub expected_slots: usize,
    /// Distinct on-grid timestamps present inside the window.
    pub present_slots: usize,
    /// Expected slots with no timestamp: `expected - present`.
    pub missing_slots: usize,
    /// Repeated timestamps in the input.
    pub duplicate_count: usize,
    /// Timestamps not aligned to the interval grid.
    pub off_grid_count: usize,
    /// On-grid timestamps outside an explicit window.
    pub outside_window_count: usize,
    /// Every gap in time order; see [`GapLocation`].
    pub locations: Vec<GapLocation>,
}

impl GapReport {
    /// Number of distinct gaps (contiguous missing runs).
    pub fn gap_count(&self) -> usize {
        self.locations.len()
    }

    /// Returns `true` when every expected slot is present.
    pub fn is_complete(&self) -> bool {
        self.expected_slots > 0 && self.missing_slots == 0
    }

    /// The longest gap by missing slots; ties go to the earliest.
    pub fn longest_gap(&self) -> Option<&GapLocation> {
        self.locations.iter().fold(None, |best, gap| match best {
            Some(current) if current.missing_slots >= gap.missing_slots => Some(current),
            _ => Some(gap),
        })
    }

    /// Missing slots in the longest gap (0 when there is no gap).
    pub fn longest_gap_slots(&self) -> usize {
        self.longest_gap().map_or(0, |gap| gap.missing_slots)
    }

    /// Present share of expected slots in `0.0..=1.0` (0 if empty).
    pub fn coverage_ratio(&self) -> f64 {
        if self.expected_slots == 0 {
            return 0.0;
        }
        let present = f64::from(u32::try_from(self.present_slots).unwrap_or(u32::MAX));
        let expected = f64::from(u32::try_from(self.expected_slots).unwrap_or(u32::MAX));
        (present / expected).clamp(0.0, 1.0)
    }

    /// Deterministic plain-text summary: header plus one line per gap.
    pub fn render_summary(&self) -> String {
        let window = match (self.window_start_ms, self.window_end_ms) {
            (Some(start), Some(end)) => format!("[{start}, {end}]"),
            _ => "none".to_string(),
        };
        let opt =
            |value: Option<i64>| value.map_or_else(|| "none".to_string(), |ms| ms.to_string());
        let mut out = format!(
            "gap report: interval_ms={} window={} expected_slots={} present_slots={} \
             missing_slots={} gap_count={} longest_gap_slots={} coverage={:.2}%\n",
            self.interval_ms,
            window,
            self.expected_slots,
            self.present_slots,
            self.missing_slots,
            self.gap_count(),
            self.longest_gap_slots(),
            self.coverage_ratio() * 100.0,
        );
        for gap in &self.locations {
            out.push_str(&format!(
                "gap {}: slots {}..={} missing={} first_missing_ms={} \
                 last_missing_ms={} after_ms={} before_ms={}\n",
                gap.index,
                gap.first_slot_index,
                gap.last_slot_index,
                gap.missing_slots,
                gap.first_missing_ms,
                gap.last_missing_ms,
                opt(gap.after_ms),
                opt(gap.before_ms),
            ));
        }
        out
    }
}

/// Returns `true` when `ts_ms` lies on the `interval_ms` grid.
pub fn is_on_grid(ts_ms: i64, interval_ms: i64) -> bool {
    interval_ms > 0 && ts_ms.rem_euclid(interval_ms) == 0
}

/// Gap report with window inferred earliest-to-latest on-grid timestamp.
pub fn gap_report(timestamps: &[i64], interval_ms: i64) -> Result<GapReport, GapReportError> {
    build_report(timestamps, interval_ms, None)
}

/// Gap report over explicit window `[start_ms, end_ms]` (both
/// inclusive, both on the grid); end holes are leading/trailing.
pub fn gap_report_in_window(
    timestamps: &[i64],
    interval_ms: i64,
    start_ms: i64,
    end_ms: i64,
) -> Result<GapReport, GapReportError> {
    build_report(timestamps, interval_ms, Some((start_ms, end_ms)))
}

/// 15-minute gap report with an inferred window; see [`gap_report`].
pub fn gap_report_15m(timestamps: &[i64]) -> Result<GapReport, GapReportError> {
    gap_report(timestamps, FIFTEEN_MIN_MS)
}

/// 15-minute gap report over an explicit window.
pub fn gap_report_15m_in_window(
    timestamps: &[i64],
    start_ms: i64,
    end_ms: i64,
) -> Result<GapReport, GapReportError> {
    gap_report_in_window(timestamps, FIFTEEN_MIN_MS, start_ms, end_ms)
}

/// Shared builder. Slot arithmetic uses `i128` (no overflow on extreme
/// timestamps) and gaps come from adjacent present bars, so huge windows
/// stay cheap.
fn build_report(
    timestamps: &[i64],
    interval_ms: i64,
    window: Option<(i64, i64)>,
) -> Result<GapReport, GapReportError> {
    if interval_ms <= 0 {
        return Err(GapReportError::InvalidInterval);
    }
    if let Some((start_ms, end_ms)) = window {
        if end_ms < start_ms {
            return Err(GapReportError::InvalidWindow);
        }
        if !is_on_grid(start_ms, interval_ms) || !is_on_grid(end_ms, interval_ms) {
            return Err(GapReportError::WindowOffGrid);
        }
    }
    let mut seen = BTreeSet::new();
    let mut present = BTreeSet::new();
    let (mut duplicates, mut off_grid, mut outside) = (0_usize, 0_usize, 0_usize);
    for &ts_ms in timestamps {
        if !seen.insert(ts_ms) {
            duplicates = duplicates.saturating_add(1);
        }
        if !is_on_grid(ts_ms, interval_ms) {
            off_grid = off_grid.saturating_add(1);
        } else if let Some((start_ms, end_ms)) = window {
            if ts_ms < start_ms || ts_ms > end_ms {
                outside = outside.saturating_add(1);
            } else {
                present.insert(ts_ms);
            }
        } else {
            present.insert(ts_ms);
        }
    }
    let bounds = window.or_else(
        || match (present.iter().next(), present.iter().next_back()) {
            (Some(&first), Some(&last)) => Some((first, last)),
            _ => None,
        },
    );
    let mut report = GapReport {
        interval_ms,
        window_start_ms: bounds.map(|(start, _)| start),
        window_end_ms: bounds.map(|(_, end)| end),
        input_count: timestamps.len(),
        expected_slots: 0,
        present_slots: present.len(),
        missing_slots: 0,
        duplicate_count: duplicates,
        off_grid_count: off_grid,
        outside_window_count: outside,
        locations: Vec::new(),
    };
    let Some((start_ms, end_ms)) = bounds else {
        return Ok(report);
    };
    let slot_index = |ts_ms: i64| {
        let steps = (i128::from(ts_ms) - i128::from(start_ms)) / i128::from(interval_ms);
        usize::try_from(steps).unwrap_or(usize::MAX)
    };
    report.expected_slots = slot_index(end_ms).saturating_add(1);
    report.missing_slots = report.expected_slots.saturating_sub(report.present_slots);
    let mut locations: Vec<GapLocation> = Vec::new();
    let mut push_gap = |first_missing_ms: i64,
                        last_missing_ms: i64,
                        after_ms: Option<i64>,
                        before_ms: Option<i64>,
                        locations: &mut Vec<GapLocation>| {
        let first_slot_index = slot_index(first_missing_ms);
        let last_slot_index = slot_index(last_missing_ms);
        locations.push(GapLocation {
            index: locations.len(),
            interval_ms,
            first_missing_ms,
            last_missing_ms,
            missing_slots: last_slot_index
                .saturating_sub(first_slot_index)
                .saturating_add(1),
            first_slot_index,
            last_slot_index,
            after_ms,
            before_ms,
        });
    };
    let mut previous: Option<i64> = None;
    for &ts_ms in &present {
        match previous {
            None if ts_ms > start_ms => {
                let last = ts_ms.saturating_sub(interval_ms);
                push_gap(start_ms, last, None, Some(ts_ms), &mut locations);
            }
            Some(prev_ms) if ts_ms > prev_ms.saturating_add(interval_ms) => {
                let first = prev_ms.saturating_add(interval_ms);
                let last = ts_ms.saturating_sub(interval_ms);
                push_gap(first, last, Some(prev_ms), Some(ts_ms), &mut locations);
            }
            _ => {}
        }
        previous = Some(ts_ms);
    }
    match previous {
        None => push_gap(start_ms, end_ms, None, None, &mut locations),
        Some(last_ms) if last_ms < end_ms => {
            let first = last_ms.saturating_add(interval_ms);
            push_gap(first, end_ms, Some(last_ms), None, &mut locations);
        }
        _ => {}
    }
    report.locations = locations;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: i64 = FIFTEEN_MIN_MS;

    #[test]
    fn complete_and_empty_series_have_no_gaps() {
        let report = gap_report_15m(&[0, M, 2 * M, 3 * M]).expect("valid");
        assert!(report.is_complete());
        assert_eq!(report.expected_slots, 4);
        assert_eq!(report.gap_count(), 0);
        assert_eq!(report.longest_gap(), None);
        assert!((report.coverage_ratio() - 1.0).abs() < 1e-9);
        let empty = gap_report_15m(&[]).expect("valid");
        assert_eq!(empty.window_start_ms, None);
        assert_eq!(empty.expected_slots, 0);
        assert!(!empty.is_complete());
    }

    #[test]
    fn interior_gaps_have_locations_and_expected_slots() {
        // Missing slot 1, then slots 4..=6.
        let report = gap_report_15m(&[0, 2 * M, 3 * M, 7 * M]).expect("valid");
        assert_eq!(report.expected_slots, 8);
        assert_eq!(report.missing_slots, 4);
        assert_eq!(report.gap_count(), 2);
        let first = report.locations[0];
        assert_eq!(first.first_missing_ms, M);
        assert_eq!(first.first_slot_index, 1);
        assert_eq!(first.after_ms, Some(0));
        assert_eq!(first.expected_slots(10), vec![M]);
        let longest = report.longest_gap().expect("gap exists");
        assert_eq!(longest.index, 1);
        assert_eq!(longest.expected_slots(10), vec![4 * M, 5 * M, 6 * M]);
        assert_eq!(longest.expected_slots(2), vec![4 * M, 5 * M]);
        assert_eq!(report.longest_gap_slots(), 3);
        assert!(longest.contains(5 * M));
        assert!(!longest.contains(7 * M));
    }

    #[test]
    fn explicit_window_reports_leading_trailing_and_whole_gaps() {
        let report = gap_report_15m_in_window(&[2 * M, 3 * M], 0, 5 * M).expect("valid");
        assert_eq!(report.expected_slots, 6);
        assert_eq!(report.missing_slots, 4);
        assert_eq!(report.gap_count(), 2);
        assert_eq!(report.locations[0].after_ms, None);
        assert_eq!(report.locations[0].expected_slots(10), vec![0, M]);
        assert_eq!(report.locations[1].before_ms, None);
        assert_eq!(report.locations[1].expected_slots(10), vec![4 * M, 5 * M]);
        // Equal-length gaps: longest is the earliest.
        assert_eq!(report.longest_gap().map(|gap| gap.index), Some(0));
        let whole = gap_report_15m_in_window(&[], 0, 2 * M).expect("valid");
        assert_eq!(whole.gap_count(), 1);
        assert_eq!(whole.locations[0].missing_slots, 3);
        assert_eq!(whole.locations[0].after_ms, None);
    }

    #[test]
    fn duplicates_off_grid_outside_and_invalid_inputs() {
        let report =
            gap_report_15m_in_window(&[M, M, M + 1, 9 * M, 0, 2 * M], 0, 2 * M).expect("valid");
        assert_eq!(report.duplicate_count, 1);
        assert_eq!(report.off_grid_count, 1);
        assert_eq!(report.outside_window_count, 1);
        assert!(report.is_complete());
        assert_eq!(gap_report(&[0], 0), Err(GapReportError::InvalidInterval));
        assert_eq!(
            gap_report_15m_in_window(&[], 2 * M, M),
            Err(GapReportError::InvalidWindow)
        );
        assert_eq!(
            gap_report_15m_in_window(&[], 1, 2 * M),
            Err(GapReportError::WindowOffGrid)
        );
        assert!(!is_on_grid(0, -M));
        assert!(is_on_grid(-2 * M, M));
    }

    #[test]
    fn summary_rendering_lists_every_gap() {
        // Gaps of 1, 3, and 3 missing slots.
        let report = gap_report_15m(&[0, 2 * M, 6 * M, 10 * M]).expect("valid");
        assert_eq!(report.gap_count(), 3);
        assert_eq!(report.longest_gap_slots(), 3);
        let summary = report.render_summary();
        assert!(summary.starts_with("gap report: interval_ms=900000"));
        assert!(summary.contains("longest_gap_slots=3"));
        assert!(summary.contains("gap 1: slots 3..=5 missing=3"));
        assert_eq!(summary.lines().count(), 4);
    }

    #[test]
    fn recorded_year_with_two_holes() {
        // Full 12-month 15m grid minus a 96-bar day and one bar.
        let mut stamps: Vec<i64> = (0..35_040_i64).map(|i| i * M).collect();
        stamps.drain(10_000..10_096);
        stamps.retain(|&ts_ms| ts_ms != 20_000 * M);
        let report = gap_report_15m_in_window(&stamps, 0, 35_039 * M).expect("valid");
        assert_eq!(report.expected_slots, RECORDED_YEAR_15M_SLOTS);
        assert_eq!(report.missing_slots, 97);
        assert_eq!(report.gap_count(), 2);
        assert_eq!(report.longest_gap_slots(), 96);
        let longest = report.longest_gap().expect("gap exists");
        assert_eq!(longest.first_slot_index, 10_000);
        assert_eq!(longest.last_slot_index, 10_095);
        assert_eq!(longest.expected_slots(1), vec![10_000 * M]);
    }
}
