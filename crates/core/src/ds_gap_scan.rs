//! Detect missing 15-minute intervals in a recorded timestamp series.
//!
//! Step 4 backtests use recorded BTCUSDT 15m candles; a missing bar
//! silently changes MA windows and trade timing, so holes must be
//! reported before results are trusted. This module only *reports*
//! gaps as ranges bounded by present bars — it never fills or
//! fabricates a candle. Input need not be sorted/deduplicated:
//! duplicates, off-grid, and out-of-order entries are counted. The
//! grid runs earliest-to-latest on-grid timestamp inclusive; nothing
//! is claimed about bars outside that range.

use std::collections::BTreeSet;
use std::fmt;

/// Fifteen minutes in milliseconds: the recorded-data interval.
pub const FIFTEEN_MIN_MS: i64 = 900_000;

/// Cap on timestamps materialised by [`expand_gap`].
pub const MAX_EXPANDED_GAP: usize = 100_000;

/// One contiguous run of missing intervals between two present bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GapRange {
    /// Open time of the first missing interval.
    pub first_missing_ms: i64,
    /// Open time of the last missing interval.
    pub last_missing_ms: i64,
    /// Number of consecutive missing intervals in this run.
    pub missing_count: usize,
    /// Present timestamp immediately before the gap.
    pub prev_present_ms: i64,
    /// Present timestamp immediately after the gap.
    pub next_present_ms: i64,
}

impl GapRange {
    /// Span covered by the missing intervals (`count * interval_ms`).
    pub fn duration_ms(&self, interval_ms: i64) -> i64 {
        if interval_ms <= 0 {
            return 0;
        }
        let count = i64::try_from(self.missing_count).unwrap_or(i64::MAX);
        count.saturating_mul(interval_ms)
    }

    /// Returns `true` when exactly one interval is missing.
    pub fn is_single(&self) -> bool {
        self.missing_count == 1
    }

    /// Returns `true` when `ts_ms` is a missing slot inside this gap.
    pub fn contains(&self, ts_ms: i64, interval_ms: i64) -> bool {
        interval_ms > 0
            && ts_ms >= self.first_missing_ms
            && ts_ms <= self.last_missing_ms
            && (i128::from(ts_ms) - i128::from(self.first_missing_ms))
                .rem_euclid(i128::from(interval_ms))
                == 0
    }
}

/// Why a gap scan could not be performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapScanError {
    /// Interval was zero or negative.
    InvalidInterval {
        /// The offending interval in milliseconds.
        interval_ms: i64,
    },
    /// Expanding a gap would exceed [`MAX_EXPANDED_GAP`].
    GapTooLargeToExpand {
        /// Missing intervals in the gap.
        missing_count: usize,
    },
}

impl fmt::Display for GapScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidInterval { interval_ms } => {
                write!(f, "invalid interval_ms {interval_ms}: must be positive")
            }
            Self::GapTooLargeToExpand { missing_count } => {
                write!(f, "gap of {missing_count} bars exceeds expansion cap")
            }
        }
    }
}

impl std::error::Error for GapScanError {}

/// Result of scanning one timestamp series for missing intervals.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GapScanReport {
    /// Timestamps supplied, including duplicates and off-grid entries.
    pub input_count: usize,
    /// Distinct on-grid timestamps observed.
    pub present_count: usize,
    /// Grid slots from first to last on-grid timestamp, inclusive.
    pub expected_count: usize,
    /// Total missing intervals across all gaps.
    pub missing_count: usize,
    /// Repeated timestamps in the input.
    pub duplicate_count: usize,
    /// Timestamps not aligned to the interval grid.
    pub off_grid_count: usize,
    /// Entries earlier than their predecessor in input order.
    pub out_of_order_count: usize,
    /// Earliest on-grid timestamp, if any.
    pub first_ms: Option<i64>,
    /// Latest on-grid timestamp, if any.
    pub last_ms: Option<i64>,
    /// Missing runs in time order.
    pub gaps: Vec<GapRange>,
}

impl GapScanReport {
    /// Returns `true` when no on-grid timestamp was observed.
    pub fn is_empty(&self) -> bool {
        self.expected_count == 0
    }

    /// Returns `true` when every expected slot is present.
    pub fn is_complete(&self) -> bool {
        self.expected_count > 0 && self.missing_count == 0
    }

    /// Number of distinct missing runs.
    pub fn gap_count(&self) -> usize {
        self.gaps.len()
    }

    /// Longest run of consecutive missing intervals (0 if none).
    pub fn largest_gap_bars(&self) -> usize {
        self.gaps
            .iter()
            .map(|gap| gap.missing_count)
            .max()
            .unwrap_or(0)
    }

    /// Present share of expected slots, percent; 0 when empty.
    pub fn completeness_percent(&self) -> f64 {
        if self.expected_count == 0 {
            return 0.0;
        }
        let present = f64::from(u32::try_from(self.present_count).unwrap_or(u32::MAX));
        let expected = f64::from(u32::try_from(self.expected_count).unwrap_or(u32::MAX));
        (present * 100.0 / expected).clamp(0.0, 100.0)
    }
}

/// Returns `true` when `ts_ms` lies on the `interval_ms` grid.
pub fn is_on_grid(ts_ms: i64, interval_ms: i64) -> bool {
    interval_ms > 0 && ts_ms.rem_euclid(interval_ms) == 0
}

/// Scans `timestamps` for missing `interval_ms` slots.
///
/// Adjacent present bars more than one interval apart yield one
/// [`GapRange`] covering every slot between them. Arithmetic is done
/// in `i128` so extreme timestamps cannot overflow the count.
pub fn scan_gaps(timestamps: &[i64], interval_ms: i64) -> Result<GapScanReport, GapScanError> {
    if interval_ms <= 0 {
        return Err(GapScanError::InvalidInterval { interval_ms });
    }
    let mut seen = BTreeSet::new();
    let mut present = BTreeSet::new();
    let mut report = GapScanReport {
        input_count: timestamps.len(),
        ..GapScanReport::default()
    };
    let mut previous: Option<i64> = None;
    for &ts_ms in timestamps {
        if !seen.insert(ts_ms) {
            report.duplicate_count = report.duplicate_count.saturating_add(1);
        }
        if previous.is_some_and(|prev| ts_ms < prev) {
            report.out_of_order_count = report.out_of_order_count.saturating_add(1);
        }
        previous = Some(ts_ms);
        if is_on_grid(ts_ms, interval_ms) {
            present.insert(ts_ms);
        } else {
            report.off_grid_count = report.off_grid_count.saturating_add(1);
        }
    }
    report.present_count = present.len();
    report.first_ms = present.iter().next().copied();
    report.last_ms = present.iter().next_back().copied();
    let (Some(first), Some(last)) = (report.first_ms, report.last_ms) else {
        return Ok(report);
    };
    let steps = (i128::from(last) - i128::from(first)) / i128::from(interval_ms);
    report.expected_count = usize::try_from(steps + 1).unwrap_or(usize::MAX);
    report.missing_count = report.expected_count.saturating_sub(report.present_count);
    let mut prev: Option<i64> = None;
    for &ts_ms in &present {
        if let Some(prev_ms) = prev {
            let delta_steps =
                (i128::from(ts_ms) - i128::from(prev_ms)) / i128::from(interval_ms);
            if delta_steps > 1 {
                report.gaps.push(GapRange {
                    first_missing_ms: prev_ms.saturating_add(interval_ms),
                    last_missing_ms: ts_ms.saturating_sub(interval_ms),
                    missing_count: usize::try_from(delta_steps - 1).unwrap_or(usize::MAX),
                    prev_present_ms: prev_ms,
                    next_present_ms: ts_ms,
                });
            }
        }
        prev = Some(ts_ms);
    }
    Ok(report)
}

/// Scans for missing 15-minute intervals; see [`scan_gaps`].
pub fn scan_gaps_15m(timestamps: &[i64]) -> Result<GapScanReport, GapScanError> {
    scan_gaps(timestamps, FIFTEEN_MIN_MS)
}

/// Lists every missing timestamp in `gap`, capped for safety.
///
/// This enumerates absent slots for reporting only; the returned
/// timestamps carry no price and must not be treated as candles.
pub fn expand_gap(gap: &GapRange, interval_ms: i64) -> Result<Vec<i64>, GapScanError> {
    if interval_ms <= 0 {
        return Err(GapScanError::InvalidInterval { interval_ms });
    }
    if gap.missing_count > MAX_EXPANDED_GAP {
        return Err(GapScanError::GapTooLargeToExpand {
            missing_count: gap.missing_count,
        });
    }
    let mut out = Vec::with_capacity(gap.missing_count);
    let mut slot = gap.first_missing_ms;
    for _ in 0..gap.missing_count {
        out.push(slot);
        slot = slot.saturating_add(interval_ms);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: i64 = FIFTEEN_MIN_MS;

    #[test]
    fn complete_series_has_no_gaps() {
        let report = scan_gaps_15m(&[0, M, 2 * M, 3 * M]).expect("valid");
        assert!(report.is_complete());
        assert_eq!(report.expected_count, 4);
        assert_eq!(report.missing_count, 0);
        assert_eq!(report.gap_count(), 0);
        assert!((report.completeness_percent() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn single_missing_interval_is_one_range() {
        let report = scan_gaps_15m(&[0, M, 3 * M]).expect("valid");
        assert_eq!(report.missing_count, 1);
        assert_eq!(report.gaps.len(), 1);
        let gap = report.gaps[0];
        assert_eq!(gap.first_missing_ms, 2 * M);
        assert_eq!(gap.last_missing_ms, 2 * M);
        assert!(gap.is_single());
        assert_eq!(gap.prev_present_ms, M);
        assert_eq!(gap.next_present_ms, 3 * M);
        assert_eq!(gap.duration_ms(M), M);
        assert!(gap.contains(2 * M, M));
        assert!(!gap.contains(3 * M, M));
        assert!((report.completeness_percent() - 75.0).abs() < 1e-9);
    }

    #[test]
    fn multiple_gaps_reported_in_time_order() {
        // Missing slots 1, then 4..=5.
        let report = scan_gaps_15m(&[0, 2 * M, 3 * M, 6 * M]).expect("valid");
        assert_eq!(report.expected_count, 7);
        assert_eq!(report.missing_count, 3);
        assert_eq!(report.gap_count(), 2);
        assert_eq!(report.gaps[0].missing_count, 1);
        assert_eq!(report.gaps[1].first_missing_ms, 4 * M);
        assert_eq!(report.gaps[1].last_missing_ms, 5 * M);
        assert_eq!(report.largest_gap_bars(), 2);
        assert_eq!(
            expand_gap(&report.gaps[1], M).expect("small gap"),
            vec![4 * M, 5 * M]
        );
    }

    #[test]
    fn empty_and_single_input() {
        let empty = scan_gaps_15m(&[]).expect("valid");
        assert!(empty.is_empty());
        assert!(!empty.is_complete());
        assert!((empty.completeness_percent() - 0.0).abs() < 1e-9);
        let single = scan_gaps_15m(&[5 * M]).expect("valid");
        assert!(single.is_complete());
        assert_eq!(single.first_ms, Some(5 * M));
        assert_eq!(single.last_ms, Some(5 * M));
    }

    #[test]
    fn duplicates_off_grid_and_disorder_counted_not_hidden() {
        let report = scan_gaps_15m(&[2 * M, 0, 0, M + 1, M]).expect("valid");
        assert_eq!(report.input_count, 5);
        assert_eq!(report.duplicate_count, 1);
        assert_eq!(report.off_grid_count, 1);
        assert_eq!(report.out_of_order_count, 1);
        assert_eq!(report.present_count, 3);
        assert!(report.is_complete());
    }

    #[test]
    fn recorded_length_series_with_one_hole() {
        // 8,736 slots (Sep-Nov 15m) minus one removed bar.
        let mut stamps: Vec<i64> = (0..8_736_i64).map(|i| i * M).collect();
        stamps.remove(4_000);
        let report = scan_gaps_15m(&stamps).expect("valid");
        assert_eq!(report.expected_count, 8_736);
        assert_eq!(report.present_count, 8_735);
        assert_eq!(report.missing_count, 1);
        assert_eq!(report.gaps[0].first_missing_ms, 4_000 * M);
    }

    #[test]
    fn invalid_interval_and_huge_expansion_rejected() {
        assert!(matches!(
            scan_gaps(&[0], 0),
            Err(GapScanError::InvalidInterval { interval_ms: 0 })
        ));
        assert!(!is_on_grid(0, -M));
        let huge = GapRange {
            first_missing_ms: M,
            last_missing_ms: 2 * M,
            missing_count: MAX_EXPANDED_GAP + 1,
            prev_present_ms: 0,
            next_present_ms: 3 * M,
        };
        assert!(matches!(
            expand_gap(&huge, M),
            Err(GapScanError::GapTooLargeToExpand { .. })
        ));
        assert_eq!(huge.duration_ms(0), 0);
    }
}
