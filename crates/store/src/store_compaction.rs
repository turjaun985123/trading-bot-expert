//! Compaction planning for stored candle rows.
//!
//! This module is pure logic: it takes rows already held in memory, drops
//! invalid rows, removes duplicates, sorts the survivors, and reports exact
//! counts for every decision. It performs no network or file I/O, holds no
//! credentials, and never panics on empty or malformed input.
//!
//! The identity of a candle is `(symbol, interval_ms, open_time_ms)`. For
//! the first strategy that is `BTCUSDT` on a 15-minute interval
//! (`interval_ms == 900_000`), but the logic is symbol- and
//! interval-agnostic so later markets reuse it unchanged.

use std::collections::{BTreeMap, BTreeSet};

/// How to choose the surviving row when several valid rows share a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DedupePolicy {
    /// Keep the earliest occurrence in the input.
    KeepFirst,
    /// Keep the latest occurrence; later corrections win. This is the
    /// default because a re-fetched candle supersedes an earlier copy.
    #[default]
    KeepLast,
    /// Keep the row with the greatest volume; ties keep the latest row.
    KeepHighestVolume,
}

/// Why a row was dropped as invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidReason {
    /// Symbol was empty or only whitespace.
    EmptySymbol,
    /// Symbol contained whitespace, a comma, or a control character.
    InvalidSymbol,
    /// Interval was zero or negative.
    InvalidInterval,
    /// Open time was negative.
    InvalidOpenTime,
    /// Close time did not match `open + interval - 1` under strict checks.
    InvalidCloseTime,
    /// Close time was before the open time.
    CloseBeforeOpen,
    /// Open time was not aligned to the interval boundary.
    MisalignedOpenTime,
    /// At least one price was NaN or infinite.
    NonFinitePrice,
    /// At least one price was zero or negative.
    NonPositivePrice,
    /// High was below low.
    HighBelowLow,
    /// High was below the open or the close.
    HighBelowOpenOrClose,
    /// Low was above the open or the close.
    LowAboveOpenOrClose,
    /// Volume was NaN or infinite.
    NonFiniteVolume,
    /// Volume was negative.
    NegativeVolume,
}

impl InvalidReason {
    /// Stable machine-readable label for logs and reports.
    pub fn label(self) -> &'static str {
        match self {
            Self::EmptySymbol => "empty_symbol",
            Self::InvalidSymbol => "invalid_symbol",
            Self::InvalidInterval => "invalid_interval",
            Self::InvalidOpenTime => "invalid_open_time",
            Self::InvalidCloseTime => "invalid_close_time",
            Self::CloseBeforeOpen => "close_before_open",
            Self::MisalignedOpenTime => "misaligned_open_time",
            Self::NonFinitePrice => "non_finite_price",
            Self::NonPositivePrice => "non_positive_price",
            Self::HighBelowLow => "high_below_low",
            Self::HighBelowOpenOrClose => "high_below_open_or_close",
            Self::LowAboveOpenOrClose => "low_above_open_or_close",
            Self::NonFiniteVolume => "non_finite_volume",
            Self::NegativeVolume => "negative_volume",
        }
    }
}

/// One stored candle row, as held by the store before compaction.
#[derive(Debug, Clone, PartialEq)]
pub struct CandleRow {
    /// Trading symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Candle interval in milliseconds, for example `900_000` for 15m.
    pub interval_ms: i64,
    /// Candle open time in milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Candle close time in milliseconds since the Unix epoch.
    pub close_time_ms: i64,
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
    /// Deduplication and sort key: `(symbol, interval_ms, open_time_ms)`.
    pub fn key(&self) -> (String, i64, i64) {
        (self.symbol.clone(), self.interval_ms, self.open_time_ms)
    }

    /// Rough in-memory size estimate used only for savings reporting.
    pub fn estimated_bytes(&self) -> usize {
        // Eight 8-byte numeric fields plus the symbol bytes.
        64_usize.saturating_add(self.symbol.len())
    }
}

/// Knobs controlling one compaction pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactionOptions {
    /// Which duplicate survives.
    pub dedupe_policy: DedupePolicy,
    /// Require `open_time_ms` to sit on an interval boundary.
    pub require_alignment: bool,
    /// Require `close_time_ms == open_time_ms + interval_ms - 1`.
    pub strict_close_time: bool,
    /// Trim the symbol and uppercase it before keying and output.
    pub normalize_symbol: bool,
    /// Optional cap on kept rows; the latest rows survive truncation.
    pub max_rows: Option<usize>,
}

impl Default for CompactionOptions {
    fn default() -> Self {
        Self {
            dedupe_policy: DedupePolicy::KeepLast,
            require_alignment: true,
            strict_close_time: false,
            normalize_symbol: true,
            max_rows: None,
        }
    }
}

/// A row dropped as invalid, with its original position for auditing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedRow {
    /// Index of the row in the input slice.
    pub index: usize,
    /// Symbol as supplied, before any normalization.
    pub symbol: String,
    /// Open time as supplied.
    pub open_time_ms: i64,
    /// Why the row was dropped.
    pub reason: InvalidReason,
}

/// Invalid-row counts grouped into coarse categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InvalidCounts {
    /// Empty or malformed symbols.
    pub bad_symbol: usize,
    /// Bad interval, open time, close time, or alignment.
    pub bad_time: usize,
    /// Non-finite or non-positive prices.
    pub bad_price: usize,
    /// Internally inconsistent OHLC relationships.
    pub bad_ohlc: usize,
    /// Non-finite or negative volume.
    pub bad_volume: usize,
}

impl InvalidCounts {
    /// Total invalid rows across all categories.
    pub fn total(&self) -> usize {
        self.bad_symbol
            .saturating_add(self.bad_time)
            .saturating_add(self.bad_price)
            .saturating_add(self.bad_ohlc)
            .saturating_add(self.bad_volume)
    }

    /// Record one dropped row in its category.
    pub fn record(&mut self, reason: InvalidReason) {
        match reason {
            InvalidReason::EmptySymbol | InvalidReason::InvalidSymbol => {
                self.bad_symbol = self.bad_symbol.saturating_add(1);
            }
            InvalidReason::InvalidInterval
            | InvalidReason::InvalidOpenTime
            | InvalidReason::InvalidCloseTime
            | InvalidReason::CloseBeforeOpen
            | InvalidReason::MisalignedOpenTime => {
                self.bad_time = self.bad_time.saturating_add(1);
            }
            InvalidReason::NonFinitePrice | InvalidReason::NonPositivePrice => {
                self.bad_price = self.bad_price.saturating_add(1);
            }
            InvalidReason::HighBelowLow
            | InvalidReason::HighBelowOpenOrClose
            | InvalidReason::LowAboveOpenOrClose => {
                self.bad_ohlc = self.bad_ohlc.saturating_add(1);
            }
            InvalidReason::NonFiniteVolume | InvalidReason::NegativeVolume => {
                self.bad_volume = self.bad_volume.saturating_add(1);
            }
        }
    }
}

/// Exact counts describing one compaction pass.
///
/// Invariant: `input_count == kept_count + duplicates_removed
/// + invalid_dropped + truncated_count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompactionReport {
    /// Rows supplied to the pass.
    pub input_count: usize,
    /// Rows that passed validation.
    pub valid_count: usize,
    /// Rows in the compacted output.
    pub kept_count: usize,
    /// Valid rows removed as duplicates.
    pub duplicates_removed: usize,
    /// Rows dropped as invalid.
    pub invalid_dropped: usize,
    /// Kept rows removed by the `max_rows` cap.
    pub truncated_count: usize,
    /// Whether the input was already in key order.
    pub input_was_sorted: bool,
    /// Earliest kept open time, if any row was kept.
    pub first_open_time_ms: Option<i64>,
    /// Latest kept open time, if any row was kept.
    pub last_open_time_ms: Option<i64>,
    /// Estimated bytes of the input rows.
    pub estimated_input_bytes: usize,
    /// Estimated bytes of the kept rows.
    pub estimated_output_bytes: usize,
    /// Estimated bytes saved, never negative.
    pub estimated_bytes_saved: usize,
}

impl CompactionReport {
    /// Whether the counts satisfy the documented invariant.
    pub fn is_consistent(&self) -> bool {
        let accounted = self
            .kept_count
            .saturating_add(self.duplicates_removed)
            .saturating_add(self.invalid_dropped)
            .saturating_add(self.truncated_count);
        accounted == self.input_count
            && self.valid_count
                == self
                    .kept_count
                    .saturating_add(self.duplicates_removed)
                    .saturating_add(self.truncated_count)
    }
}

/// The result of a compaction pass: sorted survivors plus the audit trail.
#[derive(Debug, Clone, PartialEq)]
pub struct CompactionPlan {
    /// Surviving rows, sorted by `(symbol, interval_ms, open_time_ms)`.
    pub rows: Vec<CandleRow>,
    /// Invalid rows that were dropped, in input order.
    pub dropped: Vec<DroppedRow>,
    /// Input indices of valid rows removed as duplicates, ascending.
    pub duplicate_indices: Vec<usize>,
    /// Invalid rows grouped by category.
    pub invalid_counts: InvalidCounts,
    /// Exact counts for the pass.
    pub report: CompactionReport,
}

impl CompactionPlan {
    /// Number of surviving rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether no row survived.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// One-line human-readable summary of the pass.
    pub fn summary_line(&self) -> String {
        let input = self.report.input_count;
        let kept = self.report.kept_count;
        let duplicates = self.report.duplicates_removed;
        let invalid = self.report.invalid_dropped;
        let truncated = self.report.truncated_count;
        format!(
            "compaction: input={input} kept={kept} duplicates={duplicates} \
             invalid={invalid} truncated={truncated}"
        )
    }
}

/// Validate one row under the given options.
///
/// Checks run in a fixed order (symbol, time, price, OHLC shape, volume)
/// so the reported reason is deterministic for rows with several defects.
pub fn validate_row(row: &CandleRow, options: &CompactionOptions) -> Result<(), InvalidReason> {
    let symbol = row.symbol.trim();
    if symbol.is_empty() {
        return Err(InvalidReason::EmptySymbol);
    }
    if symbol
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == ',')
    {
        return Err(InvalidReason::InvalidSymbol);
    }
    if row.interval_ms <= 0 {
        return Err(InvalidReason::InvalidInterval);
    }
    if row.open_time_ms < 0 {
        return Err(InvalidReason::InvalidOpenTime);
    }
    if row.close_time_ms < row.open_time_ms {
        return Err(InvalidReason::CloseBeforeOpen);
    }
    if options.strict_close_time {
        let expected = row
            .open_time_ms
            .saturating_add(row.interval_ms)
            .saturating_sub(1);
        if row.close_time_ms != expected {
            return Err(InvalidReason::InvalidCloseTime);
        }
    }
    if options.require_alignment && row.open_time_ms % row.interval_ms != 0 {
        return Err(InvalidReason::MisalignedOpenTime);
    }
    let prices = [row.open, row.high, row.low, row.close];
    if prices.iter().any(|price| !price.is_finite()) {
        return Err(InvalidReason::NonFinitePrice);
    }
    if prices.iter().any(|price| *price <= 0.0) {
        return Err(InvalidReason::NonPositivePrice);
    }
    if row.high < row.low {
        return Err(InvalidReason::HighBelowLow);
    }
    if row.high < row.open || row.high < row.close {
        return Err(InvalidReason::HighBelowOpenOrClose);
    }
    if row.low > row.open || row.low > row.close {
        return Err(InvalidReason::LowAboveOpenOrClose);
    }
    if !row.volume.is_finite() {
        return Err(InvalidReason::NonFiniteVolume);
    }
    if row.volume < 0.0 {
        return Err(InvalidReason::NegativeVolume);
    }
    Ok(())
}

/// Whether rows are already in non-decreasing key order.
pub fn is_sorted_rows(rows: &[CandleRow]) -> bool {
    rows.windows(2).all(|pair| pair[0].key() <= pair[1].key())
}

/// Number of rows whose key already appeared earlier in the slice.
///
/// This counts duplicates without validating; use [`compact`] for the
/// full validated pass.
pub fn count_duplicate_keys(rows: &[CandleRow]) -> usize {
    let mut seen: BTreeSet<(String, i64, i64)> = BTreeSet::new();
    let mut duplicates = 0_usize;
    for row in rows {
        if !seen.insert(row.key()) {
            duplicates = duplicates.saturating_add(1);
        }
    }
    duplicates
}

/// Compact with default options: keep-last dedupe, aligned open times,
/// uppercase symbol normalization, and no row cap.
pub fn compact(rows: &[CandleRow]) -> CompactionPlan {
    compact_with_options(rows, &CompactionOptions::default())
}

/// Compact rows under explicit options.
///
/// Invalid rows are dropped and recorded, duplicates are resolved by the
/// configured policy, survivors are sorted by key, and an optional
/// `max_rows` cap keeps the latest survivors. Empty input yields an
/// empty plan with a zeroed, consistent report.
pub fn compact_with_options(rows: &[CandleRow], options: &CompactionOptions) -> CompactionPlan {
    let input_was_sorted = is_sorted_rows(rows);
    let estimated_input_bytes = rows.iter().fold(0_usize, |total, row| {
        total.saturating_add(row.estimated_bytes())
    });

    let mut dropped: Vec<DroppedRow> = Vec::new();
    let mut invalid_counts = InvalidCounts::default();
    // Valid rows paired with their original index, in input order.
    let mut valid: Vec<(usize, CandleRow)> = Vec::new();

    for (index, row) in rows.iter().enumerate() {
        match validate_row(row, options) {
            Ok(()) => {
                let mut kept_row = row.clone();
                if options.normalize_symbol {
                    kept_row.symbol = row.symbol.trim().to_ascii_uppercase();
                } else {
                    kept_row.symbol = row.symbol.trim().to_string();
                }
                valid.push((index, kept_row));
            }
            Err(reason) => {
                invalid_counts.record(reason);
                dropped.push(DroppedRow {
                    index,
                    symbol: row.symbol.clone(),
                    open_time_ms: row.open_time_ms,
                    reason,
                });
            }
        }
    }

    // Choose one winner per key according to the dedupe policy. The map
    // value is the position of the current winner inside `valid`.
    let mut winner_by_key: BTreeMap<(String, i64, i64), usize> = BTreeMap::new();
    for (position, entry) in valid.iter().enumerate() {
        let key = entry.1.key();
        match winner_by_key.get(&key) {
            None => {
                winner_by_key.insert(key, position);
            }
            Some(&current) => {
                let replace = match options.dedupe_policy {
                    DedupePolicy::KeepFirst => false,
                    DedupePolicy::KeepLast => true,
                    DedupePolicy::KeepHighestVolume => entry.1.volume >= valid[current].1.volume,
                };
                if replace {
                    winner_by_key.insert(key, position);
                }
            }
        }
    }

    let winner_positions: BTreeSet<usize> = winner_by_key.values().copied().collect();
    let mut duplicate_indices: Vec<usize> = Vec::new();
    let mut survivors: Vec<CandleRow> = Vec::new();
    for (position, entry) in valid.iter().enumerate() {
        if winner_positions.contains(&position) {
            survivors.push(entry.1.clone());
        } else {
            duplicate_indices.push(entry.0);
        }
    }
    duplicate_indices.sort_unstable();
    survivors.sort_by(|a, b| a.key().cmp(&b.key()));

    let mut truncated_count = 0_usize;
    if let Some(max_rows) = options.max_rows {
        if survivors.len() > max_rows {
            truncated_count = survivors.len().saturating_sub(max_rows);
            survivors = survivors.split_off(truncated_count);
        }
    }

    let estimated_output_bytes = survivors.iter().fold(0_usize, |total, row| {
        total.saturating_add(row.estimated_bytes())
    });
    let report = CompactionReport {
        input_count: rows.len(),
        valid_count: valid.len(),
        kept_count: survivors.len(),
        duplicates_removed: duplicate_indices.len(),
        invalid_dropped: dropped.len(),
        truncated_count,
        input_was_sorted,
        first_open_time_ms: survivors.first().map(|row| row.open_time_ms),
        last_open_time_ms: survivors.last().map(|row| row.open_time_ms),
        estimated_input_bytes,
        estimated_output_bytes,
        estimated_bytes_saved: estimated_input_bytes.saturating_sub(estimated_output_bytes),
    };

    CompactionPlan {
        rows: survivors,
        dropped,
        duplicate_indices,
        invalid_counts,
        report,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERVAL_15M: i64 = 900_000;

    fn row(open_time_ms: i64, close: f64) -> CandleRow {
        CandleRow {
            symbol: "BTCUSDT".to_string(),
            interval_ms: INTERVAL_15M,
            open_time_ms,
            close_time_ms: open_time_ms.saturating_add(INTERVAL_15M).saturating_sub(1),
            open: close,
            high: close + 10.0,
            low: close - 10.0,
            close,
            volume: 5.0,
        }
    }

    #[test]
    fn empty_input_yields_empty_consistent_plan() {
        let plan = compact(&[]);
        assert!(plan.is_empty());
        assert_eq!(plan.len(), 0);
        assert_eq!(plan.report.input_count, 0);
        assert_eq!(plan.report.first_open_time_ms, None);
        assert!(plan.report.is_consistent());
        assert!(plan.summary_line().contains("kept=0"));
    }

    #[test]
    fn sorts_survivors_and_keeps_last_duplicate_by_default() {
        let rows = vec![
            row(INTERVAL_15M * 2, 300.0),
            row(0, 100.0),
            row(INTERVAL_15M, 200.0),
            row(INTERVAL_15M, 210.0),
        ];
        let plan = compact(&rows);
        assert_eq!(plan.len(), 3);
        assert!(!plan.report.input_was_sorted);
        assert!(is_sorted_rows(&plan.rows));
        assert_eq!(plan.report.duplicates_removed, 1);
        assert_eq!(plan.duplicate_indices, vec![2]);
        assert!((plan.rows[1].close - 210.0).abs() < 1e-9);
        assert_eq!(plan.report.first_open_time_ms, Some(0));
        assert_eq!(plan.report.last_open_time_ms, Some(INTERVAL_15M * 2));
        assert!(plan.report.is_consistent());
    }

    #[test]
    fn keep_first_and_highest_volume_policies_differ() {
        let mut low_volume = row(0, 100.0);
        low_volume.volume = 1.0;
        let mut high_volume = row(0, 101.0);
        high_volume.volume = 9.0;
        let rows = vec![low_volume, high_volume];

        let first = compact_with_options(
            &rows,
            &CompactionOptions {
                dedupe_policy: DedupePolicy::KeepFirst,
                ..CompactionOptions::default()
            },
        );
        assert!((first.rows[0].close - 100.0).abs() < 1e-9);
        assert_eq!(first.duplicate_indices, vec![1]);

        let loudest = compact_with_options(
            &rows,
            &CompactionOptions {
                dedupe_policy: DedupePolicy::KeepHighestVolume,
                ..CompactionOptions::default()
            },
        );
        assert!((loudest.rows[0].close - 101.0).abs() < 1e-9);
        assert_eq!(loudest.duplicate_indices, vec![0]);
    }

    #[test]
    fn invalid_rows_are_dropped_with_reasons_and_counts() {
        let mut bad_symbol = row(0, 100.0);
        bad_symbol.symbol = "  ".to_string();
        let mut bad_ohlc = row(INTERVAL_15M, 100.0);
        bad_ohlc.high = 50.0;
        bad_ohlc.low = 60.0;
        let mut bad_volume = row(INTERVAL_15M * 2, 100.0);
        bad_volume.volume = -1.0;
        let rows = vec![
            bad_symbol,
            bad_ohlc,
            bad_volume,
            row(INTERVAL_15M * 3, 100.0),
        ];

        let plan = compact(&rows);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan.report.invalid_dropped, 3);
        assert_eq!(plan.dropped[0].reason, InvalidReason::EmptySymbol);
        assert_eq!(plan.dropped[1].reason, InvalidReason::HighBelowLow);
        assert_eq!(plan.dropped[2].reason, InvalidReason::NegativeVolume);
        assert_eq!(plan.invalid_counts.bad_symbol, 1);
        assert_eq!(plan.invalid_counts.bad_ohlc, 1);
        assert_eq!(plan.invalid_counts.bad_volume, 1);
        assert_eq!(plan.invalid_counts.total(), 3);
        assert_eq!(plan.dropped[0].reason.label(), "empty_symbol");
        assert!(plan.report.is_consistent());
    }

    #[test]
    fn nan_and_infinite_prices_do_not_panic() {
        let mut nan_row = row(0, 100.0);
        nan_row.close = f64::NAN;
        let mut inf_row = row(INTERVAL_15M, 100.0);
        inf_row.volume = f64::INFINITY;
        let plan = compact(&[nan_row, inf_row]);
        assert!(plan.is_empty());
        assert_eq!(plan.dropped[0].reason, InvalidReason::NonFinitePrice);
        assert_eq!(plan.dropped[1].reason, InvalidReason::NonFiniteVolume);
        assert!(plan.report.is_consistent());
    }

    #[test]
    fn alignment_and_strict_close_time_are_enforced_on_request() {
        let misaligned = row(123, 100.0);
        let plan = compact(&[misaligned]);
        assert_eq!(plan.dropped[0].reason, InvalidReason::MisalignedOpenTime);
        assert_eq!(plan.invalid_counts.bad_time, 1);

        let mut wrong_close = row(0, 100.0);
        wrong_close.close_time_ms = INTERVAL_15M;
        let relaxed = compact(&[wrong_close.clone()]);
        assert_eq!(relaxed.len(), 1);
        let strict = compact_with_options(
            &[wrong_close],
            &CompactionOptions {
                strict_close_time: true,
                ..CompactionOptions::default()
            },
        );
        assert_eq!(strict.dropped[0].reason, InvalidReason::InvalidCloseTime);
    }

    #[test]
    fn symbol_normalization_merges_case_variants() {
        let mut lower = row(0, 100.0);
        lower.symbol = " btcusdt ".to_string();
        let plan = compact(&[lower, row(0, 101.0)]);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan.rows[0].symbol, "BTCUSDT");
        assert!((plan.rows[0].close - 101.0).abs() < 1e-9);
        assert_eq!(count_duplicate_keys(&plan.rows), 0);
    }

    #[test]
    fn max_rows_keeps_latest_and_reports_truncation() {
        let rows = vec![
            row(0, 100.0),
            row(INTERVAL_15M, 101.0),
            row(INTERVAL_15M * 2, 102.0),
        ];
        let plan = compact_with_options(
            &rows,
            &CompactionOptions {
                max_rows: Some(2),
                ..CompactionOptions::default()
            },
        );
        assert_eq!(plan.len(), 2);
        assert_eq!(plan.report.truncated_count, 1);
        assert_eq!(plan.report.first_open_time_ms, Some(INTERVAL_15M));
        assert!(plan.report.is_consistent());

        let zero = compact_with_options(
            &rows,
            &CompactionOptions {
                max_rows: Some(0),
                ..CompactionOptions::default()
            },
        );
        assert!(zero.is_empty());
        assert_eq!(zero.report.truncated_count, 3);
        assert!(zero.report.is_consistent());
    }

    #[test]
    fn already_sorted_input_is_detected() {
        let rows = vec![row(0, 100.0), row(INTERVAL_15M, 101.0)];
        assert!(is_sorted_rows(&rows));
        let plan = compact(&rows);
        assert!(plan.report.input_was_sorted);
        assert_eq!(plan.report.duplicates_removed, 0);
        assert_eq!(plan.report.estimated_bytes_saved, 0);
        assert!(plan.report.estimated_input_bytes > 0);
    }
}
