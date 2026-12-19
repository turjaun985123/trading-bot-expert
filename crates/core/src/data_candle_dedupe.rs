//! Deduplication of candles by `open_time`.
//!
//! Market-data feeds (including testnet kline endpoints) can deliver the
//! same candle more than once: overlapping REST pages, a websocket replay
//! after reconnect, or a store merge of two fetches. Downstream logic such
//! as a moving-average crossover assumes at most one candle per
//! `open_time`, so duplicates must be collapsed deterministically before
//! indicators or a backtest see the series.
//!
//! The caller chooses which copy survives via [`DedupePolicy`]:
//! `KeepFirst` trusts the earliest occurrence, `KeepLast` trusts the
//! latest occurrence (the usual choice when later copies may carry a
//! corrected close or volume for a still-forming candle).
//!
//! Ordering contract: the output preserves the order in which each
//! distinct `open_time` first appeared in the input, regardless of the
//! policy. Only the surviving candle's field values depend on the policy.
//! Use [`dedupe_and_sort`] when a time-sorted series is required.
//!
//! This module is pure logic: no network, no file I/O, no credentials.

use std::collections::{HashMap, HashSet};

/// One OHLCV candle, identified for deduplication by `open_time`.
///
/// `open_time` is a Unix timestamp in milliseconds, matching the kline
/// convention of the data source this project targets. Prices and volume
/// are plain `f64` values; validation of their sanity belongs to a
/// separate validation step, not to deduplication.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Candle {
    /// Candle open time, Unix milliseconds. The deduplication key.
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

/// Which copy survives when several candles share an `open_time`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DedupePolicy {
    /// Keep the first occurrence; later duplicates are dropped.
    #[default]
    KeepFirst,
    /// Keep the last occurrence; earlier duplicates are replaced.
    ///
    /// The surviving candle still sits at the position where its
    /// `open_time` first appeared, so output order is policy-independent.
    KeepLast,
}

impl DedupePolicy {
    /// Returns `true` when this policy keeps the last occurrence.
    pub fn keeps_last(self) -> bool {
        matches!(self, Self::KeepLast)
    }

    /// Returns a short stable label, `"keep_first"` or `"keep_last"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::KeepFirst => "keep_first",
            Self::KeepLast => "keep_last",
        }
    }
}

/// Summary of one deduplication pass, for logging and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DedupeReport {
    /// Policy that was applied.
    pub policy: DedupePolicy,
    /// Number of candles handed in.
    pub input_len: usize,
    /// Number of candles that survived.
    pub output_len: usize,
    /// Number of candles dropped as duplicates.
    pub duplicates_removed: usize,
    /// Distinct `open_time` values that appeared more than once,
    /// in order of first appearance.
    pub duplicate_open_times: Vec<i64>,
}

impl DedupeReport {
    /// Returns `true` when no duplicates were found.
    pub fn is_clean(&self) -> bool {
        self.duplicates_removed == 0
    }

    /// Returns `true` when at least one duplicate was removed.
    pub fn had_duplicates(&self) -> bool {
        self.duplicates_removed > 0
    }
}

/// Deduplicates `candles` by `open_time` under `policy`.
///
/// The output preserves the order of first appearance of each distinct
/// `open_time`. Empty input yields empty output; this never panics.
pub fn dedupe_candles(candles: &[Candle], policy: DedupePolicy) -> Vec<Candle> {
    dedupe_with_report(candles, policy).0
}

/// Deduplicates `candles` and also returns a [`DedupeReport`].
///
/// The deduplicated series is the first element; the report describes
/// how many candles were dropped and which `open_time` values repeated.
pub fn dedupe_with_report(candles: &[Candle], policy: DedupePolicy) -> (Vec<Candle>, DedupeReport) {
    let mut output: Vec<Candle> = Vec::with_capacity(candles.len());
    let mut index_by_open_time: HashMap<i64, usize> = HashMap::with_capacity(candles.len());
    let mut duplicate_open_times: Vec<i64> = Vec::new();
    let mut reported: HashSet<i64> = HashSet::new();

    for candle in candles {
        match index_by_open_time.get(&candle.open_time) {
            Some(&index) => {
                if reported.insert(candle.open_time) {
                    duplicate_open_times.push(candle.open_time);
                }
                if policy.keeps_last() {
                    if let Some(slot) = output.get_mut(index) {
                        *slot = *candle;
                    }
                }
            }
            None => {
                index_by_open_time.insert(candle.open_time, output.len());
                output.push(*candle);
            }
        }
    }

    let report = DedupeReport {
        policy,
        input_len: candles.len(),
        output_len: output.len(),
        duplicates_removed: candles.len().saturating_sub(output.len()),
        duplicate_open_times,
    };
    (output, report)
}

/// Deduplicates `candles` in place and returns how many were removed.
///
/// Equivalent to replacing the vector with [`dedupe_candles`] output,
/// for callers that already own the series.
pub fn dedupe_in_place(candles: &mut Vec<Candle>, policy: DedupePolicy) -> usize {
    let (deduped, report) = dedupe_with_report(candles, policy);
    *candles = deduped;
    report.duplicates_removed
}

/// Deduplicates `candles`, then sorts the survivors by `open_time`.
///
/// Sorting is ascending and total: after deduplication every
/// `open_time` is distinct, so no tie-breaking is needed.
pub fn dedupe_and_sort(candles: &[Candle], policy: DedupePolicy) -> Vec<Candle> {
    let mut output = dedupe_candles(candles, policy);
    output.sort_by_key(|candle| candle.open_time);
    output
}

/// Returns `true` when any `open_time` appears more than once.
pub fn has_duplicates(candles: &[Candle]) -> bool {
    let mut seen: HashSet<i64> = HashSet::with_capacity(candles.len());
    candles.iter().any(|candle| !seen.insert(candle.open_time))
}

/// Returns `true` when every `open_time` is distinct (vacuously true
/// for empty and single-candle input).
pub fn has_unique_open_times(candles: &[Candle]) -> bool {
    !has_duplicates(candles)
}

/// Counts how many candles [`dedupe_candles`] would remove.
pub fn count_duplicates(candles: &[Candle]) -> usize {
    let distinct: HashSet<i64> = candles.iter().map(|candle| candle.open_time).collect();
    candles.len().saturating_sub(distinct.len())
}

/// Lists the distinct `open_time` values that appear more than once,
/// in order of first appearance.
pub fn duplicate_open_times(candles: &[Candle]) -> Vec<i64> {
    let (_, report) = dedupe_with_report(candles, DedupePolicy::KeepFirst);
    report.duplicate_open_times
}

/// Counts how many candles carry exactly `open_time`.
pub fn count_at(candles: &[Candle], open_time: i64) -> usize {
    candles
        .iter()
        .filter(|candle| candle.open_time == open_time)
        .count()
}

/// Returns the candle that would survive for `open_time` under `policy`,
/// or `None` when no candle carries that `open_time`.
pub fn surviving_at(candles: &[Candle], open_time: i64, policy: DedupePolicy) -> Option<Candle> {
    let mut found: Option<Candle> = None;
    for candle in candles.iter().filter(|c| c.open_time == open_time) {
        if found.is_none() || policy.keeps_last() {
            found = Some(*candle);
        }
        if !policy.keeps_last() {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candle(open_time: i64, close: f64) -> Candle {
        Candle::new(open_time, close, close, close, close, 1.0)
    }

    fn closes(candles: &[Candle]) -> Vec<f64> {
        candles.iter().map(|c| c.close).collect()
    }

    fn assert_closes(candles: &[Candle], expected: &[f64]) {
        assert_eq!(candles.len(), expected.len());
        for (actual, want) in closes(candles).iter().zip(expected.iter()) {
            assert!((actual - want).abs() < 1e-9, "close {actual} != {want}");
        }
    }

    #[test]
    fn empty_and_single_input_pass_through() {
        assert!(dedupe_candles(&[], DedupePolicy::KeepFirst).is_empty());
        assert!(dedupe_candles(&[], DedupePolicy::KeepLast).is_empty());
        let one = [candle(1_000, 10.0)];
        assert_closes(&dedupe_candles(&one, DedupePolicy::KeepLast), &[10.0]);
        assert!(has_unique_open_times(&[]));
        assert_eq!(count_duplicates(&[]), 0);
    }

    #[test]
    fn keep_first_drops_later_copies() {
        let input = [
            candle(1_000, 10.0),
            candle(2_000, 20.0),
            candle(1_000, 99.0),
        ];
        let output = dedupe_candles(&input, DedupePolicy::KeepFirst);
        assert_closes(&output, &[10.0, 20.0]);
        assert_eq!(output[0].open_time, 1_000);
        assert_eq!(output[1].open_time, 2_000);
    }

    #[test]
    fn keep_last_replaces_values_but_keeps_first_seen_order() {
        let input = [
            candle(2_000, 20.0),
            candle(1_000, 10.0),
            candle(2_000, 25.0),
            candle(2_000, 26.0),
        ];
        let output = dedupe_candles(&input, DedupePolicy::KeepLast);
        // 2_000 appeared first, so it stays first, with the last close.
        assert_eq!(output[0].open_time, 2_000);
        assert_eq!(output[1].open_time, 1_000);
        assert_closes(&output, &[26.0, 10.0]);
    }

    #[test]
    fn report_counts_and_lists_duplicate_times_once() {
        let input = [
            candle(1_000, 10.0),
            candle(1_000, 11.0),
            candle(1_000, 12.0),
            candle(3_000, 30.0),
            candle(3_000, 31.0),
            candle(2_000, 20.0),
        ];
        let (output, report) = dedupe_with_report(&input, DedupePolicy::KeepLast);
        assert_eq!(output.len(), 3);
        assert_eq!(report.policy, DedupePolicy::KeepLast);
        assert_eq!(report.input_len, 6);
        assert_eq!(report.output_len, 3);
        assert_eq!(report.duplicates_removed, 3);
        assert_eq!(report.duplicate_open_times, vec![1_000, 3_000]);
        assert!(report.had_duplicates());
        assert!(!report.is_clean());
        assert_closes(&output, &[12.0, 31.0, 20.0]);
    }

    #[test]
    fn clean_input_reports_no_duplicates() {
        let input = [
            candle(1_000, 10.0),
            candle(2_000, 20.0),
            candle(3_000, 30.0),
        ];
        let (output, report) = dedupe_with_report(&input, DedupePolicy::KeepFirst);
        assert_closes(&output, &[10.0, 20.0, 30.0]);
        assert!(report.is_clean());
        assert!(!report.had_duplicates());
        assert!(report.duplicate_open_times.is_empty());
        assert!(!has_duplicates(&input));
        assert!(has_unique_open_times(&input));
    }

    #[test]
    fn dedupe_and_sort_orders_by_open_time() {
        let input = [
            candle(3_000, 30.0),
            candle(1_000, 10.0),
            candle(3_000, 33.0),
            candle(2_000, 20.0),
        ];
        let output = dedupe_and_sort(&input, DedupePolicy::KeepLast);
        let times: Vec<i64> = output.iter().map(|c| c.open_time).collect();
        assert_eq!(times, vec![1_000, 2_000, 3_000]);
        assert_closes(&output, &[10.0, 20.0, 33.0]);
        assert!(has_unique_open_times(&output));
    }

    #[test]
    fn in_place_and_helper_queries_agree() {
        let mut input = vec![
            candle(1_000, 10.0),
            candle(2_000, 20.0),
            candle(1_000, 11.0),
            candle(1_000, 12.0),
        ];
        assert!(has_duplicates(&input));
        assert_eq!(count_duplicates(&input), 2);
        assert_eq!(duplicate_open_times(&input), vec![1_000]);
        assert_eq!(count_at(&input, 1_000), 3);
        assert_eq!(count_at(&input, 9_999), 0);

        let removed = dedupe_in_place(&mut input, DedupePolicy::KeepFirst);
        assert_eq!(removed, 2);
        assert_closes(&input, &[10.0, 20.0]);
        assert!(has_unique_open_times(&input));
    }

    #[test]
    fn surviving_at_follows_policy_and_handles_missing() {
        let input = [
            candle(1_000, 10.0),
            candle(2_000, 20.0),
            candle(1_000, 15.0),
        ];
        let first = surviving_at(&input, 1_000, DedupePolicy::KeepFirst);
        let last = surviving_at(&input, 1_000, DedupePolicy::KeepLast);
        assert!(first.is_some());
        assert!(last.is_some());
        if let (Some(first), Some(last)) = (first, last) {
            assert!((first.close - 10.0).abs() < 1e-9);
            assert!((last.close - 15.0).abs() < 1e-9);
        }
        assert!(surviving_at(&input, 7_777, DedupePolicy::KeepLast).is_none());
        assert!(surviving_at(&[], 1_000, DedupePolicy::KeepFirst).is_none());
    }

    #[test]
    fn policy_labels_and_default_are_stable() {
        assert_eq!(DedupePolicy::default(), DedupePolicy::KeepFirst);
        assert_eq!(DedupePolicy::KeepFirst.as_str(), "keep_first");
        assert_eq!(DedupePolicy::KeepLast.as_str(), "keep_last");
        assert!(!DedupePolicy::KeepFirst.keeps_last());
        assert!(DedupePolicy::KeepLast.keeps_last());
    }

    #[test]
    fn negative_and_extreme_open_times_are_plain_keys() {
        let input = [
            candle(i64::MIN, 1.0),
            candle(-900_000, 2.0),
            candle(i64::MIN, 3.0),
            candle(i64::MAX, 4.0),
        ];
        let output = dedupe_candles(&input, DedupePolicy::KeepLast);
        assert_eq!(output.len(), 3);
        assert_closes(&output, &[3.0, 2.0, 4.0]);
        assert_eq!(count_duplicates(&input), 1);
    }
}
