//! Twelve-month candle coverage checking for recorded market data.
//!
//! The Step 5 dataset is twelve consecutive calendar months of BTCUSDT
//! 15-minute candles (2025-12 through 2026-11, 35,040 candles when
//! complete). This module answers the bookkeeping question behind that
//! dataset: how many candles *should* each month contain, and which
//! months of a twelve-month window are missing or incomplete?
//!
//! Expected counts are pure calendar arithmetic: days in the month
//! (leap years included) times candles per day for the interval. No
//! exchange calendar, holiday, or outage modelling is attempted; a
//! shortfall is reported as a shortfall, never explained away.
//!
//! This module only checks coverage of recorded data. It makes no
//! statement about strategy performance or profitability.

use std::collections::BTreeMap;
use std::fmt;

/// Number of months in the coverage window this checker validates.
pub const MONTHS_IN_WINDOW: usize = 12;

/// Default candle interval of the recorded dataset, in minutes.
pub const DEFAULT_INTERVAL_MINUTES: u32 = 15;

/// Minutes in a UTC day; candle intervals must divide this evenly.
const MINUTES_PER_DAY: u32 = 1_440;

/// Milliseconds in a UTC day, for timestamp bucketing.
const MILLIS_PER_DAY: i64 = 86_400_000;

/// A calendar month identified by year and month number (1..=12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct YearMonth {
    /// Gregorian year, e.g. 2025.
    pub year: i32,
    /// Month number, 1 (January) through 12 (December).
    pub month: u32,
}

impl YearMonth {
    /// Creates a `YearMonth`, returning `None` if `month` is not 1..=12.
    pub fn new(year: i32, month: u32) -> Option<Self> {
        if (1..=12).contains(&month) {
            Some(Self { year, month })
        } else {
            None
        }
    }

    /// Returns the month `offset` months after this one (negative
    /// offsets move backwards), rolling over year boundaries.
    pub fn add_months(self, offset: i64) -> Self {
        let total = i64::from(self.year) * 12 + i64::from(self.month - 1) + offset;
        let year = total.div_euclid(12);
        let month = total.rem_euclid(12) + 1;
        Self {
            year: i32::try_from(year).unwrap_or(i32::MAX),
            month: u32::try_from(month).unwrap_or(1),
        }
    }

    /// Returns the following calendar month.
    pub fn next(self) -> Self {
        self.add_months(1)
    }
}

impl fmt::Display for YearMonth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}", self.year, self.month)
    }
}

/// Why a coverage check could not be performed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverageError {
    /// A month number outside 1..=12 was supplied.
    InvalidMonth(u32),
    /// The interval is zero or does not divide a day evenly, so a
    /// whole number of candles per day does not exist.
    InvalidInterval(u32),
    /// The same month appeared twice in the actual counts.
    DuplicateMonth(YearMonth),
}

impl fmt::Display for CoverageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMonth(month) => write!(f, "invalid month number: {month}"),
            Self::InvalidInterval(minutes) => {
                write!(f, "interval of {minutes} minutes does not divide a day")
            }
            Self::DuplicateMonth(period) => {
                write!(f, "duplicate count supplied for {period}")
            }
        }
    }
}

impl std::error::Error for CoverageError {}

/// Returns `true` if `year` is a Gregorian leap year.
///
/// Leap years are divisible by 4, except century years, which must be
/// divisible by 400 (2000 was a leap year; 1900 was not).
pub fn is_leap_year(year: i32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

/// Returns the number of days in `month` of `year`, or `None` if
/// `month` is not in 1..=12. February has 29 days in leap years.
pub fn days_in_month(year: i32, month: u32) -> Option<u32> {
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    Some(days)
}

/// Returns the number of days in `year` (366 in leap years, else 365).
pub fn days_in_year(year: i32) -> u32 {
    if is_leap_year(year) {
        366
    } else {
        365
    }
}

/// Returns how many candles of `interval_minutes` fit in one day, or
/// `None` if the interval is zero or does not divide 1,440 evenly.
pub fn candles_per_day(interval_minutes: u32) -> Option<u32> {
    if interval_minutes == 0 || !MINUTES_PER_DAY.is_multiple_of(interval_minutes) {
        return None;
    }
    Some(MINUTES_PER_DAY / interval_minutes)
}

/// Returns the expected candle count for one calendar month at the
/// given interval, e.g. December 2025 at 15 minutes is 31 * 96 = 2,976.
///
/// Returns `None` for an invalid month or interval.
pub fn expected_candles(period: YearMonth, interval_minutes: u32) -> Option<u64> {
    let days = days_in_month(period.year, period.month)?;
    let per_day = candles_per_day(interval_minutes)?;
    Some(u64::from(days) * u64::from(per_day))
}

/// Returns the twelve consecutive months starting at `start`, in order.
///
/// For the Step 5 dataset, `twelve_month_window(2025-12)` yields
/// 2025-12 through 2026-11.
pub fn twelve_month_window(start: YearMonth) -> Vec<YearMonth> {
    (0..MONTHS_IN_WINDOW)
        .map(|offset| start.add_months(offset as i64))
        .collect()
}

/// Coverage of a single month within the window.
#[derive(Debug, Clone, PartialEq)]
pub struct MonthCoverage {
    /// The calendar month.
    pub period: YearMonth,
    /// Candles the month should contain at the checked interval.
    pub expected: u64,
    /// Candles actually present (0 if the month was not supplied).
    pub actual: u64,
    /// `expected - actual`, saturating at 0.
    pub missing: u64,
    /// `actual - expected`, saturating at 0.
    pub surplus: u64,
    /// `actual / expected`; 1.0 means exactly complete.
    pub coverage_ratio: f64,
}

impl MonthCoverage {
    /// Returns `true` if the month holds exactly the expected count.
    pub fn is_complete(&self) -> bool {
        self.actual == self.expected
    }

    /// Returns `true` if no candles at all are present for the month.
    pub fn is_missing(&self) -> bool {
        self.actual == 0
    }
}

/// Result of checking a twelve-month window against actual counts.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverageReport {
    /// Per-month coverage for the twelve window months, in order.
    pub months: Vec<MonthCoverage>,
    /// Window months with zero candles present.
    pub missing_months: Vec<YearMonth>,
    /// Window months with some, but fewer than expected, candles.
    pub incomplete_months: Vec<YearMonth>,
    /// Supplied months that fall outside the twelve-month window.
    pub extra_months: Vec<YearMonth>,
    /// Sum of expected candles over the window.
    pub total_expected: u64,
    /// Sum of actual candles over the window (extras excluded).
    pub total_actual: u64,
}

impl CoverageReport {
    /// Returns `true` only if every window month holds exactly the
    /// expected count and no extra months were supplied.
    pub fn is_complete(&self) -> bool {
        self.extra_months.is_empty() && self.months.iter().all(MonthCoverage::is_complete)
    }

    /// Total shortfall across the window, in candles.
    pub fn total_missing(&self) -> u64 {
        self.months.iter().map(|month| month.missing).sum()
    }

    /// Total surplus across the window, in candles.
    pub fn total_surplus(&self) -> u64 {
        self.months.iter().map(|month| month.surplus).sum()
    }
}

/// Checks `actual` per-month candle counts against the twelve-month
/// window starting at `start`.
///
/// Months absent from `actual` count as zero and are reported in
/// [`CoverageReport::missing_months`]; months outside the window are
/// reported in [`CoverageReport::extra_months`] and excluded from the
/// totals. Duplicate entries are an error, since silently merging
/// them would hide a bookkeeping bug upstream.
pub fn check_coverage(
    start: YearMonth,
    interval_minutes: u32,
    actual: &[(YearMonth, u64)],
) -> Result<CoverageReport, CoverageError> {
    if candles_per_day(interval_minutes).is_none() {
        return Err(CoverageError::InvalidInterval(interval_minutes));
    }
    let window = twelve_month_window(start);
    let mut counts: BTreeMap<YearMonth, u64> = BTreeMap::new();
    for &(period, count) in actual {
        if YearMonth::new(period.year, period.month).is_none() {
            return Err(CoverageError::InvalidMonth(period.month));
        }
        if counts.insert(period, count).is_some() {
            return Err(CoverageError::DuplicateMonth(period));
        }
    }

    let mut months = Vec::with_capacity(window.len());
    let mut missing_months = Vec::new();
    let mut incomplete_months = Vec::new();
    for period in &window {
        let expected = expected_candles(*period, interval_minutes).unwrap_or(0);
        let present = counts.get(period).copied().unwrap_or(0);
        if present == 0 {
            missing_months.push(*period);
        } else if present < expected {
            incomplete_months.push(*period);
        }
        months.push(MonthCoverage {
            period: *period,
            expected,
            actual: present,
            missing: expected.saturating_sub(present),
            surplus: present.saturating_sub(expected),
            coverage_ratio: present as f64 / expected as f64,
        });
    }

    let extra_months: Vec<YearMonth> = counts
        .keys()
        .filter(|period| !window.contains(period))
        .copied()
        .collect();
    let total_expected = months.iter().map(|month| month.expected).sum();
    let total_actual = months.iter().map(|month| month.actual).sum();

    Ok(CoverageReport {
        months,
        missing_months,
        incomplete_months,
        extra_months,
        total_expected,
        total_actual,
    })
}

/// Returns the UTC calendar month containing a Unix timestamp in
/// milliseconds, using the civil-from-days algorithm. Negative
/// timestamps (before 1970) are handled via Euclidean division.
pub fn year_month_from_unix_ms(unix_ms: i64) -> YearMonth {
    let days = unix_ms.div_euclid(MILLIS_PER_DAY);
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    if month <= 2 {
        year += 1;
    }
    YearMonth {
        year: i32::try_from(year).unwrap_or(i32::MAX),
        month: u32::try_from(month).unwrap_or(1),
    }
}

/// Checks coverage by bucketing candle open timestamps (Unix
/// milliseconds, UTC) into calendar months, then applying
/// [`check_coverage`]. Timestamps need not be sorted, but duplicates
/// are counted as supplied, so a duplicated candle shows up as a
/// surplus rather than being silently deduplicated.
pub fn check_coverage_from_timestamps(
    start: YearMonth,
    interval_minutes: u32,
    open_times_ms: &[i64],
) -> Result<CoverageReport, CoverageError> {
    let mut counts: BTreeMap<YearMonth, u64> = BTreeMap::new();
    for &open_time in open_times_ms {
        *counts
            .entry(year_month_from_unix_ms(open_time))
            .or_insert(0) += 1;
    }
    let actual: Vec<(YearMonth, u64)> = counts.into_iter().collect();
    check_coverage(start, interval_minutes, &actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ym(year: i32, month: u32) -> YearMonth {
        YearMonth::new(year, month).expect("valid test month")
    }

    #[test]
    fn leap_year_rules_include_centuries() {
        assert!(is_leap_year(2024));
        assert!(!is_leap_year(2025));
        assert!(is_leap_year(2000));
        assert!(!is_leap_year(1900));
        assert_eq!(days_in_year(2024), 366);
        assert_eq!(days_in_year(2026), 365);
    }

    #[test]
    fn days_in_month_handles_february_and_invalid_months() {
        assert_eq!(days_in_month(2024, 2), Some(29));
        assert_eq!(days_in_month(2026, 2), Some(28));
        assert_eq!(days_in_month(2025, 12), Some(31));
        assert_eq!(days_in_month(2026, 4), Some(30));
        assert_eq!(days_in_month(2026, 0), None);
        assert_eq!(days_in_month(2026, 13), None);
    }

    #[test]
    fn expected_candles_at_fifteen_minutes() {
        assert_eq!(candles_per_day(15), Some(96));
        assert_eq!(expected_candles(ym(2025, 12), 15), Some(2_976));
        assert_eq!(expected_candles(ym(2026, 2), 15), Some(2_688));
        assert_eq!(expected_candles(ym(2024, 2), 15), Some(2_784));
        assert_eq!(expected_candles(ym(2026, 1), 60), Some(744));
    }

    #[test]
    fn invalid_intervals_are_rejected() {
        assert_eq!(candles_per_day(0), None);
        assert_eq!(candles_per_day(7), None);
        assert_eq!(expected_candles(ym(2026, 1), 7), None);
        let err = check_coverage(ym(2025, 12), 7, &[]).unwrap_err();
        assert_eq!(err, CoverageError::InvalidInterval(7));
    }

    #[test]
    fn twelve_month_window_rolls_over_year_boundary() {
        let window = twelve_month_window(ym(2025, 12));
        assert_eq!(window.len(), 12);
        assert_eq!(window[0], ym(2025, 12));
        assert_eq!(window[1], ym(2026, 1));
        assert_eq!(window[11], ym(2026, 11));
        assert_eq!(ym(2025, 12).next(), ym(2026, 1));
        assert_eq!(ym(2026, 1).add_months(-1), ym(2025, 12));
    }

    #[test]
    fn full_year_totals_35040_candles() {
        let window = twelve_month_window(ym(2025, 12));
        let actual: Vec<(YearMonth, u64)> = window
            .iter()
            .map(|&period| (period, expected_candles(period, 15).unwrap_or(0)))
            .collect();
        let report = check_coverage(ym(2025, 12), 15, &actual).expect("valid check");
        assert!(report.is_complete());
        assert_eq!(report.total_expected, 35_040);
        assert_eq!(report.total_actual, 35_040);
        assert_eq!(report.total_missing(), 0);
        assert!(report.missing_months.is_empty());
        assert!(report.incomplete_months.is_empty());
    }

    #[test]
    fn missing_and_incomplete_months_are_detected() {
        let window = twelve_month_window(ym(2025, 12));
        let mut actual: Vec<(YearMonth, u64)> = window
            .iter()
            .map(|&period| (period, expected_candles(period, 15).unwrap_or(0)))
            .collect();
        actual.retain(|&(period, _)| period != ym(2026, 3));
        for entry in &mut actual {
            if entry.0 == ym(2026, 6) {
                entry.1 -= 96;
            }
        }
        let report = check_coverage(ym(2025, 12), 15, &actual).expect("valid check");
        assert!(!report.is_complete());
        assert_eq!(report.missing_months, vec![ym(2026, 3)]);
        assert_eq!(report.incomplete_months, vec![ym(2026, 6)]);
        assert_eq!(report.total_missing(), 31 * 96 + 96);
        let june = &report.months[6];
        assert_eq!(june.period, ym(2026, 6));
        assert!((june.coverage_ratio - 29.0 / 30.0).abs() < 1e-9);
    }

    #[test]
    fn surplus_extra_and_duplicate_months_are_flagged() {
        let window = twelve_month_window(ym(2025, 12));
        let mut actual: Vec<(YearMonth, u64)> = window
            .iter()
            .map(|&period| (period, expected_candles(period, 15).unwrap_or(0)))
            .collect();
        actual[0].1 += 1;
        actual.push((ym(2026, 12), 2_976));
        let report = check_coverage(ym(2025, 12), 15, &actual).expect("valid check");
        assert!(!report.is_complete());
        assert_eq!(report.extra_months, vec![ym(2026, 12)]);
        assert_eq!(report.total_surplus(), 1);
        assert_eq!(report.total_actual, 35_041);

        let duplicated = vec![(ym(2025, 12), 10), (ym(2025, 12), 20)];
        let err = check_coverage(ym(2025, 12), 15, &duplicated).unwrap_err();
        assert_eq!(err, CoverageError::DuplicateMonth(ym(2025, 12)));
    }

    #[test]
    fn timestamps_bucket_into_utc_months() {
        assert_eq!(year_month_from_unix_ms(1_764_547_200_000), ym(2025, 12));
        assert_eq!(year_month_from_unix_ms(1_709_164_800_000), ym(2024, 2));
        assert_eq!(year_month_from_unix_ms(0), ym(1970, 1));
        assert_eq!(year_month_from_unix_ms(-1), ym(1969, 12));

        let stamps = vec![1_764_547_200_000, 1_764_547_200_000 + 900_000];
        let report =
            check_coverage_from_timestamps(ym(2025, 12), 15, &stamps).expect("valid check");
        assert_eq!(report.months[0].actual, 2);
        assert_eq!(report.missing_months.len(), 11);
    }

    #[test]
    fn display_and_invalid_month_construction() {
        assert_eq!(ym(2025, 12).to_string(), "2025-12");
        assert_eq!(ym(2026, 3).to_string(), "2026-03");
        assert_eq!(YearMonth::new(2026, 0), None);
        assert_eq!(YearMonth::new(2026, 13), None);
    }
}
