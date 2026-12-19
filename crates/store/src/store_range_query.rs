//! Range queries over candle rows by `open_time`.
//!
//! This module provides pure, allocation-light helpers for selecting the
//! candle rows whose open time falls inside an inclusive
//! `[start_ms, end_ms]` window. It is part of the Step 3 candle store for
//! Trading Bot Expert (BTCUSDT, 15m timeframe, MA crossover fast 9 /
//! slow 21), but it is deliberately self-contained: it defines its own
//! small row type and depends only on `std`.
//!
//! Semantics shared by every query in this module:
//!
//! * Both bounds are inclusive: a row with `open_time_ms == start_ms` or
//!   `open_time_ms == end_ms` is included.
//! * A reversed range (`start_ms > end_ms`) is empty, never an error and
//!   never a panic. Callers that prefer swapped bounds can use
//!   [`RangeQuery::normalized`].
//! * Empty input yields an empty result.
//! * Row order is preserved exactly as supplied; nothing is sorted,
//!   deduplicated, or mutated.
//! * Only `open_time_ms` decides membership. Price/volume fields are
//!   carried through untouched, so malformed (for example `NaN`) values
//!   cannot break a query.
//!
//! No network, file I/O, API keys, or order placement live here: this is
//! pure logic over in-memory rows, suitable for fixture-driven CI.

/// One stored candle row, keyed by its open time in milliseconds.
///
/// Prices and volume are plain `f64` values as parsed from a kline
/// payload; this module never interprets them, it only filters by time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandleRow {
    /// Candle open time, milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Opening price.
    pub open: f64,
    /// Highest price in the interval.
    pub high: f64,
    /// Lowest price in the interval.
    pub low: f64,
    /// Closing price.
    pub close: f64,
    /// Traded volume in the interval.
    pub volume: f64,
}

impl CandleRow {
    /// Creates a row from its fields.
    pub fn new(
        open_time_ms: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
    ) -> Self {
        Self {
            open_time_ms,
            open,
            high,
            low,
            close,
            volume,
        }
    }
}

/// An inclusive open-time window `[start_ms, end_ms]`.
///
/// A query with `start_ms > end_ms` is a valid value that simply matches
/// nothing; see [`RangeQuery::is_reversed`] and
/// [`RangeQuery::normalized`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RangeQuery {
    /// Inclusive lower bound, milliseconds since the Unix epoch.
    pub start_ms: i64,
    /// Inclusive upper bound, milliseconds since the Unix epoch.
    pub end_ms: i64,
}

impl RangeQuery {
    /// Creates a query with the given inclusive bounds, kept as supplied.
    pub fn new(start_ms: i64, end_ms: i64) -> Self {
        Self { start_ms, end_ms }
    }

    /// Creates a query whose bounds are ordered, swapping them if needed.
    ///
    /// Use this when the caller would rather treat a reversed pair as the
    /// window between the two instants instead of as an empty range.
    pub fn normalized(start_ms: i64, end_ms: i64) -> Self {
        if start_ms <= end_ms {
            Self::new(start_ms, end_ms)
        } else {
            Self::new(end_ms, start_ms)
        }
    }

    /// Creates a query matching exactly one open time.
    pub fn single(open_time_ms: i64) -> Self {
        Self::new(open_time_ms, open_time_ms)
    }

    /// Returns `true` when `start_ms > end_ms`, so nothing can match.
    pub fn is_reversed(&self) -> bool {
        self.start_ms > self.end_ms
    }

    /// Returns `true` when the window can match at least one instant.
    pub fn is_empty(&self) -> bool {
        self.is_reversed()
    }

    /// Returns `true` when `open_time_ms` lies inside the inclusive window.
    pub fn contains(&self, open_time_ms: i64) -> bool {
        open_time_ms >= self.start_ms && open_time_ms <= self.end_ms
    }

    /// Returns `true` when `row` lies inside the inclusive window.
    pub fn contains_row(&self, row: &CandleRow) -> bool {
        self.contains(row.open_time_ms)
    }

    /// Width of the window in milliseconds (`end_ms - start_ms`).
    ///
    /// Returns `None` for a reversed range. Uses checked arithmetic, so
    /// extreme bounds such as `i64::MIN..=i64::MAX` yield `None` instead
    /// of overflowing.
    pub fn span_ms(&self) -> Option<i64> {
        if self.is_reversed() {
            None
        } else {
            self.end_ms.checked_sub(self.start_ms)
        }
    }

    /// Number of whole `step_ms` slots the window covers, counting both
    /// endpoints: `span / step + 1`.
    ///
    /// For 15m candles (`step_ms == 900_000`) a one-candle window returns
    /// `Some(1)`. Returns `None` for a reversed range, a non-positive
    /// step, or arithmetic overflow.
    pub fn slot_count(&self, step_ms: i64) -> Option<i64> {
        if step_ms <= 0 {
            return None;
        }
        let span = self.span_ms()?;
        span.checked_div(step_ms)?.checked_add(1)
    }
}

/// The owned rows matched by a range query, in input order.
#[derive(Debug, Clone, PartialEq)]
pub struct RangeQueryResult {
    /// The query that produced this result.
    pub query: RangeQuery,
    /// Matched rows, copied from the input in their original order.
    pub rows: Vec<CandleRow>,
}

impl RangeQueryResult {
    /// Number of matched rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Returns `true` when no row matched.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// First matched row, if any.
    pub fn first(&self) -> Option<&CandleRow> {
        self.rows.first()
    }

    /// Last matched row, if any.
    pub fn last(&self) -> Option<&CandleRow> {
        self.rows.last()
    }

    /// Open time of the first matched row, if any.
    pub fn first_open_time_ms(&self) -> Option<i64> {
        self.first().map(|row| row.open_time_ms)
    }

    /// Open time of the last matched row, if any.
    pub fn last_open_time_ms(&self) -> Option<i64> {
        self.last().map(|row| row.open_time_ms)
    }
}

/// Returns references to the rows inside the inclusive window, in input
/// order. Works for rows in any order; runs in linear time.
pub fn query_range_refs<'a>(rows: &'a [CandleRow], query: RangeQuery) -> Vec<&'a CandleRow> {
    if query.is_reversed() {
        return Vec::new();
    }
    rows.iter().filter(|row| query.contains_row(row)).collect()
}

/// Returns owned copies of the rows inside the inclusive window, in input
/// order, together with the query that produced them.
pub fn query_range(rows: &[CandleRow], query: RangeQuery) -> RangeQueryResult {
    let matched = query_range_refs(rows, query)
        .into_iter()
        .copied()
        .collect();
    RangeQueryResult {
        query,
        rows: matched,
    }
}

/// Convenience wrapper taking raw inclusive bounds instead of a
/// [`RangeQuery`]. A reversed pair (`start_ms > end_ms`) matches nothing.
pub fn query_range_bounds(rows: &[CandleRow], start_ms: i64, end_ms: i64) -> RangeQueryResult {
    query_range(rows, RangeQuery::new(start_ms, end_ms))
}

/// Counts the rows inside the inclusive window without allocating.
pub fn count_in_range(rows: &[CandleRow], query: RangeQuery) -> usize {
    if query.is_reversed() {
        return 0;
    }
    rows.iter().filter(|row| query.contains_row(row)).count()
}

/// Returns `true` when at least one row lies inside the inclusive window.
pub fn any_in_range(rows: &[CandleRow], query: RangeQuery) -> bool {
    if query.is_reversed() {
        return false;
    }
    rows.iter().any(|row| query.contains_row(row))
}

/// First row (in input order) inside the inclusive window, if any.
pub fn first_in_range(rows: &[CandleRow], query: RangeQuery) -> Option<&CandleRow> {
    if query.is_reversed() {
        return None;
    }
    rows.iter().find(|row| query.contains_row(row))
}

/// Last row (in input order) inside the inclusive window, if any.
pub fn last_in_range(rows: &[CandleRow], query: RangeQuery) -> Option<&CandleRow> {
    if query.is_reversed() {
        return None;
    }
    rows.iter().rev().find(|row| query.contains_row(row))
}

/// Returns `true` when rows are sorted by non-decreasing `open_time_ms`.
///
/// Duplicate open times are allowed. Empty and single-row slices are
/// trivially sorted.
pub fn is_sorted_by_open_time(rows: &[CandleRow]) -> bool {
    rows.windows(2)
        .all(|pair| pair[0].open_time_ms <= pair[1].open_time_ms)
}

/// Index range `[lo, hi)` of rows inside the window, assuming `rows` is
/// sorted by non-decreasing `open_time_ms`.
///
/// Uses binary search (`partition_point`), so it runs in logarithmic
/// time. The result is only meaningful for sorted input; prefer
/// [`query_range_sorted`] when sortedness is not already guaranteed.
/// A reversed query yields an empty range at the insertion point of
/// `start_ms`, never a panic.
pub fn sorted_index_range(rows: &[CandleRow], query: RangeQuery) -> (usize, usize) {
    let lo = rows.partition_point(|row| row.open_time_ms < query.start_ms);
    if query.is_reversed() {
        return (lo, lo);
    }
    let hi = rows.partition_point(|row| row.open_time_ms <= query.end_ms);
    (lo, hi.max(lo))
}

/// Borrowing slice of the rows inside the window, assuming `rows` is
/// sorted by non-decreasing `open_time_ms`.
///
/// Zero-copy: the returned slice borrows directly from `rows`. Only
/// meaningful for sorted input; see [`query_range_sorted`] for a checked
/// variant.
pub fn query_range_sorted_slice<'a>(rows: &'a [CandleRow], query: RangeQuery) -> &'a [CandleRow] {
    let (lo, hi) = sorted_index_range(rows, query);
    &rows[lo..hi]
}

/// Owned rows inside the window, using binary search when `rows` is
/// sorted by `open_time_ms` and falling back to a linear scan otherwise.
///
/// Either way the result is correct and in input order, so callers do
/// not need to prove sortedness first.
pub fn query_range_sorted(rows: &[CandleRow], query: RangeQuery) -> RangeQueryResult {
    if is_sorted_by_open_time(rows) {
        RangeQueryResult {
            query,
            rows: query_range_sorted_slice(rows, query).to_vec(),
        }
    } else {
        query_range(rows, query)
    }
}

/// One page of a range query: `limit` matched rows after skipping
/// `offset` matched rows, preserving input order.
///
/// `limit == 0` yields an empty page. An `offset` beyond the number of
/// matches yields an empty page. Neither case panics, and the skip uses
/// saturating arithmetic via iterator adapters only.
pub fn query_range_page(
    rows: &[CandleRow],
    query: RangeQuery,
    offset: usize,
    limit: usize,
) -> RangeQueryResult {
    if query.is_reversed() || limit == 0 {
        return RangeQueryResult {
            query,
            rows: Vec::new(),
        };
    }
    let page = rows
        .iter()
        .filter(|row| query.contains_row(row))
        .skip(offset)
        .take(limit)
        .copied()
        .collect();
    RangeQueryResult { query, rows: page }
}

/// The most recent `limit` rows at or before `end_ms`, in input order.
///
/// Equivalent to querying `[i64::MIN, end_ms]` and keeping the tail.
/// `limit == 0` yields an empty result.
pub fn latest_up_to(rows: &[CandleRow], end_ms: i64, limit: usize) -> RangeQueryResult {
    let query = RangeQuery::new(i64::MIN, end_ms);
    if limit == 0 {
        return RangeQueryResult {
            query,
            rows: Vec::new(),
        };
    }
    let matched = query_range(rows, query).rows;
    let skip = matched.len().saturating_sub(limit);
    RangeQueryResult {
        query,
        rows: matched.into_iter().skip(skip).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP_MS: i64 = 900_000;

    fn row(open_time_ms: i64) -> CandleRow {
        CandleRow::new(open_time_ms, 100.0, 110.0, 90.0, 105.0, 12.5)
    }

    fn sample() -> Vec<CandleRow> {
        (0..6).map(|i| row(i * STEP_MS)).collect()
    }

    fn times(result: &RangeQueryResult) -> Vec<i64> {
        result.rows.iter().map(|r| r.open_time_ms).collect()
    }

    #[test]
    fn inclusive_bounds_keep_both_endpoints() {
        let rows = sample();
        let result = query_range_bounds(&rows, STEP_MS, 3 * STEP_MS);
        assert_eq!(times(&result), vec![STEP_MS, 2 * STEP_MS, 3 * STEP_MS]);
        assert_eq!(result.len(), 3);
        assert!(!result.is_empty());
        assert_eq!(result.first_open_time_ms(), Some(STEP_MS));
        assert_eq!(result.last_open_time_ms(), Some(3 * STEP_MS));
    }

    #[test]
    fn bounds_between_candles_select_inner_rows_only() {
        let rows = sample();
        let result = query_range_bounds(&rows, STEP_MS + 1, 3 * STEP_MS - 1);
        assert_eq!(times(&result), vec![2 * STEP_MS]);
        assert_eq!(count_in_range(&rows, RangeQuery::new(0, 5 * STEP_MS)), 6);
        assert!(any_in_range(&rows, RangeQuery::single(4 * STEP_MS)));
        assert!(!any_in_range(&rows, RangeQuery::single(4 * STEP_MS + 1)));
    }

    #[test]
    fn reversed_and_empty_inputs_match_nothing() {
        let rows = sample();
        let reversed = RangeQuery::new(3 * STEP_MS, STEP_MS);
        assert!(reversed.is_reversed());
        assert!(reversed.is_empty());
        assert!(query_range(&rows, reversed).is_empty());
        assert_eq!(count_in_range(&rows, reversed), 0);
        assert!(first_in_range(&rows, reversed).is_none());
        assert!(last_in_range(&rows, reversed).is_none());
        assert!(query_range(&[], RangeQuery::new(0, STEP_MS)).is_empty());
        assert!(query_range_refs(&[], reversed).is_empty());
    }

    #[test]
    fn normalized_swaps_reversed_bounds() {
        let query = RangeQuery::normalized(3 * STEP_MS, STEP_MS);
        assert_eq!(query, RangeQuery::new(STEP_MS, 3 * STEP_MS));
        assert_eq!(query.span_ms(), Some(2 * STEP_MS));
        assert_eq!(query.slot_count(STEP_MS), Some(3));
        assert_eq!(RangeQuery::single(STEP_MS).slot_count(STEP_MS), Some(1));
        assert_eq!(query.slot_count(0), None);
        assert_eq!(query.slot_count(-STEP_MS), None);
        assert_eq!(RangeQuery::new(3, 1).span_ms(), None);
        assert_eq!(RangeQuery::new(i64::MIN, i64::MAX).span_ms(), None);
    }

    #[test]
    fn unsorted_input_preserves_order_and_sorted_path_agrees() {
        let mut rows = sample();
        rows.swap(0, 5);
        rows.swap(1, 3);
        assert!(!is_sorted_by_open_time(&rows));
        let query = RangeQuery::new(STEP_MS, 4 * STEP_MS);
        let linear = query_range(&rows, query);
        let checked = query_range_sorted(&rows, query);
        assert_eq!(times(&linear), times(&checked));
        assert_eq!(linear.len(), 4);

        let sorted = sample();
        assert!(is_sorted_by_open_time(&sorted));
        assert!(is_sorted_by_open_time(&[]));
        assert_eq!(sorted_index_range(&sorted, query), (1, 5));
        let slice = query_range_sorted_slice(&sorted, query);
        assert_eq!(slice.len(), 4);
        assert_eq!(slice[0].open_time_ms, STEP_MS);
        assert_eq!(slice[3].open_time_ms, 4 * STEP_MS);
        let reversed = RangeQuery::new(4 * STEP_MS, STEP_MS);
        assert!(query_range_sorted_slice(&sorted, reversed).is_empty());
    }

    #[test]
    fn first_last_and_duplicate_open_times() {
        let rows = vec![row(0), row(STEP_MS), row(STEP_MS), row(2 * STEP_MS)];
        let query = RangeQuery::single(STEP_MS);
        assert_eq!(count_in_range(&rows, query), 2);
        assert_eq!(
            first_in_range(&rows, query).map(|r| r.open_time_ms),
            Some(STEP_MS)
        );
        assert_eq!(
            last_in_range(&rows, query).map(|r| r.open_time_ms),
            Some(STEP_MS)
        );
        assert!(is_sorted_by_open_time(&rows));
        assert_eq!(sorted_index_range(&rows, query), (1, 3));
    }

    #[test]
    fn paging_and_latest_up_to() {
        let rows = sample();
        let query = RangeQuery::new(0, 5 * STEP_MS);
        let page = query_range_page(&rows, query, 2, 2);
        assert_eq!(times(&page), vec![2 * STEP_MS, 3 * STEP_MS]);
        assert!(query_range_page(&rows, query, 99, 2).is_empty());
        assert!(query_range_page(&rows, query, 0, 0).is_empty());
        let latest = latest_up_to(&rows, 4 * STEP_MS, 2);
        assert_eq!(times(&latest), vec![3 * STEP_MS, 4 * STEP_MS]);
        assert_eq!(latest_up_to(&rows, 4 * STEP_MS, 99).len(), 5);
        assert!(latest_up_to(&rows, 4 * STEP_MS, 0).is_empty());
        assert!(latest_up_to(&rows, -1, 3).is_empty());
    }

    #[test]
    fn malformed_values_do_not_break_time_filtering() {
        let mut rows = sample();
        rows[2].close = f64::NAN;
        rows[2].volume = f64::INFINITY;
        let result = query_range_bounds(&rows, 2 * STEP_MS, 2 * STEP_MS);
        assert_eq!(result.len(), 1);
        let close = result.first().map(|r| r.close).unwrap_or(0.0);
        assert!(close.is_nan());
        let open = result.first().map(|r| r.open).unwrap_or(0.0);
        assert!((open - 100.0).abs() < 1e-9);
    }
}
