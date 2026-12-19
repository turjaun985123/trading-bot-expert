//! Pass/fail gate for Step 5 strategy comparison.
//!
//! The gate is deliberately narrow: a strategy passes only if its
//! compounded out-of-sample (OOS) return across walk-forward test
//! folds is strictly positive after costs (fees plus slippage, applied
//! by the caller before fold returns reach this module). Zero is not
//! a pass, and a negative compounded return is reported as a fail,
//! never rounded or reframed.
//!
//! A second, separate check is reported alongside the gate: whether a
//! majority of folds were individually positive. The two can disagree
//! in either direction — a few large winning folds can carry a
//! positive compounded return while most folds lose, and many small
//! winning folds can still compound negative after one large loss.
//! The majority check is descriptive only; it never overrides the
//! gate.
//!
//! Passing this gate is a statement about one recorded window under
//! one cost model. It is not a profitability or accuracy claim, and
//! it says nothing about future returns.

/// Outcome of evaluating the pass gate over one strategy's OOS folds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PassGateReport5 {
    /// Compounded OOS return fraction after costs (`0.02` = +2%).
    pub compounded_oos_return: f64,
    /// Number of OOS folds evaluated.
    pub folds: usize,
    /// Folds whose net return was strictly positive.
    pub positive_folds: usize,
    /// Folds whose net return was strictly negative.
    pub negative_folds: usize,
    /// Folds whose net return was exactly zero (e.g. no trades taken).
    pub flat_folds: usize,
    /// The gate itself: `compounded_oos_return > 0.0`.
    pub passes: bool,
    /// Separate descriptive check: positive folds are a strict
    /// majority of all folds. Reported, never used to override
    /// `passes`.
    pub positive_fold_majority: bool,
}

impl PassGateReport5 {
    /// Share of folds that were positive, in `[0.0, 1.0]`.
    ///
    /// Returns `0.0` for a report with no folds, though
    /// [`evaluate_pass_gate5`] never produces one.
    pub fn positive_fold_share(&self) -> f64 {
        if self.folds == 0 {
            0.0
        } else {
            self.positive_folds as f64 / self.folds as f64
        }
    }

    /// One-line honest summary, e.g.
    /// `MA crossover: FAIL (OOS compounded -3.21% after costs, 18/47 folds positive)`.
    ///
    /// The verdict word comes only from the gate; the fold count is
    /// shown so a pass carried by a minority of folds is visible.
    pub fn summary_line(&self, strategy_name: &str) -> String {
        let verdict = if self.passes { "PASS" } else { "FAIL" };
        format!(
            "{strategy_name}: {verdict} (OOS compounded {:+.2}% after costs, \
             {}/{} folds positive)",
            self.compounded_oos_return * 100.0,
            self.positive_folds,
            self.folds,
        )
    }
}

/// Compounds per-fold net return fractions: `prod(1 + r) - 1`.
///
/// Returns `None` for an empty slice, any non-finite return, any
/// return below `-1.0` (impossible for long-only unleveraged folds,
/// so it indicates bad input), or overflow while compounding.
pub fn compounded_return5(fold_returns: &[f64]) -> Option<f64> {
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

/// The gate predicate on an already-compounded OOS return.
///
/// Strictly positive passes; zero, negative, and non-finite values
/// all fail.
pub fn passes_gate5(compounded_oos_return: f64) -> bool {
    compounded_oos_return.is_finite() && compounded_oos_return > 0.0
}

/// Whether positive folds form a strict majority of all folds.
///
/// Exactly half is not a majority. Zero folds is not a majority.
pub fn positive_fold_majority5(positive_folds: usize, folds: usize) -> bool {
    folds > 0 && positive_folds * 2 > folds
}

/// Evaluates the pass gate over one strategy's OOS fold returns.
///
/// `fold_returns` are net return fractions per test fold, after fees
/// and slippage, in fold order. Returns `None` on the same invalid
/// inputs as [`compounded_return5`]; invalid input is never silently
/// treated as a pass or a fail.
pub fn evaluate_pass_gate5(fold_returns: &[f64]) -> Option<PassGateReport5> {
    let compounded = compounded_return5(fold_returns)?;
    let mut positive_folds = 0_usize;
    let mut negative_folds = 0_usize;
    let mut flat_folds = 0_usize;
    for value in fold_returns {
        if *value > 0.0 {
            positive_folds += 1;
        } else if *value < 0.0 {
            negative_folds += 1;
        } else {
            flat_folds += 1;
        }
    }
    Some(PassGateReport5 {
        compounded_oos_return: compounded,
        folds: fold_returns.len(),
        positive_folds,
        negative_folds,
        flat_folds,
        passes: passes_gate5(compounded),
        positive_fold_majority: positive_fold_majority5(positive_folds, fold_returns.len()),
    })
}

/// Whether a strategy passes the gate at every evaluated cost level.
///
/// Used for the cost-sensitivity sweep (e.g. 0/5/10/15/20 bps): one
/// report per cost level, in any order. An empty slice is `false` —
/// passing everywhere cannot be claimed from no evidence. Note this
/// is stricter than the headline gate, which is judged at the default
/// cost level only.
pub fn passes_at_all_cost_levels5(reports: &[PassGateReport5]) -> bool {
    !reports.is_empty() && reports.iter().all(|report| report.passes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn positive_compounded_return_passes() {
        let report = evaluate_pass_gate5(&[0.02, -0.01, 0.03]).expect("valid folds");
        approx(report.compounded_oos_return, 1.02 * 0.99 * 1.03 - 1.0);
        assert!(report.passes);
        assert_eq!(report.folds, 3);
        assert_eq!(report.positive_folds, 2);
        assert_eq!(report.negative_folds, 1);
        assert_eq!(report.flat_folds, 0);
        assert!(report.positive_fold_majority);
    }

    #[test]
    fn negative_compounded_return_fails_and_is_reported_negative() {
        let report = evaluate_pass_gate5(&[-0.05, 0.01, -0.02]).expect("valid folds");
        assert!(report.compounded_oos_return < 0.0);
        assert!(!report.passes);
        assert!(report.summary_line("RSI").contains("FAIL"));
        assert!(report.summary_line("RSI").contains('-'));
    }

    #[test]
    fn exactly_zero_compounded_return_does_not_pass() {
        // Flat folds (no trades) compound to exactly zero: not a pass.
        let report = evaluate_pass_gate5(&[0.0, 0.0, 0.0]).expect("valid folds");
        approx(report.compounded_oos_return, 0.0);
        assert!(!report.passes);
        assert_eq!(report.flat_folds, 3);
        assert!(!report.positive_fold_majority);
        assert!(!passes_gate5(0.0));
    }

    #[test]
    fn pass_can_have_minority_positive_folds() {
        // One large win carries the gate while most folds lose; the
        // majority check must say so separately.
        let report = evaluate_pass_gate5(&[0.50, -0.01, -0.01, -0.01]).expect("valid folds");
        assert!(report.passes);
        assert!(!report.positive_fold_majority);
        approx(report.positive_fold_share(), 0.25);
    }

    #[test]
    fn majority_positive_folds_can_still_fail_the_gate() {
        // Many small wins, one large loss: majority positive, but the
        // compounded return after costs is negative, so it fails.
        let report = evaluate_pass_gate5(&[0.01, 0.01, 0.01, -0.10]).expect("valid folds");
        assert!(report.positive_fold_majority);
        assert!(!report.passes);
        approx(report.positive_fold_share(), 0.75);
    }

    #[test]
    fn exactly_half_positive_is_not_a_majority() {
        assert!(!positive_fold_majority5(2, 4));
        assert!(positive_fold_majority5(3, 4));
        assert!(!positive_fold_majority5(0, 0));
        let report = evaluate_pass_gate5(&[0.01, 0.01, -0.01, -0.01]).expect("valid folds");
        assert!(!report.positive_fold_majority);
    }

    #[test]
    fn invalid_inputs_are_rejected_not_judged() {
        assert!(evaluate_pass_gate5(&[]).is_none());
        assert!(evaluate_pass_gate5(&[0.01, f64::NAN]).is_none());
        assert!(evaluate_pass_gate5(&[f64::INFINITY]).is_none());
        // Below -100% is impossible long-only unleveraged: bad input.
        assert!(evaluate_pass_gate5(&[-1.5]).is_none());
        assert!(compounded_return5(&[]).is_none());
        assert!(!passes_gate5(f64::NAN));
        assert!(!passes_gate5(f64::INFINITY));
    }

    #[test]
    fn total_loss_fold_compounds_to_minus_one_and_fails() {
        let report = evaluate_pass_gate5(&[0.10, -1.0, 0.10]).expect("valid folds");
        approx(report.compounded_oos_return, -1.0);
        assert!(!report.passes);
    }

    #[test]
    fn cost_level_sweep_requires_passing_everywhere() {
        let cheap = evaluate_pass_gate5(&[0.02, 0.01]).expect("valid folds");
        let dear = evaluate_pass_gate5(&[-0.02, 0.01]).expect("valid folds");
        assert!(passes_at_all_cost_levels5(&[cheap]));
        assert!(!passes_at_all_cost_levels5(&[cheap, dear]));
        assert!(!passes_at_all_cost_levels5(&[]));
    }

    #[test]
    fn summary_line_shows_verdict_return_and_fold_count() {
        let report = evaluate_pass_gate5(&[0.02, -0.01]).expect("valid folds");
        let line = report.summary_line("MA crossover");
        assert!(line.starts_with("MA crossover: PASS"));
        assert!(line.contains("1/2 folds positive"));
    }
}
