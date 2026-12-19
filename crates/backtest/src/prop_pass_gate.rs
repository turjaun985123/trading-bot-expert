//! Property tests for the Step 5 pass gate, as a truth table.
//!
//! Exactly one combination passes: compounded out-of-sample (OOS)
//! return strictly positive after costs (fees plus slippage), at
//! least one fold evaluated, at least one trade taken. Everything
//! else fails, including exactly zero and non-finite returns.
//! Negative results stay negative; nothing rounds or reframes them.
//!
//! This standalone module re-states the gate in its smallest form
//! so the truth table (3 signs x costs x folds x trades = 24 rows,
//! exactly one passing) can be enumerated and checked against
//! generated inputs. Passing is not a profitability claim.

/// Sign of a compounded OOS return, the gate's primary input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReturnSign {
    /// Compounded return below zero.
    Negative,
    /// Compounded return exactly zero (including `-0.0`).
    Zero,
    /// Compounded return above zero.
    Positive,
}

impl ReturnSign {
    /// Classifies a return by sign, or `None` if it is not finite.
    pub fn from_return(compounded_oos_return: f64) -> Option<Self> {
        if !compounded_oos_return.is_finite() {
            None
        } else if compounded_oos_return > 0.0 {
            Some(Self::Positive)
        } else if compounded_oos_return < 0.0 {
            Some(Self::Negative)
        } else {
            Some(Self::Zero)
        }
    }

    /// A representative return fraction with this sign (`0.01` = +1%).
    pub fn representative_return(self) -> f64 {
        match self {
            Self::Negative => -0.01,
            Self::Zero => 0.0,
            Self::Positive => 0.01,
        }
    }
}

/// Inputs to the pass gate for one strategy at one cost level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PassGateInputs {
    /// Compounded OOS return fraction (`0.02` = +2%).
    pub compounded_oos_return: f64,
    /// Whether fees and slippage are already deducted.
    pub costs_included: bool,
    /// Number of OOS test folds evaluated.
    pub folds: usize,
    /// Number of trades taken across those folds.
    pub trades: usize,
}

/// Outcome of evaluating the pass gate, with the failing reason kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassGateVerdict {
    /// Positive after costs, over at least one fold and one trade.
    Pass,
    /// Compounded return was zero or negative after costs.
    FailNonPositiveReturn,
    /// Return did not include costs, so it cannot be judged.
    FailCostsNotIncluded,
    /// No OOS folds were evaluated: no evidence either way.
    FailNoFolds,
    /// No trades taken: nonzero return is inconsistent; zero fails.
    FailNoTrades,
    /// Compounded return was NaN or infinite: invalid input.
    FailNonFiniteReturn,
    /// A per-fold return below `-1.0`: invalid long-only input.
    FailInvalidFoldReturn,
}

impl PassGateVerdict {
    /// Whether this verdict is the single passing outcome.
    pub fn is_pass(self) -> bool {
        matches!(self, Self::Pass)
    }
}

/// Evaluates the pass gate.
///
/// Failure reasons use a fixed precedence (non-finite, no folds,
/// costs not included, no trades, non-positive) so the truth table
/// is unambiguous when several inputs are wrong at once.
pub fn evaluate_pass_gate(inputs: PassGateInputs) -> PassGateVerdict {
    if !inputs.compounded_oos_return.is_finite() {
        PassGateVerdict::FailNonFiniteReturn
    } else if inputs.folds == 0 {
        PassGateVerdict::FailNoFolds
    } else if !inputs.costs_included {
        PassGateVerdict::FailCostsNotIncluded
    } else if inputs.trades == 0 {
        PassGateVerdict::FailNoTrades
    } else if inputs.compounded_oos_return <= 0.0 {
        PassGateVerdict::FailNonPositiveReturn
    } else {
        PassGateVerdict::Pass
    }
}

/// Whether the inputs pass the gate. See [`evaluate_pass_gate`].
pub fn passes_pass_gate(inputs: PassGateInputs) -> bool {
    evaluate_pass_gate(inputs).is_pass()
}

/// Compounds per-fold net returns: `prod(1 + r) - 1`. `None` for
/// empty, non-finite, below-`-1.0`, or overflowing input.
pub fn compounded_oos_return(fold_returns: &[f64]) -> Option<f64> {
    if fold_returns.is_empty() {
        return None;
    }
    let mut multiplier = 1.0_f64;
    for value in fold_returns {
        if !value.is_finite() || *value < -1.0 {
            return None;
        }
        multiplier *= 1.0 + value;
        if !multiplier.is_finite() {
            return None;
        }
    }
    Some(multiplier - 1.0)
}

/// Evaluates the gate directly from per-fold net return fractions.
///
/// Empty, non-finite, or below-`-1.0` fold input fails with its
/// reason; invalid input is never silently treated as a pass.
pub fn evaluate_fold_returns(
    fold_returns: &[f64],
    costs_included: bool,
    trades: usize,
) -> PassGateVerdict {
    if fold_returns.is_empty() {
        return PassGateVerdict::FailNoFolds;
    }
    if fold_returns.iter().any(|value| !value.is_finite()) {
        return PassGateVerdict::FailNonFiniteReturn;
    }
    if fold_returns.iter().any(|value| *value < -1.0) {
        return PassGateVerdict::FailInvalidFoldReturn;
    }
    match compounded_oos_return(fold_returns) {
        Some(compounded) => evaluate_pass_gate(PassGateInputs {
            compounded_oos_return: compounded,
            costs_included,
            folds: fold_returns.len(),
            trades,
        }),
        None => PassGateVerdict::FailNonFiniteReturn,
    }
}

/// One row of the pass-gate truth table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TruthTableRow {
    /// Sign of the compounded OOS return.
    pub return_sign: ReturnSign,
    /// Whether costs are included in that return.
    pub costs_included: bool,
    /// Whether at least one OOS fold was evaluated.
    pub has_folds: bool,
    /// Whether at least one trade was taken.
    pub has_trades: bool,
    /// The only correct gate outcome for this row.
    pub expected_pass: bool,
}

impl TruthTableRow {
    /// Concrete gate inputs realising this row.
    pub fn inputs(self) -> PassGateInputs {
        PassGateInputs {
            compounded_oos_return: self.return_sign.representative_return(),
            costs_included: self.costs_included,
            folds: usize::from(self.has_folds),
            trades: usize::from(self.has_trades),
        }
    }
}

/// The expected outcome for one truth-table combination: only a
/// positive return with costs, folds, and trades passes.
pub fn expected_pass(
    return_sign: ReturnSign,
    costs_included: bool,
    has_folds: bool,
    has_trades: bool,
) -> bool {
    return_sign == ReturnSign::Positive && costs_included && has_folds && has_trades
}

/// Enumerates all 24 truth-table rows in a fixed order.
pub fn pass_gate_truth_table() -> Vec<TruthTableRow> {
    let mut rows = Vec::with_capacity(24);
    for return_sign in [ReturnSign::Negative, ReturnSign::Zero, ReturnSign::Positive] {
        for costs_included in [false, true] {
            for has_folds in [false, true] {
                for has_trades in [false, true] {
                    rows.push(TruthTableRow {
                        return_sign,
                        costs_included,
                        has_folds,
                        has_trades,
                        expected_pass: expected_pass(
                            return_sign,
                            costs_included,
                            has_folds,
                            has_trades,
                        ),
                    });
                }
            }
        }
    }
    rows
}

/// Checks the gate against every truth-table row: true only if all
/// 24 rows match and exactly one row passes.
pub fn check_truth_table() -> bool {
    let rows = pass_gate_truth_table();
    let passing_rows = rows.iter().filter(|row| row.expected_pass).count();
    rows.len() == 24
        && passing_rows == 1
        && rows
            .iter()
            .all(|row| passes_pass_gate(row.inputs()) == row.expected_pass)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic xorshift64: property-style coverage without
    /// external crates, reproducible on every run.
    struct Rng(u64);

    impl Rng {
        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        fn next_range(&mut self, low: f64, high: f64) -> f64 {
            let unit = (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64;
            low + unit * (high - low)
        }

        fn next_bool(&mut self) -> bool {
            self.next_u64() & 1 == 1
        }

        fn next_count(&mut self, max: u64) -> usize {
            (self.next_u64() % (max + 1)) as usize
        }
    }

    fn inputs(compounded: f64, costs: bool, folds: usize, trades: usize) -> PassGateInputs {
        PassGateInputs {
            compounded_oos_return: compounded,
            costs_included: costs,
            folds,
            trades,
        }
    }

    #[test]
    fn truth_table_has_24_rows_and_exactly_one_pass() {
        let rows = pass_gate_truth_table();
        assert_eq!(rows.len(), 24);
        assert_eq!(rows.iter().filter(|row| row.expected_pass).count(), 1);
        for row in &rows {
            assert_eq!(passes_pass_gate(row.inputs()), row.expected_pass, "{row:?}");
        }
        assert!(check_truth_table());
    }

    #[test]
    fn each_single_defect_flips_a_pass_to_its_fail() {
        use PassGateVerdict as V;
        assert_eq!(evaluate_pass_gate(inputs(0.01, true, 47, 10)), V::Pass);
        let defects = [
            (inputs(-0.01, true, 47, 10), V::FailNonPositiveReturn),
            (inputs(0.0, true, 47, 10), V::FailNonPositiveReturn),
            (inputs(0.01, false, 47, 10), V::FailCostsNotIncluded),
            (inputs(0.01, true, 0, 10), V::FailNoFolds),
            (inputs(0.01, true, 47, 0), V::FailNoTrades),
        ];
        for (case, expected) in defects {
            assert_eq!(evaluate_pass_gate(case), expected, "{case:?}");
        }
    }

    #[test]
    fn boundary_and_non_finite_returns_never_pass() {
        // Smallest positive f64 passes; zero, -0.0, and the smallest
        // negative magnitude fail.
        assert!(passes_pass_gate(inputs(f64::MIN_POSITIVE, true, 1, 1)));
        assert!(!passes_pass_gate(inputs(0.0, true, 1, 1)));
        assert!(!passes_pass_gate(inputs(-0.0, true, 1, 1)));
        assert!(!passes_pass_gate(inputs(-f64::MIN_POSITIVE, true, 1, 1)));
        assert_eq!(ReturnSign::from_return(-0.0), Some(ReturnSign::Zero));
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(ReturnSign::from_return(bad), None);
            for costs in [false, true] {
                for folds in [0_usize, 47] {
                    for trades in [0_usize, 10] {
                        assert_eq!(
                            evaluate_pass_gate(inputs(bad, costs, folds, trades)),
                            PassGateVerdict::FailNonFiniteReturn
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn failure_precedence_is_fixed() {
        use PassGateVerdict as V;
        // Several defects at once report the earliest documented
        // reason, never a pass.
        let cases = [
            (inputs(f64::NAN, false, 0, 0), V::FailNonFiniteReturn),
            (inputs(-0.5, false, 0, 0), V::FailNoFolds),
            (inputs(-0.5, false, 47, 0), V::FailCostsNotIncluded),
            (inputs(-0.5, true, 47, 0), V::FailNoTrades),
            (inputs(-0.5, true, 47, 3), V::FailNonPositiveReturn),
        ];
        for (case, expected) in cases {
            assert_eq!(evaluate_pass_gate(case), expected, "{case:?}");
        }
    }

    #[test]
    fn generated_inputs_pass_iff_all_conditions_hold() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for _ in 0..10_000 {
            let compounded = rng.next_range(-0.5, 0.5);
            let costs = rng.next_bool();
            let folds = rng.next_count(47);
            let trades = rng.next_count(200);
            let expected = compounded > 0.0 && costs && folds > 0 && trades > 0;
            assert_eq!(
                passes_pass_gate(inputs(compounded, costs, folds, trades)),
                expected,
                "return {compounded}, costs {costs}, folds {folds}, trades {trades}"
            );
            // Removing any single requirement never creates a pass.
            assert!(!passes_pass_gate(inputs(compounded, false, folds, trades)));
            assert!(!passes_pass_gate(inputs(compounded, costs, 0, trades)));
            assert!(!passes_pass_gate(inputs(compounded, costs, folds, 0)));
            assert!(!passes_pass_gate(inputs(0.0, costs, folds, trades)));
            assert!(!passes_pass_gate(inputs(
                -compounded.abs(),
                costs,
                folds,
                trades
            )));
        }
    }

    #[test]
    fn gate_is_monotone_in_return() {
        // A higher return (e.g. lower costs) can only move fail ->
        // pass, never pass -> fail, all else equal.
        let mut rng = Rng(0xD1B5_4A32_D192_ED03);
        for _ in 0..10_000 {
            let low = rng.next_range(-0.5, 0.5);
            let high = low + rng.next_range(0.0, 0.5);
            let costs = rng.next_bool();
            let folds = rng.next_count(47);
            let trades = rng.next_count(200);
            if passes_pass_gate(inputs(low, costs, folds, trades)) {
                assert!(passes_pass_gate(inputs(high, costs, folds, trades)));
            }
            if !passes_pass_gate(inputs(high, costs, folds, trades)) {
                assert!(!passes_pass_gate(inputs(low, costs, folds, trades)));
            }
        }
    }

    #[test]
    fn generated_fold_returns_compound_and_gate_consistently() {
        let mut rng = Rng(0xA076_1D64_78BD_642F);
        for _ in 0..2_000 {
            let fold_count = 1 + rng.next_count(46);
            let folds: Vec<f64> = (0..fold_count).map(|_| rng.next_range(-0.2, 0.2)).collect();
            let compounded = compounded_oos_return(&folds).expect("valid folds");
            let product: f64 = folds.iter().map(|value| 1.0 + value).product();
            assert!((compounded - (product - 1.0)).abs() < 1e-9);
            let trades = 1 + rng.next_count(200);
            assert_eq!(
                evaluate_fold_returns(&folds, true, trades).is_pass(),
                compounded > 0.0
            );
            // Splitting the folds compounds to the same total.
            let (head, tail) = folds.split_at(fold_count / 2);
            if !head.is_empty() && !tail.is_empty() {
                let head_return = compounded_oos_return(head).expect("valid head");
                let tail_return = compounded_oos_return(tail).expect("valid tail");
                let rejoined = (1.0 + head_return) * (1.0 + tail_return) - 1.0;
                assert!((compounded - rejoined).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn flat_folds_do_not_change_the_verdict() {
        use PassGateVerdict as V;
        let base = [0.02, -0.01, 0.03];
        let with_flat = [0.0, 0.02, 0.0, -0.01, 0.03, 0.0];
        let base_return = compounded_oos_return(&base).expect("valid folds");
        let flat_return = compounded_oos_return(&with_flat).expect("valid folds");
        assert!((base_return - flat_return).abs() < 1e-12);
        assert_eq!(
            evaluate_fold_returns(&base, true, 5),
            evaluate_fold_returns(&with_flat, true, 5)
        );
        // All-flat folds compound to zero and fail, trades or not.
        assert_eq!(evaluate_fold_returns(&[0.0, 0.0], true, 0), V::FailNoTrades);
        assert_eq!(
            evaluate_fold_returns(&[0.0, 0.0], true, 4),
            V::FailNonPositiveReturn
        );
    }

    #[test]
    fn invalid_fold_returns_fail_with_reasons() {
        use PassGateVerdict as V;
        assert_eq!(evaluate_fold_returns(&[], true, 10), V::FailNoFolds);
        assert_eq!(
            evaluate_fold_returns(&[0.01, f64::NAN], true, 10),
            V::FailNonFiniteReturn
        );
        assert_eq!(
            evaluate_fold_returns(&[f64::INFINITY], true, 10),
            V::FailNonFiniteReturn
        );
        assert_eq!(
            evaluate_fold_returns(&[-1.5], true, 10),
            V::FailInvalidFoldReturn
        );
        // A total-loss fold compounds to -100% and fails as negative.
        let wiped = compounded_oos_return(&[0.10, -1.0, 0.10]).expect("valid folds");
        assert!((wiped + 1.0).abs() < 1e-12);
        assert_eq!(
            evaluate_fold_returns(&[0.10, -1.0, 0.10], true, 10),
            V::FailNonPositiveReturn
        );
        assert!(compounded_oos_return(&[]).is_none());
        assert!(compounded_oos_return(&[-1.5]).is_none());
    }
}
