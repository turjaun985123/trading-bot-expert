//! Split recorded candle rows by UTC calendar month.
//!
//! The recorded BTCUSDT 15m dataset (Sep-Nov 2026, 8736 candles, from the
//! data.binance.vision public archive) spans three UTC months: September and
//! November have 30 days (2880 fifteen-minute candles each) and October has
//! 31 days (2976), summing to 8736. Bucketing uses `open_time_ms` in UTC
//! only, so a candle opening at 00:00 UTC on the first belongs to that month.
//! Pure computation: no file I/O, no price validation, no continuity check,
//! no reordering within a bucket. A matching count shows coverage by count
//! only, not that every interval is present exactly once.

use std::collections::BTreeMap;

/// Milliseconds in one UTC day (leap seconds are not modelled).
pub const MS_PER_DAY: i64 = 86_400_000;

/// Fifteen-minute candles in one full UTC day.
pub const CANDLES_PER_DAY_15M: usize = 96;

/// A UTC calendar month, ordered chronologically by `(year, month)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MonthKey {
    pub year: i32,
    pub month: u32,
}

impl MonthKey {
    /// Create a key, returning `None` when `month` is outside `1..=12`.
    pub fn new(year: i32, month: u32) -> Option<Self> {
        if (1..=12).contains(&month) {
            Some(Self { year, month })
        } else {
            None
        }
    }

    /// Stable `YYYY-MM` label, e.g. `2026-09`.
    pub fn label(self) -> String {
        format!("{:04}-{:02}", self.year, self.month)
    }

    /// The following calendar month, rolling December into January.
    pub fn next_month(self) -> Self {
        if self.month == 12 {
            Self {
                year: self.year.saturating_add(1),
                month: 1,
            }
        } else {
            Self {
                year: self.year,
                month: self.month + 1,
            }
        }
    }

    /// Number of days in this month under Gregorian leap-year rules.
    pub fn days_in_month(self) -> u32 {
        match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if is_leap_year(self.year) => 29,
            2 => 28,
            // Keys built via `new`/`month_key_from_ms` never reach this arm;
            // a hand-built invalid month reports zero rather than guessing.
            _ => 0,
        }
    }

    /// Unix milliseconds at 00:00 UTC on the first day of this month.
    pub fn start_ms(self) -> i64 {
        days_from_civil(i64::from(self.year), i64::from(self.month), 1) * MS_PER_DAY
    }

    /// Start of next month; `t` is in this month iff `start_ms <= t < end_ms`.
    pub fn end_ms_exclusive(self) -> i64 {
        self.next_month().start_ms()
    }

    /// Candles in a complete month of 15m data: `days_in_month * 96`.
    pub fn expected_15m_candles(self) -> usize {
        self.days_in_month() as usize * CANDLES_PER_DAY_15M
    }

    /// Whether `open_time_ms` falls inside this UTC month.
    pub fn contains_ms(self, open_time_ms: i64) -> bool {
        open_time_ms >= self.start_ms() && open_time_ms < self.end_ms_exclusive()
    }
}

/// Whether `year` is a Gregorian leap year.
pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// UTC month containing a Unix-ms timestamp (negative values included).
pub fn month_key_from_ms(open_time_ms: i64) -> MonthKey {
    let days = open_time_ms.div_euclid(MS_PER_DAY);
    let (year, month, _day) = civil_from_days(days);
    MonthKey { year, month }
}

/// One recorded candle row, mirroring `data/btcusdt_15m_recorded.csv`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecordedRow {
    pub open_time_ms: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

impl RecordedRow {
    /// UTC month this candle opens in.
    pub fn month_key(&self) -> MonthKey {
        month_key_from_ms(self.open_time_ms)
    }
}

/// All rows opening in one UTC month, in their original input order.
#[derive(Debug, Clone, PartialEq)]
pub struct MonthBucket<T> {
    pub key: MonthKey,
    pub rows: Vec<T>,
}

impl<T> MonthBucket<T> {
    /// Number of rows in this bucket.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether this bucket holds no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Count-based completeness of this bucket for 15m data.
    pub fn completeness_15m(&self) -> MonthCompleteness {
        completeness_for(self.key, self.rows.len())
    }
}

/// Count-based coverage of one month of 15m data (counts only: a duplicate
/// candle masking a missing one is not detected).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonthCompleteness {
    pub key: MonthKey,
    pub actual: usize,
    pub expected: usize,
    pub missing: usize,
}

impl MonthCompleteness {
    /// Whether the count exactly matches a complete month.
    pub fn is_complete(self) -> bool {
        self.actual == self.expected
    }
}

/// Build a [`MonthCompleteness`] for `actual` rows in `key`'s month.
pub fn completeness_for(key: MonthKey, actual: usize) -> MonthCompleteness {
    let expected = key.expected_15m_candles();
    MonthCompleteness {
        key,
        actual,
        expected,
        missing: expected.saturating_sub(actual),
    }
}

/// Split rows into one bucket per UTC month, buckets chronological, rows in
/// input order within a bucket; same-month rows merge even if input is
/// unsorted. Empty input yields no buckets.
pub fn split_by_month<T, F>(rows: Vec<T>, open_time_ms: F) -> Vec<MonthBucket<T>>
where
    F: Fn(&T) -> i64,
{
    let mut grouped: BTreeMap<MonthKey, Vec<T>> = BTreeMap::new();
    for row in rows {
        let key = month_key_from_ms(open_time_ms(&row));
        grouped.entry(key).or_default().push(row);
    }
    grouped
        .into_iter()
        .map(|(key, rows)| MonthBucket { key, rows })
        .collect()
}

/// Split recorded candle rows by the UTC month of `open_time_ms`.
pub fn split_recorded_rows(rows: Vec<RecordedRow>) -> Vec<MonthBucket<RecordedRow>> {
    split_by_month(rows, |row| row.open_time_ms)
}

/// Find the bucket for `key`, if one exists.
pub fn bucket_for<'a, T>(
    buckets: &'a [MonthBucket<T>],
    key: MonthKey,
) -> Option<&'a MonthBucket<T>> {
    buckets.iter().find(|bucket| bucket.key == key)
}

/// Days since 1970-01-01 for a Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted = if month <= 2 { year - 1 } else { year };
    let era = adjusted.div_euclid(400);
    let year_of_era = adjusted - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Gregorian `(year, month, day)` for days since 1970-01-01.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (
        i32::try_from(year).unwrap_or(if year < 0 { i32::MIN } else { i32::MAX }),
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEP_1_2026_MS: i64 = 1_788_220_800_000;
    const OCT_1_2026_MS: i64 = 1_790_812_800_000;
    const NOV_1_2026_MS: i64 = 1_793_491_200_000;
    const DEC_1_2026_MS: i64 = 1_796_083_200_000;

    fn row(open_time_ms: i64) -> RecordedRow {
        RecordedRow {
            open_time_ms,
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume: 1.0,
        }
    }

    #[test]
    fn epoch_and_recorded_month_starts_map_to_their_months() {
        assert_eq!(month_key_from_ms(0), MonthKey::new(1970, 1).unwrap());
        assert_eq!(
            month_key_from_ms(SEP_1_2026_MS),
            MonthKey::new(2026, 9).unwrap()
        );
        assert_eq!(
            month_key_from_ms(OCT_1_2026_MS),
            MonthKey::new(2026, 10).unwrap()
        );
        assert_eq!(MonthKey::new(2026, 9).unwrap().label(), "2026-09");
        assert_eq!(MonthKey::new(2026, 9).unwrap().start_ms(), SEP_1_2026_MS);
    }

    #[test]
    fn month_boundary_is_start_inclusive_end_exclusive() {
        let september = MonthKey::new(2026, 9).unwrap();
        assert_eq!(september.end_ms_exclusive(), OCT_1_2026_MS);
        assert!(september.contains_ms(SEP_1_2026_MS));
        assert!(september.contains_ms(OCT_1_2026_MS - 1));
        assert!(!september.contains_ms(OCT_1_2026_MS));
        assert_eq!(
            month_key_from_ms(OCT_1_2026_MS - 1),
            MonthKey::new(2026, 9).unwrap()
        );
    }

    #[test]
    fn expected_15m_counts_sum_to_recorded_total() {
        let sep = MonthKey::new(2026, 9).unwrap();
        let oct = MonthKey::new(2026, 10).unwrap();
        let nov = MonthKey::new(2026, 11).unwrap();
        assert_eq!(sep.expected_15m_candles(), 2880);
        assert_eq!(oct.expected_15m_candles(), 2976);
        assert_eq!(nov.expected_15m_candles(), 2880);
        let total =
            sep.expected_15m_candles() + oct.expected_15m_candles() + nov.expected_15m_candles();
        assert_eq!(total, 8736);
        assert_eq!(nov.end_ms_exclusive(), DEC_1_2026_MS);
    }

    #[test]
    fn split_groups_recorded_rows_chronologically() {
        let rows = vec![
            row(NOV_1_2026_MS),
            row(SEP_1_2026_MS),
            row(OCT_1_2026_MS),
            row(SEP_1_2026_MS + 900_000),
        ];
        let buckets = split_recorded_rows(rows);
        let labels: Vec<String> = buckets.iter().map(|bucket| bucket.key.label()).collect();
        assert_eq!(labels, vec!["2026-09", "2026-10", "2026-11"]);
        assert_eq!(buckets[0].len(), 2);
        assert_eq!(buckets[0].rows[1].open_time_ms, SEP_1_2026_MS + 900_000);
        assert!(!buckets[1].is_empty());
        let november = bucket_for(&buckets, MonthKey::new(2026, 11).unwrap()).unwrap();
        assert_eq!(
            november.rows[0].month_key(),
            MonthKey::new(2026, 11).unwrap()
        );
        assert!(bucket_for(&buckets, MonthKey::new(2026, 12).unwrap()).is_none());
    }

    #[test]
    fn empty_input_yields_no_buckets() {
        assert!(split_recorded_rows(Vec::new()).is_empty());
        assert!(split_by_month(Vec::<i64>::new(), |t| *t).is_empty());
    }

    #[test]
    fn leap_february_and_invalid_months() {
        assert!(is_leap_year(2024));
        assert!(!is_leap_year(2026));
        assert!(!is_leap_year(1900));
        assert!(is_leap_year(2000));
        assert_eq!(MonthKey::new(2024, 2).unwrap().days_in_month(), 29);
        assert_eq!(MonthKey::new(2026, 2).unwrap().days_in_month(), 28);
        // 2024-02-29 00:00 UTC still belongs to February.
        assert_eq!(
            month_key_from_ms(1_709_164_800_000),
            MonthKey::new(2024, 2).unwrap()
        );
        assert!(MonthKey::new(2026, 0).is_none());
        assert!(MonthKey::new(2026, 13).is_none());
    }

    #[test]
    fn december_rolls_into_january_and_pre_epoch_works() {
        let december = MonthKey::new(2026, 12).unwrap();
        assert_eq!(december.next_month(), MonthKey::new(2027, 1).unwrap());
        assert_eq!(december.start_ms(), DEC_1_2026_MS);
        // One millisecond before the epoch is 1969-12-31 in UTC.
        assert_eq!(month_key_from_ms(-1), MonthKey::new(1969, 12).unwrap());
        assert_eq!(
            month_key_from_ms(-MS_PER_DAY),
            MonthKey::new(1969, 12).unwrap()
        );
    }

    #[test]
    fn completeness_reports_missing_and_overfull_counts() {
        let september = MonthKey::new(2026, 9).unwrap();
        let short = completeness_for(september, 2879);
        assert_eq!(short.expected, 2880);
        assert_eq!(short.missing, 1);
        assert!(!short.is_complete());
        assert!(completeness_for(september, 2880).is_complete());
        let overfull = completeness_for(september, 2881);
        assert_eq!(overfull.missing, 0);
        assert!(!overfull.is_complete());
        let bucket = MonthBucket {
            key: september,
            rows: vec![row(SEP_1_2026_MS)],
        };
        assert_eq!(bucket.completeness_15m().missing, 2879);
    }
}
