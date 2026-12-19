//! Pass/fail gate badge for strategy-comparison walk-forward results.
//!
//! The gate is deliberately narrow: a strategy passes only if its
//! out-of-sample (OOS) compounded return, measured over the walk-forward
//! test folds with fees and slippage already deducted, is strictly
//! positive. Zero does not pass, a negative return does not pass, and a
//! return measured without costs cannot pass because it is not the
//! quantity the gate is defined on.
//!
//! Passing is a statement about one historical measurement, nothing
//! more. It is not a claim that the strategy is profitable, will be
//! profitable, or has an edge: the same strategy can pass on one data
//! window and fail on the next, and a small positive OOS return can be
//! well within noise. The wording produced here says so explicitly, so
//! the badge cannot be read as a recommendation. Buy-and-hold over the
//! same folds is shown as context only; beating or trailing it does not
//! change the verdict.

/// Minimum number of walk-forward folds before a verdict is stated.
///
/// With fewer folds the compounded OOS return is dominated by a single
/// test window, so the badge reports "not evaluated" instead of a
/// pass/fail the data cannot support. This is a presentation guard, not
/// part of the gate definition itself.
pub const MIN_FOLDS_FOR_VERDICT: usize = 3;

/// OOS return at or below which a pass is flagged as marginal.
///
/// `0.01` means one percent compounded over all test folds. A marginal
/// pass still passes — the gate is strictly `> 0` — but the badge says
/// the margin is small so a near-zero result is not presented with the
/// same confidence as a large one.
pub const MARGINAL_PASS_RETURN: f64 = 0.01;

/// Standing disclaimer that accompanies every badge, pass or fail.
pub const GATE_DISCLAIMER: &str = "Historical walk-forward measurement only; \
    passing this gate is not a prediction of future returns and not a \
    recommendation to trade.";

/// Verdict of the pass/fail gate for one strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GateVerdict {
    /// OOS compounded return after costs was strictly positive.
    Pass,
    /// OOS compounded return after costs was zero or negative.
    Fail,
    /// No verdict can be stated; see [`NotEvaluatedReason`].
    NotEvaluated,
}

impl GateVerdict {
    /// Short badge label, e.g. `"Gate: PASS"`.
    ///
    /// The label names the gate rather than the strategy, so it does
    /// not read as "this strategy is good".
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "Gate: PASS",
            Self::Fail => "Gate: FAIL",
            Self::NotEvaluated => "Gate: not evaluated",
        }
    }

    /// Theme colour token for the badge; rendering stays in the GUI layer.
    pub fn color_token(self) -> &'static str {
        match self {
            Self::Pass => "green",
            Self::Fail => "red",
            Self::NotEvaluated => "grey",
        }
    }

    /// Whether this verdict is a pass. `NotEvaluated` is not a pass.
    pub fn is_pass(self) -> bool {
        matches!(self, Self::Pass)
    }
}

/// Why no pass/fail verdict could be stated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotEvaluatedReason {
    /// The OOS return was NaN or infinite, so it cannot be compared
    /// against zero.
    NonFiniteReturn,
    /// Fewer than [`MIN_FOLDS_FOR_VERDICT`] test folds were measured.
    TooFewFolds,
    /// The strategy made no trades out of sample, so a zero return
    /// would mean "never traded", not "traded and broke even".
    NoTrades,
    /// Fees/slippage were not deducted, so the return is not the
    /// after-costs quantity the gate is defined on.
    CostsExcluded,
}

impl NotEvaluatedReason {
    /// Plain-words explanation suitable for display next to the badge.
    pub fn explanation(self) -> &'static str {
        match self {
            Self::NonFiniteReturn => "OOS return is not a finite number",
            Self::TooFewFolds => "too few walk-forward folds to state a verdict",
            Self::NoTrades => "strategy made no out-of-sample trades",
            Self::CostsExcluded => "return excludes fees/slippage; gate is after costs",
        }
    }
}

/// Badge model: the verdict plus the measured numbers behind it, so the
/// GUI always shows the return and fold count next to the colour.
#[derive(Debug, Clone, PartialEq)]
pub struct PassBadge {
    /// Gate verdict derived from the inputs.
    pub verdict: GateVerdict,
    /// Why no verdict was stated; `Some` exactly when the verdict is
    /// [`GateVerdict::NotEvaluated`].
    pub not_evaluated_reason: Option<NotEvaluatedReason>,
    /// OOS compounded return as a fraction (`0.023` means `+2.3%`),
    /// after fees and slippage when `costs_included` is true.
    pub oos_return: f64,
    /// Buy-and-hold return over the same test folds, as a fraction, if
    /// measured. Context only; it never changes the verdict.
    pub benchmark_return: Option<f64>,
    /// Number of walk-forward test folds the return was measured over.
    pub folds: usize,
    /// Number of trades the strategy made across the test folds.
    pub trades: usize,
    /// Whether fees and slippage were deducted from `oos_return`.
    pub costs_included: bool,
    /// True when the strategy passed but by no more than
    /// [`MARGINAL_PASS_RETURN`], so the margin over zero is small.
    pub marginal: bool,
}

impl PassBadge {
    /// Evaluate the gate on measured walk-forward results.
    ///
    /// `oos_return` and `benchmark_return` are fractions, not percents.
    /// Rules, in order: a non-finite return, fewer than
    /// [`MIN_FOLDS_FOR_VERDICT`] folds, zero trades, or costs not
    /// included each give `NotEvaluated` with the matching reason;
    /// otherwise the verdict is `Pass` exactly when `oos_return > 0.0`
    /// and `Fail` otherwise, including exactly zero. A non-finite
    /// benchmark is dropped to `None` rather than shown.
    pub fn evaluate(
        oos_return: f64,
        benchmark_return: Option<f64>,
        folds: usize,
        trades: usize,
        costs_included: bool,
    ) -> Self {
        let benchmark_return = benchmark_return.filter(|value| value.is_finite());
        let reason = if !oos_return.is_finite() {
            Some(NotEvaluatedReason::NonFiniteReturn)
        } else if folds < MIN_FOLDS_FOR_VERDICT {
            Some(NotEvaluatedReason::TooFewFolds)
        } else if trades == 0 {
            Some(NotEvaluatedReason::NoTrades)
        } else if !costs_included {
            Some(NotEvaluatedReason::CostsExcluded)
        } else {
            None
        };
        let verdict = match reason {
            Some(_) => GateVerdict::NotEvaluated,
            None if oos_return > 0.0 => GateVerdict::Pass,
            None => GateVerdict::Fail,
        };
        Self {
            verdict,
            not_evaluated_reason: reason,
            oos_return,
            benchmark_return,
            folds,
            trades,
            costs_included,
            marginal: verdict == GateVerdict::Pass && oos_return <= MARGINAL_PASS_RETURN,
        }
    }

    /// Convenience constructor taking percents (`2.3` means `+2.3%`).
    pub fn from_percents(
        oos_pct: f64,
        benchmark_pct: Option<f64>,
        folds: usize,
        trades: usize,
        costs_included: bool,
    ) -> Self {
        Self::evaluate(
            oos_pct / 100.0,
            benchmark_pct.map(|pct| pct / 100.0),
            folds,
            trades,
            costs_included,
        )
    }

    /// OOS return minus the benchmark return, in return fractions, when
    /// a benchmark was measured. Positive means the strategy's OOS
    /// return was higher than buy-and-hold over the same folds; this
    /// is context, not part of the gate.
    pub fn excess_vs_benchmark(&self) -> Option<f64> {
        self.benchmark_return
            .map(|benchmark| self.oos_return - benchmark)
    }

    /// Whether a passing strategy still trailed buy-and-hold, which the
    /// summary calls out so a pass is not mistaken for outperformance.
    pub fn passed_but_trailed_benchmark(&self) -> bool {
        self.verdict == GateVerdict::Pass
            && self
                .excess_vs_benchmark()
                .is_some_and(|excess| excess < 0.0)
    }

    /// One-line honest summary for display next to the badge.
    ///
    /// Examples: `"Gate: PASS — OOS compounded return +2.3% after costs
    /// over 47 folds, 120 trades"` or `"Gate: FAIL — OOS compounded
    /// return -4.0% after costs over 47 folds, 98 trades; gate requires
    /// > 0%"`. A measured benchmark is appended as context, and a
    /// marginal pass or a pass that trailed buy-and-hold is named as
    /// such. Pair with [`GATE_DISCLAIMER`] in the UI.
    pub fn summary(&self) -> String {
        if let Some(reason) = self.not_evaluated_reason {
            return format!(
                "{} — {} ({} {}, {} {})",
                self.verdict.label(),
                reason.explanation(),
                self.folds,
                fold_word(self.folds),
                self.trades,
                trade_word(self.trades),
            );
        }
        let mut text = format!(
            "{} — OOS compounded return {:+.1}% after costs over {} {}, {} {}",
            self.verdict.label(),
            self.oos_return * 100.0,
            self.folds,
            fold_word(self.folds),
            self.trades,
            trade_word(self.trades),
        );
        if self.verdict == GateVerdict::Fail {
            text.push_str("; gate requires > 0%");
        }
        if self.marginal {
            text.push_str("; margin over zero is small");
        }
        if let Some(benchmark) = self.benchmark_return {
            text.push_str(&format!(
                "; buy-and-hold {:+.1}% over the same folds (context, not the gate)",
                benchmark * 100.0,
            ));
            if self.passed_but_trailed_benchmark() {
                text.push_str("; passed the gate but trailed buy-and-hold");
            }
        }
        text
    }
}

/// Singular/plural helper so summaries read correctly at one fold.
fn fold_word(folds: usize) -> &'static str {
    if folds == 1 {
        "fold"
    } else {
        "folds"
    }
}

/// Singular/plural helper so summaries read correctly at one trade.
fn trade_word(trades: usize) -> &'static str {
    if trades == 1 {
        "trade"
    } else {
        "trades"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}",
        );
    }

    #[test]
    fn positive_oos_after_costs_passes() {
        let badge = PassBadge::evaluate(0.023, None, 47, 120, true);
        assert_eq!(badge.verdict, GateVerdict::Pass);
        assert!(badge.verdict.is_pass());
        assert_eq!(badge.verdict.label(), "Gate: PASS");
        assert_eq!(badge.verdict.color_token(), "green");
        assert_eq!(badge.not_evaluated_reason, None);
        assert!(!badge.marginal);
    }

    #[test]
    fn negative_and_zero_oos_fail() {
        let losing = PassBadge::evaluate(-0.04, None, 47, 98, true);
        assert_eq!(losing.verdict, GateVerdict::Fail);
        assert!(!losing.verdict.is_pass());
        assert!(losing.summary().contains("gate requires > 0%"));
        // Exactly zero is not positive, so it does not pass.
        let flat = PassBadge::evaluate(0.0, None, 47, 98, true);
        assert_eq!(flat.verdict, GateVerdict::Fail);
        assert!(!flat.marginal);
    }

    #[test]
    fn small_positive_pass_is_flagged_marginal() {
        let badge = PassBadge::evaluate(0.004, None, 47, 60, true);
        assert_eq!(badge.verdict, GateVerdict::Pass);
        assert!(badge.marginal);
        assert!(badge.summary().contains("margin over zero is small"));
        // Boundary: exactly the marginal threshold still counts.
        assert!(PassBadge::evaluate(MARGINAL_PASS_RETURN, None, 47, 60, true).marginal);
    }

    #[test]
    fn costs_excluded_cannot_pass() {
        // Even a large gross return is not the after-costs quantity.
        let badge = PassBadge::evaluate(0.50, None, 47, 200, false);
        assert_eq!(badge.verdict, GateVerdict::NotEvaluated);
        assert_eq!(
            badge.not_evaluated_reason,
            Some(NotEvaluatedReason::CostsExcluded)
        );
        assert!(!badge.verdict.is_pass());
        assert!(badge.summary().contains("gate is after costs"));
    }

    #[test]
    fn too_few_folds_no_trades_and_non_finite_are_not_evaluated() {
        let few = PassBadge::evaluate(0.10, None, 2, 10, true);
        assert_eq!(
            few.not_evaluated_reason,
            Some(NotEvaluatedReason::TooFewFolds)
        );
        let idle = PassBadge::evaluate(0.0, None, 47, 0, true);
        assert_eq!(
            idle.not_evaluated_reason,
            Some(NotEvaluatedReason::NoTrades)
        );
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let badge = PassBadge::evaluate(bad, None, 47, 10, true);
            assert_eq!(badge.verdict, GateVerdict::NotEvaluated);
            assert_eq!(
                badge.not_evaluated_reason,
                Some(NotEvaluatedReason::NonFiniteReturn)
            );
        }
    }

    #[test]
    fn benchmark_is_context_and_never_changes_verdict() {
        // Passing while trailing buy-and-hold still passes, and says so.
        let trailing = PassBadge::evaluate(0.02, Some(0.15), 47, 80, true);
        assert_eq!(trailing.verdict, GateVerdict::Pass);
        assert!(trailing.passed_but_trailed_benchmark());
        approx(trailing.excess_vs_benchmark().expect("benchmark"), -0.13);
        assert!(trailing.summary().contains("trailed buy-and-hold"));
        // Beating a falling benchmark does not rescue a losing strategy.
        let losing = PassBadge::evaluate(-0.05, Some(-0.24), 47, 80, true);
        assert_eq!(losing.verdict, GateVerdict::Fail);
        assert!(!losing.passed_but_trailed_benchmark());
        approx(losing.excess_vs_benchmark().expect("benchmark"), 0.19);
    }

    #[test]
    fn non_finite_benchmark_is_dropped_not_shown() {
        let badge = PassBadge::evaluate(0.02, Some(f64::NAN), 47, 80, true);
        assert_eq!(badge.benchmark_return, None);
        assert_eq!(badge.excess_vs_benchmark(), None);
        assert!(!badge.summary().contains("buy-and-hold"));
    }

    #[test]
    fn percents_constructor_and_summary_text() {
        let badge = PassBadge::from_percents(2.3, Some(-1.0), 47, 120, true);
        assert_eq!(badge.verdict, GateVerdict::Pass);
        approx(badge.oos_return, 0.023);
        assert_eq!(
            badge.summary(),
            "Gate: PASS — OOS compounded return +2.3% after costs over 47 folds, \
             120 trades; buy-and-hold -1.0% over the same folds (context, not the gate)",
        );
        // Disclaimer must keep the badge from reading as a promise.
        assert!(GATE_DISCLAIMER.contains("not a prediction"));
        assert!(GATE_DISCLAIMER.contains("not a recommendation"));
    }
}
