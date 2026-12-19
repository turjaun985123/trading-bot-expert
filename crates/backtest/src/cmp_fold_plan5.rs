//! Step 5 walk-forward fold plan over the recorded 12-month dataset.
//!
//! The recorded dataset is BTCUSDT 15-minute bars covering
//! 2025-12-01 through 2026-11-30 (UTC), i.e. 365 days at 96 bars per
//! day, for [`TOTAL_BARS`] = 35,040 bars. The comparison protocol is
//! rolling walk-forward: train on 30 days ([`TRAIN_BARS`] = 2,880
//! bars), test on the next 7 days ([`TEST_BARS`] = 672 bars), then
//! step forward by 7 days ([`STEP_BARS`] = 672 bars) and repeat.
//! Parameters are selected on the train window only; the test window
//! is out-of-sample. This module only computes the fold index ranges
//! and their calendar stamps. It fits nothing, evaluates nothing, and
//! makes no claim about the profitability or accuracy of any strategy
//! run over these folds.
//!
//! Fold count: `floor((35040 - 2880 - 672) / 672) + 1 = 47` folds,
//! indexed `0..=46`. Because the step equals the test length, the 47
//! test windows are contiguous and non-overlapping, covering bars
//! `2880..34464` (31,584 bars, 2025-12-31 through 2026-11-24).
//!
//! Honest limits of this plan, stated plainly:
//!
//! * The first 30 days (bars `0..2880`) are never tested; they only
//!   ever appear in train windows.
//! * The final 576 bars (6 days, 2026-11-25 through 2026-11-30) fall
//!   in no test window at all: a 48th fold would need its test window
//!   to end at bar 35,136, past the end of the data. Those bars are
//!   also in no train window, so they are entirely unused by this
//!   plan. Any result reported from these folds therefore says
//!   nothing about that final week.
//! * Adjacent train windows overlap heavily (23 of 30 days shared),
//!   so fold outcomes are not independent samples.
//! * All ranges are half-open: `start` inclusive, `end` exclusive.
//!   Bar `i` opens at 2025-12-01 00:00 UTC plus `i * 15` minutes,
//!   assuming the recorded series is gap-free and UTC-aligned; this
//!   module cannot verify that assumption against the data itself.

use std::fmt;

/// Total recorded bars: 365 days of 15-minute bars.
pub const TOTAL_BARS: usize = 35_040;
/// Train window length in bars: 30 days at 96 bars per day.
pub const TRAIN_BARS: usize = 2_880;
/// Test window length in bars: 7 days at 96 bars per day.
pub const TEST_BARS: usize = 672;
/// Step between successive folds in bars: 7 days, equal to the test
/// length, so test windows tile without overlap or gaps.
pub const STEP_BARS: usize = 672;
/// Bars per day at a 15-minute interval.
pub const BARS_PER_DAY: usize = 96;
/// Minutes per bar.
pub const BAR_MINUTES: usize = 15;
/// Expected fold count for the constants above: 47.
pub const EXPECTED_FOLDS: usize = 47;
/// Calendar date (year, month, day) of bar 0, in UTC.
pub const START_DATE: (i64, u32, u32) = (2025, 12, 1);

/// Why a fold plan could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    /// Train, test, or step length was zero.
    ZeroLength,
    /// The series is shorter than one train plus one test window.
    SeriesTooShort {
        /// Bars available.
        total: usize,
        /// Bars required for a single fold.
        required: usize,
    },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroLength => write!(f, "train, test, and step lengths must be non-zero"),
            Self::SeriesTooShort { total, required } => {
                write!(
                    f,
                    "series of {total} bars is shorter than one fold ({required} bars)"
                )
            }
        }
    }
}

impl std::error::Error for PlanError {}

/// Calendar stamp of a bar's open time, in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BarStamp {
    /// Four-digit year.
    pub year: i64,
    /// Month, 1..=12.
    pub month: u32,
    /// Day of month, 1..=31.
    pub day: u32,
    /// Hour of day, 0..=23.
    pub hour: u32,
    /// Minute of hour; a multiple of 15 for bar opens.
    pub minute: u32,
}

impl fmt::Display for BarStamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute
        )
    }
}

/// One walk-forward fold: a train window immediately followed by its
/// out-of-sample test window, as half-open bar index ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fold5 {
    /// Fold number, `0..=46` for the Step 5 plan.
    pub index: usize,
    /// First train bar (inclusive).
    pub train_start: usize,
    /// End of the train window (exclusive); equals `test_start`.
    pub train_end: usize,
    /// First test bar (inclusive); equals `train_end`, so there is
    /// no gap and no overlap between train and test.
    pub test_start: usize,
    /// End of the test window (exclusive).
    pub test_end: usize,
}

impl Fold5 {
    /// Number of bars in the train window.
    pub fn train_len(&self) -> usize {
        self.train_end - self.train_start
    }

    /// Number of bars in the test window.
    pub fn test_len(&self) -> usize {
        self.test_end - self.test_start
    }

    /// Whether `bar` lies in this fold's train window.
    pub fn contains_train(&self, bar: usize) -> bool {
        (self.train_start..self.train_end).contains(&bar)
    }

    /// Whether `bar` lies in this fold's test window.
    pub fn contains_test(&self, bar: usize) -> bool {
        (self.test_start..self.test_end).contains(&bar)
    }

    /// Open-time stamp of the first train bar.
    pub fn train_start_stamp(&self) -> Option<BarStamp> {
        stamp_for_bar(self.train_start)
    }

    /// Open-time stamp of the first test bar.
    pub fn test_start_stamp(&self) -> Option<BarStamp> {
        stamp_for_bar(self.test_start)
    }

    /// Stamp of the test window's exclusive end, i.e. the open time
    /// the bar after the last test bar would have.
    pub fn test_end_stamp(&self) -> Option<BarStamp> {
        stamp_for_bar(self.test_end)
    }
}

/// A complete fold plan plus its coverage summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldPlan5 {
    /// All folds in chronological order.
    pub folds: Vec<Fold5>,
    /// Total bars in the series the plan was built for.
    pub total_bars: usize,
}

impl FoldPlan5 {
    /// Number of folds in the plan.
    pub fn fold_count(&self) -> usize {
        self.folds.len()
    }

    /// First bar covered by any test window, if there is a fold.
    pub fn first_test_start(&self) -> Option<usize> {
        self.folds.first().map(|fold| fold.test_start)
    }

    /// Exclusive end of the last test window, if there is a fold.
    pub fn last_test_end(&self) -> Option<usize> {
        self.folds.last().map(|fold| fold.test_end)
    }

    /// Total bars covered by test windows. With step equal to the
    /// test length this is `fold_count * TEST_BARS` with no double
    /// counting; for other steps overlapping tests would be counted
    /// once per covering fold.
    pub fn covered_test_bars(&self) -> usize {
        self.folds.iter().map(Fold5::test_len).sum()
    }

    /// Bars after the last test window that no fold tests. For the
    /// Step 5 plan this is 576 bars (the final 6 days).
    pub fn unused_tail_bars(&self) -> usize {
        self.total_bars - self.last_test_end().unwrap_or(0)
    }

    /// The fold whose test window contains `bar`, if any. With the
    /// Step 5 tiling at most one fold can match.
    pub fn fold_testing(&self, bar: usize) -> Option<&Fold5> {
        self.folds.iter().find(|fold| fold.contains_test(bar))
    }

    /// Checks the plan's structural invariants: folds are numbered
    /// in order, every train window immediately precedes its test
    /// window with the configured lengths, fold starts advance by
    /// exactly the step, and no window runs past the series end.
    /// Returns `false` rather than panicking on any violation.
    pub fn check_invariants(&self, train: usize, test: usize, step: usize) -> bool {
        self.folds.iter().enumerate().all(|(position, fold)| {
            fold.index == position
                && fold.train_start == position * step
                && fold.train_len() == train
                && fold.test_len() == test
                && fold.train_end == fold.test_start
                && fold.test_end <= self.total_bars
        })
    }
}

/// Number of folds for a series of `total` bars, or 0 when not even
/// one train-plus-test window fits or a length is zero.
///
/// Formula: `floor((total - train - test) / step) + 1`.
pub fn fold_count(total: usize, train: usize, test: usize, step: usize) -> usize {
    if train == 0 || test == 0 || step == 0 || total < train + test {
        return 0;
    }
    (total - train - test) / step + 1
}

/// Builds the Step 5 plan: [`TOTAL_BARS`] bars, train
/// [`TRAIN_BARS`], test [`TEST_BARS`], step [`STEP_BARS`], yielding
/// [`EXPECTED_FOLDS`] folds. Infallible because the constants are
/// known to fit; the generic builder is [`build_plan_for`].
pub fn build_plan() -> FoldPlan5 {
    build_plan_for(TOTAL_BARS, TRAIN_BARS, TEST_BARS, STEP_BARS)
        .expect("Step 5 constants always form a valid plan")
}

/// Builds a rolling walk-forward plan for arbitrary sizes.
///
/// Fold `k` trains on `k*step .. k*step + train` and tests on the
/// immediately following `test` bars. Returns [`PlanError`] instead
/// of an empty plan when no fold fits, so a mis-sized series fails
/// loudly rather than silently producing zero folds.
pub fn build_plan_for(
    total: usize,
    train: usize,
    test: usize,
    step: usize,
) -> Result<FoldPlan5, PlanError> {
    if train == 0 || test == 0 || step == 0 {
        return Err(PlanError::ZeroLength);
    }
    if total < train + test {
        return Err(PlanError::SeriesTooShort {
            total,
            required: train + test,
        });
    }
    let count = fold_count(total, train, test, step);
    let folds = (0..count)
        .map(|index| {
            let train_start = index * step;
            let test_start = train_start + train;
            Fold5 {
                index,
                train_start,
                train_end: test_start,
                test_start,
                test_end: test_start + test,
            }
        })
        .collect();
    Ok(FoldPlan5 {
        folds,
        total_bars: total,
    })
}

/// Open-time stamp of `bar` in the recorded series, or `None` when
/// `bar` is past the exclusive end ([`TOTAL_BARS`]). The end itself
/// is accepted so half-open window ends can be stamped: bar 35,040
/// stamps as 2026-12-01 00:00, the moment after the last recorded
/// bar (2026-11-30 23:45) closes.
pub fn stamp_for_bar(bar: usize) -> Option<BarStamp> {
    if bar > TOTAL_BARS {
        return None;
    }
    let days = (bar / BARS_PER_DAY) as i64;
    let minute_of_day = (bar % BARS_PER_DAY) * BAR_MINUTES;
    let (year, month, day) = civil_from_days(days_from_civil(START_DATE) + days);
    Some(BarStamp {
        year,
        month,
        day,
        hour: (minute_of_day / 60) as u32,
        minute: (minute_of_day % 60) as u32,
    })
}

/// Days from 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn days_from_civil((year, month, day): (i64, u32, u32)) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 } as i64;
    let day_of_year = (153 * month_prime + 2) / 5 + day as i64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Civil date for a day count from 1970-01-01 (inverse of
/// [`days_from_civil`]).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step5_plan_has_47_folds() {
        let plan = build_plan();
        assert_eq!(plan.fold_count(), EXPECTED_FOLDS);
        assert_eq!(fold_count(TOTAL_BARS, TRAIN_BARS, TEST_BARS, STEP_BARS), 47);
        assert!(plan.check_invariants(TRAIN_BARS, TEST_BARS, STEP_BARS));
    }

    #[test]
    fn first_and_last_fold_indices() {
        let plan = build_plan();
        let first = plan.folds.first().expect("plan is non-empty");
        assert_eq!(
            (
                first.index,
                first.train_start,
                first.train_end,
                first.test_end
            ),
            (0, 0, 2_880, 3_552)
        );
        let last = plan.folds.last().expect("plan is non-empty");
        assert_eq!(
            (last.index, last.train_start, last.train_end, last.test_end),
            (46, 30_912, 33_792, 34_464)
        );
    }

    #[test]
    fn test_windows_tile_without_overlap_or_gap() {
        let plan = build_plan();
        for pair in plan.folds.windows(2) {
            assert_eq!(pair[0].test_end, pair[1].test_start);
            assert_eq!(pair[1].train_start - pair[0].train_start, STEP_BARS);
        }
        assert_eq!(plan.first_test_start(), Some(2_880));
        assert_eq!(plan.last_test_end(), Some(34_464));
        assert_eq!(plan.covered_test_bars(), 47 * TEST_BARS);
    }

    #[test]
    fn unused_tail_is_final_six_days() {
        let plan = build_plan();
        assert_eq!(plan.unused_tail_bars(), 576);
        assert_eq!(plan.unused_tail_bars(), 6 * BARS_PER_DAY);
        // No fold tests the tail, and the first train month is untested.
        assert!(plan.fold_testing(TOTAL_BARS - 1).is_none());
        assert!(plan.fold_testing(0).is_none());
        assert_eq!(plan.fold_testing(2_880).map(|fold| fold.index), Some(0));
        assert_eq!(plan.fold_testing(34_463).map(|fold| fold.index), Some(46));
    }

    #[test]
    fn fold_date_stamps_match_calendar() {
        let plan = build_plan();
        let first = plan.folds.first().expect("plan is non-empty");
        assert_eq!(
            first.train_start_stamp().unwrap().to_string(),
            "2025-12-01 00:00"
        );
        assert_eq!(
            first.test_start_stamp().unwrap().to_string(),
            "2025-12-31 00:00"
        );
        assert_eq!(
            first.test_end_stamp().unwrap().to_string(),
            "2026-01-07 00:00"
        );
        let last = plan.folds.last().expect("plan is non-empty");
        assert_eq!(
            last.train_start_stamp().unwrap().to_string(),
            "2026-10-19 00:00"
        );
        assert_eq!(
            last.test_start_stamp().unwrap().to_string(),
            "2026-11-18 00:00"
        );
        assert_eq!(
            last.test_end_stamp().unwrap().to_string(),
            "2026-11-25 00:00"
        );
    }

    #[test]
    fn series_end_stamps_and_bounds() {
        assert_eq!(stamp_for_bar(0).unwrap().to_string(), "2025-12-01 00:00");
        assert_eq!(stamp_for_bar(1).unwrap().to_string(), "2025-12-01 00:15");
        assert_eq!(
            stamp_for_bar(TOTAL_BARS - 1).unwrap().to_string(),
            "2026-11-30 23:45"
        );
        assert_eq!(
            stamp_for_bar(TOTAL_BARS).unwrap().to_string(),
            "2026-12-01 00:00"
        );
        assert!(stamp_for_bar(TOTAL_BARS + 1).is_none());
    }

    #[test]
    fn train_and_test_never_overlap_within_a_fold() {
        let plan = build_plan();
        for fold in &plan.folds {
            assert_eq!(fold.train_len(), TRAIN_BARS);
            assert_eq!(fold.test_len(), TEST_BARS);
            assert!(!fold.contains_test(fold.train_end - 1));
            assert!(!fold.contains_train(fold.test_start));
        }
    }

    #[test]
    fn invalid_sizes_fail_loudly() {
        assert_eq!(
            build_plan_for(TOTAL_BARS, 0, TEST_BARS, STEP_BARS),
            Err(PlanError::ZeroLength)
        );
        assert_eq!(
            build_plan_for(3_000, TRAIN_BARS, TEST_BARS, STEP_BARS),
            Err(PlanError::SeriesTooShort {
                total: 3_000,
                required: TRAIN_BARS + TEST_BARS,
            })
        );
        assert_eq!(fold_count(3_000, TRAIN_BARS, TEST_BARS, STEP_BARS), 0);
        // Exactly one fold fits when total == train + test.
        let single = build_plan_for(TRAIN_BARS + TEST_BARS, TRAIN_BARS, TEST_BARS, STEP_BARS)
            .expect("one fold fits exactly");
        assert_eq!(single.fold_count(), 1);
        assert_eq!(single.unused_tail_bars(), 0);
    }
}
