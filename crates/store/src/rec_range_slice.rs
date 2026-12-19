//! Slicing recorded candle rows by time range.
//!
//! Recorded backtest data (for example BTCUSDT 15-minute candles) is
//! typically held as rows sorted ascending by open time. Walk-forward
//! evaluation repeatedly needs the rows inside a half-open window
//! `[start_ms, end_ms)` — a train window, then the following test
//! window — without copying the whole dataset each time.
//!
//! This module provides that slicing with explicit boundary semantics:
//!
//! * [`slice_sorted`] / [`range_indices`] assume rows sorted ascending
//!   by `open_time_ms` and return a borrowed sub-slice found by binary
//!   search. The start bound is inclusive, the end bound exclusive, so
//!   adjacent windows `[a, b)` and `[b, c)` partition the data with no
//!   overlap and no gap — important so a test fold never leaks into the
//!   preceding train fold.
//! * [`filter_range`] makes no ordering assumption and returns owned
//!   copies in input order.
//! * [`slice_inclusive`] is available for callers that genuinely want
//!   both ends included; it is not the walk-forward default.
//!
//! Times are milliseconds since the Unix epoch, matching exchange
//! kline open times. This module only selects rows; it makes no claim
//! about strategy performance.

use std::fmt;
use std::ops::Range;

/// One recorded candle row, reduced to the fields range slicing and
/// downstream backtest code need.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandleRow {
    /// Candle open time, milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Open price.
    pub open: f64,
    /// High price.
    pub high: f64,
    /// Low price.
    pub low: f64,
    /// Close price.
    pub close: f64,
    /// Traded volume in base-asset units.
    pub volume: f64,
}

/// A half-open time window `[start_ms, end_ms)` in epoch milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeRange {
    /// Inclusive lower bound.
    pub start_ms: i64,
    /// Exclusive upper bound.
    pub end_ms: i64,
}

impl TimeRange {
    /// Creates a range, rejecting `start_ms > end_ms`.
    ///
    /// An empty range (`start_ms == end_ms`) is valid and selects
    /// nothing.
    pub fn new(start_ms: i64, end_ms: i64) -> Result<Self, RangeError> {
        if start_ms > end_ms {
            return Err(RangeError::StartAfterEnd { start_ms, end_ms });
        }
        Ok(Self { start_ms, end_ms })
    }

    /// Returns `true` when the range selects no instant.
    pub fn is_empty(&self) -> bool {
        self.start_ms == self.end_ms
    }

    /// Length of the range in milliseconds (never negative).
    pub fn len_ms(&self) -> i64 {
        self.end_ms - self.start_ms
    }

    /// Returns `true` when `time_ms` lies in `[start_ms, end_ms)`.
    pub fn contains(&self, time_ms: i64) -> bool {
        time_ms >= self.start_ms && time_ms < self.end_ms
    }
}

/// Error returned when a time range is inverted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeError {
    /// The start bound is after the end bound.
    StartAfterEnd {
        /// The offending start bound.
        start_ms: i64,
        /// The offending end bound.
        end_ms: i64,
    },
}

impl fmt::Display for RangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StartAfterEnd { start_ms, end_ms } => {
                write!(f, "range start {start_ms} is after end {end_ms}")
            }
        }
    }
}

impl std::error::Error for RangeError {}

/// Returns `true` when rows are sorted ascending by open time
/// (equal neighbours allowed).
pub fn is_sorted_by_time(rows: &[CandleRow]) -> bool {
    rows.windows(2)
        .all(|pair| pair[0].open_time_ms <= pair[1].open_time_ms)
}

/// Index range of rows whose open time lies in `range`.
///
/// Assumes `rows` is sorted ascending by `open_time_ms` (see
/// [`is_sorted_by_time`]); on unsorted input the result is unspecified
/// but never panics. Runs in O(log n).
pub fn range_indices(rows: &[CandleRow], range: TimeRange) -> Range<usize> {
    let start = rows.partition_point(|row| row.open_time_ms < range.start_ms);
    let end = rows.partition_point(|row| row.open_time_ms < range.end_ms);
    // partition_point is monotone, so start <= end for a valid range.
    start..end.max(start)
}

/// Borrowed sub-slice of sorted `rows` inside the half-open `range`.
///
/// A row exactly at `range.start_ms` is included; a row exactly at
/// `range.end_ms` is excluded and belongs to the next window.
pub fn slice_sorted(rows: &[CandleRow], range: TimeRange) -> &[CandleRow] {
    &rows[range_indices(rows, range)]
}

/// Borrowed sub-slice of sorted `rows` with both bounds inclusive.
///
/// Prefer [`slice_sorted`] for fold windows; this exists for ad-hoc
/// queries such as "candles on this exact timestamp span".
pub fn slice_inclusive(rows: &[CandleRow], start_ms: i64, end_ms: i64) -> &[CandleRow] {
    if start_ms > end_ms {
        return &[];
    }
    let start = rows.partition_point(|row| row.open_time_ms < start_ms);
    let end = rows.partition_point(|row| row.open_time_ms <= end_ms);
    &rows[start..end.max(start)]
}

/// Owned copies of rows inside `range`, preserving input order.
///
/// Makes no ordering assumption, at the cost of allocating. Use
/// [`slice_sorted`] when the data is known to be sorted.
pub fn filter_range(rows: &[CandleRow], range: TimeRange) -> Vec<CandleRow> {
    rows.iter()
        .copied()
        .filter(|row| range.contains(row.open_time_ms))
        .collect()
}

/// Number of rows inside `range`, for sorted input, in O(log n).
pub fn count_in_range(rows: &[CandleRow], range: TimeRange) -> usize {
    range_indices(rows, range).len()
}

/// Splits sorted `rows` at `boundary_ms` into `(before, at_or_after)`.
///
/// Equivalent to slicing `[i64::MIN, boundary_ms)` and
/// `[boundary_ms, i64::MAX)`, without constructing those ranges.
pub fn split_at_time(rows: &[CandleRow], boundary_ms: i64) -> (&[CandleRow], &[CandleRow]) {
    let idx = rows.partition_point(|row| row.open_time_ms < boundary_ms);
    rows.split_at(idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(open_time_ms: i64) -> CandleRow {
        CandleRow {
            open_time_ms,
            open: 100.0,
            high: 101.0,
            low: 99.0,
            close: 100.5,
            volume: 1.25,
        }
    }

    fn rows(times: &[i64]) -> Vec<CandleRow> {
        times.iter().map(|&t| row(t)).collect()
    }

    fn times(slice: &[CandleRow]) -> Vec<i64> {
        slice.iter().map(|r| r.open_time_ms).collect()
    }

    #[test]
    fn half_open_bounds_include_start_exclude_end() {
        let data = rows(&[0, 900_000, 1_800_000, 2_700_000]);
        let range = TimeRange::new(900_000, 2_700_000).expect("valid range");
        assert_eq!(times(slice_sorted(&data, range)), vec![900_000, 1_800_000]);
    }

    #[test]
    fn adjacent_windows_partition_without_overlap() {
        let data = rows(&[0, 10, 20, 30, 40]);
        let train = TimeRange::new(0, 30).expect("valid range");
        let test = TimeRange::new(30, 50).expect("valid range");
        assert_eq!(times(slice_sorted(&data, train)), vec![0, 10, 20]);
        assert_eq!(times(slice_sorted(&data, test)), vec![30, 40]);
        assert_eq!(
            count_in_range(&data, train) + count_in_range(&data, test),
            data.len()
        );
    }

    #[test]
    fn empty_and_out_of_bounds_ranges_select_nothing() {
        let data = rows(&[100, 200, 300]);
        let empty = TimeRange::new(200, 200).expect("empty range is valid");
        assert!(empty.is_empty());
        assert!(slice_sorted(&data, empty).is_empty());
        let before = TimeRange::new(0, 100).expect("valid range");
        let after = TimeRange::new(301, 400).expect("valid range");
        assert!(slice_sorted(&data, before).is_empty());
        assert!(slice_sorted(&data, after).is_empty());
        assert!(slice_sorted(&[], before).is_empty());
    }

    #[test]
    fn inverted_range_is_rejected() {
        let err = TimeRange::new(300, 100).expect_err("inverted range must fail");
        assert_eq!(
            err,
            RangeError::StartAfterEnd {
                start_ms: 300,
                end_ms: 100,
            }
        );
        assert!(err.to_string().contains("300"));
    }

    #[test]
    fn bounds_between_rows_snap_to_inner_rows() {
        let data = rows(&[0, 900_000, 1_800_000]);
        // Bounds fall strictly between candle open times.
        let range = TimeRange::new(1, 1_800_000).expect("valid range");
        assert_eq!(times(slice_sorted(&data, range)), vec![900_000]);
        assert_eq!(range_indices(&data, range), 1..2);
        assert_eq!(range.len_ms(), 1_799_999);
        assert!(range.contains(900_000));
        assert!(!range.contains(1_800_000));
    }

    #[test]
    fn inclusive_slice_includes_both_ends() {
        let data = rows(&[0, 10, 20, 30]);
        assert_eq!(times(slice_inclusive(&data, 10, 30)), vec![10, 20, 30]);
        assert!(slice_inclusive(&data, 30, 10).is_empty());
    }

    #[test]
    fn filter_range_preserves_unsorted_input_order() {
        let data = rows(&[30, 10, 40, 20]);
        assert!(!is_sorted_by_time(&data));
        let range = TimeRange::new(10, 40).expect("valid range");
        assert_eq!(times(&filter_range(&data, range)), vec![30, 10, 20]);
    }

    #[test]
    fn split_at_time_and_sorted_check() {
        let data = rows(&[0, 10, 20, 20, 30]);
        assert!(is_sorted_by_time(&data));
        let (before, after) = split_at_time(&data, 20);
        assert_eq!(times(before), vec![0, 10]);
        assert_eq!(times(after), vec![20, 20, 30]);
        // Duplicate timestamps at the boundary stay together after it.
        let range = TimeRange::new(20, 30).expect("valid range");
        assert_eq!(count_in_range(&data, range), 2);
    }

    #[test]
    fn row_fields_round_trip_through_slice() {
        let data = rows(&[0, 900_000]);
        let range = TimeRange::new(900_000, 1_800_000).expect("valid range");
        let slice = slice_sorted(&data, range);
        assert_eq!(slice.len(), 1);
        assert!((slice[0].close - 100.5).abs() < f64::EPSILON);
        assert!((slice[0].volume - 1.25).abs() < f64::EPSILON);
    }
}
