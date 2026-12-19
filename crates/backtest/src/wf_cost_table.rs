//! Text rendering of walk-forward cost-sensitivity results.
//!
//! Each row replays the same out-of-sample (OOS) walk-forward folds at a
//! different total cost per side (fees plus slippage, in basis points), so
//! the reader can see how much of the measured OOS result transaction costs
//! consume. The default sweep is 0/5/10/15/20 bps per side; the headline
//! configuration is 15 bps per side (10 bps fees + 5 bps slippage).
//!
//! This module only formats numbers computed elsewhere. It makes no claim
//! that any cost level, parameter choice, or strategy is profitable; a
//! negative OOS return stays negative in the table.

/// Default total-cost-per-side sweep, in basis points.
pub const DEFAULT_COST_LEVELS_BPS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];

/// Headline total cost per side in basis points (10 bps fees + 5 bps
/// slippage), matching the walk-forward default configuration.
pub const HEADLINE_COST_BPS: f64 = 15.0;

/// One cost-sensitivity measurement: OOS outcome at a single cost level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CostSensitivityRow {
    /// Total cost charged per side (fees + slippage), in basis points.
    pub cost_bps_per_side: f64,
    /// Compounded OOS return as a fraction (for example `-0.18` for -18%).
    pub oos_return: f64,
    /// Maximum OOS drawdown as a non-negative fraction (for example `0.25`).
    pub max_drawdown: f64,
    /// Number of completed OOS trades at this cost level.
    pub trades: usize,
}

impl CostSensitivityRow {
    /// Creates a row from its measured parts.
    pub fn new(
        cost_bps_per_side: f64,
        oos_return: f64,
        max_drawdown: f64,
        trades: usize,
    ) -> Self {
        Self {
            cost_bps_per_side,
            oos_return,
            max_drawdown,
            trades,
        }
    }

    /// Returns `true` when every field is finite and in a sane range:
    /// non-negative cost, return above -100%, drawdown within `[0, 1]`.
    pub fn is_valid(&self) -> bool {
        self.cost_bps_per_side.is_finite()
            && self.cost_bps_per_side >= 0.0
            && self.oos_return.is_finite()
            && self.oos_return > -1.0
            && self.max_drawdown.is_finite()
            && (0.0..=1.0).contains(&self.max_drawdown)
    }

    /// Returns `true` when this row is the headline cost level.
    pub fn is_headline(&self) -> bool {
        (self.cost_bps_per_side - HEADLINE_COST_BPS).abs() < f64::EPSILON
    }
}

/// Formats a fractional return as a signed percentage, e.g. `+3.25%`.
///
/// Non-finite values render as `n/a`; negative zero renders as `+0.00%`.
pub fn format_percent(fraction: f64) -> String {
    if !fraction.is_finite() {
        return "n/a".to_string();
    }
    let percent = fraction * 100.0;
    if percent == 0.0 {
        return "+0.00%".to_string();
    }
    format!("{percent:+.2}%")
}

/// Formats a cost level in basis points, e.g. `15 bps`.
pub fn format_bps(bps: f64) -> String {
    if !bps.is_finite() {
        return "n/a".to_string();
    }
    if bps.fract() == 0.0 {
        format!("{bps:.0} bps")
    } else {
        format!("{bps:.1} bps")
    }
}

/// Returns the valid rows sorted ascending by cost per side.
pub fn sorted_valid_rows(rows: &[CostSensitivityRow]) -> Vec<CostSensitivityRow> {
    let mut valid: Vec<CostSensitivityRow> =
        rows.iter().copied().filter(|row| row.is_valid()).collect();
    valid.sort_by(|a, b| a.cost_bps_per_side.total_cmp(&b.cost_bps_per_side));
    valid
}

/// OOS return of the cheapest valid row, used as the zero-cost baseline
/// for the delta column. Returns `None` when no valid row exists.
pub fn baseline_return(rows: &[CostSensitivityRow]) -> Option<f64> {
    sorted_valid_rows(rows).first().map(|row| row.oos_return)
}

/// Cost drag: OOS return at the highest cost level minus the return at the
/// lowest. Normally negative or zero; `None` with fewer than two valid rows.
pub fn cost_drag(rows: &[CostSensitivityRow]) -> Option<f64> {
    let sorted = sorted_valid_rows(rows);
    match (sorted.first(), sorted.last()) {
        (Some(first), Some(last)) if sorted.len() >= 2 => {
            Some(last.oos_return - first.oos_return)
        }
        _ => None,
    }
}

/// Lowest cost level whose OOS return is zero or negative, if any.
///
/// This is a measured crossing point of the sweep, not a prediction: costs
/// between sampled levels are not interpolated.
pub fn first_nonpositive_cost(rows: &[CostSensitivityRow]) -> Option<f64> {
    sorted_valid_rows(rows)
        .iter()
        .find(|row| row.oos_return <= 0.0)
        .map(|row| row.cost_bps_per_side)
}

/// Column header line for the plain-text table.
pub fn render_header() -> String {
    format!(
        "{:>12} {:>12} {:>14} {:>12} {:>8}",
        "cost/side", "OOS return", "vs cheapest", "max drawdown", "trades"
    )
}

/// One plain-text table row. `baseline` is the cheapest row's OOS return,
/// used for the delta column; pass `None` to render the delta as `n/a`.
/// The headline cost level is marked with a trailing `*`.
pub fn render_row(row: &CostSensitivityRow, baseline: Option<f64>) -> String {
    let delta = match baseline {
        Some(base) => format_percent(row.oos_return - base),
        None => "n/a".to_string(),
    };
    let marker = if row.is_headline() { " *" } else { "" };
    format!(
        "{:>12} {:>12} {:>14} {:>12} {:>8}{}",
        format_bps(row.cost_bps_per_side),
        format_percent(row.oos_return),
        delta,
        format_percent(-row.max_drawdown),
        row.trades,
        marker
    )
}

/// Renders the full plain-text sensitivity table.
///
/// Rows are sorted by cost, invalid rows are skipped and counted in the
/// footer, and the headline level (15 bps/side) is marked with `*`.
pub fn render_table(rows: &[CostSensitivityRow]) -> String {
    let sorted = sorted_valid_rows(rows);
    let skipped = rows.len() - sorted.len();
    let baseline = sorted.first().map(|row| row.oos_return);

    let mut out = String::new();
    out.push_str("Walk-forward cost sensitivity (OOS, long-only)\n");
    out.push_str(&render_header());
    out.push('\n');
    out.push_str(&"-".repeat(render_header().len()));
    out.push('\n');
    if sorted.is_empty() {
        out.push_str("(no valid cost rows)\n");
    } else {
        for row in &sorted {
            out.push_str(&render_row(row, baseline));
            out.push('\n');
        }
    }
    out.push_str(&format!(
        "* headline cost: {} per side (10 bps fees + 5 bps slippage)\n",
        format_bps(HEADLINE_COST_BPS)
    ));
    if skipped > 0 {
        out.push_str(&format!("({skipped} invalid row(s) skipped)\n"));
    }
    out.push_str(
        "Measured OOS results only; costs are modelled, not live fills. \
         No profit is claimed at any cost level.\n",
    );
    out
}

/// Renders the same sweep as a Markdown table for reports and docs.
pub fn render_markdown_table(rows: &[CostSensitivityRow]) -> String {
    let sorted = sorted_valid_rows(rows);
    let baseline = sorted.first().map(|row| row.oos_return);

    let mut out = String::new();
    out.push_str("| Cost/side | OOS return | Vs cheapest | Max drawdown | Trades |\n");
    out.push_str("| ---: | ---: | ---: | ---: | ---: |\n");
    if sorted.is_empty() {
        out.push_str("| n/a | n/a | n/a | n/a | 0 |\n");
    }
    for row in &sorted {
        let delta = match baseline {
            Some(base) => format_percent(row.oos_return - base),
            None => "n/a".to_string(),
        };
        let marker = if row.is_headline() { " *" } else { "" };
        out.push_str(&format!(
            "| {}{} | {} | {} | {} | {} |\n",
            format_bps(row.cost_bps_per_side),
            marker,
            format_percent(row.oos_return),
            delta,
            format_percent(-row.max_drawdown),
            row.trades
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rows() -> Vec<CostSensitivityRow> {
        // Illustrative shape only: returns fall as cost rises.
        vec![
            CostSensitivityRow::new(20.0, -0.21, 0.30, 41),
            CostSensitivityRow::new(0.0, -0.09, 0.24, 45),
            CostSensitivityRow::new(15.0, -0.18, 0.28, 42),
            CostSensitivityRow::new(5.0, -0.12, 0.26, 44),
            CostSensitivityRow::new(10.0, -0.15, 0.27, 43),
        ]
    }

    #[test]
    fn percent_formatting_signs_and_zero() {
        assert_eq!(format_percent(0.0325), "+3.25%");
        assert_eq!(format_percent(-0.18), "-18.00%");
        assert_eq!(format_percent(0.0), "+0.00%");
        assert_eq!(format_percent(-0.0), "+0.00%");
        assert_eq!(format_percent(f64::NAN), "n/a");
        assert_eq!(format_percent(f64::INFINITY), "n/a");
    }

    #[test]
    fn bps_formatting_whole_and_fractional() {
        assert_eq!(format_bps(15.0), "15 bps");
        assert_eq!(format_bps(0.0), "0 bps");
        assert_eq!(format_bps(7.5), "7.5 bps");
        assert_eq!(format_bps(f64::NAN), "n/a");
    }

    #[test]
    fn default_levels_match_sweep_and_headline() {
        assert_eq!(DEFAULT_COST_LEVELS_BPS, [0.0, 5.0, 10.0, 15.0, 20.0]);
        assert!(DEFAULT_COST_LEVELS_BPS.contains(&HEADLINE_COST_BPS));
        assert!(CostSensitivityRow::new(15.0, 0.0, 0.0, 0).is_headline());
        assert!(!CostSensitivityRow::new(10.0, 0.0, 0.0, 0).is_headline());
    }

    #[test]
    fn rows_sort_by_cost_and_invalid_rows_drop() {
        let mut rows = sample_rows();
        rows.push(CostSensitivityRow::new(-5.0, 0.5, 0.1, 1));
        rows.push(CostSensitivityRow::new(25.0, f64::NAN, 0.1, 1));
        rows.push(CostSensitivityRow::new(30.0, 0.1, 1.5, 1));
        let sorted = sorted_valid_rows(&rows);
        let costs: Vec<f64> = sorted.iter().map(|row| row.cost_bps_per_side).collect();
        assert_eq!(costs, vec![0.0, 5.0, 10.0, 15.0, 20.0]);
    }

    #[test]
    fn table_renders_sorted_rows_delta_and_headline_marker() {
        let table = render_table(&sample_rows());
        let zero = table.find("0 bps").expect("zero-cost row present");
        let headline = table.find("15 bps").expect("headline row present");
        let highest = table.find("20 bps").expect("highest row present");
        assert!(zero < headline && headline < highest);
        // Headline row: -18% return, -9pp vs the -9% zero-cost baseline.
        assert!(table.contains("-18.00%"));
        assert!(table.contains("-9.00%"));
        assert!(table.contains(" *"));
        assert!(table.contains("No profit is claimed"));
    }

    #[test]
    fn empty_and_all_invalid_tables_stay_honest() {
        let empty = render_table(&[]);
        assert!(empty.contains("(no valid cost rows)"));
        let invalid = render_table(&[CostSensitivityRow::new(-1.0, 0.5, 0.1, 3)]);
        assert!(invalid.contains("(no valid cost rows)"));
        assert!(invalid.contains("1 invalid row(s) skipped"));
    }

    #[test]
    fn drag_baseline_and_crossing_are_measured_from_rows() {
        let rows = sample_rows();
        let baseline = baseline_return(&rows).expect("baseline exists");
        assert!((baseline - (-0.09)).abs() < 1e-12);
        let drag = cost_drag(&rows).expect("drag exists");
        assert!((drag - (-0.12)).abs() < 1e-12);
        // Already negative at zero cost: crossing is the cheapest level.
        let crossing = first_nonpositive_cost(&rows).expect("crossing exists");
        assert!((crossing - 0.0).abs() < f64::EPSILON);
        assert!(cost_drag(&rows[..1]).is_none());
        assert!(baseline_return(&[]).is_none());
    }

    #[test]
    fn markdown_table_has_header_separator_and_rows() {
        let md = render_markdown_table(&sample_rows());
        assert!(md.starts_with("| Cost/side |"));
        assert!(md.contains("| ---: |"));
        assert!(md.contains("| 15 bps * | -18.00% | -9.00% | -28.00% | 42 |"));
        assert_eq!(md.lines().count(), 7);
        let empty = render_markdown_table(&[]);
        assert!(empty.contains("| n/a |"));
    }

    #[test]
    fn row_without_baseline_renders_na_delta() {
        let row = CostSensitivityRow::new(10.0, 0.05, 0.1, 7);
        let line = render_row(&row, None);
        assert!(line.contains("n/a"));
        assert!(line.contains("+5.00%"));
        assert!(line.contains("-10.00%"));
    }
}
