//! Property checks: higher trading cost never improves net return.
//!
//! The walk-forward backtest reports a cost-sensitivity ladder (total cost
//! per side of 0/5/10/15/20 bps, where the default 15 bps is 10 bps fees
//! plus 5 bps slippage). For a fixed sequence of trades — same entries,
//! same exits, selected on train data only — raising the per-side cost can
//! only lower (or leave unchanged) the compounded net return. This module
//! states that property as executable checks over gross trade factors.
//!
//! Model: a round-trip trade with gross factor `exit / entry` fills its buy
//! at `entry * (1 + c)` and its sell at `exit * (1 - c)`, where `c` is the
//! per-side cost as a fraction. The net factor is therefore
//! `gross * (1 - c) / (1 + c)`, strictly decreasing in `c` for any positive
//! gross factor. Compounding preserves the ordering, so the property holds
//! per trade, per walk-forward fold, and for the compounded out-of-sample
//! result. It says nothing about whether any cost level is profitable; it
//! only pins the direction of the cost effect. If a future engine change
//! ever lets a higher cost report a better net return on identical trades,
//! that is a bug (for example costs applied with the wrong sign, or trades
//! silently re-selected per cost level), and these checks should fail.

/// Tolerance for floating-point comparisons of compounded returns.
pub const EPSILON: f64 = 1e-12;

/// Basis points in one whole unit (100%).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Default total cost per side in bps: 10 bps fees + 5 bps slippage.
pub const DEFAULT_COST_BPS_PER_SIDE: f64 = 15.0;

/// The cost-sensitivity ladder reported by the walk-forward backtest,
/// in total bps per side, ascending.
pub fn sensitivity_ladder_bps() -> [f64; 5] {
    [0.0, 5.0, 10.0, 15.0, 20.0]
}

/// Returns `true` when `cost_bps` is a usable per-side cost: finite,
/// non-negative, and below 100% (a sell fill must stay positive).
pub fn is_valid_cost_bps(cost_bps: f64) -> bool {
    cost_bps.is_finite() && (0.0..BPS_PER_UNIT).contains(&cost_bps)
}

/// Returns `true` when `gross_factor` is a usable trade factor
/// (`exit / entry` for positive prices): finite and strictly positive.
pub fn is_valid_gross_factor(gross_factor: f64) -> bool {
    gross_factor.is_finite() && gross_factor > 0.0
}

/// Net factor of one round-trip trade at `cost_bps` total cost per side.
///
/// Returns `None` for an invalid gross factor or cost.
pub fn net_trade_factor(gross_factor: f64, cost_bps: f64) -> Option<f64> {
    if !is_valid_gross_factor(gross_factor) || !is_valid_cost_bps(cost_bps) {
        return None;
    }
    let c = cost_bps / BPS_PER_UNIT;
    Some(gross_factor * (1.0 - c) / (1.0 + c))
}

/// Compounded net return of a fixed sequence of round-trip trades.
///
/// `gross_factors` holds one `exit / entry` factor per trade, in order.
/// An empty sequence (never in the market) returns exactly `0.0` at every
/// cost level. Returns `None` if any factor or the cost is invalid.
pub fn net_return(gross_factors: &[f64], cost_bps: f64) -> Option<f64> {
    if !is_valid_cost_bps(cost_bps) {
        return None;
    }
    let mut equity = 1.0_f64;
    for &gross in gross_factors {
        equity *= net_trade_factor(gross, cost_bps)?;
    }
    Some(equity - 1.0)
}

/// Compounded net return across walk-forward folds.
///
/// Each inner slice is one fold's out-of-sample trades. Folds compound in
/// order, matching how the reported out-of-sample result is built.
pub fn folded_net_return(folds: &[&[f64]], cost_bps: f64) -> Option<f64> {
    if !is_valid_cost_bps(cost_bps) {
        return None;
    }
    let mut equity = 1.0_f64;
    for fold in folds {
        equity *= 1.0 + net_return(fold, cost_bps)?;
    }
    Some(equity - 1.0)
}

/// Cost drag between two cost levels: how much net return the higher cost
/// removes. Non-negative whenever `high_bps >= low_bps` and inputs are
/// valid; returns `None` on invalid input.
pub fn cost_drag(gross_factors: &[f64], low_bps: f64, high_bps: f64) -> Option<f64> {
    let low = net_return(gross_factors, low_bps)?;
    let high = net_return(gross_factors, high_bps)?;
    Some(low - high)
}

/// Largest amount by which a higher cost "improves" net return over a
/// lower cost, across all pairs in `costs_bps`.
///
/// The property under test says this is never positive (beyond
/// [`EPSILON`]). Returns `None` on invalid input.
pub fn max_cost_improvement(gross_factors: &[f64], costs_bps: &[f64]) -> Option<f64> {
    let mut nets = Vec::with_capacity(costs_bps.len());
    for &cost in costs_bps {
        nets.push(net_return(gross_factors, cost)?);
    }
    let mut worst = f64::NEG_INFINITY;
    for (i, &cost_i) in costs_bps.iter().enumerate() {
        for (j, &cost_j) in costs_bps.iter().enumerate() {
            if cost_j > cost_i {
                worst = worst.max(nets[j] - nets[i]);
            }
        }
    }
    // No ordered pair (empty or single cost): no improvement is possible.
    Some(if worst.is_finite() { worst } else { 0.0 })
}

/// The property itself: for every pair of cost levels, the higher cost's
/// net return does not exceed the lower cost's (within [`EPSILON`]).
///
/// Returns `false` on invalid input, so bad data cannot pass silently.
pub fn higher_cost_never_improves(gross_factors: &[f64], costs_bps: &[f64]) -> bool {
    match max_cost_improvement(gross_factors, costs_bps) {
        Some(worst) => worst <= EPSILON,
        None => false,
    }
}

/// Folded form of the property: the compounded out-of-sample return is
/// non-increasing in cost, and so is every individual fold.
pub fn folded_higher_cost_never_improves(folds: &[&[f64]], costs_bps: &[f64]) -> bool {
    if !folds
        .iter()
        .all(|fold| higher_cost_never_improves(fold, costs_bps))
    {
        return false;
    }
    let mut previous: Option<(f64, f64)> = None;
    let mut sorted: Vec<f64> = costs_bps.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    for cost in sorted {
        let net = match folded_net_return(folds, cost) {
            Some(net) => net,
            None => return false,
        };
        if let Some((prev_cost, prev_net)) = previous {
            if cost > prev_cost && net > prev_net + EPSILON {
                return false;
            }
        }
        previous = Some((cost, net));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic LCG so property tests need no external crates and
    /// reproduce exactly on every run.
    struct Lcg(u64);

    impl Lcg {
        fn next_u64(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 11
        }

        /// Uniform in `[0, 1)`.
        fn next_unit(&mut self) -> f64 {
            (self.next_u64() % 1_000_000) as f64 / 1_000_000.0
        }

        /// A plausible gross trade factor in `[0.90, 1.10]`.
        fn next_factor(&mut self) -> f64 {
            0.90 + 0.20 * self.next_unit()
        }
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= 1e-9,
            "expected {expected}, got {actual}",
        );
    }

    #[test]
    fn zero_cost_equals_gross_compounded_return() {
        let trades = [1.10, 0.95, 1.02, 1.00];
        let net = net_return(&trades, 0.0).expect("valid inputs");
        assert_close(net, 1.10 * 0.95 * 1.02 - 1.0);
    }

    #[test]
    fn cost_is_charged_on_both_sides() {
        // 100 bps per side: buy 1% worse, sell 1% worse.
        let factor = net_trade_factor(1.10, 100.0).expect("valid inputs");
        assert_close(factor, 1.10 * 0.99 / 1.01);
        assert!(factor < 1.10);
    }

    #[test]
    fn single_trade_strictly_worsens_across_ladder() {
        for gross in [0.85, 1.0, 1.25] {
            let nets: Vec<f64> = sensitivity_ladder_bps()
                .iter()
                .map(|&cost| net_return(&[gross], cost).expect("valid inputs"))
                .collect();
            for pair in nets.windows(2) {
                assert!(pair[1] < pair[0], "gross {gross}: {nets:?}");
            }
        }
    }

    #[test]
    fn no_trades_means_zero_return_at_every_cost() {
        for cost in sensitivity_ladder_bps() {
            assert_close(net_return(&[], cost).expect("valid cost"), 0.0);
        }
        assert!(higher_cost_never_improves(&[], &sensitivity_ladder_bps()));
    }

    #[test]
    fn property_holds_for_random_trade_sequences() {
        let ladder = sensitivity_ladder_bps();
        for seed in 0..200_u64 {
            let mut rng = Lcg(seed.wrapping_add(1));
            let count = (rng.next_u64() % 40) as usize;
            let trades: Vec<f64> = (0..count).map(|_| rng.next_factor()).collect();
            assert!(
                higher_cost_never_improves(&trades, &ladder),
                "seed {seed}, trades {trades:?}",
            );
            let worst = max_cost_improvement(&trades, &ladder).expect("valid inputs");
            assert!(worst <= EPSILON, "seed {seed}: improvement {worst}");
        }
    }

    #[test]
    fn property_holds_for_unordered_and_duplicate_costs() {
        let trades = [1.05, 0.97, 1.12, 0.99, 1.01];
        let costs = [20.0, 0.0, 15.0, 15.0, 5.0, 10.0];
        assert!(higher_cost_never_improves(&trades, &costs));
        // Default 15 bps/side must not beat any cheaper rung.
        let default_net = net_return(&trades, DEFAULT_COST_BPS_PER_SIDE).expect("valid");
        for cheaper in [0.0, 5.0, 10.0] {
            let net = net_return(&trades, cheaper).expect("valid");
            assert!(default_net <= net + EPSILON);
        }
    }

    #[test]
    fn cost_drag_is_nonnegative_and_grows_with_the_gap() {
        let trades = [1.08, 0.94, 1.03, 1.06, 0.98];
        let small = cost_drag(&trades, 10.0, 15.0).expect("valid inputs");
        let large = cost_drag(&trades, 0.0, 20.0).expect("valid inputs");
        assert!(small > 0.0);
        assert!(large > small);
        assert_close(cost_drag(&trades, 15.0, 15.0).expect("valid inputs"), 0.0);
    }

    #[test]
    fn more_turnover_means_more_drag_at_the_same_cost() {
        // Same gross outcome per trade, repeated: drag must grow with the
        // number of round trips, never shrink.
        let mut previous_drag = 0.0;
        for count in [1_usize, 2, 5, 10, 25] {
            let trades = vec![1.02; count];
            let drag = cost_drag(&trades, 0.0, DEFAULT_COST_BPS_PER_SIDE).expect("valid");
            assert!(drag > previous_drag, "count {count}: drag {drag}");
            previous_drag = drag;
        }
    }

    #[test]
    fn folded_out_of_sample_return_is_nonincreasing_in_cost() {
        // Eight folds shaped like the walk-forward report: mixed wins and
        // losses, one fold with no trades at all.
        let folds: [&[f64]; 8] = [
            &[1.04, 0.98],
            &[0.96, 1.01, 0.99],
            &[],
            &[1.07],
            &[0.93, 1.02],
            &[1.01, 1.01, 0.97],
            &[0.98],
            &[1.03, 0.95, 1.00],
        ];
        assert!(folded_higher_cost_never_improves(
            &folds,
            &sensitivity_ladder_bps(),
        ));
        let free = folded_net_return(&folds, 0.0).expect("valid inputs");
        let default = folded_net_return(&folds, DEFAULT_COST_BPS_PER_SIDE).expect("valid");
        assert!(default < free);
    }

    #[test]
    fn invalid_inputs_are_rejected_not_clamped() {
        assert!(net_return(&[1.05], -1.0).is_none());
        assert!(net_return(&[1.05], BPS_PER_UNIT).is_none());
        assert!(net_return(&[1.05], f64::NAN).is_none());
        assert!(net_return(&[0.0], 15.0).is_none());
        assert!(net_return(&[-1.05], 15.0).is_none());
        assert!(net_return(&[f64::INFINITY], 15.0).is_none());
        assert!(!higher_cost_never_improves(&[1.05], &[0.0, -5.0]));
        assert!(!folded_higher_cost_never_improves(
            &[&[1.05][..]],
            &[f64::NAN],
        ));
    }
}
