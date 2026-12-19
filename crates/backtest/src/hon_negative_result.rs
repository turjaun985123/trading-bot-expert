//! Negative-result reporting formatter: plain fail statement generation.
//!
//! Step 5 compares MA crossover, RSI mean-reversion, and RSI + regime
//! filter strategies by walk-forward on recorded BTCUSDT 15m data, with
//! buy-and-hold as the per-fold benchmark. The pass gate is strict: a
//! strategy passes only if its out-of-sample (OOS) compounded return is
//! positive after costs (fees plus slippage, per side).
//!
//! This module turns a measured outcome into a plain, unambiguous
//! statement. A negative or zero OOS return is reported as a fail, in
//! those words, with the numbers attached. Nothing here softens a
//! negative result, implies future performance, or claims profitability:
//! passing the gate on recorded data does not establish that a strategy
//! will make money, and failing it is reported as failing it.
//!
//! Standalone and std-only; it formats numbers it is given and measures
//! nothing itself.

use std::fmt;

/// Verdict of the Step 5 pass gate for one strategy.
///
/// The gate is: OOS compounded return strictly positive after costs,
/// with at least one trade taken. Anything else does not pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateVerdict {
    /// OOS compounded return was positive after costs, with trades taken.
    /// This is a statement about the recorded data only.
    Pass,
    /// OOS compounded return was zero, negative, or non-finite.
    Fail,
    /// No trades were taken, so there is no result that could pass.
    NoTrades,
}

impl fmt::Display for GateVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            GateVerdict::Pass => "PASS",
            GateVerdict::Fail => "FAIL",
            GateVerdict::NoTrades => "FAIL (no trades)",
        };
        f.write_str(label)
    }
}

/// One strategy's measured walk-forward outcome, as reported.
///
/// Returns are fractions, not percents: `-0.1799` means -17.99%.
/// `cost_bps_per_side` is the combined fee plus slippage charged on
/// each side of a trade, in basis points (default Step 5 setting:
/// 10 bps fees + 5 bps slippage = 15 bps per side).
#[derive(Debug, Clone, PartialEq)]
pub struct StrategyOutcome {
    /// Human-readable strategy name, e.g. `"RSI mean-reversion"`.
    pub strategy_name: String,
    /// OOS compounded return after costs, as a fraction.
    pub oos_return_fraction: f64,
    /// Buy-and-hold compounded return over the same folds, as a fraction.
    pub benchmark_return_fraction: f64,
    /// Number of walk-forward test folds the result covers.
    pub folds: usize,
    /// Number of trades taken across all test folds.
    pub trades: usize,
    /// Combined fee plus slippage charged per side, in basis points.
    pub cost_bps_per_side: f64,
}

/// Applies the pass gate to a measured OOS return and trade count.
///
/// Passes only when `trades > 0` and `oos_return_fraction` is finite
/// and strictly greater than zero. Zero is a fail: "not positive after
/// costs" does not pass a gate that requires positive after costs.
/// A non-finite return (NaN or infinite) is a fail, never a pass.
#[must_use]
pub fn gate_verdict(oos_return_fraction: f64, trades: usize) -> GateVerdict {
    if trades == 0 {
        return GateVerdict::NoTrades;
    }
    if oos_return_fraction.is_finite() && oos_return_fraction > 0.0 {
        GateVerdict::Pass
    } else {
        GateVerdict::Fail
    }
}

/// Formats a return fraction as a signed percent with two decimals.
///
/// `0.1234` becomes `"+12.34%"` and `-0.1799` becomes `"-17.99%"`.
/// A non-finite input is reported as `"n/a (non-finite)"` rather than
/// dressed up as a number.
#[must_use]
pub fn format_percent(fraction: f64) -> String {
    if !fraction.is_finite() {
        return "n/a (non-finite)".to_string();
    }
    format!("{:+.2}%", fraction * 100.0)
}

/// Builds the plain fail statement for a strategy that did not pass.
///
/// The statement leads with `FAIL`, states the OOS return after costs,
/// the fold and trade counts, the cost assumption, and the buy-and-hold
/// benchmark over the same folds, and says explicitly that this is a
/// negative result and that no profit claim is made. It is intended to
/// be quoted verbatim in reports so a negative result cannot be
/// paraphrased into something softer downstream.
///
/// If the outcome actually passes the gate, this still returns a fail
/// statement only when the gate says fail; for a passing outcome it
/// returns the pass statement from [`plain_result_statement`] instead,
/// so the formatter can never label a pass as a fail or vice versa.
#[must_use]
pub fn plain_fail_statement(outcome: &StrategyOutcome) -> String {
    plain_result_statement(outcome)
}

/// Builds the plain result statement for any outcome, pass or fail.
///
/// Fail statements say the strategy did not pass and that the result is
/// negative. Pass statements say only that the gate was met on the
/// recorded data, and state plainly that this does not establish
/// future profitability. Neither form contains a profit claim.
#[must_use]
pub fn plain_result_statement(outcome: &StrategyOutcome) -> String {
    let verdict = gate_verdict(outcome.oos_return_fraction, outcome.trades);
    let name = outcome.strategy_name.trim();
    let name = if name.is_empty() {
        "unnamed strategy"
    } else {
        name
    };
    let oos = format_percent(outcome.oos_return_fraction);
    let benchmark = format_percent(outcome.benchmark_return_fraction);
    let folds = outcome.folds;
    let trades = outcome.trades;
    let cost = outcome.cost_bps_per_side;
    match verdict {
        GateVerdict::Pass => format!(
            "PASS (gate only): {name} had an out-of-sample compounded return of {oos} \
             after costs ({cost:.1} bps per side) over {folds} walk-forward folds \
             ({trades} trades); buy-and-hold over the same folds returned {benchmark}. \
             Meeting this gate on recorded data does not establish future profitability, \
             and no profit claim is made."
        ),
        GateVerdict::Fail => format!(
            "FAIL: {name} did not pass. Its out-of-sample compounded return was {oos} \
             after costs ({cost:.1} bps per side) over {folds} walk-forward folds \
             ({trades} trades); buy-and-hold over the same folds returned {benchmark}. \
             The pass gate requires a positive out-of-sample return after costs, and \
             this result is not positive. This is a negative result, reported as \
             negative. No profit claim is made."
        ),
        GateVerdict::NoTrades => format!(
            "FAIL (no trades): {name} did not pass. It took no trades over {folds} \
             walk-forward folds, so there is no out-of-sample result that could meet \
             the pass gate (positive return after costs at {cost:.1} bps per side); \
             buy-and-hold over the same folds returned {benchmark}. This is reported \
             as a fail, not as a neutral result. No profit claim is made."
        ),
    }
}

/// Formats a block of result statements, one per strategy, with a header.
///
/// The header counts how many of the strategies failed the gate, so a
/// report containing mostly negative results says so up front instead
/// of burying the count. An empty input produces a header stating that
/// no strategies were evaluated, which is itself not a pass.
#[must_use]
pub fn format_result_block(outcomes: &[StrategyOutcome]) -> String {
    if outcomes.is_empty() {
        return "Walk-forward results: no strategies were evaluated. \
                Nothing passed, because nothing was tested."
            .to_string();
        // Note: the backslash continuation strips leading whitespace.
    }
    let total = outcomes.len();
    let failed = outcomes
        .iter()
        .filter(|o| gate_verdict(o.oos_return_fraction, o.trades) != GateVerdict::Pass)
        .count();
    let mut block = format!(
        "Walk-forward results: {failed} of {total} strategies failed the pass gate \
         (positive out-of-sample compounded return after costs)."
    );
    for outcome in outcomes {
        block.push('\n');
        block.push_str(&plain_result_statement(outcome));
    }
    block
}

/// Phrases that would turn a report into a profit claim.
///
/// Checked case-insensitively by [`contains_profit_claim`]. The list is
/// deliberately narrow: it catches promises and profitability claims,
/// not honest mentions such as "no profit claim is made".
const PROFIT_CLAIM_PHRASES: &[&str] = &[
    "guaranteed profit",
    "guarantees profit",
    "will profit",
    "will be profitable",
    "is profitable",
    "profitable strategy",
    "expected profit",
    "risk-free profit",
    "sure profit",
];

/// Returns true if `text` contains a profit-claim phrase.
///
/// Intended as a guard on report text before publication: statements
/// produced by this module never contain such phrases, and any
/// hand-written summary that does should be rewritten, not shipped.
#[must_use]
pub fn contains_profit_claim(text: &str) -> bool {
    let lowered = text.to_lowercase();
    PROFIT_CLAIM_PHRASES
        .iter()
        .any(|phrase| lowered.contains(phrase))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(oos: f64, trades: usize) -> StrategyOutcome {
        StrategyOutcome {
            strategy_name: "MA crossover".to_string(),
            oos_return_fraction: oos,
            benchmark_return_fraction: -0.2414,
            folds: 47,
            trades,
            cost_bps_per_side: 15.0,
        }
    }

    #[test]
    fn negative_return_fails_the_gate() {
        assert_eq!(gate_verdict(-0.1799, 45), GateVerdict::Fail);
    }

    #[test]
    fn zero_return_fails_the_gate() {
        assert_eq!(gate_verdict(0.0, 10), GateVerdict::Fail);
    }

    #[test]
    fn positive_return_with_trades_passes_the_gate_only() {
        assert_eq!(gate_verdict(0.01, 10), GateVerdict::Pass);
    }

    #[test]
    fn no_trades_cannot_pass_even_with_positive_return() {
        assert_eq!(gate_verdict(0.50, 0), GateVerdict::NoTrades);
    }

    #[test]
    fn non_finite_return_is_a_fail_never_a_pass() {
        assert_eq!(gate_verdict(f64::NAN, 10), GateVerdict::Fail);
        assert_eq!(gate_verdict(f64::INFINITY, 10), GateVerdict::Fail);
        assert_eq!(format_percent(f64::NAN), "n/a (non-finite)");
    }

    #[test]
    fn percent_formatting_is_signed() {
        assert_eq!(format_percent(-0.1799), "-17.99%");
        assert_eq!(format_percent(0.1234), "+12.34%");
        assert_eq!(format_percent(0.0), "+0.00%");
    }

    #[test]
    fn fail_statement_is_plain_and_complete() {
        let text = plain_fail_statement(&outcome(-0.1799, 45));
        assert!(text.starts_with("FAIL: MA crossover did not pass."));
        assert!(text.contains("-17.99%"));
        assert!(text.contains("15.0 bps per side"));
        assert!(text.contains("47 walk-forward folds"));
        assert!(text.contains("45 trades"));
        assert!(text.contains("-24.14%"));
        assert!(text.contains("negative result, reported as negative"));
        assert!(text.contains("No profit claim is made."));
        assert!(!contains_profit_claim(&text));
    }

    #[test]
    fn pass_statement_makes_no_profit_claim() {
        let text = plain_result_statement(&outcome(0.0321, 60));
        assert!(text.starts_with("PASS (gate only):"));
        assert!(text.contains("does not establish future profitability"));
        assert!(!contains_profit_claim(&text));
    }

    #[test]
    fn no_trades_statement_is_a_fail_not_neutral() {
        let text = plain_result_statement(&outcome(0.0, 0));
        assert!(text.starts_with("FAIL (no trades):"));
        assert!(text.contains("reported as a fail, not as a neutral result"));
    }

    #[test]
    fn result_block_counts_failures_up_front() {
        let outcomes = vec![outcome(-0.10, 20), outcome(0.02, 20), outcome(0.0, 0)];
        let block = format_result_block(&outcomes);
        assert!(block.starts_with("Walk-forward results: 2 of 3 strategies failed"));
        assert_eq!(block.lines().count(), 4);
        assert!(!contains_profit_claim(&block));
    }

    #[test]
    fn empty_block_states_nothing_was_tested() {
        let block = format_result_block(&[]);
        assert!(block.contains("no strategies were evaluated"));
        assert!(block.contains("Nothing passed"));
    }

    #[test]
    fn profit_claim_guard_catches_promises() {
        assert!(contains_profit_claim("This is a profitable strategy."));
        assert!(contains_profit_claim("Guaranteed Profit for everyone"));
        assert!(!contains_profit_claim("No profit claim is made."));
    }
}
