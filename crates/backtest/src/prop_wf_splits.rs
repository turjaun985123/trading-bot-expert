//! Property-style tests that walk-forward fold ranges never leak.
//!
//! Standalone, std-only, pure index arithmetic: no I/O, no fitting, no
//! evaluation, no profitability or accuracy claim. Core invariant: within
//! every fold the train range (selection, in-sample) and test range
//! (out-of-sample) are disjoint and ordered, so selection never sees a
//! test candle; a train range also never touches its own or any later
//! fold's test range. Rolling exception: a later fold's train may include
//! an earlier fold's test candles (past data by then). Step 4 shape is
//! train 30d / test 7d / step 7d on 15m candles: 2,880 / 672 / 672,
//! yielding 8 folds over 8,736 recorded candles. Ranges are half-open.

use std::ops::Range;

/// Step 4 train length in candles (30 days at 96 candles/day).
pub const STEP4_TRAIN_CANDLES: usize = 2_880;
/// Step 4 test length in candles (7 days at 96 candles/day).
pub const STEP4_TEST_CANDLES: usize = 672;
/// Step 4 step length in candles (7 days, equal to the test length).
pub const STEP4_STEP_CANDLES: usize = 672;

/// Deterministic LCG for property cases; same seed, same cases anywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lcg {
    /// Current generator state.
    pub state: u64,
}

impl Lcg {
    /// Creates a generator from `seed` (zero is remapped, non-degenerate).
    pub fn new(seed: u64) -> Self {
        let state = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self { state }
    }

    /// Advances the generator and returns the next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let mut value = self.state;
        value ^= value >> 33;
        value = value.wrapping_mul(0xff51_afd7_ed55_8ccd);
        value ^ (value >> 33)
    }

    /// Returns a value in `0..bound`, or `0` when `bound` is zero.
    pub fn next_below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        let bound_u64 = u64::try_from(bound).unwrap_or(u64::MAX);
        usize::try_from(self.next_u64() % bound_u64).unwrap_or(0)
    }
}

/// Lengths describing a rolling walk-forward split, in candles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitSpec {
    /// Total candles available.
    pub total: usize,
    /// Candles in each train window.
    pub train_len: usize,
    /// Candles in each test window.
    pub test_len: usize,
    /// Candles both windows advance between successive folds.
    pub step: usize,
    /// Embargo candles between train end and test start (may be zero).
    pub gap: usize,
}

impl SplitSpec {
    /// Builds a spec, rejecting zero train, test, or step lengths.
    pub fn new(total: usize, train: usize, test: usize, step: usize, gap: usize) -> Option<Self> {
        if train == 0 || test == 0 || step == 0 {
            return None;
        }
        Some(Self {
            total,
            train_len: train,
            test_len: test,
            step,
            gap,
        })
    }

    /// The Step 4 spec (30d / 7d / 7d, no gap) over `total` candles.
    pub fn step4(total: usize) -> Self {
        Self {
            total,
            train_len: STEP4_TRAIN_CANDLES,
            test_len: STEP4_TEST_CANDLES,
            step: STEP4_STEP_CANDLES,
            gap: 0,
        }
    }

    /// Closed-form number of complete folds that fit in `total`.
    pub fn expected_fold_count(&self) -> usize {
        let span = self
            .train_len
            .checked_add(self.gap)
            .and_then(|partial| partial.checked_add(self.test_len));
        match span {
            Some(s) if self.total >= s && self.step > 0 => 1 + (self.total - s) / self.step,
            _ => 0,
        }
    }
}

/// One fold: a train range, an optional gap, then a test range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldRanges {
    /// Zero-based fold number in chronological order.
    pub index: usize,
    /// Half-open in-sample range used for parameter selection only.
    pub train: Range<usize>,
    /// Half-open out-of-sample range used for evaluation only.
    pub test: Range<usize>,
}

impl FoldRanges {
    /// True when train and test share no candle and train comes first.
    pub fn is_leak_free(&self) -> bool {
        !ranges_overlap(&self.train, &self.test) && self.train.end <= self.test.start
    }
}

/// True when two half-open ranges share an index; empty overlaps nothing.
pub fn ranges_overlap(left: &Range<usize>, right: &Range<usize>) -> bool {
    if left.start >= left.end || right.start >= right.end {
        return false;
    }
    left.start < right.end && right.start < left.end
}

/// Plans every complete fold for `spec`; never a partial test window.
pub fn plan_splits(spec: &SplitSpec) -> Vec<FoldRanges> {
    let mut folds = Vec::new();
    if spec.train_len == 0 || spec.test_len == 0 || spec.step == 0 {
        return folds;
    }
    let mut train_start = 0_usize;
    while let Some((train_end, test_start, test_end)) = train_start
        .checked_add(spec.train_len)
        .and_then(|train_end| {
            train_end
                .checked_add(spec.gap)
                .map(|test_start| (train_end, test_start))
        })
        .and_then(|(train_end, test_start)| {
            test_start
                .checked_add(spec.test_len)
                .map(|test_end| (train_end, test_start, test_end))
        })
    {
        if test_end > spec.total {
            break;
        }
        folds.push(FoldRanges {
            index: folds.len(),
            train: train_start..train_end,
            test: test_start..test_end,
        });
        let Some(next) = train_start.checked_add(spec.step) else {
            break;
        };
        train_start = next;
    }
    folds
}

/// Accumulated invariant-check results for one or more property cases.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvariantReport {
    /// Generated cases executed (for suite runs).
    pub cases_run: usize,
    /// Individual checks performed.
    pub checks_run: usize,
    /// Descriptions of every violated invariant.
    pub violations: Vec<String>,
}

impl InvariantReport {
    /// Records one check; a `false` condition appends a violation.
    pub fn check(&mut self, condition: bool, message: &str) {
        self.checks_run = self.checks_run.saturating_add(1);
        if !condition {
            self.violations.push(message.to_owned());
        }
    }

    /// True when no invariant was violated.
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }
}

/// Checks `folds` against every split invariant implied by `spec`: exact
/// lengths and gap, inside `total`, train strictly before and disjoint
/// from test, starts advancing by `step`, test windows disjoint when
/// `step >= test_len` (tiling exactly when equal), and no train range
/// touching its own or any later test range.
pub fn check_splits(spec: &SplitSpec, folds: &[FoldRanges]) -> InvariantReport {
    let mut report = InvariantReport::default();
    report.check(
        folds.len() == spec.expected_fold_count(),
        "fold count matches",
    );
    for (position, fold) in folds.iter().enumerate() {
        report.check(fold.index == position, "fold indices are sequential");
        let train_len = fold.train.end.saturating_sub(fold.train.start);
        let test_len = fold.test.end.saturating_sub(fold.test.start);
        report.check(train_len == spec.train_len, "train length exact");
        report.check(test_len == spec.test_len, "test length exact");
        report.check(
            fold.train.start == position.saturating_mul(spec.step),
            "step advance",
        );
        report.check(
            fold.test.start == fold.train.end.saturating_add(spec.gap),
            "gap is exact",
        );
        report.check(fold.test.end <= spec.total, "test ends inside series");
        report.check(fold.train.start < fold.train.end, "train is non-empty");
        report.check(fold.is_leak_free(), "train/test disjoint and ordered");
        report.check(
            fold.train.end <= fold.test.start,
            "last train precedes first test",
        );
    }
    for (i, earlier) in folds.iter().enumerate() {
        for later in folds.iter().skip(i) {
            let overlaps = ranges_overlap(&earlier.train, &later.test);
            report.check(!overlaps, "train never overlaps own/later test");
        }
        if let Some(next) = folds.get(i + 1) {
            let increasing =
                next.train.start > earlier.train.start && next.test.start > earlier.test.start;
            report.check(increasing, "fold starts strictly increase");
            if spec.step >= spec.test_len {
                report.check(!ranges_overlap(&earlier.test, &next.test), "tests disjoint");
            }
            if spec.step == spec.test_len {
                report.check(
                    earlier.test.end == next.test.start,
                    "tests tile if step == test",
                );
            }
        }
    }
    report
}

/// Draws a varied spec: too-short totals, gaps, step below/equal/above test.
pub fn random_spec(rng: &mut Lcg) -> SplitSpec {
    let test_len = 1 + rng.next_below(200);
    let step = match rng.next_below(3) {
        0 => 1 + rng.next_below(test_len),
        1 => test_len,
        _ => test_len + rng.next_below(200),
    };
    SplitSpec {
        total: rng.next_below(1_500),
        train_len: 1 + rng.next_below(400),
        test_len,
        step,
        gap: rng.next_below(21),
    }
}

/// Runs `cases` generated specs from `seed` through plan + check.
pub fn run_property_suite(seed: u64, cases: usize) -> InvariantReport {
    let mut suite = InvariantReport::default();
    let mut rng = Lcg::new(seed);
    for case in 0..cases {
        let spec = random_spec(&mut rng);
        let report = check_splits(&spec, &plan_splits(&spec));
        suite.cases_run = suite.cases_run.saturating_add(1);
        suite.checks_run = suite.checks_run.saturating_add(report.checks_run);
        for violation in report.violations {
            suite.violations.push(format!("case {case}: {violation}"));
        }
    }
    suite
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step4_recorded_series_has_eight_leak_free_folds() {
        let spec = SplitSpec::step4(8_736);
        let folds = plan_splits(&spec);
        assert_eq!(folds.len(), 8);
        assert_eq!(folds[0].train, 0..2_880);
        assert_eq!(folds[0].test, 2_880..3_552);
        assert_eq!(folds[7].train, 4_704..7_584);
        assert_eq!(folds[7].test, 7_584..8_256);
        assert_eq!(8_736 - folds[7].test.end, 480);
        assert!(check_splits(&spec, &folds).is_clean());
        // Later train may reuse earlier test candles, never its own test.
        assert!(ranges_overlap(&folds[1].train, &folds[0].test));
        assert!(folds
            .iter()
            .all(|fold| !ranges_overlap(&fold.train, &fold.test)));
    }

    #[test]
    fn brute_force_index_sets_never_intersect_within_a_fold() {
        let spec = SplitSpec::new(300, 90, 40, 25, 5).expect("valid spec");
        for fold in plan_splits(&spec) {
            assert_eq!(fold.test.start - fold.train.end, 5);
            assert!(fold.is_leak_free());
            for index in fold.train.clone() {
                assert!(!fold.test.contains(&index) && index < fold.test.start);
            }
            for index in fold.test.clone() {
                assert!(!fold.train.contains(&index));
            }
        }
    }

    #[test]
    fn random_specs_always_satisfy_every_invariant_deterministically() {
        let suite = run_property_suite(0xC0FFEE, 400);
        assert_eq!(suite.cases_run, 400);
        assert!(suite.checks_run > 400);
        assert!(suite.is_clean(), "violations: {:?}", suite.violations);
        assert_eq!(suite, run_property_suite(0xC0FFEE, 400));
        assert!(run_property_suite(7, 0).is_clean());
    }

    #[test]
    fn checker_catches_overlapping_shifted_and_missing_folds() {
        let spec = SplitSpec::new(200, 100, 50, 50, 0).expect("valid spec");
        assert!(check_splits(&spec, &plan_splits(&spec)).is_clean());
        let mut folds = plan_splits(&spec);
        folds[0].test = 99..149; // one candle pulled into the train window
        assert!(!check_splits(&spec, &folds).is_clean());
        let mut folds = plan_splits(&spec);
        folds[0].test = 150..201; // past the end of the series
        assert!(!check_splits(&spec, &folds).is_clean());
        let mut folds = plan_splits(&spec);
        folds.pop();
        assert!(!check_splits(&spec, &folds).is_clean());
    }

    #[test]
    fn step_at_or_above_test_length_keeps_tests_disjoint() {
        for step in [50_usize, 51, 100, 500] {
            let spec = SplitSpec::new(2_000, 300, 50, step, 0).expect("valid spec");
            let folds = plan_splits(&spec);
            for pair in folds.windows(2) {
                assert!(!ranges_overlap(&pair[0].test, &pair[1].test));
                if step == 50 {
                    assert_eq!(pair[0].test.end, pair[1].test.start);
                }
            }
            assert!(check_splits(&spec, &folds).is_clean());
        }
    }

    #[test]
    fn too_short_zero_and_overflow_inputs_never_panic() {
        assert!(SplitSpec::new(100, 0, 10, 10, 0).is_none());
        assert!(SplitSpec::new(100, 10, 0, 10, 0).is_none());
        assert!(SplitSpec::new(100, 10, 10, 0, 0).is_none());
        let short = SplitSpec::new(149, 100, 50, 50, 0).expect("valid spec");
        assert!(plan_splits(&short).is_empty());
        assert_eq!(short.expected_fold_count(), 0);
        let exact = SplitSpec::new(150, 100, 50, 50, 0).expect("valid spec");
        assert_eq!(plan_splits(&exact).len(), 1);
        let huge = SplitSpec::new(usize::MAX, usize::MAX, usize::MAX, 1, 1).expect("valid spec");
        assert!(plan_splits(&huge).is_empty());
        assert_eq!(huge.expected_fold_count(), 0);
        assert!(!ranges_overlap(&(5..5), &(0..10)));
        assert!(!ranges_overlap(&(0..10), &(10..20)));
        assert!(ranges_overlap(&(0..10), &(9..20)));
    }
}
