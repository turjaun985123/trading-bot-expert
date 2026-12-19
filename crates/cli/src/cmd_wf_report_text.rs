//! Plain-text walk-forward backtest report rendering.
//!
//! Step 4 evaluates an MA crossover on recorded BTCUSDT 15m candles with
//! rolling folds: parameters are selected on each training window only, then
//! measured once on the following out-of-sample (OOS) test window. This
//! module only renders already-computed fold rows; it performs no I/O, places
//! no orders, and makes no claim about future returns. Negative OOS results
//! are reported exactly as measured, next to buy-and-hold on the same windows.

/// Default symbol for the Step 4 recorded-data gate.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";
/// Default timeframe label for the Step 4 recorded-data gate.
pub const DEFAULT_TIMEFRAME: &str = "15m";
/// Default training window length in days.
pub const DEFAULT_TRAIN_DAYS: usize = 30;
/// Default out-of-sample test window length in days.
pub const DEFAULT_TEST_DAYS: usize = 7;
/// Default fold step in days.
pub const DEFAULT_STEP_DAYS: usize = 7;
/// Default fee per side, in basis points.
pub const DEFAULT_FEE_BPS: f64 = 10.0;
/// Default slippage per side, in basis points.
pub const DEFAULT_SLIPPAGE_BPS: f64 = 5.0;
/// Placeholder rendered for missing or non-finite numbers.
pub const NOT_AVAILABLE: &str = "n/a";

/// One walk-forward fold: parameters chosen on train, measured on test.
/// Returns are percentages (e.g. `-2.5` = -2.5%), net of per-side costs.
/// Date labels are caller-formatted and sanitised before rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct WfFoldRow {
    /// Zero-based fold position.
    pub fold: usize,
    /// First day of the training window, as a display label.
    pub train_start: String,
    /// First day of the out-of-sample test window, as a display label.
    pub test_start: String,
    /// Fast moving-average period selected on the training window.
    pub fast: usize,
    /// Slow moving-average period selected on the training window.
    pub slow: usize,
    /// Net return on the training window, in percent.
    pub train_return_pct: f64,
    /// Net out-of-sample return on the test window, in percent.
    pub oos_return_pct: f64,
    /// Buy-and-hold return over the same test window, in percent.
    pub buy_hold_pct: f64,
    /// Completed round-trip trades in the test window.
    pub trades: usize,
    /// Worst peak-to-trough drawdown in the test window, in percent.
    pub max_drawdown_pct: f64,
}

impl WfFoldRow {
    /// OOS minus buy-and-hold, in percentage points, when both finite.
    pub fn excess_pct(&self) -> Option<f64> {
        let excess = self.oos_return_pct - self.buy_hold_pct;
        excess.is_finite().then_some(excess)
    }
}

/// Display and methodology settings shown in the report header.
#[derive(Debug, Clone, PartialEq)]
pub struct WfReportConfig {
    /// Symbol label, e.g. `BTCUSDT`.
    pub symbol: String,
    /// Timeframe label, e.g. `15m`.
    pub timeframe: String,
    /// Training window length in days.
    pub train_days: usize,
    /// Out-of-sample test window length in days.
    pub test_days: usize,
    /// Fold step in days.
    pub step_days: usize,
    /// Fee charged per side, in basis points.
    pub fee_bps: f64,
    /// Slippage charged per side, in basis points.
    pub slippage_bps: f64,
}

impl Default for WfReportConfig {
    fn default() -> Self {
        Self {
            symbol: DEFAULT_SYMBOL.to_string(),
            timeframe: DEFAULT_TIMEFRAME.to_string(),
            train_days: DEFAULT_TRAIN_DAYS,
            test_days: DEFAULT_TEST_DAYS,
            step_days: DEFAULT_STEP_DAYS,
            fee_bps: DEFAULT_FEE_BPS,
            slippage_bps: DEFAULT_SLIPPAGE_BPS,
        }
    }
}

impl WfReportConfig {
    /// Total cost charged per side (fee + slippage), in basis points.
    pub fn cost_per_side_bps(&self) -> f64 {
        self.fee_bps + self.slippage_bps
    }
}

/// Aggregate out-of-sample results across all folds.
#[derive(Debug, Clone, PartialEq)]
pub struct WfSummary {
    /// Number of folds summarised.
    pub folds: usize,
    /// Folds whose OOS return was strictly positive.
    pub positive_folds: usize,
    /// Total completed trades across test windows.
    pub total_trades: usize,
    /// Compounded OOS return in percent, when all folds are valid.
    pub compounded_oos_pct: Option<f64>,
    /// Compounded buy-and-hold return over the same test windows.
    pub compounded_buy_hold_pct: Option<f64>,
    /// Worst single-fold OOS return in percent, if any fold is finite.
    pub worst_fold_pct: Option<f64>,
    /// Worst single-fold drawdown in percent, if any fold is finite.
    pub worst_drawdown_pct: Option<f64>,
}

/// Compounds percentage returns: `prod(1 + r/100) - 1`, in percent.
/// `None` for empty input, non-finite returns, or any return <= -100%.
pub fn compound_pct(returns_pct: &[f64]) -> Option<f64> {
    if returns_pct.is_empty() {
        return None;
    }
    let mut growth = 1.0_f64;
    for value in returns_pct {
        if !value.is_finite() || *value <= -100.0 {
            return None;
        }
        growth *= 1.0 + value / 100.0;
    }
    let compounded = (growth - 1.0) * 100.0;
    compounded.is_finite().then_some(compounded)
}

/// Minimum of the finite values, if any.
fn worst(values: impl Iterator<Item = f64>) -> Option<f64> {
    values.filter(|v| v.is_finite()).reduce(f64::min)
}

/// Summarises fold rows in order.
pub fn summarize(rows: &[WfFoldRow]) -> WfSummary {
    let oos: Vec<f64> = rows.iter().map(|row| row.oos_return_pct).collect();
    let hold: Vec<f64> = rows.iter().map(|row| row.buy_hold_pct).collect();
    WfSummary {
        folds: rows.len(),
        positive_folds: rows
            .iter()
            .filter(|row| row.oos_return_pct.is_finite() && row.oos_return_pct > 0.0)
            .count(),
        total_trades: rows.iter().fold(0usize, |a, r| a.saturating_add(r.trades)),
        compounded_oos_pct: compound_pct(&oos),
        compounded_buy_hold_pct: compound_pct(&hold),
        worst_fold_pct: worst(rows.iter().map(|r| r.oos_return_pct)),
        worst_drawdown_pct: worst(rows.iter().map(|r| r.max_drawdown_pct)),
    }
}

/// Formats a percentage signed, two decimals; non-finite is `n/a`.
pub fn format_pct(value: f64) -> String {
    if !value.is_finite() {
        return NOT_AVAILABLE.to_string();
    }
    let value = if value == 0.0 { 0.0 } else { value };
    format!("{value:+.2}%")
}

/// Like [`format_pct`] for an optional value; `None` is [`NOT_AVAILABLE`].
pub fn format_optional_pct(value: Option<f64>) -> String {
    value.map_or_else(|| NOT_AVAILABLE.to_string(), format_pct)
}

/// Cleans a label for single-line display; empty yields `fallback`.
pub fn sanitize_label(input: &str, fallback: &str) -> String {
    let cleaned: String = input.chars().filter(|ch| !ch.is_control()).collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        fallback.to_string()
    } else {
        collapsed
    }
}

/// Renders the full walk-forward report, ending with a trailing newline.
/// Header states the methodology; footer states the limits plainly:
/// recorded-data measurement only, no orders, no prediction of returns.
pub fn render_wf_report(rows: &[WfFoldRow], config: &WfReportConfig) -> String {
    let symbol = sanitize_label(&config.symbol, "UNKNOWN");
    let timeframe = sanitize_label(&config.timeframe, "?");
    let summary = summarize(rows);

    let mut out = String::new();
    out.push_str(&format!(
        "{symbol} {timeframe} walk-forward report (recorded data)\n"
    ));
    out.push_str(&format!(
        "Method: train {}d / test {}d / step {}d; MA pair selected on train only; \
         closed-bar signal, next-open fill; long-only.\n",
        config.train_days, config.test_days, config.step_days
    ));
    out.push_str(&format!(
        "Costs: fee {:.1} bps + slippage {:.1} bps = {:.1} bps per side.\n",
        config.fee_bps,
        config.slippage_bps,
        config.cost_per_side_bps()
    ));

    if rows.is_empty() {
        out.push_str("(no folds: not enough recorded candles for one train+test window)\n");
    } else {
        out.push_str(
            "Fold | Train from | Test from  | MA     | Train    | OOS      | \
             Buy-hold | Excess   | Trades | Max DD\n",
        );
        for row in rows {
            let pair = if row.fast > 0 && row.fast < row.slow {
                format!("{}/{}", row.fast, row.slow)
            } else {
                format!("{}/{}!", row.fast, row.slow)
            };
            out.push_str(&format!(
                "{:>4} | {:<10} | {:<10} | {:<6} | {:>8} | {:>8} | {:>8} | {:>8} | {:>6} | {:>7}\n",
                row.fold,
                sanitize_label(&row.train_start, "?"),
                sanitize_label(&row.test_start, "?"),
                pair,
                format_pct(row.train_return_pct),
                format_pct(row.oos_return_pct),
                format_pct(row.buy_hold_pct),
                format_optional_pct(row.excess_pct()),
                row.trades,
                format_pct(row.max_drawdown_pct),
            ));
        }
    }

    out.push_str(&format!(
        "Summary: {} folds | positive {} | trades {} | compounded OOS {} | \
         compounded buy-hold {} | worst fold {} | worst drawdown {}\n",
        summary.folds,
        summary.positive_folds,
        summary.total_trades,
        format_optional_pct(summary.compounded_oos_pct),
        format_optional_pct(summary.compounded_buy_hold_pct),
        format_optional_pct(summary.worst_fold_pct),
        format_optional_pct(summary.worst_drawdown_pct),
    ));
    out.push_str(
        "Limits: recorded history only; no orders placed; \
                  out-of-sample results do not predict future returns.\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(fold: usize, fast: usize, slow: usize, oos: f64, hold: f64) -> WfFoldRow {
        WfFoldRow {
            fold,
            train_start: "2026-09-01".to_string(),
            test_start: "2026-10-01".to_string(),
            fast,
            slow,
            train_return_pct: 3.25,
            oos_return_pct: oos,
            buy_hold_pct: hold,
            trades: 4,
            max_drawdown_pct: -5.5,
        }
    }

    #[test]
    fn default_config_matches_step4_gate() {
        let config = WfReportConfig::default();
        assert_eq!(
            (config.symbol.as_str(), config.timeframe.as_str()),
            ("BTCUSDT", "15m")
        );
        assert_eq!(
            (config.train_days, config.test_days, config.step_days),
            (30, 7, 7)
        );
        assert!((config.cost_per_side_bps() - 15.0).abs() < 1e-9);
    }

    #[test]
    fn report_has_method_costs_rows_and_limits() {
        let rows = vec![row(0, 9, 21, -2.5, -4.0), row(1, 5, 30, 1.0, -1.0)];
        let text = render_wf_report(&rows, &WfReportConfig::default());
        assert!(text.starts_with("BTCUSDT 15m walk-forward report (recorded data)\n"));
        for needle in [
            "train 30d / test 7d / step 7d",
            "selected on train only",
            "closed-bar signal, next-open fill; long-only",
            "= 15.0 bps per side",
            "9/21",
            "-2.50%",
            "+1.50%",
        ] {
            assert!(text.contains(needle), "missing {needle}");
        }
        assert!(text.contains("Summary: 2 folds | positive 1 | trades 8"));
        assert!(text.contains("do not predict future returns"));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn compounding_is_multiplicative_not_additive() {
        let compounded = compound_pct(&[-10.0, -10.0]).expect("valid returns");
        assert!((compounded - (-19.0)).abs() < 1e-9);
        assert!(compound_pct(&[]).is_none());
        assert!(compound_pct(&[f64::NAN]).is_none());
        assert!(compound_pct(&[-100.0]).is_none());
    }

    #[test]
    fn summary_counts_and_worst_values() {
        let rows = vec![row(0, 9, 21, -2.5, -4.0), row(1, 12, 50, 1.0, -1.0)];
        let summary = summarize(&rows);
        assert_eq!(
            (summary.folds, summary.positive_folds, summary.total_trades),
            (2, 1, 8)
        );
        let oos = summary.compounded_oos_pct.expect("oos present");
        assert!((oos - (-1.525)).abs() < 1e-9);
        assert!((summary.worst_fold_pct.expect("worst") + 2.5).abs() < 1e-9);
        assert!((summary.worst_drawdown_pct.expect("dd") + 5.5).abs() < 1e-9);
    }

    #[test]
    fn empty_input_is_explicit_not_blank() {
        let text = render_wf_report(&[], &WfReportConfig::default());
        assert!(text.contains("(no folds:"));
        assert!(text.contains("Summary: 0 folds | positive 0 | trades 0"));
        assert!(text.contains("compounded OOS n/a"));
    }

    #[test]
    fn invalid_pair_and_non_finite_values_are_flagged() {
        let bad = row(0, 21, 9, f64::NAN, 1.0);
        assert!(bad.excess_pct().is_none());
        let text = render_wf_report(&[bad], &WfReportConfig::default());
        assert!(text.contains("21/9!"));
        assert!(text.contains("n/a"));
        assert_eq!(format_pct(-0.0), "+0.00%");
        assert_eq!(format_pct(f64::INFINITY), "n/a");
    }

    #[test]
    fn labels_are_sanitised_against_newlines() {
        assert_eq!(sanitize_label("2026-09-01\nx", "?"), "2026-09-01x");
        assert_eq!(sanitize_label("  ", "?"), "?");
        let mut rows = vec![row(0, 9, 21, 0.5, 0.25)];
        rows[0].test_start = "2026-10-01\ninjected".to_string();
        let text = render_wf_report(&rows, &WfReportConfig::default());
        assert!(!text.contains("\ninjected"));
    }
}
