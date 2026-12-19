//! Property tests for walk-forward report construction.
//!
//! The central invariant is structural, not financial: a report built from
//! `n` walk-forward folds contains exactly `n` rows, one per fold, in fold
//! order. No fold is dropped, duplicated, merged, or invented — including
//! folds with zero trades or a negative out-of-sample return. Dropping a
//! losing fold would flatter the summary, so row count is checked as a
//! property over many generated fold sets rather than a single example.
//!
//! Context (Step 4): train 30d / test 7d / step 7d, MA grid selected on
//! train only, fees 10 bps + slippage 5 bps per side by default, long-only,
//! closed-bar signal with next-open fill. Results are measured only; this
//! module makes no profit or accuracy claim.

/// One completed walk-forward fold, as handed to the report builder.
#[derive(Debug, Clone, PartialEq)]
pub struct FoldOutcome {
    /// Zero-based fold index in chronological order.
    pub fold_index: usize,
    /// Fast MA period selected on the train window only.
    pub fast: usize,
    /// Slow MA period selected on the train window only (`fast < slow`).
    pub slow: usize,
    /// Out-of-sample return for the test window, as a fraction.
    pub oos_return: f64,
    /// Number of closed trades in the test window (may be zero).
    pub trades: usize,
}

/// One row of the walk-forward report, derived from exactly one fold.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportRow {
    /// Zero-based row position; equals the source fold's position.
    pub row_index: usize,
    /// Fold this row reports on.
    pub fold_index: usize,
    /// Fast MA period carried through from the fold.
    pub fast: usize,
    /// Slow MA period carried through from the fold.
    pub slow: usize,
    /// Out-of-sample return carried through unchanged.
    pub oos_return: f64,
    /// Trade count carried through unchanged.
    pub trades: usize,
}

/// A walk-forward report: one row per fold plus a compounded summary.
#[derive(Debug, Clone, PartialEq)]
pub struct WfReport {
    /// Report rows, in the same order as the input folds.
    pub rows: Vec<ReportRow>,
    /// Compounded out-of-sample return across all folds, as a fraction.
    pub compounded_oos_return: f64,
}

impl WfReport {
    /// Number of rows in the report.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Whether the report has no rows (no folds were supplied).
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Builds a report from fold outcomes, preserving count and order.
///
/// Exactly one row is emitted per input fold, even when a fold has zero
/// trades or a negative return. The compounded return is
/// `prod(1 + oos_return) - 1`, and is `0.0` for an empty fold set.
pub fn build_report(folds: &[FoldOutcome]) -> WfReport {
    let rows: Vec<ReportRow> = folds
        .iter()
        .enumerate()
        .map(|(position, fold)| ReportRow {
            row_index: position,
            fold_index: fold.fold_index,
            fast: fold.fast,
            slow: fold.slow,
            oos_return: fold.oos_return,
            trades: fold.trades,
        })
        .collect();
    let compounded = folds
        .iter()
        .fold(1.0_f64, |acc, fold| acc * (1.0 + fold.oos_return))
        - 1.0;
    WfReport {
        rows,
        compounded_oos_return: compounded,
    }
}

/// Checks the row-count invariant for a report built from `folds`.
///
/// Returns `true` only when the row count equals the fold count and every
/// row lines up positionally with its source fold.
pub fn rows_match_folds(folds: &[FoldOutcome], report: &WfReport) -> bool {
    if report.row_count() != folds.len() {
        return false;
    }
    folds.iter().zip(report.rows.iter()).enumerate().all(
        |(position, (fold, row))| {
            row.row_index == position
                && row.fold_index == fold.fold_index
                && row.fast == fold.fast
                && row.slow == fold.slow
                && row.trades == fold.trades
                && (row.oos_return - fold.oos_return).abs() < 1e-12
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small deterministic LCG so property cases are reproducible in CI.
    struct Lcg(u64);

    impl Lcg {
        fn next_u64(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 11
        }

        fn below(&mut self, bound: usize) -> usize {
            (self.next_u64() % bound as u64) as usize
        }
    }

    const FAST_GRID: [usize; 4] = [5, 9, 12, 21];
    const SLOW_GRID: [usize; 4] = [21, 30, 50, 100];

    /// Generates `count` folds with grid-valid MA pairs and varied returns,
    /// including zero-trade and losing folds.
    fn gen_folds(rng: &mut Lcg, count: usize) -> Vec<FoldOutcome> {
        (0..count)
            .map(|index| {
                let fast = FAST_GRID[rng.below(FAST_GRID.len())];
                let slow_choices: Vec<usize> = SLOW_GRID
                    .iter()
                    .copied()
                    .filter(|slow| *slow > fast)
                    .collect();
                let slow = slow_choices[rng.below(slow_choices.len())];
                // Return in [-0.30, +0.30) in 0.001 steps.
                let oos_return = (rng.below(600) as f64 - 300.0) / 1000.0;
                FoldOutcome {
                    fold_index: index,
                    fast,
                    slow,
                    oos_return,
                    trades: rng.below(20),
                }
            })
            .collect()
    }

    #[test]
    fn empty_fold_set_gives_zero_rows() {
        let report = build_report(&[]);
        assert_eq!(report.row_count(), 0);
        assert!(report.is_empty());
        assert!(report.compounded_oos_return.abs() < 1e-12);
        assert!(rows_match_folds(&[], &report));
    }

    #[test]
    fn single_fold_gives_single_row() {
        let folds = gen_folds(&mut Lcg(7), 1);
        let report = build_report(&folds);
        assert_eq!(report.row_count(), 1);
        assert!(rows_match_folds(&folds, &report));
    }

    #[test]
    fn eight_folds_give_eight_rows_like_step4() {
        // Step 4 recorded-data run: 8 folds (train 30d / test 7d / step 7d).
        let folds = gen_folds(&mut Lcg(42), 8);
        let report = build_report(&folds);
        assert_eq!(report.row_count(), 8);
        assert_eq!(report.row_count(), folds.len());
        assert!(rows_match_folds(&folds, &report));
    }

    #[test]
    fn property_row_count_equals_fold_count() {
        let mut rng = Lcg(0x5eed);
        for _ in 0..500 {
            let count = rng.below(65);
            let folds = gen_folds(&mut rng, count);
            let report = build_report(&folds);
            assert_eq!(report.row_count(), folds.len(), "count={count}");
            assert_eq!(report.is_empty(), folds.is_empty());
            assert!(rows_match_folds(&folds, &report), "count={count}");
        }
    }

    #[test]
    fn property_rows_preserve_order_and_identity() {
        let mut rng = Lcg(123_456);
        for _ in 0..200 {
            let count = 1 + rng.below(40);
            let folds = gen_folds(&mut rng, count);
            let report = build_report(&folds);
            for (position, (fold, row)) in
                folds.iter().zip(report.rows.iter()).enumerate()
            {
                assert_eq!(row.row_index, position);
                assert_eq!(row.fold_index, fold.fold_index);
                assert_eq!(row.fast, fold.fast);
                assert_eq!(row.slow, fold.slow);
                assert!(row.fast < row.slow);
                assert_eq!(row.trades, fold.trades);
                assert!((row.oos_return - fold.oos_return).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn losing_and_zero_trade_folds_are_not_dropped() {
        let folds = vec![
            FoldOutcome {
                fold_index: 0,
                fast: 9,
                slow: 21,
                oos_return: -0.12,
                trades: 4,
            },
            FoldOutcome {
                fold_index: 1,
                fast: 5,
                slow: 50,
                oos_return: 0.0,
                trades: 0,
            },
            FoldOutcome {
                fold_index: 2,
                fast: 12,
                slow: 30,
                oos_return: -0.05,
                trades: 2,
            },
        ];
        let report = build_report(&folds);
        assert_eq!(report.row_count(), 3);
        assert!(rows_match_folds(&folds, &report));
        let expected = 0.88 * 1.0 * 0.95 - 1.0;
        assert!((report.compounded_oos_return - expected).abs() < 1e-12);
    }

    #[test]
    fn property_appending_a_fold_adds_exactly_one_row() {
        let mut rng = Lcg(99);
        for _ in 0..200 {
            let count = rng.below(32);
            let folds = gen_folds(&mut rng, count);
            let before = build_report(&folds).row_count();
            let mut extended = folds.clone();
            extended.extend(gen_folds(&mut rng, 1));
            let after = build_report(&extended).row_count();
            assert_eq!(after, before + 1);
            assert_eq!(after, extended.len());
        }
    }

    #[test]
    fn rows_match_folds_rejects_wrong_count() {
        let folds = gen_folds(&mut Lcg(3), 4);
        let mut report = build_report(&folds);
        report.rows.pop();
        assert!(!rows_match_folds(&folds, &report));
        let mut duplicated = build_report(&folds);
        let extra = duplicated.rows[0].clone();
        duplicated.rows.push(extra);
        assert!(!rows_match_folds(&folds, &duplicated));
    }
}
