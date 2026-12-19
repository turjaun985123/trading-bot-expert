//! Profit factor calculations from a series of closed-trade results.
//!
//! Each input value is the net profit or loss of one closed trade, in
//! a single consistent currency unit (for example, `125.0` is a gain
//! of 125 units and `-40.0` is a loss of 40 units). Breakeven trades
//! are represented by `0.0`.
//!
//! The profit factor is gross profit divided by gross loss, where
//! gross loss is expressed as a positive magnitude:
//!
//! ```text
//! profit_factor = sum(winning trades) / abs(sum(losing trades))
//! ```
//!
//! A value above `1.0` means historical gross gains exceeded gross
//! losses over the sampled trades; below `1.0` means the opposite.
//! It is a descriptive statistic of a historical trade sample only
//! and makes no claim about future performance.
//!
//! All functions are total: empty or non-finite inputs yield `None`
//! (or an empty vector) instead of panicking. The profit factor is
//! also `None` when there are no losing trades, because the ratio is
//! then undefined (division by zero), even if every trade won. Use
//! [`profit_factor_capped`] when a finite ranking value is needed
//! for such samples.

/// Descriptive band for a profit factor value.
///
/// The thresholds are a reporting convenience only; they are not a
/// quality judgement and say nothing about future results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfitFactorBand {
    /// Below `1.0`: gross losses exceeded gross profits.
    BelowBreakEven,
    /// From `1.0` up to but not including `1.5`.
    Marginal,
    /// From `1.5` up to but not including `2.0`.
    Solid,
    /// `2.0` or above.
    Strong,
}

/// Summary of a profit-factor computation over closed trades.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfitFactorReport {
    /// Total number of closed trades in the sample.
    pub trades: usize,
    /// Number of trades with a positive result.
    pub wins: usize,
    /// Number of trades with a negative result.
    pub losses: usize,
    /// Number of trades with an exactly zero result.
    pub breakevens: usize,
    /// Sum of all winning trades (non-negative).
    pub gross_profit: f64,
    /// Magnitude of the sum of all losing trades (non-negative).
    pub gross_loss: f64,
    /// Net result: `gross_profit - gross_loss`.
    pub net_pnl: f64,
    /// Gross profit divided by gross loss. `None` when there are no
    /// losing trades, so the ratio is undefined.
    pub profit_factor: Option<f64>,
    /// Wins divided by all trades, including breakevens.
    pub win_rate: f64,
    /// Mean winning trade. `None` when there are no wins.
    pub average_win: Option<f64>,
    /// Mean losing-trade magnitude. `None` when there are no losses.
    pub average_loss: Option<f64>,
    /// `average_win / average_loss`. `None` when either average is
    /// unavailable.
    pub payoff_ratio: Option<f64>,
    /// Mean net result per trade, `net_pnl / trades`.
    pub expectancy_per_trade: f64,
}

/// Returns `true` when every value in `pnls` is finite.
pub fn all_finite(pnls: &[f64]) -> bool {
    pnls.iter().all(|value| value.is_finite())
}

/// Sum of the winning (positive) trades in `pnls`.
///
/// Returns `None` for an empty slice, when any value is non-finite,
/// or when the sum overflows to a non-finite value. A sample with no
/// wins yields `Some(0.0)`.
pub fn gross_profit(pnls: &[f64]) -> Option<f64> {
    if pnls.is_empty() || !all_finite(pnls) {
        return None;
    }
    let sum: f64 = pnls.iter().filter(|value| **value > 0.0).sum();
    if sum.is_finite() {
        Some(sum)
    } else {
        None
    }
}

/// Magnitude of the sum of the losing (negative) trades in `pnls`,
/// returned as a non-negative value.
///
/// Returns `None` for an empty slice, when any value is non-finite,
/// or when the sum overflows to a non-finite value. A sample with no
/// losses yields `Some(0.0)`.
pub fn gross_loss(pnls: &[f64]) -> Option<f64> {
    if pnls.is_empty() || !all_finite(pnls) {
        return None;
    }
    let sum: f64 = pnls
        .iter()
        .filter(|value| **value < 0.0)
        .map(|value| -value)
        .sum();
    if sum.is_finite() {
        Some(sum)
    } else {
        None
    }
}

/// Net profit or loss: the sum of every trade in `pnls`.
///
/// Returns `None` for an empty slice, when any value is non-finite,
/// or when the sum overflows to a non-finite value.
pub fn net_pnl(pnls: &[f64]) -> Option<f64> {
    if pnls.is_empty() || !all_finite(pnls) {
        return None;
    }
    let sum: f64 = pnls.iter().sum();
    if sum.is_finite() {
        Some(sum)
    } else {
        None
    }
}

/// Profit factor: `gross_profit / gross_loss`.
///
/// Returns `None` for an empty or non-finite sample, and also when
/// there are no losing trades (the ratio is undefined, not infinite,
/// for reporting purposes). A sample with losses but no wins yields
/// `Some(0.0)`. An all-breakeven sample yields `None`.
pub fn profit_factor(pnls: &[f64]) -> Option<f64> {
    let profit = gross_profit(pnls)?;
    let loss = gross_loss(pnls)?;
    if loss <= 0.0 {
        return None;
    }
    let ratio = profit / loss;
    if ratio.is_finite() {
        Some(ratio)
    } else {
        None
    }
}

/// Profit factor with an upper cap, for ranking samples that include
/// loss-free runs.
///
/// When the plain [`profit_factor`] is defined, the result is that
/// value clamped to at most `cap`. When there are wins but no
/// losses, the result is `cap`. Returns `None` for an empty or
/// non-finite sample, an all-breakeven sample, or a `cap` that is
/// not positive and finite.
pub fn profit_factor_capped(pnls: &[f64], cap: f64) -> Option<f64> {
    if !cap.is_finite() || cap <= 0.0 {
        return None;
    }
    if let Some(ratio) = profit_factor(pnls) {
        return Some(ratio.min(cap));
    }
    // Undefined ratio: only a win-only sample earns the cap.
    let profit = gross_profit(pnls)?;
    let loss = gross_loss(pnls)?;
    if profit > 0.0 && loss <= 0.0 {
        Some(cap)
    } else {
        None
    }
}

/// Profit factor after subtracting a fixed `cost_per_trade` (fees,
/// slippage allowance, and similar) from every trade.
///
/// The cost must be non-negative and finite. Returns `None` under
/// the same conditions as [`profit_factor`], applied to the
/// cost-adjusted trades; note that costs can turn a small win into
/// a loss and can make a previously loss-free sample defined.
pub fn profit_factor_after_costs(pnls: &[f64], cost_per_trade: f64) -> Option<f64> {
    if !cost_per_trade.is_finite() || cost_per_trade < 0.0 {
        return None;
    }
    if pnls.is_empty() || !all_finite(pnls) {
        return None;
    }
    let adjusted: Vec<f64> = pnls.iter().map(|value| value - cost_per_trade).collect();
    profit_factor(&adjusted)
}

/// Win rate: winning trades divided by all trades, breakevens
/// included in the denominator.
///
/// Returns `None` for an empty or non-finite sample.
pub fn win_rate(pnls: &[f64]) -> Option<f64> {
    if pnls.is_empty() || !all_finite(pnls) {
        return None;
    }
    let wins = pnls.iter().filter(|value| **value > 0.0).count();
    Some(wins as f64 / pnls.len() as f64)
}

/// Payoff ratio: mean winning trade divided by mean losing-trade
/// magnitude.
///
/// Returns `None` for an empty or non-finite sample, or when there
/// are no wins or no losses.
pub fn payoff_ratio(pnls: &[f64]) -> Option<f64> {
    if pnls.is_empty() || !all_finite(pnls) {
        return None;
    }
    let wins = pnls.iter().filter(|value| **value > 0.0).count();
    let losses = pnls.iter().filter(|value| **value < 0.0).count();
    if wins == 0 || losses == 0 {
        return None;
    }
    let average_win = gross_profit(pnls)? / wins as f64;
    let average_loss = gross_loss(pnls)? / losses as f64;
    if average_loss <= 0.0 {
        return None;
    }
    let ratio = average_win / average_loss;
    if ratio.is_finite() {
        Some(ratio)
    } else {
        None
    }
}

/// Expectancy per trade: mean net result across the sample.
///
/// Returns `None` for an empty or non-finite sample.
pub fn expectancy_per_trade(pnls: &[f64]) -> Option<f64> {
    let net = net_pnl(pnls)?;
    let expectancy = net / pnls.len() as f64;
    if expectancy.is_finite() {
        Some(expectancy)
    } else {
        None
    }
}

/// Rolling profit factor over a sliding window of `window` trades.
///
/// The result has one entry per full window, in order, so its length
/// is `pnls.len() - window + 1` when `window` is between `1` and
/// `pnls.len()` inclusive. Each entry follows [`profit_factor`]
/// semantics for that window. Returns an empty vector when `window`
/// is zero, larger than the sample, or the sample is non-finite.
pub fn rolling_profit_factor(pnls: &[f64], window: usize) -> Vec<Option<f64>> {
    if window == 0 || window > pnls.len() || !all_finite(pnls) {
        return Vec::new();
    }
    pnls.windows(window).map(profit_factor).collect()
}

/// Classifies a profit factor value into a [`ProfitFactorBand`].
///
/// Returns `None` when `value` is negative or non-finite, since a
/// genuine profit factor cannot be either.
pub fn profit_factor_band(value: f64) -> Option<ProfitFactorBand> {
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    if value < 1.0 {
        Some(ProfitFactorBand::BelowBreakEven)
    } else if value < 1.5 {
        Some(ProfitFactorBand::Marginal)
    } else if value < 2.0 {
        Some(ProfitFactorBand::Solid)
    } else {
        Some(ProfitFactorBand::Strong)
    }
}

/// Builds a [`ProfitFactorReport`] for `pnls`.
///
/// Returns `None` only when the sample is empty, contains a
/// non-finite value, or a gross sum overflows. Otherwise the report
/// is returned with ratio fields set to `None` whenever they are not
/// defined, such as the profit factor of a loss-free sample.
pub fn profit_factor_report(pnls: &[f64]) -> Option<ProfitFactorReport> {
    let profit = gross_profit(pnls)?;
    let loss = gross_loss(pnls)?;
    let net = net_pnl(pnls)?;
    let wins = pnls.iter().filter(|value| **value > 0.0).count();
    let losses = pnls.iter().filter(|value| **value < 0.0).count();
    let breakevens = pnls.len().checked_sub(wins)?.checked_sub(losses)?;
    let average_win = if wins > 0 {
        Some(profit / wins as f64)
    } else {
        None
    };
    let average_loss = if losses > 0 {
        Some(loss / losses as f64)
    } else {
        None
    };
    Some(ProfitFactorReport {
        trades: pnls.len(),
        wins,
        losses,
        breakevens,
        gross_profit: profit,
        gross_loss: loss,
        net_pnl: net,
        profit_factor: profit_factor(pnls),
        win_rate: win_rate(pnls)?,
        average_win,
        average_loss,
        payoff_ratio: payoff_ratio(pnls),
        expectancy_per_trade: expectancy_per_trade(pnls)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPSILON: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPSILON,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn known_sample_matches_hand_computed_values() {
        // Wins 100 + 200 = 300, losses 50 + 100 = 150, one breakeven.
        let pnls = [100.0, -50.0, 200.0, -100.0, 0.0];
        assert_close(gross_profit(&pnls).expect("defined"), 300.0);
        assert_close(gross_loss(&pnls).expect("defined"), 150.0);
        assert_close(net_pnl(&pnls).expect("defined"), 150.0);
        assert_close(profit_factor(&pnls).expect("defined"), 2.0);
        assert_close(win_rate(&pnls).expect("defined"), 0.4);
        // Average win 150, average loss 75.
        assert_close(payoff_ratio(&pnls).expect("defined"), 2.0);
        assert_close(expectancy_per_trade(&pnls).expect("defined"), 30.0);
    }

    #[test]
    fn break_even_and_losing_samples() {
        // Gross profit equals gross loss: exactly break-even.
        let even = [80.0, -30.0, -50.0];
        assert_close(profit_factor(&even).expect("defined"), 1.0);
        assert_eq!(profit_factor_band(1.0), Some(ProfitFactorBand::Marginal));
        // Losses only: profit factor is zero, payoff undefined.
        let losing = [-10.0, -20.0];
        assert_close(profit_factor(&losing).expect("defined"), 0.0);
        assert!(payoff_ratio(&losing).is_none());
        assert_close(win_rate(&losing).expect("defined"), 0.0);
        assert_eq!(
            profit_factor_band(0.5),
            Some(ProfitFactorBand::BelowBreakEven)
        );
        assert_eq!(profit_factor_band(1.75), Some(ProfitFactorBand::Solid));
        assert_eq!(profit_factor_band(2.5), Some(ProfitFactorBand::Strong));
        assert!(profit_factor_band(-1.0).is_none());
        assert!(profit_factor_band(f64::NAN).is_none());
    }

    #[test]
    fn loss_free_and_degenerate_samples_are_undefined() {
        // No losses: ratio undefined, but the capped form ranks it.
        let wins_only = [100.0, 50.0];
        assert!(profit_factor(&wins_only).is_none());
        assert_close(
            profit_factor_capped(&wins_only, 10.0).expect("defined"),
            10.0,
        );
        // A defined ratio above the cap is clamped to the cap.
        assert_close(
            profit_factor_capped(&[1_000.0, -10.0], 5.0).expect("defined"),
            5.0,
        );
        // All breakeven, empty, and bad caps stay undefined.
        assert!(profit_factor(&[0.0, 0.0]).is_none());
        assert!(profit_factor_capped(&[0.0, 0.0], 10.0).is_none());
        assert!(profit_factor(&[]).is_none());
        assert!(gross_profit(&[]).is_none());
        assert!(net_pnl(&[]).is_none());
        assert!(win_rate(&[]).is_none());
        assert!(profit_factor_capped(&wins_only, 0.0).is_none());
        assert!(profit_factor_capped(&wins_only, f64::INFINITY).is_none());
    }

    #[test]
    fn costs_reduce_the_profit_factor() {
        // Cost 10 per trade: 100 -> 90, -50 -> -60, ratio 1.5.
        let pnls = [100.0, -50.0];
        assert_close(
            profit_factor_after_costs(&pnls, 10.0).expect("defined"),
            1.5,
        );
        assert_close(profit_factor_after_costs(&pnls, 0.0).expect("defined"), 2.0);
        // Costs can define a previously loss-free sample: 5 -> -5
        // and 100 -> 90 after a cost of 10, ratio 90 / 5 = 18.
        let small_win = [5.0, 100.0];
        assert!(profit_factor(&small_win).is_none());
        assert_close(
            profit_factor_after_costs(&small_win, 10.0).expect("defined"),
            18.0,
        );
        assert!(profit_factor_after_costs(&pnls, -1.0).is_none());
        assert!(profit_factor_after_costs(&[], 1.0).is_none());
    }

    #[test]
    fn rolling_windows_and_non_finite_inputs() {
        let pnls = [10.0, -5.0, -10.0, 20.0];
        let rolling = rolling_profit_factor(&pnls, 2);
        assert_eq!(rolling.len(), 3);
        assert_close(rolling[0].expect("defined"), 2.0);
        assert_close(rolling[1].expect("defined"), 0.0);
        assert_close(rolling[2].expect("defined"), 2.0);
        assert!(rolling_profit_factor(&pnls, 0).is_empty());
        assert!(rolling_profit_factor(&pnls, 5).is_empty());

        assert!(profit_factor(&[10.0, f64::NAN]).is_none());
        assert!(profit_factor(&[f64::INFINITY, -5.0]).is_none());
        assert!(profit_factor_report(&[10.0, f64::NAN]).is_none());
        assert!(rolling_profit_factor(&[10.0, f64::NAN], 1).is_empty());
        assert!(!all_finite(&[1.0, f64::NEG_INFINITY]));
        assert!(all_finite(&[1.0, -2.0, 0.0]));
    }

    #[test]
    fn report_is_internally_consistent() {
        let pnls = [100.0, -50.0, 200.0, -100.0, 0.0];
        let report = profit_factor_report(&pnls).expect("report defined");
        assert_eq!(report.trades, 5);
        assert_eq!(report.wins, 2);
        assert_eq!(report.losses, 2);
        assert_eq!(report.breakevens, 1);
        assert_close(report.gross_profit, 300.0);
        assert_close(report.gross_loss, 150.0);
        assert_close(report.net_pnl, report.gross_profit - report.gross_loss);
        assert_close(report.profit_factor.expect("defined"), 2.0);
        assert_close(report.average_win.expect("defined"), 150.0);
        assert_close(report.average_loss.expect("defined"), 75.0);
        assert_close(report.payoff_ratio.expect("defined"), 2.0);
        assert_close(report.expectancy_per_trade, 30.0);

        // Loss-free report keeps the ratio undefined, not infinite.
        let clean = profit_factor_report(&[40.0, 60.0]).expect("report defined");
        assert!(clean.profit_factor.is_none());
        assert!(clean.average_loss.is_none());
        assert_close(clean.win_rate, 1.0);
        assert!(profit_factor_report(&[]).is_none());
    }
}
