//! Strategy-comparison report export model: text and CSV payloads.
//!
//! Builds the exact payload a GUI "export report" action would save or
//! copy for the Step 5 comparison (MA crossover, RSI mean-reversion,
//! RSI plus a regime filter, buy-and-hold benchmark), measured
//! out-of-sample (OOS) by walk-forward: parameters selected on each
//! train window only, long-only, closed-bar signal, next-open fill,
//! after the stated fees and slippage. A strategy passes only when its
//! compounded OOS return is positive after costs; negative results are
//! exported as negative, and buy-and-hold is a benchmark, never a pass.
//! Formatting only: no I/O, no clock, no orders, no profitability
//! claimed. `_pct` fields are percent units; non-finite values render
//! `n/a` in text and as an empty CSV field. Rows keep caller order.

/// Honesty footnote appended to every exported report.
pub const CMP_EXPORT_FOOTNOTE: &str = "Out-of-sample walk-forward only: parameters are \
    selected on each train window and measured on the next test window, after the stated \
    fees and slippage. A strategy passes only if its compounded OOS return is positive \
    after costs; buy-and-hold is a benchmark, not a strategy. Past simulated results do \
    not predict future returns.";

/// Export format for a comparison report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpExportFormat {
    /// Human-readable plain text.
    Text,
    /// RFC 4180 CSV with CRLF line endings.
    Csv,
}

impl CmpExportFormat {
    /// File extension without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Text => "txt",
            Self::Csv => "csv",
        }
    }

    /// MIME type for the payload.
    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Text => "text/plain; charset=utf-8",
            Self::Csv => "text/csv; charset=utf-8",
        }
    }
}

/// Pass-gate verdict exported for one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpExportVerdict {
    /// Compounded OOS return is positive after costs.
    Pass,
    /// Compounded OOS return is zero or negative after costs.
    Fail,
    /// No usable OOS measurement (no folds or non-finite return).
    Unknown,
    /// Buy-and-hold reference row; the gate does not apply.
    Benchmark,
}

impl CmpExportVerdict {
    /// Stable machine-readable token used in both formats.
    pub fn token(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Unknown => "UNKNOWN",
            Self::Benchmark => "BENCHMARK",
        }
    }
}

/// Report-level metadata supplied by the caller.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpExportMeta {
    /// Report title, e.g. "Strategy comparison".
    pub title: String,
    /// Market symbol, e.g. "BTCUSDT".
    pub symbol: String,
    /// Bar interval label, e.g. "15m".
    pub interval: String,
    /// Dataset range label, e.g. "2025-12-01..2026-11-30".
    pub dataset_range: String,
    /// Caller-supplied generation timestamp label; may be empty.
    pub generated_at: String,
    /// Fee charged per side, in basis points.
    pub fee_bps: f64,
    /// Slippage charged per side, in basis points.
    pub slippage_bps: f64,
}

/// One compared approach, as exported.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpExportRow {
    /// Strategy display name, e.g. "RSI + regime".
    pub strategy: String,
    /// Selected-parameter summary, e.g. "rsi7 buy<30 exit>=60".
    pub params: String,
    /// Whether this row is the buy-and-hold benchmark.
    pub is_benchmark: bool,
    /// Number of walk-forward test folds measured.
    pub folds: u32,
    /// Number of completed trades across all folds.
    pub trades: u32,
    /// Compounded OOS return after costs, in percent units.
    pub oos_return_pct: f64,
    /// Worst peak-to-trough OOS drawdown, in percent units (<= 0).
    pub max_drawdown_pct: f64,
    /// Share of winning trades, in percent units.
    pub win_rate_pct: f64,
}

impl CmpExportRow {
    /// Pass-gate verdict for this row.
    pub fn verdict(&self) -> CmpExportVerdict {
        if self.is_benchmark {
            return CmpExportVerdict::Benchmark;
        }
        if self.folds == 0 || !self.oos_return_pct.is_finite() {
            return CmpExportVerdict::Unknown;
        }
        if self.oos_return_pct > 0.0 {
            CmpExportVerdict::Pass
        } else {
            CmpExportVerdict::Fail
        }
    }
}

/// A finished export payload, ready to save or copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmpExportPayload {
    /// Format the payload was built in.
    pub format: CmpExportFormat,
    /// Suggested file name, including extension.
    pub filename: String,
    /// MIME type matching `format`.
    pub mime_type: &'static str,
    /// Exact payload contents.
    pub contents: String,
}

impl CmpExportPayload {
    /// Payload size in bytes (UTF-8).
    pub fn byte_len(&self) -> usize {
        self.contents.len()
    }
}

/// Signed percent with two decimals, or `n/a` when non-finite.
pub fn fmt_signed_pct(value_pct: f64) -> String {
    if value_pct.is_finite() {
        format!("{value_pct:+.2}%")
    } else {
        "n/a".to_string()
    }
}

/// Plain number with two decimals for CSV, empty when non-finite.
fn fmt_csv_number(value: f64) -> String {
    if value.is_finite() {
        format!("{value:.2}")
    } else {
        String::new()
    }
}

/// Escape one CSV text field (RFC 4180 quoting plus a spreadsheet
/// formula-injection guard for fields starting with `=`, `+`, `-`,
/// `@`, tab, or carriage return).
pub fn csv_escape(field: &str) -> String {
    let guarded = if field.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{field}")
    } else {
        field.to_string()
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

/// Lowercase ASCII slug for file names; empty when nothing survives.
pub fn slugify(text: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = true;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    slug.trim_end_matches('-').to_string()
}

/// Suggested file name for an export, derived from symbol and title.
pub fn export_filename(meta: &CmpExportMeta, format: CmpExportFormat) -> String {
    let symbol = slugify(&meta.symbol);
    let title = slugify(&meta.title);
    let stem = match (symbol.is_empty(), title.is_empty()) {
        (false, false) => format!("{symbol}-{title}"),
        (false, true) => symbol,
        (true, false) => title,
        (true, true) => "strategy-comparison".to_string(),
    };
    format!("{stem}.{}", format.extension())
}

fn meta_line(meta: &CmpExportMeta) -> String {
    [&meta.symbol, &meta.interval, &meta.dataset_range]
        .into_iter()
        .filter(|part| !part.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" ")
}

fn costs_line(meta: &CmpExportMeta) -> String {
    format!(
        "Costs per side: fees {:.2} bps + slippage {:.2} bps; long-only, \
         closed-bar signal, next-open fill.",
        meta.fee_bps, meta.slippage_bps
    )
}

/// Build the plain-text report.
pub fn build_text_report(meta: &CmpExportMeta, rows: &[CmpExportRow]) -> String {
    let mut out = String::new();
    out.push_str(&meta.title);
    out.push('\n');
    let scope = meta_line(meta);
    if !scope.is_empty() {
        out.push_str(&scope);
        out.push('\n');
    }
    if !meta.generated_at.is_empty() {
        out.push_str(&format!("Generated: {}\n", meta.generated_at));
    }
    out.push_str(&costs_line(meta));
    out.push_str("\n\n");

    if rows.is_empty() {
        out.push_str("No comparison rows measured.\n");
    } else {
        let name_width = rows
            .iter()
            .map(|row| row.strategy.chars().count())
            .max()
            .unwrap_or(0)
            .max("Strategy".len());
        out.push_str(&format!(
            "{:<name_width$}  {:>10}  {:>10}  {:>9}  {:>6}  {:>6}  {}\n",
            "Strategy", "OOS return", "Max DD", "Win rate", "Folds", "Trades", "Verdict"
        ));
        for row in rows {
            out.push_str(&format!(
                "{:<name_width$}  {:>10}  {:>10}  {:>9}  {:>6}  {:>6}  {}\n",
                row.strategy,
                fmt_signed_pct(row.oos_return_pct),
                fmt_signed_pct(row.max_drawdown_pct),
                fmt_signed_pct(row.win_rate_pct),
                row.folds,
                row.trades,
                row.verdict().token()
            ));
            if !row.params.is_empty() {
                out.push_str(&format!("{:<name_width$}  params: {}\n", "", row.params));
            }
        }
    }

    let passes = rows
        .iter()
        .filter(|r| r.verdict() == CmpExportVerdict::Pass)
        .count();
    let fails = rows
        .iter()
        .filter(|r| r.verdict() == CmpExportVerdict::Fail)
        .count();
    out.push_str(&format!(
        "\nPass gate (OOS return > 0 after costs): {passes} passed, {fails} failed.\n"
    ));
    out.push_str(CMP_EXPORT_FOOTNOTE);
    out.push('\n');
    out
}

/// CSV header row, in column order.
pub const CMP_EXPORT_CSV_HEADER: &str = "strategy,params,is_benchmark,folds,trades,\
    oos_return_pct,max_drawdown_pct,win_rate_pct,verdict";

/// Build the CSV report. Percent columns are plain numbers in percent
/// units; non-finite values are empty fields.
pub fn build_csv_report(meta: &CmpExportMeta, rows: &[CmpExportRow]) -> String {
    let mut out = String::new();
    out.push_str(&format!("# {}\r\n", meta.title.replace(['\r', '\n'], " ")));
    let scope = meta_line(meta);
    if !scope.is_empty() {
        out.push_str(&format!("# {}\r\n", scope.replace(['\r', '\n'], " ")));
    }
    out.push_str(&format!("# {}\r\n", costs_line(meta)));
    out.push_str(CMP_EXPORT_CSV_HEADER);
    out.push_str("\r\n");
    for row in rows {
        let fields = [
            csv_escape(&row.strategy),
            csv_escape(&row.params),
            row.is_benchmark.to_string(),
            row.folds.to_string(),
            row.trades.to_string(),
            fmt_csv_number(row.oos_return_pct),
            fmt_csv_number(row.max_drawdown_pct),
            fmt_csv_number(row.win_rate_pct),
            row.verdict().token().to_string(),
        ];
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    out
}

/// Build a finished payload in the requested format.
pub fn build_payload(
    format: CmpExportFormat,
    meta: &CmpExportMeta,
    rows: &[CmpExportRow],
) -> CmpExportPayload {
    let contents = match format {
        CmpExportFormat::Text => build_text_report(meta, rows),
        CmpExportFormat::Csv => build_csv_report(meta, rows),
    };
    CmpExportPayload {
        format,
        filename: export_filename(meta, format),
        mime_type: format.mime_type(),
        contents,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> CmpExportMeta {
        CmpExportMeta {
            title: "Strategy comparison".to_string(),
            symbol: "BTCUSDT".to_string(),
            interval: "15m".to_string(),
            dataset_range: "2025-12-01..2026-11-30".to_string(),
            generated_at: "2026-12-19".to_string(),
            fee_bps: 10.0,
            slippage_bps: 5.0,
        }
    }

    fn row(strategy: &str, oos_return_pct: f64) -> CmpExportRow {
        CmpExportRow {
            strategy: strategy.to_string(),
            params: "fast 9 slow 21".to_string(),
            is_benchmark: false,
            folds: 47,
            trades: 120,
            oos_return_pct,
            max_drawdown_pct: -8.5,
            win_rate_pct: 41.25,
        }
    }

    #[test]
    fn verdict_gate_is_positive_after_costs_only() {
        assert_eq!(row("MA crossover", 0.01).verdict(), CmpExportVerdict::Pass);
        assert_eq!(row("MA crossover", 0.0).verdict(), CmpExportVerdict::Fail);
        assert_eq!(row("MA crossover", -3.2).verdict(), CmpExportVerdict::Fail);
        let mut bench = row("Buy-and-hold", 55.0);
        bench.is_benchmark = true;
        assert_eq!(bench.verdict(), CmpExportVerdict::Benchmark);
        let mut unmeasured = row("RSI mean-reversion", 5.0);
        unmeasured.folds = 0;
        assert_eq!(unmeasured.verdict(), CmpExportVerdict::Unknown);
        assert_eq!(
            row("RSI + regime", f64::NAN).verdict(),
            CmpExportVerdict::Unknown
        );
    }

    #[test]
    fn text_report_states_scope_costs_and_negative_results() {
        let rows = vec![row("MA crossover", -3.2), row("RSI + regime", 1.5)];
        let text = build_text_report(&meta(), &rows);
        assert!(text.contains("BTCUSDT 15m 2025-12-01..2026-11-30"));
        assert!(text.contains("fees 10.00 bps + slippage 5.00 bps"));
        assert!(text.contains("-3.20%"));
        assert!(text.contains("FAIL"));
        assert!(text.contains("+1.50%"));
        assert!(text.contains("1 passed, 1 failed"));
        assert!(text.contains(CMP_EXPORT_FOOTNOTE));
    }

    #[test]
    fn text_report_handles_no_rows_and_non_finite() {
        let empty = build_text_report(&meta(), &[]);
        assert!(empty.contains("No comparison rows measured."));
        assert!(empty.contains("0 passed, 0 failed"));
        let nan = build_text_report(&meta(), &[row("RSI mean-reversion", f64::NAN)]);
        assert!(nan.contains("n/a"));
        assert!(nan.contains("UNKNOWN"));
    }

    #[test]
    fn csv_escapes_quotes_commas_newlines_and_formulas() {
        assert_eq!(csv_escape("plain"), "plain");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_escape("two\nlines"), "\"two\nlines\"");
        assert_eq!(csv_escape("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(csv_escape("-fast"), "'-fast");
    }

    #[test]
    fn csv_report_has_header_crlf_and_empty_non_finite() {
        let mut bench = row("Buy-and-hold", -12.34);
        bench.is_benchmark = true;
        bench.params = String::new();
        let rows = vec![bench, row("RSI mean-reversion", f64::INFINITY)];
        let csv = build_csv_report(&meta(), &rows);
        assert!(csv.contains(&format!("{CMP_EXPORT_CSV_HEADER}\r\n")));
        assert!(csv.contains("Buy-and-hold,,true,47,120,-12.34,-8.50,41.25,BENCHMARK\r\n"));
        assert!(
            csv.contains("RSI mean-reversion,fast 9 slow 21,false,47,120,,-8.50,41.25,UNKNOWN\r\n")
        );
        assert!(!csv.contains("inf"));
    }

    #[test]
    fn payload_carries_filename_mime_and_byte_len() {
        let rows = vec![row("MA crossover", 2.0)];
        let text = build_payload(CmpExportFormat::Text, &meta(), &rows);
        assert_eq!(text.filename, "btcusdt-strategy-comparison.txt");
        assert_eq!(text.mime_type, "text/plain; charset=utf-8");
        assert_eq!(text.byte_len(), text.contents.len());
        let csv = build_payload(CmpExportFormat::Csv, &meta(), &rows);
        assert_eq!(csv.filename, "btcusdt-strategy-comparison.csv");
        assert_eq!(slugify("BTC/USDT 15m!"), "btc-usdt-15m");
        assert_eq!(slugify("---"), "");
        let mut bare = meta();
        bare.title.clear();
        bare.symbol.clear();
        assert_eq!(
            export_filename(&bare, CmpExportFormat::Csv),
            "strategy-comparison.csv"
        );
        assert_eq!(fmt_signed_pct(1.5), "+1.50%");
        assert_eq!(fmt_signed_pct(f64::NAN), "n/a");
    }
}
