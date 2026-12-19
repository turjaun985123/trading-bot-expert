//! Fee and slippage basis-point conversions for walk-forward backtests.
//!
//! One basis point (bp) is 0.01%, a fraction of `0.0001`. Step 4 defaults
//! are 10 bps fee plus 5 bps slippage per side (15 bps total); sensitivity
//! varies total cost per side over 0, 5, 10, 15 and 20 bps. This module
//! only converts units and prices costs, with no profitability claim.

/// Number of basis points in a whole unit (100%).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Number of basis points in one percent.
pub const BPS_PER_PERCENT: f64 = 100.0;

/// Default exchange fee charged per side, in basis points.
pub const DEFAULT_FEE_BPS: f64 = 10.0;

/// Default slippage allowance per side, in basis points.
pub const DEFAULT_SLIPPAGE_BPS: f64 = 5.0;

/// Default total cost per side (fee plus slippage), in basis points.
pub const DEFAULT_TOTAL_COST_PER_SIDE_BPS: f64 = DEFAULT_FEE_BPS + DEFAULT_SLIPPAGE_BPS;

/// Total-cost-per-side levels, in bps, used for sensitivity analysis.
pub const SENSITIVITY_TOTAL_COST_BPS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];

/// Converts basis points to a plain fraction: `15 bps -> 0.0015`.
#[must_use]
pub fn bps_to_fraction(bps: f64) -> f64 {
    bps / BPS_PER_UNIT
}

/// Converts a plain fraction to basis points: `0.0015 -> 15 bps`.
#[must_use]
pub fn fraction_to_bps(fraction: f64) -> f64 {
    fraction * BPS_PER_UNIT
}

/// Converts basis points to percent: `15 bps -> 0.15` (percent).
#[must_use]
pub fn bps_to_percent(bps: f64) -> f64 {
    bps / BPS_PER_PERCENT
}

/// Converts percent to basis points: `0.15` (percent) `-> 15 bps`.
#[must_use]
pub fn percent_to_bps(percent: f64) -> f64 {
    percent * BPS_PER_PERCENT
}

/// Returns `true` for a usable cost: finite, non-negative, below 100%.
#[must_use]
pub fn is_valid_cost_bps(bps: f64) -> bool {
    bps.is_finite() && (0.0..BPS_PER_UNIT).contains(&bps)
}

/// Total cost per side in bps: fee plus slippage.
#[must_use]
pub fn total_cost_per_side_bps(fee_bps: f64, slippage_bps: f64) -> f64 {
    fee_bps + slippage_bps
}

/// Total cost per side as a fraction: fee plus slippage, converted.
#[must_use]
pub fn total_cost_per_side_fraction(fee_bps: f64, slippage_bps: f64) -> f64 {
    bps_to_fraction(total_cost_per_side_bps(fee_bps, slippage_bps))
}

/// Cost amount on one side; e.g. 10_000 notional at 15 bps costs `15.0`.
#[must_use]
pub fn cost_amount(notional: f64, cost_bps: f64) -> f64 {
    notional * bps_to_fraction(cost_bps)
}

/// Fee amount on one side for a given notional value.
#[must_use]
pub fn fee_amount(notional: f64, fee_bps: f64) -> f64 {
    cost_amount(notional, fee_bps)
}

/// Slippage amount on one side for a given notional value.
#[must_use]
pub fn slippage_amount(notional: f64, slippage_bps: f64) -> f64 {
    cost_amount(notional, slippage_bps)
}

/// Effective buy price after per-side costs: the buyer pays up by `cost_bps`.
#[must_use]
pub fn effective_buy_price(price: f64, cost_bps: f64) -> f64 {
    price * (1.0 + bps_to_fraction(cost_bps))
}

/// Effective sell price after per-side costs: the seller receives less.
#[must_use]
pub fn effective_sell_price(price: f64, cost_bps: f64) -> f64 {
    price * (1.0 - bps_to_fraction(cost_bps))
}

/// Round-trip cost in bps for entering and exiting at the same per-side
/// cost, as a simple sum of both sides: `2 * cost_bps`.
#[must_use]
pub fn round_trip_bps(cost_per_side_bps: f64) -> f64 {
    2.0 * cost_per_side_bps
}

/// Round-trip cost as a fraction, as a simple sum of both sides.
#[must_use]
pub fn round_trip_fraction(cost_per_side_bps: f64) -> f64 {
    bps_to_fraction(round_trip_bps(cost_per_side_bps))
}

/// Exact multiplicative round-trip cost fraction: buying at
/// `price * (1 + c)` and selling at `price * (1 - c)` with no price move
/// loses `1 - (1 - c) / (1 + c)`, slightly less than the linear `2c`.
#[must_use]
pub fn round_trip_cost_fraction_exact(cost_per_side_bps: f64) -> f64 {
    let c = bps_to_fraction(cost_per_side_bps);
    1.0 - (1.0 - c) / (1.0 + c)
}

/// Round-trip cost amount on a notional (linear approximation, both
/// sides charged on the same notional).
#[must_use]
pub fn round_trip_cost_amount(notional: f64, cost_per_side_bps: f64) -> f64 {
    notional * round_trip_fraction(cost_per_side_bps)
}

/// Round-trip cost amount on a notional, using the exact multiplicative
/// model described in [`round_trip_cost_fraction_exact`].
#[must_use]
pub fn round_trip_cost_amount_exact(notional: f64, cost_per_side_bps: f64) -> f64 {
    notional * round_trip_cost_fraction_exact(cost_per_side_bps)
}

/// Gross move fraction needed to break even after a round trip:
/// exit must satisfy `exit * (1 - c) = entry * (1 + c)`.
#[must_use]
pub fn breakeven_move_fraction(cost_per_side_bps: f64) -> f64 {
    let c = bps_to_fraction(cost_per_side_bps);
    (1.0 + c) / (1.0 - c) - 1.0
}

/// Gross price move, in bps, needed just to break even after a round trip.
#[must_use]
pub fn breakeven_move_bps(cost_per_side_bps: f64) -> f64 {
    fraction_to_bps(breakeven_move_fraction(cost_per_side_bps))
}

/// Net return fraction of a long trade after per-side costs.
///
/// `gross_return_fraction` is `exit / entry - 1` before costs. Costs are
/// applied multiplicatively: entry is marked up and exit marked down.
#[must_use]
pub fn net_return_fraction(gross_return_fraction: f64, cost_per_side_bps: f64) -> f64 {
    let c = bps_to_fraction(cost_per_side_bps);
    (1.0 + gross_return_fraction) * (1.0 - c) / (1.0 + c) - 1.0
}

/// A validated per-side cost, split into fee and slippage components.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeeBps {
    /// Exchange fee per side, in basis points.
    pub fee_bps: f64,
    /// Slippage allowance per side, in basis points.
    pub slippage_bps: f64,
}

impl FeeBps {
    /// Creates a schedule, or `None` if a component or the sum is invalid.
    #[must_use]
    pub fn new(fee_bps: f64, slippage_bps: f64) -> Option<Self> {
        if is_valid_cost_bps(fee_bps)
            && is_valid_cost_bps(slippage_bps)
            && is_valid_cost_bps(fee_bps + slippage_bps)
        {
            Some(Self {
                fee_bps,
                slippage_bps,
            })
        } else {
            None
        }
    }

    /// The Step 4 default schedule: 10 bps fee plus 5 bps slippage.
    #[must_use]
    pub fn default_schedule() -> Self {
        Self {
            fee_bps: DEFAULT_FEE_BPS,
            slippage_bps: DEFAULT_SLIPPAGE_BPS,
        }
    }

    /// Schedule carrying the whole per-side cost as fee (sensitivity sweep).
    #[must_use]
    pub fn from_total_per_side(total_bps: f64) -> Option<Self> {
        Self::new(total_bps, 0.0)
    }

    /// Total cost per side in bps.
    #[must_use]
    pub fn total_per_side_bps(&self) -> f64 {
        total_cost_per_side_bps(self.fee_bps, self.slippage_bps)
    }

    /// Total cost per side as a fraction.
    #[must_use]
    pub fn total_per_side_fraction(&self) -> f64 {
        bps_to_fraction(self.total_per_side_bps())
    }

    /// Round-trip cost in bps (both sides, linear approximation).
    #[must_use]
    pub fn round_trip_bps(&self) -> f64 {
        round_trip_bps(self.total_per_side_bps())
    }

    /// Exact round-trip cost amount on a notional.
    #[must_use]
    pub fn round_trip_cost_amount_exact(&self, notional: f64) -> f64 {
        round_trip_cost_amount_exact(notional, self.total_per_side_bps())
    }
}

impl Default for FeeBps {
    fn default() -> Self {
        Self::default_schedule()
    }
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
    fn bps_fraction_round_trip() {
        assert_close(bps_to_fraction(15.0), 0.0015);
        assert_close(fraction_to_bps(0.0015), 15.0);
        assert_close(fraction_to_bps(bps_to_fraction(7.5)), 7.5);
        assert_close(bps_to_fraction(0.0), 0.0);
        assert_close(bps_to_fraction(BPS_PER_UNIT), 1.0);
    }

    #[test]
    fn bps_percent_conversions() {
        assert_close(bps_to_percent(15.0), 0.15);
        assert_close(percent_to_bps(0.15), 15.0);
        assert_close(bps_to_percent(100.0), 1.0);
    }

    #[test]
    fn defaults_sum_to_fifteen_bps_per_side() {
        assert_close(DEFAULT_FEE_BPS, 10.0);
        assert_close(DEFAULT_SLIPPAGE_BPS, 5.0);
        assert_close(DEFAULT_TOTAL_COST_PER_SIDE_BPS, 15.0);
        assert_close(
            total_cost_per_side_fraction(DEFAULT_FEE_BPS, DEFAULT_SLIPPAGE_BPS),
            0.0015,
        );
    }

    #[test]
    fn cost_amounts_scale_with_notional() {
        assert_close(cost_amount(10_000.0, 15.0), 15.0);
        assert_close(fee_amount(10_000.0, DEFAULT_FEE_BPS), 10.0);
        assert_close(slippage_amount(10_000.0, DEFAULT_SLIPPAGE_BPS), 5.0);
        assert_close(cost_amount(0.0, 15.0), 0.0);
        assert_close(cost_amount(10_000.0, 0.0), 0.0);
    }

    #[test]
    fn effective_prices_move_against_the_trader() {
        assert_close(effective_buy_price(100.0, 15.0), 100.15);
        assert_close(effective_sell_price(100.0, 15.0), 99.85);
        assert!(effective_buy_price(100.0, 15.0) > 100.0);
        assert!(effective_sell_price(100.0, 15.0) < 100.0);
    }

    #[test]
    fn round_trip_linear_and_exact() {
        assert_close(round_trip_bps(15.0), 30.0);
        assert_close(round_trip_fraction(15.0), 0.003);
        assert_close(round_trip_cost_amount(10_000.0, 15.0), 30.0);
        let exact = round_trip_cost_amount_exact(10_000.0, 15.0);
        assert!(exact < 30.0, "exact {exact} should be below linear 30");
        assert!(exact > 29.9, "exact {exact} should be close to 30");
        assert_close(round_trip_cost_fraction_exact(0.0), 0.0);
    }

    #[test]
    fn breakeven_move_covers_round_trip() {
        let needed = breakeven_move_fraction(15.0);
        assert!(needed > round_trip_fraction(15.0));
        assert_close(net_return_fraction(needed, 15.0), 0.0);
        assert_close(breakeven_move_bps(0.0), 0.0);
        // A flat trade loses exactly the exact round-trip cost.
        assert_close(
            net_return_fraction(0.0, 15.0),
            -round_trip_cost_fraction_exact(15.0),
        );
    }

    #[test]
    fn validation_rejects_bad_costs() {
        assert!(is_valid_cost_bps(0.0));
        assert!(is_valid_cost_bps(15.0));
        assert!(!is_valid_cost_bps(-1.0));
        assert!(!is_valid_cost_bps(BPS_PER_UNIT));
        assert!(!is_valid_cost_bps(f64::NAN));
        assert!(!is_valid_cost_bps(f64::INFINITY));
        assert!(FeeBps::new(-1.0, 5.0).is_none());
        assert!(FeeBps::new(9_999.0, 5.0).is_none());
        assert!(FeeBps::from_total_per_side(20.0).is_some());
    }

    #[test]
    fn schedule_and_sensitivity_levels() {
        let schedule = FeeBps::default();
        assert_close(schedule.total_per_side_bps(), 15.0);
        assert_close(schedule.total_per_side_fraction(), 0.0015);
        assert_close(schedule.round_trip_bps(), 30.0);
        assert_close(
            schedule.round_trip_cost_amount_exact(10_000.0),
            round_trip_cost_amount_exact(10_000.0, 15.0),
        );
        assert_eq!(SENSITIVITY_TOTAL_COST_BPS.len(), 5);
        for (index, level) in SENSITIVITY_TOTAL_COST_BPS.iter().enumerate() {
            assert_close(*level, index as f64 * 5.0);
            assert!(FeeBps::from_total_per_side(*level).is_some());
        }
    }
}
