//! Disclaimer and footer lines for the Step 5 strategy comparison.
//!
//! The comparison scores four things on the same recorded data and the
//! same walk-forward folds: an MA crossover grid, RSI mean-reversion,
//! RSI plus a regime filter, and buy-and-hold. A table like that is
//! easy to quote out of context, so every report carries this footer:
//! the measured period, the cost assumption, the pass gate, and the
//! plain statement that a measured result is not a profit claim.
//!
//! Negative results stay negative here. A strategy that lost money
//! out-of-sample, or merely lost less than buy-and-hold, has not
//! passed anything, and these lines never soften that into a win.

/// Heading printed above the footer block in text reports.
pub const CMP_DISCLAIMER_HEADING: &str = "Disclaimer (measured comparison only):";

/// One-line footer for summaries, CSV footers, and log lines.
pub const CMP_SHORT_FOOTER: &str = "Measured walk-forward comparison on recorded data for the \
stated period only, after the stated costs; not a prediction, not financial advice, and no \
orders were placed.";

/// Phrases that must never appear in a comparison report.
///
/// Matching is case-insensitive substring matching. This is a guard
/// rail for report text assembled elsewhere, not a legal review.
pub const CMP_FORBIDDEN_CLAIMS: &[&str] = &[
    "guaranteed profit",
    "guaranteed return",
    "will profit",
    "will make money",
    "risk-free",
    "risk free",
    "sure profit",
    "accurate prediction",
    "proven profitable",
    "best strategy",
    "beat the market",
];

/// Measured context a comparison footer is printed for.
///
/// Fields are public so the CLI fills them from the actual run.
/// [`CmpDisclaimerContext::default`] holds the Step 5 setup
/// (BTCUSDT 15m, 2025-12-01..2026-11-30); override any field that
/// differs rather than printing a footer for a run that did not happen.
#[derive(Debug, Clone, PartialEq)]
pub struct CmpDisclaimerContext {
    /// Trading symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Bar timeframe label, for example `15m`.
    pub timeframe: String,
    /// Human label of the measured period, for example `2025-12-01..2026-11-30`.
    pub period_label: String,
    /// Number of recorded candles in the measured dataset.
    pub candles: usize,
    /// Number of completed walk-forward test folds.
    pub folds: usize,
    /// Training window length in days for each fold.
    pub train_days: u32,
    /// Out-of-sample test window length in days for each fold.
    pub test_days: u32,
    /// Step between fold starts in days.
    pub step_days: u32,
    /// Fee charged per side, in basis points.
    pub fee_bps_per_side: f64,
    /// Slippage charged per side, in basis points.
    pub slippage_bps_per_side: f64,
    /// Cost sensitivity levels also checked, in basis points.
    pub sensitivity_bps: Vec<f64>,
    /// Parameter combinations searched for the MA crossover grid.
    pub ma_combos: usize,
    /// Parameter combinations searched for RSI mean-reversion.
    pub rsi_combos: usize,
    /// Parameter combinations searched for RSI plus regime filter.
    pub rsi_regime_combos: usize,
}

impl Default for CmpDisclaimerContext {
    /// Step 5 recorded-data setup: BTCUSDT 15m,
    /// 2025-12-01..2026-11-30, 35,040 candles, 47 folds of
    /// 30d train / 7d test / 7d step, 10 bps fee plus 5 bps
    /// slippage per side, sensitivity at 0/5/10/15/20 bps, and
    /// grids of 15 MA, 12 RSI, and 36 RSI-plus-regime combinations.
    fn default() -> Self {
        Self {
            symbol: "BTCUSDT".to_string(),
            timeframe: "15m".to_string(),
            period_label: "2025-12-01..2026-11-30".to_string(),
            candles: 35_040,
            folds: 47,
            train_days: 30,
            test_days: 7,
            step_days: 7,
            fee_bps_per_side: 10.0,
            slippage_bps_per_side: 5.0,
            sensitivity_bps: vec![0.0, 5.0, 10.0, 15.0, 20.0],
            ma_combos: 15,
            rsi_combos: 12,
            rsi_regime_combos: 36,
        }
    }
}

impl CmpDisclaimerContext {
    /// Total cost charged per side (fee + slippage), in basis points.
    ///
    /// Returns `f64::NAN` when either input is not finite, which the
    /// formatter renders as `n/a` rather than a misleading number.
    #[must_use]
    pub fn total_cost_bps_per_side(&self) -> f64 {
        if self.fee_bps_per_side.is_finite() && self.slippage_bps_per_side.is_finite() {
            self.fee_bps_per_side + self.slippage_bps_per_side
        } else {
            f64::NAN
        }
    }

    /// Total parameter combinations searched across all three grids.
    ///
    /// The larger this number, the more chances one combination had
    /// to look good on the measured period by luck alone.
    #[must_use]
    pub fn total_combos(&self) -> usize {
        self.ma_combos
            .saturating_add(self.rsi_combos)
            .saturating_add(self.rsi_regime_combos)
    }

    /// Problems that make this context unfit to print as measured fact.
    ///
    /// An empty result means the context is internally consistent; it
    /// does not mean the underlying data or any strategy is sound.
    #[must_use]
    pub fn issues(&self) -> Vec<&'static str> {
        let mut issues = Vec::new();
        if self.candles == 0 {
            issues.push("no recorded candles: nothing was measured");
        }
        if self.folds == 0 {
            issues.push("no completed test folds: there is no out-of-sample result");
        }
        if self.train_days == 0 || self.test_days == 0 || self.step_days == 0 {
            issues.push("fold design has a zero-length window");
        }
        if !self.total_cost_bps_per_side().is_finite() {
            issues.push("cost assumption is not a finite number");
        }
        if self.sensitivity_bps.iter().any(|level| !level.is_finite()) {
            issues.push("a cost sensitivity level is not a finite number");
        }
        if self.total_combos() == 0 {
            issues.push("no parameter combinations were searched");
        }
        issues
    }

    /// The footer as individual lines, without a heading.
    ///
    /// Every line is a complete statement so lines can be prefixed
    /// (for example with `# ` in CSV) or printed alone.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let symbol = clean_label(&self.symbol, "unknown symbol");
        let timeframe = clean_label(&self.timeframe, "unknown timeframe");
        let period = clean_label(&self.period_label, "an unspecified period");
        let mut lines = vec![
            format!(
                "Measured period: {symbol} {timeframe} on recorded data for \
                 {period} ({} candles). Nothing here describes any other period.",
                self.candles,
            ),
            format!(
                "Compared on identical folds: MA crossover ({} combos), RSI \
                 mean-reversion ({} combos), RSI + regime filter ({} combos), \
                 and buy-and-hold. Parameters were selected on each train \
                 window only.",
                self.ma_combos, self.rsi_combos, self.rsi_regime_combos,
            ),
            format!(
                "Walk-forward design: {}d train / {}d test / {}d step over {} \
                 fold(s), scored out-of-sample. Execution model: closed-bar \
                 signal, fill at the next bar open, long-only.",
                self.train_days, self.test_days, self.step_days, self.folds,
            ),
            format!(
                "Costs: {} bps fee + {} bps slippage = {} bps per side by \
                 default. Sensitivity was also checked at {} bps; results \
                 change with the cost assumption.",
                format_bps(self.fee_bps_per_side),
                format_bps(self.slippage_bps_per_side),
                format_bps(self.total_cost_bps_per_side()),
                format_levels(&self.sensitivity_bps),
            ),
            "Pass gate: a strategy passes only if its out-of-sample compounded \
             return is positive after costs. A negative result is a negative \
             result, and losing less than buy-and-hold is still losing money."
                .to_string(),
            format!(
                "Selection warning: {} combinations were searched on one symbol, \
                 one timeframe, and one measured period. The top-ranked row can \
                 be luck, and ranking first is not statistical proof.",
                self.total_combos(),
            ),
            "A measured period does not predict a future one. This is research \
             output, not financial advice and not a profit or accuracy claim; \
             execution stays Binance Spot testnet-only, with no orders and no keys."
                .to_string(),
        ];
        for issue in self.issues() {
            lines.push(format!("Warning: {issue}."));
        }
        lines
    }

    /// The full footer block: heading plus bulleted lines, no trailing newline.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::from(CMP_DISCLAIMER_HEADING);
        for line in self.lines() {
            out.push('\n');
            out.push_str("- ");
            out.push_str(&line);
        }
        out
    }

    /// Footer lines each prefixed with `prefix`, for CSV or log output.
    ///
    /// Pass `"# "` for CSV comment footers. No heading is added, so
    /// the caller controls where the block sits in the file.
    #[must_use]
    pub fn render_prefixed(&self, prefix: &str) -> String {
        self.lines()
            .iter()
            .map(|line| format!("{prefix}{line}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// One honest verdict line for a strategy's measured out-of-sample return.
///
/// `oos_compounded_return` is a fraction (for example `-0.04` for
/// -4%). Passing means only that the measured return was positive
/// after costs on the stated period; it claims nothing about the
/// future. A non-finite value is reported as unmeasured, never as a pass.
#[must_use]
pub fn verdict_line(strategy: &str, oos_compounded_return: f64) -> String {
    let name = clean_label(strategy, "unnamed strategy");
    if !oos_compounded_return.is_finite() {
        return format!("{name}: no finite measured result; pass gate not met.");
    }
    let percent = oos_compounded_return * 100.0;
    if oos_compounded_return > 0.0 {
        format!(
            "{name}: {percent:.2}% out-of-sample after costs on the measured \
             period; pass gate met for that period only, not a profit claim."
        )
    } else {
        format!(
            "{name}: {percent:.2}% out-of-sample after costs on the measured \
             period; pass gate not met."
        )
    }
}

/// Returns `true` when `text` contains a forbidden profit-style claim.
///
/// Use it as a final check on assembled report text before printing.
#[must_use]
pub fn has_forbidden_cmp_claim(text: &str) -> bool {
    let lowered = text.to_ascii_lowercase();
    CMP_FORBIDDEN_CLAIMS
        .iter()
        .any(|phrase| lowered.contains(phrase))
}

/// Collapses whitespace/control characters in a label to single spaces.
///
/// Falls back to `fallback` when nothing printable remains, so a blank
/// label can never silently turn into a blank claim.
fn clean_label(value: &str, fallback: &str) -> String {
    let cleaned = value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

/// Formats a basis-point value with one decimal, or `n/a` if not finite.
fn format_bps(value: f64) -> String {
    if value.is_finite() {
        format!("{value:.1}")
    } else {
        "n/a".to_string()
    }
}

/// Formats sensitivity levels as `0.0/5.0/10.0`, or `none` when empty.
fn format_levels(levels: &[f64]) -> String {
    if levels.is_empty() {
        return "none".to_string();
    }
    levels
        .iter()
        .map(|level| format_bps(*level))
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_context_is_step5_recorded_setup() {
        let ctx = CmpDisclaimerContext::default();
        assert_eq!(ctx.symbol, "BTCUSDT");
        assert_eq!(ctx.timeframe, "15m");
        assert_eq!(ctx.period_label, "2025-12-01..2026-11-30");
        assert_eq!(ctx.candles, 35_040);
        assert_eq!(ctx.folds, 47);
        assert_eq!(ctx.total_combos(), 63);
        assert!((ctx.total_cost_bps_per_side() - 15.0).abs() < f64::EPSILON);
        assert!(ctx.issues().is_empty());
    }

    #[test]
    fn lines_state_measured_period_and_compared_strategies() {
        let text = CmpDisclaimerContext::default().render();
        assert!(text.starts_with(CMP_DISCLAIMER_HEADING));
        assert!(text.contains("2025-12-01..2026-11-30"));
        assert!(text.contains("35040 candles"));
        assert!(text.contains("MA crossover (15 combos)"));
        assert!(text.contains("RSI + regime filter (36 combos)"));
        assert!(text.contains("buy-and-hold"));
        assert!(text.contains("selected on each train window only"));
    }

    #[test]
    fn lines_state_costs_sensitivity_and_pass_gate() {
        let text = CmpDisclaimerContext::default().render();
        assert!(text.contains("10.0 bps fee + 5.0 bps slippage = 15.0 bps per side"));
        assert!(text.contains("0.0/5.0/10.0/15.0/20.0 bps"));
        assert!(text.contains("positive after costs"));
        assert!(text.contains("losing less than buy-and-hold is still losing money"));
        assert!(text.contains("testnet-only"));
        assert!(text.contains("no orders and no keys"));
    }

    #[test]
    fn footer_makes_no_forbidden_claim() {
        let ctx = CmpDisclaimerContext::default();
        assert!(!has_forbidden_cmp_claim(&ctx.render()));
        assert!(!has_forbidden_cmp_claim(CMP_SHORT_FOOTER));
        for line in ctx.lines() {
            assert!(
                !has_forbidden_cmp_claim(&line),
                "line claims too much: {line}"
            );
            assert!(line.len() <= 260, "line too long to scan: {line}");
        }
    }

    #[test]
    fn forbidden_claim_detector_catches_hype_case_insensitively() {
        assert!(has_forbidden_cmp_claim(
            "the Best Strategy, guaranteed profit"
        ));
        assert!(has_forbidden_cmp_claim("a RISK-FREE winner"));
        assert!(!has_forbidden_cmp_claim(
            "measured loss over the stated period"
        ));
    }

    #[test]
    fn verdict_line_reports_negative_as_not_passing() {
        let line = verdict_line("RSI mean-reversion", -0.04);
        assert!(line.contains("-4.00%"));
        assert!(line.contains("pass gate not met"));
        let zero = verdict_line("MA crossover", 0.0);
        assert!(zero.contains("pass gate not met"));
    }

    #[test]
    fn verdict_line_positive_passes_for_measured_period_only() {
        let line = verdict_line("RSI + regime filter", 0.025);
        assert!(line.contains("2.50%"));
        assert!(line.contains("pass gate met for that period only"));
        assert!(line.contains("not a profit claim"));
        assert!(!has_forbidden_cmp_claim(&line));
    }

    #[test]
    fn verdict_line_non_finite_is_unmeasured_never_a_pass() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let line = verdict_line("MA crossover", value);
            assert!(line.contains("no finite measured result"));
            assert!(line.contains("pass gate not met"));
        }
        assert!(verdict_line("  ", -0.01).starts_with("unnamed strategy:"));
    }

    #[test]
    fn blank_labels_and_bad_context_produce_fallbacks_and_warnings() {
        let ctx = CmpDisclaimerContext {
            symbol: "  \n\t ".to_string(),
            period_label: String::new(),
            candles: 0,
            folds: 0,
            fee_bps_per_side: f64::NAN,
            sensitivity_bps: vec![f64::INFINITY],
            ..CmpDisclaimerContext::default()
        };
        let text = ctx.render();
        assert!(text.contains("unknown symbol"));
        assert!(text.contains("an unspecified period"));
        assert!(text.contains("n/a bps fee"));
        assert_eq!(ctx.issues().len(), 4);
        assert!(text.contains("Warning: no recorded candles"));
    }

    #[test]
    fn render_and_prefixed_forms_have_no_trailing_newline() {
        let ctx = CmpDisclaimerContext::default();
        let text = ctx.render();
        assert!(!text.ends_with('\n'));
        assert_eq!(text.lines().count(), ctx.lines().len() + 1);
        assert!(text.lines().skip(1).all(|line| line.starts_with("- ")));
        let csv = ctx.render_prefixed("# ");
        assert!(!csv.ends_with('\n'));
        assert_eq!(csv.lines().count(), ctx.lines().len());
        assert!(csv.lines().all(|line| line.starts_with("# ")));
    }
}
