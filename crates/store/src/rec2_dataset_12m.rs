//! Constants describing the Step 5 twelve-month recorded dataset.
//!
//! The dataset is BTCUSDT 15-minute candles covering the twelve UTC
//! calendar months from 2025-12 through 2026-11 inclusive, sourced from the
//! Binance public archive and checksum-verified by the coordinator before
//! use. That span is 365 days (2026 is not a leap year, so February 2026
//! has 28 days), which at 96 fifteen-minute candles per day is exactly
//! 35,040 candles with no gaps and no duplicates.
//!
//! This module is pure description: it performs no file I/O, fetches
//! nothing, and validates no prices. Matching these constants shows a file
//! has the expected shape (count and period bounds) only; it does not prove
//! every interval is present exactly once, and it says nothing about
//! strategy performance. Execution remains Binance Spot testnet-only.

/// Trading pair recorded in the dataset.
pub const DATASET_SYMBOL: &str = "BTCUSDT";

/// Candle interval label as used by the archive file names.
pub const DATASET_INTERVAL_LABEL: &str = "15m";

/// Milliseconds in one fifteen-minute candle interval.
pub const INTERVAL_MS: i64 = 900_000;

/// Milliseconds in one UTC day (leap seconds are not modelled).
pub const MS_PER_DAY: i64 = 86_400_000;

/// Fifteen-minute candles in one full UTC day.
pub const CANDLES_PER_DAY: usize = 96;

/// Number of UTC calendar months in the dataset.
pub const DATASET_MONTH_COUNT: usize = 12;

/// Number of UTC days in the dataset: 2025-12-01 through 2026-11-30.
pub const DATASET_DAY_COUNT: u32 = 365;

/// Total candles in a complete dataset: `365 * 96 = 35_040`.
pub const DATASET_CANDLE_COUNT: usize = 35_040;

/// `YYYY-MM` label of the first month in the dataset.
pub const DATASET_FIRST_MONTH_LABEL: &str = "2025-12";

/// `YYYY-MM` label of the last month in the dataset.
pub const DATASET_LAST_MONTH_LABEL: &str = "2026-11";

/// Inclusive first calendar day of the dataset, `YYYY-MM-DD` in UTC.
pub const DATASET_FIRST_DAY_LABEL: &str = "2025-12-01";

/// Inclusive last calendar day of the dataset, `YYYY-MM-DD` in UTC.
pub const DATASET_LAST_DAY_LABEL: &str = "2026-11-30";

/// Open time of the first candle: 2025-12-01T00:00:00Z in Unix ms.
pub const DATASET_FIRST_OPEN_TIME_MS: i64 = 1_764_547_200_000;

/// Open time of the last candle: 2026-11-30T23:45:00Z in Unix ms.
pub const DATASET_LAST_OPEN_TIME_MS: i64 = 1_796_082_300_000;

/// End of the dataset, exclusive: 2026-12-01T00:00:00Z in Unix ms.
///
/// A candle belongs to the dataset iff its open time `t` satisfies
/// `DATASET_FIRST_OPEN_TIME_MS <= t < DATASET_END_MS_EXCLUSIVE` and `t` is
/// aligned to a fifteen-minute boundary.
pub const DATASET_END_MS_EXCLUSIVE: i64 = 1_796_083_200_000;

/// One expected UTC calendar month of the twelve-month dataset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MonthSpec {
    /// Gregorian year, e.g. `2025` for December 2025.
    pub year: i32,
    /// Calendar month, `1..=12`.
    pub month: u32,
    /// Stable `YYYY-MM` label, matching the archive month naming.
    pub label: &'static str,
    /// Days in this month under Gregorian rules (February 2026: 28).
    pub days: u32,
    /// Candles in a complete month: `days * 96`.
    pub candle_count: usize,
    /// Unix ms at 00:00 UTC on the first day of this month.
    pub start_ms: i64,
}

impl MonthSpec {
    /// Build a spec, deriving `candle_count` from `days`.
    pub const fn new(year: i32, month: u32, label: &'static str, days: u32, start_ms: i64) -> Self {
        Self {
            year,
            month,
            label,
            days,
            candle_count: days as usize * CANDLES_PER_DAY,
            start_ms,
        }
    }

    /// Start of the following month, exclusive end of this one, in Unix ms.
    pub const fn end_ms_exclusive(&self) -> i64 {
        self.start_ms + self.days as i64 * MS_PER_DAY
    }

    /// Whether `open_time_ms` falls inside this UTC month.
    pub const fn contains_ms(&self, open_time_ms: i64) -> bool {
        open_time_ms >= self.start_ms && open_time_ms < self.end_ms_exclusive()
    }
}

/// The twelve expected months, in chronological order.
///
/// Start times are 00:00 UTC on the first of each month. Consecutive
/// entries are contiguous: each month starts exactly where the previous
/// one ends, and the last month ends at [`DATASET_END_MS_EXCLUSIVE`].
pub const EXPECTED_MONTHS: [MonthSpec; DATASET_MONTH_COUNT] = [
    MonthSpec::new(2025, 12, "2025-12", 31, 1_764_547_200_000),
    MonthSpec::new(2026, 1, "2026-01", 31, 1_767_225_600_000),
    MonthSpec::new(2026, 2, "2026-02", 28, 1_769_904_000_000),
    MonthSpec::new(2026, 3, "2026-03", 31, 1_772_323_200_000),
    MonthSpec::new(2026, 4, "2026-04", 30, 1_775_001_600_000),
    MonthSpec::new(2026, 5, "2026-05", 31, 1_777_593_600_000),
    MonthSpec::new(2026, 6, "2026-06", 30, 1_780_272_000_000),
    MonthSpec::new(2026, 7, "2026-07", 31, 1_782_864_000_000),
    MonthSpec::new(2026, 8, "2026-08", 31, 1_785_542_400_000),
    MonthSpec::new(2026, 9, "2026-09", 30, 1_788_220_800_000),
    MonthSpec::new(2026, 10, "2026-10", 31, 1_790_812_800_000),
    MonthSpec::new(2026, 11, "2026-11", 30, 1_793_491_200_000),
];

/// The twelve expected `YYYY-MM` labels, in chronological order.
pub const EXPECTED_MONTH_LABELS: [&str; DATASET_MONTH_COUNT] = [
    "2025-12", "2026-01", "2026-02", "2026-03", "2026-04", "2026-05", "2026-06", "2026-07",
    "2026-08", "2026-09", "2026-10", "2026-11",
];

/// Period bounds of the whole dataset, gathered in one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatasetBounds {
    /// Open time of the first candle, Unix ms.
    pub first_open_time_ms: i64,
    /// Open time of the last candle, Unix ms.
    pub last_open_time_ms: i64,
    /// End of the period, exclusive, Unix ms (start of 2026-12).
    pub end_ms_exclusive: i64,
    /// Candles in a complete dataset.
    pub candle_count: usize,
}

/// The dataset bounds as a single constant value.
pub const DATASET_BOUNDS: DatasetBounds = DatasetBounds {
    first_open_time_ms: DATASET_FIRST_OPEN_TIME_MS,
    last_open_time_ms: DATASET_LAST_OPEN_TIME_MS,
    end_ms_exclusive: DATASET_END_MS_EXCLUSIVE,
    candle_count: DATASET_CANDLE_COUNT,
};

/// Sum of the per-month candle counts; equals [`DATASET_CANDLE_COUNT`].
pub fn total_expected_candles() -> usize {
    EXPECTED_MONTHS.iter().map(|m| m.candle_count).sum()
}

/// Sum of the per-month day counts; equals [`DATASET_DAY_COUNT`].
pub fn total_expected_days() -> u32 {
    EXPECTED_MONTHS.iter().map(|m| m.days).sum()
}

/// Look up an expected month by its `YYYY-MM` label.
pub fn month_by_label(label: &str) -> Option<&'static MonthSpec> {
    EXPECTED_MONTHS.iter().find(|m| m.label == label)
}

/// The expected month containing `open_time_ms`, if it is in the dataset.
pub fn month_containing_ms(open_time_ms: i64) -> Option<&'static MonthSpec> {
    EXPECTED_MONTHS.iter().find(|m| m.contains_ms(open_time_ms))
}

/// Index of the first candle of the month with `label` in the full series.
///
/// Returns `None` when `label` is not one of the twelve expected months.
/// For example December 2025 starts at index 0 and November 2026 starts at
/// `35_040 - 2_880 = 32_160`.
pub fn month_start_candle_index(label: &str) -> Option<usize> {
    let mut offset = 0usize;
    for month in EXPECTED_MONTHS.iter() {
        if month.label == label {
            return Some(offset);
        }
        offset += month.candle_count;
    }
    None
}

/// Whether `open_time_ms` is an expected candle open time in the dataset:
/// inside the period bounds and aligned to a fifteen-minute boundary.
pub fn is_expected_open_time_ms(open_time_ms: i64) -> bool {
    open_time_ms >= DATASET_FIRST_OPEN_TIME_MS
        && open_time_ms < DATASET_END_MS_EXCLUSIVE
        && (open_time_ms - DATASET_FIRST_OPEN_TIME_MS).rem_euclid(INTERVAL_MS) == 0
}

/// Expected open time of the candle at `index` (`0..35_040`), if in range.
pub fn expected_open_time_ms(index: usize) -> Option<i64> {
    if index < DATASET_CANDLE_COUNT {
        Some(DATASET_FIRST_OPEN_TIME_MS + index as i64 * INTERVAL_MS)
    } else {
        None
    }
}

/// Index of the candle opening at `open_time_ms`, if it is expected.
///
/// Inverse of [`expected_open_time_ms`]; `None` for times outside the
/// period or not aligned to a fifteen-minute boundary.
pub fn candle_index_of_open_time_ms(open_time_ms: i64) -> Option<usize> {
    if is_expected_open_time_ms(open_time_ms) {
        Some(((open_time_ms - DATASET_FIRST_OPEN_TIME_MS) / INTERVAL_MS) as usize)
    } else {
        None
    }
}

/// One way a candidate dataset's shape differs from the expected shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatasetShapeIssue {
    /// Candle count differs from [`DATASET_CANDLE_COUNT`].
    WrongCandleCount {
        /// Expected count, always 35,040.
        expected: usize,
        /// Count reported by the candidate dataset.
        actual: usize,
    },
    /// No first candle was reported, but the dataset is non-empty.
    MissingFirstOpenTime,
    /// First candle opens at a time other than the period start.
    UnexpectedFirstOpenTime {
        /// Expected first open time, Unix ms.
        expected_ms: i64,
        /// Reported first open time, Unix ms.
        actual_ms: i64,
    },
    /// No last candle was reported, but the dataset is non-empty.
    MissingLastOpenTime,
    /// Last candle opens at a time other than the final interval.
    UnexpectedLastOpenTime {
        /// Expected last open time, Unix ms.
        expected_ms: i64,
        /// Reported last open time, Unix ms.
        actual_ms: i64,
    },
}

/// Check a candidate dataset's count and period bounds against the spec.
///
/// An empty result means the shape matches. This is a shape check only:
/// a matching count and bounds do not prove there are no interior gaps or
/// duplicates, which need a separate continuity audit.
pub fn validate_dataset_shape(
    candle_count: usize,
    first_open_time_ms: Option<i64>,
    last_open_time_ms: Option<i64>,
) -> Vec<DatasetShapeIssue> {
    let mut issues = Vec::new();
    if candle_count != DATASET_CANDLE_COUNT {
        issues.push(DatasetShapeIssue::WrongCandleCount {
            expected: DATASET_CANDLE_COUNT,
            actual: candle_count,
        });
    }
    match first_open_time_ms {
        Some(actual_ms) if actual_ms != DATASET_FIRST_OPEN_TIME_MS => {
            issues.push(DatasetShapeIssue::UnexpectedFirstOpenTime {
                expected_ms: DATASET_FIRST_OPEN_TIME_MS,
                actual_ms,
            });
        }
        None if candle_count > 0 => issues.push(DatasetShapeIssue::MissingFirstOpenTime),
        _ => {}
    }
    match last_open_time_ms {
        Some(actual_ms) if actual_ms != DATASET_LAST_OPEN_TIME_MS => {
            issues.push(DatasetShapeIssue::UnexpectedLastOpenTime {
                expected_ms: DATASET_LAST_OPEN_TIME_MS,
                actual_ms,
            });
        }
        None if candle_count > 0 => issues.push(DatasetShapeIssue::MissingLastOpenTime),
        _ => {}
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_match_the_twelve_month_spec() {
        assert_eq!(EXPECTED_MONTHS.len(), 12);
        assert_eq!(total_expected_days(), DATASET_DAY_COUNT);
        assert_eq!(total_expected_days(), 365);
        assert_eq!(total_expected_candles(), DATASET_CANDLE_COUNT);
        assert_eq!(DATASET_CANDLE_COUNT, 35_040);
        assert_eq!(DATASET_CANDLE_COUNT, 365 * CANDLES_PER_DAY);
    }

    #[test]
    fn months_are_chronological_and_contiguous() {
        assert_eq!(EXPECTED_MONTHS[0].label, DATASET_FIRST_MONTH_LABEL);
        assert_eq!(EXPECTED_MONTHS[11].label, DATASET_LAST_MONTH_LABEL);
        assert_eq!(EXPECTED_MONTHS[0].start_ms, DATASET_FIRST_OPEN_TIME_MS);
        for pair in EXPECTED_MONTHS.windows(2) {
            assert_eq!(pair[0].end_ms_exclusive(), pair[1].start_ms);
            assert!(pair[0].start_ms < pair[1].start_ms);
        }
        assert_eq!(
            EXPECTED_MONTHS[11].end_ms_exclusive(),
            DATASET_END_MS_EXCLUSIVE
        );
        for (spec, label) in EXPECTED_MONTHS.iter().zip(EXPECTED_MONTH_LABELS.iter()) {
            assert_eq!(spec.label, *label);
            assert_eq!(spec.candle_count, spec.days as usize * CANDLES_PER_DAY);
        }
    }

    #[test]
    fn february_2026_has_28_days() {
        let feb = month_by_label("2026-02").expect("february present");
        assert_eq!((feb.year, feb.month, feb.days), (2026, 2, 28));
        assert_eq!(feb.candle_count, 2_688);
        assert_eq!(month_by_label("2025-12").expect("dec").candle_count, 2_976);
        assert_eq!(month_by_label("2026-11").expect("nov").candle_count, 2_880);
        assert!(month_by_label("2026-12").is_none());
        assert!(month_by_label("2025-11").is_none());
    }

    #[test]
    fn bounds_span_exactly_the_candle_count() {
        assert_eq!(DATASET_BOUNDS.candle_count, DATASET_CANDLE_COUNT);
        assert_eq!(
            DATASET_END_MS_EXCLUSIVE - DATASET_FIRST_OPEN_TIME_MS,
            DATASET_CANDLE_COUNT as i64 * INTERVAL_MS
        );
        assert_eq!(
            DATASET_LAST_OPEN_TIME_MS - DATASET_FIRST_OPEN_TIME_MS,
            (DATASET_CANDLE_COUNT as i64 - 1) * INTERVAL_MS
        );
        assert_eq!(
            DATASET_LAST_OPEN_TIME_MS + INTERVAL_MS,
            DATASET_END_MS_EXCLUSIVE
        );
    }

    #[test]
    fn open_time_index_round_trips_at_edges_and_month_boundary() {
        assert_eq!(expected_open_time_ms(0), Some(DATASET_FIRST_OPEN_TIME_MS));
        assert_eq!(
            expected_open_time_ms(DATASET_CANDLE_COUNT - 1),
            Some(DATASET_LAST_OPEN_TIME_MS)
        );
        assert_eq!(expected_open_time_ms(DATASET_CANDLE_COUNT), None);
        assert_eq!(
            candle_index_of_open_time_ms(DATASET_FIRST_OPEN_TIME_MS),
            Some(0)
        );
        assert_eq!(
            candle_index_of_open_time_ms(DATASET_LAST_OPEN_TIME_MS),
            Some(DATASET_CANDLE_COUNT - 1)
        );
        // First candle of January 2026 follows December's 2,976 candles.
        let jan = month_by_label("2026-01").expect("january present");
        assert_eq!(candle_index_of_open_time_ms(jan.start_ms), Some(2_976));
        assert_eq!(month_start_candle_index("2026-01"), Some(2_976));
        assert_eq!(month_start_candle_index("2026-11"), Some(32_160));
        assert_eq!(month_start_candle_index("2026-12"), None);
    }

    #[test]
    fn expected_open_time_rejects_outside_and_unaligned() {
        assert!(is_expected_open_time_ms(DATASET_FIRST_OPEN_TIME_MS));
        assert!(is_expected_open_time_ms(DATASET_LAST_OPEN_TIME_MS));
        assert!(!is_expected_open_time_ms(
            DATASET_FIRST_OPEN_TIME_MS - INTERVAL_MS
        ));
        assert!(!is_expected_open_time_ms(DATASET_END_MS_EXCLUSIVE));
        assert!(!is_expected_open_time_ms(DATASET_FIRST_OPEN_TIME_MS + 1));
        assert!(!is_expected_open_time_ms(
            DATASET_FIRST_OPEN_TIME_MS + INTERVAL_MS / 2
        ));
        assert_eq!(candle_index_of_open_time_ms(DATASET_END_MS_EXCLUSIVE), None);
    }

    #[test]
    fn month_containing_ms_respects_boundaries() {
        assert_eq!(
            month_containing_ms(DATASET_FIRST_OPEN_TIME_MS).map(|m| m.label),
            Some("2025-12")
        );
        assert_eq!(
            month_containing_ms(DATASET_LAST_OPEN_TIME_MS).map(|m| m.label),
            Some("2026-11")
        );
        let jan = month_by_label("2026-01").expect("january present");
        assert_eq!(
            month_containing_ms(jan.start_ms - 1).map(|m| m.label),
            Some("2025-12")
        );
        assert_eq!(
            month_containing_ms(jan.start_ms).map(|m| m.label),
            Some("2026-01")
        );
        assert!(month_containing_ms(DATASET_END_MS_EXCLUSIVE).is_none());
        assert!(month_containing_ms(DATASET_FIRST_OPEN_TIME_MS - 1).is_none());
    }

    #[test]
    fn validate_shape_accepts_exact_and_flags_mismatches() {
        let ok = validate_dataset_shape(
            DATASET_CANDLE_COUNT,
            Some(DATASET_FIRST_OPEN_TIME_MS),
            Some(DATASET_LAST_OPEN_TIME_MS),
        );
        assert!(ok.is_empty());

        let short = validate_dataset_shape(
            DATASET_CANDLE_COUNT - 1,
            Some(DATASET_FIRST_OPEN_TIME_MS),
            Some(DATASET_LAST_OPEN_TIME_MS - INTERVAL_MS),
        );
        assert_eq!(short.len(), 2);
        assert!(short.contains(&DatasetShapeIssue::WrongCandleCount {
            expected: DATASET_CANDLE_COUNT,
            actual: DATASET_CANDLE_COUNT - 1,
        }));

        let shifted = validate_dataset_shape(
            DATASET_CANDLE_COUNT,
            Some(DATASET_FIRST_OPEN_TIME_MS + INTERVAL_MS),
            None,
        );
        assert_eq!(shifted.len(), 2);
        assert!(shifted.contains(&DatasetShapeIssue::MissingLastOpenTime));

        // An empty candidate reports only the wrong count, not missing bounds.
        assert_eq!(validate_dataset_shape(0, None, None).len(), 1);
    }
}
