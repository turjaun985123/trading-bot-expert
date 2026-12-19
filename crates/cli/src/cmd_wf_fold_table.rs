//! Plain-text formatting for the walk-forward fold table.
//!
//! Step 4 evaluates a moving-average crossover on recorded BTCUSDT 15m
//! candles with rolling walk-forward folds (train 30d, test 7d, step 7d;
//! fast/slow periods are selected on the train window only). This module
//! owns only the rendering of the per-fold results: callers supply
//! already-computed rows and this module formats them into a fixed-width
//! ASCII table with aligned columns that stays readable in any terminal
//! and in CI logs. It performs no I/O, places no orders, and makes no
//! claim about future prices or profitability. Malformed input is
//! rendered, never panicked on: non-finite numbers become `n/a`, empty
//! input yields an explicit "no folds" line, and labels are sanitised.

/// Placeholder rendered for missing or non-finite numbers.
pub const NOT_AVAILABLE: &str = "n/a";
/// Upper bound on train/test window label length, in characters.
pub const MAX_LABEL_CHARS: usize = 32;
/// Footer printed under the table, stating the limits of the numbers.
pub const TABLE_FOOTER: &str =
    "Out-of-sample folds only; recorded past data, fees/slippage as configured. No profit claim.";

/// Column headers, in display order.
const HEADERS: [&str; 10] = [
    "Fold", "Train", "Test", "Fast", "Slow", "Train %", "OOS %", "B&H %", "Trades", "MaxDD %",
];
/// Whether each column is right-aligned (`true`) or left-aligned.
const RIGHT_ALIGNED: [bool; 10] = [true, false, false, true, true, true, true, true, true, true];

/// One walk-forward fold's measured results, ready for display.
///
/// Percentages are in percent units (`-2.50` means a 2.50% loss).
/// `buy_hold_pct` is buy-and-hold over the same test window, a baseline.
#[derive(Debug, Clone, PartialEq)]
pub struct FoldRow {
    /// 1-based fold index in chronological order.
    pub fold: usize,
    /// Train window label, for example `2026-09-01..2026-10-01`.
    pub train_label: String,
    /// Out-of-sample test window label, for example `2026-10-01..2026-10-08`.
    pub test_label: String,
    /// Fast moving-average period selected on the train window.
    pub fast_period: usize,
    /// Slow moving-average period selected on the train window.
    pub slow_period: usize,
    /// Strategy return on the train window, in percent.
    pub train_return_pct: f64,
    /// Strategy return on the out-of-sample test window, in percent.
    pub oos_return_pct: f64,
    /// Buy-and-hold return on the test window, in percent.
    pub buy_hold_pct: f64,
    /// Number of completed trades in the test window.
    pub trades: usize,
    /// Worst peak-to-trough drawdown in the test window, in percent.
    pub max_drawdown_pct: f64,
}

impl FoldRow {
    /// Creates a fold row from its measured values.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        fold: usize,
        train_label: impl Into<String>,
        test_label: impl Into<String>,
        fast_period: usize,
        slow_period: usize,
        train_return_pct: f64,
        oos_return_pct: f64,
        buy_hold_pct: f64,
        trades: usize,
        max_drawdown_pct: f64,
    ) -> Self {
        Self {
            fold,
            train_label: train_label.into(),
            test_label: test_label.into(),
            fast_period,
            slow_period,
            train_return_pct,
            oos_return_pct,
            buy_hold_pct,
            trades,
            max_drawdown_pct,
        }
    }

    /// Whether OOS beat buy-and-hold; `false` if either is non-finite.
    pub fn beat_buy_hold(&self) -> bool {
        self.oos_return_pct.is_finite()
            && self.buy_hold_pct.is_finite()
            && self.oos_return_pct > self.buy_hold_pct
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

/// Sanitises a window label for single-line display: control characters
/// and `|` become spaces, length is capped, empty renders as `-`.
pub fn sanitise_label(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .map(|c| {
            if c.is_control() || c == '|' {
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

/// Renders one fold row as its ten display cells, in header order.
pub fn fold_cells(row: &FoldRow) -> [String; 10] {
    [
        row.fold.to_string(),
        sanitise_label(&row.train_label),
        sanitise_label(&row.test_label),
        row.fast_period.to_string(),
        row.slow_period.to_string(),
        format_pct(row.train_return_pct),
        format_pct(row.oos_return_pct),
        format_pct(row.buy_hold_pct),
        row.trades.to_string(),
        format_pct(row.max_drawdown_pct),
    ]
}

/// Compounds percentage returns into one. Non-finite entries are
/// skipped; `None` when none are finite, so callers render `n/a`.
pub fn compound_pct(values: impl IntoIterator<Item = f64>) -> Option<f64> {
    let mut factor = 1.0_f64;
    let mut seen = false;
    for value in values {
        if value.is_finite() {
            factor *= 1.0 + value / 100.0;
            seen = true;
        }
    }
    if seen {
        Some((factor - 1.0) * 100.0)
    } else {
        None
    }
}

/// Summary line under the table: fold count and compounded returns.
pub fn format_summary(rows: &[FoldRow]) -> String {
    let oos = compound_pct(rows.iter().map(|row| row.oos_return_pct));
    let buy_hold = compound_pct(rows.iter().map(|row| row.buy_hold_pct));
    let total_trades: usize = rows.iter().map(|row| row.trades).sum();
    let wins = rows.iter().filter(|row| row.beat_buy_hold()).count();
    format!(
        "Folds: {} | OOS compounded: {} | B&H compounded: {} | Trades: {} | Folds beating B&H: {}/{}",
        rows.len(),
        oos.map_or_else(|| NOT_AVAILABLE.to_string(), format_pct),
        buy_hold.map_or_else(|| NOT_AVAILABLE.to_string(), format_pct),
        total_trades,
        wins,
        rows.len(),
    )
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

/// Formats the full fold table: header, separator, one aligned line per
/// fold, summary, and limits footer. Widths adapt to the widest cell, so
/// every table line has the same length; empty input is explicit.
pub fn format_fold_table(rows: &[FoldRow]) -> String {
    if rows.is_empty() {
        return format!("No walk-forward folds to display.\n{TABLE_FOOTER}");
    }
    let cells: Vec<[String; 10]> = rows.iter().map(fold_cells).collect();
    let widths = column_widths(&cells);
    let header: [String; 10] = HEADERS.map(|name| name.to_string());
    let separator: [String; 10] = widths.map(|width| "-".repeat(width));

    let mut lines = Vec::with_capacity(cells.len() + 5);
    lines.push(render_line(&header, &widths));
    lines.push(render_line(&separator, &widths));
    for row in &cells {
        lines.push(render_line(row, &widths));
    }
    lines.push(String::new());
    lines.push(format_summary(rows));
    lines.push(TABLE_FOOTER.to_string());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rows() -> Vec<FoldRow> {
        vec![
            FoldRow::new(
                1,
                "2026-09-01..2026-10-01",
                "2026-10-01..2026-10-08",
                9,
                30,
                4.25,
                -2.50,
                -3.75,
                6,
                -4.10,
            ),
            FoldRow::new(
                2,
                "2026-09-08..2026-10-08",
                "2026-10-08..2026-10-15",
                12,
                50,
                1.00,
                0.50,
                -1.25,
                3,
                -1.20,
            ),
        ]
    }

    #[test]
    fn table_lines_are_aligned_to_equal_length() {
        let table = format_fold_table(&sample_rows());
        let table_lines: Vec<&str> = table.lines().take(4).collect();
        let first_len = table_lines[0].chars().count();
        assert!(table_lines
            .iter()
            .all(|line| line.chars().count() == first_len));
        assert!(table_lines[0].contains("OOS %"));
        assert!(table_lines[2].contains("-2.50%"));
    }

    #[test]
    fn empty_input_is_explicit() {
        let table = format_fold_table(&[]);
        assert!(table.contains("No walk-forward folds"));
        assert!(table.contains("No profit claim"));
    }

    #[test]
    fn non_finite_values_render_as_not_available() {
        let mut rows = sample_rows();
        rows[0].oos_return_pct = f64::NAN;
        rows[0].max_drawdown_pct = f64::INFINITY;
        let table = format_fold_table(&rows);
        assert!(table.contains(NOT_AVAILABLE));
        assert!(!table.contains("NaN"));
        assert_eq!(format_pct(f64::NEG_INFINITY), NOT_AVAILABLE);
    }

    #[test]
    fn pct_formatting_signs_and_normalises_zero() {
        assert_eq!(format_pct(1.5), "+1.50%");
        assert_eq!(format_pct(-0.001), "+0.00%");
        assert_eq!(format_pct(0.0), "+0.00%");
    }

    #[test]
    fn labels_are_sanitised_and_capped() {
        assert_eq!(sanitise_label("a\nb|c"), "a b c");
        assert_eq!(sanitise_label("   "), "-");
        assert_eq!(sanitise_label(&"x".repeat(64)).chars().count(), MAX_LABEL_CHARS);
    }

    #[test]
    fn summary_compounds_oos_and_buy_hold() {
        let summary = format_summary(&sample_rows());
        // OOS: 0.975 * 1.005 - 1 = -2.0125% -> -2.01%.
        assert!(summary.contains("OOS compounded: -2.01%"), "{summary}");
        // B&H: 0.9625 * 0.9875 - 1 = -4.953125% -> -4.95%.
        assert!(summary.contains("B&H compounded: -4.95%"), "{summary}");
        assert!(summary.contains("Trades: 9"));
        assert!(summary.contains("Folds beating B&H: 2/2"));
    }

    #[test]
    fn compound_pct_skips_non_finite_and_handles_empty() {
        let compounded = compound_pct([10.0, f64::NAN, -10.0]).expect("finite values");
        assert!((compounded - (-1.0)).abs() < 1e-9);
        assert_eq!(compound_pct([]), None);
        assert_eq!(compound_pct([f64::INFINITY]), None);
    }

    #[test]
    fn long_labels_widen_columns_without_breaking_alignment() {
        let rows = vec![FoldRow::new(
            10,
            "train-window-with-a-longer-label",
            "test",
            21,
            100,
            12.345,
            -18.0,
            -24.0,
            42,
            -9.99,
        )];
        let table = format_fold_table(&rows);
        let lines: Vec<&str> = table.lines().take(3).collect();
        assert!(lines
            .iter()
            .all(|line| line.chars().count() == lines[0].chars().count()));
        assert!(lines[2].contains("train-window-with-a-longer-label"));
        assert!(lines[2].contains("+12.35%") || lines[2].contains("+12.34%"));
    }
}
