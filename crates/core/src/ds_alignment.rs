//! Timestamp alignment checks for the recorded 15-minute dataset.
//!
//! The recorded BTCUSDT series (Sep-Nov 2026, 8,736 candles from the
//! public Binance Vision archive) is only trustworthy for walk-forward
//! backtesting if every open time sits exactly on the 900,000 ms grid
//! anchored at the Unix epoch, and month boundaries (Sep -> Oct,
//! Oct -> Nov) cross without a gap, duplicate, or shift; one
//! off-grid bar would corrupt signal/fill pairing downstream.
//!
//! [`check_alignment`] summarises a series against the grid;
//! [`check_month_boundaries`] verifies each month start in range is
//! present and seamlessly preceded by the prior 23:45 bar (UTC,
//! std-only civil-date conversion). No claim about accuracy/profit.

/// Grid step in milliseconds: 15 minutes.
pub const GRID_MS: i64 = 900_000;
/// Milliseconds in one UTC day.
pub const DAY_MS: i64 = 86_400_000;
/// Grid slots (15-minute bars) in one UTC day.
pub const BARS_PER_DAY: usize = 96;
/// Open time of the first recorded candle, 2026-09-01T00:00:00Z.
pub const RECORDED_FIRST_OPEN_MS: i64 = 1_788_220_800_000;
/// Open time of the last recorded candle, 2026-11-30T23:45:00Z.
pub const RECORDED_LAST_OPEN_MS: i64 = 1_796_082_300_000;
/// Recorded candle count: 91 days (Sep 30 + Oct 31 + Nov 30) x 96.
pub const RECORDED_CANDLE_COUNT: usize = 8_736;

/// True when `ts_ms` is an exact multiple of [`GRID_MS`] (:00/:15/
/// :30/:45 UTC); negative timestamps follow the same rule.
pub fn is_on_grid(ts_ms: i64) -> bool {
    ts_ms.rem_euclid(GRID_MS) == 0
}

/// Distance past the preceding grid slot, in `0..GRID_MS`.
pub fn offset_from_grid_ms(ts_ms: i64) -> i64 {
    ts_ms.rem_euclid(GRID_MS)
}

/// Largest grid slot at or before `ts_ms` (floor, saturating).
pub fn align_down_ms(ts_ms: i64) -> i64 {
    ts_ms.saturating_sub(offset_from_grid_ms(ts_ms))
}

/// Smallest grid slot at or after `ts_ms` (ceiling, saturating).
pub fn align_up_ms(ts_ms: i64) -> i64 {
    let offset = offset_from_grid_ms(ts_ms);
    if offset == 0 {
        ts_ms
    } else {
        ts_ms.saturating_add(GRID_MS - offset)
    }
}

/// One off-grid bar found by [`check_alignment`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffGridBar {
    /// Index of the bar in the input slice.
    pub index: usize,
    /// Its open time in milliseconds.
    pub ts_ms: i64,
    /// [`offset_from_grid_ms`] of `ts_ms`, always non-zero here.
    pub offset_ms: i64,
}

/// Summary of [`check_alignment`] over one timestamp series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlignmentReport {
    /// Number of timestamps examined.
    pub total: usize,
    /// Timestamps exactly on the 900,000 ms grid.
    pub on_grid: usize,
    /// Timestamps off the grid (`total - on_grid`).
    pub off_grid: usize,
    /// First off-grid bar, if any, for diagnostics.
    pub first_off_grid: Option<OffGridBar>,
    /// Adjacent pairs with equal timestamps.
    pub duplicates: usize,
    /// Adjacent pairs where time moves backwards.
    pub out_of_order: usize,
}

impl AlignmentReport {
    /// True when non-empty, all on-grid, strictly increasing.
    pub fn is_clean(&self) -> bool {
        self.total > 0 && self.off_grid == 0 && self.duplicates == 0 && self.out_of_order == 0
    }
}

/// Checks every timestamp against the grid and its predecessor.
pub fn check_alignment(timestamps_ms: &[i64]) -> AlignmentReport {
    let mut report = AlignmentReport {
        total: timestamps_ms.len(),
        on_grid: 0,
        off_grid: 0,
        first_off_grid: None,
        duplicates: 0,
        out_of_order: 0,
    };
    for (index, &ts_ms) in timestamps_ms.iter().enumerate() {
        let offset_ms = offset_from_grid_ms(ts_ms);
        if offset_ms == 0 {
            report.on_grid += 1;
        } else {
            report.off_grid += 1;
            if report.first_off_grid.is_none() {
                report.first_off_grid = Some(OffGridBar {
                    index,
                    ts_ms,
                    offset_ms,
                });
            }
        }
        if index > 0 {
            match ts_ms.cmp(&timestamps_ms[index - 1]) {
                std::cmp::Ordering::Equal => report.duplicates += 1,
                std::cmp::Ordering::Less => report.out_of_order += 1,
                std::cmp::Ordering::Greater => {}
            }
        }
    }
    report
}

/// True for Gregorian leap years (2024/2000 yes, 2026/1900 no).
pub fn is_leap_year(year: i64) -> bool {
    (year.rem_euclid(4) == 0 && year.rem_euclid(100) != 0) || year.rem_euclid(400) == 0
}

/// Days in `month` (1..=12) of `year`, or `None` for a bad month.
pub fn days_in_month(year: i64, month: u32) -> Option<u32> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 => Some(if is_leap_year(year) { 29 } else { 28 }),
        _ => None,
    }
}

/// Expected 15-minute bars in a full month, `None` if bad month.
pub fn expected_bars_in_month(year: i64, month: u32) -> Option<usize> {
    days_in_month(year, month).map(|days| days as usize * BARS_PER_DAY)
}

/// Days since 1970-01-01 for a civil date (Hinnant's algorithm).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400; // [0, 399]
    let mp = i64::from((month + 9) % 12); // Mar=0 .. Feb=11
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + (yoe * 365 + yoe / 4 - yoe / 100 + doy) - 719_468
}

/// Civil `(year, month, day)`; inverse of `days_from_civil`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153; // Mar=0 .. Feb=11
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// First bar open (ms) of `year`-`month` (midnight UTC, on-grid).
pub fn month_start_ms(year: i64, month: u32) -> Option<i64> {
    days_in_month(year, month)?;
    days_from_civil(year, month, 1).checked_mul(DAY_MS)
}

/// `(year, month)` in UTC containing `ts_ms`.
pub fn month_of_ms(ts_ms: i64) -> (i64, u32) {
    let (year, month, _day) = civil_from_days(ts_ms.div_euclid(DAY_MS));
    (year, month)
}

/// True when `ts_ms` is exactly midnight UTC on the 1st.
pub fn is_month_start_ms(ts_ms: i64) -> bool {
    ts_ms.rem_euclid(DAY_MS) == 0 && civil_from_days(ts_ms.div_euclid(DAY_MS)).2 == 1
}

/// First month start strictly after `ts_ms`, or `None` on overflow.
pub fn next_month_start_ms(ts_ms: i64) -> Option<i64> {
    let (year, month) = month_of_ms(ts_ms);
    if month == 12 {
        month_start_ms(year.checked_add(1)?, 1)
    } else {
        month_start_ms(year, month + 1)
    }
}

/// One month boundary inside a series range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonthBoundary {
    /// Midnight UTC on the 1st, in milliseconds.
    pub month_start_ms: i64,
    /// Year of the month that starts here.
    pub year: i64,
    /// Month (1..=12) that starts here.
    pub month: u32,
    /// A bar opens exactly at `month_start_ms`.
    pub present: bool,
    /// `present` and prior 23:45 slot present: no boundary gap.
    pub seamless: bool,
}

/// Checks month starts `m` with `first < m <= last` (recorded
/// series: Oct 1 and Nov 1 crossings; Sep 1 is the start).
pub fn check_month_boundaries(timestamps_ms: &[i64]) -> Vec<MonthBoundary> {
    let (Some(&first), Some(&last)) = (timestamps_ms.iter().min(), timestamps_ms.iter().max())
    else {
        return Vec::new();
    };
    let mut boundaries = Vec::new();
    let mut cursor = first;
    while let Some(start) = next_month_start_ms(cursor) {
        if start > last {
            break;
        }
        let (year, month) = month_of_ms(start);
        let present = timestamps_ms.contains(&start);
        boundaries.push(MonthBoundary {
            month_start_ms: start,
            year,
            month,
            present,
            seamless: present && timestamps_ms.contains(&(start - GRID_MS)),
        });
        cursor = start;
    }
    boundaries
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recorded_endpoints_and_month_starts_are_on_grid() {
        assert!(is_on_grid(RECORDED_FIRST_OPEN_MS));
        assert!(is_on_grid(RECORDED_LAST_OPEN_MS));
        // Sep 1, Oct 1, Nov 1, Dec 1 2026, midnight UTC.
        for (month, expected) in [
            (9, 1_788_220_800_000),
            (10, 1_790_812_800_000),
            (11, 1_793_491_200_000),
            (12, 1_796_083_200_000),
        ] {
            assert_eq!(month_start_ms(2026, month), Some(expected));
            assert!(is_on_grid(expected) && is_month_start_ms(expected));
            assert_eq!(month_of_ms(expected), (2026, month));
        }
        assert_eq!(RECORDED_CANDLE_COUNT, 91 * BARS_PER_DAY);
        let span = (RECORDED_LAST_OPEN_MS - RECORDED_FIRST_OPEN_MS) / GRID_MS + 1;
        assert_eq!(span as usize, RECORDED_CANDLE_COUNT);
    }
    #[test]
    fn off_grid_offsets_and_snapping() {
        let slot = RECORDED_FIRST_OPEN_MS;
        assert_eq!(offset_from_grid_ms(slot), 0);
        assert_eq!(offset_from_grid_ms(slot + 1), 1);
        assert_eq!(offset_from_grid_ms(slot - 1), GRID_MS - 1);
        assert!(!is_on_grid(slot + 60_000)); // 1 minute late
        assert_eq!(align_down_ms(slot + 60_000), slot);
        assert_eq!(align_up_ms(slot + 60_000), slot + GRID_MS);
        assert_eq!(align_down_ms(slot), slot);
        assert_eq!(align_up_ms(slot), slot);
        // Negative timestamps floor, never truncate toward zero.
        assert!(is_on_grid(-GRID_MS));
        assert_eq!(align_down_ms(-1), -GRID_MS);
        assert_eq!(align_up_ms(-1), 0);
    }
    #[test]
    fn check_alignment_reports_first_offender_and_order() {
        let clean: Vec<i64> = (0..4)
            .map(|i| RECORDED_FIRST_OPEN_MS + i * GRID_MS)
            .collect();
        let report = check_alignment(&clean);
        assert!(report.is_clean() && report.on_grid == 4);
        assert_eq!(report.first_off_grid, None);
        let messy = [0, GRID_MS, GRID_MS, GRID_MS + 5, 2 * GRID_MS, GRID_MS];
        let report = check_alignment(&messy);
        assert!(!report.is_clean());
        assert_eq!((report.total, report.on_grid, report.off_grid), (6, 5, 1));
        assert_eq!((report.duplicates, report.out_of_order), (1, 1));
        let first = report.first_off_grid.expect("one off-grid bar");
        assert_eq!((first.index, first.offset_ms), (3, 5));
        assert!(!check_alignment(&[]).is_clean());
    }
    #[test]
    fn month_lengths_and_leap_years() {
        assert_eq!(expected_bars_in_month(2026, 9), Some(2_880));
        assert_eq!(expected_bars_in_month(2026, 10), Some(2_976));
        assert_eq!(expected_bars_in_month(2026, 11), Some(2_880));
        let recorded: usize = [9, 10, 11]
            .iter()
            .map(|&m| expected_bars_in_month(2026, m).expect("valid month"))
            .sum();
        assert_eq!(recorded, RECORDED_CANDLE_COUNT);
        assert!(is_leap_year(2024) && !is_leap_year(2026));
        assert!(is_leap_year(2000) && !is_leap_year(1900));
        assert_eq!(expected_bars_in_month(2024, 2), Some(29 * 96));
        assert_eq!(expected_bars_in_month(2026, 2), Some(28 * 96));
        assert_eq!(expected_bars_in_month(2026, 13), None);
        assert_eq!(month_start_ms(2026, 0), None);
    }
    #[test]
    fn civil_conversion_round_trips_across_boundaries() {
        // Feb 29 2024 exists; the next month start is Mar 1.
        let feb29 = month_start_ms(2024, 2).expect("valid") + 28 * DAY_MS;
        assert_eq!(month_of_ms(feb29), (2024, 2));
        assert!(!is_month_start_ms(feb29));
        assert_eq!(next_month_start_ms(feb29), month_start_ms(2024, 3));
        // Dec -> Jan rolls the year.
        let dec31 = month_start_ms(2026, 12).expect("valid") + 30 * DAY_MS;
        assert_eq!(next_month_start_ms(dec31), month_start_ms(2027, 1));
        assert_eq!(month_of_ms(dec31 + DAY_MS), (2027, 1));
        assert!(!is_month_start_ms(RECORDED_FIRST_OPEN_MS + GRID_MS));
        assert!(!is_month_start_ms(RECORDED_FIRST_OPEN_MS + DAY_MS));
    }
    #[test]
    fn month_boundaries_seamless_and_broken() {
        // Synthetic Sep+Oct 2026 plus Nov 1: both crossings seamless.
        let start = RECORDED_FIRST_OPEN_MS;
        let full: Vec<i64> = (0..(61 * BARS_PER_DAY) as i64 + 1)
            .map(|i| start + i * GRID_MS)
            .collect();
        let bounds = check_month_boundaries(&full);
        assert_eq!(bounds.len(), 2);
        assert_eq!((bounds[0].year, bounds[0].month), (2026, 10));
        assert_eq!((bounds[1].year, bounds[1].month), (2026, 11));
        assert!(bounds.iter().all(|b| b.present && b.seamless));
        // Dropping Oct 1 00:00 breaks presence; dropping only
        // Sep 30 23:45 keeps presence, breaks seamlessness.
        let oct1 = month_start_ms(2026, 10).expect("valid");
        let no_start: Vec<i64> = full.iter().copied().filter(|&t| t != oct1).collect();
        let bounds = check_month_boundaries(&no_start);
        assert!(!bounds[0].present && !bounds[0].seamless && bounds[1].seamless);
        let no_prev: Vec<i64> = full
            .iter()
            .copied()
            .filter(|&t| t != oct1 - GRID_MS)
            .collect();
        let bounds = check_month_boundaries(&no_prev);
        assert!(bounds[0].present && !bounds[0].seamless);
        // Single-month and empty series have no crossings.
        assert!(check_month_boundaries(&full[..BARS_PER_DAY]).is_empty());
        assert!(check_month_boundaries(&[]).is_empty());
    }
}
