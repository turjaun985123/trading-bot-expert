//! Detection of missing candles in a timestamp series.
//!
//! The Step 3 owner gate is BTCUSDT on the 15-minute timeframe, so the
//! primary entry point is [`detect_gaps_15m`]. Input timestamps are candle
//! open times in milliseconds. The functions here are pure logic: they do
//! no network or file I/O, need no credentials, and never panic on empty,
//! short, unsorted, duplicated, or otherwise malformed input.
//!
//! A gap is a run of expected candle open times strictly between two
//! consecutive observed timestamps. For example, observed open times at
//! `0` and `2_700_000` with a 15-minute interval are missing the candles
//! at `900_000` and `1_800_000`, reported as one [`GapRange`].

use std::fmt;

/// Length of the 15-minute candle interval in milliseconds.
pub const FIFTEEN_MIN_MS: i64 = 900_000;

/// Length of the 15-minute candle interval in seconds.
pub const FIFTEEN_MIN_SECS: i64 = 900;

/// One contiguous run of missing candle open times.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GapRange {
    /// Open time (ms) of the first missing candle.
    pub start_ms: i64,
    /// Open time (ms) of the last missing candle, inclusive.
    pub end_ms: i64,
    /// Number of missing candles in this run.
    pub missing_count: u64,
    /// Candle interval (ms) the run was detected with.
    pub interval_ms: i64,
}

impl GapRange {
    /// Builds a gap starting at `first_missing_ms` spanning
    /// `missing_count` candles of `interval_ms` each.
    ///
    /// A zero `missing_count` or a non-positive interval produces an empty
    /// range whose start and end both equal `first_missing_ms`. The end
    /// saturates at `i64::MAX` instead of overflowing.
    pub fn new(first_missing_ms: i64, missing_count: u64, interval_ms: i64) -> Self {
        let end_ms = if missing_count == 0 || interval_ms <= 0 {
            first_missing_ms
        } else {
            let span = i128::from(missing_count - 1) * i128::from(interval_ms);
            let end = i128::from(first_missing_ms) + span;
            end.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
        };
        Self {
            start_ms: first_missing_ms,
            end_ms,
            missing_count,
            interval_ms,
        }
    }

    /// Number of missing candles in this run.
    pub fn len(&self) -> u64 {
        self.missing_count
    }

    /// Whether this run contains no missing candles.
    pub fn is_empty(&self) -> bool {
        self.missing_count == 0
    }

    /// Total time covered by the missing candles, in milliseconds.
    ///
    /// This is `missing_count * interval_ms`, saturating at `i64::MAX`,
    /// and zero for an empty or invalid-interval range.
    pub fn duration_ms(&self) -> i64 {
        if self.missing_count == 0 || self.interval_ms <= 0 {
            return 0;
        }
        let total = i128::from(self.missing_count) * i128::from(self.interval_ms);
        total.clamp(0, i128::from(i64::MAX)) as i64
    }

    /// Whether `timestamp_ms` is one of the missing candle open times.
    pub fn contains(&self, timestamp_ms: i64) -> bool {
        if self.is_empty() || timestamp_ms < self.start_ms || timestamp_ms > self.end_ms {
            return false;
        }
        if self.interval_ms <= 0 {
            return timestamp_ms == self.start_ms;
        }
        let offset = i128::from(timestamp_ms) - i128::from(self.start_ms);
        offset % i128::from(self.interval_ms) == 0
    }

    /// Expands the run into individual missing open times.
    ///
    /// At most `limit` timestamps are returned, so a huge gap cannot cause
    /// an unbounded allocation. Returns an empty vector for an empty
    /// range, a zero limit, or a non-positive interval.
    pub fn missing_timestamps(&self, limit: usize) -> Vec<i64> {
        if self.is_empty() || limit == 0 || self.interval_ms <= 0 {
            return Vec::new();
        }
        let take = self.missing_count.min(limit as u64);
        let mut out = Vec::with_capacity(take.min(1024) as usize);
        for offset in 0..take {
            let ts = i128::from(self.start_ms) + i128::from(offset) * i128::from(self.interval_ms);
            if ts > i128::from(self.end_ms) {
                break;
            }
            out.push(ts as i64);
        }
        out
    }
}

/// Summary of a gap scan over one timestamp series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GapReport {
    /// Missing-candle runs, in ascending time order.
    pub gaps: Vec<GapRange>,
    /// Total missing candles across all gaps (saturating).
    pub total_missing: u64,
    /// Number of timestamps supplied by the caller.
    pub input_count: usize,
    /// Number of distinct timestamps supplied.
    pub unique_count: usize,
    /// How many supplied timestamps were repeats of an earlier value.
    pub duplicate_count: usize,
    /// Adjacent input pairs where the later value was earlier in time.
    pub out_of_order_count: usize,
    /// Distinct timestamps not aligned to the interval grid.
    pub unaligned_count: usize,
    /// Adjacent distinct pairs spaced closer than one interval.
    pub irregular_spacing_count: usize,
    /// Interval (ms) the scan used; may be non-positive if the caller
    /// passed an invalid interval to [`detect_gaps`].
    pub interval_ms: i64,
    /// Earliest distinct timestamp, if any.
    pub first_ms: Option<i64>,
    /// Latest distinct timestamp, if any.
    pub last_ms: Option<i64>,
}

impl Default for GapReport {
    fn default() -> Self {
        Self {
            gaps: Vec::new(),
            total_missing: 0,
            input_count: 0,
            unique_count: 0,
            duplicate_count: 0,
            out_of_order_count: 0,
            unaligned_count: 0,
            irregular_spacing_count: 0,
            interval_ms: FIFTEEN_MIN_MS,
            first_ms: None,
            last_ms: None,
        }
    }
}

impl GapReport {
    /// Whether any missing candles were found.
    pub fn has_gaps(&self) -> bool {
        !self.gaps.is_empty()
    }

    /// Whether the series looks complete: at least one candle was seen
    /// and no gaps were found. An empty series is not complete.
    pub fn is_complete(&self) -> bool {
        self.unique_count > 0 && self.gaps.is_empty()
    }

    /// The gap with the most missing candles, if any. Ties resolve to
    /// the earliest such gap.
    pub fn largest_gap(&self) -> Option<&GapRange> {
        self.gaps.iter().max_by_key(|gap| gap.missing_count)
    }

    /// Distinct candles seen plus candles reported missing.
    pub fn expected_slot_count(&self) -> u64 {
        (self.unique_count as u64).saturating_add(self.total_missing)
    }

    /// Fraction of expected slots that were present, in `0.0..=1.0`.
    /// Returns `0.0` when no candles were seen.
    pub fn coverage_ratio(&self) -> f64 {
        if self.unique_count == 0 {
            return 0.0;
        }
        let present = self.unique_count as f64;
        present / (present + self.total_missing as f64)
    }

    /// Expands all gaps into individual missing open times, returning at
    /// most `limit` timestamps in ascending order.
    pub fn missing_timestamps(&self, limit: usize) -> Vec<i64> {
        let mut out = Vec::new();
        for gap in &self.gaps {
            if out.len() >= limit {
                break;
            }
            let remaining = limit - out.len();
            out.extend(gap.missing_timestamps(remaining));
        }
        out
    }
}

/// Why a checked gap scan could not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GapDetectError {
    /// The interval must be a positive number of milliseconds.
    InvalidInterval {
        /// The offending interval value.
        interval_ms: i64,
    },
}

impl fmt::Display for GapDetectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInterval { interval_ms } => {
                write!(f, "interval must be positive, got {interval_ms} ms")
            }
        }
    }
}

impl std::error::Error for GapDetectError {}

/// Whether `timestamp_ms` sits exactly on the `interval_ms` grid.
///
/// Returns `false` for a non-positive interval.
pub fn is_aligned(timestamp_ms: i64, interval_ms: i64) -> bool {
    interval_ms > 0 && timestamp_ms.rem_euclid(interval_ms) == 0
}

/// Whether `timestamp_ms` sits exactly on the 15-minute grid.
pub fn is_aligned_15m(timestamp_ms: i64) -> bool {
    is_aligned(timestamp_ms, FIFTEEN_MIN_MS)
}

/// Largest grid-aligned timestamp at or before `timestamp_ms`.
///
/// Returns `None` for a non-positive interval, or when the aligned value
/// would fall below `i64::MIN`.
pub fn align_down(timestamp_ms: i64, interval_ms: i64) -> Option<i64> {
    if interval_ms <= 0 {
        return None;
    }
    timestamp_ms.checked_sub(timestamp_ms.rem_euclid(interval_ms))
}

/// Largest 15-minute-aligned timestamp at or before `timestamp_ms`.
///
/// Saturates to `i64::MIN` in the unreachable-in-practice case where the
/// aligned value would underflow.
pub fn align_down_15m(timestamp_ms: i64) -> i64 {
    align_down(timestamp_ms, FIFTEEN_MIN_MS).unwrap_or(i64::MIN)
}

/// Smallest grid-aligned timestamp at or after `timestamp_ms`.
///
/// Returns `None` for a non-positive interval or on overflow.
pub fn align_up(timestamp_ms: i64, interval_ms: i64) -> Option<i64> {
    if interval_ms <= 0 {
        return None;
    }
    let remainder = timestamp_ms.rem_euclid(interval_ms);
    if remainder == 0 {
        Some(timestamp_ms)
    } else {
        timestamp_ms.checked_add(interval_ms - remainder)
    }
}

/// The open time expected one interval after `timestamp_ms`, or `None`
/// for a non-positive interval or on overflow.
pub fn next_expected_ms(timestamp_ms: i64, interval_ms: i64) -> Option<i64> {
    if interval_ms <= 0 {
        return None;
    }
    timestamp_ms.checked_add(interval_ms)
}

/// Number of whole interval slots from `start_ms` to `end_ms` inclusive.
///
/// Returns `None` for a non-positive interval or when `end_ms` is before
/// `start_ms`. The count is based on whole intervals between the two
/// endpoints, so unaligned endpoints still yield a sane slot count.
pub fn expected_count_between(start_ms: i64, end_ms: i64, interval_ms: i64) -> Option<u64> {
    if interval_ms <= 0 || end_ms < start_ms {
        return None;
    }
    let span = i128::from(end_ms) - i128::from(start_ms);
    Some((span / i128::from(interval_ms) + 1) as u64)
}

/// How many expected candles are missing strictly between two observed
/// open times.
///
/// Returns zero when the timestamps are adjacent, out of order, closer
/// than one interval apart, or the interval is non-positive.
pub fn missing_count_between(prev_ms: i64, next_ms: i64, interval_ms: i64) -> u64 {
    if interval_ms <= 0 || next_ms <= prev_ms {
        return 0;
    }
    let diff = i128::from(next_ms) - i128::from(prev_ms);
    ((diff - 1) / i128::from(interval_ms)) as u64
}

/// The missing-candle run strictly between two observed open times, if
/// any. See [`missing_count_between`] for when this is `None`.
pub fn gap_between(prev_ms: i64, next_ms: i64, interval_ms: i64) -> Option<GapRange> {
    let missing_count = missing_count_between(prev_ms, next_ms, interval_ms);
    if missing_count == 0 {
        return None;
    }
    let first_missing_ms = prev_ms.checked_add(interval_ms)?;
    Some(GapRange::new(first_missing_ms, missing_count, interval_ms))
}

/// Scans a timestamp series for missing candles at `interval_ms`.
///
/// The input may be unsorted and may contain duplicates; both are counted
/// in the report rather than treated as errors. An invalid interval is
/// reported as [`GapDetectError::InvalidInterval`].
pub fn detect_gaps_checked(
    timestamps_ms: &[i64],
    interval_ms: i64,
) -> Result<GapReport, GapDetectError> {
    if interval_ms <= 0 {
        return Err(GapDetectError::InvalidInterval { interval_ms });
    }

    let out_of_order_count = timestamps_ms.windows(2).filter(|p| p[1] < p[0]).count();

    let mut unique = timestamps_ms.to_vec();
    unique.sort_unstable();
    unique.dedup();

    let unaligned_count = unique
        .iter()
        .filter(|&&ts| !is_aligned(ts, interval_ms))
        .count();

    let irregular_spacing_count = unique
        .windows(2)
        .filter(|pair| {
            let diff = i128::from(pair[1]) - i128::from(pair[0]);
            diff > 0 && diff < i128::from(interval_ms)
        })
        .count();

    let gaps: Vec<GapRange> = unique
        .windows(2)
        .filter_map(|pair| gap_between(pair[0], pair[1], interval_ms))
        .collect();

    let total_missing = gaps
        .iter()
        .fold(0_u64, |acc, gap| acc.saturating_add(gap.missing_count));

    Ok(GapReport {
        gaps,
        total_missing,
        input_count: timestamps_ms.len(),
        unique_count: unique.len(),
        duplicate_count: timestamps_ms.len() - unique.len(),
        out_of_order_count,
        unaligned_count,
        irregular_spacing_count,
        interval_ms,
        first_ms: unique.first().copied(),
        last_ms: unique.last().copied(),
    })
}

/// Scans a timestamp series for missing candles at `interval_ms`.
///
/// Like [`detect_gaps_checked`], but a non-positive interval yields a
/// report with no gaps (and the invalid interval recorded) instead of an
/// error. Input/unique/duplicate counts are still populated.
pub fn detect_gaps(timestamps_ms: &[i64], interval_ms: i64) -> GapReport {
    match detect_gaps_checked(timestamps_ms, interval_ms) {
        Ok(report) => report,
        Err(_) => {
            let mut unique = timestamps_ms.to_vec();
            unique.sort_unstable();
            unique.dedup();
            GapReport {
                input_count: timestamps_ms.len(),
                unique_count: unique.len(),
                duplicate_count: timestamps_ms.len() - unique.len(),
                out_of_order_count: timestamps_ms
                    .windows(2)
                    .filter(|pair| pair[1] < pair[0])
                    .count(),
                interval_ms,
                first_ms: unique.first().copied(),
                last_ms: unique.last().copied(),
                ..GapReport::default()
            }
        }
    }
}

/// Scans a timestamp series for missing 15-minute candles.
///
/// This is the primary entry point for the BTCUSDT 15m series.
pub fn detect_gaps_15m(timestamps_ms: &[i64]) -> GapReport {
    detect_gaps(timestamps_ms, FIFTEEN_MIN_MS)
}

/// Whether a 15-minute series is missing at least one candle.
pub fn has_missing_15m(timestamps_ms: &[i64]) -> bool {
    detect_gaps_15m(timestamps_ms).has_gaps()
}

/// The first missing-candle run in a 15-minute series, if any.
pub fn first_gap_15m(timestamps_ms: &[i64]) -> Option<GapRange> {
    detect_gaps_15m(timestamps_ms).gaps.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: i64 = FIFTEEN_MIN_MS * 1_000;

    fn at(step: i64) -> i64 {
        BASE + step * FIFTEEN_MIN_MS
    }

    #[test]
    fn contiguous_series_has_no_gaps() {
        let series = [at(0), at(1), at(2), at(3)];
        let report = detect_gaps_15m(&series);
        assert!(!report.has_gaps());
        assert!(report.is_complete());
        assert_eq!(report.total_missing, 0);
        assert_eq!(report.unique_count, 4);
        assert_eq!(report.expected_slot_count(), 4);
        assert_eq!(report.first_ms, Some(at(0)));
        assert_eq!(report.last_ms, Some(at(3)));
        assert!((report.coverage_ratio() - 1.0).abs() < 1e-9);
        assert!(!has_missing_15m(&series));
        assert_eq!(first_gap_15m(&series), None);
    }

    #[test]
    fn single_missing_candle_is_one_gap() {
        let series = [at(0), at(1), at(3), at(4)];
        let report = detect_gaps_15m(&series);
        assert!(report.has_gaps());
        assert!(!report.is_complete());
        assert_eq!(report.gaps.len(), 1);
        let gap = report.gaps[0];
        assert_eq!(gap.start_ms, at(2));
        assert_eq!(gap.end_ms, at(2));
        assert_eq!(gap.missing_count, 1);
        assert_eq!(gap.len(), 1);
        assert!(!gap.is_empty());
        assert_eq!(gap.duration_ms(), FIFTEEN_MIN_MS);
        assert!(gap.contains(at(2)));
        assert!(!gap.contains(at(1)));
        assert_eq!(report.total_missing, 1);
        assert_eq!(report.missing_timestamps(10), vec![at(2)]);
        assert_eq!(first_gap_15m(&series), Some(gap));
    }

    #[test]
    fn multiple_gaps_are_reported_in_order() {
        // Missing steps 1, 2 and step 5.
        let series = [at(0), at(3), at(4), at(6)];
        let report = detect_gaps_15m(&series);
        assert_eq!(report.gaps.len(), 2);
        assert_eq!(report.gaps[0].start_ms, at(1));
        assert_eq!(report.gaps[0].end_ms, at(2));
        assert_eq!(report.gaps[0].missing_count, 2);
        assert_eq!(report.gaps[1].start_ms, at(5));
        assert_eq!(report.gaps[1].missing_count, 1);
        assert_eq!(report.total_missing, 3);
        assert_eq!(report.expected_slot_count(), 7);
        let largest = report.largest_gap().expect("a gap exists");
        assert_eq!(largest.missing_count, 2);
        assert_eq!(report.missing_timestamps(10), vec![at(1), at(2), at(5)]);
        assert_eq!(report.missing_timestamps(2), vec![at(1), at(2)]);
        assert!((report.coverage_ratio() - 4.0 / 7.0).abs() < 1e-9);
    }

    #[test]
    fn empty_and_single_input_do_not_panic() {
        let empty = detect_gaps_15m(&[]);
        assert!(!empty.has_gaps());
        assert!(!empty.is_complete());
        assert_eq!(empty.first_ms, None);
        assert_eq!(empty.last_ms, None);
        assert_eq!(empty.largest_gap(), None);
        assert!((empty.coverage_ratio() - 0.0).abs() < 1e-9);
        assert!(empty.missing_timestamps(5).is_empty());

        let single = detect_gaps_15m(&[at(7)]);
        assert!(single.is_complete());
        assert_eq!(single.unique_count, 1);
        assert_eq!(single.first_ms, Some(at(7)));
        assert_eq!(single.last_ms, Some(at(7)));
    }

    #[test]
    fn unsorted_and_duplicated_input_is_counted() {
        let series = [at(2), at(0), at(1), at(1), at(4)];
        let report = detect_gaps_15m(&series);
        assert_eq!(report.input_count, 5);
        assert_eq!(report.unique_count, 4);
        assert_eq!(report.duplicate_count, 1);
        assert_eq!(report.out_of_order_count, 1);
        assert_eq!(report.gaps.len(), 1);
        assert_eq!(report.gaps[0].start_ms, at(3));
        assert_eq!(report.total_missing, 1);
    }

    #[test]
    fn unaligned_and_irregular_spacing_are_counted() {
        let series = [at(0), at(0) + 60_000, at(1)];
        let report = detect_gaps_15m(&series);
        assert_eq!(report.unaligned_count, 1);
        assert_eq!(report.irregular_spacing_count, 2);
        assert!(!report.has_gaps());
        assert!(is_aligned_15m(at(3)));
        assert!(!is_aligned_15m(at(3) + 1));
        assert_eq!(align_down_15m(at(3) + 123), at(3));
        assert_eq!(align_up(at(3) + 123, FIFTEEN_MIN_MS), Some(at(4)));
        assert_eq!(align_up(at(3), FIFTEEN_MIN_MS), Some(at(3)));
    }

    #[test]
    fn invalid_interval_is_an_error_not_a_panic() {
        let series = [at(0), at(5)];
        assert_eq!(
            detect_gaps_checked(&series, 0),
            Err(GapDetectError::InvalidInterval { interval_ms: 0 })
        );
        assert_eq!(
            detect_gaps_checked(&series, -900_000),
            Err(GapDetectError::InvalidInterval {
                interval_ms: -900_000,
            })
        );
        let report = detect_gaps(&series, 0);
        assert!(!report.has_gaps());
        assert_eq!(report.interval_ms, 0);
        assert_eq!(report.unique_count, 2);
        assert_eq!(gap_between(at(0), at(5), 0), None);
        assert_eq!(missing_count_between(at(0), at(5), -1), 0);
        assert_eq!(expected_count_between(at(0), at(5), 0), None);
        assert!(!is_aligned(at(0), 0));
        assert_eq!(align_down(at(0), 0), None);
        let message = GapDetectError::InvalidInterval { interval_ms: 0 }.to_string();
        assert!(message.contains('0'));
    }

    #[test]
    fn helpers_agree_on_counts_and_alignment() {
        assert_eq!(missing_count_between(at(0), at(1), FIFTEEN_MIN_MS), 0);
        assert_eq!(missing_count_between(at(0), at(4), FIFTEEN_MIN_MS), 3);
        assert_eq!(missing_count_between(at(4), at(0), FIFTEEN_MIN_MS), 0);
        assert_eq!(
            expected_count_between(at(0), at(4), FIFTEEN_MIN_MS),
            Some(5)
        );
        assert_eq!(expected_count_between(at(4), at(0), FIFTEEN_MIN_MS), None);
        assert_eq!(next_expected_ms(at(0), FIFTEEN_MIN_MS), Some(at(1)));
        assert_eq!(next_expected_ms(i64::MAX, FIFTEEN_MIN_MS), None);
        let gap = gap_between(at(0), at(4), FIFTEEN_MIN_MS).expect("gap exists");
        assert_eq!(gap.missing_timestamps(2), vec![at(1), at(2)]);
        assert_eq!(gap.missing_timestamps(0), Vec::<i64>::new());
        assert!(gap.contains(at(3)));
        assert!(!gap.contains(at(3) + 1));
    }

    #[test]
    fn custom_interval_is_supported() {
        let minute_ms = 60_000;
        let series = [0, minute_ms, 4 * minute_ms];
        let report = detect_gaps(&series, minute_ms);
        assert_eq!(report.gaps.len(), 1);
        assert_eq!(report.gaps[0].start_ms, 2 * minute_ms);
        assert_eq!(report.gaps[0].end_ms, 3 * minute_ms);
        assert_eq!(report.total_missing, 2);
        assert_eq!(FIFTEEN_MIN_SECS * 1_000, FIFTEEN_MIN_MS);
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        let report = detect_gaps_15m(&[i64::MIN, i64::MAX]);
        assert_eq!(report.gaps.len(), 1);
        assert!(report.total_missing > 1_000_000);
        assert_eq!(report.missing_timestamps(3).len(), 3);

        let empty = GapRange::new(at(0), 0, FIFTEEN_MIN_MS);
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert_eq!(empty.duration_ms(), 0);
        assert!(!empty.contains(at(0)));
        assert!(empty.missing_timestamps(3).is_empty());

        let huge = GapRange::new(i64::MAX - 10, u64::MAX, FIFTEEN_MIN_MS);
        assert_eq!(huge.end_ms, i64::MAX);
        assert_eq!(huge.duration_ms(), i64::MAX);
    }
}
