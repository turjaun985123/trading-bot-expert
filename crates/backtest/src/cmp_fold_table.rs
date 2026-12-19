//! Per-fold comparison table formatting (plain text and CSV).
//!
//! Step 5 compares MA crossover, RSI mean-reversion, RSI plus a regime
//! filter, and buy-and-hold over the same walk-forward folds (train 30d
//! / test 7d / step 7d, parameters selected on train only). This module
//! only formats one already-computed row per fold — net test-window
//! return fraction (after fees and slippage) and closed-trade count
//! per contender — as an aligned text table and as CSV. It computes no
//! signals and places no orders. A missing cell (`None`) renders as
//! `n/a` / empty CSV field and blocks that column's compounded footer
//! instead of counting as flat. Nothing here claims profitability.

/// The four contenders compared in every fold row, in column order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoldStrategyKind {
    MaCrossover,
    RsiMeanReversion,
    RsiRegime,
    BuyAndHold,
}

impl FoldStrategyKind {
    /// All contenders in fixed column order; also the tie-break order.
    pub const ALL: [FoldStrategyKind; 4] = [
        FoldStrategyKind::MaCrossover,
        FoldStrategyKind::RsiMeanReversion,
        FoldStrategyKind::RsiRegime,
        FoldStrategyKind::BuyAndHold,
    ];

    /// Short label used in the text table and the CSV `best` field.
    pub fn label(self) -> &'static str {
        match self {
            FoldStrategyKind::MaCrossover => "ma",
            FoldStrategyKind::RsiMeanReversion => "rsi",
            FoldStrategyKind::RsiRegime => "rsi+regime",
            FoldStrategyKind::BuyAndHold => "buy_hold",
        }
    }

    fn index(self) -> usize {
        match self {
            FoldStrategyKind::MaCrossover => 0,
            FoldStrategyKind::RsiMeanReversion => 1,
            FoldStrategyKind::RsiRegime => 2,
            FoldStrategyKind::BuyAndHold => 3,
        }
    }
}

/// One contender's outcome inside one fold: `net_return` is a fraction
/// (`0.02` = +2%) net of caller-applied costs, or `None` if not run;
/// `trades` counts closed trades in the test window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldStrategyCell {
    pub net_return: Option<f64>,
    pub trades: u32,
}

impl FoldStrategyCell {
    /// A present result with the given net return fraction and trades.
    pub fn new(net_return: f64, trades: u32) -> Self {
        Self {
            net_return: Some(net_return),
            trades,
        }
    }

    /// A flat, tradeless fold: exactly 0% with no trades.
    pub fn flat() -> Self {
        Self::new(0.0, 0)
    }

    /// No result for this contender in this fold.
    pub fn missing() -> Self {
        Self {
            net_return: None,
            trades: 0,
        }
    }

    /// The return if present and finite; non-finite counts as missing.
    pub fn usable_return(&self) -> Option<f64> {
        self.net_return.filter(|value| value.is_finite())
    }
}

/// One fold's comparison row. `test_start`/`test_end` are caller
/// labels (typically ISO dates), verbatim in text, escaped in CSV.
#[derive(Debug, Clone, PartialEq)]
pub struct FoldComparisonRow {
    pub fold_index: usize,
    pub test_start: String,
    pub test_end: String,
    cells: [FoldStrategyCell; 4],
}

impl FoldComparisonRow {
    /// Builds a row; cells are in [`FoldStrategyKind::ALL`] order.
    pub fn new(
        fold_index: usize,
        test_start: impl Into<String>,
        test_end: impl Into<String>,
        cells: [FoldStrategyCell; 4],
    ) -> Self {
        Self {
            fold_index,
            test_start: test_start.into(),
            test_end: test_end.into(),
            cells,
        }
    }

    /// The cell for one contender.
    pub fn cell(&self, kind: FoldStrategyKind) -> FoldStrategyCell {
        self.cells[kind.index()]
    }

    /// Contender with the highest usable net return this fold. Ties go
    /// to the earliest column (so MA/RSI win exact ties vs buy-and-hold);
    /// `None` when every cell is missing or non-finite.
    pub fn best(&self) -> Option<FoldStrategyKind> {
        let mut best: Option<(FoldStrategyKind, f64)> = None;
        for kind in FoldStrategyKind::ALL {
            if let Some(value) = self.cell(kind).usable_return() {
                if best.is_none_or(|(_, current)| value > current) {
                    best = Some((kind, value));
                }
            }
        }
        best.map(|(kind, _)| kind)
    }
}

/// Signed percent with two decimals, e.g. `+1.23%`. Missing or
/// non-finite renders `n/a`; tiny negatives print `+0.00%`.
pub fn format_return_pct(net_return: Option<f64>) -> String {
    match net_return.filter(|value| value.is_finite()) {
        None => "n/a".to_string(),
        Some(value) => {
            let text = format!("{:+.2}%", value * 100.0);
            if text == "-0.00%" {
                "+0.00%".to_string()
            } else {
                text
            }
        }
    }
}

/// Bare percent number with four decimals for CSV, e.g. `1.2300`;
/// missing or non-finite renders as an empty field.
pub fn format_return_pct_csv(net_return: Option<f64>) -> String {
    match net_return.filter(|value| value.is_finite()) {
        None => String::new(),
        Some(value) => {
            let text = format!("{:.4}", value * 100.0);
            if text == "-0.0000" {
                "0.0000".to_string()
            } else {
                text
            }
        }
    }
}

/// Escapes one CSV field per RFC 4180 (quote when it contains a
/// comma, quote, or line break; double inner quotes).
pub fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// CSV header line (no trailing newline); return columns are percent
/// numbers (see [`format_return_pct_csv`]), not fractions.
pub fn csv_header() -> &'static str {
    "fold,test_start,test_end,ma_return_pct,ma_trades,rsi_return_pct,rsi_trades,\
     rsi_regime_return_pct,rsi_regime_trades,buy_hold_return_pct,buy_hold_trades,best"
}

/// One CSV line for a row (no trailing newline); `best` is the
/// winner's label or empty when no cell is usable.
pub fn csv_row(row: &FoldComparisonRow) -> String {
    let mut fields = vec![
        row.fold_index.to_string(),
        csv_escape(&row.test_start),
        csv_escape(&row.test_end),
    ];
    for kind in FoldStrategyKind::ALL {
        let cell = row.cell(kind);
        fields.push(format_return_pct_csv(cell.net_return));
        fields.push(cell.trades.to_string());
    }
    fields.push(
        row.best()
            .map_or_else(String::new, |k| k.label().to_string()),
    );
    fields.join(",")
}

/// Full CSV document: header plus one `\n`-terminated line per row.
pub fn csv_table(rows: &[FoldComparisonRow]) -> String {
    let mut out = String::from(csv_header());
    out.push('\n');
    for row in rows {
        out.push_str(&csv_row(row));
        out.push('\n');
    }
    out
}

/// Compounded return of one contender across all rows,
/// `prod(1 + r) - 1`. `None` for an empty slice or any missing,
/// non-finite, below-`-1.0`, or overflowing cell: gaps fail closed
/// rather than being skipped, which would flatter the result.
pub fn compounded_return(rows: &[FoldComparisonRow], kind: FoldStrategyKind) -> Option<f64> {
    if rows.is_empty() {
        return None;
    }
    let mut multiplier = 1.0_f64;
    for row in rows {
        let value = row.cell(kind).usable_return()?;
        if value < -1.0 {
            return None;
        }
        multiplier *= 1.0 + value;
        if !multiplier.is_finite() {
            return None;
        }
    }
    Some(multiplier - 1.0)
}

const TEXT_HEADERS: [&str; 8] = [
    "fold",
    "test_start",
    "test_end",
    "ma",
    "rsi",
    "rsi+regime",
    "buy_hold",
    "best",
];

const TEXT_RIGHT: [bool; 8] = [true, false, false, true, true, true, true, false];

/// Printable fields of one data row; returns carry the trade count,
/// e.g. `+1.23% (4)`, missing cells print bare `n/a`.
fn text_fields(row: &FoldComparisonRow) -> [String; 8] {
    let mut fields: [String; 8] = Default::default();
    fields[0] = row.fold_index.to_string();
    fields[1] = row.test_start.clone();
    fields[2] = row.test_end.clone();
    for kind in FoldStrategyKind::ALL {
        let cell = row.cell(kind);
        fields[3 + kind.index()] = match cell.usable_return() {
            Some(value) => format!("{} ({})", format_return_pct(Some(value)), cell.trades),
            None => "n/a".to_string(),
        };
    }
    fields[7] = row
        .best()
        .map_or_else(|| "-".to_string(), |k| k.label().to_string());
    fields
}

/// Footer fields: compounded return per contender, first start to
/// last end.
fn footer_fields(rows: &[FoldComparisonRow]) -> [String; 8] {
    let mut fields: [String; 8] = Default::default();
    fields[0] = "all".to_string();
    if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
        fields[1] = first.test_start.clone();
        fields[2] = last.test_end.clone();
    }
    let mut best: Option<(FoldStrategyKind, f64)> = None;
    for kind in FoldStrategyKind::ALL {
        let compounded = compounded_return(rows, kind);
        fields[3 + kind.index()] = format_return_pct(compounded);
        if let Some(value) = compounded {
            if best.is_none_or(|(_, current)| value > current) {
                best = Some((kind, value));
            }
        }
    }
    fields[7] = best.map_or_else(|| "-".to_string(), |(k, _)| k.label().to_string());
    fields
}

fn render_line(fields: &[String; 8], widths: &[usize; 8]) -> String {
    let parts: Vec<String> = fields
        .iter()
        .zip(widths.iter())
        .zip(TEXT_RIGHT.iter())
        .map(|((field, width), right)| {
            if *right {
                format!("{field:>width$}")
            } else {
                format!("{field:<width$}")
            }
        })
        .collect();
    parts.join(" | ").trim_end().to_string()
}

/// Renders the aligned text table: header, separator, one line per
/// row, and (if any rows) an `all` footer of compounded returns.
/// Every line ends with `\n`; widths grow to fit the widest field.
pub fn text_table(rows: &[FoldComparisonRow]) -> String {
    let header: [String; 8] = TEXT_HEADERS.map(str::to_string);
    let data: Vec<[String; 8]> = rows.iter().map(text_fields).collect();
    let footer = (!rows.is_empty()).then(|| footer_fields(rows));
    let mut widths = TEXT_HEADERS.map(str::len);
    for line in data.iter().chain(footer.iter()) {
        for (slot, field) in widths.iter_mut().zip(line.iter()) {
            *slot = (*slot).max(field.len());
        }
    }
    let separator = widths
        .iter()
        .map(|width| "-".repeat(*width))
        .collect::<Vec<_>>()
        .join("-+-");

    let mut out = String::new();
    out.push_str(&render_line(&header, &widths));
    out.push('\n');
    out.push_str(&separator);
    out.push('\n');
    for line in &data {
        out.push_str(&render_line(line, &widths));
        out.push('\n');
    }
    if let Some(line) = &footer {
        out.push_str(&separator);
        out.push('\n');
        out.push_str(&render_line(line, &widths));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(net_return: f64, trades: u32) -> FoldStrategyCell {
        FoldStrategyCell::new(net_return, trades)
    }

    fn sample_row() -> FoldComparisonRow {
        FoldComparisonRow::new(
            0,
            "2026-01-01",
            "2026-01-08",
            [
                c(0.0123, 4),
                c(-0.0045, 2),
                FoldStrategyCell::flat(),
                c(0.02, 1),
            ],
        )
    }

    fn second_row() -> FoldComparisonRow {
        FoldComparisonRow::new(
            1,
            "2026-01-08",
            "2026-01-15",
            [
                FoldStrategyCell::missing(),
                c(0.03, 5),
                c(-0.02, 1),
                c(-0.01, 1),
            ],
        )
    }

    #[test]
    fn pct_formatting_signs_and_missing() {
        assert_eq!(format_return_pct(Some(0.0123)), "+1.23%");
        assert_eq!(format_return_pct(Some(-0.0045)), "-0.45%");
        assert_eq!(format_return_pct(Some(0.0)), "+0.00%");
        assert_eq!(format_return_pct(Some(-0.000_01)), "+0.00%");
        assert_eq!(format_return_pct(None), "n/a");
        assert_eq!(format_return_pct(Some(f64::NAN)), "n/a");
        assert_eq!(format_return_pct(Some(f64::INFINITY)), "n/a");
    }

    #[test]
    fn csv_pct_is_bare_number_or_empty() {
        assert_eq!(format_return_pct_csv(Some(0.012_345)), "1.2345");
        assert_eq!(format_return_pct_csv(Some(-0.0045)), "-0.4500");
        assert_eq!(format_return_pct_csv(Some(-0.000_000_1)), "0.0000");
        assert_eq!(format_return_pct_csv(None), "");
        assert_eq!(format_return_pct_csv(Some(f64::NAN)), "");
    }

    #[test]
    fn csv_escape_quotes_only_when_needed() {
        assert_eq!(csv_escape("2026-01-01"), "2026-01-01");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_escape("a\nb"), "\"a\nb\"");
    }

    #[test]
    fn csv_row_and_table_shape() {
        let row = sample_row();
        assert_eq!(
            csv_row(&row),
            "0,2026-01-01,2026-01-08,1.2300,4,-0.4500,2,0.0000,0,2.0000,1,buy_hold"
        );
        let table = csv_table(&[row]);
        assert!(table.starts_with(csv_header()));
        assert!(table.ends_with('\n'));
        assert_eq!(table.lines().count(), 2);
        assert_eq!(csv_table(&[]).lines().count(), 1);
    }

    #[test]
    fn best_picks_max_with_column_order_ties() {
        assert_eq!(sample_row().best(), Some(FoldStrategyKind::BuyAndHold));
        let tied = FoldComparisonRow::new(
            1,
            "a",
            "b",
            [
                c(0.01, 1),
                c(0.01, 1),
                FoldStrategyCell::missing(),
                c(0.01, 1),
            ],
        );
        assert_eq!(tied.best(), Some(FoldStrategyKind::MaCrossover));
        let empty = FoldComparisonRow::new(2, "a", "b", [FoldStrategyCell::missing(); 4]);
        assert_eq!(empty.best(), None);
    }

    #[test]
    fn compounded_fails_closed_on_gaps() {
        let rows = vec![sample_row(), second_row()];
        // MA is missing in fold 1, so its compounding is blocked.
        assert_eq!(
            compounded_return(&rows, FoldStrategyKind::MaCrossover),
            None
        );
        let bh = compounded_return(&rows, FoldStrategyKind::BuyAndHold).unwrap();
        assert!((bh - (1.02 * 0.99 - 1.0)).abs() < 1e-12);
        assert_eq!(compounded_return(&[], FoldStrategyKind::MaCrossover), None);
    }

    #[test]
    fn text_table_aligns_and_footers() {
        let table = text_table(&[sample_row(), second_row()]);
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines.len(), 6);
        assert!(lines[0].contains("rsi+regime"));
        assert!(lines[1].starts_with("----"));
        assert!(lines[2].contains("+1.23% (4)"));
        assert!(lines[2].contains("buy_hold"));
        assert!(lines[3].contains("n/a"));
        assert!(lines[5].contains("all"));
        // MA footer is n/a (missing fold); buy-and-hold: 1.02*0.99-1.
        assert!(lines[5].contains("n/a"));
        assert!(lines[5].contains("+0.98%"));
        let pipe_at = |line: &str| line.find('|').unwrap();
        assert!(lines
            .iter()
            .filter(|line| line.contains('|'))
            .all(|line| pipe_at(line) == pipe_at(lines[0])));
    }

    #[test]
    fn text_table_empty_is_header_only() {
        let table = text_table(&[]);
        assert_eq!(table.lines().count(), 2);
        assert!(table.contains("fold"));
    }
}
