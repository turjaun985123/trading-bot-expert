//! Walk-forward fold rows view model.
//!
//! Turns per-fold walk-forward results (parameters chosen on the train
//! window only, measured on the next out-of-sample window) into table
//! rows plus an honest aggregate. Pure formatting: no I/O or orders.
//! `_pct` fields are percent units; non-finite values render `n/a` and
//! are excluded from compounding. No profitability is claimed.

/// Honesty footnote shown under the fold table.
pub const WF_FOLD_FOOTNOTE: &str = "Out-of-sample only: parameters are selected on each train \
    window and measured on the next test window. Past simulated results, after the stated \
    fees and slippage, do not predict future returns.";

/// Semantic tone of a cell (positive/negative/flat-or-missing/
/// needs-attention), mapped to colours by the GUI layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WfTone {
    Positive,
    Negative,
    Neutral,
    Warning,
}

/// Raw result of one fold: window labels and the fast/slow MA periods
/// selected on the train window, plus the measured values below.
#[derive(Debug, Clone, PartialEq)]
pub struct WfFoldInput {
    /// Zero-based fold index; rows are ordered by it.
    pub index: usize,
    pub train_label: String,
    pub test_label: String,
    pub fast_period: u32,
    pub slow_period: u32,
    /// Train-window return in percent units (selection criterion only).
    pub train_return_pct: f64,
    /// Out-of-sample return in percent units, after costs.
    pub oos_return_pct: f64,
    /// Buy-and-hold return over the same test window, percent units.
    pub buy_hold_pct: f64,
    /// Worst out-of-sample drawdown in percent units (magnitude).
    pub max_drawdown_pct: f64,
    /// Closed trades in the test window.
    pub trades: u64,
    /// Total cost charged per side, in basis points (fees + slippage).
    pub cost_bps_per_side: f64,
}

impl WfFoldInput {
    /// Whether the selected pair is a usable fast/slow combination.
    pub fn params_valid(&self) -> bool {
        self.fast_period > 0 && self.fast_period < self.slow_period
    }

    /// Out-of-sample excess over buy-and-hold, if both are finite.
    pub fn excess_pct(&self) -> Option<f64> {
        if self.oos_return_pct.is_finite() && self.buy_hold_pct.is_finite() {
            Some(self.oos_return_pct - self.buy_hold_pct)
        } else {
            None
        }
    }
}

/// One display-ready fold row: labels, selected `MA fast/slow` params
/// (tone `Warning` when invalid), formatted train/OOS/buy-and-hold/
/// excess/cumulative-OOS/drawdown percents with tones, trades, cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WfFoldRow {
    pub fold_label: String,
    pub train_label: String,
    pub test_label: String,
    pub params_label: String,
    pub params_tone: WfTone,
    pub train_return: String,
    pub oos_return: String,
    pub oos_tone: WfTone,
    pub buy_hold: String,
    pub excess: String,
    pub excess_tone: WfTone,
    pub cumulative_oos: String,
    pub max_drawdown: String,
    pub trades: String,
    pub cost_label: String,
}

/// Aggregate over all folds (finite values only): fold/measured/
/// positive counts, compounded OOS and buy-and-hold percents, best/
/// worst single-fold OOS percent, total trades, honesty footnote.
#[derive(Debug, Clone, PartialEq)]
pub struct WfFoldSummary {
    pub folds: usize,
    pub measured_folds: usize,
    pub positive_folds: usize,
    pub compounded_oos_pct: Option<f64>,
    pub compounded_buy_hold_pct: Option<f64>,
    pub best_oos_pct: Option<f64>,
    pub worst_oos_pct: Option<f64>,
    pub total_trades: u64,
    pub footnote: String,
}

impl WfFoldSummary {
    /// One-line honest headline: folds, compounded OOS vs buy-and-hold.
    pub fn headline(&self) -> String {
        format!(
            "{} folds · OOS compounded {} vs buy-and-hold {} · {}/{} folds positive",
            self.folds,
            format_optional_pct(self.compounded_oos_pct),
            format_optional_pct(self.compounded_buy_hold_pct),
            self.positive_folds,
            self.measured_folds,
        )
    }
}

/// Formats a percent-units value signed, e.g. `+4.20%`; `n/a` if
/// non-finite, and a value rounding to zero never shows `-0.00%`.
pub fn format_signed_pct(pct: f64) -> String {
    if !pct.is_finite() {
        return "n/a".to_string();
    }
    let body = format!("{:.2}", pct.abs());
    if body.bytes().all(|b| b == b'0' || b == b'.') {
        return "0.00%".to_string();
    }
    if pct < 0.0 {
        format!("-{body}%")
    } else {
        format!("+{body}%")
    }
}

/// Like [`format_signed_pct`] for an optional value.
pub fn format_optional_pct(pct: Option<f64>) -> String {
    pct.map_or_else(|| "n/a".to_string(), format_signed_pct)
}

/// Tone for a signed percent value; flat/non-finite is neutral.
pub fn tone_for_pct(pct: f64) -> WfTone {
    if !pct.is_finite() || pct.abs() <= f64::EPSILON {
        WfTone::Neutral
    } else if pct > 0.0 {
        WfTone::Positive
    } else {
        WfTone::Negative
    }
}

fn clean_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "—".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Builds rows ordered by fold index, compounding the out-of-sample
/// return across measured folds in that order. A fold whose return is
/// non-finite shows the cumulative value carried from earlier folds,
/// or `n/a` when nothing has been measured yet.
pub fn build_fold_rows(folds: &[WfFoldInput]) -> Vec<WfFoldRow> {
    let mut ordered: Vec<&WfFoldInput> = folds.iter().collect();
    ordered.sort_by_key(|fold| fold.index);
    let mut equity_factor: Option<f64> = None;
    ordered
        .into_iter()
        .map(|fold| {
            if fold.oos_return_pct.is_finite() {
                let step = 1.0 + fold.oos_return_pct / 100.0;
                equity_factor = Some(equity_factor.unwrap_or(1.0) * step);
            }
            let cumulative = equity_factor.map(|factor| (factor - 1.0) * 100.0);
            let excess = fold.excess_pct();
            let drawdown = if fold.max_drawdown_pct.is_finite() {
                -fold.max_drawdown_pct.abs()
            } else {
                fold.max_drawdown_pct
            };
            WfFoldRow {
                fold_label: format!("Fold {}", fold.index.saturating_add(1)),
                train_label: clean_label(&fold.train_label),
                test_label: clean_label(&fold.test_label),
                params_label: format!("MA {}/{}", fold.fast_period, fold.slow_period),
                params_tone: if fold.params_valid() {
                    WfTone::Neutral
                } else {
                    WfTone::Warning
                },
                train_return: format_signed_pct(fold.train_return_pct),
                oos_return: format_signed_pct(fold.oos_return_pct),
                oos_tone: tone_for_pct(fold.oos_return_pct),
                buy_hold: format_signed_pct(fold.buy_hold_pct),
                excess: format_optional_pct(excess),
                excess_tone: excess.map_or(WfTone::Neutral, tone_for_pct),
                cumulative_oos: format_optional_pct(cumulative),
                max_drawdown: format_signed_pct(drawdown),
                trades: fold.trades.to_string(),
                cost_label: if fold.cost_bps_per_side.is_finite() {
                    format!("{:.1} bps/side", fold.cost_bps_per_side)
                } else {
                    "n/a".to_string()
                },
            }
        })
        .collect()
}

/// Compounds percent-unit returns: `[(1 + r/100)…] - 1`, in percent.
/// Non-finite entries are skipped; `None` when none are finite.
pub fn compound_pct(returns_pct: impl Iterator<Item = f64>) -> Option<f64> {
    let mut factor: Option<f64> = None;
    for pct in returns_pct {
        if pct.is_finite() {
            factor = Some(factor.unwrap_or(1.0) * (1.0 + pct / 100.0));
        }
    }
    factor.map(|value| (value - 1.0) * 100.0)
}

/// Aggregates folds into a [`WfFoldSummary`] (order-independent).
pub fn summarize_folds(folds: &[WfFoldInput]) -> WfFoldSummary {
    let measured: Vec<f64> = folds
        .iter()
        .map(|fold| fold.oos_return_pct)
        .filter(|pct| pct.is_finite())
        .collect();
    WfFoldSummary {
        folds: folds.len(),
        measured_folds: measured.len(),
        positive_folds: measured.iter().filter(|pct| **pct > 0.0).count(),
        compounded_oos_pct: compound_pct(folds.iter().map(|fold| fold.oos_return_pct)),
        compounded_buy_hold_pct: compound_pct(folds.iter().map(|fold| fold.buy_hold_pct)),
        best_oos_pct: measured.iter().copied().reduce(f64::max),
        worst_oos_pct: measured.iter().copied().reduce(f64::min),
        total_trades: folds.iter().map(|fold| fold.trades).sum(),
        footnote: WF_FOLD_FOOTNOTE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(index: usize, fast: u32, slow: u32, oos: f64, hold: f64) -> WfFoldInput {
        WfFoldInput {
            index,
            train_label: "2026-09-01..2026-10-01".to_string(),
            test_label: "2026-10-01..2026-10-08".to_string(),
            fast_period: fast,
            slow_period: slow,
            train_return_pct: 4.2,
            oos_return_pct: oos,
            buy_hold_pct: hold,
            max_drawdown_pct: 3.5,
            trades: 6,
            cost_bps_per_side: 15.0,
        }
    }

    #[test]
    fn rows_format_values_and_tones() {
        let rows = build_fold_rows(&[fold(0, 9, 21, -2.5, -4.0)]);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.fold_label, "Fold 1");
        assert_eq!(row.params_label, "MA 9/21");
        assert_eq!(row.params_tone, WfTone::Neutral);
        assert_eq!(row.oos_return, "-2.50%");
        assert_eq!(row.oos_tone, WfTone::Negative);
        assert_eq!(row.buy_hold, "-4.00%");
        assert_eq!(row.excess, "+1.50%");
        assert_eq!(row.excess_tone, WfTone::Positive);
        assert_eq!(row.max_drawdown, "-3.50%");
        assert_eq!(row.cost_label, "15.0 bps/side");
    }

    #[test]
    fn rows_sort_by_index_and_compound_cumulatively() {
        let rows = build_fold_rows(&[fold(1, 5, 30, 10.0, 0.0), fold(0, 9, 21, 10.0, 0.0)]);
        assert_eq!(rows[0].fold_label, "Fold 1");
        assert_eq!(rows[0].cumulative_oos, "+10.00%");
        // 1.10 * 1.10 - 1 = 21%, not the arithmetic sum of 20%.
        assert_eq!(rows[1].cumulative_oos, "+21.00%");
    }

    #[test]
    fn invalid_params_and_blank_labels_are_flagged() {
        let mut bad = fold(0, 21, 21, 1.0, 1.0);
        bad.test_label = "  ".to_string();
        assert!(!bad.params_valid());
        let rows = build_fold_rows(&[bad]);
        assert_eq!(rows[0].params_tone, WfTone::Warning);
        assert_eq!(rows[0].test_label, "—");
    }

    #[test]
    fn non_finite_values_render_na_and_are_skipped() {
        let rows = build_fold_rows(&[
            fold(0, 9, 21, f64::NAN, f64::INFINITY),
            fold(1, 9, 21, -10.0, -10.0),
        ]);
        assert_eq!(rows[0].oos_return, "n/a");
        assert_eq!(rows[0].excess, "n/a");
        assert_eq!(rows[0].cumulative_oos, "n/a");
        assert_eq!(rows[1].cumulative_oos, "-10.00%");
        assert_eq!(format_signed_pct(-0.001), "0.00%");
        assert_eq!(tone_for_pct(f64::NAN), WfTone::Neutral);
    }

    #[test]
    fn summary_compounds_and_counts_honestly() {
        let folds = vec![
            fold(0, 9, 21, -10.0, -20.0),
            fold(1, 5, 50, 5.0, -5.0),
            fold(2, 12, 30, f64::NAN, 1.0),
        ];
        let summary = summarize_folds(&folds);
        assert_eq!(summary.folds, 3);
        assert_eq!(summary.measured_folds, 2);
        assert_eq!(summary.positive_folds, 1);
        assert_eq!(summary.total_trades, 18);
        let oos = summary.compounded_oos_pct.unwrap_or(0.0);
        assert!((oos - (-5.5)).abs() < 1e-9); // 0.90 * 1.05 - 1
        let hold = summary.compounded_buy_hold_pct.unwrap_or(0.0);
        assert!((hold - (-23.24)).abs() < 1e-9); // 0.80 * 0.95 * 1.01 - 1
        assert!((summary.best_oos_pct.unwrap_or(0.0) - 5.0).abs() < 1e-9);
        assert!((summary.worst_oos_pct.unwrap_or(0.0) - (-10.0)).abs() < 1e-9);
        assert!(summary.headline().contains("OOS compounded -5.50%"));
        assert!(summary.footnote.contains("do not predict"));
    }

    #[test]
    fn empty_input_is_safe() {
        assert!(build_fold_rows(&[]).is_empty());
        let summary = summarize_folds(&[]);
        assert_eq!(summary.folds, 0);
        assert_eq!(summary.compounded_oos_pct, None);
        assert!(summary.headline().contains("n/a"));
        assert_eq!(compound_pct([f64::NAN].into_iter()), None);
    }

    #[test]
    fn excess_needs_both_sides_finite() {
        assert_eq!(fold(0, 9, 21, 2.0, 5.0).excess_pct(), Some(-3.0));
        assert_eq!(fold(0, 9, 21, f64::NAN, 5.0).excess_pct(), None);
        assert_eq!(format_optional_pct(None), "n/a");
        assert_eq!(format_signed_pct(0.0), "0.00%");
    }
}
