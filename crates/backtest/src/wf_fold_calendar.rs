//! Fold date labels for Step 4 walk-forward reports.
//!
//! Walk-forward folds are planned as half-open candle-index ranges
//! (train 30 days, test 7 days, step 7 days over 15-minute candles).
//! Index ranges alone are hard to audit against recorded data, so this
//! module turns an index plus the series' first candle open time into
//! human-readable UTC date labels, e.g. `2026-09-01..2026-10-01`.
//!
//! Everything here is pure integer arithmetic on Unix epoch
//! milliseconds: no external crates, no clock access, no I/O. Labels
//! are always UTC, matching the recorded Binance archive timestamps,
//! so a label can be checked directly against the CSV `open_time_ms`
//! column. This module computes no metrics and makes no claim about
//! the profitability or accuracy of any strategy; it only names the
//! windows a fold covers.
//!
//! Ranges follow the fold-plan convention: `start` is inclusive and
//! `end` is exclusive. A range label therefore shows the open date of
//! the first candle and the open date one interval past the last
//! candle, so adjacent train/test labels share a boundary date with
//! no overlap and no gap: train `2026-09-01..2026-10-01` is followed
//! by test `2026-10-01..2026-10-08`.

use std::fmt;

/// Milliseconds in one 15-minute candle interval.
pub const MS_PER_CANDLE_15M: i64 = 15 * 60 * 1_000;

/// Milliseconds in one UTC day (leap seconds are ignored, as in Unix
/// epoch time and in the recorded archive timestamps).
pub const MS_PER_DAY: i64 = 24 * 60 * 60 * 1_000;

/// Open time of the first candle in the recorded Step 4 series
/// (`data/btcusdt_15m_recorded.csv`): 2026-09-01T00:00:00Z.
pub const RECORDED_START_MS: i64 = 1_788_220_800_000;

/// A broken-down UTC date and time derived from epoch milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcDateTime {
    /// Proleptic Gregorian year (e.g. 2026).
    pub year: i64,
    /// Month of year, 1..=12.
    pub month: u32,
    /// Day of month, 1..=31.
    pub day: u32,
    /// Hour of day, 0..=23.
    pub hour: u32,
    /// Minute of hour, 0..=59.
    pub minute: u32,
    /// Second of minute, 0..=59.
    pub second: u32,
}

impl UtcDateTime {
    /// Break epoch milliseconds down into a UTC date and time.
    ///
    /// Works for negative timestamps (before 1970) as well: Euclidean
    /// division keeps the time-of-day fields in their normal ranges
    /// and pushes the borrow into the day count.
    pub fn from_epoch_ms(ms: i64) -> Self {
        let days = ms.div_euclid(MS_PER_DAY);
        let tod_ms = ms.rem_euclid(MS_PER_DAY);
        let (year, month, day) = civil_from_days(days);
        Self {
            year,
            month,
            day,
            hour: (tod_ms / 3_600_000) as u32,
            minute: ((tod_ms / 60_000) % 60) as u32,
            second: ((tod_ms / 1_000) % 60) as u32,
        }
    }

    /// `YYYY-MM-DD` label, e.g. `2026-09-01`.
    pub fn date_label(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// `YYYY-MM-DD HH:MM UTC` label, e.g. `2026-09-01 00:00 UTC`.
    pub fn datetime_label(&self) -> String {
        format!(
            "{} {:02}:{:02} UTC",
            self.date_label(),
            self.hour,
            self.minute
        )
    }
}

impl fmt::Display for UtcDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.datetime_label())
    }
}

/// Convert a day count relative to 1970-01-01 into a proleptic
/// Gregorian `(year, month, day)`.
///
/// Howard Hinnant's `civil_from_days` algorithm: exact integer
/// arithmetic, correct for leap years and for negative day counts.
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    // Shift the epoch to 0000-03-01 so leap days fall at era ends.
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097); // day of era, [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // month index from March, [0, 11]
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
                                                              // January and February belong to the following civil year.
    let year = if month <= 2 { y + 1 } else { y };
    (year, month, day)
}

/// Open time (epoch ms) of the candle at `index` in a series whose
/// first candle opens at `start_ms` with a fixed `interval_ms`.
///
/// Returns `None` on arithmetic overflow instead of wrapping, so a
/// bogus index can never silently label the wrong date.
pub fn candle_open_ms(start_ms: i64, index: usize, interval_ms: i64) -> Option<i64> {
    let offset = i64::try_from(index).ok()?.checked_mul(interval_ms)?;
    start_ms.checked_add(offset)
}

/// `YYYY-MM-DD` UTC label for an epoch-millisecond timestamp.
pub fn date_label_ms(ms: i64) -> String {
    UtcDateTime::from_epoch_ms(ms).date_label()
}

/// `YYYY-MM-DD HH:MM UTC` label for an epoch-millisecond timestamp.
pub fn datetime_label_ms(ms: i64) -> String {
    UtcDateTime::from_epoch_ms(ms).datetime_label()
}

/// Calendar anchored at a series' first candle, used to label fold
/// windows by candle index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldCalendar {
    /// Open time (epoch ms) of candle index 0.
    pub start_ms: i64,
    /// Fixed candle interval in milliseconds.
    pub interval_ms: i64,
}

impl FoldCalendar {
    /// Calendar for a 15-minute series starting at `start_ms`.
    pub fn new_15m(start_ms: i64) -> Self {
        Self {
            start_ms,
            interval_ms: MS_PER_CANDLE_15M,
        }
    }

    /// Calendar for the recorded Step 4 BTCUSDT 15m series
    /// (first candle 2026-09-01T00:00:00Z).
    pub fn recorded_step4() -> Self {
        Self::new_15m(RECORDED_START_MS)
    }

    /// Open time (epoch ms) of the candle at `index`, or `None` on
    /// overflow. `index` may equal the series length to name the
    /// exclusive end boundary of the final window.
    pub fn open_ms(&self, index: usize) -> Option<i64> {
        candle_open_ms(self.start_ms, index, self.interval_ms)
    }

    /// Date label of the candle at `index`, e.g. `2026-10-01`.
    pub fn date_label(&self, index: usize) -> Option<String> {
        self.open_ms(index).map(date_label_ms)
    }

    /// Date-time label of the candle at `index`,
    /// e.g. `2026-11-30 23:45 UTC` for the last recorded candle.
    pub fn datetime_label(&self, index: usize) -> Option<String> {
        self.open_ms(index).map(datetime_label_ms)
    }

    /// Label for a half-open index range `[start, end)` as
    /// `YYYY-MM-DD..YYYY-MM-DD`, where the second date is the open
    /// date at the exclusive `end` boundary. Adjacent windows share
    /// the boundary date, making gaps or overlaps visible at a glance.
    pub fn range_label(&self, start: usize, end: usize) -> Option<String> {
        Some(format!(
            "{}..{}",
            self.date_label(start)?,
            self.date_label(end)?
        ))
    }

    /// One-line label for a walk-forward fold, e.g.
    /// `fold 1: train 2026-09-01..2026-10-01 test 2026-10-01..2026-10-08`.
    ///
    /// `fold_number` is printed as given; callers pass the 1-based
    /// fold count used in reports. Returns `None` if any boundary
    /// index overflows the timestamp arithmetic.
    pub fn fold_label(
        &self,
        fold_number: usize,
        train: (usize, usize),
        test: (usize, usize),
    ) -> Option<String> {
        Some(format!(
            "fold {}: train {} test {}",
            fold_number,
            self.range_label(train.0, train.1)?,
            self.range_label(test.0, test.1)?
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_and_recorded_start_labels() {
        assert_eq!(date_label_ms(0), "1970-01-01");
        assert_eq!(datetime_label_ms(0), "1970-01-01 00:00 UTC");
        assert_eq!(date_label_ms(RECORDED_START_MS), "2026-09-01");
        assert_eq!(datetime_label_ms(RECORDED_START_MS), "2026-09-01 00:00 UTC");
    }

    #[test]
    fn leap_day_and_year_boundary() {
        // 2024-02-29T00:00:00Z and the following day.
        assert_eq!(date_label_ms(1_709_164_800_000), "2024-02-29");
        assert_eq!(date_label_ms(1_709_164_800_000 + MS_PER_DAY), "2024-03-01");
        // 2026 is not a leap year: Feb 28 is followed by Mar 1.
        let feb28_2026 = RECORDED_START_MS - 185 * MS_PER_DAY;
        assert_eq!(date_label_ms(feb28_2026), "2026-02-28");
        assert_eq!(date_label_ms(feb28_2026 + MS_PER_DAY), "2026-03-01");
        // Last minute of 2026 rolls into 2027.
        let dec31 = UtcDateTime::from_epoch_ms(1_798_761_540_000);
        assert_eq!(dec31.datetime_label(), "2026-12-31 23:59 UTC");
        assert_eq!(date_label_ms(1_798_761_540_000 + 60_000), "2027-01-01");
    }

    #[test]
    fn pre_epoch_timestamp_borrows_a_day() {
        let dt = UtcDateTime::from_epoch_ms(-60_000);
        assert_eq!(dt.date_label(), "1969-12-31");
        assert_eq!(dt.datetime_label(), "1969-12-31 23:59 UTC");
    }

    #[test]
    fn first_fold_boundaries_match_step4_plan() {
        // Train 30d = 2880 candles, test 7d = 672 candles at 15m.
        let cal = FoldCalendar::recorded_step4();
        assert_eq!(cal.date_label(0).as_deref(), Some("2026-09-01"));
        assert_eq!(cal.date_label(2_880).as_deref(), Some("2026-10-01"));
        assert_eq!(cal.date_label(3_552).as_deref(), Some("2026-10-08"));
        assert_eq!(
            cal.fold_label(1, (0, 2_880), (2_880, 3_552)).as_deref(),
            Some("fold 1: train 2026-09-01..2026-10-01 test 2026-10-01..2026-10-08")
        );
    }

    #[test]
    fn eighth_fold_and_series_end() {
        // Fold 8 steps 7 times: train starts at 7*672, test ends at
        // 7*672 + 2880 + 672 = 8256, leaving a 480-candle tail.
        let cal = FoldCalendar::recorded_step4();
        assert_eq!(
            cal.fold_label(8, (4_704, 7_584), (7_584, 8_256)).as_deref(),
            Some("fold 8: train 2026-10-20..2026-11-19 test 2026-11-19..2026-11-26")
        );
        // Last recorded candle (index 8735) and the exclusive end.
        assert_eq!(
            cal.datetime_label(8_735).as_deref(),
            Some("2026-11-30 23:45 UTC")
        );
        assert_eq!(cal.date_label(8_736).as_deref(), Some("2026-12-01"));
    }

    #[test]
    fn intraday_index_lands_on_quarter_hour() {
        let cal = FoldCalendar::recorded_step4();
        // Index 1 is 00:15; index 96 is the next midnight.
        assert_eq!(
            cal.datetime_label(1).as_deref(),
            Some("2026-09-01 00:15 UTC")
        );
        assert_eq!(
            cal.datetime_label(96).as_deref(),
            Some("2026-09-02 00:00 UTC")
        );
        assert_eq!(
            cal.range_label(96, 192).as_deref(),
            Some("2026-09-02..2026-09-03")
        );
    }

    #[test]
    fn overflow_returns_none_instead_of_wrapping() {
        assert_eq!(candle_open_ms(i64::MAX, 1, MS_PER_CANDLE_15M), None);
        assert_eq!(candle_open_ms(0, usize::MAX, MS_PER_CANDLE_15M), None);
        let cal = FoldCalendar::recorded_step4();
        assert_eq!(cal.date_label(usize::MAX), None);
        assert_eq!(cal.range_label(0, usize::MAX), None);
        assert_eq!(cal.fold_label(1, (0, usize::MAX), (0, 1)), None);
    }

    #[test]
    fn custom_interval_and_display() {
        // Hourly candles from the epoch: index 25 is next day 01:00.
        assert_eq!(candle_open_ms(0, 25, 3_600_000), Some(90_000_000));
        let dt = UtcDateTime::from_epoch_ms(90_000_000);
        assert_eq!(format!("{dt}"), "1970-01-02 01:00 UTC");
        assert!(UtcDateTime::from_epoch_ms(0) < dt);
    }
}
