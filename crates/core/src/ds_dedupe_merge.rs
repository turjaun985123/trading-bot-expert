//! Merge two candle series, deduplicating by `open_time`.
//!
//! Recorded-data backtests often assemble a series from more than one
//! source: overlapping archive months, a re-downloaded range, or a stored
//! series extended with a fresh fetch. The overlap region then contains
//! two copies of the same candle, and the copies may disagree (for
//! example a corrected close). Feeding both copies to an indicator or a
//! walk-forward backtest would double-count that bar, so the series are
//! merged into one series with at most one candle per `open_time`.
//!
//! Contract:
//! - Inputs may be unsorted and may contain internal duplicates.
//! - Output is sorted ascending by `open_time` with unique keys.
//! - [`MergePolicy`] decides which copy survives a conflict. Processing
//!   order is left series first, then right series, each in input order:
//!   `PreferLeft` keeps the first copy seen overall, `PreferRight` keeps
//!   the last copy seen overall. The same rule therefore also resolves
//!   duplicates inside a single series (first wins vs. last wins).
//! - No candle is invented, interpolated, or dropped for any reason
//!   other than a duplicate `open_time`; gaps stay gaps.
//!
//! This module is pure logic: no network, no file I/O, no credentials,
//! and no claim about the quality of the input data.

use std::collections::{BTreeMap, BTreeSet};

/// One OHLCV candle, identified for merging by `open_time`.
///
/// `open_time` is a Unix timestamp in milliseconds, matching the kline
/// convention of the recorded archive data. Prices and volume are plain
/// `f64` values; sanity validation belongs to a separate step.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Candle {
    /// Candle open time, Unix milliseconds. The merge key.
    pub open_time: i64,
    /// Opening price.
    pub open: f64,
    /// Highest traded price in the interval.
    pub high: f64,
    /// Lowest traded price in the interval.
    pub low: f64,
    /// Closing price.
    pub close: f64,
    /// Traded volume in the interval.
    pub volume: f64,
}

impl Candle {
    /// Creates a candle from its fields.
    pub fn new(open_time: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Self {
        Self {
            open_time,
            open,
            high,
            low,
            close,
            volume,
        }
    }
}

/// Which copy survives when both series carry the same `open_time`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MergePolicy {
    /// Keep the left series' copy; right duplicates are dropped.
    ///
    /// Use when the left series is the trusted record and the right
    /// series only fills in missing bars.
    PreferLeft,
    /// Keep the right series' copy; left duplicates are replaced.
    ///
    /// The default: the usual case is a newer fetch correcting or
    /// completing an older stored series.
    #[default]
    PreferRight,
}

impl MergePolicy {
    /// Returns `true` when this policy keeps the right/later copy.
    pub fn prefers_right(self) -> bool {
        matches!(self, Self::PreferRight)
    }

    /// Returns a short stable label, `"prefer_left"` or `"prefer_right"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PreferLeft => "prefer_left",
            Self::PreferRight => "prefer_right",
        }
    }
}

/// Summary of one merge, for logging and data-quality diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MergeReport {
    /// Policy that was applied.
    pub policy: MergePolicy,
    /// Number of candles in the left input.
    pub left_len: usize,
    /// Number of candles in the right input.
    pub right_len: usize,
    /// Number of candles in the merged output.
    pub output_len: usize,
    /// Candles dropped as duplicates of an already-kept `open_time`.
    pub duplicates_removed: usize,
    /// Distinct `open_time` values present in both inputs, ascending.
    pub overlapping_open_times: Vec<i64>,
    /// Distinct `open_time` values present only in the left input.
    pub left_only: usize,
    /// Distinct `open_time` values present only in the right input.
    pub right_only: usize,
}

impl MergeReport {
    /// Returns `true` when the inputs shared no `open_time` and neither
    /// contained internal duplicates.
    pub fn is_clean(&self) -> bool {
        self.duplicates_removed == 0
    }

    /// Returns `true` when at least one duplicate was removed.
    pub fn had_duplicates(&self) -> bool {
        self.duplicates_removed > 0
    }
}

/// Merges `left` and `right` into one sorted, deduplicated series.
///
/// Equivalent to [`merge_with_report`] without the report. Empty inputs
/// are fine; this never panics.
pub fn merge_series(left: &[Candle], right: &[Candle], policy: MergePolicy) -> Vec<Candle> {
    merge_with_report(left, right, policy).0
}

/// Merges with the default policy ([`MergePolicy::PreferRight`]).
pub fn merge_series_default(left: &[Candle], right: &[Candle]) -> Vec<Candle> {
    merge_series(left, right, MergePolicy::default())
}

/// Merges `left` and `right`, also returning a [`MergeReport`].
///
/// A `BTreeMap` keyed by `open_time` gives the sorted, unique output
/// directly; at recorded-data scale (thousands of 15m candles) the
/// logarithmic factor is irrelevant next to I/O.
pub fn merge_with_report(
    left: &[Candle],
    right: &[Candle],
    policy: MergePolicy,
) -> (Vec<Candle>, MergeReport) {
    let left_times: BTreeSet<i64> = left.iter().map(|candle| candle.open_time).collect();
    let right_times: BTreeSet<i64> = right.iter().map(|candle| candle.open_time).collect();
    let overlapping_open_times: Vec<i64> = left_times.intersection(&right_times).copied().collect();

    let mut by_open_time: BTreeMap<i64, Candle> = BTreeMap::new();
    for candle in left.iter().chain(right.iter()) {
        if policy.prefers_right() {
            by_open_time.insert(candle.open_time, *candle);
        } else {
            by_open_time.entry(candle.open_time).or_insert(*candle);
        }
    }
    let output: Vec<Candle> = by_open_time.into_values().collect();

    let report = MergeReport {
        policy,
        left_len: left.len(),
        right_len: right.len(),
        output_len: output.len(),
        duplicates_removed: (left.len() + right.len()).saturating_sub(output.len()),
        left_only: left_times
            .len()
            .saturating_sub(overlapping_open_times.len()),
        right_only: right_times
            .len()
            .saturating_sub(overlapping_open_times.len()),
        overlapping_open_times,
    };
    (output, report)
}

/// Returns the distinct `open_time` values present in both series,
/// ascending. Useful for checking overlap before merging.
pub fn overlap_open_times(left: &[Candle], right: &[Candle]) -> Vec<i64> {
    let left_times: BTreeSet<i64> = left.iter().map(|candle| candle.open_time).collect();
    let right_times: BTreeSet<i64> = right.iter().map(|candle| candle.open_time).collect();
    left_times.intersection(&right_times).copied().collect()
}

/// Returns `true` when `candles` is strictly ascending by `open_time`
/// (sorted with no duplicates). Vacuously true for empty/single input.
pub fn is_sorted_unique(candles: &[Candle]) -> bool {
    candles
        .windows(2)
        .all(|pair| pair[0].open_time < pair[1].open_time)
}

/// Merges `right` into `left` in place, returning duplicates removed.
pub fn merge_in_place(left: &mut Vec<Candle>, right: &[Candle], policy: MergePolicy) -> usize {
    let (merged, report) = merge_with_report(left, right, policy);
    *left = merged;
    report.duplicates_removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candle(open_time: i64, close: f64) -> Candle {
        Candle::new(open_time, close, close, close, close, 1.0)
    }

    fn times(candles: &[Candle]) -> Vec<i64> {
        candles.iter().map(|candle| candle.open_time).collect()
    }

    fn assert_closes(candles: &[Candle], expected: &[f64]) {
        assert_eq!(candles.len(), expected.len());
        for (candle, want) in candles.iter().zip(expected.iter()) {
            assert!(
                (candle.close - want).abs() < 1e-9,
                "close {} != {want}",
                candle.close
            );
        }
    }

    #[test]
    fn disjoint_series_merge_sorted() {
        let left = [candle(3_000, 30.0), candle(1_000, 10.0)];
        let right = [candle(4_000, 40.0), candle(2_000, 20.0)];
        let merged = merge_series(&left, &right, MergePolicy::PreferRight);
        assert_eq!(times(&merged), vec![1_000, 2_000, 3_000, 4_000]);
        assert_closes(&merged, &[10.0, 20.0, 30.0, 40.0]);
        assert!(is_sorted_unique(&merged));
    }

    #[test]
    fn prefer_right_keeps_right_copy_on_overlap() {
        let left = [candle(1_000, 10.0), candle(2_000, 20.0)];
        let right = [candle(2_000, 25.0), candle(3_000, 30.0)];
        let merged = merge_series(&left, &right, MergePolicy::PreferRight);
        assert_eq!(times(&merged), vec![1_000, 2_000, 3_000]);
        assert_closes(&merged, &[10.0, 25.0, 30.0]);
        // Default policy is PreferRight.
        assert_closes(&merge_series_default(&left, &right), &[10.0, 25.0, 30.0]);
    }

    #[test]
    fn prefer_left_keeps_left_copy_on_overlap() {
        let left = [candle(1_000, 10.0), candle(2_000, 20.0)];
        let right = [candle(2_000, 25.0), candle(3_000, 30.0)];
        let merged = merge_series(&left, &right, MergePolicy::PreferLeft);
        assert_eq!(times(&merged), vec![1_000, 2_000, 3_000]);
        assert_closes(&merged, &[10.0, 20.0, 30.0]);
    }

    #[test]
    fn internal_duplicates_follow_the_same_policy() {
        let left = [candle(1_000, 10.0), candle(1_000, 11.0)];
        let right = [candle(2_000, 20.0), candle(2_000, 22.0)];
        let right_wins = merge_series(&left, &right, MergePolicy::PreferRight);
        assert_closes(&right_wins, &[11.0, 22.0]);
        let left_wins = merge_series(&left, &right, MergePolicy::PreferLeft);
        assert_closes(&left_wins, &[10.0, 20.0]);
    }

    #[test]
    fn empty_inputs_are_handled() {
        assert!(merge_series(&[], &[], MergePolicy::PreferRight).is_empty());
        let one = [candle(2_000, 20.0), candle(1_000, 10.0)];
        assert_eq!(
            times(&merge_series(&one, &[], MergePolicy::PreferLeft)),
            vec![1_000, 2_000]
        );
        assert_eq!(
            times(&merge_series(&[], &one, MergePolicy::PreferRight)),
            vec![1_000, 2_000]
        );
        assert!(is_sorted_unique(&[]));
    }

    #[test]
    fn report_counts_overlap_and_removed_duplicates() {
        let left = [
            candle(1_000, 10.0),
            candle(2_000, 20.0),
            candle(3_000, 30.0),
        ];
        let right = [
            candle(2_000, 25.0),
            candle(3_000, 35.0),
            candle(4_000, 40.0),
        ];
        let (merged, report) = merge_with_report(&left, &right, MergePolicy::PreferRight);
        assert_eq!(merged.len(), 4);
        assert_eq!(report.policy, MergePolicy::PreferRight);
        assert_eq!(report.left_len, 3);
        assert_eq!(report.right_len, 3);
        assert_eq!(report.output_len, 4);
        assert_eq!(report.duplicates_removed, 2);
        assert_eq!(report.overlapping_open_times, vec![2_000, 3_000]);
        assert_eq!(report.left_only, 1);
        assert_eq!(report.right_only, 1);
        assert!(report.had_duplicates());
        assert!(!report.is_clean());
    }

    #[test]
    fn clean_merge_reports_no_duplicates() {
        let left = [candle(1_000, 10.0)];
        let right = [candle(2_000, 20.0)];
        let (_, report) = merge_with_report(&left, &right, MergePolicy::PreferLeft);
        assert!(report.is_clean());
        assert!(!report.had_duplicates());
        assert!(report.overlapping_open_times.is_empty());
        assert!(overlap_open_times(&left, &right).is_empty());
    }

    #[test]
    fn overlap_and_in_place_and_sorted_checks_agree() {
        let mut left = vec![candle(3_000, 30.0), candle(1_000, 10.0)];
        let right = [candle(1_000, 15.0), candle(2_000, 20.0)];
        assert_eq!(overlap_open_times(&left, &right), vec![1_000]);
        assert!(!is_sorted_unique(&left));
        assert!(!is_sorted_unique(&[candle(1_000, 1.0), candle(1_000, 2.0)]));

        let removed = merge_in_place(&mut left, &right, MergePolicy::PreferRight);
        assert_eq!(removed, 1);
        assert_eq!(times(&left), vec![1_000, 2_000, 3_000]);
        assert_closes(&left, &[15.0, 20.0, 30.0]);
        assert!(is_sorted_unique(&left));
    }

    #[test]
    fn policy_labels_and_default_are_stable() {
        assert_eq!(MergePolicy::default(), MergePolicy::PreferRight);
        assert_eq!(MergePolicy::PreferLeft.as_str(), "prefer_left");
        assert_eq!(MergePolicy::PreferRight.as_str(), "prefer_right");
        assert!(!MergePolicy::PreferLeft.prefers_right());
        assert!(MergePolicy::PreferRight.prefers_right());
    }
}
