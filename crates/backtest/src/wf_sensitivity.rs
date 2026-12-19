//! Walk-forward cost-sensitivity rows for out-of-sample (OOS) folds.
//!
//! The default run charges fees (10 bps) + slippage (5 bps) per side
//! (15 bps total). This module recomputes the same OOS folds at total
//! cost per side of 0/5/10/15/20 bps from each fold's gross (pre-cost)
//! return and charged sides (fills): `net = (1+gross)*(1-bps/10_000)^sides - 1`.
//!
//! Limits: a recompute of recorded folds, not a strategy re-run.
//! Parameters stay as selected on each train window, trades do not
//! change with cost, and the multiplicative charge approximates
//! fill-by-fill accounting. Measured what-if only; no profit/accuracy
//! claim, and a compounded loss at every level stays a loss.

/// Default sensitivity levels: total cost per side, in basis points.
/// 15 bps is the default run (10 bps fees + 5 bps slippage).
pub const DEFAULT_COST_LEVELS_BPS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];

pub const DEFAULT_TOTAL_COST_BPS: f64 = 15.0;

/// One OOS fold's inputs for cost recomputation, in fold order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldCostInput {
    pub fold_index: usize,
    /// Fold return fraction before any per-side cost (`-0.04` = -4%).
    pub gross_return: f64,
    /// Number of charged sides (fills) inside the fold. A round trip
    /// is 2; a fold with no trades is 0 and is cost-invariant.
    pub charged_sides: u32,
}

impl FoldCostInput {
    pub fn new(fold_index: usize, gross_return: f64, charged_sides: u32) -> Self {
        Self {
            fold_index,
            gross_return,
            charged_sides,
        }
    }

    /// Builds an input from a return already net of a known baseline
    /// cost by backing that charge out. For the default run as
    /// baseline, pass `DEFAULT_TOTAL_COST_BPS`.
    pub fn from_net_return(
        fold_index: usize,
        net_return: f64,
        charged_sides: u32,
        baseline_bps: f64,
    ) -> Result<Self, SensitivityError> {
        validate_bps(baseline_bps)?;
        if !net_return.is_finite() || net_return < -1.0 {
            return Err(SensitivityError::InvalidFoldReturn { fold_index });
        }
        let keep = (1.0 - baseline_bps / 10_000.0).powi(charged_sides_as_i32(charged_sides));
        Ok(Self::new(
            fold_index,
            (1.0 + net_return) / keep - 1.0,
            charged_sides,
        ))
    }
}

/// One sensitivity row: all folds recomputed at one cost level.
#[derive(Debug, Clone, PartialEq)]
pub struct SensitivityRow {
    pub total_cost_bps_per_side: f64,
    pub fold_returns: Vec<f64>,
    pub compounded_return: f64,
    pub final_equity_factor: f64,
    pub positive_folds: usize,
    pub worst_fold_return: f64,
    pub best_fold_return: f64,
    pub total_charged_sides: u64,
}

/// Why a sensitivity computation could not be performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensitivityError {
    EmptyFolds,
    EmptyLevels,
    OutOfOrderFold {
        fold_index: usize,
    },
    InvalidFoldReturn {
        fold_index: usize,
    },
    /// Cost not finite, negative, or `>= 10_000` bps (100%/side).
    InvalidCostBps,
    DuplicateLevel,
    Overflow {
        fold_index: usize,
    },
}

fn charged_sides_as_i32(sides: u32) -> i32 {
    // Clamp rather than wrap so an absurd count cannot flip the sign.
    i32::try_from(sides).unwrap_or(i32::MAX)
}

fn validate_bps(bps: f64) -> Result<(), SensitivityError> {
    if bps.is_finite() && (0.0..10_000.0).contains(&bps) {
        Ok(())
    } else {
        Err(SensitivityError::InvalidCostBps)
    }
}

fn validate_folds(folds: &[FoldCostInput]) -> Result<(), SensitivityError> {
    if folds.is_empty() {
        return Err(SensitivityError::EmptyFolds);
    }
    let mut previous: Option<usize> = None;
    for fold in folds {
        if previous.is_some_and(|prev| fold.fold_index <= prev) {
            return Err(SensitivityError::OutOfOrderFold {
                fold_index: fold.fold_index,
            });
        }
        previous = Some(fold.fold_index);
        if !fold.gross_return.is_finite() || fold.gross_return < -1.0 {
            return Err(SensitivityError::InvalidFoldReturn {
                fold_index: fold.fold_index,
            });
        }
    }
    Ok(())
}

/// Recomputes one fold's net return at `total_cost_bps_per_side`.
///
/// Zero charged sides or zero cost returns the gross return unchanged.
pub fn recompute_fold_return(
    fold: &FoldCostInput,
    total_cost_bps_per_side: f64,
) -> Result<f64, SensitivityError> {
    validate_bps(total_cost_bps_per_side)?;
    if !fold.gross_return.is_finite() || fold.gross_return < -1.0 {
        return Err(SensitivityError::InvalidFoldReturn {
            fold_index: fold.fold_index,
        });
    }
    let sides = charged_sides_as_i32(fold.charged_sides);
    let keep = (1.0 - total_cost_bps_per_side / 10_000.0).powi(sides);
    let net = (1.0 + fold.gross_return) * keep - 1.0;
    if net.is_finite() {
        Ok(net)
    } else {
        Err(SensitivityError::Overflow {
            fold_index: fold.fold_index,
        })
    }
}

/// Builds the single sensitivity row for one cost level.
pub fn row_for_cost(
    folds: &[FoldCostInput],
    total_cost_bps_per_side: f64,
) -> Result<SensitivityRow, SensitivityError> {
    validate_folds(folds)?;
    validate_bps(total_cost_bps_per_side)?;
    let mut fold_returns = Vec::with_capacity(folds.len());
    for fold in folds {
        fold_returns.push(recompute_fold_return(fold, total_cost_bps_per_side)?);
    }
    let final_equity_factor: f64 = fold_returns.iter().map(|r| 1.0 + r).product();
    if !final_equity_factor.is_finite() {
        return Err(SensitivityError::Overflow {
            fold_index: folds[folds.len() - 1].fold_index,
        });
    }
    Ok(SensitivityRow {
        total_cost_bps_per_side,
        positive_folds: fold_returns.iter().filter(|r| **r > 0.0).count(),
        worst_fold_return: fold_returns.iter().copied().fold(f64::INFINITY, f64::min),
        best_fold_return: fold_returns
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max),
        total_charged_sides: folds.iter().map(|f| u64::from(f.charged_sides)).sum(),
        compounded_return: final_equity_factor - 1.0,
        final_equity_factor,
        fold_returns,
    })
}

/// Sensitivity rows for caller-supplied levels, in the given order.
/// Duplicate levels are rejected so a table cannot silently repeat a
/// row; levels need not be sorted, but ascending reads best.
pub fn sensitivity_rows_for_levels(
    folds: &[FoldCostInput],
    levels_bps: &[f64],
) -> Result<Vec<SensitivityRow>, SensitivityError> {
    if levels_bps.is_empty() {
        return Err(SensitivityError::EmptyLevels);
    }
    for (index, level) in levels_bps.iter().enumerate() {
        validate_bps(*level)?;
        if levels_bps[..index].contains(level) {
            return Err(SensitivityError::DuplicateLevel);
        }
    }
    levels_bps
        .iter()
        .map(|level| row_for_cost(folds, *level))
        .collect()
}

/// Sensitivity rows at the default 0/5/10/15/20 bps per side.
pub fn sensitivity_rows(folds: &[FoldCostInput]) -> Result<Vec<SensitivityRow>, SensitivityError> {
    sensitivity_rows_for_levels(folds, &DEFAULT_COST_LEVELS_BPS)
}

/// Cost drag of a row versus the zero-cost row, as a return-fraction
/// difference (`row - zero_cost`, normally `<= 0`). `None` if `rows`
/// has no 0 bps row to compare against.
pub fn cost_drag_vs_zero(rows: &[SensitivityRow], row: &SensitivityRow) -> Option<f64> {
    rows.iter()
        .find(|candidate| candidate.total_cost_bps_per_side.abs() < 1e-12)
        .map(|zero| row.compounded_return - zero.compounded_return)
}

/// One measured line per row; wording never claims profitability.
pub fn summary_lines(rows: &[SensitivityRow]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            format!(
                "cost_bps_per_side={:.0} folds={} sides={} \
                 compounded_oos={:.2}% positive_folds={}/{} \
                 worst_fold={:.2}% best_fold={:.2}%",
                row.total_cost_bps_per_side,
                row.fold_returns.len(),
                row.total_charged_sides,
                row.compounded_return * 100.0,
                row.positive_folds,
                row.fold_returns.len(),
                row.worst_fold_return * 100.0,
                row.best_fold_return * 100.0,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    fn folds() -> Vec<FoldCostInput> {
        vec![
            FoldCostInput::new(0, 0.10, 4),
            FoldCostInput::new(1, -0.05, 2),
            FoldCostInput::new(2, 0.0, 0),
        ]
    }

    #[test]
    fn default_levels_are_zero_to_twenty_in_fives() {
        let expected = [0.0, 5.0, 10.0, 15.0, 20.0];
        assert!(DEFAULT_COST_LEVELS_BPS
            .iter()
            .zip(expected)
            .all(|(a, b)| close(*a, b)));
        let rows = sensitivity_rows(&folds()).expect("valid folds");
        assert_eq!(rows.len(), 5);
        for (row, level) in rows.iter().zip(DEFAULT_COST_LEVELS_BPS) {
            assert!(close(row.total_cost_bps_per_side, level));
            assert_eq!(row.fold_returns.len(), 3);
            assert_eq!(row.total_charged_sides, 6);
        }
    }

    #[test]
    fn zero_cost_row_is_the_gross_compound() {
        let rows = sensitivity_rows(&folds()).expect("valid folds");
        let zero = &rows[0];
        assert!(close(zero.fold_returns[0], 0.10));
        assert!(close(zero.fold_returns[1], -0.05));
        assert!(close(zero.compounded_return, 1.10 * 0.95 - 1.0));
        assert!(close(zero.final_equity_factor, 1.045));
        assert_eq!(zero.positive_folds, 1);
        assert!(close(zero.worst_fold_return, -0.05));
        assert!(close(zero.best_fold_return, 0.10));
    }

    #[test]
    fn higher_cost_never_improves_any_fold_or_the_compound() {
        let rows = sensitivity_rows(&folds()).expect("valid folds");
        for pair in rows.windows(2) {
            assert!(pair[1].compounded_return < pair[0].compounded_return);
            for (higher, lower) in pair[1].fold_returns.iter().zip(&pair[0].fold_returns) {
                assert!(higher <= lower);
            }
        }
        assert!(rows.iter().all(|row| close(row.fold_returns[2], 0.0)));
    }

    #[test]
    fn recompute_matches_multiplicative_formula() {
        let fold = FoldCostInput::new(0, 0.10, 4);
        let net = recompute_fold_return(&fold, 15.0).expect("valid");
        assert!(close(net, 1.10 * (1.0_f64 - 0.0015).powi(4) - 1.0));
        let flat = FoldCostInput::new(1, -0.03, 0);
        assert!(close(
            recompute_fold_return(&flat, 20.0).expect("valid"),
            -0.03
        ));
    }

    #[test]
    fn from_net_return_round_trips_at_the_baseline() {
        let net_at_15 = 0.98 * (1.0_f64 - 0.0015).powi(6) - 1.0;
        let input = FoldCostInput::from_net_return(3, net_at_15, 6, DEFAULT_TOTAL_COST_BPS)
            .expect("valid net");
        assert!(close(input.gross_return, -0.02));
        let back = recompute_fold_return(&input, DEFAULT_TOTAL_COST_BPS).expect("valid");
        assert!(close(back, net_at_15));
        assert!(recompute_fold_return(&input, 0.0).expect("valid") > net_at_15);
        assert!(recompute_fold_return(&input, 20.0).expect("valid") < net_at_15);
    }

    #[test]
    fn losing_folds_stay_losing_and_drag_is_negative() {
        let losing: Vec<_> = (0..8).map(|i| FoldCostInput::new(i, -0.02, 8)).collect();
        let rows = sensitivity_rows(&losing).expect("valid folds");
        assert!(rows.iter().all(|row| row.compounded_return < 0.0));
        assert!(rows.iter().all(|row| row.positive_folds == 0));
        let drag = cost_drag_vs_zero(&rows, &rows[3]).expect("zero row present");
        assert!(drag < 0.0);
        assert!(close(
            cost_drag_vs_zero(&rows, &rows[0]).expect("zero"),
            0.0
        ));
        assert_eq!(cost_drag_vs_zero(&rows[1..], &rows[1]), None);
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        assert_eq!(sensitivity_rows(&[]), Err(SensitivityError::EmptyFolds));
        assert_eq!(
            sensitivity_rows_for_levels(&folds(), &[]),
            Err(SensitivityError::EmptyLevels)
        );
        assert_eq!(
            sensitivity_rows_for_levels(&folds(), &[5.0, 5.0]),
            Err(SensitivityError::DuplicateLevel)
        );
        for bad_bps in [-1.0, 10_000.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                row_for_cost(&folds(), bad_bps),
                Err(SensitivityError::InvalidCostBps)
            );
        }
        let dup = [FoldCostInput::new(1, 0.0, 0), FoldCostInput::new(1, 0.0, 0)];
        assert_eq!(
            sensitivity_rows(&dup),
            Err(SensitivityError::OutOfOrderFold { fold_index: 1 })
        );
        let bad = [FoldCostInput::new(0, -1.5, 2)];
        let err = Err(SensitivityError::InvalidFoldReturn { fold_index: 0 });
        assert_eq!(sensitivity_rows(&bad), err);
        assert_eq!(
            FoldCostInput::from_net_return(0, 0.0, 2, -5.0),
            Err(SensitivityError::InvalidCostBps)
        );
    }

    #[test]
    fn summary_lines_report_each_measured_level() {
        let lines = summary_lines(&sensitivity_rows(&folds()).expect("valid folds"));
        assert_eq!(lines.len(), 5);
        assert!(lines[0].contains("cost_bps_per_side=0"));
        assert!(lines[0].contains("compounded_oos=4.50%"));
        assert!(lines[3].contains("cost_bps_per_side=15"));
        assert!(lines[3].contains("folds=3 sides=6"));
        assert!(lines[4].contains("positive_folds=1/3"));
    }
}
