//! Strategy vs buy-and-hold benchmark: compounded gap and per-fold wins.
//!
//! In the Step 5 walk-forward comparison, every strategy's out-of-sample
//! (OOS) test folds are also scored against doing nothing clever: holding
//! BTCUSDT for the same test window (buy-and-hold). Given per-fold net
//! returns of one strategy and of the benchmark over identical windows,
//! this module answers two questions: the compounded gap
//! (`prod(1 + r) - 1` chained for both sides, in return points and as a
//! geometric relative-wealth excess), and the per-fold record of wins,
//! losses, and ties against the benchmark.
//!
//! Limits, stated plainly:
//!
//! * Beating buy-and-hold is not profitability. In a falling market a
//!   strategy can beat the benchmark in every fold and still lose money;
//!   the pass gate remains "OOS compounded return positive after costs",
//!   reported as [`BenchmarkReport::strategy_positive`] separately from
//!   [`BenchmarkReport::verdict`]. Read both, never one alone.
//! * Compounding chains 7-day test windows back to back, matching the
//!   contiguous walk-forward schedule, but assumes capital is fully
//!   redeployed each fold with no idle gaps, funding, or taxes.
//! * Returns are fractions (`0.01` = 1%), already net of fees and slippage
//!   as computed by the caller; this module applies no costs itself. The
//!   benchmark return should likewise be net of whatever entry/exit costs
//!   the caller charges it, or the comparison is biased.
//! * A fold win count is a consistency diagnostic, not a significance
//!   test: 47 folds of 7 days are not 47 independent experiments, and a
//!   strategy can win most folds yet lose the compounded race on one
//!   large miss (or the reverse).

/// One test fold's net returns for a strategy and for buy-and-hold over
/// the identical window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldVsBenchmark {
    /// Zero-based fold index within the walk-forward schedule.
    pub fold_index: usize,
    /// Net OOS return of the strategy on this fold (fraction).
    pub strategy_return: f64,
    /// Net return of buy-and-hold on this fold (fraction).
    pub benchmark_return: f64,
}

impl FoldVsBenchmark {
    /// Creates a fold record.
    pub fn new(fold_index: usize, strategy_return: f64, benchmark_return: f64) -> Self {
        Self {
            fold_index,
            strategy_return,
            benchmark_return,
        }
    }
}

/// How one fold went against the benchmark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldOutcome {
    /// Strategy exceeded the benchmark by more than the tie epsilon.
    Win,
    /// Strategy trailed the benchmark by more than the tie epsilon.
    Loss,
    /// Gap within the tie epsilon either way.
    Tie,
}

/// Overall compounded verdict against the benchmark. Says nothing about
/// profitability on its own; see the module docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchmarkVerdict {
    /// Compounded strategy return finished ahead of the benchmark.
    BeatBenchmark,
    /// Compounded gap within the tie epsilon.
    MatchedBenchmark,
    /// Compounded strategy return finished behind the benchmark.
    LaggedBenchmark,
}

impl BenchmarkVerdict {
    /// Short stable label for reports.
    pub fn label(self) -> &'static str {
        match self {
            BenchmarkVerdict::BeatBenchmark => "beat-benchmark",
            BenchmarkVerdict::MatchedBenchmark => "matched-benchmark",
            BenchmarkVerdict::LaggedBenchmark => "lagged-benchmark",
        }
    }
}

/// Comparison settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BenchmarkGapConfig {
    /// Gaps with absolute value at or below this count as ties (per fold)
    /// or as matched (compounded). Default `1e-9` is effectively exact;
    /// raise it (e.g. `0.0001` = 1bp) to ignore meaningless differences.
    pub tie_epsilon: f64,
}

impl Default for BenchmarkGapConfig {
    fn default() -> Self {
        Self { tie_epsilon: 1e-9 }
    }
}

impl BenchmarkGapConfig {
    /// Valid when the epsilon is finite and non-negative.
    pub fn is_valid(&self) -> bool {
        self.tie_epsilon.is_finite() && self.tie_epsilon >= 0.0
    }
}

/// Per-fold gap analysis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldBenchmarkGap {
    /// Zero-based fold index, copied from the input.
    pub fold_index: usize,
    /// Net strategy return on this fold (fraction).
    pub strategy_return: f64,
    /// Net benchmark return on this fold (fraction).
    pub benchmark_return: f64,
    /// `strategy_return - benchmark_return`, in return points.
    pub gap: f64,
    /// Win/loss/tie under the tie epsilon used.
    pub outcome: FoldOutcome,
}

/// Why a benchmark comparison could not be produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchmarkGapError {
    /// No folds were supplied.
    Empty,
    /// A fold carried a NaN or infinite return.
    NonFinite {
        /// Index of the offending fold.
        fold_index: usize,
    },
    /// A return below `-1.0` (losing more than the capital) cannot be
    /// compounded for a long-only unleveraged strategy or benchmark.
    ReturnBelowMinusOne {
        /// Index of the offending fold.
        fold_index: usize,
    },
    /// Tie epsilon was negative or non-finite.
    InvalidEpsilon,
}

/// Aggregate strategy-vs-benchmark report over all folds of one strategy.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkReport {
    /// Per-fold results, in input order.
    pub folds: Vec<FoldBenchmarkGap>,
    /// Compounded strategy return: `prod(1 + strategy_return) - 1`.
    pub compounded_strategy: f64,
    /// Compounded benchmark return: `prod(1 + benchmark_return) - 1`.
    pub compounded_benchmark: f64,
    /// `compounded_strategy - compounded_benchmark`, in return points.
    pub compounded_gap: f64,
    /// Geometric compounded excess
    /// `(1 + compounded_strategy) / (1 + compounded_benchmark) - 1`;
    /// `None` when the benchmark compounded to a total loss.
    pub compounded_geometric_excess: Option<f64>,
    /// Folds the strategy won against the benchmark.
    pub wins: usize,
    /// Folds the strategy lost against the benchmark.
    pub losses: usize,
    /// Folds tied within the tie epsilon.
    pub ties: usize,
    /// `wins / total folds`.
    pub win_fraction: f64,
    /// `wins / (wins + losses)`, ignoring ties; `None` if all tied.
    pub decided_win_fraction: Option<f64>,
    /// Compounded verdict versus the benchmark.
    pub verdict: BenchmarkVerdict,
    /// The actual pass gate: compounded strategy return strictly
    /// positive after costs. Independent of [`Self::verdict`]; beating
    /// the benchmark while this is `false` is still a losing strategy.
    pub strategy_positive: bool,
}

/// Chains fold returns into one compounded return: `prod(1 + r) - 1`.
/// Returns `None` for empty input, a non-finite return, or a return
/// below `-1.0`, none of which compound meaningfully.
pub fn compounded_return(returns: &[f64]) -> Option<f64> {
    if returns.is_empty() {
        return None;
    }
    let mut wealth = 1.0;
    for &r in returns {
        if !r.is_finite() || r < -1.0 {
            return None;
        }
        wealth *= 1.0 + r;
    }
    Some(wealth - 1.0)
}

/// Classifies one gap as win/loss/tie under a tie epsilon.
pub fn classify_gap(gap: f64, tie_epsilon: f64) -> FoldOutcome {
    if gap > tie_epsilon {
        FoldOutcome::Win
    } else if gap < -tie_epsilon {
        FoldOutcome::Loss
    } else {
        FoldOutcome::Tie
    }
}

/// Analyses one fold. Assumes finite returns at or above `-1.0`;
/// see [`analyze`] for checks.
pub fn analyze_fold(fold: &FoldVsBenchmark, config: &BenchmarkGapConfig) -> FoldBenchmarkGap {
    let gap = fold.strategy_return - fold.benchmark_return;
    FoldBenchmarkGap {
        fold_index: fold.fold_index,
        strategy_return: fold.strategy_return,
        benchmark_return: fold.benchmark_return,
        gap,
        outcome: classify_gap(gap, config.tie_epsilon),
    }
}

/// Builds the aggregate report for one strategy's folds. Fails on empty
/// input, non-finite or below-`-1.0` returns, or an invalid tie epsilon
/// rather than silently dropping folds, so a report always covers every
/// fold the walk-forward produced.
pub fn analyze(
    folds: &[FoldVsBenchmark],
    config: &BenchmarkGapConfig,
) -> Result<BenchmarkReport, BenchmarkGapError> {
    if !config.is_valid() {
        return Err(BenchmarkGapError::InvalidEpsilon);
    }
    if folds.is_empty() {
        return Err(BenchmarkGapError::Empty);
    }
    for fold in folds {
        if !fold.strategy_return.is_finite() || !fold.benchmark_return.is_finite() {
            return Err(BenchmarkGapError::NonFinite {
                fold_index: fold.fold_index,
            });
        }
        if fold.strategy_return < -1.0 || fold.benchmark_return < -1.0 {
            return Err(BenchmarkGapError::ReturnBelowMinusOne {
                fold_index: fold.fold_index,
            });
        }
    }

    let gaps: Vec<FoldBenchmarkGap> = folds.iter().map(|f| analyze_fold(f, config)).collect();
    let n = gaps.len() as f64;
    // Inputs were validated above, so compounding cannot fail here.
    let strategy_returns: Vec<f64> = gaps.iter().map(|g| g.strategy_return).collect();
    let benchmark_returns: Vec<f64> = gaps.iter().map(|g| g.benchmark_return).collect();
    let compounded_strategy = compounded_return(&strategy_returns).unwrap_or(0.0);
    let compounded_benchmark = compounded_return(&benchmark_returns).unwrap_or(0.0);
    let compounded_gap = compounded_strategy - compounded_benchmark;
    let compounded_geometric_excess = if compounded_benchmark > -1.0 {
        Some((1.0 + compounded_strategy) / (1.0 + compounded_benchmark) - 1.0)
    } else {
        None
    };

    let wins = gaps
        .iter()
        .filter(|g| g.outcome == FoldOutcome::Win)
        .count();
    let losses = gaps
        .iter()
        .filter(|g| g.outcome == FoldOutcome::Loss)
        .count();
    let ties = gaps.len() - wins - losses;
    let decided = wins + losses;
    let decided_win_fraction = if decided > 0 {
        Some(wins as f64 / decided as f64)
    } else {
        None
    };

    let verdict = match classify_gap(compounded_gap, config.tie_epsilon) {
        FoldOutcome::Win => BenchmarkVerdict::BeatBenchmark,
        FoldOutcome::Loss => BenchmarkVerdict::LaggedBenchmark,
        FoldOutcome::Tie => BenchmarkVerdict::MatchedBenchmark,
    };

    Ok(BenchmarkReport {
        folds: gaps,
        compounded_strategy,
        compounded_benchmark,
        compounded_gap,
        compounded_geometric_excess,
        wins,
        losses,
        ties,
        win_fraction: wins as f64 / n,
        decided_win_fraction,
        verdict,
        strategy_positive: compounded_strategy > 0.0,
    })
}

impl BenchmarkReport {
    /// One-line human summary. It always shows the strategy's own
    /// compounded return next to the benchmark gap, so "beat the
    /// benchmark" can never be read as "made money" when it did not.
    pub fn summary_line(&self, strategy: &str) -> String {
        format!(
            "{strategy}: folds={} compounded {:+.2}% vs buy-hold {:+.2}% \
             gap {:+.2}pp verdict={} positive={} wins={} losses={} ties={} \
             win-rate {:.0}%",
            self.folds.len(),
            self.compounded_strategy * 100.0,
            self.compounded_benchmark * 100.0,
            self.compounded_gap * 100.0,
            self.verdict.label(),
            self.strategy_positive,
            self.wins,
            self.losses,
            self.ties,
            self.win_fraction * 100.0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    fn f(i: usize, strategy: f64, benchmark: f64) -> FoldVsBenchmark {
        FoldVsBenchmark::new(i, strategy, benchmark)
    }

    #[test]
    fn compounding_chains_fold_returns() {
        // +10% then -10% compounds to -1%, not 0%.
        assert!(close(
            compounded_return(&[0.10, -0.10]).expect("valid"),
            -0.01
        ));
        assert!(close(compounded_return(&[0.0, 0.0]).expect("zeros"), 0.0));
        assert!(compounded_return(&[]).is_none());
        assert!(compounded_return(&[f64::NAN]).is_none());
        assert!(compounded_return(&[-1.5]).is_none());
        // A total loss is representable and compounds to -100%.
        assert!(close(
            compounded_return(&[0.5, -1.0]).expect("wipeout"),
            -1.0
        ));
    }

    #[test]
    fn per_fold_gap_and_outcome() {
        let cfg = BenchmarkGapConfig::default();
        let g = analyze_fold(&f(2, 0.05, -0.05), &cfg);
        assert_eq!(g.fold_index, 2);
        assert!(close(g.gap, 0.10));
        assert_eq!(g.outcome, FoldOutcome::Win);
        // Losing less than a wiped-out benchmark is still a fold win.
        let wiped = analyze_fold(&f(0, -0.5, -1.0), &cfg);
        assert_eq!(wiped.outcome, FoldOutcome::Win);
    }

    #[test]
    fn tie_epsilon_classifies_small_gaps() {
        let eps = 0.0001;
        assert_eq!(classify_gap(eps, eps), FoldOutcome::Tie);
        assert_eq!(classify_gap(-eps, eps), FoldOutcome::Tie);
        assert_eq!(classify_gap(0.0002, eps), FoldOutcome::Win);
        assert_eq!(classify_gap(-0.0002, eps), FoldOutcome::Loss);
        // Default epsilon is effectively exact.
        let exact = BenchmarkGapConfig::default().tie_epsilon;
        assert_eq!(classify_gap(0.0, exact), FoldOutcome::Tie);
        assert_eq!(classify_gap(1e-6, exact), FoldOutcome::Win);
    }

    #[test]
    fn report_counts_and_compounded_gap() {
        let cfg = BenchmarkGapConfig::default();
        let folds = [
            f(0, 0.10, 0.02),
            f(1, 0.05, 0.01),
            f(2, -0.04, 0.03),
            f(3, 0.02, 0.02),
            f(4, 0.03, -0.01),
        ];
        let r = analyze(&folds, &cfg).expect("valid folds");
        assert_eq!((r.wins, r.losses, r.ties), (3, 1, 1));
        assert!(close(r.win_fraction, 0.6));
        assert!(close(r.decided_win_fraction.expect("decided"), 0.75));
        let expect_strategy = 1.10 * 1.05 * 0.96 * 1.02 * 1.03 - 1.0;
        let expect_benchmark = 1.02 * 1.01 * 1.03 * 1.02 * 0.99 - 1.0;
        assert!(close(r.compounded_strategy, expect_strategy));
        assert!(close(r.compounded_benchmark, expect_benchmark));
        assert!(close(r.compounded_gap, expect_strategy - expect_benchmark));
        let geo = r.compounded_geometric_excess.expect("benchmark alive");
        assert!(close(
            geo,
            (1.0 + expect_strategy) / (1.0 + expect_benchmark) - 1.0
        ));
        assert_eq!(r.verdict, BenchmarkVerdict::BeatBenchmark);
        assert!(r.strategy_positive);
        assert!(r.summary_line("rsi").contains("verdict=beat-benchmark"));
    }

    #[test]
    fn beating_benchmark_can_still_lose_money() {
        // Falling market: strategy loses less than holding every fold.
        let cfg = BenchmarkGapConfig::default();
        let folds = [f(0, -0.02, -0.10), f(1, -0.01, -0.08), f(2, -0.03, -0.05)];
        let r = analyze(&folds, &cfg).expect("valid folds");
        assert_eq!(r.wins, 3);
        assert_eq!(r.verdict, BenchmarkVerdict::BeatBenchmark);
        // The pass gate is separate and it fails: compounded is negative.
        assert!(r.compounded_strategy < 0.0);
        assert!(!r.strategy_positive);
        assert!(r.summary_line("ma").contains("positive=false"));
    }

    #[test]
    fn positive_strategy_can_still_lag_benchmark() {
        // Rising market: strategy makes money but holding made more.
        let cfg = BenchmarkGapConfig::default();
        let folds = [f(0, 0.02, 0.10), f(1, 0.03, 0.08)];
        let r = analyze(&folds, &cfg).expect("valid folds");
        assert_eq!((r.wins, r.losses), (0, 2));
        assert_eq!(r.verdict, BenchmarkVerdict::LaggedBenchmark);
        assert!(r.strategy_positive);
        assert!(r.compounded_gap < 0.0);
        assert!(close(r.decided_win_fraction.expect("decided"), 0.0));
    }

    #[test]
    fn winning_most_folds_can_lose_compounded_race() {
        // Three small wins, one large miss: the win count flatters.
        let cfg = BenchmarkGapConfig::default();
        let folds = [
            f(0, 0.01, 0.0),
            f(1, 0.01, 0.0),
            f(2, 0.01, 0.0),
            f(3, -0.20, 0.0),
        ];
        let r = analyze(&folds, &cfg).expect("valid folds");
        assert_eq!(r.wins, 3);
        assert!(close(r.win_fraction, 0.75));
        assert_eq!(r.verdict, BenchmarkVerdict::LaggedBenchmark);
        assert!(!r.strategy_positive);
    }

    #[test]
    fn all_ties_have_no_decided_fraction() {
        let cfg = BenchmarkGapConfig { tie_epsilon: 0.01 };
        let folds = [f(0, 0.005, 0.0), f(1, -0.005, 0.0)];
        let r = analyze(&folds, &cfg).expect("valid folds");
        assert_eq!((r.wins, r.losses, r.ties), (0, 0, 2));
        assert!(r.decided_win_fraction.is_none());
        assert_eq!(r.verdict, BenchmarkVerdict::MatchedBenchmark);
    }

    #[test]
    fn rejects_empty_non_finite_below_minus_one_and_bad_epsilon() {
        let cfg = BenchmarkGapConfig::default();
        assert_eq!(analyze(&[], &cfg), Err(BenchmarkGapError::Empty));
        let nan = [f(7, f64::NAN, 0.0)];
        let err = BenchmarkGapError::NonFinite { fold_index: 7 };
        assert_eq!(analyze(&nan, &cfg), Err(err));
        let wiped = [f(3, -1.5, 0.0)];
        let err = BenchmarkGapError::ReturnBelowMinusOne { fold_index: 3 };
        assert_eq!(analyze(&wiped, &cfg), Err(err));
        let bad = BenchmarkGapConfig { tie_epsilon: -0.1 };
        assert!(!bad.is_valid());
        let folds = [f(0, 0.01, 0.01)];
        assert_eq!(
            analyze(&folds, &bad),
            Err(BenchmarkGapError::InvalidEpsilon)
        );
    }
}
