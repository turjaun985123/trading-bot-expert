//! CSV rendering of the Step 4 walk-forward backtest report.
//!
//! Protocol: 30-day train / 7-day test / 7-day step; MA pair from fast
//! `[5, 9, 12, 21]` x slow `[21, 30, 50, 100]`, `fast < slow`, selected
//! on train only, scored once out-of-sample (OOS). Closed-bar signal,
//! next-open fill (no look-ahead), long-only, fees + slippage per side
//! (default 10 + 5 = 15 bps/side); sensitivity at 0/5/10/15/20 bps/side.
//!
//! Rendering only: no backtest, network, or orders. Numbers are measured
//! history, not a forecast (coordinator check, recorded BTCUSDT 15m
//! Sep-Nov 2026, 8 folds: roughly -18% OOS compounded at 15 bps/side vs
//! roughly -24% buy-and-hold). No profit or accuracy claim is made.
//! Non-finite numbers render as empty fields; text is RFC 4180 quoted.

/// Default symbol and timeframe for the Step 4 gate.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";
pub const DEFAULT_TIMEFRAME: &str = "15m";
/// Train, test, and step window lengths in days.
pub const TRAIN_DAYS: u32 = 30;
pub const TEST_DAYS: u32 = 7;
pub const STEP_DAYS: u32 = 7;
/// Default fee and slippage per side, in basis points.
pub const DEFAULT_FEE_BPS_PER_SIDE: f64 = 10.0;
pub const DEFAULT_SLIPPAGE_BPS_PER_SIDE: f64 = 5.0;
pub const SENSITIVITY_COSTS_BPS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];
pub const PCT_DECIMALS: usize = 4;
pub const FOLD_HEADER: &str = concat!(
    "fold,train_start_ms,train_end_ms,test_start_ms,test_end_ms,fast,slow,",
    "train_return_pct,oos_return_pct,buy_hold_pct,trades,cost_bps_per_side"
);
pub const SENSITIVITY_HEADER: &str = "cost_bps_per_side,oos_compounded_pct,buy_hold_compounded_pct";

/// One fold: parameters selected on train, scored on test. Bounds are
/// Unix ms (UTC), ends exclusive; `train_return_pct` is in-sample,
/// `oos_return_pct` is net of `cost_bps_per_side`, `trades` round trips.
#[derive(Debug, Clone, PartialEq)]
pub struct WfFoldRow {
    pub fold: usize,
    pub train_start_ms: i64,
    pub train_end_ms: i64,
    pub test_start_ms: i64,
    pub test_end_ms: i64,
    pub fast: usize,
    pub slow: usize,
    pub train_return_pct: f64,
    pub oos_return_pct: f64,
    pub buy_hold_pct: f64,
    pub trades: usize,
    pub cost_bps_per_side: f64,
}

/// One sensitivity row: OOS / buy-and-hold compounded at one cost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WfSensitivityRow {
    pub cost_bps_per_side: f64,
    pub oos_compounded_pct: f64,
    pub buy_hold_compounded_pct: f64,
}

/// A complete report (`source` labels the recorded data, e.g.
/// `data/btcusdt_15m_recorded.csv`); folds chronological.
#[derive(Debug, Clone, PartialEq)]
pub struct WfCsvReport {
    pub symbol: String,
    pub timeframe: String,
    pub source: String,
    pub folds: Vec<WfFoldRow>,
    pub sensitivity: Vec<WfSensitivityRow>,
}

impl WfCsvReport {
    /// Empty report for a symbol/timeframe/source triple.
    pub fn new(symbol: &str, timeframe: &str, source: &str) -> Self {
        Self {
            symbol: symbol.to_string(),
            timeframe: timeframe.to_string(),
            source: source.to_string(),
            folds: Vec::new(),
            sensitivity: Vec::new(),
        }
    }

    /// OOS compounded across folds; `None` if any fold is invalid.
    pub fn compounded_oos_pct(&self) -> Option<f64> {
        compound_pct(self.folds.iter().map(|row| row.oos_return_pct))
    }

    /// Buy-and-hold compounded across test windows; `None` if invalid.
    pub fn compounded_buy_hold_pct(&self) -> Option<f64> {
        compound_pct(self.folds.iter().map(|row| row.buy_hold_pct))
    }

    /// Problems with the rows; empty when sound. Rendering still
    /// succeeds, so callers can surface these as warnings.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for row in &self.folds {
            if row.fast == 0 || row.fast >= row.slow {
                problems.push(format!(
                    "fold {}: fast {} must be in 1..slow {}",
                    row.fold, row.fast, row.slow
                ));
            }
            if row.train_start_ms >= row.train_end_ms
                || row.train_end_ms > row.test_start_ms
                || row.test_start_ms >= row.test_end_ms
            {
                problems.push(format!(
                    "fold {}: need train_start < train_end <= test_start < test_end",
                    row.fold
                ));
            }
            if !row.oos_return_pct.is_finite()
                || !row.buy_hold_pct.is_finite()
                || !row.cost_bps_per_side.is_finite()
                || row.cost_bps_per_side < 0.0
            {
                problems.push(format!("fold {}: non-finite return or bad cost", row.fold));
            }
        }
        problems
    }
}

/// Compounds percent returns (`prod(1 + r/100) - 1`). Empty is
/// `Some(0.0)`; `None` on non-finite, below -100%, or overflow.
pub fn compound_pct(returns_pct: impl IntoIterator<Item = f64>) -> Option<f64> {
    let mut equity = 1.0_f64;
    for value in returns_pct {
        equity *= 1.0 + value / 100.0;
        if !value.is_finite() || value < -100.0 || !equity.is_finite() {
            return None;
        }
    }
    Some((equity - 1.0) * 100.0)
}

/// Percent with [`PCT_DECIMALS`] places; non-finite -> empty field,
/// negative zero -> `0.0000`.
pub fn format_pct(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let value = if value == 0.0 { 0.0 } else { value };
    format!("{value:.PCT_DECIMALS$}")
}

/// RFC 4180 escaping: quote on comma/quote/line-break, double quotes.
pub fn escape_csv_field(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

fn fold_line(row: &WfFoldRow) -> String {
    format!(
        "{},{},{},{},{},{},{},{},{},{},{},{}",
        row.fold,
        row.train_start_ms,
        row.train_end_ms,
        row.test_start_ms,
        row.test_end_ms,
        row.fast,
        row.slow,
        format_pct(row.train_return_pct),
        format_pct(row.oos_return_pct),
        format_pct(row.buy_hold_pct),
        row.trades,
        format_pct(row.cost_bps_per_side),
    )
}

/// Per-fold section only (header + rows, trailing newline).
pub fn render_folds_csv(folds: &[WfFoldRow]) -> String {
    let rows: String = folds.iter().map(|row| fold_line(row) + "\n").collect();
    format!("{FOLD_HEADER}\n{rows}")
}

/// Sensitivity section only (header + rows, trailing newline).
pub fn render_sensitivity_csv(rows: &[WfSensitivityRow]) -> String {
    let mut out = format!("{SENSITIVITY_HEADER}\n");
    for row in rows {
        out.push_str(&format!(
            "{},{},{}\n",
            format_pct(row.cost_bps_per_side),
            format_pct(row.oos_compounded_pct),
            format_pct(row.buy_hold_compounded_pct),
        ));
    }
    out
}

/// Full report: `#` metadata comments, fold section, sensitivity
/// section. Totals render empty when not computable.
pub fn render_wf_csv(report: &WfCsvReport) -> String {
    let total = DEFAULT_FEE_BPS_PER_SIDE + DEFAULT_SLIPPAGE_BPS_PER_SIDE;
    let mut out = String::new();
    out.push_str("# walk-forward backtest report (recorded data, measured results only)\n");
    out.push_str(&format!(
        "# symbol={} timeframe={} source={}\n",
        escape_csv_field(&report.symbol),
        escape_csv_field(&report.timeframe),
        escape_csv_field(&report.source),
    ));
    out.push_str(&format!(
        "# protocol: train {TRAIN_DAYS}d / test {TEST_DAYS}d / step {STEP_DAYS}d, \
         MA grid fast[5,9,12,21] slow[21,30,50,100] fast<slow selected on train only\n"
    ));
    out.push_str(&format!(
        "# fills: closed-bar signal, next-open fill, long-only; default cost \
         {total:.0} bps/side (fee {DEFAULT_FEE_BPS_PER_SIDE:.0} + \
         slippage {DEFAULT_SLIPPAGE_BPS_PER_SIDE:.0})\n"
    ));
    let oos = report
        .compounded_oos_pct()
        .map_or_else(String::new, format_pct);
    let hold = report
        .compounded_buy_hold_pct()
        .map_or_else(String::new, format_pct);
    out.push_str(&format!(
        "# folds={} oos_compounded_pct={oos} buy_hold_compounded_pct={hold}\n",
        report.folds.len()
    ));
    out.push_str(
        "# disclaimer: past out-of-sample results do not predict future returns; \
         no profit or accuracy claim is made.\n\n",
    );
    out.push_str(&render_folds_csv(&report.folds));
    out.push('\n');
    out.push_str(&render_sensitivity_csv(&report.sensitivity));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(index: usize, oos: f64, buy_hold: f64) -> WfFoldRow {
        let start = i64::try_from(index).expect("small index") * 7 * 86_400_000;
        WfFoldRow {
            fold: index,
            train_start_ms: start,
            train_end_ms: start + 30 * 86_400_000,
            test_start_ms: start + 30 * 86_400_000,
            test_end_ms: start + 37 * 86_400_000,
            fast: 9,
            slow: 21,
            train_return_pct: 1.5,
            oos_return_pct: oos,
            buy_hold_pct: buy_hold,
            trades: 3,
            cost_bps_per_side: 15.0,
        }
    }

    fn sample_report() -> WfCsvReport {
        let mut report = WfCsvReport::new(
            DEFAULT_SYMBOL,
            DEFAULT_TIMEFRAME,
            "data/btcusdt_15m_recorded.csv",
        );
        report.folds = vec![fold(0, -10.0, -12.0), fold(1, -8.888_9, -13.636_4)];
        report.sensitivity = SENSITIVITY_COSTS_BPS
            .iter()
            .map(|cost| WfSensitivityRow {
                cost_bps_per_side: *cost,
                oos_compounded_pct: -15.0 - cost / 5.0,
                buy_hold_compounded_pct: -24.0,
            })
            .collect();
        report
    }

    #[test]
    fn folds_csv_has_header_and_rows() {
        assert_eq!((TRAIN_DAYS, TEST_DAYS, STEP_DAYS), (30, 7, 7));
        assert!((DEFAULT_FEE_BPS_PER_SIDE + DEFAULT_SLIPPAGE_BPS_PER_SIDE - 15.0).abs() < 1e-9);
        assert_eq!(SENSITIVITY_COSTS_BPS, [0.0, 5.0, 10.0, 15.0, 20.0]);
        let text = render_folds_csv(&sample_report().folds);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], FOLD_HEADER);
        assert!(lines[1].starts_with("0,0,"));
        assert!(lines[1].contains(",9,21,1.5000,-10.0000,-12.0000,3,15.0000"));
        assert!(text.ends_with('\n'));
        assert_eq!(render_folds_csv(&[]).lines().count(), 1);
    }

    #[test]
    fn full_report_states_protocol_and_disclaimer() {
        let text = render_wf_csv(&sample_report());
        assert!(text.contains("# symbol=BTCUSDT timeframe=15m"));
        assert!(text.contains("train 30d / test 7d / step 7d"));
        assert!(text.contains("selected on train only"));
        assert!(text.contains("next-open fill, long-only"));
        assert!(text.contains("no profit or accuracy claim"));
        assert!(text.contains("20.0000,-19.0000,-24.0000"));
        let sens = render_sensitivity_csv(&sample_report().sensitivity);
        assert_eq!(sens.lines().count(), 6);
        assert!(sens.starts_with(SENSITIVITY_HEADER));
        assert!(sens.contains("15.0000,-18.0000,-24.0000"));
    }

    #[test]
    fn compounding_matches_hand_computed_values() {
        let report = sample_report();
        // 0.90 * 0.911111 - 1 = -18% (the measured shape); hold = -24%.
        let oos = report.compounded_oos_pct().expect("valid folds");
        assert!((oos + 18.0).abs() < 1e-3, "oos={oos}");
        let hold = report.compounded_buy_hold_pct().expect("valid folds");
        assert!((hold + 24.0).abs() < 1e-3, "hold={hold}");
        assert_eq!(compound_pct([]), Some(0.0));
        assert_eq!(compound_pct([-100.0]), Some(-100.0));
        assert_eq!(compound_pct([-100.1]), None);
        assert_eq!(compound_pct([f64::NAN]), None);
    }

    #[test]
    fn non_finite_and_negative_zero_render_safely() {
        assert_eq!(format_pct(f64::NAN), "");
        assert_eq!(format_pct(-0.0), "0.0000");
        assert_eq!(format_pct(1.234_56), "1.2346");
        let mut row = fold(0, f64::NAN, 0.0);
        row.train_return_pct = f64::NEG_INFINITY;
        assert!(render_folds_csv(&[row]).contains(",9,21,,,0.0000,"));
    }

    #[test]
    fn csv_escaping_follows_rfc4180() {
        assert_eq!(escape_csv_field("a,b"), "\"a,b\"");
        assert_eq!(escape_csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(escape_csv_field("a\nb"), "\"a\nb\"");
        let mut report = sample_report();
        report.source = "weird,\"source\".csv".to_string();
        assert!(render_wf_csv(&report).contains("\"weird,\"\"source\"\".csv\""));
    }

    #[test]
    fn validate_flags_bad_rows_and_passes_good_ones() {
        assert!(sample_report().validate().is_empty());
        let mut report = sample_report();
        report.folds[0].fast = 21;
        report.folds[1].test_start_ms = report.folds[1].train_start_ms;
        report.folds[1].oos_return_pct = f64::NAN;
        assert_eq!(report.validate().len(), 3);
        assert!(report.compounded_oos_pct().is_none());
    }

}
