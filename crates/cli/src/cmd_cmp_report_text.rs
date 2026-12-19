//! Plain-text rendering of the Step 5 strategy-comparison report.
//!
//! MA crossover, RSI mean-reversion, RSI plus a regime filter, and a
//! buy-and-hold benchmark are compared by walk-forward on recorded BTCUSDT
//! 15m candles: parameters are selected on each training window only and
//! measured once out-of-sample (OOS). This module only formats
//! already-computed summary structs; it does no I/O and places no orders.
//! A strategy passes only if compounded OOS is positive after costs.

/// Placeholder rendered for missing or non-finite numbers.
pub const CMP_NOT_AVAILABLE: &str = "n/a";
const MAX_NAME_CHARS: usize = 28;

/// Strategy family a summary row belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpFamily {
    /// Moving-average crossover grid.
    MaCrossover,
    /// Wilder RSI mean-reversion.
    RsiMeanReversion,
    /// RSI mean-reversion gated by a regime filter.
    RsiRegime,
    /// Buy-and-hold benchmark over the same test windows; never gated.
    BuyAndHold,
}

impl CmpFamily {
    /// Short label used in the report table.
    pub fn label(self) -> &'static str {
        match self {
            Self::MaCrossover => "MA crossover",
            Self::RsiMeanReversion => "RSI reversion",
            Self::RsiRegime => "RSI + regime",
            Self::BuyAndHold => "buy-and-hold",
        }
    }
    /// Whether this family is subject to the pass gate (benchmark is not).
    pub fn is_gated(self) -> bool {
        !matches!(self, Self::BuyAndHold)
    }
}

/// Pass-gate verdict for one strategy summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpVerdict {
    /// Compounded OOS return is positive after costs.
    Pass,
    /// Compounded OOS return is zero or negative after costs.
    Fail,
    /// No finite compounded OOS return was available to judge.
    NotEvaluated,
    /// Benchmark row; reported for comparison, not gated.
    Benchmark,
}

impl CmpVerdict {
    /// Upper-case label used in the report table.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::NotEvaluated => "N/A",
            Self::Benchmark => "BENCHMARK",
        }
    }
}

/// Aggregate walk-forward results for one strategy family.
/// Returns are percentages (e.g. `-2.5` = -2.5%), net of per-side costs.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpStrategySummary {
    /// Display name, e.g. `MA crossover (15 pairs)`.
    pub name: String,
    /// Family this row belongs to.
    pub family: CmpFamily,
    /// Parameter combinations evaluated on training windows.
    pub combos_evaluated: usize,
    /// Out-of-sample folds summarised.
    pub folds: usize,
    /// Folds whose OOS return was strictly positive.
    pub positive_folds: usize,
    /// Total completed round-trip trades across test windows.
    pub total_trades: usize,
    /// Compounded OOS return in percent, when every fold is valid.
    pub compounded_oos_pct: Option<f64>,
    /// Worst single-fold OOS return in percent, if any fold is finite.
    pub worst_fold_pct: Option<f64>,
    /// Worst single-fold drawdown in percent, if any fold is finite.
    pub worst_drawdown_pct: Option<f64>,
}

impl CmpStrategySummary {
    /// Gate verdict: pass only if compounded OOS is finite and `> 0`.
    pub fn verdict(&self) -> CmpVerdict {
        if !self.family.is_gated() {
            return CmpVerdict::Benchmark;
        }
        match self.compounded_oos_pct {
            Some(v) if v.is_finite() && v > 0.0 => CmpVerdict::Pass,
            Some(v) if v.is_finite() => CmpVerdict::Fail,
            _ => CmpVerdict::NotEvaluated,
        }
    }
}

/// One cost-sensitivity measurement for one strategy.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpSensitivityRow {
    /// Strategy display name this row re-measures.
    pub name: String,
    /// Total cost charged per side for this row, in basis points.
    pub cost_bps_per_side: f64,
    /// Compounded OOS return in percent at that cost, when valid.
    pub compounded_oos_pct: Option<f64>,
}

/// Display and methodology settings shown in the report header.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpReportConfig {
    /// Symbol label, e.g. `BTCUSDT`.
    pub symbol: String,
    /// Timeframe label, e.g. `15m`.
    pub timeframe: String,
    /// Recorded range as a display label, e.g. `2025-12-01..2026-11-30`.
    pub dataset_label: String,
    /// Recorded candles in the dataset.
    pub candles: usize,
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

impl Default for CmpReportConfig {
    fn default() -> Self {
        Self {
            symbol: "BTCUSDT".to_string(),
            timeframe: "15m".to_string(),
            dataset_label: "2025-12-01..2026-11-30".to_string(),
            candles: 35_040,
            train_days: 30,
            test_days: 7,
            step_days: 7,
            fee_bps: 10.0,
            slippage_bps: 5.0,
        }
    }
}

impl CmpReportConfig {
    /// Total cost charged per side (fee + slippage), in basis points.
    pub fn cost_per_side_bps(&self) -> f64 {
        self.fee_bps + self.slippage_bps
    }
}

/// Formats a percentage signed, two decimals; non-finite is `n/a`.
pub fn format_cmp_pct(value: f64) -> String {
    if !value.is_finite() {
        return CMP_NOT_AVAILABLE.to_string();
    }
    let value = if value == 0.0 { 0.0 } else { value };
    format!("{value:+.2}%")
}

/// Like [`format_cmp_pct`] for an optional value; `None` is `n/a`.
pub fn format_cmp_optional_pct(value: Option<f64>) -> String {
    value.map_or_else(|| CMP_NOT_AVAILABLE.to_string(), format_cmp_pct)
}

/// Formats a basis-point amount with one decimal; non-finite is `n/a`.
pub fn format_cmp_bps(value: f64) -> String {
    if value.is_finite() {
        format!("{value:.1} bps")
    } else {
        CMP_NOT_AVAILABLE.to_string()
    }
}

/// Cleans a label for single-line display; empty yields `fallback`.
pub fn sanitize_cmp_label(input: &str, fallback: &str) -> String {
    let cleaned: String = input.chars().filter(|ch| !ch.is_control()).collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        fallback.to_string()
    } else {
        collapsed
    }
}

/// Sanitises a name and truncates it to 28 chars, marking truncation `~`.
pub fn truncate_cmp_name(input: &str) -> String {
    let clean = sanitize_cmp_label(input, "unnamed");
    if clean.chars().count() <= MAX_NAME_CHARS {
        return clean;
    }
    let kept: String = clean.chars().take(MAX_NAME_CHARS - 1).collect();
    format!("{}~", kept.trim_end())
}

/// Names of gated strategies ranked by compounded OOS return, best first.
/// Rows without a finite compounded return rank last; benchmark excluded.
pub fn ranked_cmp_names(summaries: &[CmpStrategySummary]) -> Vec<String> {
    let mut gated: Vec<&CmpStrategySummary> =
        summaries.iter().filter(|s| s.family.is_gated()).collect();
    gated.sort_by(|a, b| match (a.compounded_oos_pct, b.compounded_oos_pct) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() => y.total_cmp(&x),
        (Some(x), _) if x.is_finite() => std::cmp::Ordering::Less,
        (_, Some(y)) if y.is_finite() => std::cmp::Ordering::Greater,
        _ => std::cmp::Ordering::Equal,
    });
    gated.iter().map(|s| truncate_cmp_name(&s.name)).collect()
}

/// Renders the full comparison report, ending with a trailing newline.
/// Sensitivity rows show sorted by cost, then name. The footer states the
/// limits plainly: recorded history only, no orders, no prediction.
pub fn render_cmp_report(
    summaries: &[CmpStrategySummary],
    sensitivity: &[CmpSensitivityRow],
    config: &CmpReportConfig,
) -> String {
    let symbol = sanitize_cmp_label(&config.symbol, "UNKNOWN");
    let timeframe = sanitize_cmp_label(&config.timeframe, "?");
    let dataset = sanitize_cmp_label(&config.dataset_label, "?");
    let mut out = String::new();
    out.push_str(&format!(
        "{symbol} {timeframe} strategy comparison (recorded data)\n"
    ));
    out.push_str(&format!(
        "Dataset: {dataset}, {} candles, Binance public archive.\n",
        config.candles
    ));
    out.push_str(&format!(
        "Method: walk-forward train {}d / test {}d / step {}d; parameters \
         selected on train only; closed-bar signal, next-open fill; long-only.\n",
        config.train_days, config.test_days, config.step_days
    ));
    out.push_str(&format!(
        "Costs: fee {} + slippage {} = {} per side.\n",
        format_cmp_bps(config.fee_bps),
        format_cmp_bps(config.slippage_bps),
        format_cmp_bps(config.cost_per_side_bps())
    ));
    out.push_str(
        "Gate: a strategy passes only if compounded OOS return is positive \
         after costs; buy-and-hold is a benchmark, not gated.\n",
    );
    if summaries.is_empty() {
        out.push_str("(no strategy summaries: nothing was measured)\n");
    } else {
        out.push_str(
            "Strategy                     | Family         | Combos | Folds | \
             Pos folds | Trades | Compounded OOS | Worst fold | Worst DD | Verdict\n",
        );
        let (mut pass, mut fail, mut not_evaluated) = (0usize, 0usize, 0usize);
        for s in summaries {
            match s.verdict() {
                CmpVerdict::Pass => pass += 1,
                CmpVerdict::Fail => fail += 1,
                CmpVerdict::NotEvaluated => not_evaluated += 1,
                CmpVerdict::Benchmark => {}
            }
            let pos = if s.folds == 0 {
                CMP_NOT_AVAILABLE.to_string()
            } else {
                let pct = s.positive_folds.min(s.folds) as f64 / s.folds as f64 * 100.0;
                format!("{}/{} ({pct:.0}%)", s.positive_folds, s.folds)
            };
            out.push_str(&format!(
                "{:<28} | {:<14} | {:>6} | {:>5} | {:>9} | {:>6} | {:>14} | {:>10} | {:>8} | {}\n",
                truncate_cmp_name(&s.name),
                s.family.label(),
                s.combos_evaluated,
                s.folds,
                pos,
                s.total_trades,
                format_cmp_optional_pct(s.compounded_oos_pct),
                format_cmp_optional_pct(s.worst_fold_pct),
                format_cmp_optional_pct(s.worst_drawdown_pct),
                s.verdict().label(),
            ));
        }
        let ranked = ranked_cmp_names(summaries);
        if !ranked.is_empty() {
            out.push_str(&format!(
                "Ranking by compounded OOS (gated strategies): {}\n",
                ranked.join(" > ")
            ));
        }
        out.push_str(&format!(
            "Gate summary: {pass} pass | {fail} fail | {not_evaluated} not evaluated\n"
        ));
    }
    if sensitivity.is_empty() {
        out.push_str("Cost sensitivity: (not measured)\n");
    } else {
        out.push_str("Cost sensitivity (compounded OOS at each per-side cost):\n");
        let mut rows: Vec<&CmpSensitivityRow> = sensitivity.iter().collect();
        rows.sort_by(|a, b| {
            a.cost_bps_per_side
                .total_cmp(&b.cost_bps_per_side)
                .then_with(|| a.name.cmp(&b.name))
        });
        for row in rows {
            out.push_str(&format!(
                "  {:<28} | {:>9} | {}\n",
                truncate_cmp_name(&row.name),
                format_cmp_bps(row.cost_bps_per_side),
                format_cmp_optional_pct(row.compounded_oos_pct),
            ));
        }
    }
    out.push_str(
        "Limits: recorded history only; negative results are reported as \
         measured; out-of-sample results do not predict future returns and \
         are not a profitability claim. Execution stays Binance Spot \
         testnet-only: no orders, no keys, live trading refused.\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, family: CmpFamily, combos: usize, oos: Option<f64>) -> CmpStrategySummary {
        CmpStrategySummary {
            name: name.to_string(),
            family,
            combos_evaluated: combos,
            folds: 47,
            positive_folds: 20,
            total_trades: 123,
            compounded_oos_pct: oos,
            worst_fold_pct: Some(-6.25),
            worst_drawdown_pct: Some(-9.5),
        }
    }

    fn four_families() -> Vec<CmpStrategySummary> {
        vec![
            row("MA crossover", CmpFamily::MaCrossover, 15, Some(-12.5)),
            row("RSI reversion", CmpFamily::RsiMeanReversion, 12, Some(-3.0)),
            row("RSI + regime", CmpFamily::RsiRegime, 36, Some(1.25)),
            row("Buy-and-hold", CmpFamily::BuyAndHold, 1, Some(-20.0)),
        ]
    }

    #[test]
    fn default_config_matches_step5_gate() {
        let config = CmpReportConfig::default();
        assert_eq!(
            (config.symbol.as_str(), config.timeframe.as_str()),
            ("BTCUSDT", "15m")
        );
        assert_eq!(config.candles, 35_040);
        assert_eq!(
            (config.train_days, config.test_days, config.step_days),
            (30, 7, 7)
        );
        assert!((config.cost_per_side_bps() - 15.0).abs() < 1e-9);
    }

    #[test]
    fn verdict_requires_positive_compounded_after_costs() {
        let cases = [
            (CmpFamily::MaCrossover, Some(0.01), CmpVerdict::Pass),
            (CmpFamily::MaCrossover, Some(0.0), CmpVerdict::Fail),
            (CmpFamily::RsiMeanReversion, Some(-1.0), CmpVerdict::Fail),
            (CmpFamily::RsiRegime, None, CmpVerdict::NotEvaluated),
            (
                CmpFamily::RsiRegime,
                Some(f64::NAN),
                CmpVerdict::NotEvaluated,
            ),
            (CmpFamily::BuyAndHold, Some(50.0), CmpVerdict::Benchmark),
        ];
        for (family, compounded, expected) in cases {
            assert_eq!(row("x", family, 1, compounded).verdict(), expected);
        }
    }

    #[test]
    fn report_shows_method_rows_ranking_and_limits() {
        let text = render_cmp_report(&four_families(), &[], &CmpReportConfig::default());
        assert!(text.starts_with("BTCUSDT 15m strategy comparison (recorded data)\n"));
        for needle in [
            "2025-12-01..2026-11-30, 35040 candles",
            "train 30d / test 7d / step 7d",
            "selected on train only",
            "closed-bar signal, next-open fill; long-only",
            "= 15.0 bps per side",
            "20/47 (43%)",
            "-12.50%",
            "+1.25%",
            "BENCHMARK",
            "Gate summary: 1 pass | 2 fail | 0 not evaluated",
            "RSI + regime > RSI reversion > MA crossover",
            "do not predict future returns",
            "testnet-only: no orders, no keys, live trading refused",
        ] {
            assert!(text.contains(needle), "missing {needle}");
        }
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn sensitivity_rows_sort_by_cost_then_name() {
        let row = |name: &str, cost: f64, pct: Option<f64>| CmpSensitivityRow {
            name: name.to_string(),
            cost_bps_per_side: cost,
            compounded_oos_pct: pct,
        };
        let rows = vec![
            row("RSI reversion", 20.0, Some(-5.0)),
            row("MA crossover", 0.0, Some(2.0)),
            row("MA crossover", 20.0, None),
        ];
        let text = render_cmp_report(&four_families(), &rows, &CmpReportConfig::default());
        let zero = text.find("0.0 bps").expect("zero cost row");
        let twenty = text.find("20.0 bps").expect("twenty cost row");
        assert!(zero < twenty);
        assert!(text.contains("Cost sensitivity (compounded OOS"));
        assert!(text.contains("n/a"));
    }

    #[test]
    fn non_finite_values_render_na_and_rank_last() {
        assert_eq!(format_cmp_pct(-0.0), "+0.00%");
        assert_eq!(format_cmp_pct(f64::INFINITY), "n/a");
        assert_eq!(format_cmp_optional_pct(None), "n/a");
        assert_eq!(format_cmp_bps(f64::NAN), "n/a");
        assert_eq!(format_cmp_bps(15.0), "15.0 bps");
        let mut rows = four_families();
        rows[0].compounded_oos_pct = Some(f64::NAN);
        let text = render_cmp_report(&rows, &[], &CmpReportConfig::default());
        assert!(text.contains("N/A"));
        assert!(text.contains("RSI + regime > RSI reversion > MA crossover"));
    }

    #[test]
    fn labels_are_sanitised_and_empty_input_is_explicit() {
        let empty = render_cmp_report(&[], &[], &CmpReportConfig::default());
        assert!(empty.contains("(no strategy summaries:"));
        assert!(empty.contains("Cost sensitivity: (not measured)"));
        assert!(!empty.contains("Gate summary:"));
        assert!(ranked_cmp_names(&[]).is_empty());
        assert_eq!(sanitize_cmp_label("a\nb", "?"), "ab");
        assert_eq!(sanitize_cmp_label("  ", "?"), "?");
        let truncated = truncate_cmp_name("RSI + regime filter, very long descriptive name");
        assert_eq!(truncated.chars().count(), MAX_NAME_CHARS);
        assert!(truncated.ends_with('~'));
        assert_eq!(truncate_cmp_name("\n"), "unnamed");
        let mut rows = four_families();
        rows[0].name = "MA\ninjected".to_string();
        let text = render_cmp_report(&rows, &[], &CmpReportConfig::default());
        assert!(!text.contains("\ninjected"));
    }
}
