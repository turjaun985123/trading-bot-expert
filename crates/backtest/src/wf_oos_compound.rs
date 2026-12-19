//! Compounding out-of-sample (OOS) walk-forward fold equity curves.
//!
//! Each fold (train 30d / test 7d / step 7d) yields a test-window curve
//! usually normalised to `1.0`; fold two must start where fold one ended,
//! so each fold is rescaled by `equity_at_fold_start / points[0]` and
//! duplicate fold starts are merged. `points[0]` is fold-start equity,
//! later points are net of fees/slippage (default 10 + 5 bps/side),
//! long-only, closed-bar/next-open upstream. Measured results only;
//! no profit/accuracy claim; a compounded loss stays a loss.

/// One fold's OOS equity curve, in chronological fold order.
#[derive(Debug, Clone, PartialEq)]
pub struct FoldEquityCurve {
    pub fold_index: usize,
    pub points: Vec<f64>,
}

impl FoldEquityCurve {
    /// Creates a fold curve from its index and equity points.
    pub fn new(fold_index: usize, points: Vec<f64>) -> Self {
        Self { fold_index, points }
    }

    /// Fold return fraction, or `None` if empty/start invalid.
    pub fn fold_return(&self) -> Option<f64> {
        let start = *self.points.first()?;
        let end = *self.points.last()?;
        if start.is_finite() && start > 0.0 && end.is_finite() {
            Some(end / start - 1.0)
        } else {
            None
        }
    }
}

/// One point on the compounded OOS curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompoundedPoint {
    pub sequence: usize,
    pub fold_index: Option<usize>,
    pub point_in_fold: Option<usize>,
    pub equity: f64,
    pub cumulative_return: f64,
    pub running_peak: f64,
    pub drawdown_fraction: f64,
}

/// Why compounding could not be performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompoundError {
    InvalidInitialEquity,
    Empty,
    EmptyFold { fold_index: usize },
    OutOfOrderFold { fold_index: usize },
    NonFinitePoint { fold_index: usize, point: usize },
    NonPositiveFoldStart { fold_index: usize },
    NegativePoint { fold_index: usize, point: usize },
    Overflow { fold_index: usize, point: usize },
    InvalidFoldReturn { fold_index: usize },
}

/// The stitched, compounded OOS equity curve plus summary fields.
#[derive(Debug, Clone, PartialEq)]
pub struct CompoundedCurve {
    pub initial_equity: f64,
    pub points: Vec<CompoundedPoint>,
    pub fold_end_equities: Vec<f64>,
    pub fold_returns: Vec<f64>,
    pub ruined: bool,
}

impl CompoundedCurve {
    /// Equity after the last OOS point.
    pub fn final_equity(&self) -> f64 {
        self.points
            .last()
            .map_or(self.initial_equity, |point| point.equity)
    }

    /// Total compounded OOS return fraction.
    pub fn total_return(&self) -> f64 {
        self.final_equity() / self.initial_equity - 1.0
    }

    /// Largest fractional drawdown from a running peak.
    pub fn max_drawdown_fraction(&self) -> f64 {
        self.points
            .iter()
            .map(|point| point.drawdown_fraction)
            .fold(0.0_f64, f64::max)
    }

    /// Plain compounded equity values, initial point first.
    pub fn values(&self) -> Vec<f64> {
        self.points.iter().map(|point| point.equity).collect()
    }

    /// Number of folds stitched into the curve.
    pub fn folds_applied(&self) -> usize {
        self.fold_end_equities.len()
    }
}

fn validate_fold(fold: &FoldEquityCurve) -> Result<(), CompoundError> {
    if fold.points.is_empty() {
        return Err(CompoundError::EmptyFold {
            fold_index: fold.fold_index,
        });
    }
    for (point, value) in fold.points.iter().enumerate() {
        if !value.is_finite() {
            return Err(CompoundError::NonFinitePoint {
                fold_index: fold.fold_index,
                point,
            });
        }
        if point == 0 && *value <= 0.0 {
            return Err(CompoundError::NonPositiveFoldStart {
                fold_index: fold.fold_index,
            });
        }
        if point > 0 && *value < 0.0 {
            return Err(CompoundError::NegativePoint {
                fold_index: fold.fold_index,
                point,
            });
        }
    }
    Ok(())
}

/// Compounds fold OOS curves end to end from `initial_equity`.
///
/// A single-point fold adds no point and a `0.0` return. Once equity
/// reaches zero it stays zero (ruin), however later folds performed
/// on their own normalised curves.
pub fn compound_oos_folds(
    initial_equity: f64,
    folds: &[FoldEquityCurve],
) -> Result<CompoundedCurve, CompoundError> {
    if !initial_equity.is_finite() || initial_equity <= 0.0 {
        return Err(CompoundError::InvalidInitialEquity);
    }
    if folds.is_empty() {
        return Err(CompoundError::Empty);
    }
    let mut previous: Option<usize> = None;
    for fold in folds {
        if previous.is_some_and(|prev| fold.fold_index <= prev) {
            return Err(CompoundError::OutOfOrderFold {
                fold_index: fold.fold_index,
            });
        }
        previous = Some(fold.fold_index);
        validate_fold(fold)?;
    }
    let capacity: usize = folds.iter().map(|fold| fold.points.len()).sum();
    let mut points = Vec::with_capacity(capacity);
    points.push(CompoundedPoint {
        sequence: 0,
        fold_index: None,
        point_in_fold: None,
        equity: initial_equity,
        cumulative_return: 0.0,
        running_peak: initial_equity,
        drawdown_fraction: 0.0,
    });
    let (mut equity, mut peak, mut ruined) = (initial_equity, initial_equity, false);
    let mut fold_end_equities = Vec::with_capacity(folds.len());
    let mut fold_returns = Vec::with_capacity(folds.len());
    for fold in folds {
        // Validated above: non-empty, finite, start > 0.
        let scale = equity / fold.points[0];
        for (index, value) in fold.points.iter().enumerate().skip(1) {
            equity = if ruined { 0.0 } else { value * scale };
            if !equity.is_finite() {
                return Err(CompoundError::Overflow {
                    fold_index: fold.fold_index,
                    point: index,
                });
            }
            ruined |= equity == 0.0;
            peak = peak.max(equity);
            points.push(CompoundedPoint {
                sequence: points.len(),
                fold_index: Some(fold.fold_index),
                point_in_fold: Some(index),
                equity,
                cumulative_return: equity / initial_equity - 1.0,
                running_peak: peak,
                drawdown_fraction: (peak - equity) / peak,
            });
        }
        fold_end_equities.push(equity);
        fold_returns.push(fold.fold_return().unwrap_or(0.0));
    }
    Ok(CompoundedCurve {
        initial_equity,
        points,
        fold_end_equities,
        fold_returns,
        ruined,
    })
}

/// Compounds bare per-fold OOS return fractions (indices `0, 1, ...`).
/// Each fold adds one point, so `total_return() == prod(1 + r) - 1`.
pub fn compound_oos_returns(
    initial_equity: f64,
    fold_returns: &[f64],
) -> Result<CompoundedCurve, CompoundError> {
    let mut folds = Vec::with_capacity(fold_returns.len());
    for (index, value) in fold_returns.iter().enumerate() {
        if !value.is_finite() || *value < -1.0 {
            return Err(CompoundError::InvalidFoldReturn { fold_index: index });
        }
        folds.push(FoldEquityCurve::new(index, vec![1.0, 1.0 + value]));
    }
    compound_oos_folds(initial_equity, &folds)
}

/// One-line measured summary; wording never claims profitability.
pub fn summary_line(curve: &CompoundedCurve) -> String {
    format!(
        "oos_folds={} points={} initial={:.2} final={:.2} \
         compounded_oos={:.2}% max_drawdown={:.2}% ruined={}",
        curve.folds_applied(),
        curve.points.len(),
        curve.initial_equity,
        curve.final_equity(),
        curve.total_return() * 100.0,
        curve.max_drawdown_fraction() * 100.0,
        curve.ruined,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    fn fold(index: usize, points: &[f64]) -> FoldEquityCurve {
        FoldEquityCurve::new(index, points.to_vec())
    }

    #[test]
    fn stitches_folds_without_duplicate_starts() {
        let folds = [fold(0, &[1.0, 1.10, 0.99]), fold(1, &[1.0, 1.20])];
        let curve = compound_oos_folds(1_000.0, &folds).expect("valid folds");
        assert_eq!(curve.points.len(), 4); // initial + 2 + 1
        let values = curve.values();
        assert!(close(values[1], 1_100.0) && close(values[2], 990.0));
        assert!(close(values[3], 1_188.0) && close(curve.total_return(), 0.188));
        assert!(close(curve.fold_end_equities[0], 990.0));
        assert!(close(curve.fold_returns[0], -0.01));
        assert!(close(curve.fold_returns[1], 0.20));
        assert_eq!(curve.points[3].fold_index, Some(1));
        assert_eq!(curve.points[3].point_in_fold, Some(1));
        assert!(!curve.ruined);
    }

    #[test]
    fn non_unit_fold_starts_are_rescaled() {
        let folds = [fold(0, &[500.0, 550.0]), fold(1, &[2_000.0, 1_800.0])];
        let curve = compound_oos_folds(100.0, &folds).expect("valid folds");
        assert!(close(curve.fold_end_equities[0], 110.0));
        assert!(close(curve.final_equity(), 99.0));
        assert!(close(curve.total_return(), -0.01));
    }

    #[test]
    fn drawdown_tracks_compounded_peak_across_folds() {
        let folds = [fold(0, &[1.0, 1.50]), fold(1, &[1.0, 0.50, 1.00])];
        let curve = compound_oos_folds(100.0, &folds).expect("valid folds");
        assert!(close(curve.points[1].running_peak, 150.0));
        assert!(close(curve.points[2].equity, 75.0));
        assert!(close(curve.points[2].drawdown_fraction, 0.50));
        assert!(close(curve.max_drawdown_fraction(), 0.50));
        assert!(close(curve.points[2].cumulative_return, -0.25));
        assert!(close(curve.final_equity(), 150.0));
    }

    #[test]
    fn returns_helper_matches_product_formula() {
        let returns = [-0.04, 0.02, -0.06, 0.01, -0.03, -0.05, 0.02, -0.04];
        let curve = compound_oos_returns(1.0, &returns).expect("valid returns");
        let expected: f64 = returns.iter().map(|r| 1.0 + r).product::<f64>() - 1.0;
        assert!(close(curve.total_return(), expected));
        assert!(curve.total_return() < 0.0);
        assert_eq!(curve.points.len(), 9);
        assert_eq!(curve.folds_applied(), 8);
    }

    #[test]
    fn single_point_fold_is_flat_and_ruin_stays_ruined() {
        let folds = [fold(0, &[1.0]), fold(1, &[1.0, 0.90])];
        let curve = compound_oos_folds(200.0, &folds).expect("valid folds");
        assert_eq!(curve.points.len(), 2);
        assert!(close(curve.fold_returns[0], 0.0));
        assert!(close(curve.final_equity(), 180.0));

        let folds = [fold(0, &[1.0, 0.0]), fold(1, &[1.0, 3.0])];
        let curve = compound_oos_folds(100.0, &folds).expect("valid folds");
        assert!(curve.ruined && close(curve.final_equity(), 0.0));
        assert!(close(curve.total_return(), -1.0));
        assert!(close(curve.max_drawdown_fraction(), 1.0));
        assert!(close(curve.fold_returns[1], 2.0));
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let bad = compound_oos_folds(0.0, &[fold(0, &[1.0])]);
        assert_eq!(bad, Err(CompoundError::InvalidInitialEquity));
        assert_eq!(compound_oos_folds(100.0, &[]), Err(CompoundError::Empty));
        let bad = compound_oos_folds(100.0, &[fold(3, &[])]);
        assert_eq!(bad, Err(CompoundError::EmptyFold { fold_index: 3 }));
        let dup = [fold(1, &[1.0, 1.0]), fold(1, &[1.0, 1.0])];
        let bad = compound_oos_folds(100.0, &dup);
        assert_eq!(bad, Err(CompoundError::OutOfOrderFold { fold_index: 1 }));
        let bad = compound_oos_folds(100.0, &[fold(0, &[1.0, f64::NAN])]);
        let err = CompoundError::NonFinitePoint {
            fold_index: 0,
            point: 1,
        };
        assert_eq!(bad, Err(err));
        let bad = compound_oos_folds(100.0, &[fold(0, &[0.0, 1.0])]);
        let err = CompoundError::NonPositiveFoldStart { fold_index: 0 };
        assert_eq!(bad, Err(err));
        let bad = compound_oos_folds(100.0, &[fold(0, &[1.0, -0.5])]);
        let err = CompoundError::NegativePoint {
            fold_index: 0,
            point: 1,
        };
        assert_eq!(bad, Err(err));
        let bad = compound_oos_returns(100.0, &[0.1, -1.5]);
        assert_eq!(bad, Err(CompoundError::InvalidFoldReturn { fold_index: 1 }));
    }

    #[test]
    fn summary_line_reports_measured_loss() {
        let curve = compound_oos_returns(1_000.0, &[-0.10, -0.10]).expect("valid");
        let line = summary_line(&curve);
        assert!(line.contains("oos_folds=2"));
        assert!(line.contains("compounded_oos=-19.00%"));
        assert!(line.contains("ruined=false"));
    }
}
