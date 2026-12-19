//! Honest expectancy and profit-factor reporting from trade returns.
//!
//! Step 5 compares MA-crossover, RSI, and RSI-plus-regime strategies by
//! walk-forward. Inputs here are per-trade returns as fractions net of
//! costs (`0.02` = +2%, `-0.01` = -1%, `0.0` = flat); this module applies
//! no fees or slippage itself and refuses to invent undefined values:
//!
//! * **No trades** — expectancy and profit factor are `None`, never
//!   `0.0`; an untraded strategy has no measured edge and must not be
//!   ranked as break-even.
//! * **No losing trades** — profit factor is `None`, never infinity or
//!   an invented cap; division by zero gross loss is undefined.
//! * **No wins, some losses** — profit factor is a defined `Some(0.0)`.
//! * **All flat** — expectancy is `Some(0.0)`, profit factor is `None`.
//! * **Non-finite returns** are rejected and counted in
//!   [`TradeReturnStats5::rejected_non_finite`], not silently dropped.
//!
//! Neither statistic is a profitability claim: both describe only the
//! sample handed in, and the Step 5 pass gate (positive out-of-sample
//! compounded return after costs) is judged elsewhere. The sum of trade
//! returns is not a compounded return; see [`compounded_return5`].

/// Qualitative verdict; keeps undefined states distinct from measured ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExpectancyVerdict5 {
    /// No finite trades were supplied; nothing is measured.
    NoTrades,
    /// Every trade flat; expectancy zero, profit factor undefined.
    AllFlat,
    /// Wins but no losses; profit factor undefined, not infinite.
    NoLosses,
    /// Losses but no wins; profit factor is a defined zero.
    NoWins,
    /// Wins and losses both present and mean return is above zero.
    PositiveExpectancy,
    /// Wins and losses both present and mean return is below zero.
    NegativeExpectancy,
    /// Wins and losses both present and mean return is exactly zero.
    ZeroExpectancy,
}

/// Summary statistics for closed-trade returns (fractions, `0.02` = 2%).
/// Optional fields are `None` exactly when undefined for the sample.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeReturnStats5 {
    /// Number of finite trades included in the statistics.
    pub trades: usize,
    /// Trades with a strictly positive return.
    pub wins: usize,
    /// Trades with a strictly negative return.
    pub losses: usize,
    /// Trades with an exactly zero return.
    pub flats: usize,
    /// Inputs rejected because they were `NaN` or infinite.
    pub rejected_non_finite: usize,
    /// Wins divided by all finite trades; `None` when there are none.
    pub win_rate: Option<f64>,
    /// Mean winning return; `None` when there are no wins.
    pub avg_win: Option<f64>,
    /// Mean losing return as a positive magnitude; `None` if no losses.
    pub avg_loss_magnitude: Option<f64>,
    /// Sum of all winning returns (non-negative).
    pub gross_gain: f64,
    /// Sum of all losing returns as a positive magnitude.
    pub gross_loss_magnitude: f64,
    /// Arithmetic sum of returns; not a compounded portfolio return.
    pub net_return_sum: f64,
    /// Mean return per trade; `None` when there are no finite trades.
    pub expectancy_per_trade: Option<f64>,
    /// [`Self::expectancy_per_trade`] expressed in basis points.
    pub expectancy_bps: Option<f64>,
    /// `gross_gain / gross_loss_magnitude`; `None` if gross loss is zero.
    pub profit_factor: Option<f64>,
    /// `avg_win / avg_loss_magnitude`; `None` if either is undefined.
    pub payoff_ratio: Option<f64>,
    /// Qualitative classification of the sample.
    pub verdict: ExpectancyVerdict5,
}

impl TradeReturnStats5 {
    /// Whether expectancy is defined and strictly positive (sample only;
    /// not the Step 5 pass gate, not a future-return claim).
    pub fn has_positive_expectancy(&self) -> bool {
        matches!(self.expectancy_per_trade, Some(value) if value > 0.0)
    }

    /// Whether the profit factor is defined at all for this sample.
    pub fn profit_factor_is_defined(&self) -> bool {
        self.profit_factor.is_some()
    }
}

/// Analyse a slice of per-trade returns (fractions, net of costs).
///
/// Non-finite entries are excluded from every statistic and counted in
/// [`TradeReturnStats5::rejected_non_finite`]. The function never panics
/// and never substitutes zero or infinity for an undefined ratio.
pub fn analyze_trade_returns5(returns: &[f64]) -> TradeReturnStats5 {
    let mut trades: usize = 0;
    let mut wins: usize = 0;
    let mut losses: usize = 0;
    let mut flats: usize = 0;
    let mut rejected_non_finite: usize = 0;
    let mut gross_gain = 0.0_f64;
    let mut gross_loss_magnitude = 0.0_f64;

    for &value in returns {
        if !value.is_finite() {
            rejected_non_finite = rejected_non_finite.saturating_add(1);
            continue;
        }
        trades = trades.saturating_add(1);
        if value > 0.0 {
            wins = wins.saturating_add(1);
            gross_gain += value;
        } else if value < 0.0 {
            losses = losses.saturating_add(1);
            gross_loss_magnitude += -value;
        } else {
            flats = flats.saturating_add(1);
        }
    }

    let net_return_sum = gross_gain - gross_loss_magnitude;
    let expectancy_per_trade = (trades > 0).then(|| net_return_sum / trades as f64);
    let avg_win = (wins > 0).then(|| gross_gain / wins as f64);
    let avg_loss_magnitude = (losses > 0).then(|| gross_loss_magnitude / losses as f64);
    let profit_factor =
        (gross_loss_magnitude > 0.0).then(|| gross_gain / gross_loss_magnitude);
    let payoff_ratio = match (avg_win, avg_loss_magnitude) {
        (Some(win), Some(loss)) if loss > 0.0 => Some(win / loss),
        _ => None,
    };

    TradeReturnStats5 {
        trades,
        wins,
        losses,
        flats,
        rejected_non_finite,
        win_rate: (trades > 0).then(|| wins as f64 / trades as f64),
        avg_win,
        avg_loss_magnitude,
        gross_gain,
        gross_loss_magnitude,
        net_return_sum,
        expectancy_per_trade,
        expectancy_bps: expectancy_per_trade.map(|value| value * 10_000.0),
        profit_factor,
        payoff_ratio,
        verdict: verdict_for(trades, wins, losses, expectancy_per_trade),
    }
}

/// Classify a sample; win-only is `NoLosses`, not plain positive, so the
/// undefined profit factor stays visible in reports.
pub fn verdict_for(
    trades: usize,
    wins: usize,
    losses: usize,
    expectancy_per_trade: Option<f64>,
) -> ExpectancyVerdict5 {
    if trades == 0 {
        return ExpectancyVerdict5::NoTrades;
    }
    if wins == 0 && losses == 0 {
        return ExpectancyVerdict5::AllFlat;
    }
    if losses == 0 {
        return ExpectancyVerdict5::NoLosses;
    }
    if wins == 0 {
        return ExpectancyVerdict5::NoWins;
    }
    match expectancy_per_trade {
        Some(value) if value > 0.0 => ExpectancyVerdict5::PositiveExpectancy,
        Some(value) if value < 0.0 => ExpectancyVerdict5::NegativeExpectancy,
        _ => ExpectancyVerdict5::ZeroExpectancy,
    }
}

/// Mean return per finite trade; `None` if none (undefined, not zero).
pub fn expectancy_per_trade5(returns: &[f64]) -> Option<f64> {
    analyze_trade_returns5(returns).expectancy_per_trade
}

/// Profit factor; `None` if no trades, all flat, or no losses. Losses
/// with no wins yield a defined `Some(0.0)`.
pub fn profit_factor5(returns: &[f64]) -> Option<f64> {
    analyze_trade_returns5(returns).profit_factor
}

/// Expectancy from components: `win_rate*avg_win - (1-win_rate)*avg_loss`.
/// Assumes no flats. `None` unless inputs are finite and in range.
pub fn expectancy_from_components5(
    win_rate: f64,
    avg_win: f64,
    avg_loss_magnitude: f64,
) -> Option<f64> {
    if !valid_rate5(win_rate)
        || !valid_magnitude5(avg_win)
        || !valid_magnitude5(avg_loss_magnitude)
    {
        return None;
    }
    Some(win_rate * avg_win - (1.0 - win_rate) * avg_loss_magnitude)
}

/// Profit factor from gross amounts; `None` if invalid or gross loss is
/// zero (no losses means undefined, not infinite).
pub fn profit_factor_from_gross5(gross_gain: f64, gross_loss_magnitude: f64) -> Option<f64> {
    if !valid_magnitude5(gross_gain) || !valid_magnitude5(gross_loss_magnitude) {
        return None;
    }
    if gross_loss_magnitude <= 0.0 {
        return None;
    }
    Some(gross_gain / gross_loss_magnitude)
}

/// Compounded return `prod(1 + r) - 1`, unlike the arithmetic
/// [`TradeReturnStats5::net_return_sum`]. `None` if empty, non-finite, or
/// any return is at or below `-1.0` (whole stake lost; not long-only).
pub fn compounded_return5(returns: &[f64]) -> Option<f64> {
    if returns.is_empty() {
        return None;
    }
    let mut equity = 1.0_f64;
    for &value in returns {
        if !value.is_finite() || value <= -1.0 {
            return None;
        }
        equity *= 1.0 + value;
    }
    let compounded = equity - 1.0;
    if compounded.is_finite() {
        Some(compounded)
    } else {
        None
    }
}


/// Profit-factor label: three decimals if defined, else the reason it is
/// undefined (never `inf`, `NaN`, or a placeholder number).
pub fn profit_factor_label5(stats: &TradeReturnStats5) -> String {
    match stats.profit_factor {
        Some(value) => format!("{value:.3}"),
        None => match stats.verdict {
            ExpectancyVerdict5::NoTrades => "undefined (no trades)".to_string(),
            ExpectancyVerdict5::AllFlat => "undefined (all trades flat)".to_string(),
            ExpectancyVerdict5::NoLosses => "undefined (no losing trades)".to_string(),
            _ => "undefined".to_string(),
        },
    }
}

/// Expectancy label in bps/trade; undefined is labelled, not `0.0 bps`.
pub fn expectancy_label5(stats: &TradeReturnStats5) -> String {
    match stats.expectancy_bps {
        Some(bps) => format!("{bps:+.2} bps/trade"),
        None => "undefined (no trades)".to_string(),
    }
}

/// Whether `value` is a finite rate within `[0, 1]`.
pub fn valid_rate5(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

/// Whether `value` is a finite, non-negative magnitude.
pub fn valid_magnitude5(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn mixed_sample_matches_hand_computed_values() {
        // Wins: +3%, +1% (gross 4%). Losses: -1%, -1% (gross 2%).
        // One flat. Net sum +2% over 5 trades = +0.4% = 40 bps/trade.
        let stats = analyze_trade_returns5(&[0.03, -0.01, 0.01, -0.01, 0.0]);
        assert_eq!(stats.trades, 5);
        assert_eq!(stats.wins, 2);
        assert_eq!(stats.losses, 2);
        assert_eq!(stats.flats, 1);
        assert_eq!(stats.rejected_non_finite, 0);
        approx(stats.win_rate.expect("defined"), 0.4);
        approx(stats.avg_win.expect("defined"), 0.02);
        approx(stats.avg_loss_magnitude.expect("defined"), 0.01);
        approx(stats.gross_gain, 0.04);
        approx(stats.gross_loss_magnitude, 0.02);
        approx(stats.net_return_sum, 0.02);
        approx(stats.expectancy_per_trade.expect("defined"), 0.004);
        approx(stats.expectancy_bps.expect("defined"), 40.0);
        approx(stats.profit_factor.expect("defined"), 2.0);
        approx(stats.payoff_ratio.expect("defined"), 2.0);
        assert_eq!(stats.verdict, ExpectancyVerdict5::PositiveExpectancy);
        assert!(stats.has_positive_expectancy());
        assert!(stats.profit_factor_is_defined());
        assert_eq!(profit_factor_label5(&stats), "2.000");
        assert_eq!(expectancy_label5(&stats), "+40.00 bps/trade");
    }

    #[test]
    fn no_trades_is_undefined_not_zero() {
        let stats = analyze_trade_returns5(&[]);
        assert_eq!(stats.trades, 0);
        assert_eq!(stats.verdict, ExpectancyVerdict5::NoTrades);
        assert!(stats.win_rate.is_none());
        assert!(stats.expectancy_per_trade.is_none());
        assert!(stats.expectancy_bps.is_none());
        assert!(stats.profit_factor.is_none());
        assert!(!stats.has_positive_expectancy());
        assert!(!stats.profit_factor_is_defined());
        assert_eq!(expectancy_per_trade5(&[]), None);
        assert_eq!(profit_factor5(&[]), None);
        assert_eq!(profit_factor_label5(&stats), "undefined (no trades)");
        assert_eq!(expectancy_label5(&stats), "undefined (no trades)");
    }

    #[test]
    fn no_losses_profit_factor_is_undefined_not_infinite() {
        let stats = analyze_trade_returns5(&[0.02, 0.01, 0.0]);
        assert_eq!(stats.verdict, ExpectancyVerdict5::NoLosses);
        assert!(stats.profit_factor.is_none());
        assert!(stats.avg_loss_magnitude.is_none());
        assert!(stats.payoff_ratio.is_none());
        // Expectancy is still defined and positive for the sample.
        approx(stats.expectancy_per_trade.expect("defined"), 0.01);
        assert!(stats.has_positive_expectancy());
        assert_eq!(
            profit_factor_label5(&stats),
            "undefined (no losing trades)"
        );
        assert_eq!(profit_factor_from_gross5(0.03, 0.0), None);
    }

    #[test]
    fn no_wins_is_defined_zero_profit_factor() {
        let stats = analyze_trade_returns5(&[-0.01, -0.02, 0.0]);
        assert_eq!(stats.verdict, ExpectancyVerdict5::NoWins);
        approx(stats.profit_factor.expect("defined"), 0.0);
        approx(stats.expectancy_per_trade.expect("defined"), -0.01);
        assert!(stats.avg_win.is_none());
        assert!(!stats.has_positive_expectancy());
        assert_eq!(profit_factor_label5(&stats), "0.000");
    }

    #[test]
    fn all_flat_and_zero_expectancy_are_distinct() {
        let flat = analyze_trade_returns5(&[0.0, 0.0]);
        assert_eq!(flat.verdict, ExpectancyVerdict5::AllFlat);
        approx(flat.expectancy_per_trade.expect("defined"), 0.0);
        assert!(flat.profit_factor.is_none());
        assert_eq!(
            profit_factor_label5(&flat),
            "undefined (all trades flat)"
        );

        let even = analyze_trade_returns5(&[0.02, -0.02]);
        assert_eq!(even.verdict, ExpectancyVerdict5::ZeroExpectancy);
        approx(even.profit_factor.expect("defined"), 1.0);
        approx(even.expectancy_per_trade.expect("defined"), 0.0);

        let negative = analyze_trade_returns5(&[0.01, -0.03]);
        assert_eq!(negative.verdict, ExpectancyVerdict5::NegativeExpectancy);
        approx(negative.profit_factor.expect("defined"), 1.0 / 3.0);
    }

    #[test]
    fn non_finite_returns_are_counted_not_silently_dropped() {
        let stats = analyze_trade_returns5(&[0.02, f64::NAN, f64::INFINITY, -0.01]);
        assert_eq!(stats.trades, 2);
        assert_eq!(stats.rejected_non_finite, 2);
        approx(stats.expectancy_per_trade.expect("defined"), 0.005);
        approx(stats.profit_factor.expect("defined"), 2.0);

        // A sample of only non-finite values measures nothing.
        let empty = analyze_trade_returns5(&[f64::NAN, f64::NEG_INFINITY]);
        assert_eq!(empty.trades, 0);
        assert_eq!(empty.rejected_non_finite, 2);
        assert_eq!(empty.verdict, ExpectancyVerdict5::NoTrades);
        assert!(empty.expectancy_per_trade.is_none());
    }

    #[test]
    fn component_formulas_validate_inputs() {
        // 40% wins of +2%, 60% losses of -1%: 0.008 - 0.006 = +0.2%.
        approx(
            expectancy_from_components5(0.4, 0.02, 0.01).expect("defined"),
            0.002,
        );
        assert_eq!(expectancy_from_components5(1.5, 0.02, 0.01), None);
        assert_eq!(expectancy_from_components5(0.4, -0.02, 0.01), None);
        assert_eq!(expectancy_from_components5(f64::NAN, 0.02, 0.01), None);
        approx(profit_factor_from_gross5(0.04, 0.02).expect("defined"), 2.0);
        approx(profit_factor_from_gross5(0.0, 0.02).expect("defined"), 0.0);
        assert_eq!(profit_factor_from_gross5(-0.01, 0.02), None);
        assert!(valid_rate5(0.0));
        assert!(valid_rate5(1.0));
        assert!(!valid_rate5(-0.1));
        assert!(!valid_magnitude5(f64::INFINITY));
    }

    #[test]
    fn compounding_differs_from_arithmetic_sum() {
        // +10% then -10% sums to zero but compounds to -1%.
        let returns = [0.10, -0.10];
        approx(analyze_trade_returns5(&returns).net_return_sum, 0.0);
        approx(compounded_return5(&returns).expect("defined"), -0.01);
        approx(compounded_return5(&[0.02]).expect("defined"), 0.02);
        assert_eq!(compounded_return5(&[]), None);
        assert_eq!(compounded_return5(&[-1.0]), None);
        assert_eq!(compounded_return5(&[0.01, f64::NAN]), None);
    }
}
