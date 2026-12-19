//! Honest disclaimer lines for walk-forward backtest reports.
//!
//! A walk-forward report describes what a strategy *would have done* on
//! recorded data over one measured period. It is not evidence that the
//! strategy will make money later, and a smaller loss than buy-and-hold
//! is still a loss. These lines say so plainly, next to the numbers, so
//! a report cannot be quoted without its limits attached.
//!
//! The wording is deliberately measured-results-only: no profit claim,
//! no accuracy claim, no prediction. Callers supply the measured
//! context (symbol, period, fold design, cost assumption) so the
//! disclaimer always matches the run it is printed under.

/// Heading printed above the disclaimer block in text reports.
pub const DISCLAIMER_HEADING: &str = "Disclaimer (measured results only):";

/// One-line disclaimer for summaries, CSV footers, and log lines.
pub const SHORT_DISCLAIMER: &str = "Measured walk-forward result on recorded data for the stated \
period only; not a prediction, not financial advice, and no live orders were placed.";

/// Phrases that must never appear in a report this module produces.
///
/// Matching is case-insensitive substring matching. The list is a guard
/// rail for report text assembled elsewhere, not a legal review.
pub const FORBIDDEN_CLAIMS: &[&str] = &[
    "guaranteed profit",
    "guaranteed return",
    "will profit",
    "will make money",
    "risk-free",
    "risk free",
    "sure profit",
    "accurate prediction",
    "proven profitable",
    "beat the market",
];

/// Measured context a disclaimer is printed for.
///
/// Fields are public so the CLI can fill them from the actual run.
/// [`WfDisclaimerContext::default`] holds the Step 4 recorded-data
/// setup (BTCUSDT 15m, Sep-Nov 2026); override any field that differs
/// rather than printing a disclaimer for a run that did not happen.
#[derive(Debug, Clone, PartialEq)]
pub struct WfDisclaimerContext {
    /// Trading symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Bar timeframe label, for example `15m`.
    pub timeframe: String,
    /// Human label of the measured period, for example `Sep-Nov 2026`.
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
}

impl Default for WfDisclaimerContext {
    /// Step 4 recorded-data setup: BTCUSDT 15m, Sep-Nov 2026,
    /// 8,736 candles, 30d train / 7d test / 7d step, 10 bps fee plus
    /// 5 bps slippage per side.
    fn default() -> Self {
        Self {
            symbol: "BTCUSDT".to_string(),
            timeframe: "15m".to_string(),
            period_label: "Sep-Nov 2026".to_string(),
            candles: 8_736,
            folds: 8,
            train_days: 30,
            test_days: 7,
            step_days: 7,
            fee_bps_per_side: 10.0,
            slippage_bps_per_side: 5.0,
        }
    }
}

impl WfDisclaimerContext {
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

    /// Problems that make this context unfit to print as measured fact.
    ///
    /// An empty result means the context is internally consistent; it
    /// does not mean the underlying data or strategy is sound.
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
        issues
    }

    /// The disclaimer as individual lines, without a heading.
    ///
    /// Every line is a complete statement so lines can be reordered,
    /// prefixed (for example with `# ` in CSV), or printed alone.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let symbol = clean_label(&self.symbol, "unknown symbol");
        let timeframe = clean_label(&self.timeframe, "unknown timeframe");
        let period = clean_label(&self.period_label, "an unspecified period");
        let mut lines = vec![
            format!(
                "Measured results only: {symbol} {timeframe} on recorded data \
                 for {period} ({} candles). Nothing here describes any other period.",
                self.candles,
            ),
            format!(
                "Walk-forward design: {}d train / {}d test / {}d step over {} fold(s); \
                 parameters were selected on each train window only and scored \
                 out-of-sample on the following test window.",
                self.train_days, self.test_days, self.step_days, self.folds,
            ),
            "Execution model: closed-bar signal, fill at the next bar open, \
             long-only. Real fills, latency, and liquidity would differ."
                .to_string(),
            format!(
                "Cost assumption: {} bps fee + {} bps slippage = {} bps per side. \
                 Results change with the cost assumption; see the sensitivity table.",
                format_bps(self.fee_bps_per_side),
                format_bps(self.slippage_bps_per_side),
                format_bps(self.total_cost_bps_per_side()),
            ),
            "A measured period does not predict a future one. Market conditions \
             change, and losing less than buy-and-hold is still losing money."
                .to_string(),
            "Limits: one symbol, one timeframe, one short recorded period, and few \
             folds. That is not statistical proof, and searching a parameter grid \
             can still overfit despite out-of-sample scoring."
                .to_string(),
            "Recorded archive data may contain gaps or errors. This is research \
             output, not financial advice; no live trading and no orders were placed."
                .to_string(),
        ];
        for issue in self.issues() {
            lines.push(format!("Warning: {issue}."));
        }
        lines
    }

    /// The full disclaimer block: heading plus lines, no trailing newline.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::from(DISCLAIMER_HEADING);
        for line in self.lines() {
            out.push('\n');
            out.push_str("- ");
            out.push_str(&line);
        }
        out
    }
}

/// Returns `true` when `text` contains a forbidden profit-style claim.
///
/// Use it as a final check on assembled report text before printing.
#[must_use]
pub fn has_forbidden_claim(text: &str) -> bool {
    let lowered = text.to_ascii_lowercase();
    FORBIDDEN_CLAIMS
        .iter()
        .any(|phrase| lowered.contains(phrase))
}

/// Collapses whitespace/control characters in a label to single spaces.
///
/// Falls back to `fallback` when nothing printable remains, so a blank
/// symbol can never silently turn into a blank claim.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_context_is_step4_recorded_setup() {
        let ctx = WfDisclaimerContext::default();
        assert_eq!(ctx.symbol, "BTCUSDT");
        assert_eq!(ctx.timeframe, "15m");
        assert_eq!(ctx.candles, 8_736);
        assert_eq!(ctx.folds, 8);
        assert!((ctx.total_cost_bps_per_side() - 15.0).abs() < f64::EPSILON);
        assert!(ctx.issues().is_empty());
    }

    #[test]
    fn lines_state_measured_period_and_train_only_selection() {
        let text = WfDisclaimerContext::default().render();
        assert!(text.starts_with(DISCLAIMER_HEADING));
        assert!(text.contains("Sep-Nov 2026"));
        assert!(text.contains("8736 candles"));
        assert!(text.contains("30d train / 7d test / 7d step"));
        assert!(text.contains("selected on each train window only"));
        assert!(text.contains("out-of-sample"));
    }

    #[test]
    fn lines_state_execution_model_and_costs() {
        let text = WfDisclaimerContext::default().render();
        assert!(text.contains("closed-bar signal"));
        assert!(text.contains("next bar open"));
        assert!(text.contains("long-only"));
        assert!(text.contains("10.0 bps fee + 5.0 bps slippage = 15.0 bps per side"));
    }

    #[test]
    fn disclaimer_makes_no_forbidden_claim() {
        let ctx = WfDisclaimerContext::default();
        assert!(!has_forbidden_claim(&ctx.render()));
        assert!(!has_forbidden_claim(SHORT_DISCLAIMER));
        for line in ctx.lines() {
            assert!(!has_forbidden_claim(&line), "line claims too much: {line}");
            assert!(line.len() <= 220, "line too long to scan: {line}");
        }
    }

    #[test]
    fn forbidden_claim_detector_catches_hype_case_insensitively() {
        assert!(has_forbidden_claim("This gives Guaranteed Profit!"));
        assert!(has_forbidden_claim("a RISK-FREE strategy"));
        assert!(!has_forbidden_claim("measured loss over the stated period"));
    }

    #[test]
    fn blank_labels_fall_back_instead_of_blank_claims() {
        let ctx = WfDisclaimerContext {
            symbol: "  \n\t ".to_string(),
            period_label: String::new(),
            ..WfDisclaimerContext::default()
        };
        let text = ctx.render();
        assert!(text.contains("unknown symbol"));
        assert!(text.contains("an unspecified period"));
    }

    #[test]
    fn zero_folds_and_candles_produce_warnings() {
        let ctx = WfDisclaimerContext {
            candles: 0,
            folds: 0,
            ..WfDisclaimerContext::default()
        };
        assert_eq!(ctx.issues().len(), 2);
        let text = ctx.render();
        assert!(text.contains("Warning: no recorded candles"));
        assert!(text.contains("Warning: no completed test folds"));
    }

    #[test]
    fn non_finite_cost_renders_na_not_a_number() {
        let ctx = WfDisclaimerContext {
            fee_bps_per_side: f64::NAN,
            ..WfDisclaimerContext::default()
        };
        assert!(ctx.total_cost_bps_per_side().is_nan());
        assert!(ctx.render().contains("n/a bps fee"));
        assert!(!ctx.issues().is_empty());
    }

    #[test]
    fn render_has_no_trailing_newline_and_one_bullet_per_line() {
        let ctx = WfDisclaimerContext::default();
        let text = ctx.render();
        assert!(!text.ends_with('\n'));
        assert_eq!(text.lines().count(), ctx.lines().len() + 1);
        assert!(text.lines().skip(1).all(|line| line.starts_with("- ")));
    }
}
