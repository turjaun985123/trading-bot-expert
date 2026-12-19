//! Period labels from millisecond timestamps, without chrono.
//!
//! Recorded-data reports (Step 4 walk-forward folds over the recorded
//! BTCUSDT 15m Sep-Nov 2026 set) need human-readable UTC period labels
//! such as `2026-09-01 to 2026-09-07`. The workspace has zero external
//! dependencies, so this module converts epoch milliseconds to a UTC
//! calendar date with the civil-from-days algorithm (Howard Hinnant's
//! public-domain date algorithms) using only integer arithmetic.
//!
//! All timestamps are epoch milliseconds in UTC (no local timezone,
//! DST, or leap seconds); negative values are supported via Euclidean
//! division (`-1` ms is `1969-12-31 23:59:59.999 UTC`). Fold ends are
//! exclusive; see [`period_label_exclusive_end`]. A label only names
//! when data was recorded — it claims nothing about performance.

use std::fmt;

pub const MS_PER_DAY: i64 = 86_400_000;
pub const MS_PER_HOUR: i64 = 3_600_000;
pub const MS_PER_MINUTE: i64 = 60_000;
pub const MS_PER_SECOND: i64 = 1_000;

pub const MONTH_NAMES_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub const WEEKDAY_NAMES_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// A broken-down UTC date and time derived from epoch milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UtcDateTime {
    /// Proleptic Gregorian year (may be <= 0 for very old timestamps).
    pub year: i64,
    /// Month of year, 1-12.
    pub month: u32,
    /// Day of month, 1-31.
    pub day: u32,
    /// Hour of day, 0-23.
    pub hour: u32,
    /// Minute of hour, 0-59.
    pub minute: u32,
    /// Second of minute, 0-59 (leap seconds are not modelled).
    pub second: u32,
    /// Millisecond of second, 0-999.
    pub millisecond: u32,
}

impl UtcDateTime {
    /// Convert epoch milliseconds (UTC) to a broken-down date/time.
    pub fn from_ms(timestamp_ms: i64) -> Self {
        let days = timestamp_ms.div_euclid(MS_PER_DAY);
        let mut rem = timestamp_ms.rem_euclid(MS_PER_DAY);
        let (year, month, day) = civil_from_days(days);
        let hour = (rem / MS_PER_HOUR) as u32;
        rem %= MS_PER_HOUR;
        let minute = (rem / MS_PER_MINUTE) as u32;
        rem %= MS_PER_MINUTE;
        let second = (rem / MS_PER_SECOND) as u32;
        let millisecond = (rem % MS_PER_SECOND) as u32;
        Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            millisecond,
        }
    }

    /// Short month name, e.g. `Sep`.
    pub fn month_name_short(&self) -> &'static str {
        month_name_short(self.month)
    }

    /// `YYYY-MM-DD` label (year zero-padded to at least four digits).
    pub fn date_label(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// `YYYY-MM-DD HH:MM UTC` label.
    pub fn datetime_label(&self) -> String {
        format!(
            "{} {:02}:{:02} UTC",
            self.date_label(),
            self.hour,
            self.minute
        )
    }

    /// `YYYY-MM-DD HH:MM:SS UTC` label.
    pub fn datetime_seconds_label(&self) -> String {
        format!(
            "{} {:02}:{:02}:{:02} UTC",
            self.date_label(),
            self.hour,
            self.minute,
            self.second
        )
    }

    /// `Mon YYYY` label, e.g. `Sep 2026`.
    pub fn month_label(&self) -> String {
        format!("{} {:04}", self.month_name_short(), self.year)
    }
}

impl fmt::Display for UtcDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.datetime_seconds_label())
    }
}

/// Days since epoch -> (year, month, day), proleptic Gregorian calendar.
///
/// Hinnant's `civil_from_days`: shifts the epoch to 0000-03-01 so leap
/// days fall at era boundaries, then decomposes into 400-year eras.
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097); // day of era, [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // day of year, Mar-based
    let mp = (5 * doy + 2) / 153; // month index, Mar=0 .. Feb=11
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    let year = if month <= 2 { y + 1 } else { y };
    (year, month, day)
}

/// True for Gregorian leap years (divisible by 4, except centuries not
/// divisible by 400). Works for negative years via Euclidean remainder.
pub fn is_leap_year(year: i64) -> bool {
    year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0)
}

/// Days in `month` (1-12) of `year`; `None` for an invalid month.
pub fn days_in_month(year: i64, month: u32) -> Option<u32> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 => Some(if is_leap_year(year) { 29 } else { 28 }),
        _ => None,
    }
}

/// Short month name for `month` (1-12); `"???"` outside that range.
pub fn month_name_short(month: u32) -> &'static str {
    if (1..=12).contains(&month) {
        MONTH_NAMES_SHORT[(month - 1) as usize]
    } else {
        "???"
    }
}

/// Weekday index for a timestamp: Monday = 0 .. Sunday = 6.
///
/// 1970-01-01 was a Thursday (index 3), which anchors the cycle.
pub fn weekday_index_from_ms(timestamp_ms: i64) -> u32 {
    (timestamp_ms.div_euclid(MS_PER_DAY) + 3).rem_euclid(7) as u32
}

/// Short weekday name for a timestamp, e.g. `Tue`.
pub fn weekday_name_short(timestamp_ms: i64) -> &'static str {
    WEEKDAY_NAMES_SHORT[weekday_index_from_ms(timestamp_ms) as usize]
}

/// `YYYY-MM-DD` UTC date label for an epoch-millisecond timestamp.
pub fn date_label(timestamp_ms: i64) -> String {
    UtcDateTime::from_ms(timestamp_ms).date_label()
}

/// `YYYY-MM-DD HH:MM UTC` label for an epoch-millisecond timestamp.
pub fn datetime_label(timestamp_ms: i64) -> String {
    UtcDateTime::from_ms(timestamp_ms).datetime_label()
}

/// `Mon YYYY` UTC month label, e.g. `Sep 2026`.
pub fn month_label(timestamp_ms: i64) -> String {
    UtcDateTime::from_ms(timestamp_ms).month_label()
}

/// Inclusive period label: `2026-09-01 to 2026-09-07`, or a single
/// date when both ends fall on the same UTC day. Ends are swapped if
/// given in reverse order, so the label is always chronological.
pub fn period_label(start_ms: i64, end_ms: i64) -> String {
    let (first, last) = if start_ms <= end_ms {
        (start_ms, end_ms)
    } else {
        (end_ms, start_ms)
    };
    let start = date_label(first);
    let end = date_label(last);
    if start == end {
        start
    } else {
        format!("{start} to {end}")
    }
}

/// Period label for a half-open `[start_ms, end_ms)` fold window.
///
/// Labels the last included instant (`end_ms - 1`), so a train window
/// of exactly 30 days starting 2026-09-01 reads `2026-09-01 to
/// 2026-09-30`, not `... to 2026-10-01`. An empty or reversed window
/// (`end_ms <= start_ms`) labels just the start date.
pub fn period_label_exclusive_end(start_ms: i64, end_ms: i64) -> String {
    if end_ms <= start_ms {
        return date_label(start_ms);
    }
    period_label(start_ms, end_ms - 1)
}

/// Named fold label, e.g. `test 2026-10-01 to 2026-10-07` for a
/// half-open window. An empty `name` yields the bare period label.
pub fn named_period_label(name: &str, start_ms: i64, end_ms: i64) -> String {
    let period = period_label_exclusive_end(start_ms, end_ms);
    let name = name.trim();
    if name.is_empty() {
        period
    } else {
        format!("{name} {period}")
    }
}

/// Whole UTC days spanned by a half-open window, rounded down.
/// Negative or empty windows span 0 days.
pub fn span_days(start_ms: i64, end_ms: i64) -> i64 {
    if end_ms <= start_ms {
        0
    } else {
        (end_ms - start_ms) / MS_PER_DAY
    }
}

/// Compact duration label for a window, e.g. `30d`, `7d`, `15m`,
/// `1d 12h`, or `0m` for an empty/reversed window. Sub-minute
/// remainders are dropped; this is a label, not a measurement.
pub fn duration_label(start_ms: i64, end_ms: i64) -> String {
    if end_ms <= start_ms {
        return "0m".to_string();
    }
    let total_minutes = (end_ms - start_ms) / MS_PER_MINUTE;
    let days = total_minutes / (24 * 60);
    let hours = (total_minutes % (24 * 60)) / 60;
    let minutes = total_minutes % 60;
    match (days, hours, minutes) {
        (0, 0, m) => format!("{m}m"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, 0, 0) => format!("{d}d"),
        (d, h, 0) => format!("{d}d {h}h"),
        (d, 0, m) => format!("{d}d {m}m"),
        (d, h, m) => format!("{d}d {h}h {m}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-09-01T00:00:00Z, start of the recorded Sep-Nov 2026 set.
    const SEP_1_2026_MS: i64 = 1_788_220_800_000;

    #[test]
    fn epoch_and_pre_epoch_timestamps() {
        let epoch = UtcDateTime::from_ms(0);
        assert_eq!((epoch.year, epoch.month, epoch.day), (1970, 1, 1));
        assert_eq!(date_label(0), "1970-01-01");
        assert_eq!(datetime_label(0), "1970-01-01 00:00 UTC");
        assert_eq!(weekday_name_short(0), "Thu");
        let before = UtcDateTime::from_ms(-1);
        assert_eq!((before.year, before.month, before.day), (1969, 12, 31));
        let tod = (
            before.hour,
            before.minute,
            before.second,
            before.millisecond,
        );
        assert_eq!(tod, (23, 59, 59, 999));
        assert_eq!(weekday_name_short(-1), "Wed");
    }

    #[test]
    fn recorded_period_start_and_end_labels() {
        assert_eq!(date_label(SEP_1_2026_MS), "2026-09-01");
        assert_eq!(month_label(SEP_1_2026_MS), "Sep 2026");
        assert_eq!(weekday_name_short(SEP_1_2026_MS), "Tue");
        // Last 15m candle open of the set: 2026-11-30 23:45 UTC.
        let last = 1_796_082_300_000;
        assert_eq!(datetime_label(last), "2026-11-30 23:45 UTC");
        assert_eq!(month_label(last), "Nov 2026");
        assert_eq!(
            period_label(SEP_1_2026_MS, last),
            "2026-09-01 to 2026-11-30"
        );
    }

    #[test]
    fn leap_years_and_century_rules() {
        assert!(is_leap_year(2024));
        assert!(!is_leap_year(2026));
        assert!(is_leap_year(2000));
        assert!(!is_leap_year(1900));
        assert_eq!(days_in_month(2024, 2), Some(29));
        assert_eq!(days_in_month(1900, 2), Some(28));
        assert_eq!(days_in_month(2026, 13), None);
        // 2024-02-29 12:34:56 UTC and 1900-03-01 (no 1900-02-29).
        assert_eq!(
            UtcDateTime::from_ms(1_709_210_096_000).datetime_seconds_label(),
            "2024-02-29 12:34:56 UTC"
        );
        assert_eq!(date_label(-2_203_891_200_000), "1900-03-01");
        assert_eq!(date_label(951_782_400_000), "2000-02-29");
    }

    #[test]
    fn time_of_day_components() {
        let ts = SEP_1_2026_MS + 15 * MS_PER_MINUTE + 1_234;
        let dt = UtcDateTime::from_ms(ts);
        assert_eq!(
            (dt.hour, dt.minute, dt.second, dt.millisecond),
            (0, 15, 1, 234)
        );
        assert_eq!(dt.to_string(), "2026-09-01 00:15:01 UTC");
        assert_eq!(month_name_short(0), "???");
        assert_eq!(month_name_short(12), "Dec");
    }

    #[test]
    fn exclusive_end_fold_labels_do_not_overstate_span() {
        let train_end = SEP_1_2026_MS + 30 * MS_PER_DAY;
        assert_eq!(
            period_label_exclusive_end(SEP_1_2026_MS, train_end),
            "2026-09-01 to 2026-09-30"
        );
        assert_eq!(
            named_period_label("train", SEP_1_2026_MS, train_end),
            "train 2026-09-01 to 2026-09-30"
        );
        let test_end = train_end + 7 * MS_PER_DAY;
        assert_eq!(
            named_period_label("test", train_end, test_end),
            "test 2026-10-01 to 2026-10-07"
        );
        assert_eq!(
            named_period_label("  ", SEP_1_2026_MS, train_end),
            "2026-09-01 to 2026-09-30"
        );
        // Empty/reversed windows and same-day periods stay single-date.
        assert_eq!(
            period_label_exclusive_end(SEP_1_2026_MS, SEP_1_2026_MS),
            "2026-09-01"
        );
        assert_eq!(
            period_label(SEP_1_2026_MS + MS_PER_HOUR, SEP_1_2026_MS),
            "2026-09-01"
        );
    }

    #[test]
    fn span_and_duration_labels() {
        assert_eq!(
            span_days(SEP_1_2026_MS, SEP_1_2026_MS + 30 * MS_PER_DAY),
            30
        );
        assert_eq!(span_days(SEP_1_2026_MS, SEP_1_2026_MS), 0);
        assert_eq!(
            duration_label(SEP_1_2026_MS, SEP_1_2026_MS + 30 * MS_PER_DAY),
            "30d"
        );
        assert_eq!(duration_label(0, 15 * MS_PER_MINUTE), "15m");
        assert_eq!(duration_label(0, MS_PER_DAY + 12 * MS_PER_HOUR), "1d 12h");
        assert_eq!(duration_label(0, 90 * MS_PER_MINUTE), "1h 30m");
        assert_eq!(duration_label(10, 10), "0m");
        assert_eq!(duration_label(10, 5), "0m");
    }

}
