//! Train-only parameter selection for walk-forward backtests.
//!
//! In each fold, every candidate is scored on the train window only, the
//! winner is frozen, and only then is it evaluated on the following
//! out-of-sample window. This module implements the selection step only:
//! no backtesting, no I/O, no evaluation.
//!
//! The train-only rule is enforced by construction: [`CandidateScore`]
//! has train-metric fields only, so selection cannot peek at test
//! results. Callers must still score honestly on train data (closed-bar
//! signals, next-open fills, fees and slippage included); this module
//! cannot verify that. Grid selection also overfits the train window to
//! some degree, so a selected pair is not evidence of future performance.
//!
//! Selection is deterministic and input-order independent. Candidates
//! within a caller-supplied epsilon of the best train metric are tied,
//! and ties break by: (1) lower train max drawdown, (2) fewer train
//! trades, (3) smaller fast window, then smaller slow window.

use std::collections::BTreeSet;
use std::fmt;

/// Default fast moving-average windows for the Step 4 grid.
pub const DEFAULT_FAST_WINDOWS: [usize; 4] = [5, 9, 12, 21];
/// Default slow moving-average windows for the Step 4 grid.
pub const DEFAULT_SLOW_WINDOWS: [usize; 4] = [21, 30, 50, 100];

/// A moving-average crossover parameter pair, in bars.
///
/// Valid pairs satisfy `1 <= fast < slow`. Ordering is lexicographic by
/// `(fast, slow)`, which is also the final tie-break order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MaParams {
    /// Fast moving-average window, in bars.
    pub fast: usize,
    /// Slow moving-average window, in bars.
    pub slow: usize,
}

impl MaParams {
    /// Creates a pair, or `None` unless `1 <= fast < slow`.
    pub const fn new(fast: usize, slow: usize) -> Option<Self> {
        if fast >= 1 && fast < slow {
            Some(Self { fast, slow })
        } else {
            None
        }
    }

    /// Whether this pair satisfies `1 <= fast < slow`.
    pub const fn is_valid(&self) -> bool {
        self.fast >= 1 && self.fast < self.slow
    }
}

impl fmt::Display for MaParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.fast, self.slow)
    }
}

/// Builds the deduplicated, lexicographically sorted grid of valid pairs
/// from `fasts` and `slows`, keeping only `fast < slow`.
pub fn ma_grid(fasts: &[usize], slows: &[usize]) -> Vec<MaParams> {
    let mut grid = BTreeSet::new();
    for &fast in fasts {
        for &slow in slows {
            if let Some(params) = MaParams::new(fast, slow) {
                grid.insert(params);
            }
        }
    }
    grid.into_iter().collect()
}

/// The default Step 4 grid: fast `[5, 9, 12, 21]` by slow
/// `[21, 30, 50, 100]` with `fast < slow`, giving 15 pairs.
pub fn default_ma_grid() -> Vec<MaParams> {
    ma_grid(&DEFAULT_FAST_WINDOWS, &DEFAULT_SLOW_WINDOWS)
}

/// One candidate's score, measured on the train window only.
///
/// `train_metric` is the primary criterion, higher is better (for
/// example train net return or Sharpe ratio, after costs).
/// `train_max_drawdown` is a non-negative fraction (`0.10` = 10%) used
/// only for tie-breaking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandidateScore {
    /// The parameter pair that was scored.
    pub params: MaParams,
    /// Primary train metric; higher is better. Must be finite.
    pub train_metric: f64,
    /// Train maximum drawdown as a non-negative fraction.
    pub train_max_drawdown: f64,
    /// Number of trades taken on the train window.
    pub train_trades: usize,
}

impl CandidateScore {
    /// Creates a candidate score from train-window measurements.
    pub fn new(
        params: MaParams,
        train_metric: f64,
        train_max_drawdown: f64,
        train_trades: usize,
    ) -> Self {
        Self {
            params,
            train_metric,
            train_max_drawdown,
            train_trades,
        }
    }
}

/// Why selection was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectError {
    /// No candidates were supplied.
    EmptyCandidates,
    /// A candidate's parameters violate `1 <= fast < slow`.
    InvalidParams(MaParams),
    /// A candidate's train metric is NaN or infinite.
    NonFiniteMetric(MaParams),
    /// A candidate's train drawdown is NaN, infinite, or negative.
    InvalidDrawdown(MaParams),
    /// The same parameter pair was supplied more than once.
    DuplicateParams(MaParams),
    /// The tie epsilon is NaN, infinite, or negative.
    InvalidEpsilon,
}

impl fmt::Display for SelectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyCandidates => write!(f, "no candidates supplied"),
            Self::InvalidParams(p) => write!(f, "invalid MA params {p}"),
            Self::NonFiniteMetric(p) => write!(f, "non-finite train metric for {p}"),
            Self::InvalidDrawdown(p) => write!(f, "invalid train drawdown for {p}"),
            Self::DuplicateParams(p) => write!(f, "duplicate candidate {p}"),
            Self::InvalidEpsilon => write!(f, "tie epsilon must be finite and >= 0"),
        }
    }
}

impl std::error::Error for SelectError {}

/// The outcome of a selection: the frozen winner for the test window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    /// The selected parameter pair.
    pub params: MaParams,
    /// The selected candidate's own train metric; with a non-zero tie
    /// epsilon this may sit slightly below `best_train_metric`.
    pub train_metric: f64,
    /// The highest train metric among all candidates.
    pub best_train_metric: f64,
    /// How many candidates were within the tie epsilon of the best.
    pub tied_count: usize,
    /// How many candidates were considered in total.
    pub candidates_considered: usize,
    /// Selected train metric minus the best other candidate's, or `None`
    /// for a single candidate. Negative only when a tie epsilon let a
    /// secondary criterion override a small metric deficit.
    pub margin_over_runner_up: Option<f64>,
}

fn validate(candidates: &[CandidateScore]) -> Result<(), SelectError> {
    if candidates.is_empty() {
        return Err(SelectError::EmptyCandidates);
    }
    let mut seen = BTreeSet::new();
    for candidate in candidates {
        if !candidate.params.is_valid() {
            return Err(SelectError::InvalidParams(candidate.params));
        }
        if !candidate.train_metric.is_finite() {
            return Err(SelectError::NonFiniteMetric(candidate.params));
        }
        if !candidate.train_max_drawdown.is_finite() || candidate.train_max_drawdown < 0.0 {
            return Err(SelectError::InvalidDrawdown(candidate.params));
        }
        if !seen.insert(candidate.params) {
            return Err(SelectError::DuplicateParams(candidate.params));
        }
    }
    Ok(())
}

/// Tie-break order among metric-tied candidates: lower drawdown, then
/// fewer trades, then lexicographically smaller parameters.
fn tie_break_cmp(a: &CandidateScore, b: &CandidateScore) -> std::cmp::Ordering {
    a.train_max_drawdown
        .total_cmp(&b.train_max_drawdown)
        .then_with(|| a.train_trades.cmp(&b.train_trades))
        .then_with(|| a.params.cmp(&b.params))
}

/// Selects the best candidate by train metric, breaking exact metric
/// ties deterministically (see the module docs for the order).
pub fn select_best(candidates: &[CandidateScore]) -> Result<Selection, SelectError> {
    select_best_with_epsilon(candidates, 0.0)
}

/// Like [`select_best`], but candidates within `tie_epsilon` of the best
/// train metric are treated as tied and resolved by the secondary
/// criteria. The result does not depend on the input order.
pub fn select_best_with_epsilon(
    candidates: &[CandidateScore],
    tie_epsilon: f64,
) -> Result<Selection, SelectError> {
    if !tie_epsilon.is_finite() || tie_epsilon < 0.0 {
        return Err(SelectError::InvalidEpsilon);
    }
    validate(candidates)?;
    // Validation guarantees a non-empty slice of finite metrics.
    let best_train_metric = candidates
        .iter()
        .map(|c| c.train_metric)
        .fold(f64::NEG_INFINITY, f64::max);
    let tied: Vec<&CandidateScore> = candidates
        .iter()
        .filter(|c| c.train_metric >= best_train_metric - tie_epsilon)
        .collect();
    let selected = tied
        .iter()
        .min_by(|a, b| tie_break_cmp(a, b))
        .expect("tied set contains at least the best candidate");
    let runner_up_metric = candidates
        .iter()
        .filter(|c| c.params != selected.params)
        .map(|c| c.train_metric)
        .fold(None, |acc: Option<f64>, m| {
            Some(acc.map_or(m, |best| best.max(m)))
        });
    Ok(Selection {
        params: selected.params,
        train_metric: selected.train_metric,
        best_train_metric,
        tied_count: tied.len(),
        candidates_considered: candidates.len(),
        margin_over_runner_up: runner_up_metric.map(|m| selected.train_metric - m),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(fast: usize, slow: usize, metric: f64, dd: f64, trades: usize) -> CandidateScore {
        let params = MaParams::new(fast, slow).expect("valid test params");
        CandidateScore::new(params, metric, dd, trades)
    }

    #[test]
    fn default_grid_has_15_valid_sorted_pairs() {
        let grid = default_ma_grid();
        assert_eq!(grid.len(), 15);
        assert!(grid.iter().all(MaParams::is_valid));
        assert!(grid.windows(2).all(|w| w[0] < w[1]));
        assert!(!grid.contains(&MaParams { fast: 21, slow: 21 }));
        assert_eq!(grid[0], MaParams { fast: 5, slow: 21 });
        assert_eq!(
            grid[14],
            MaParams {
                fast: 21,
                slow: 100
            }
        );
        assert_eq!(
            ma_grid(&[9, 9, 0, 30], &[21, 21, 10]),
            vec![
                MaParams { fast: 9, slow: 10 },
                MaParams { fast: 9, slow: 21 }
            ]
        );
    }

    #[test]
    fn best_train_metric_wins_regardless_of_order() {
        let candidates = vec![
            cand(5, 21, 0.02, 0.05, 40),
            cand(9, 30, 0.07, 0.20, 25),
            cand(12, 50, -0.01, 0.01, 10),
        ];
        let forward = select_best(&candidates).expect("selection");
        let mut reversed = candidates.clone();
        reversed.reverse();
        assert_eq!(forward, select_best(&reversed).expect("selection"));
        assert_eq!(forward.params, MaParams { fast: 9, slow: 30 });
        assert_eq!(forward.tied_count, 1);
        assert_eq!(forward.candidates_considered, 3);
        let margin = forward.margin_over_runner_up.expect("margin");
        assert!((margin - 0.05).abs() < 1e-12);
    }

    #[test]
    fn exact_tie_prefers_lower_drawdown_then_fewer_trades() {
        let by_dd = vec![cand(5, 21, 0.05, 0.18, 10), cand(9, 30, 0.05, 0.09, 90)];
        let picked = select_best(&by_dd).expect("selection");
        assert_eq!(picked.params, MaParams { fast: 9, slow: 30 });
        assert_eq!(picked.tied_count, 2);
        let by_trades = vec![cand(5, 21, 0.05, 0.10, 60), cand(9, 30, 0.05, 0.10, 20)];
        let picked = select_best(&by_trades).expect("selection");
        assert_eq!(picked.params, MaParams { fast: 9, slow: 30 });
    }

    #[test]
    fn full_tie_prefers_lexicographically_smallest() {
        let candidates = vec![
            cand(12, 50, 0.03, 0.10, 20),
            cand(5, 100, 0.03, 0.10, 20),
            cand(5, 21, 0.03, 0.10, 20),
        ];
        let picked = select_best(&candidates).expect("selection");
        assert_eq!(picked.params, MaParams { fast: 5, slow: 21 });
        assert_eq!(picked.tied_count, 3);
    }

    #[test]
    fn epsilon_groups_near_ties_but_not_clear_gaps() {
        let candidates = vec![cand(5, 21, 0.0500, 0.25, 80), cand(9, 30, 0.0495, 0.08, 15)];
        let strict = select_best(&candidates).expect("selection");
        assert_eq!(strict.params, MaParams { fast: 5, slow: 21 });
        let tolerant = select_best_with_epsilon(&candidates, 0.001).expect("selection");
        assert_eq!(tolerant.params, MaParams { fast: 9, slow: 30 });
        assert_eq!(tolerant.tied_count, 2);
        assert!((tolerant.best_train_metric - 0.05).abs() < 1e-12);
        let margin = tolerant.margin_over_runner_up.expect("margin");
        assert!((margin + 0.0005).abs() < 1e-12);
    }

    #[test]
    fn single_candidate_has_no_margin() {
        let picked = select_best(&[cand(9, 21, -0.04, 0.12, 7)]).expect("selection");
        assert_eq!(picked.params, MaParams { fast: 9, slow: 21 });
        assert_eq!(picked.margin_over_runner_up, None);
        assert_eq!(picked.tied_count, 1);
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let p = MaParams { fast: 5, slow: 21 };
        assert_eq!(select_best(&[]), Err(SelectError::EmptyCandidates));
        let nan = [cand(5, 21, f64::NAN, 0.1, 1)];
        assert_eq!(select_best(&nan), Err(SelectError::NonFiniteMetric(p)));
        assert_eq!(
            select_best(&[cand(5, 21, 0.1, -0.1, 1)]),
            Err(SelectError::InvalidDrawdown(p))
        );
        let dup = vec![cand(5, 21, 0.1, 0.1, 1), cand(5, 21, 0.2, 0.1, 2)];
        assert_eq!(select_best(&dup), Err(SelectError::DuplicateParams(p)));
        let bad = CandidateScore::new(MaParams { fast: 21, slow: 21 }, 0.1, 0.1, 1);
        let bad_p = MaParams { fast: 21, slow: 21 };
        assert_eq!(select_best(&[bad]), Err(SelectError::InvalidParams(bad_p)));
        let one = [cand(5, 21, 0.1, 0.1, 1)];
        assert_eq!(
            select_best_with_epsilon(&one, -0.1),
            Err(SelectError::InvalidEpsilon)
        );
    }
}
