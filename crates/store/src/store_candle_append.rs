//! Merging existing and newly fetched candle rows into one sorted series.
//!
//! The store keeps candles for a single symbol/timeframe pair (the Step 3
//! gate is BTCUSDT on a 15m timeframe). Fetches overlap: a refresh usually
//! re-delivers the most recent, possibly still-forming candle plus a few
//! already stored ones. This module is the pure merge step between such a
//! fetch and the stored rows:
//!
//! * rows are keyed by `open_time_ms`, so each open time appears at most
//!   once in the output;
//! * output is always sorted ascending by `open_time_ms`, regardless of
//!   the order of either input;
//! * a [`MergePolicy`] decides whether a re-delivered candle replaces the
//!   stored one (the usual choice, since the newer copy of a forming
//!   candle is more complete) or is discarded;
//! * malformed rows (negative open time, non-finite prices, `high < low`,
//!   negative volume, close time before open time) are dropped and
//!   counted, never panicking and never entering the series.
//!
//! Everything here is pure logic over in-memory rows: no file or network
//! I/O, no external crates, and no assumptions about where rows came from.

use std::collections::BTreeMap;

/// One OHLCV candle row as held by the store.
///
/// Times are Unix epoch milliseconds. Prices and volume are plain `f64`
/// values; validity (finite, ordered, non-negative volume) is checked by
/// [`CandleRow::is_valid`] during a merge rather than at construction, so
/// rows decoded from any source can be handed to the merge as-is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandleRow {
    /// Candle open time, Unix epoch milliseconds. The dedupe key.
    pub open_time_ms: i64,
    /// Candle close time, Unix epoch milliseconds.
    pub close_time_ms: i64,
    /// Opening price.
    pub open: f64,
    /// Highest traded price in the interval.
    pub high: f64,
    /// Lowest traded price in the interval.
    pub low: f64,
    /// Closing (or latest) price.
    pub close: f64,
    /// Traded base-asset volume in the interval.
    pub volume: f64,
    /// Number of trades in the interval, when known.
    pub trades: u64,
}

impl CandleRow {
    /// Builds a row from its fields without validating them.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        open_time_ms: i64,
        close_time_ms: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
        trades: u64,
    ) -> Self {
        Self {
            open_time_ms,
            close_time_ms,
            open,
            high,
            low,
            close,
            volume,
            trades,
        }
    }

    /// Whether this row is well-formed enough to enter the stored series.
    ///
    /// Requires a non-negative open time, a close time not before the open
    /// time, finite prices and volume, `high >= low`, and non-negative
    /// volume. Zero prices are accepted: the merge step does not judge
    /// market plausibility, only structural sanity.
    pub fn is_valid(&self) -> bool {
        self.open_time_ms >= 0
            && self.close_time_ms >= self.open_time_ms
            && self.open.is_finite()
            && self.high.is_finite()
            && self.low.is_finite()
            && self.close.is_finite()
            && self.volume.is_finite()
            && self.high >= self.low
            && self.volume >= 0.0
    }

    /// Interval length in milliseconds, saturating at zero for a malformed
    /// row whose close time precedes its open time.
    pub fn duration_ms(&self) -> i64 {
        self.close_time_ms.saturating_sub(self.open_time_ms).max(0)
    }
}

/// What to do when an incoming row has the same `open_time_ms` as a row
/// that is already present.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MergePolicy {
    /// The incoming row replaces the stored one. This is the default: a
    /// re-fetched candle (above all the still-forming latest one) carries
    /// fresher high/low/close/volume than the stored copy.
    #[default]
    NewWins,
    /// The stored row is kept and the incoming duplicate is discarded.
    /// Useful when stored rows are treated as immutable history.
    ExistingWins,
}

/// Counts describing what a merge did, for logging and store bookkeeping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MergeReport {
    /// Rows handed in as the existing series (before validation).
    pub existing_count: usize,
    /// Rows handed in as the incoming batch (before validation).
    pub incoming_count: usize,
    /// Incoming rows whose open time was new and were appended.
    pub appended: usize,
    /// Incoming rows that replaced an already-present row
    /// ([`MergePolicy::NewWins`] only).
    pub replaced: usize,
    /// Rows discarded because their open time was already present:
    /// duplicates inside the existing series, plus incoming duplicates
    /// under [`MergePolicy::ExistingWins`].
    pub duplicates_skipped: usize,
    /// Rows dropped for failing [`CandleRow::is_valid`], from either input.
    pub invalid_dropped: usize,
    /// Rows in the merged output.
    pub total: usize,
    /// Smallest open time in the output, if any.
    pub first_open_time_ms: Option<i64>,
    /// Largest open time in the output, if any.
    pub last_open_time_ms: Option<i64>,
}

impl MergeReport {
    /// Whether the merge changed the stored series at all (appended or
    /// replaced at least one row).
    pub fn changed(&self) -> bool {
        self.appended > 0 || self.replaced > 0
    }

    /// Whether the merged series is empty.
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }
}

/// The result of a merge: the deduped, sorted rows plus their report.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MergeOutcome {
    /// Merged rows, sorted ascending by `open_time_ms`, one per open time.
    pub rows: Vec<CandleRow>,
    /// What the merge did.
    pub report: MergeReport,
}

impl MergeOutcome {
    /// Number of merged rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the merged series is empty.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The earliest row, if any.
    pub fn first(&self) -> Option<&CandleRow> {
        self.rows.first()
    }

    /// The latest row, if any.
    pub fn last(&self) -> Option<&CandleRow> {
        self.rows.last()
    }

    /// Open times of the merged rows, ascending.
    pub fn open_times(&self) -> Vec<i64> {
        self.rows.iter().map(|row| row.open_time_ms).collect()
    }

    /// Looks up a row by open time. Works on any row order.
    pub fn get(&self, open_time_ms: i64) -> Option<&CandleRow> {
        self.rows
            .iter()
            .find(|row| row.open_time_ms == open_time_ms)
    }
}

/// Merges `incoming` rows into the `existing` series.
///
/// Both inputs may be in any order and may contain duplicates and
/// malformed rows. Within the existing series the last occurrence of an
/// open time wins; within the incoming batch the same holds under
/// [`MergePolicy::NewWins`], while under [`MergePolicy::ExistingWins`]
/// the first occurrence that reaches the series is kept. Invalid rows
/// from either side are dropped and counted in the report.
///
/// The output is sorted ascending by `open_time_ms` with exactly one row
/// per open time. Empty inputs are fine and simply yield the other side
/// cleaned up the same way.
pub fn merge_candles(
    existing: &[CandleRow],
    incoming: &[CandleRow],
    policy: MergePolicy,
) -> MergeOutcome {
    let mut report = MergeReport {
        existing_count: existing.len(),
        incoming_count: incoming.len(),
        ..MergeReport::default()
    };
    let mut by_open_time: BTreeMap<i64, CandleRow> = BTreeMap::new();

    for row in existing {
        if !row.is_valid() {
            report.invalid_dropped = report.invalid_dropped.saturating_add(1);
            continue;
        }
        if by_open_time.insert(row.open_time_ms, *row).is_some() {
            report.duplicates_skipped = report.duplicates_skipped.saturating_add(1);
        }
    }

    for row in incoming {
        if !row.is_valid() {
            report.invalid_dropped = report.invalid_dropped.saturating_add(1);
            continue;
        }
        match by_open_time.get(&row.open_time_ms) {
            None => {
                by_open_time.insert(row.open_time_ms, *row);
                report.appended = report.appended.saturating_add(1);
            }
            Some(_) => match policy {
                MergePolicy::NewWins => {
                    by_open_time.insert(row.open_time_ms, *row);
                    report.replaced = report.replaced.saturating_add(1);
                }
                MergePolicy::ExistingWins => {
                    report.duplicates_skipped = report.duplicates_skipped.saturating_add(1);
                }
            },
        }
    }

    let rows: Vec<CandleRow> = by_open_time.into_values().collect();
    report.total = rows.len();
    report.first_open_time_ms = rows.first().map(|row| row.open_time_ms);
    report.last_open_time_ms = rows.last().map(|row| row.open_time_ms);
    MergeOutcome { rows, report }
}

/// Appends `incoming` rows to `existing` with the default
/// [`MergePolicy::NewWins`] policy: re-delivered candles refresh the
/// stored copy, new open times extend the series.
pub fn append_candles(existing: &[CandleRow], incoming: &[CandleRow]) -> MergeOutcome {
    merge_candles(existing, incoming, MergePolicy::NewWins)
}

/// Merges several incoming batches into `existing`, in batch order.
///
/// Equivalent to folding [`merge_candles`] over the batches, but counts in
/// the report accumulate across all batches and `existing_count` reflects
/// only the original series. An empty batch list returns the existing
/// series deduped and sorted.
pub fn merge_batches(
    existing: &[CandleRow],
    batches: &[&[CandleRow]],
    policy: MergePolicy,
) -> MergeOutcome {
    let mut outcome = merge_candles(existing, &[], policy);
    let mut report = outcome.report;
    for batch in batches {
        let step = merge_candles(&outcome.rows, *batch, policy);
        report.incoming_count = report.incoming_count.saturating_add(batch.len());
        report.appended = report.appended.saturating_add(step.report.appended);
        report.replaced = report.replaced.saturating_add(step.report.replaced);
        report.duplicates_skipped = report
            .duplicates_skipped
            .saturating_add(step.report.duplicates_skipped);
        report.invalid_dropped = report
            .invalid_dropped
            .saturating_add(step.report.invalid_dropped);
        outcome = step;
    }
    report.total = outcome.rows.len();
    report.first_open_time_ms = outcome.rows.first().map(|row| row.open_time_ms);
    report.last_open_time_ms = outcome.rows.last().map(|row| row.open_time_ms);
    outcome.report = report;
    outcome
}

/// Dedupes and sorts a single row set: one row per open time (last
/// occurrence wins), ascending by open time, invalid rows dropped.
pub fn dedupe_sorted(rows: &[CandleRow]) -> Vec<CandleRow> {
    merge_candles(rows, &[], MergePolicy::NewWins).rows
}

/// Whether `rows` is already sorted ascending by open time with no
/// duplicate open times. Empty and single-row inputs count as sorted.
pub fn is_sorted_unique(rows: &[CandleRow]) -> bool {
    rows.windows(2)
        .all(|pair| pair[0].open_time_ms < pair[1].open_time_ms)
}

/// How many rows in `rows` repeat an open time seen earlier in the slice.
/// Invalid rows are counted like any other row here; this is a raw
/// duplicate count over open times only.
pub fn count_duplicates(rows: &[CandleRow]) -> usize {
    let mut seen: Vec<i64> = Vec::with_capacity(rows.len());
    let mut duplicates = 0_usize;
    for row in rows {
        if seen.contains(&row.open_time_ms) {
            duplicates = duplicates.saturating_add(1);
        } else {
            seen.push(row.open_time_ms);
        }
    }
    duplicates
}

/// Smallest and largest open time among valid rows, or `None` when there
/// are none. Works on any row order.
pub fn open_time_range(rows: &[CandleRow]) -> Option<(i64, i64)> {
    let mut range: Option<(i64, i64)> = None;
    for row in rows.iter().filter(|row| row.is_valid()) {
        range = Some(match range {
            None => (row.open_time_ms, row.open_time_ms),
            Some((first, last)) => (first.min(row.open_time_ms), last.max(row.open_time_ms)),
        });
    }
    range
}

/// Rows from `rows` whose open time is strictly after `open_time_ms`,
/// deduped and sorted. Handy for computing what a refresh still needs to
/// fetch beyond the stored tail, or for trimming overlap before a merge.
pub fn rows_after(rows: &[CandleRow], open_time_ms: i64) -> Vec<CandleRow> {
    let kept: Vec<CandleRow> = rows
        .iter()
        .copied()
        .filter(|row| row.open_time_ms > open_time_ms)
        .collect();
    dedupe_sorted(&kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP_MS: i64 = 15 * 60 * 1_000;

    fn candle(index: i64, close: f64) -> CandleRow {
        let open_time_ms = index * STEP_MS;
        CandleRow::new(
            open_time_ms,
            open_time_ms + STEP_MS - 1,
            close,
            close + 1.0,
            close - 1.0,
            close,
            10.0,
            5,
        )
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn appends_new_rows_and_sorts_output() {
        let existing = [candle(2, 102.0), candle(0, 100.0), candle(1, 101.0)];
        let incoming = [candle(4, 104.0), candle(3, 103.0)];
        let outcome = append_candles(&existing, &incoming);
        assert_eq!(
            outcome.open_times(),
            vec![0, STEP_MS, 2 * STEP_MS, 3 * STEP_MS, 4 * STEP_MS]
        );
        assert_eq!(outcome.len(), 5);
        assert!(!outcome.is_empty());
        assert_eq!(outcome.report.appended, 2);
        assert_eq!(outcome.report.replaced, 0);
        assert_eq!(outcome.report.total, 5);
        assert_eq!(outcome.report.first_open_time_ms, Some(0));
        assert_eq!(outcome.report.last_open_time_ms, Some(4 * STEP_MS));
        assert!(outcome.report.changed());
        assert!(is_sorted_unique(&outcome.rows));
        assert_close(outcome.last().map(|row| row.close).unwrap_or(0.0), 104.0);
    }

    #[test]
    fn new_wins_replaces_overlapping_candle() {
        let existing = [candle(0, 100.0), candle(1, 101.0)];
        // Refresh re-delivers candle 1 with a fresher close, plus candle 2.
        let incoming = [candle(1, 101.5), candle(2, 102.0)];
        let outcome = append_candles(&existing, &incoming);
        assert_eq!(outcome.len(), 3);
        assert_eq!(outcome.report.appended, 1);
        assert_eq!(outcome.report.replaced, 1);
        assert_eq!(outcome.report.duplicates_skipped, 0);
        let refreshed = outcome.get(STEP_MS).copied().unwrap_or(candle(9, 0.0));
        assert_close(refreshed.close, 101.5);
    }

    #[test]
    fn existing_wins_keeps_stored_candle() {
        let existing = [candle(0, 100.0), candle(1, 101.0)];
        let incoming = [candle(1, 999.0), candle(2, 102.0)];
        let outcome = merge_candles(&existing, &incoming, MergePolicy::ExistingWins);
        assert_eq!(outcome.len(), 3);
        assert_eq!(outcome.report.appended, 1);
        assert_eq!(outcome.report.replaced, 0);
        assert_eq!(outcome.report.duplicates_skipped, 1);
        let kept = outcome.get(STEP_MS).copied().unwrap_or(candle(9, 0.0));
        assert_close(kept.close, 101.0);
    }

    #[test]
    fn duplicates_within_inputs_collapse_to_one_row() {
        let existing = [candle(0, 100.0), candle(0, 100.25), candle(1, 101.0)];
        let incoming = [candle(2, 102.0), candle(2, 102.5)];
        let outcome = append_candles(&existing, &incoming);
        assert_eq!(outcome.len(), 3);
        assert_eq!(outcome.report.duplicates_skipped, 1);
        assert_eq!(outcome.report.appended, 1);
        assert_eq!(outcome.report.replaced, 1);
        // Last occurrence wins on both sides.
        assert_close(outcome.first().map(|row| row.close).unwrap_or(0.0), 100.25);
        assert_close(outcome.last().map(|row| row.close).unwrap_or(0.0), 102.5);
        assert_eq!(count_duplicates(&existing), 1);
        assert_eq!(count_duplicates(&outcome.rows), 0);
    }

    #[test]
    fn invalid_rows_are_dropped_and_counted() {
        let mut nan_row = candle(1, 101.0);
        nan_row.close = f64::NAN;
        let mut inverted = candle(2, 102.0);
        inverted.high = inverted.low - 1.0;
        let mut negative_time = candle(3, 103.0);
        negative_time.open_time_ms = -STEP_MS;
        let existing = [candle(0, 100.0), nan_row];
        let incoming = [inverted, negative_time, candle(4, 104.0)];
        let outcome = append_candles(&existing, &incoming);
        assert_eq!(outcome.open_times(), vec![0, 4 * STEP_MS]);
        assert_eq!(outcome.report.invalid_dropped, 3);
        assert_eq!(outcome.report.appended, 1);
        assert!(!nan_row.is_valid());
        assert!(candle(0, 100.0).is_valid());
    }

    #[test]
    fn empty_inputs_are_safe() {
        let outcome = append_candles(&[], &[]);
        assert!(outcome.is_empty());
        assert_eq!(outcome.report.total, 0);
        assert_eq!(outcome.report.first_open_time_ms, None);
        assert!(!outcome.report.changed());
        assert!(outcome.report.is_empty());
        assert_eq!(outcome.first(), None);
        assert_eq!(outcome.get(0), None);
        assert_eq!(open_time_range(&[]), None);
        assert!(dedupe_sorted(&[]).is_empty());
        assert!(is_sorted_unique(&[]));

        let only_incoming = append_candles(&[], &[candle(1, 101.0), candle(0, 100.0)]);
        assert_eq!(only_incoming.open_times(), vec![0, STEP_MS]);
        assert_eq!(only_incoming.report.appended, 2);
    }

    #[test]
    fn merge_batches_accumulates_report() {
        let existing = [candle(0, 100.0)];
        let batch_a = [candle(1, 101.0), candle(2, 102.0)];
        let batch_b = [candle(2, 102.5), candle(3, 103.0)];
        let outcome = merge_batches(&existing, &[&batch_a, &batch_b], MergePolicy::NewWins);
        assert_eq!(outcome.len(), 4);
        assert_eq!(outcome.report.existing_count, 1);
        assert_eq!(outcome.report.incoming_count, 4);
        assert_eq!(outcome.report.appended, 3);
        assert_eq!(outcome.report.replaced, 1);
        assert_eq!(outcome.report.total, 4);
        assert_close(
            outcome.get(2 * STEP_MS).map(|row| row.close).unwrap_or(0.0),
            102.5,
        );
    }

    #[test]
    fn helpers_report_range_and_tail() {
        let rows = [candle(3, 103.0), candle(1, 101.0), candle(3, 103.5)];
        assert_eq!(open_time_range(&rows), Some((STEP_MS, 3 * STEP_MS)));
        assert!(!is_sorted_unique(&rows));
        let deduped = dedupe_sorted(&rows);
        assert_eq!(deduped.len(), 2);
        assert!(is_sorted_unique(&deduped));
        let tail = rows_after(&rows, STEP_MS);
        assert_eq!(tail.len(), 1);
        assert_close(tail.first().map(|row| row.close).unwrap_or(0.0), 103.5);
        assert_eq!(candle(0, 100.0).duration_ms(), STEP_MS - 1);
    }
}
