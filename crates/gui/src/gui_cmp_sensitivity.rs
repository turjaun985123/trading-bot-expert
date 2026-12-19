//! Strategy-comparison cost-sensitivity panel model.
//!
//! Pure view-model for Step 5: each compared approach (MA crossover, RSI
//! mean-reversion, RSI plus regime filter, buy-and-hold benchmark) is
//! replayed over the same OOS walk-forward folds at several assumed
//! total costs per side (fees + slippage), sweep 0/5/10/15/20 bps,
//! default 15 (10 fees + 5 slippage). A strategy passes only if its
//! compounded OOS return is positive after costs at the default level;
//! the benchmark never passes and 0 bps is not achievable. `_pct` is
//! percent units. No I/O, no orders, no profitability is claimed.

use std::cmp::Ordering;

/// Default total cost assumption per side, in basis points.
pub const CMP_SENS_DEFAULT_COST_BPS: f64 = 15.0;
/// Standard cost levels swept by the panel, in bps per side.
pub const CMP_SENS_COST_LEVELS_BPS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];
/// Honesty footnote shown under the panel.
pub const CMP_SENS_FOOTNOTE: &str = "Sensitivity only \u{2014} each column replays \
    the same out-of-sample folds at a different assumed cost per side. The 0 bps \
    column ignores fees and slippage and is not achievable; buy-and-hold is a \
    benchmark, not a strategy. Past simulated results do not predict future returns.";

/// Which compared approach a row describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpSensStrategy {
    MaCrossover,
    RsiMeanReversion,
    RsiRegime,
    BuyAndHold,
}

impl CmpSensStrategy {
    /// Short display label.
    pub fn label(self) -> &'static str {
        match self {
            Self::MaCrossover => "MA crossover",
            Self::RsiMeanReversion => "RSI mean-reversion",
            Self::RsiRegime => "RSI + regime",
            Self::BuyAndHold => "Buy-and-hold",
        }
    }
    /// Whether this row is the benchmark rather than a strategy.
    pub fn is_benchmark(self) -> bool {
        matches!(self, Self::BuyAndHold)
    }
}

/// Semantic tone of a cell, mapped to colours by the GUI layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpSensTone {
    Positive,
    Negative,
    Neutral,
}

/// Where a row's return stops being positive as cost rises; a crossing
/// is interpolated between measured levels, not itself measured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CmpSensBreakEven {
    CrossesAt(f64),
    PositiveThroughSweep,
    NeverPositive,
    InsufficientData,
}

/// One measured point: strategy, cost bps/side, OOS return %, trades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CmpSensInput {
    pub strategy: CmpSensStrategy,
    pub cost_bps_per_side: f64,
    pub oos_return_pct: f64,
    pub trades: u64,
}

impl CmpSensInput {
    /// Creates one measured sensitivity point.
    pub fn new(strategy: CmpSensStrategy, cost_bps: f64, return_pct: f64, trades: u64) -> Self {
        Self {
            strategy,
            cost_bps_per_side: cost_bps,
            oos_return_pct: return_pct,
            trades,
        }
    }
    /// Whether usable: finite non-negative cost and finite return.
    pub fn is_usable(&self) -> bool {
        self.cost_bps_per_side.is_finite()
            && self.cost_bps_per_side >= 0.0
            && self.oos_return_pct.is_finite()
    }
}

/// One display-ready cell. `passes_gate` needs a strategy (never the
/// benchmark) with a positive return after costs.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpSensCell {
    pub cost_bps_per_side: f64,
    pub cost_label: String,
    pub oos_return_pct: f64,
    pub return_label: String,
    pub trades: u64,
    pub tone: CmpSensTone,
    pub is_default_cost: bool,
    pub is_zero_cost: bool,
    pub passes_gate: bool,
}

/// One row across the sweep, cells sorted by cost. `cost_drag_pp` is
/// return lost from 0 bps to default (pp); missing levels are listed.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpSensRow {
    pub strategy: CmpSensStrategy,
    pub cells: Vec<CmpSensCell>,
    pub break_even: CmpSensBreakEven,
    pub return_at_default_pct: Option<f64>,
    pub passes_at_default: bool,
    pub cost_drag_pp: Option<f64>,
    pub missing_standard_levels_bps: Vec<f64>,
    pub verdict_label: String,
}

impl CmpSensRow {
    /// Cell measured at `cost_bps_per_side`, if any.
    pub fn cell_at_cost(&self, cost_bps_per_side: f64) -> Option<&CmpSensCell> {
        self.cells
            .iter()
            .find(|cell| same_cost(cell.cost_bps_per_side, cost_bps_per_side))
    }
}

/// The whole panel; unmeasured strategies are omitted, not shown empty.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpSensPanel {
    pub rows: Vec<CmpSensRow>,
    /// Distinct measured cost levels across all rows, ascending.
    pub cost_levels_bps: Vec<f64>,
}

impl CmpSensPanel {
    /// Whether the panel has no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    /// Row for `strategy`, if it had a usable measurement.
    pub fn row_for(&self, strategy: CmpSensStrategy) -> Option<&CmpSensRow> {
        self.rows.iter().find(|row| row.strategy == strategy)
    }
    /// Strategies passing the gate at the default cost level.
    pub fn passing_at_default(&self) -> Vec<CmpSensStrategy> {
        self.rows
            .iter()
            .filter(|row| row.passes_at_default)
            .map(|row| row.strategy)
            .collect()
    }
    /// Whether every shown row measured the full standard sweep.
    pub fn is_complete_standard_sweep(&self) -> bool {
        if self.rows.is_empty() {
            return false;
        }
        self.rows
            .iter()
            .all(|row| row.missing_standard_levels_bps.is_empty())
    }
}

/// Builds the panel from points in any order. Unusable points are
/// dropped, duplicates keep the last measurement, and missing levels
/// stay missing (listed on the row) instead of being invented.
pub fn build_cmp_sensitivity_panel(inputs: &[CmpSensInput]) -> CmpSensPanel {
    let mut kept: Vec<CmpSensInput> = Vec::new();
    for input in inputs.iter().filter(|input| input.is_usable()) {
        let duplicate = kept.iter_mut().find(|existing| {
            existing.strategy == input.strategy
                && same_cost(existing.cost_bps_per_side, input.cost_bps_per_side)
        });
        match duplicate {
            Some(existing) => *existing = *input,
            None => kept.push(*input),
        }
    }
    let mut cost_levels_bps: Vec<f64> = kept.iter().map(|i| i.cost_bps_per_side).collect();
    cost_levels_bps.sort_by(|a, b| a.total_cmp(b));
    cost_levels_bps.dedup_by(|a, b| same_cost(*a, *b));
    let order = [
        CmpSensStrategy::MaCrossover,
        CmpSensStrategy::RsiMeanReversion,
        CmpSensStrategy::RsiRegime,
        CmpSensStrategy::BuyAndHold,
    ];
    let rows = order
        .iter()
        .filter_map(|strategy| build_row(*strategy, &kept))
        .collect();
    CmpSensPanel {
        rows,
        cost_levels_bps,
    }
}

fn build_row(strategy: CmpSensStrategy, kept: &[CmpSensInput]) -> Option<CmpSensRow> {
    let mut points: Vec<CmpSensInput> = kept
        .iter()
        .filter(|input| input.strategy == strategy)
        .copied()
        .collect();
    if points.is_empty() {
        return None;
    }
    points.sort_by(|a, b| a.cost_bps_per_side.total_cmp(&b.cost_bps_per_side));
    let cells: Vec<CmpSensCell> = points
        .iter()
        .map(|point| CmpSensCell {
            cost_bps_per_side: point.cost_bps_per_side,
            cost_label: format_cost_label(point.cost_bps_per_side),
            oos_return_pct: point.oos_return_pct,
            return_label: format_pct_label(point.oos_return_pct),
            trades: point.trades,
            tone: tone_for(point.oos_return_pct),
            is_default_cost: same_cost(point.cost_bps_per_side, CMP_SENS_DEFAULT_COST_BPS),
            is_zero_cost: same_cost(point.cost_bps_per_side, 0.0),
            passes_gate: !strategy.is_benchmark() && point.oos_return_pct > 0.0,
        })
        .collect();
    let return_at = |cost: f64| {
        cells
            .iter()
            .find(|cell| same_cost(cell.cost_bps_per_side, cost))
            .map(|cell| cell.oos_return_pct)
    };
    let return_at_default_pct = return_at(CMP_SENS_DEFAULT_COST_BPS);
    let positive_at_default = return_at_default_pct.is_some_and(|value| value > 0.0);
    let passes_at_default = positive_at_default && !strategy.is_benchmark();
    let cost_drag_pp = match (return_at(0.0), return_at_default_pct) {
        (Some(zero_cost), Some(at_default)) => Some(zero_cost - at_default),
        _ => None,
    };
    let missing_standard_levels_bps = CMP_SENS_COST_LEVELS_BPS
        .iter()
        .filter(|level| return_at(**level).is_none())
        .copied()
        .collect();
    let verdict = match (strategy.is_benchmark(), return_at_default_pct) {
        (true, _) => "Benchmark \u{2014} reference only",
        (false, None) => "No default-cost result",
        (false, Some(_)) if passes_at_default => "Passes at default cost",
        (false, Some(_)) => "Fails at default cost",
    };
    Some(CmpSensRow {
        strategy,
        break_even: break_even_for(&cells),
        cells,
        return_at_default_pct,
        passes_at_default,
        cost_drag_pp,
        missing_standard_levels_bps,
        verdict_label: verdict.to_string(),
    })
}

fn break_even_for(cells: &[CmpSensCell]) -> CmpSensBreakEven {
    if cells.len() < 2 {
        return CmpSensBreakEven::InsufficientData;
    }
    if cells[0].oos_return_pct <= 0.0 {
        return CmpSensBreakEven::NeverPositive;
    }
    for pair in cells.windows(2) {
        let (low, high) = (&pair[0], &pair[1]);
        if low.oos_return_pct > 0.0 && high.oos_return_pct <= 0.0 {
            let fraction = low.oos_return_pct / (low.oos_return_pct - high.oos_return_pct);
            let span = high.cost_bps_per_side - low.cost_bps_per_side;
            let cost = low.cost_bps_per_side + span * fraction;
            return CmpSensBreakEven::CrossesAt(cost);
        }
    }
    CmpSensBreakEven::PositiveThroughSweep
}

fn same_cost(a: f64, b: f64) -> bool {
    a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-9
}

fn tone_for(value: f64) -> CmpSensTone {
    match value.partial_cmp(&0.0) {
        Some(Ordering::Greater) => CmpSensTone::Positive,
        Some(Ordering::Less) => CmpSensTone::Negative,
        _ => CmpSensTone::Neutral,
    }
}

fn format_pct_label(value: f64) -> String {
    if !value.is_finite() {
        return "n/a".to_string();
    }
    let shown = if value.abs() < 0.005 { 0.0 } else { value };
    format!("{shown:+.2}%")
}

fn format_cost_label(cost_bps: f64) -> String {
    if !cost_bps.is_finite() {
        "n/a".to_string()
    } else if (cost_bps - cost_bps.round()).abs() <= 1e-9 {
        format!("{cost_bps:.0} bps/side")
    } else {
        format!("{cost_bps:.1} bps/side")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    fn sweep(strategy: CmpSensStrategy, returns: [f64; 5]) -> Vec<CmpSensInput> {
        CMP_SENS_COST_LEVELS_BPS
            .iter()
            .zip(returns)
            .map(|(cost, value)| CmpSensInput::new(strategy, *cost, value, 10))
            .collect()
    }
    #[test]
    fn sorted_rows_cells_and_unusable_dropped() {
        let mut inputs = sweep(CmpSensStrategy::RsiRegime, [4.0, 3.0, 2.0, 1.0, 0.5]);
        inputs.reverse();
        inputs.extend(sweep(
            CmpSensStrategy::MaCrossover,
            [1.0, 0.5, 0.0, -0.5, -1.0],
        ));
        inputs.push(CmpSensInput::new(
            CmpSensStrategy::RsiMeanReversion,
            -5.0,
            9.0,
            1,
        ));
        inputs.push(CmpSensInput::new(
            CmpSensStrategy::RsiMeanReversion,
            15.0,
            f64::NAN,
            1,
        ));
        let panel = build_cmp_sensitivity_panel(&inputs);
        assert_eq!(panel.rows.len(), 2);
        assert_eq!(panel.rows[0].strategy, CmpSensStrategy::MaCrossover);
        assert_eq!(panel.rows[1].strategy.label(), "RSI + regime");
        close(panel.rows[1].cells[0].cost_bps_per_side, 0.0);
        close(panel.rows[1].cells[4].cost_bps_per_side, 20.0);
        assert_eq!(panel.cost_levels_bps.len(), 5);
        assert!(panel.is_complete_standard_sweep());
        assert!(panel.row_for(CmpSensStrategy::RsiMeanReversion).is_none());
    }
    #[test]
    fn duplicate_level_keeps_last_measurement() {
        let panel = build_cmp_sensitivity_panel(&[
            CmpSensInput::new(CmpSensStrategy::MaCrossover, 15.0, -2.0, 3),
            CmpSensInput::new(CmpSensStrategy::MaCrossover, 15.0, 2.0, 7),
        ]);
        let row = panel.row_for(CmpSensStrategy::MaCrossover).unwrap();
        assert_eq!(row.cells.len(), 1);
        close(row.cells[0].oos_return_pct, 2.0);
        assert_eq!(row.cells[0].trades, 7);
        assert_eq!(row.strategy.label(), "MA crossover");
        assert_eq!(row.missing_standard_levels_bps.len(), 4);
        assert!(!panel.is_complete_standard_sweep() && !row.cells[0].is_zero_cost);
    }
    #[test]
    fn pass_gate_excludes_benchmark_and_zero() {
        let mut inputs = sweep(CmpSensStrategy::RsiMeanReversion, [5.0, 4.0, 3.0, 2.0, 1.0]);
        inputs.extend(sweep(CmpSensStrategy::BuyAndHold, [8.0; 5]));
        inputs.extend(sweep(
            CmpSensStrategy::MaCrossover,
            [2.0, 1.0, 0.0, -1.0, -2.0],
        ));
        let panel = build_cmp_sensitivity_panel(&inputs);
        assert_eq!(
            panel.passing_at_default(),
            vec![CmpSensStrategy::RsiMeanReversion]
        );
        let bench = panel.row_for(CmpSensStrategy::BuyAndHold).unwrap();
        assert!(!bench.passes_at_default && bench.cells.iter().all(|c| !c.passes_gate));
        assert_eq!(bench.verdict_label, "Benchmark \u{2014} reference only");
        let ma = panel.row_for(CmpSensStrategy::MaCrossover).unwrap();
        assert_eq!(ma.verdict_label, "Fails at default cost");
        assert!(!ma.cell_at_cost(10.0).unwrap().passes_gate);
    }
    #[test]
    fn break_even_cases() {
        // +2% at 10 bps, -2% at 15 bps: crossing halfway, 12.5 bps.
        let mut inputs = sweep(CmpSensStrategy::MaCrossover, [6.0, 4.0, 2.0, -2.0, -4.0]);
        inputs.extend(sweep(CmpSensStrategy::RsiRegime, [9.0, 8.0, 7.0, 6.0, 5.0]));
        inputs.extend(sweep(
            CmpSensStrategy::BuyAndHold,
            [-1.0, -2.0, -3.0, -4.0, -5.0],
        ));
        inputs.push(CmpSensInput::new(
            CmpSensStrategy::RsiMeanReversion,
            15.0,
            1.0,
            2,
        ));
        let panel = build_cmp_sensitivity_panel(&inputs);
        match panel
            .row_for(CmpSensStrategy::MaCrossover)
            .unwrap()
            .break_even
        {
            CmpSensBreakEven::CrossesAt(cost) => close(cost, 12.5),
            other => panic!("expected crossing, got {other:?}"),
        }
        let regime = panel.row_for(CmpSensStrategy::RsiRegime).unwrap();
        assert!(matches!(
            regime.break_even,
            CmpSensBreakEven::PositiveThroughSweep
        ));
        let bench = panel.row_for(CmpSensStrategy::BuyAndHold).unwrap();
        assert!(matches!(bench.break_even, CmpSensBreakEven::NeverPositive));
        let rsi = panel.row_for(CmpSensStrategy::RsiMeanReversion).unwrap();
        assert!(matches!(rsi.break_even, CmpSensBreakEven::InsufficientData));
        assert!(regime.passes_at_default && !bench.passes_at_default);
    }
    #[test]
    fn cost_drag_and_missing_default() {
        let panel = build_cmp_sensitivity_panel(&sweep(
            CmpSensStrategy::RsiRegime,
            [10.0, 8.0, 6.0, 4.0, 2.0],
        ));
        let row = panel.row_for(CmpSensStrategy::RsiRegime).unwrap();
        close(row.cost_drag_pp.unwrap(), 6.0);
        close(row.return_at_default_pct.unwrap(), 4.0);
        assert_eq!(row.verdict_label, "Passes at default cost");
        let panel = build_cmp_sensitivity_panel(&[CmpSensInput::new(
            CmpSensStrategy::RsiRegime,
            0.0,
            10.0,
            4,
        )]);
        let row = panel.row_for(CmpSensStrategy::RsiRegime).unwrap();
        assert!(row.return_at_default_pct.is_none() && row.cost_drag_pp.is_none());
        assert!(!row.passes_at_default);
        assert_eq!(row.verdict_label, "No default-cost result");
    }
    #[test]
    fn labels_and_tones() {
        let panel = build_cmp_sensitivity_panel(&[
            CmpSensInput::new(CmpSensStrategy::MaCrossover, 0.0, -4.0, 1),
            CmpSensInput::new(CmpSensStrategy::MaCrossover, 15.0, 2.0, 1),
            CmpSensInput::new(CmpSensStrategy::MaCrossover, 7.5, 0.0, 1),
        ]);
        let row = panel.row_for(CmpSensStrategy::MaCrossover).unwrap();
        let zero = row.cell_at_cost(0.0).unwrap();
        assert!(zero.is_zero_cost && zero.cost_label == "0 bps/side");
        assert_eq!(zero.return_label, "-4.00%");
        assert_eq!(zero.tone, CmpSensTone::Negative);
        assert!(!zero.passes_gate);
        let default = row.cell_at_cost(15.0).unwrap();
        assert!(default.is_default_cost);
        assert_eq!(default.return_label, "+2.00%");
        let mid = row.cell_at_cost(7.5).unwrap();
        assert_eq!(mid.cost_label, "7.5 bps/side");
        assert_eq!(mid.tone, CmpSensTone::Neutral);
        assert_eq!(format_pct_label(f64::INFINITY), "n/a");
        assert_eq!(format_pct_label(-0.001), "+0.00%");
        assert_eq!(format_cost_label(f64::NAN), "n/a");
    }
    #[test]
    fn empty_panel_claims_nothing() {
        let panel = build_cmp_sensitivity_panel(&[]);
        assert!(panel.is_empty() && panel.rows.is_empty());
        assert!(panel.cost_levels_bps.is_empty() && panel.passing_at_default().is_empty());
        assert!(!panel.is_complete_standard_sweep());
        assert!(CMP_SENS_FOOTNOTE.contains("not achievable"));
    }
}
