//! Cost-sensitivity table model for the Step 5 strategy comparison.
//!
//! Each strategy (MA crossover, RSI, RSI plus regime filter,
//! buy-and-hold) contributes one row: its compounded out-of-sample
//! (OOS) return at total cost per side of 0/5/10/15/20 bps, where
//! 15 bps is the default run (10 bps fees + 5 bps slippage). This
//! module only models and checks that table; it runs no strategy,
//! selects no parameters, and places no orders. With identical
//! trades and parameters, charging more per side can never improve
//! the return, so each row must be non-increasing in cost; a rise
//! signals differing trades/parameters/data or an accounting bug,
//! never that higher costs help. Every check carries a plain-language
//! `explanation`. A positive cell is a recorded-window result after
//! costs, not a profitability claim; negative rows stay negative.

/// Sensitivity levels: total cost per side, in basis points.
pub const SENSITIVITY_LEVELS_BPS5: [u32; 5] = [0, 5, 10, 15, 20];
/// Default total cost per side: 10 bps fees + 5 bps slippage.
pub const DEFAULT_COST_BPS5: u32 = 15;
/// Increases at or below this fraction count as flat, so float
/// noise cannot fake a monotonicity violation.
pub const MONOTONICITY_TOLERANCE5: f64 = 1e-12;

/// One cell: OOS outcome at one cost level. `compounded_return` is
/// a fraction (`-0.04` = -4%), net of `cost_bps_per_side`, in
/// `[-1.0, ..)`; `trades` is its closed-trade count.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SensitivityCell5 {
    pub cost_bps_per_side: u32,
    pub compounded_return: f64,
    pub trades: u64,
}

impl SensitivityCell5 {
    /// Creates a cell from its cost level, return, and trade count.
    pub fn new(cost_bps_per_side: u32, compounded_return: f64, trades: u64) -> Self {
        Self {
            cost_bps_per_side,
            compounded_return,
            trades,
        }
    }

    /// Pass gate at this level: positive after costs, recorded
    /// window only; not evidence of future profit.
    pub fn passes_gate(&self) -> bool {
        self.compounded_return > 0.0
    }
}

/// One strategy's row; a valid table row holds exactly
/// [`SENSITIVITY_LEVELS_BPS5`], in ascending order.
#[derive(Debug, Clone, PartialEq)]
pub struct StrategySensitivityRow5 {
    pub strategy: String,
    pub cells: Vec<SensitivityCell5>,
}

impl StrategySensitivityRow5 {
    /// Creates a row from explicit cells (validated by the table).
    pub fn from_cells(strategy: &str, cells: Vec<SensitivityCell5>) -> Self {
        Self {
            strategy: strategy.to_string(),
            cells,
        }
    }

    /// Row from returns at 0/5/10/15/20 bps with one shared trade
    /// count — the same OOS trades re-charged at each cost.
    pub fn from_compounded_returns(strategy: &str, returns: [f64; 5], trades: u64) -> Self {
        let cells = SENSITIVITY_LEVELS_BPS5
            .iter()
            .zip(returns)
            .map(|(bps, ret)| SensitivityCell5::new(*bps, ret, trades))
            .collect();
        Self::from_cells(strategy, cells)
    }

    /// The cell at `cost_bps_per_side`, if the row has that level.
    pub fn cell_at(&self, cost_bps_per_side: u32) -> Option<&SensitivityCell5> {
        self.cells
            .iter()
            .find(|c| c.cost_bps_per_side == cost_bps_per_side)
    }

    /// The default-cost (15 bps) cell, if present.
    pub fn default_cell(&self) -> Option<&SensitivityCell5> {
        self.cell_at(DEFAULT_COST_BPS5)
    }

    /// Return at a level minus the zero-cost return (normally
    /// `<= 0`): the compounded cost drag. `None` if a level is absent.
    pub fn drag_vs_zero(&self, cost_bps_per_side: u32) -> Option<f64> {
        let zero = self.cell_at(0)?;
        let cell = self.cell_at(cost_bps_per_side)?;
        Some(cell.compounded_return - zero.compounded_return)
    }

    /// Checks the row is non-increasing as cost rises, with an
    /// explanation of what the outcome does and does not mean.
    pub fn monotonicity(&self) -> MonotonicityReport5 {
        let mut violations = Vec::new();
        let mut checked_pairs = 0_usize;
        let mut max_increase = 0.0_f64;
        let mut ascending = true;
        for pair in self.cells.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            if high.cost_bps_per_side <= low.cost_bps_per_side {
                ascending = false;
                continue;
            }
            checked_pairs += 1;
            let increase = high.compounded_return - low.compounded_return;
            max_increase = max_increase.max(increase);
            if increase > MONOTONICITY_TOLERANCE5 {
                violations.push(MonotonicityViolation5 {
                    strategy: self.strategy.clone(),
                    lower_bps: low.cost_bps_per_side,
                    higher_bps: high.cost_bps_per_side,
                    lower_return: low.compounded_return,
                    higher_return: high.compounded_return,
                    increase,
                });
            }
        }
        let explanation = self.explain(ascending, &violations);
        MonotonicityReport5 {
            strategy: self.strategy.clone(),
            is_monotonic: ascending && !self.cells.is_empty() && violations.is_empty(),
            checked_pairs,
            max_increase,
            violations,
            explanation,
        }
    }

    fn explain(&self, ascending: bool, violations: &[MonotonicityViolation5]) -> String {
        if self.cells.is_empty() || !ascending {
            return format!(
                "{}: cost levels are missing or not strictly ascending, so \
                 monotonicity is inconclusive; rebuild the row at \
                 0/5/10/15/20 bps in order.",
                self.strategy
            );
        }
        if let Some(first) = violations.first() {
            return format!(
                "{}: NOT monotonic — compounded OOS return rose by {:.4} pp \
                 from {} bps ({:.2}%) to {} bps ({:.2}%), {} violation(s) in \
                 total. With identical trades and parameters, higher per-side \
                 cost cannot improve the return, so the levels likely used \
                 different trades, parameters, or data, or the cost \
                 accounting is wrong. Do not read this as higher costs helping.",
                self.strategy,
                first.increase * 100.0,
                first.lower_bps,
                first.lower_return * 100.0,
                first.higher_bps,
                first.higher_return * 100.0,
                violations.len(),
            );
        }
        let trades_differ = self.cells.windows(2).any(|p| p[0].trades != p[1].trades);
        if trades_differ {
            return format!(
                "{}: non-increasing in cost, but trade counts differ across \
                 levels, so this is not a pure cost effect; differing trades \
                 or parameters are mixed into the comparison.",
                self.strategy
            );
        }
        if self.cells.iter().all(|cell| cell.trades == 0) {
            let returns = self.cells.iter().map(|cell| cell.compounded_return);
            let spread = returns.clone().fold(f64::NEG_INFINITY, f64::max)
                - returns.fold(f64::INFINITY, f64::min);
            if spread > MONOTONICITY_TOLERANCE5 {
                return format!(
                    "{}: non-increasing in cost, but with zero trades cost \
                     cannot change the return at all, yet the row varies by \
                     {:.4} pp; check how each level was produced.",
                    self.strategy,
                    spread * 100.0
                );
            }
            return format!(
                "{}: flat across cost levels, as expected with zero trades: \
                 nothing is charged, so cost cannot change the return.",
                self.strategy
            );
        }
        format!(
            "{}: non-increasing in cost with identical trade counts, \
             consistent with the same OOS trades charged more per side; \
             this checks cost accounting only and says nothing about \
             future profitability.",
            self.strategy
        )
    }
}

/// One adjacent pair where higher cost gave a higher return;
/// `increase` is `higher_return - lower_return` (positive).
#[derive(Debug, Clone, PartialEq)]
pub struct MonotonicityViolation5 {
    pub strategy: String,
    pub lower_bps: u32,
    pub higher_bps: u32,
    pub lower_return: f64,
    pub higher_return: f64,
    pub increase: f64,
}

/// Monotonicity verdict for one row, with its `explanation`.
/// `max_increase` is the largest adjacent increase, floored at 0.
#[derive(Debug, Clone, PartialEq)]
pub struct MonotonicityReport5 {
    pub strategy: String,
    pub is_monotonic: bool,
    pub checked_pairs: usize,
    pub max_increase: f64,
    pub violations: Vec<MonotonicityViolation5>,
    pub explanation: String,
}

/// Why a sensitivity table could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SensitivityTableError5 {
    /// No strategy rows were supplied.
    EmptyTable,
    /// A strategy label was empty or all whitespace.
    EmptyStrategyName,
    /// Two rows share one strategy label.
    DuplicateStrategy { strategy: String },
    /// A row's levels are not exactly 0/5/10/15/20 bps in order.
    WrongLevels { strategy: String },
    /// A return was non-finite or below `-1.0`, impossible for a
    /// long-only unleveraged compounded return.
    InvalidReturn { strategy: String, cost_bps: u32 },
}

/// A validated table: one row per strategy, five ascending cost
/// levels per row, unique strategy labels.
#[derive(Debug, Clone, PartialEq)]
pub struct SensitivityTable5 {
    pub rows: Vec<StrategySensitivityRow5>,
}

impl SensitivityTable5 {
    /// Validates and builds the table; the first invalid row aborts
    /// the call, so no strategy silently drops out of the comparison.
    pub fn new(rows: Vec<StrategySensitivityRow5>) -> Result<Self, SensitivityTableError5> {
        if rows.is_empty() {
            return Err(SensitivityTableError5::EmptyTable);
        }
        for (index, row) in rows.iter().enumerate() {
            if row.strategy.trim().is_empty() {
                return Err(SensitivityTableError5::EmptyStrategyName);
            }
            if rows[..index].iter().any(|e| e.strategy == row.strategy) {
                return Err(SensitivityTableError5::DuplicateStrategy {
                    strategy: row.strategy.clone(),
                });
            }
            let levels: Vec<u32> = row.cells.iter().map(|c| c.cost_bps_per_side).collect();
            if levels != SENSITIVITY_LEVELS_BPS5 {
                return Err(SensitivityTableError5::WrongLevels {
                    strategy: row.strategy.clone(),
                });
            }
            for cell in &row.cells {
                if !cell.compounded_return.is_finite() || cell.compounded_return < -1.0 {
                    return Err(SensitivityTableError5::InvalidReturn {
                        strategy: row.strategy.clone(),
                        cost_bps: cell.cost_bps_per_side,
                    });
                }
            }
        }
        Ok(Self { rows })
    }

    /// The row for `strategy`, if present.
    pub fn row(&self, strategy: &str) -> Option<&StrategySensitivityRow5> {
        self.rows.iter().find(|row| row.strategy == strategy)
    }

    /// Monotonicity report per row, in table order.
    pub fn monotonicity_reports(&self) -> Vec<MonotonicityReport5> {
        self.rows.iter().map(|row| row.monotonicity()).collect()
    }

    /// True only if every row is monotonic in cost.
    pub fn is_monotonic(&self) -> bool {
        self.rows.iter().all(|row| row.monotonicity().is_monotonic)
    }

    /// Strategies passing the gate at the default 15 bps, in table
    /// order. Empty (nothing passed) is a valid outcome.
    pub fn passing_at_default(&self) -> Vec<&str> {
        self.rows
            .iter()
            .filter(|row| row.default_cell().is_some_and(|c| c.passes_gate()))
            .map(|row| row.strategy.as_str())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    fn row(name: &str, returns: [f64; 5], trades: u64) -> StrategySensitivityRow5 {
        StrategySensitivityRow5::from_compounded_returns(name, returns, trades)
    }

    fn table() -> SensitivityTable5 {
        SensitivityTable5::new(vec![
            row("rsi", [0.10, 0.08, 0.05, 0.02, -0.01], 40),
            row("ma", [-0.02, -0.03, -0.04, -0.05, -0.06], 25),
        ])
        .expect("valid table")
    }

    #[test]
    fn levels_default_drag_and_gate() {
        assert_eq!(SENSITIVITY_LEVELS_BPS5, [0, 5, 10, 15, 20]);
        let table = table();
        let rsi = table.row("rsi").expect("row present");
        assert!(close(
            rsi.default_cell().expect("cell").compounded_return,
            0.02
        ));
        assert!(rsi.default_cell().expect("cell").passes_gate());
        assert!(close(rsi.drag_vs_zero(15).expect("levels"), -0.08));
        assert_eq!(rsi.drag_vs_zero(7), None);
        assert_eq!(rsi.cell_at(7), None);
        assert_eq!(table.passing_at_default(), vec!["rsi"]);
        assert!(table.row("missing").is_none());
    }

    #[test]
    fn monotonic_rows_explain_same_trades_charged_more() {
        let table = table();
        assert!(table.is_monotonic());
        let reports = table.monotonicity_reports();
        assert_eq!(reports.len(), 2);
        assert!(reports[0].is_monotonic);
        assert_eq!(reports[0].checked_pairs, 4);
        assert!(close(reports[0].max_increase, 0.0));
        assert!(reports[0].violations.is_empty());
        assert!(reports[0].explanation.contains("identical trade counts"));
        assert!(reports[0].explanation.contains("future profitability"));
        // Negative at every level: still monotonic, gate still fails.
        assert!(reports[1].is_monotonic);
        let ma = table.row("ma").expect("row");
        assert!(!ma.default_cell().expect("cell").passes_gate());
    }

    #[test]
    fn rising_return_with_cost_is_flagged_and_explained() {
        let bad = row("rsi_regime", [0.01, 0.03, 0.02, 0.04, 0.0], 30);
        let report = bad.monotonicity();
        assert!(!report.is_monotonic);
        assert_eq!(report.violations.len(), 2);
        assert!(close(report.max_increase, 0.02));
        assert_eq!(report.violations[0].lower_bps, 0);
        assert_eq!(report.violations[0].higher_bps, 5);
        assert!(close(report.violations[0].increase, 0.02));
        assert!(report.explanation.contains("NOT monotonic"));
        assert!(report.explanation.contains("cannot improve"));
        assert!(report.explanation.contains("higher costs helping"));
        let table = SensitivityTable5::new(vec![bad]).expect("shape is valid");
        assert!(!table.is_monotonic());
    }

    #[test]
    fn tradeless_and_differing_trades_get_own_explanations() {
        let flat = row("idle", [0.0; 5], 0).monotonicity();
        assert!(flat.is_monotonic);
        assert!(flat.explanation.contains("zero trades"));
        let varying = row("idle", [0.05, 0.04, 0.03, 0.02, 0.01], 0).monotonicity();
        assert!(varying.is_monotonic);
        assert!(varying
            .explanation
            .contains("cost cannot change the return"));
        let mut cells: Vec<SensitivityCell5> = SENSITIVITY_LEVELS_BPS5
            .iter()
            .map(|bps| SensitivityCell5::new(*bps, 0.05, 10))
            .collect();
        cells[4].trades = 9;
        let mixed = StrategySensitivityRow5::from_cells("mixed", cells).monotonicity();
        assert!(mixed.is_monotonic);
        assert!(mixed.explanation.contains("not a pure cost effect"));
    }

    #[test]
    fn invalid_tables_are_rejected() {
        assert_eq!(
            SensitivityTable5::new(vec![]),
            Err(SensitivityTableError5::EmptyTable)
        );
        assert_eq!(
            SensitivityTable5::new(vec![row("  ", [0.0; 5], 0)]),
            Err(SensitivityTableError5::EmptyStrategyName)
        );
        let dup = vec![row("ma", [0.0; 5], 0), row("ma", [0.0; 5], 0)];
        assert_eq!(
            SensitivityTable5::new(dup),
            Err(SensitivityTableError5::DuplicateStrategy {
                strategy: "ma".to_string()
            })
        );
        let cells = vec![SensitivityCell5::new(0, 0.0, 0)];
        let short = StrategySensitivityRow5::from_cells("ma", cells);
        assert_eq!(
            SensitivityTable5::new(vec![short]),
            Err(SensitivityTableError5::WrongLevels {
                strategy: "ma".to_string()
            })
        );
        let nan = row("ma", [0.0, f64::NAN, 0.0, 0.0, 0.0], 1);
        assert_eq!(
            SensitivityTable5::new(vec![nan]),
            Err(SensitivityTableError5::InvalidReturn {
                strategy: "ma".to_string(),
                cost_bps: 5
            })
        );
        let ruined = row("ma", [-1.5; 5], 1);
        assert!(matches!(
            SensitivityTable5::new(vec![ruined]),
            Err(SensitivityTableError5::InvalidReturn { cost_bps: 0, .. })
        ));
    }

    #[test]
    fn unordered_or_empty_rows_are_inconclusive() {
        let cells = vec![
            SensitivityCell5::new(5, 0.01, 3),
            SensitivityCell5::new(0, 0.02, 3),
        ];
        let report = StrategySensitivityRow5::from_cells("ma", cells).monotonicity();
        assert!(!report.is_monotonic);
        assert_eq!(report.checked_pairs, 0);
        assert!(report.explanation.contains("inconclusive"));
        let empty = StrategySensitivityRow5::from_cells("ma", vec![]);
        assert!(!empty.monotonicity().is_monotonic);
    }
}
