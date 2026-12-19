//! Expectancy per trade for walk-forward out-of-sample (OOS) results.
//!
//! Expectancy is the mean net return per completed trade. Inputs are
//! per-trade returns expressed as fractions (`0.01` means `+1%`), already
//! net of whatever fees and slippage the caller applied. This module only
//! aggregates those returns; it does not simulate fills, select
//! parameters, or look at market data, so it cannot introduce look-ahead.
//!
//! The same value is reported in basis points (`1 bp = 0.0001`), which is
//! the unit used for the cost sensitivity sweep (total cost per side of
//! 0/5/10/15/20 bps). Comparing expectancy in bps against the round-trip
//! cost in bps shows directly whether the average trade clears its costs
//! on the measured sample. That is a description of past trades, not a
//! prediction: a positive expectancy on one OOS window does not imply
//! future trades will be profitable.

/// Number of basis points in a unit fraction (`1.0 == 10_000 bps`).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Summary of expectancy over a set of completed trades.
///
/// `avg_loss_fraction` is stored as a negative number (the mean return of
/// losing trades), so the decomposition identity is
/// `expectancy == win_rate * avg_win + loss_rate * avg_loss`, where flat
/// trades contribute zero. When there are no wins (or no losses) the
/// corresponding average is `0.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Expectancy {
    /// Total number of completed trades.
    pub trade_count: usize,
    /// Trades with a strictly positive net return.
    pub win_count: usize,
    /// Trades with a strictly negative net return.
    pub loss_count: usize,
    /// Trades with an exactly zero net return.
    pub flat_count: usize,
    /// Fraction of trades that won, in `[0, 1]`.
    pub win_rate: f64,
    /// Mean return of winning trades as a fraction (`>= 0`).
    pub avg_win_fraction: f64,
    /// Mean return of losing trades as a fraction (`<= 0`).
    pub avg_loss_fraction: f64,
    /// Mean net return per trade as a fraction.
    pub expectancy_fraction: f64,
    /// Mean net return per trade in basis points.
    pub expectancy_bps: f64,
    /// Sum of per-trade returns as a fraction. This is an arithmetic
    /// total, not a compounded equity return.
    pub total_fraction: f64,
}

/// Converts a return fraction to basis points.
pub fn fraction_to_bps(fraction: f64) -> f64 {
    fraction * BPS_PER_UNIT
}

/// Converts basis points to a return fraction.
pub fn bps_to_fraction(bps: f64) -> f64 {
    bps / BPS_PER_UNIT
}

/// Returns `true` when every return is finite.
fn all_finite(returns: &[f64]) -> bool {
    returns.iter().all(|r| r.is_finite())
}

/// Mean net return per trade as a fraction.
///
/// Returns `None` for an empty slice or when any return is non-finite
/// (NaN or infinite), since silently dropping such a trade would bias
/// the measured expectancy.
pub fn expectancy_fraction(returns: &[f64]) -> Option<f64> {
    if returns.is_empty() || !all_finite(returns) {
        return None;
    }
    let total: f64 = returns.iter().sum();
    Some(total / returns.len() as f64)
}

/// Mean net return per trade in basis points.
///
/// Returns `None` under the same conditions as [`expectancy_fraction`].
pub fn expectancy_bps(returns: &[f64]) -> Option<f64> {
    expectancy_fraction(returns).map(fraction_to_bps)
}

/// Full expectancy summary for a set of per-trade net returns.
///
/// Returns `None` for an empty slice or non-finite input.
pub fn summarize(returns: &[f64]) -> Option<Expectancy> {
    if returns.is_empty() || !all_finite(returns) {
        return None;
    }
    let mut win_count = 0_usize;
    let mut loss_count = 0_usize;
    let mut flat_count = 0_usize;
    let mut win_total = 0.0_f64;
    let mut loss_total = 0.0_f64;
    for &r in returns {
        if r > 0.0 {
            win_count += 1;
            win_total += r;
        } else if r < 0.0 {
            loss_count += 1;
            loss_total += r;
        } else {
            flat_count += 1;
        }
    }
    let trade_count = returns.len();
    let total_fraction = win_total + loss_total;
    let expectancy = total_fraction / trade_count as f64;
    Some(Expectancy {
        trade_count,
        win_count,
        loss_count,
        flat_count,
        win_rate: win_count as f64 / trade_count as f64,
        avg_win_fraction: if win_count > 0 {
            win_total / win_count as f64
        } else {
            0.0
        },
        avg_loss_fraction: if loss_count > 0 {
            loss_total / loss_count as f64
        } else {
            0.0
        },
        expectancy_fraction: expectancy,
        expectancy_bps: fraction_to_bps(expectancy),
        total_fraction,
    })
}

/// Expectancy from its decomposition: win rate, average win, and average
/// loss magnitude (a positive number).
///
/// Computes `win_rate * avg_win - (1 - win_rate) * avg_loss_magnitude`.
/// Returns `None` when `win_rate` is outside `[0, 1]`, when either
/// average is negative, or when any input is non-finite.
pub fn expectancy_from_parts(
    win_rate: f64,
    avg_win_fraction: f64,
    avg_loss_magnitude_fraction: f64,
) -> Option<f64> {
    if !win_rate.is_finite()
        || !avg_win_fraction.is_finite()
        || !avg_loss_magnitude_fraction.is_finite()
        || !(0.0..=1.0).contains(&win_rate)
        || avg_win_fraction < 0.0
        || avg_loss_magnitude_fraction < 0.0
    {
        return None;
    }
    Some(win_rate * avg_win_fraction - (1.0 - win_rate) * avg_loss_magnitude_fraction)
}

/// Win rate at which expectancy is exactly zero for the given average
/// win and average loss magnitude (both as positive fractions).
///
/// Solves `p * avg_win == (1 - p) * avg_loss_magnitude`. Returns `None`
/// for negative or non-finite inputs, or when both averages are zero
/// (every win rate breaks even, so no single rate is defined).
pub fn breakeven_win_rate(
    avg_win_fraction: f64,
    avg_loss_magnitude_fraction: f64,
) -> Option<f64> {
    if !avg_win_fraction.is_finite()
        || !avg_loss_magnitude_fraction.is_finite()
        || avg_win_fraction < 0.0
        || avg_loss_magnitude_fraction < 0.0
    {
        return None;
    }
    let denominator = avg_win_fraction + avg_loss_magnitude_fraction;
    if denominator <= 0.0 {
        return None;
    }
    Some(avg_loss_magnitude_fraction / denominator)
}

/// Expectancy after subtracting a round-trip trading cost.
///
/// `gross_expectancy_bps` is the mean per-trade return before costs and
/// `cost_bps_per_side` is the total cost (fees plus slippage) charged on
/// each side, so a completed long trade pays it twice. This is the
/// arithmetic behind the cost sensitivity sweep: at the default
/// 10 bps fees + 5 bps slippage, each trade must clear 30 bps gross
/// before its net expectancy is positive. Returns `None` for non-finite
/// input or a negative cost.
pub fn expectancy_after_cost_bps(
    gross_expectancy_bps: f64,
    cost_bps_per_side: f64,
) -> Option<f64> {
    if !gross_expectancy_bps.is_finite()
        || !cost_bps_per_side.is_finite()
        || cost_bps_per_side < 0.0
    {
        return None;
    }
    Some(gross_expectancy_bps - 2.0 * cost_bps_per_side)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-12;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn mean_of_mixed_trades() {
        // +2%, -1%, +0.5%, -0.5% -> mean +0.25% = 25 bps.
        let returns = [0.02, -0.01, 0.005, -0.005];
        assert_close(expectancy_fraction(&returns).expect("non-empty"), 0.0025);
        assert_close(expectancy_bps(&returns).expect("non-empty"), 25.0);
    }

    #[test]
    fn summary_counts_and_decomposition() {
        let returns = [0.03, -0.01, 0.01, -0.02, 0.0];
        let s = summarize(&returns).expect("non-empty");
        assert_eq!(s.trade_count, 5);
        assert_eq!(s.win_count, 2);
        assert_eq!(s.loss_count, 2);
        assert_eq!(s.flat_count, 1);
        assert_close(s.win_rate, 0.4);
        assert_close(s.avg_win_fraction, 0.02);
        assert_close(s.avg_loss_fraction, -0.015);
        assert_close(s.total_fraction, 0.01);
        assert_close(s.expectancy_fraction, 0.002);
        assert_close(s.expectancy_bps, 20.0);
        // Decomposition identity, flat trades contributing zero.
        let loss_rate = s.loss_count as f64 / s.trade_count as f64;
        assert_close(
            s.win_rate * s.avg_win_fraction + loss_rate * s.avg_loss_fraction,
            s.expectancy_fraction,
        );
    }

    #[test]
    fn empty_and_non_finite_inputs_are_rejected() {
        assert_eq!(expectancy_fraction(&[]), None);
        assert_eq!(expectancy_bps(&[]), None);
        assert_eq!(summarize(&[]), None);
        assert_eq!(expectancy_fraction(&[0.01, f64::NAN]), None);
        assert_eq!(summarize(&[f64::INFINITY]), None);
    }

    #[test]
    fn all_wins_and_all_losses() {
        let wins = summarize(&[0.01, 0.03]).expect("non-empty");
        assert_close(wins.win_rate, 1.0);
        assert_close(wins.avg_loss_fraction, 0.0);
        assert_close(wins.expectancy_bps, 200.0);

        let losses = summarize(&[-0.02, -0.04]).expect("non-empty");
        assert_close(losses.win_rate, 0.0);
        assert_close(losses.avg_win_fraction, 0.0);
        assert_close(losses.expectancy_bps, -300.0);
    }

    #[test]
    fn expectancy_from_parts_matches_direct_mean() {
        // 60% wins averaging +1%, 40% losses averaging -1.5% -> 0.
        let value = expectancy_from_parts(0.6, 0.01, 0.015).expect("valid parts");
        assert_close(value, 0.0);
        assert_eq!(expectancy_from_parts(1.5, 0.01, 0.01), None);
        assert_eq!(expectancy_from_parts(0.5, -0.01, 0.01), None);
        assert_eq!(expectancy_from_parts(f64::NAN, 0.01, 0.01), None);
    }

    #[test]
    fn breakeven_win_rate_solves_zero_expectancy() {
        // Avg win twice the avg loss -> break even at a 1/3 win rate.
        let p = breakeven_win_rate(0.02, 0.01).expect("valid averages");
        assert_close(p, 1.0 / 3.0);
        let value = expectancy_from_parts(p, 0.02, 0.01).expect("valid parts");
        assert_close(value, 0.0);
        assert_eq!(breakeven_win_rate(0.0, 0.0), None);
        assert_eq!(breakeven_win_rate(-0.01, 0.01), None);
    }

    #[test]
    fn cost_drag_is_charged_on_both_sides() {
        // Default 15 bps/side: 40 bps gross -> 10 bps net per trade.
        assert_close(
            expectancy_after_cost_bps(40.0, 15.0).expect("valid cost"),
            10.0,
        );
        // Sensitivity endpoints: free trading keeps gross, 20 bps/side
        // turns a 30 bps gross edge negative.
        assert_close(
            expectancy_after_cost_bps(30.0, 0.0).expect("valid cost"),
            30.0,
        );
        assert_close(
            expectancy_after_cost_bps(30.0, 20.0).expect("valid cost"),
            -10.0,
        );
        assert_eq!(expectancy_after_cost_bps(30.0, -5.0), None);
    }

    #[test]
    fn bps_fraction_conversion_round_trips() {
        assert_close(fraction_to_bps(0.0015), 15.0);
        assert_close(bps_to_fraction(15.0), 0.0015);
        assert_close(bps_to_fraction(fraction_to_bps(-0.0024)), -0.0024);
    }
}
