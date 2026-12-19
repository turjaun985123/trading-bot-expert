//! Profit factor for walk-forward out-of-sample (OOS) trade results.
//!
//! Profit factor is `gross_profit / gross_loss`, where `gross_profit` is the
//! sum of positive per-trade PnL values and `gross_loss` is the magnitude
//! (a non-negative number) of the sum of negative per-trade PnL values.
//! Inputs are expected to already include fees and slippage; this module
//! only aggregates the PnL values it is given and makes no claim about
//! future performance.
//!
//! Edge cases are represented explicitly instead of leaking a bare `NaN`:
//!
//! - No winning and no losing trades (empty input, or all breakeven):
//!   profit factor is undefined and reported as `None`.
//! - Winning trades but no losing trades: profit factor is
//!   `Some(f64::INFINITY)`. This is a small-sample artefact as often as a
//!   sign of quality, so callers should show the trade count alongside it.
//! - Losing trades but no winning trades: profit factor is `Some(0.0)`.
//! - Non-finite PnL entries (`NaN`, infinities) are ignored for the totals
//!   and counted in [`ProfitFactorReport::invalid_count`] so data problems
//!   stay visible instead of silently poisoning the metric.

/// Aggregated profit-factor statistics for a set of closed trades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProfitFactorReport {
    /// Sum of positive PnL values; always `>= 0.0`.
    pub gross_profit: f64,
    /// Magnitude of the sum of negative PnL values; always `>= 0.0`.
    pub gross_loss: f64,
    /// `gross_profit - gross_loss`.
    pub net_pnl: f64,
    /// `Some(gross_profit / gross_loss)`, `Some(f64::INFINITY)` when there
    /// are profits but no losses, or `None` when undefined (no profits and
    /// no losses).
    pub profit_factor: Option<f64>,
    /// Number of finite PnL entries considered.
    pub trade_count: usize,
    /// Number of entries with PnL `> 0.0`.
    pub winning_trades: usize,
    /// Number of entries with PnL `< 0.0`.
    pub losing_trades: usize,
    /// Number of entries with PnL exactly `0.0` (including `-0.0`).
    pub breakeven_trades: usize,
    /// Number of non-finite entries that were ignored.
    pub invalid_count: usize,
}

impl ProfitFactorReport {
    /// Returns `true` when the profit factor is defined and above `1.0`,
    /// i.e. gross profit exceeded gross loss on these trades. An infinite
    /// profit factor counts; an undefined one does not.
    pub fn is_above_one(&self) -> bool {
        matches!(self.profit_factor, Some(pf) if pf > 1.0)
    }

    /// Returns `true` when there were profits but no losses, so the profit
    /// factor is infinite rather than a finite ratio.
    pub fn is_infinite(&self) -> bool {
        matches!(self.profit_factor, Some(pf) if pf.is_infinite())
    }
}

/// Computes the profit factor from gross totals.
///
/// `gross_loss` is a magnitude and is expected to be non-negative; a
/// negative value is treated by magnitude so a signed loss total passed by
/// mistake still yields the intended ratio. Non-finite totals, or totals
/// that are both zero, yield `None`. A positive profit with zero loss
/// yields `Some(f64::INFINITY)`; zero profit with a positive loss yields
/// `Some(0.0)`.
pub fn profit_factor_from_totals(gross_profit: f64, gross_loss: f64) -> Option<f64> {
    if !gross_profit.is_finite() || !gross_loss.is_finite() {
        return None;
    }
    let profit = gross_profit.max(0.0);
    let loss = gross_loss.abs();
    if loss == 0.0 {
        if profit == 0.0 {
            None
        } else {
            Some(f64::INFINITY)
        }
    } else {
        Some(profit / loss)
    }
}

/// Builds a [`ProfitFactorReport`] from per-trade PnL values.
///
/// The values may be in currency units or in return fractions, as long as
/// they are consistent; the ratio itself is unit-free. Non-finite entries
/// are ignored for the totals and counted as invalid.
pub fn profit_factor_report(trade_pnls: &[f64]) -> ProfitFactorReport {
    let mut gross_profit = 0.0_f64;
    let mut gross_loss = 0.0_f64;
    let mut winning_trades = 0_usize;
    let mut losing_trades = 0_usize;
    let mut breakeven_trades = 0_usize;
    let mut invalid_count = 0_usize;

    for &pnl in trade_pnls {
        if !pnl.is_finite() {
            invalid_count += 1;
        } else if pnl > 0.0 {
            gross_profit += pnl;
            winning_trades += 1;
        } else if pnl < 0.0 {
            gross_loss += -pnl;
            losing_trades += 1;
        } else {
            breakeven_trades += 1;
        }
    }

    ProfitFactorReport {
        gross_profit,
        gross_loss,
        net_pnl: gross_profit - gross_loss,
        profit_factor: profit_factor_from_totals(gross_profit, gross_loss),
        trade_count: winning_trades + losing_trades + breakeven_trades,
        winning_trades,
        losing_trades,
        breakeven_trades,
        invalid_count,
    }
}

/// Convenience wrapper returning only the profit factor for `trade_pnls`.
///
/// See the module docs for the infinite and undefined cases.
pub fn profit_factor(trade_pnls: &[f64]) -> Option<f64> {
    profit_factor_report(trade_pnls).profit_factor
}

/// Formats a profit factor for reports: `"n/a"` when undefined, `"inf"`
/// when infinite, otherwise the value with two decimal places.
pub fn format_profit_factor(profit_factor: Option<f64>) -> String {
    match profit_factor {
        None => "n/a".to_string(),
        Some(pf) if pf.is_infinite() => "inf".to_string(),
        Some(pf) if pf.is_nan() => "n/a".to_string(),
        Some(pf) => format!("{pf:.2}"),
    }
}

/// Combines per-fold reports into one pooled report by summing the gross
/// totals and counts, then recomputing the ratio from the pooled totals.
///
/// Pooling gross totals (rather than averaging per-fold ratios) keeps a
/// fold with no losses from dominating the aggregate with an infinite
/// ratio, and weights folds by their actual traded PnL.
pub fn pool_reports(reports: &[ProfitFactorReport]) -> ProfitFactorReport {
    let mut pooled = ProfitFactorReport {
        gross_profit: 0.0,
        gross_loss: 0.0,
        net_pnl: 0.0,
        profit_factor: None,
        trade_count: 0,
        winning_trades: 0,
        losing_trades: 0,
        breakeven_trades: 0,
        invalid_count: 0,
    };
    for report in reports {
        pooled.gross_profit += report.gross_profit;
        pooled.gross_loss += report.gross_loss;
        pooled.trade_count += report.trade_count;
        pooled.winning_trades += report.winning_trades;
        pooled.losing_trades += report.losing_trades;
        pooled.breakeven_trades += report.breakeven_trades;
        pooled.invalid_count += report.invalid_count;
    }
    pooled.net_pnl = pooled.gross_profit - pooled.gross_loss;
    pooled.profit_factor =
        profit_factor_from_totals(pooled.gross_profit, pooled.gross_loss);
    pooled
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn mixed_trades_give_finite_ratio() {
        // Gross profit 30 + 10 = 40, gross loss 20, ratio 2.0.
        let report = profit_factor_report(&[30.0, -20.0, 10.0]);
        assert_close(report.gross_profit, 40.0);
        assert_close(report.gross_loss, 20.0);
        assert_close(report.net_pnl, 20.0);
        assert_close(report.profit_factor.expect("defined"), 2.0);
        assert_eq!(report.trade_count, 3);
        assert_eq!(report.winning_trades, 2);
        assert_eq!(report.losing_trades, 1);
        assert!(report.is_above_one());
        assert!(!report.is_infinite());
    }

    #[test]
    fn losses_only_give_zero() {
        let report = profit_factor_report(&[-5.0, -15.0]);
        assert_close(report.profit_factor.expect("defined"), 0.0);
        assert_close(report.net_pnl, -20.0);
        assert!(!report.is_above_one());
    }

    #[test]
    fn profits_without_losses_are_infinite() {
        let report = profit_factor_report(&[5.0, 0.0, 15.0]);
        let pf = report.profit_factor.expect("defined");
        assert!(pf.is_infinite() && pf.is_sign_positive());
        assert!(report.is_infinite());
        assert!(report.is_above_one());
        assert_eq!(report.breakeven_trades, 1);
        assert_eq!(format_profit_factor(report.profit_factor), "inf");
    }

    #[test]
    fn empty_and_breakeven_inputs_are_undefined() {
        assert_eq!(profit_factor(&[]), None);
        assert_eq!(profit_factor(&[0.0, -0.0]), None);
        let report = profit_factor_report(&[]);
        assert_eq!(report.trade_count, 0);
        assert!(!report.is_above_one());
        assert_eq!(format_profit_factor(None), "n/a");
    }

    #[test]
    fn non_finite_entries_are_ignored_but_counted() {
        let report = profit_factor_report(&[10.0, f64::NAN, -5.0, f64::INFINITY]);
        assert_close(report.profit_factor.expect("defined"), 2.0);
        assert_eq!(report.trade_count, 2);
        assert_eq!(report.invalid_count, 2);
    }

    #[test]
    fn totals_helper_handles_signed_loss_and_bad_input() {
        assert_close(
            profit_factor_from_totals(40.0, -20.0).expect("defined"),
            2.0,
        );
        assert_eq!(profit_factor_from_totals(0.0, 0.0), None);
        assert_eq!(profit_factor_from_totals(f64::NAN, 1.0), None);
        assert_eq!(profit_factor_from_totals(1.0, f64::INFINITY), None);
        let pf = profit_factor_from_totals(1.0, 0.0).expect("defined");
        assert!(pf.is_infinite());
    }

    #[test]
    fn pooling_folds_uses_gross_totals_not_ratio_average() {
        // Fold A is infinite (10 profit, no loss); fold B is 0.5.
        // Pooled: profit 15, loss 10, ratio 1.5 — finite and PnL-weighted.
        let fold_a = profit_factor_report(&[10.0]);
        let fold_b = profit_factor_report(&[5.0, -10.0]);
        let pooled = pool_reports(&[fold_a, fold_b]);
        assert_close(pooled.profit_factor.expect("defined"), 1.5);
        assert_eq!(pooled.trade_count, 3);
        assert_eq!(pooled.winning_trades, 2);
        assert_eq!(pooled.losing_trades, 1);
        assert_eq!(pool_reports(&[]).profit_factor, None);
    }

    #[test]
    fn formatting_rounds_finite_values() {
        assert_eq!(format_profit_factor(Some(1.234)), "1.23");
        assert_eq!(format_profit_factor(Some(0.0)), "0.00");
        assert_eq!(format_profit_factor(Some(f64::NAN)), "n/a");
    }
}
