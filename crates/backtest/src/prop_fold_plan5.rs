//! Property checks for the Step 5 walk-forward fold plan.
//!
//! The Step 5 dataset is 35,040 recorded BTCUSDT 15-minute candles
//! (2025-12-01..2026-11-30). The walk-forward scheme trains on 30 days,
//! tests on the following 7 days, then steps forward 7 days, which yields
//! exactly 47 folds and leaves a 576-bar (6-day) unused tail.
//!
//! Properties pinned here: exactly [`EXPECTED_FOLDS`] folds, test windows
//! contiguous and non-overlapping (no candle scored out-of-sample twice),
//! and every train window strictly before its test window (selection cannot
//! see the bars it is judged on). This pins evaluation geometry only; it
//! says nothing about strategy performance.

use std::fmt;

/// 15-minute bars in one day.
pub const BARS_PER_DAY: usize = 96;
/// Train window length: 30 days of 15-minute bars.
pub const TRAIN_BARS: usize = 30 * BARS_PER_DAY;
/// Test window length: 7 days of 15-minute bars.
pub const TEST_BARS: usize = 7 * BARS_PER_DAY;
/// Step between folds: 7 days, equal to test length (hence contiguity).
pub const STEP_BARS: usize = 7 * BARS_PER_DAY;
/// Candles in the recorded 12-month Step 5 dataset.
pub const TOTAL_CANDLES_12M: usize = 35_040;
/// Folds the Step 5 scheme produces over [`TOTAL_CANDLES_12M`] candles.
pub const EXPECTED_FOLDS: usize = 47;
/// Bars after the last test window that no fold uses (6 days).
pub const UNUSED_TAIL_BARS: usize = 576;

/// One walk-forward fold: half-open `[start, end)` candle index ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldWindow {
    pub index: usize,
    pub train_start: usize,
    pub train_end: usize,
    pub test_start: usize,
    pub test_end: usize,
}

impl FoldWindow {
    /// Number of train candles in this fold.
    pub fn train_len(&self) -> usize {
        self.train_end.saturating_sub(self.train_start)
    }

    /// Number of test candles in this fold.
    pub fn test_len(&self) -> usize {
        self.test_end.saturating_sub(self.test_start)
    }

    /// True when the whole train window ends at or before the test window
    /// starts, so no test candle can influence train-time selection.
    pub fn train_before_test(&self) -> bool {
        self.train_start < self.train_end
            && self.train_end <= self.test_start
            && self.test_start < self.test_end
    }
}

/// Why a fold plan failed validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldPlanError {
    EmptyPlan,
    WrongFoldCount {
        expected: usize,
        actual: usize,
    },
    BadIndex {
        position: usize,
        stored: usize,
    },
    /// A fold's train window is not strictly before its test window, or a
    TrainNotBeforeTest {
        index: usize,
    },
    OutOfBounds {
        index: usize,
        total_candles: usize,
    },
    /// A test window does not start exactly where the previous one ended:
    TestNotContiguous {
        index: usize,
        previous_test_end: usize,
        test_start: usize,
    },
    WrongWindowLength {
        index: usize,
        train_len: usize,
        test_len: usize,
    },
}

impl fmt::Display for FoldPlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPlan => write!(f, "fold plan is empty"),
            Self::WrongFoldCount { expected, actual } => {
                write!(f, "expected {expected} folds, found {actual}")
            }
            Self::BadIndex { position, stored } => {
                write!(f, "fold at position {position} carries index {stored}")
            }
            Self::TrainNotBeforeTest { index } => {
                write!(f, "fold {index}: train window is not before test window")
            }
            Self::OutOfBounds {
                index,
                total_candles,
            } => write!(
                f,
                "fold {index} extends past dataset of {total_candles} candles"
            ),
            Self::TestNotContiguous {
                index,
                previous_test_end,
                test_start,
            } => write!(
                f,
                "fold {index}: test starts at {test_start}, previous test ended at {previous_test_end}"
            ),
            Self::WrongWindowLength {
                index,
                train_len,
                test_len,
            } => write!(
                f,
                "fold {index}: train_len {train_len}, test_len {test_len}, expected {TRAIN_BARS}/{TEST_BARS}"
            ),
        }
    }
}

impl std::error::Error for FoldPlanError {}

/// Build walk-forward folds over `total_candles` candles: first fold trains
/// on `[0, train_bars)`, tests on the next `test_bars`, later folds shift by
/// `step_bars`. A trailing partial test window is dropped, never scored
/// short. Empty vec if any window/step size is zero.
pub fn plan_folds(
    total_candles: usize,
    train_bars: usize,
    test_bars: usize,
    step_bars: usize,
) -> Vec<FoldWindow> {
    if train_bars == 0 || test_bars == 0 || step_bars == 0 {
        return Vec::new();
    }
    let mut folds = Vec::new();
    let mut train_start = 0usize;
    loop {
        let Some(train_end) = train_start.checked_add(train_bars) else {
            break;
        };
        let Some(test_end) = train_end.checked_add(test_bars) else {
            break;
        };
        if test_end > total_candles {
            break;
        }
        folds.push(FoldWindow {
            index: folds.len(),
            train_start,
            train_end,
            test_start: train_end,
            test_end,
        });
        let Some(next) = train_start.checked_add(step_bars) else {
            break;
        };
        train_start = next;
    }
    folds
}

/// True when every fold's train window lies strictly before its test window.
pub fn all_train_before_test(folds: &[FoldWindow]) -> bool {
    folds.iter().all(FoldWindow::train_before_test)
}

/// True when each test window starts exactly where the previous one ended:
/// no unscored gaps between folds.
pub fn test_windows_contiguous(folds: &[FoldWindow]) -> bool {
    folds
        .windows(2)
        .all(|pair| pair[1].test_start == pair[0].test_end)
}

/// True when no two test windows share a candle.
pub fn test_windows_non_overlapping(folds: &[FoldWindow]) -> bool {
    folds
        .windows(2)
        .all(|pair| pair[1].test_start >= pair[0].test_end)
}

/// A fold plan together with the dataset length it was built for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldPlan5 {
    total_candles: usize,
    folds: Vec<FoldWindow>,
}

impl FoldPlan5 {
    /// Plan folds for an arbitrary dataset length using the Step 5 window
    /// sizes (train 30d, test 7d, step 7d).
    pub fn new(total_candles: usize) -> Self {
        Self {
            total_candles,
            folds: plan_folds(total_candles, TRAIN_BARS, TEST_BARS, STEP_BARS),
        }
    }

    /// The canonical Step 5 plan over the recorded 12-month dataset.
    pub fn step5() -> Self {
        Self::new(TOTAL_CANDLES_12M)
    }

    /// Wrap externally built folds so they can be validated.
    pub fn from_folds(total_candles: usize, folds: Vec<FoldWindow>) -> Self {
        Self {
            total_candles,
            folds,
        }
    }

    /// Dataset length this plan was built for.
    pub fn total_candles(&self) -> usize {
        self.total_candles
    }

    /// The folds, in chronological order.
    pub fn folds(&self) -> &[FoldWindow] {
        &self.folds
    }

    /// Number of folds in the plan.
    pub fn len(&self) -> usize {
        self.folds.len()
    }

    /// True when the plan contains no folds.
    pub fn is_empty(&self) -> bool {
        self.folds.is_empty()
    }

    /// Candles after the last test window that no fold scores
    /// ([`UNUSED_TAIL_BARS`] for Step 5; whole dataset if plan is empty).
    pub fn unused_tail_bars(&self) -> usize {
        match self.folds.last() {
            Some(last) => self.total_candles.saturating_sub(last.test_end),
            None => self.total_candles,
        }
    }

    /// Check the structural properties: sequential indices, train strictly
    /// before test, windows inside the dataset, and test windows contiguous
    /// (which also makes them non-overlapping).
    pub fn validate(&self) -> Result<(), FoldPlanError> {
        if self.folds.is_empty() {
            return Err(FoldPlanError::EmptyPlan);
        }
        for (position, fold) in self.folds.iter().enumerate() {
            if fold.index != position {
                return Err(FoldPlanError::BadIndex {
                    position,
                    stored: fold.index,
                });
            }
            if !fold.train_before_test() {
                return Err(FoldPlanError::TrainNotBeforeTest { index: fold.index });
            }
            if fold.test_end > self.total_candles {
                return Err(FoldPlanError::OutOfBounds {
                    index: fold.index,
                    total_candles: self.total_candles,
                });
            }
        }
        for pair in self.folds.windows(2) {
            if pair[1].test_start != pair[0].test_end {
                return Err(FoldPlanError::TestNotContiguous {
                    index: pair[1].index,
                    previous_test_end: pair[0].test_end,
                    test_start: pair[1].test_start,
                });
            }
        }
        Ok(())
    }

    /// Check the full Step 5 contract: structural properties plus exactly
    /// [`EXPECTED_FOLDS`] folds of [`TRAIN_BARS`]/[`TEST_BARS`] each.
    pub fn validate_step5(&self) -> Result<(), FoldPlanError> {
        self.validate()?;
        if self.folds.len() != EXPECTED_FOLDS {
            return Err(FoldPlanError::WrongFoldCount {
                expected: EXPECTED_FOLDS,
                actual: self.folds.len(),
            });
        }
        for fold in &self.folds {
            if fold.train_len() != TRAIN_BARS || fold.test_len() != TEST_BARS {
                return Err(FoldPlanError::WrongWindowLength {
                    index: fold.index,
                    train_len: fold.train_len(),
                    test_len: fold.test_len(),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step5_plan_has_exactly_47_folds() {
        let plan = FoldPlan5::step5();
        assert_eq!(plan.len(), EXPECTED_FOLDS);
        assert_eq!(plan.len(), 47);
        assert!(!plan.is_empty());
        assert_eq!(plan.total_candles(), 35_040);
        assert_eq!(plan.validate_step5(), Ok(()));
    }

    #[test]
    fn first_and_last_fold_boundaries_are_exact() {
        let plan = FoldPlan5::step5();
        let first = plan.folds()[0];
        assert_eq!(
            first,
            FoldWindow {
                index: 0,
                train_start: 0,
                train_end: 2_880,
                test_start: 2_880,
                test_end: 3_552,
            }
        );
        let last = plan.folds()[46];
        assert_eq!(last.index, 46);
        assert_eq!(last.train_start, 46 * STEP_BARS);
        assert_eq!(last.test_end, 34_464);
        assert_eq!(plan.unused_tail_bars(), UNUSED_TAIL_BARS);
        assert_eq!(plan.unused_tail_bars(), 6 * BARS_PER_DAY);
    }

    #[test]
    fn test_windows_are_contiguous_with_no_gaps() {
        let plan = FoldPlan5::step5();
        assert!(test_windows_contiguous(plan.folds()));
        for pair in plan.folds().windows(2) {
            assert_eq!(pair[1].test_start, pair[0].test_end);
            assert_eq!(pair[1].train_start, pair[0].train_start + STEP_BARS);
        }
        // Contiguous test windows tile one unbroken out-of-sample span.
        let first = plan.folds()[0];
        let last = plan.folds()[46];
        assert_eq!(last.test_end - first.test_start, 47 * TEST_BARS);
    }

    #[test]
    fn test_windows_never_overlap() {
        let plan = FoldPlan5::step5();
        assert!(test_windows_non_overlapping(plan.folds()));
        // Pairwise, not just neighbours: no candle is scored twice.
        for (i, a) in plan.folds().iter().enumerate() {
            for b in &plan.folds()[i + 1..] {
                assert!(a.test_end <= b.test_start);
            }
        }
    }

    #[test]
    fn train_is_strictly_before_test_in_every_fold() {
        let plan = FoldPlan5::step5();
        assert!(all_train_before_test(plan.folds()));
        for fold in plan.folds() {
            assert_eq!(fold.train_len(), TRAIN_BARS);
            assert_eq!(fold.test_len(), TEST_BARS);
            assert!(fold.train_end <= fold.test_start);
            // Selection sees only bars before the first scored bar.
            assert!(fold.train_end - 1 < fold.test_start);
        }
    }

    #[test]
    fn shorter_dataset_yields_fewer_folds_and_drops_partial_tail() {
        // Exactly one fold fits: 30d train + 7d test.
        let one = FoldPlan5::new(TRAIN_BARS + TEST_BARS);
        assert_eq!(one.len(), 1);
        assert_eq!(one.unused_tail_bars(), 0);
        // One bar short of a full test window: no fold is scored short.
        let none = FoldPlan5::new(TRAIN_BARS + TEST_BARS - 1);
        assert!(none.is_empty());
        assert_eq!(none.validate(), Err(FoldPlanError::EmptyPlan));
        // Step 4's 3-month span (Sep-Nov, 8,736 bars) gives 8 folds.
        assert_eq!(FoldPlan5::new(8_736).len(), 8);
    }

    #[test]
    fn degenerate_parameters_produce_no_folds() {
        assert!(plan_folds(TOTAL_CANDLES_12M, 0, TEST_BARS, STEP_BARS).is_empty());
        assert!(plan_folds(TOTAL_CANDLES_12M, TRAIN_BARS, 0, STEP_BARS).is_empty());
        assert!(plan_folds(TOTAL_CANDLES_12M, TRAIN_BARS, TEST_BARS, 0).is_empty());
        assert!(plan_folds(0, TRAIN_BARS, TEST_BARS, STEP_BARS).is_empty());
    }

    #[test]
    fn validate_rejects_gap_overlap_and_lookahead() {
        let good = FoldPlan5::step5();

        let mut gapped = good.folds().to_vec();
        gapped[3].test_start += 1;
        gapped[3].test_end += 1;
        let plan = FoldPlan5::from_folds(TOTAL_CANDLES_12M, gapped);
        assert!(matches!(
            plan.validate(),
            Err(FoldPlanError::TestNotContiguous { index: 3, .. })
        ));

        let mut overlapping = good.folds().to_vec();
        overlapping[3].test_start -= 1;
        let plan = FoldPlan5::from_folds(TOTAL_CANDLES_12M, overlapping);
        assert!(plan.validate().is_err());
        assert!(!test_windows_non_overlapping(plan.folds()));

        let mut lookahead = good.folds().to_vec();
        lookahead[0].train_end = lookahead[0].test_start + 1;
        let plan = FoldPlan5::from_folds(TOTAL_CANDLES_12M, lookahead);
        assert_eq!(
            plan.validate(),
            Err(FoldPlanError::TrainNotBeforeTest { index: 0 })
        );
    }

    #[test]
    fn validate_step5_rejects_wrong_fold_count() {
        // A structurally sound but shorter plan is not the Step 5 plan.
        let short = FoldPlan5::new(8_736);
        assert_eq!(short.validate(), Ok(()));
        assert_eq!(
            short.validate_step5(),
            Err(FoldPlanError::WrongFoldCount {
                expected: 47,
                actual: 8,
            })
        );
    }
}
