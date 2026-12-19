//! Rolling walk-forward fold plan for Step 4 recorded-data backtests.
//!
//! This module only computes index ranges. It performs no fitting, no
//! evaluation, and no I/O, and it makes no claim about the profitability
//! or accuracy of any strategy evaluated with these folds.
//!
//! The Step 4 plan is a rolling (fixed-length) split over 15-minute
//! candles: train on 30 days, test on the following 7 days, then step
//! both windows forward by 7 days and repeat. At 96 candles per day that
//! is a 2,880-candle train window, a 672-candle test window, and a
//! 672-candle step. Over the recorded 8,736-candle BTCUSDT series this
//! yields 8 complete folds and leaves a 480-candle tail unused, because
//! a ninth test window would run past the end of the data.
//!
//! All ranges are half-open candle indices: `start` is inclusive and
//! `end` is exclusive. Each fold's test window starts exactly where its
//! train window ends, so parameter selection on the train window can
//! never see a test candle (no look-ahead at the split level). A final
//! partial test window is never emitted: folds are only planned when
//! the full test window fits inside the series.

use std::fmt;
use std::ops::Range;

/// Candles per day for a 15-minute interval: `24 * 60 / 15`.
pub const CANDLES_PER_DAY_15M: usize = 96;

/// Step 4 train length in days.
pub const STEP4_TRAIN_DAYS: usize = 30;

/// Step 4 test length in days.
pub const STEP4_TEST_DAYS: usize = 7;

/// Step 4 step length in days (equal to the test length, so successive
/// test windows tile without overlap or gaps).
pub const STEP4_STEP_DAYS: usize = 7;

/// Why a fold plan could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldPlanError {
    /// Train, test, or step length was zero candles.
    ZeroLength,
    /// The candle interval does not divide a day evenly, or is zero.
    InvalidIntervalMinutes,
    /// A length computation overflowed `usize`.
    Overflow,
}

impl fmt::Display for FoldPlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroLength => write!(f, "train, test, and step must be non-zero"),
            Self::InvalidIntervalMinutes => {
                write!(f, "interval minutes must be non-zero and divide 1440")
            }
            Self::Overflow => write!(f, "fold plan length overflowed usize"),
        }
    }
}

impl std::error::Error for FoldPlanError {}

/// Lengths of a rolling fold plan, in candles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldPlanConfig {
    /// Candles in each (fixed-length) train window.
    pub train_candles: usize,
    /// Candles in each test window.
    pub test_candles: usize,
    /// Candles both windows advance between successive folds.
    pub step_candles: usize,
}

impl FoldPlanConfig {
    /// Builds a config from candle counts, rejecting zero lengths.
    pub fn new(
        train_candles: usize,
        test_candles: usize,
        step_candles: usize,
    ) -> Result<Self, FoldPlanError> {
        if train_candles == 0 || test_candles == 0 || step_candles == 0 {
            return Err(FoldPlanError::ZeroLength);
        }
        Ok(Self {
            train_candles,
            test_candles,
            step_candles,
        })
    }

    /// Builds a config from day counts at a given candle interval.
    pub fn from_days(
        train_days: usize,
        test_days: usize,
        step_days: usize,
        interval_minutes: usize,
    ) -> Result<Self, FoldPlanError> {
        let per_day = candles_per_day(interval_minutes)?;
        let scale = |days: usize| days.checked_mul(per_day).ok_or(FoldPlanError::Overflow);
        Self::new(scale(train_days)?, scale(test_days)?, scale(step_days)?)
    }

    /// The Step 4 plan: train 30d / test 7d / step 7d on 15m candles.
    pub fn step4() -> Self {
        Self {
            train_candles: STEP4_TRAIN_DAYS * CANDLES_PER_DAY_15M,
            test_candles: STEP4_TEST_DAYS * CANDLES_PER_DAY_15M,
            step_candles: STEP4_STEP_DAYS * CANDLES_PER_DAY_15M,
        }
    }

    /// Candles spanned by one fold, train plus test.
    pub fn fold_span(&self) -> Option<usize> {
        self.train_candles.checked_add(self.test_candles)
    }
}

/// Candles per day for an interval that divides a day evenly.
pub fn candles_per_day(interval_minutes: usize) -> Result<usize, FoldPlanError> {
    const MINUTES_PER_DAY: usize = 24 * 60;
    if interval_minutes == 0 || !MINUTES_PER_DAY.is_multiple_of(interval_minutes) {
        return Err(FoldPlanError::InvalidIntervalMinutes);
    }
    Ok(MINUTES_PER_DAY / interval_minutes)
}

/// One rolling fold: a train window immediately followed by its test
/// window. `index` is zero-based in chronological order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fold {
    /// Zero-based fold number.
    pub index: usize,
    /// Half-open train candle range (in-sample, selection only).
    pub train: Range<usize>,
    /// Half-open test candle range (out-of-sample evaluation).
    pub test: Range<usize>,
}

impl Fold {
    /// True when the test window starts exactly at the train end, so
    /// no candle is shared and none is skipped between the windows.
    pub fn is_contiguous(&self) -> bool {
        self.train.end == self.test.start
    }
}

/// Number of complete folds that fit in `total_candles`.
///
/// Zero when even one train-plus-test span does not fit. This is the
/// closed form of [`plan_folds`]: the first fold needs
/// `train + test` candles and each further fold needs `step` more.
pub fn fold_count(config: &FoldPlanConfig, total_candles: usize) -> usize {
    let Some(span) = config.fold_span() else {
        return 0;
    };
    if total_candles < span {
        return 0;
    }
    1 + (total_candles - span) / config.step_candles
}

/// Plans every complete rolling fold over `total_candles` candles.
///
/// Fold `k` trains on `[k*step, k*step + train)` and tests on
/// `[k*step + train, k*step + train + test)`. Returns an empty vector
/// when no complete fold fits; never emits a partial test window.
pub fn plan_folds(config: &FoldPlanConfig, total_candles: usize) -> Vec<Fold> {
    let count = fold_count(config, total_candles);
    let mut folds = Vec::with_capacity(count);
    for index in 0..count {
        // index < count guarantees these ends fit within total_candles,
        // so the additions cannot overflow.
        let train_start = index * config.step_candles;
        let train_end = train_start + config.train_candles;
        let test_end = train_end + config.test_candles;
        folds.push(Fold {
            index,
            train: train_start..train_end,
            test: train_end..test_end,
        });
    }
    folds
}

/// Candles after the last fold's test end that no fold uses.
///
/// For the Step 4 plan over 8,736 candles this is 480: the recorded
/// tail is shorter than a full 7-day test window plus its step, so it
/// is reported as unused rather than silently forming a short fold.
/// When no fold fits, the whole series is unused.
pub fn unused_tail_candles(config: &FoldPlanConfig, total_candles: usize) -> usize {
    match plan_folds(config, total_candles).last() {
        Some(last) => total_candles - last.test.end,
        None => total_candles,
    }
}

/// Total out-of-sample candles covered by all folds' test windows.
///
/// With step equal to test length (the Step 4 plan) the test windows
/// tile contiguously, so this is also the length of the single covered
/// out-of-sample span.
pub fn oos_candle_count(config: &FoldPlanConfig, total_candles: usize) -> usize {
    fold_count(config, total_candles) * config.test_candles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step4_config_is_30d_7d_7d_at_96_candles_per_day() {
        let config = FoldPlanConfig::step4();
        assert_eq!(config.train_candles, 2_880);
        assert_eq!(config.test_candles, 672);
        assert_eq!(config.step_candles, 672);
        assert_eq!(config.fold_span(), Some(3_552));
    }

    #[test]
    fn recorded_series_yields_eight_folds() {
        let config = FoldPlanConfig::step4();
        assert_eq!(fold_count(&config, 8_736), 8);
        let folds = plan_folds(&config, 8_736);
        assert_eq!(folds.len(), 8);
        assert_eq!(folds[0].train, 0..2_880);
        assert_eq!(folds[0].test, 2_880..3_552);
        assert_eq!(folds[7].train, 4_704..7_584);
        assert_eq!(folds[7].test, 7_584..8_256);
    }

    #[test]
    fn unused_tail_and_oos_coverage_for_recorded_series() {
        let config = FoldPlanConfig::step4();
        assert_eq!(unused_tail_candles(&config, 8_736), 480);
        assert_eq!(oos_candle_count(&config, 8_736), 8 * 672);
    }

    #[test]
    fn folds_are_contiguous_and_test_windows_tile() {
        let config = FoldPlanConfig::step4();
        let folds = plan_folds(&config, 8_736);
        for (position, fold) in folds.iter().enumerate() {
            assert_eq!(fold.index, position);
            assert!(fold.is_contiguous());
            assert_eq!(fold.train.end - fold.train.start, 2_880);
            assert_eq!(fold.test.end - fold.test.start, 672);
        }
        for pair in folds.windows(2) {
            // Step == test length: next test starts where this one ends.
            assert_eq!(pair[0].test.end, pair[1].test.start);
            assert_eq!(pair[1].train.start - pair[0].train.start, 672);
        }
    }

    #[test]
    fn exact_fit_and_one_candle_short() {
        let config = FoldPlanConfig::step4();
        assert_eq!(fold_count(&config, 3_552), 1);
        assert_eq!(fold_count(&config, 3_551), 0);
        assert!(plan_folds(&config, 3_551).is_empty());
        assert_eq!(unused_tail_candles(&config, 3_551), 3_551);
        // One full step beyond the first fold admits a second fold.
        assert_eq!(fold_count(&config, 3_552 + 672), 2);
        assert_eq!(fold_count(&config, 3_552 + 671), 1);
    }

    #[test]
    fn from_days_matches_step4_and_validates_interval() {
        let config = FoldPlanConfig::from_days(30, 7, 7, 15).expect("valid plan");
        assert_eq!(config, FoldPlanConfig::step4());
        assert_eq!(candles_per_day(15), Ok(96));
        assert_eq!(candles_per_day(60), Ok(24));
        assert_eq!(
            candles_per_day(7),
            Err(FoldPlanError::InvalidIntervalMinutes)
        );
        assert_eq!(
            candles_per_day(0),
            Err(FoldPlanError::InvalidIntervalMinutes)
        );
    }

    #[test]
    fn zero_lengths_are_rejected() {
        assert_eq!(
            FoldPlanConfig::new(0, 672, 672),
            Err(FoldPlanError::ZeroLength)
        );
        assert_eq!(
            FoldPlanConfig::new(2_880, 0, 672),
            Err(FoldPlanError::ZeroLength)
        );
        assert_eq!(
            FoldPlanConfig::from_days(30, 7, 0, 15),
            Err(FoldPlanError::ZeroLength)
        );
    }

    #[test]
    fn overlapping_step_smaller_than_test_still_plans() {
        // A step shorter than the test window is legal; test windows
        // then overlap, which callers must account for when compounding.
        let config = FoldPlanConfig::new(100, 50, 25).expect("valid plan");
        let folds = plan_folds(&config, 200);
        assert_eq!(folds.len(), 3);
        assert_eq!(folds[2].train, 50..150);
        assert_eq!(folds[2].test, 150..200);
        assert_eq!(unused_tail_candles(&config, 200), 0);
    }
}
