//! CSV rendering of the Step 5 strategy-comparison report.
//!
//! Protocol: recorded BTCUSDT 15m data, 2025-12-01..2026-11-30
//! (35,040 candles, Binance public archive, checksum-verified);
//! walk-forward train 30d / test 7d / step 7d, 47 folds, parameters
//! selected on train only. Long-only, closed-bar signal, next-open
//! fill (no look-ahead), fees 10 bps + slippage 5 bps per side by
//! default; cost sensitivity at 0/5/10/15/20 bps per side.
//!
//! Families: (a) MA crossover fast `[5,9,12,21]` x slow
//! `[21,30,50,100]`, `fast < slow` (15); (b) Wilder RSI period
//! `[7,14]`, buy cross below `[25,30,35]`, exit RSI `>= [50,60]`,
//! stop 300 bps, max-hold 96 bars (12); (c) same RSI grid plus a
//! regime filter: EMA200 slope up/96 bars, ADX14 < 25, or
//! ATR14/close <= 0.004 (36); (d) buy-and-hold benchmark.
//!
//! Pass gate: a strategy passes only if its out-of-sample (OOS)
//! compounded return is strictly positive after costs; zero and
//! negative results fail, never rounded up. Rendering only: no
//! backtest, network, keys, or orders; execution stays Binance Spot
//! testnet-only, live refused. No profit or accuracy claim is made.
//! Non-finite numbers render empty; text is RFC 4180 quoted.

pub const DEFAULT_SYMBOL: &str = "BTCUSDT";
pub const DEFAULT_TIMEFRAME: &str = "15m";
pub const DATASET_START: &str = "2025-12-01";
pub const DATASET_END: &str = "2026-11-30";
pub const EXPECTED_CANDLES: usize = 35_040;
pub const EXPECTED_FOLDS: usize = 47;
pub const TRAIN_DAYS: u32 = 30;
pub const TEST_DAYS: u32 = 7;
pub const STEP_DAYS: u32 = 7;
pub const DEFAULT_FEE_BPS_PER_SIDE: f64 = 10.0;
pub const DEFAULT_SLIPPAGE_BPS_PER_SIDE: f64 = 5.0;
pub const SENSITIVITY_COSTS_BPS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];
pub const PCT_DECIMALS: usize = 4;
pub const CMP_HEADER: &str = concat!(
    "strategy_id,family,params,combos_evaluated,folds,trades,",
    "oos_compounded_pct,buy_hold_compounded_pct,excess_vs_buy_hold_pct,",
    "cost_bps_per_side,verdict"
);
pub const CMP_SENSITIVITY_HEADER: &str = concat!(
    "strategy_id,family,cost_bps_per_side,oos_compounded_pct,",
    "buy_hold_compounded_pct,verdict"
);

/// Strategy family in the Step 5 comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpFamily {
    MaCrossover,
    RsiMeanReversion,
    RsiRegime,
    BuyAndHold,
}

impl CmpFamily {
    /// Stable machine-readable family name used in the CSV.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::MaCrossover => "ma_crossover",
            Self::RsiMeanReversion => "rsi_mean_reversion",
            Self::RsiRegime => "rsi_regime",
            Self::BuyAndHold => "buy_and_hold",
        }
    }

    /// Grid size searched on train for this family (benchmark: 1).
    pub fn combos_evaluated(&self) -> usize {
        match self {
            Self::MaCrossover => 15,
            Self::RsiMeanReversion => 12,
            Self::RsiRegime => 36,
            Self::BuyAndHold => 1,
        }
    }
}

/// Pass-gate verdict for one strategy row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpVerdict {
    Pass,
    Fail,
    NotApplicable,
}

impl CmpVerdict {
    /// Stable machine-readable verdict used in the CSV.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::NotApplicable => "N/A",
        }
    }

    /// Applies the gate: benchmark is `N/A`; otherwise only a finite,
    /// strictly positive OOS return passes.
    pub fn from_oos(family: CmpFamily, oos_compounded_pct: f64) -> Self {
        if family == CmpFamily::BuyAndHold {
            Self::NotApplicable
        } else if oos_compounded_pct.is_finite() && oos_compounded_pct > 0.0 {
            Self::Pass
        } else {
            Self::Fail
        }
    }
}

/// One compared strategy: parameters selected on train only, scored
/// OOS. Percents are compounded over all folds, net of
/// `cost_bps_per_side`; `trades` counts round trips. `params`
/// describes the grid/selection rule, since selected parameters may
/// differ per fold. `buy_hold_compounded_pct` covers the same test
/// windows as `oos_compounded_pct`.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpStrategyRow {
    pub strategy_id: String,
    pub family: CmpFamily,
    pub params: String,
    pub folds: usize,
    pub trades: usize,
    pub oos_compounded_pct: f64,
    pub buy_hold_compounded_pct: f64,
    pub cost_bps_per_side: f64,
}

impl CmpStrategyRow {
    /// Pass-gate verdict for this row.
    pub fn verdict(&self) -> CmpVerdict {
        CmpVerdict::from_oos(self.family, self.oos_compounded_pct)
    }
}

/// One cost-sensitivity row: re-scored at one total cost per side.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpSensitivityRow {
    pub strategy_id: String,
    pub family: CmpFamily,
    pub cost_bps_per_side: f64,
    pub oos_compounded_pct: f64,
    pub buy_hold_compounded_pct: f64,
}

/// A complete comparison report. `source` labels the recorded data;
/// rows keep caller order, benchmark row included in `rows`.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpCsvReport {
    pub symbol: String,
    pub timeframe: String,
    pub source: String,
    pub rows: Vec<CmpStrategyRow>,
    pub sensitivity: Vec<CmpSensitivityRow>,
}

impl CmpCsvReport {
    /// Empty report for a symbol/timeframe/source triple.
    pub fn new(symbol: &str, timeframe: &str, source: &str) -> Self {
        Self {
            symbol: symbol.to_string(),
            timeframe: timeframe.to_string(),
            source: source.to_string(),
            rows: Vec::new(),
            sensitivity: Vec::new(),
        }
    }

    /// Problems with the rows; empty when sound. Rendering still
    /// succeeds, so callers can surface these as warnings.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        for row in &self.rows {
            if row.strategy_id.trim().is_empty() {
                problems.push("strategy row with empty strategy_id".to_string());
            } else if seen.contains(&row.strategy_id.as_str()) {
                problems.push(format!("duplicate strategy_id {}", row.strategy_id));
            } else {
                seen.push(row.strategy_id.as_str());
            }
            if row.params.trim().is_empty() {
                problems.push(format!("{}: empty params", row.strategy_id));
            }
            if row.folds == 0 {
                problems.push(format!("{}: zero folds", row.strategy_id));
            }
            if !row.oos_compounded_pct.is_finite()
                || !row.buy_hold_compounded_pct.is_finite()
                || !row.cost_bps_per_side.is_finite()
                || row.cost_bps_per_side < 0.0
            {
                problems.push(format!(
                    "{}: non-finite return or bad cost",
                    row.strategy_id
                ));
            }
        }
        problems
    }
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

fn strategy_line(row: &CmpStrategyRow) -> String {
    // Beating the benchmark while losing money still fails the gate.
    let excess = if row.oos_compounded_pct.is_finite() && row.buy_hold_compounded_pct.is_finite() {
        format_pct(row.oos_compounded_pct - row.buy_hold_compounded_pct)
    } else {
        String::new()
    };
    format!(
        "{},{},{},{},{},{},{},{},{},{},{}",
        escape_csv_field(&row.strategy_id),
        row.family.as_str(),
        escape_csv_field(&row.params),
        row.family.combos_evaluated(),
        row.folds,
        row.trades,
        format_pct(row.oos_compounded_pct),
        format_pct(row.buy_hold_compounded_pct),
        excess,
        format_pct(row.cost_bps_per_side),
        row.verdict().as_str(),
    )
}

/// Per-strategy section only (header + rows, trailing newline).
pub fn render_cmp_strategy_csv(rows: &[CmpStrategyRow]) -> String {
    let body: String = rows.iter().map(|row| strategy_line(row) + "\n").collect();
    format!("{CMP_HEADER}\n{body}")
}

/// Cost-sensitivity section only (header + rows, trailing newline).
pub fn render_cmp_sensitivity_csv(rows: &[CmpSensitivityRow]) -> String {
    let mut out = format!("{CMP_SENSITIVITY_HEADER}\n");
    for row in rows {
        out.push_str(&format!(
            "{},{},{},{},{},{}\n",
            escape_csv_field(&row.strategy_id),
            row.family.as_str(),
            format_pct(row.cost_bps_per_side),
            format_pct(row.oos_compounded_pct),
            format_pct(row.buy_hold_compounded_pct),
            CmpVerdict::from_oos(row.family, row.oos_compounded_pct).as_str(),
        ));
    }
    out
}

/// Full report: `#` metadata comments, per-strategy section, then
/// the cost-sensitivity section.
pub fn render_cmp_csv(report: &CmpCsvReport) -> String {
    let total = DEFAULT_FEE_BPS_PER_SIDE + DEFAULT_SLIPPAGE_BPS_PER_SIDE;
    let passing: Vec<&str> = report
        .rows
        .iter()
        .filter(|row| row.verdict() == CmpVerdict::Pass)
        .map(|row| row.strategy_id.as_str())
        .collect();
    let passing = if passing.is_empty() {
        "none".to_string()
    } else {
        passing.join(",")
    };
    let mut out = String::new();
    out.push_str("# strategy comparison report (recorded data, measured results only)\n");
    out.push_str(&format!(
        "# symbol={} timeframe={} source={}\n",
        escape_csv_field(&report.symbol),
        escape_csv_field(&report.timeframe),
        escape_csv_field(&report.source),
    ));
    out.push_str(&format!(
        "# dataset: {DATASET_START}..{DATASET_END}, {EXPECTED_CANDLES} candles, \
         Binance public archive, checksum-verified\n"
    ));
    out.push_str(&format!(
        "# protocol: walk-forward train {TRAIN_DAYS}d / test {TEST_DAYS}d / \
         step {STEP_DAYS}d, {EXPECTED_FOLDS} folds, params selected on train only\n"
    ));
    out.push_str(
        "# families: ma_crossover 15 pairs; rsi_mean_reversion 12 combos; \
         rsi_regime 36 combos; buy_and_hold benchmark\n",
    );
    out.push_str(&format!(
        "# fills: closed-bar signal, next-open fill, long-only; default cost \
         {total:.0} bps/side (fee {DEFAULT_FEE_BPS_PER_SIDE:.0} + \
         slippage {DEFAULT_SLIPPAGE_BPS_PER_SIDE:.0}); sensitivity 0/5/10/15/20\n"
    ));
    out.push_str(&format!(
        "# pass gate: OOS compounded return strictly positive after costs; \
         passing={passing}\n"
    ));
    out.push_str(
        "# disclaimer: past out-of-sample results do not predict future returns; \
         no profit or accuracy claim is made. Testnet-only; no orders placed.\n\n",
    );
    out.push_str(&render_cmp_strategy_csv(&report.rows));
    out.push('\n');
    out.push_str(&render_cmp_sensitivity_csv(&report.sensitivity));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, family: CmpFamily, oos: f64) -> CmpStrategyRow {
        CmpStrategyRow {
            strategy_id: id.to_string(),
            family,
            params: "grid selected on train".to_string(),
            folds: EXPECTED_FOLDS,
            trades: 10,
            oos_compounded_pct: oos,
            buy_hold_compounded_pct: -20.0,
            cost_bps_per_side: 15.0,
        }
    }

    fn sample_report() -> CmpCsvReport {
        // Synthetic fixture values for formatting tests only; these
        // are not measured results.
        let mut report = CmpCsvReport::new(
            DEFAULT_SYMBOL,
            DEFAULT_TIMEFRAME,
            "data/btcusdt_15m_recorded.csv",
        );
        report.rows = vec![
            row("ma", CmpFamily::MaCrossover, -5.0),
            row("rsi", CmpFamily::RsiMeanReversion, 2.5),
            row("rsi_regime", CmpFamily::RsiRegime, -1.25),
            row("buy_hold", CmpFamily::BuyAndHold, -20.0),
        ];
        report.sensitivity = SENSITIVITY_COSTS_BPS
            .iter()
            .map(|cost| CmpSensitivityRow {
                strategy_id: "rsi".to_string(),
                family: CmpFamily::RsiMeanReversion,
                cost_bps_per_side: *cost,
                oos_compounded_pct: 4.0 - cost / 10.0,
                buy_hold_compounded_pct: -20.0,
            })
            .collect();
        report
    }

    #[test]
    fn strategy_csv_has_header_rows_and_verdicts() {
        let text = render_cmp_strategy_csv(&sample_report().rows);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0], CMP_HEADER);
        assert!(lines[1].starts_with("ma,ma_crossover,"));
        assert!(lines[1].contains(",15,47,10,-5.0000,-20.0000,15.0000,15.0000,FAIL"));
        assert!(lines[2].contains(",12,47,10,2.5000,") && lines[2].ends_with(",PASS"));
        assert!(lines[3].contains(",36,47,10,-1.2500,"));
        assert!(lines[4].ends_with(",N/A"));
        assert!(text.ends_with('\n'));
        assert_eq!(render_cmp_strategy_csv(&[]).lines().count(), 1);
    }

    #[test]
    fn full_report_states_protocol_gate_and_disclaimer() {
        let text = render_cmp_csv(&sample_report());
        assert!(text.contains("# symbol=BTCUSDT timeframe=15m"));
        assert!(text.contains("2025-12-01..2026-11-30, 35040 candles"));
        assert!(text.contains("train 30d / test 7d / step 7d, 47 folds"));
        assert!(text.contains("params selected on train only"));
        assert!(text.contains("next-open fill, long-only"));
        assert!(text.contains("strictly positive after costs; passing=rsi"));
        assert!(text.contains("no profit or accuracy claim"));
        assert!(text.contains("Testnet-only; no orders placed."));
        assert!(text.contains(CMP_HEADER) && text.contains(CMP_SENSITIVITY_HEADER));
    }

    #[test]
    fn gate_passes_only_strictly_positive_oos() {
        assert_eq!(
            CmpVerdict::from_oos(CmpFamily::MaCrossover, 0.0001),
            CmpVerdict::Pass
        );
        assert_eq!(
            CmpVerdict::from_oos(CmpFamily::MaCrossover, 0.0),
            CmpVerdict::Fail
        );
        assert_eq!(
            CmpVerdict::from_oos(CmpFamily::RsiRegime, -3.0),
            CmpVerdict::Fail
        );
        assert_eq!(
            CmpVerdict::from_oos(CmpFamily::RsiRegime, f64::NAN),
            CmpVerdict::Fail
        );
        assert_eq!(
            CmpVerdict::from_oos(CmpFamily::BuyAndHold, 50.0),
            CmpVerdict::NotApplicable
        );
        assert_eq!(
            row("ma", CmpFamily::MaCrossover, -5.0).verdict(),
            CmpVerdict::Fail
        );
    }

    #[test]
    fn families_report_grid_sizes_and_names() {
        assert_eq!(CmpFamily::MaCrossover.combos_evaluated(), 15);
        assert_eq!(CmpFamily::RsiMeanReversion.combos_evaluated(), 12);
        assert_eq!(CmpFamily::RsiRegime.combos_evaluated(), 36);
        assert_eq!(CmpFamily::BuyAndHold.combos_evaluated(), 1);
        assert_eq!(CmpFamily::RsiRegime.as_str(), "rsi_regime");
        assert_eq!(SENSITIVITY_COSTS_BPS, [0.0, 5.0, 10.0, 15.0, 20.0]);
        let total = DEFAULT_FEE_BPS_PER_SIDE + DEFAULT_SLIPPAGE_BPS_PER_SIDE;
        assert!((total - 15.0).abs() < 1e-9);
    }

    #[test]
    fn sensitivity_section_renders_costs_and_verdicts() {
        let text = render_cmp_sensitivity_csv(&sample_report().sensitivity);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 6);
        assert_eq!(lines[0], CMP_SENSITIVITY_HEADER);
        assert_eq!(
            lines[1],
            "rsi,rsi_mean_reversion,0.0000,4.0000,-20.0000,PASS"
        );
        assert_eq!(
            lines[5],
            "rsi,rsi_mean_reversion,20.0000,2.0000,-20.0000,PASS"
        );
    }

    #[test]
    fn escaping_and_non_finite_render_safely() {
        assert_eq!(escape_csv_field("a,b"), "\"a,b\"");
        assert_eq!(escape_csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(escape_csv_field("plain"), "plain");
        assert_eq!(format_pct(f64::NAN), "");
        assert_eq!(format_pct(f64::INFINITY), "");
        assert_eq!(format_pct(-0.0), "0.0000");
        assert_eq!(format_pct(1.234_56), "1.2346");
        let mut bad = row("ma", CmpFamily::MaCrossover, f64::NAN);
        bad.params = "fast<slow, grid".to_string();
        let text = render_cmp_strategy_csv(&[bad]);
        assert!(text.contains("\"fast<slow, grid\""));
        assert!(text.contains(",10,,-20.0000,,15.0000,FAIL"));
    }

    #[test]
    fn validate_handles_bad_and_empty_reports() {
        assert!(sample_report().validate().is_empty());
        let empty = CmpCsvReport::new(DEFAULT_SYMBOL, DEFAULT_TIMEFRAME, "none");
        assert!(render_cmp_csv(&empty).contains("passing=none"));
        let mut broken = sample_report();
        broken.rows.push(row("ma", CmpFamily::MaCrossover, 1.0));
        broken.rows[0].folds = 0;
        broken.rows[1].oos_compounded_pct = f64::NAN;
        assert_eq!(broken.validate().len(), 3);
    }
}
