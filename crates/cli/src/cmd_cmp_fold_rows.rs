//! Per-fold row formatting for the Step 5 strategy comparison output.
//!
//! The comparison runs walk-forward folds (train 30d, test 7d, step 7d)
//! over recorded BTCUSDT 15m candles and evaluates, per fold, an MA
//! crossover, RSI mean-reversion, RSI with a regime filter, and a
//! buy-and-hold benchmark. Parameters are selected on the train window
//! only; the numbers rendered here are the already-computed train and
//! out-of-sample (OOS) results for one fold and one strategy. This
//! module performs no I/O, places no orders, and makes no claim about
//! future prices or profitability: a positive OOS row is a measured
//! past result after configured costs, nothing more. Malformed input
//! is rendered, never panicked on: non-finite numbers become `n/a`,
//! labels are sanitised, and empty input yields an explicit line.

/// Placeholder rendered for missing or non-finite numbers.
pub const NOT_AVAILABLE: &str = "n/a";
/// Upper bound on window/parameter label length, in characters.
pub const MAX_LABEL_CHARS: usize = 40;
/// Footer printed under the rows, stating the limits of the numbers.
pub const ROWS_FOOTER: &str = "Per-fold OOS rows; params chosen on train only, \
    recorded past data, fees/slippage as configured. No profit claim.";
/// Header line for the CSV rendering of the same rows.
pub const CSV_HEADER: &str =
    "fold,test,strategy,params,train_pct,oos_pct,buy_hold_pct,excess_pct,trades,max_dd_pct";

/// Column headers for the text table, in display order.
const HEADERS: [&str; 10] = [
    "Fold", "Test", "Strategy", "Params", "Train %", "OOS %", "B&H %", "Excess %", "Trades",
    "MaxDD %",
];
/// Whether each column is right-aligned (`true`) or left-aligned.
const RIGHT_ALIGNED: [bool; 10] = [
    true, false, false, false, true, true, true, true, true, true,
];

/// Which compared strategy a row belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StrategyKind {
    /// Moving-average crossover (fast/slow grid).
    MaCrossover,
    /// Wilder RSI mean-reversion.
    RsiMeanReversion,
    /// RSI mean-reversion gated by a regime filter.
    RsiRegime,
    /// Buy-and-hold benchmark over the same test window.
    BuyHold,
}

impl StrategyKind {
    /// Short stable label used in both the text table and CSV output.
    pub fn label(self) -> &'static str {
        match self {
            Self::MaCrossover => "ma",
            Self::RsiMeanReversion => "rsi",
            Self::RsiRegime => "rsi+regime",
            Self::BuyHold => "buy-hold",
        }
    }

    /// Parses a label produced by [`StrategyKind::label`], case-insensitively.
    /// Returns `None` for anything unrecognised rather than guessing.
    pub fn from_label(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "ma" => Some(Self::MaCrossover),
            "rsi" => Some(Self::RsiMeanReversion),
            "rsi+regime" => Some(Self::RsiRegime),
            "buy-hold" => Some(Self::BuyHold),
            _ => None,
        }
    }

    /// Whether this row is the benchmark rather than a traded strategy.
    pub fn is_benchmark(self) -> bool {
        matches!(self, Self::BuyHold)
    }
}

/// One strategy's measured result in one walk-forward fold.
///
/// Percentages are in percent units (`-2.50` means a 2.50% loss) and
/// already include the configured fees and slippage. `params_label`
/// describes the parameters selected on the train window, for example
/// `fast=9 slow=30` or `rsi14<30 exit>=50`.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpFoldRow {
    /// 1-based fold index in chronological order.
    pub fold: usize,
    /// Out-of-sample test window label, for example `2026-10-01..2026-10-08`.
    pub test_label: String,
    /// Strategy this row reports.
    pub strategy: StrategyKind,
    /// Train-selected parameter label; `-` is rendered when empty.
    pub params_label: String,
    /// Strategy return on the train window, in percent.
    pub train_return_pct: f64,
    /// Strategy return on the out-of-sample test window, in percent.
    pub oos_return_pct: f64,
    /// Buy-and-hold return on the same test window, in percent.
    pub buy_hold_pct: f64,
    /// Number of completed trades in the test window.
    pub trades: usize,
    /// Worst peak-to-trough drawdown in the test window, in percent.
    pub max_drawdown_pct: f64,
}

impl CmpFoldRow {
    /// Creates a comparison fold row from its measured values.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        fold: usize,
        test_label: impl Into<String>,
        strategy: StrategyKind,
        params_label: impl Into<String>,
        train_return_pct: f64,
        oos_return_pct: f64,
        buy_hold_pct: f64,
        trades: usize,
        max_drawdown_pct: f64,
    ) -> Self {
        Self {
            fold,
            test_label: test_label.into(),
            strategy,
            params_label: params_label.into(),
            train_return_pct,
            oos_return_pct,
            buy_hold_pct,
            trades,
            max_drawdown_pct,
        }
    }

    /// OOS return minus buy-and-hold, in percentage points.
    /// `None` when either input is non-finite, so callers render `n/a`.
    pub fn excess_pct(&self) -> Option<f64> {
        if self.oos_return_pct.is_finite() && self.buy_hold_pct.is_finite() {
            Some(self.oos_return_pct - self.buy_hold_pct)
        } else {
            None
        }
    }

    /// Whether the OOS return was strictly positive after costs.
    /// This is one fold only; it is not the strategy pass gate, which
    /// is judged on the compounded OOS return across all folds.
    pub fn oos_positive(&self) -> bool {
        self.oos_return_pct.is_finite() && self.oos_return_pct > 0.0
    }
}

/// Formats a percentage with an explicit sign, or `n/a` if non-finite.
/// Values rounding to zero are normalised so `-0.00%` never appears.
pub fn format_pct(value: f64) -> String {
    if !value.is_finite() {
        return NOT_AVAILABLE.to_string();
    }
    let normalised = if value.abs() < 0.005 { 0.0 } else { value };
    format!("{normalised:+.2}%")
}

/// Formats an optional percentage, rendering `None` as `n/a`.
pub fn format_opt_pct(value: Option<f64>) -> String {
    value.map_or_else(|| NOT_AVAILABLE.to_string(), format_pct)
}

/// Sanitises a label for single-line display: control characters, `|`
/// and `,` become spaces, length is capped, empty renders as `-`.
/// Replacing `,` keeps the same label safe in the CSV rendering.
pub fn sanitise_label(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .map(|c| {
            if c.is_control() || c == '|' || c == ',' {
                ' '
            } else {
                c
            }
        })
        .take(MAX_LABEL_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "-".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Renders one row as its ten display cells, in header order.
pub fn row_cells(row: &CmpFoldRow) -> [String; 10] {
    [
        row.fold.to_string(),
        sanitise_label(&row.test_label),
        row.strategy.label().to_string(),
        sanitise_label(&row.params_label),
        format_pct(row.train_return_pct),
        format_pct(row.oos_return_pct),
        format_pct(row.buy_hold_pct),
        format_opt_pct(row.excess_pct()),
        row.trades.to_string(),
        format_pct(row.max_drawdown_pct),
    ]
}

/// Renders one row as a CSV line matching [`CSV_HEADER`].
/// Percentages are bare signed numbers (no `%`); non-finite is `n/a`.
pub fn format_csv_row(row: &CmpFoldRow) -> String {
    fn bare(value: f64) -> String {
        if value.is_finite() {
            let normalised = if value.abs() < 0.005 { 0.0 } else { value };
            format!("{normalised:+.2}")
        } else {
            NOT_AVAILABLE.to_string()
        }
    }
    let excess = row
        .excess_pct()
        .map_or_else(|| NOT_AVAILABLE.to_string(), bare);
    format!(
        "{},{},{},{},{},{},{},{},{},{}",
        row.fold,
        sanitise_label(&row.test_label),
        row.strategy.label(),
        sanitise_label(&row.params_label),
        bare(row.train_return_pct),
        bare(row.oos_return_pct),
        bare(row.buy_hold_pct),
        excess,
        row.trades,
        bare(row.max_drawdown_pct),
    )
}

/// Rows belonging to one fold, preserving input order.
pub fn rows_for_fold<'a>(rows: &'a [CmpFoldRow], fold: usize) -> Vec<&'a CmpFoldRow> {
    rows.iter().filter(|row| row.fold == fold).collect()
}

/// The row with the highest finite OOS return in one fold, if any.
/// Ties keep the earliest row; benchmarks are eligible, so a fold can
/// honestly report buy-and-hold as its best performer.
pub fn best_oos_in_fold<'a>(rows: &'a [CmpFoldRow], fold: usize) -> Option<&'a CmpFoldRow> {
    let mut best: Option<&CmpFoldRow> = None;
    for row in rows
        .iter()
        .filter(|r| r.fold == fold && r.oos_return_pct.is_finite())
    {
        let better = match best {
            None => true,
            Some(current) => row.oos_return_pct > current.oos_return_pct,
        };
        if better {
            best = Some(row);
        }
    }
    best
}

/// Count of folds in which `strategy` had a positive OOS return,
/// out of the folds in which it appears at all: `(positive, total)`.
pub fn positive_fold_count(rows: &[CmpFoldRow], strategy: StrategyKind) -> (usize, usize) {
    let mut positive = 0_usize;
    let mut total = 0_usize;
    for row in rows.iter().filter(|row| row.strategy == strategy) {
        total += 1;
        if row.oos_positive() {
            positive += 1;
        }
    }
    (positive, total)
}

fn column_widths(cells: &[[String; 10]]) -> [usize; 10] {
    let mut widths = [0_usize; 10];
    for (index, header) in HEADERS.iter().enumerate() {
        widths[index] = header.chars().count();
    }
    for row in cells {
        for (index, cell) in row.iter().enumerate() {
            widths[index] = widths[index].max(cell.chars().count());
        }
    }
    widths
}

fn render_line(cells: &[String; 10], widths: &[usize; 10]) -> String {
    let mut parts = Vec::with_capacity(cells.len());
    for (index, cell) in cells.iter().enumerate() {
        let width = widths[index];
        if RIGHT_ALIGNED[index] {
            parts.push(format!("{cell:>width$}"));
        } else {
            parts.push(format!("{cell:<width$}"));
        }
    }
    parts.join(" | ")
}

/// Formats all rows as an aligned text table: header, separator, one
/// line per row in input order, then the limits footer. Widths adapt
/// to the widest cell, so every table line has the same length;
/// empty input is explicit rather than a bare header.
pub fn format_cmp_fold_rows(rows: &[CmpFoldRow]) -> String {
    if rows.is_empty() {
        return format!("No comparison fold rows to display.\n{ROWS_FOOTER}");
    }
    let cells: Vec<[String; 10]> = rows.iter().map(row_cells).collect();
    let widths = column_widths(&cells);
    let header: [String; 10] = HEADERS.map(|name| name.to_string());
    let separator: [String; 10] = widths.map(|width| "-".repeat(width));

    let mut lines = Vec::with_capacity(cells.len() + 3);
    lines.push(render_line(&header, &widths));
    lines.push(render_line(&separator, &widths));
    for row in &cells {
        lines.push(render_line(row, &widths));
    }
    lines.push(ROWS_FOOTER.to_string());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rows() -> Vec<CmpFoldRow> {
        // Train return mirrors OOS here; tests assert OOS/excess only.
        let row = |fold, kind, params, oos, trades, dd| {
            CmpFoldRow::new(
                fold,
                "2026-01-01..2026-01-08",
                kind,
                params,
                oos,
                oos,
                -3.75,
                trades,
                dd,
            )
        };
        vec![
            row(
                1,
                StrategyKind::MaCrossover,
                "fast=9 slow=30",
                -2.50,
                6,
                -4.10,
            ),
            row(
                1,
                StrategyKind::RsiRegime,
                "rsi14<30 exit>=50 ema200",
                0.50,
                2,
                -1.20,
            ),
            row(1, StrategyKind::BuyHold, "", -3.75, 0, -5.00),
            CmpFoldRow::new(
                2,
                "2026-01-08..2026-01-15",
                StrategyKind::MaCrossover,
                "fast=12 slow=50",
                1.00,
                1.25,
                -1.00,
                3,
                -0.80,
            ),
        ]
    }

    #[test]
    fn table_lines_are_aligned_and_show_excess() {
        let table = format_cmp_fold_rows(&sample_rows());
        let lines: Vec<&str> = table.lines().collect();
        let table_lines = &lines[..lines.len() - 1];
        let first_len = table_lines[0].chars().count();
        assert!(table_lines
            .iter()
            .all(|line| line.chars().count() == first_len));
        assert!(table.contains("rsi+regime"));
        // MA fold 1: -2.50 - (-3.75) = +1.25 excess points.
        assert!(table.contains("+1.25%"), "{table}");
        assert!(table.contains("No profit claim"));
    }

    #[test]
    fn empty_input_is_explicit() {
        let table = format_cmp_fold_rows(&[]);
        assert!(table.contains("No comparison fold rows"));
        assert!(table.contains("No profit claim"));
    }

    #[test]
    fn non_finite_values_render_as_not_available() {
        let mut rows = sample_rows();
        rows[0].oos_return_pct = f64::NAN;
        rows[0].max_drawdown_pct = f64::INFINITY;
        let table = format_cmp_fold_rows(&rows);
        assert!(table.contains(NOT_AVAILABLE));
        assert!(!table.contains("NaN"));
        assert_eq!(rows[0].excess_pct(), None);
        assert!(!rows[0].oos_positive());
    }

    #[test]
    fn pct_formatting_signs_and_normalises_zero() {
        assert_eq!(format_pct(1.5), "+1.50%");
        assert_eq!(format_pct(-0.001), "+0.00%");
        assert_eq!(format_opt_pct(None), NOT_AVAILABLE);
        assert_eq!(format_opt_pct(Some(-2.5)), "-2.50%");
    }

    #[test]
    fn labels_are_sanitised_capped_and_csv_safe() {
        assert_eq!(sanitise_label("a\nb|c,d"), "a b c d");
        assert_eq!(sanitise_label("   "), "-");
        assert_eq!(
            sanitise_label(&"x".repeat(80)).chars().count(),
            MAX_LABEL_CHARS
        );
        let csv = format_csv_row(&sample_rows()[1]);
        assert_eq!(csv.matches(',').count(), 9, "{csv}");
        assert!(csv.starts_with("1,2026-01-01..2026-01-08,rsi+regime,"));
        assert!(csv.contains(",+0.50,-3.75,+4.25,2,-1.20"), "{csv}");
    }

    #[test]
    fn strategy_labels_round_trip() {
        for kind in [
            StrategyKind::MaCrossover,
            StrategyKind::RsiMeanReversion,
            StrategyKind::RsiRegime,
            StrategyKind::BuyHold,
        ] {
            assert_eq!(StrategyKind::from_label(kind.label()), Some(kind));
        }
        let parsed = StrategyKind::from_label(" RSI ");
        assert_eq!(parsed, Some(StrategyKind::RsiMeanReversion));
        assert_eq!(StrategyKind::from_label("moon"), None);
        assert!(StrategyKind::BuyHold.is_benchmark());
        assert!(!StrategyKind::MaCrossover.is_benchmark());
    }

    #[test]
    fn fold_helpers_pick_best_and_count_positive() {
        let rows = sample_rows();
        assert_eq!(rows_for_fold(&rows, 1).len(), 3);
        assert!(rows_for_fold(&rows, 99).is_empty());
        let best = best_oos_in_fold(&rows, 1).expect("fold 1 has rows");
        assert_eq!(best.strategy, StrategyKind::RsiRegime);
        assert!(best_oos_in_fold(&rows, 99).is_none());
        assert_eq!(
            positive_fold_count(&rows, StrategyKind::MaCrossover),
            (1, 2)
        );
        let rsi = StrategyKind::RsiMeanReversion;
        assert_eq!(positive_fold_count(&rows, rsi), (0, 0));
    }

    #[test]
    fn excess_and_positive_use_finite_values_only() {
        let rows = sample_rows();
        let excess = rows[3].excess_pct().expect("finite inputs");
        assert!((excess - 2.25).abs() < 1e-9);
        assert!(rows[3].oos_positive());
        assert!(!rows[0].oos_positive());
    }
}
