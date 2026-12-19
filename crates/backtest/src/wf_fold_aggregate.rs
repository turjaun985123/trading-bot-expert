//! Aggregation of walk-forward fold returns.
//!
//! Each out-of-sample (OOS) fold yields one return fraction (for example
//! `-0.03` for a 3% loss over that fold's test window, after fees and
//! slippage). This module summarises a sequence of such folds: the
//! compounded return obtained by chaining them, the arithmetic mean and
//! median fold return, and the worst (and best) fold.
//!
//! Compounding is the headline number: fold returns multiply, they do not
//! add, so the mean fold return times the fold count overstates the total
//! whenever returns vary. All figures here are descriptive summaries of
//! measured past folds; none of them predicts future performance, and a
//! compounded gain over a handful of folds is not evidence of an edge.

/// One fold's out-of-sample return, as a fraction (`0.05` = +5%).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldReturn {
    /// Zero-based fold index, in chronological order.
    pub fold_index: usize,
    /// Return fraction over the fold's test window, net of costs.
    pub return_fraction: f64,
}

impl FoldReturn {
    /// Creates a fold return, returning `None` unless the fraction is
    /// finite and at least `-1.0` (a long-only fold cannot lose more than
    /// the capital committed to it).
    pub fn new(fold_index: usize, return_fraction: f64) -> Option<Self> {
        if is_valid_return(return_fraction) {
            Some(Self {
                fold_index,
                return_fraction,
            })
        } else {
            None
        }
    }
}

/// Whether a return fraction is usable: finite and `>= -1.0`.
pub fn is_valid_return(return_fraction: f64) -> bool {
    return_fraction.is_finite() && return_fraction >= -1.0
}

/// Aggregate summary over a sequence of fold returns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldAggregate {
    /// Number of folds aggregated.
    pub folds: usize,
    /// Chained return `prod(1 + r_i) - 1` over all folds.
    pub compounded_return: f64,
    /// Final equity multiple `prod(1 + r_i)`; `1.0` is break-even.
    pub equity_multiple: f64,
    /// Arithmetic mean fold return.
    pub mean_return: f64,
    /// Median fold return (mean of the two middle values for even counts).
    pub median_return: f64,
    /// Geometric mean fold return, `equity_multiple^(1/folds) - 1`; the
    /// constant per-fold return that would compound to the same total.
    pub geometric_mean_return: f64,
    /// Population standard deviation of fold returns.
    pub std_dev_return: f64,
    /// Fold with the lowest return (earliest on ties).
    pub worst_fold: FoldReturn,
    /// Fold with the highest return (earliest on ties).
    pub best_fold: FoldReturn,
    /// Folds with a strictly positive return.
    pub positive_folds: usize,
    /// Folds with a strictly negative return.
    pub negative_folds: usize,
    /// Folds with an exactly zero return.
    pub flat_folds: usize,
}

/// Validates every return, returning `None` on empty input or any invalid
/// (non-finite or below `-1.0`) value.
fn validated(returns: &[f64]) -> Option<&[f64]> {
    if returns.is_empty() || !returns.iter().all(|&r| is_valid_return(r)) {
        None
    } else {
        Some(returns)
    }
}

/// Compounded return from chaining fold returns: `prod(1 + r_i) - 1`.
/// `None` for empty input or any invalid return.
pub fn compounded_return(returns: &[f64]) -> Option<f64> {
    validated(returns).map(|rs| rs.iter().map(|r| 1.0 + r).product::<f64>() - 1.0)
}

/// Arithmetic mean fold return, or `None` for empty/invalid input.
pub fn mean_return(returns: &[f64]) -> Option<f64> {
    validated(returns).map(|rs| rs.iter().sum::<f64>() / rs.len() as f64)
}

/// Median fold return, or `None` for empty/invalid input. The input order
/// is preserved; sorting happens on a copy.
pub fn median_return(returns: &[f64]) -> Option<f64> {
    let rs = validated(returns)?;
    let mut sorted: Vec<f64> = rs.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        Some(sorted[mid])
    } else {
        Some((sorted[mid - 1] + sorted[mid]) / 2.0)
    }
}

/// The worst fold (lowest return, earliest on ties), or `None` for empty
/// input or any invalid return.
pub fn worst_fold(folds: &[FoldReturn]) -> Option<FoldReturn> {
    extreme_fold(folds, true)
}

/// The best fold (highest return, earliest on ties), or `None` for empty
/// input or any invalid return.
pub fn best_fold(folds: &[FoldReturn]) -> Option<FoldReturn> {
    extreme_fold(folds, false)
}

fn extreme_fold(folds: &[FoldReturn], worst: bool) -> Option<FoldReturn> {
    if folds.is_empty() || !folds.iter().all(|f| is_valid_return(f.return_fraction)) {
        return None;
    }
    folds.iter().copied().reduce(|best, fold| {
        let better = if worst {
            fold.return_fraction < best.return_fraction
        } else {
            fold.return_fraction > best.return_fraction
        };
        if better {
            fold
        } else {
            best
        }
    })
}

/// Full aggregate over fold returns, or `None` for empty input or any
/// invalid return. Folds are taken in the order given; compounding is
/// order-independent, but worst/best tie-breaking follows input order.
pub fn aggregate_folds(folds: &[FoldReturn]) -> Option<FoldAggregate> {
    let returns: Vec<f64> = folds.iter().map(|f| f.return_fraction).collect();
    let rs = validated(&returns)?;
    let equity_multiple: f64 = rs.iter().map(|r| 1.0 + r).product();
    let mean = rs.iter().sum::<f64>() / rs.len() as f64;
    let variance = rs.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / rs.len() as f64;
    Some(FoldAggregate {
        folds: rs.len(),
        compounded_return: equity_multiple - 1.0,
        equity_multiple,
        mean_return: mean,
        median_return: median_return(rs)?,
        geometric_mean_return: equity_multiple.powf(1.0 / rs.len() as f64) - 1.0,
        std_dev_return: variance.sqrt(),
        worst_fold: worst_fold(folds)?,
        best_fold: best_fold(folds)?,
        positive_folds: rs.iter().filter(|&&r| r > 0.0).count(),
        negative_folds: rs.iter().filter(|&&r| r < 0.0).count(),
        flat_folds: rs.iter().filter(|&&r| r == 0.0).count(),
    })
}

/// Convenience aggregate over bare return fractions, assigning fold indices
/// by position. Same validity rules as [`aggregate_folds`].
pub fn aggregate_returns(returns: &[f64]) -> Option<FoldAggregate> {
    let folds: Vec<FoldReturn> = returns
        .iter()
        .enumerate()
        .map(|(fold_index, &return_fraction)| FoldReturn {
            fold_index,
            return_fraction,
        })
        .collect();
    aggregate_folds(&folds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-12, "{actual} != {expected}");
    }

    #[test]
    fn invalid_returns_are_rejected() {
        assert!(FoldReturn::new(0, -1.0).is_some());
        assert!(FoldReturn::new(0, -1.01).is_none());
        assert!(FoldReturn::new(0, f64::NAN).is_none());
        assert!(FoldReturn::new(0, f64::INFINITY).is_none());
        assert!(compounded_return(&[]).is_none());
        assert!(mean_return(&[0.1, f64::NAN]).is_none());
        assert!(median_return(&[-2.0]).is_none());
        assert!(aggregate_returns(&[]).is_none());
        assert!(worst_fold(&[]).is_none());
    }

    #[test]
    fn compounding_multiplies_not_adds() {
        // +10% then -10% nets -1%, not 0%.
        close(compounded_return(&[0.10, -0.10]).expect("valid"), -0.01);
        close(compounded_return(&[0.05]).expect("valid"), 0.05);
        close(compounded_return(&[0.0, 0.0, 0.0]).expect("valid"), 0.0);
        // A total-loss fold wipes out the chain.
        close(compounded_return(&[0.50, -1.0, 0.50]).expect("valid"), -1.0);
    }

    #[test]
    fn mean_and_median() {
        let returns = [0.10, -0.20, 0.05, 0.15];
        close(mean_return(&returns).expect("valid"), 0.025);
        // Sorted: -0.20, 0.05, 0.10, 0.15 -> median (0.05 + 0.10) / 2.
        close(median_return(&returns).expect("valid"), 0.075);
        close(median_return(&[0.03, -0.01, 0.02]).expect("valid"), 0.02);
        // Input order is untouched by the median's internal sort.
        assert_eq!(returns, [0.10, -0.20, 0.05, 0.15]);
    }

    #[test]
    fn worst_and_best_fold_with_ties() {
        let folds: Vec<FoldReturn> = [0.02, -0.08, 0.11, -0.08, 0.11]
            .iter()
            .enumerate()
            .map(|(i, &r)| FoldReturn::new(i, r).expect("valid"))
            .collect();
        let worst = worst_fold(&folds).expect("non-empty");
        assert_eq!(worst.fold_index, 1); // earliest of the tied -8% folds
        close(worst.return_fraction, -0.08);
        let best = best_fold(&folds).expect("non-empty");
        assert_eq!(best.fold_index, 2);
        close(best.return_fraction, 0.11);
    }

    #[test]
    fn aggregate_over_eight_losing_folds() {
        // Eight OOS folds compounding to roughly -18%: descriptive only.
        let returns = [-0.04, 0.02, -0.06, -0.01, 0.03, -0.05, -0.02, -0.06];
        let agg = aggregate_returns(&returns).expect("valid");
        assert_eq!(agg.folds, 8);
        let expected: f64 = returns.iter().map(|r| 1.0 + r).product::<f64>() - 1.0;
        close(agg.compounded_return, expected);
        assert!(agg.compounded_return < -0.17 && agg.compounded_return > -0.19);
        close(agg.equity_multiple, 1.0 + expected);
        assert_eq!(agg.positive_folds, 2);
        assert_eq!(agg.negative_folds, 6);
        assert_eq!(agg.flat_folds, 0);
        assert_eq!(agg.worst_fold.fold_index, 2); // first -6% fold
        assert_eq!(agg.best_fold.fold_index, 4);
        // Geometric mean compounds back to the same total.
        let rebuilt = (1.0 + agg.geometric_mean_return).powi(8) - 1.0;
        assert!((rebuilt - agg.compounded_return).abs() < 1e-9);
        assert!(agg.geometric_mean_return < agg.mean_return);
    }

    #[test]
    fn aggregate_counts_and_dispersion() {
        let agg = aggregate_returns(&[0.10, 0.0, -0.10]).expect("valid");
        assert_eq!(agg.positive_folds, 1);
        assert_eq!(agg.flat_folds, 1);
        assert_eq!(agg.negative_folds, 1);
        close(agg.mean_return, 0.0);
        close(agg.median_return, 0.0);
        close(agg.compounded_return, -0.01);
        // Population std dev of [0.1, 0, -0.1] is sqrt(0.02 / 3).
        close(agg.std_dev_return, (0.02_f64 / 3.0).sqrt());
        let single = aggregate_returns(&[-0.25]).expect("valid");
        close(single.compounded_return, -0.25);
        close(single.std_dev_return, 0.0);
        close(single.geometric_mean_return, -0.25);
        assert_eq!(single.worst_fold.fold_index, 0);
        assert_eq!(single.best_fold.fold_index, 0);
    }

    #[test]
    fn aggregate_folds_preserves_fold_indices() {
        let folds = [
            FoldReturn::new(10, 0.05).expect("valid"),
            FoldReturn::new(11, -0.15).expect("valid"),
            FoldReturn::new(12, 0.05).expect("valid"),
        ];
        let agg = aggregate_folds(&folds).expect("valid");
        assert_eq!(agg.worst_fold.fold_index, 11);
        assert_eq!(agg.best_fold.fold_index, 10);
        close(agg.compounded_return, 1.05 * 0.85 * 1.05 - 1.0);
        // Struct-literal folds bypassing `new` are still validated.
        let bad = [FoldReturn {
            fold_index: 0,
            return_fraction: f64::NAN,
        }];
        assert!(aggregate_folds(&bad).is_none());
        assert!(worst_fold(&bad).is_none());
    }
}
