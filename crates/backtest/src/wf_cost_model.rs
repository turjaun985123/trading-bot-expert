//! Walk-forward transaction cost model: fee + slippage, in basis points
//! per side.
//!
//! A "side" is one execution leg (one buy or one sell). A completed
//! long-only round trip therefore pays the per-side cost twice: once on
//! entry and once on exit. The Step 4 default is a 10 bps fee plus 5 bps
//! slippage per side, i.e. 15 bps total per side.
//!
//! Costs are modelled as a proportional haircut on traded notional.
//! This is a simplification: it ignores fixed per-order fees, spread
//! variation, partial fills, and market impact beyond the flat slippage
//! term. It makes no claim about future costs or profitability; it only
//! applies the stated assumptions consistently so fee/slippage
//! sensitivity runs (0/5/10/15/20 bps total per side) are comparable.

/// Basis points in one whole unit (100% = 10_000 bps).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Default fee charged per side, in basis points.
pub const DEFAULT_FEE_BPS_PER_SIDE: f64 = 10.0;

/// Default slippage assumed per side, in basis points.
pub const DEFAULT_SLIPPAGE_BPS_PER_SIDE: f64 = 5.0;

/// Total-cost-per-side levels (bps) used by the sensitivity sweep.
pub const SENSITIVITY_TOTAL_BPS_PER_SIDE: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];

/// Which execution leg a cost applies to.
///
/// Slippage direction depends on the side: a buyer fills above the
/// reference price, a seller fills below it. The fee is charged on
/// notional regardless of direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Buying to open (or add to) a long position.
    Buy,
    /// Selling to close (or reduce) a long position.
    Sell,
}

/// Fee + slippage cost assumptions, both in basis points per side.
///
/// Values are sanitised on construction: negative or non-finite inputs
/// are clamped to zero so a bad configuration cannot manufacture a
/// rebate or poison downstream arithmetic with NaN.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WfCostModel {
    fee_bps_per_side: f64,
    slippage_bps_per_side: f64,
}

impl Default for WfCostModel {
    /// Step 4 default: 10 bps fee + 5 bps slippage per side.
    fn default() -> Self {
        Self::new(DEFAULT_FEE_BPS_PER_SIDE, DEFAULT_SLIPPAGE_BPS_PER_SIDE)
    }
}

impl WfCostModel {
    /// Creates a model from fee and slippage, each in bps per side.
    ///
    /// Negative or non-finite components are clamped to `0.0`.
    pub fn new(fee_bps_per_side: f64, slippage_bps_per_side: f64) -> Self {
        Self {
            fee_bps_per_side: sanitise_bps(fee_bps_per_side),
            slippage_bps_per_side: sanitise_bps(slippage_bps_per_side),
        }
    }

    /// Creates a model with a given *total* cost per side, split in the
    /// default 2:1 fee-to-slippage ratio.
    ///
    /// Used by the sensitivity sweep, which varies the total
    /// (0/5/10/15/20 bps per side) rather than each component. The split
    /// only matters for reporting; the combined haircut depends solely
    /// on the total.
    pub fn from_total_bps_per_side(total_bps_per_side: f64) -> Self {
        let total = sanitise_bps(total_bps_per_side);
        let fee_share =
            DEFAULT_FEE_BPS_PER_SIDE / (DEFAULT_FEE_BPS_PER_SIDE + DEFAULT_SLIPPAGE_BPS_PER_SIDE);
        Self {
            fee_bps_per_side: total * fee_share,
            slippage_bps_per_side: total * (1.0 - fee_share),
        }
    }

    /// A zero-cost model, for the frictionless end of the sweep.
    pub fn zero() -> Self {
        Self::new(0.0, 0.0)
    }

    /// Fee component, in bps per side.
    pub fn fee_bps_per_side(&self) -> f64 {
        self.fee_bps_per_side
    }

    /// Slippage component, in bps per side.
    pub fn slippage_bps_per_side(&self) -> f64 {
        self.slippage_bps_per_side
    }

    /// Combined fee + slippage, in bps per side.
    pub fn total_bps_per_side(&self) -> f64 {
        self.fee_bps_per_side + self.slippage_bps_per_side
    }

    /// Combined cost of one side as a fraction of notional
    /// (e.g. 15 bps per side -> `0.0015`).
    pub fn cost_fraction_per_side(&self) -> f64 {
        self.total_bps_per_side() / BPS_PER_UNIT
    }

    /// Multiplicative factor retained after one side's cost
    /// (e.g. 15 bps per side -> `0.9985`).
    pub fn retention_factor_per_side(&self) -> f64 {
        1.0 - self.cost_fraction_per_side()
    }

    /// Multiplicative factor retained after a full round trip
    /// (entry side + exit side), before any price movement.
    pub fn round_trip_retention_factor(&self) -> f64 {
        let per_side = self.retention_factor_per_side();
        per_side * per_side
    }

    /// Cost in currency units for trading `notional` on one side.
    ///
    /// Non-finite or negative notional yields `0.0`.
    pub fn cost_amount(&self, notional: f64) -> f64 {
        if !notional.is_finite() || notional <= 0.0 {
            return 0.0;
        }
        notional * self.cost_fraction_per_side()
    }

    /// Effective fill price after slippage only (fee excluded).
    ///
    /// Buys fill above `reference_price`, sells below it, by the
    /// slippage fraction. Returns `reference_price` unchanged when it
    /// is non-finite or non-positive.
    pub fn slipped_price(&self, reference_price: f64, side: Side) -> f64 {
        if !reference_price.is_finite() || reference_price <= 0.0 {
            return reference_price;
        }
        let slip = self.slippage_bps_per_side / BPS_PER_UNIT;
        match side {
            Side::Buy => reference_price * (1.0 + slip),
            Side::Sell => reference_price * (1.0 - slip),
        }
    }

    /// Net return of a long round trip after both sides' costs.
    ///
    /// `gross_return` is the fractional price return
    /// (`exit / entry - 1`). The result applies the per-side retention
    /// factor on entry and exit:
    /// `(1 + gross) * retention^2 - 1`. A non-finite `gross_return`
    /// is returned unchanged so callers can detect bad input.
    pub fn net_round_trip_return(&self, gross_return: f64) -> f64 {
        if !gross_return.is_finite() {
            return gross_return;
        }
        (1.0 + gross_return) * self.round_trip_retention_factor() - 1.0
    }

    /// Gross return needed for a round trip to break even after costs.
    ///
    /// With zero costs this is `0.0`; at 15 bps per side it is about
    /// `0.00300676` (roughly 30.07 bps).
    pub fn breakeven_gross_return(&self) -> f64 {
        let retention = self.round_trip_retention_factor();
        if retention <= 0.0 {
            return f64::INFINITY;
        }
        1.0 / retention - 1.0
    }

    /// Whether both components are zero.
    pub fn is_zero(&self) -> bool {
        self.total_bps_per_side() <= 0.0
    }
}

/// Builds the five sensitivity-sweep models, one per total-cost level
/// in [`SENSITIVITY_TOTAL_BPS_PER_SIDE`], in ascending order.
pub fn sensitivity_models() -> [WfCostModel; 5] {
    let mut models = [WfCostModel::zero(); 5];
    for (slot, total) in models.iter_mut().zip(SENSITIVITY_TOTAL_BPS_PER_SIDE) {
        *slot = WfCostModel::from_total_bps_per_side(total);
    }
    models
}

/// Clamps a bps input to a finite, non-negative value.
fn sanitise_bps(bps: f64) -> f64 {
    if bps.is_finite() && bps > 0.0 {
        bps
    } else {
        0.0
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
    fn default_is_10_bps_fee_plus_5_bps_slippage() {
        let model = WfCostModel::default();
        assert_close(model.fee_bps_per_side(), 10.0);
        assert_close(model.slippage_bps_per_side(), 5.0);
        assert_close(model.total_bps_per_side(), 15.0);
        assert_close(model.cost_fraction_per_side(), 0.0015);
        assert_close(model.retention_factor_per_side(), 0.9985);
        assert!(!model.is_zero());
    }

    #[test]
    fn round_trip_pays_both_sides() {
        let model = WfCostModel::default();
        // 0.9985^2 = 0.99700225; a flat trade loses ~29.98 bps net.
        assert_close(model.round_trip_retention_factor(), 0.99700225);
        assert_close(model.net_round_trip_return(0.0), -0.00299775);
        assert_close(model.breakeven_gross_return(), 0.003_006_763_525_358_113_8);
    }

    #[test]
    fn net_return_applies_costs_to_gross() {
        let model = WfCostModel::default();
        // +10% gross: 1.10 * 0.99700225 - 1 = 0.096702475.
        assert_close(model.net_round_trip_return(0.10), 0.096702475);
        // -10% gross: 0.90 * 0.99700225 - 1 = -0.102697975.
        assert_close(model.net_round_trip_return(-0.10), -0.102697975);
        // Breakeven gross nets to zero.
        let be = model.breakeven_gross_return();
        assert_close(model.net_round_trip_return(be), 0.0);
    }

    #[test]
    fn zero_cost_model_is_identity() {
        let model = WfCostModel::zero();
        assert!(model.is_zero());
        assert_close(model.retention_factor_per_side(), 1.0);
        assert_close(model.net_round_trip_return(0.05), 0.05);
        assert_close(model.breakeven_gross_return(), 0.0);
        assert_close(model.cost_amount(10_000.0), 0.0);
        assert_close(model.slipped_price(100.0, Side::Buy), 100.0);
    }

    #[test]
    fn cost_amount_scales_with_notional() {
        let model = WfCostModel::default();
        // 15 bps of 10_000 = 15.0 per side.
        assert_close(model.cost_amount(10_000.0), 15.0);
        assert_close(model.cost_amount(0.0), 0.0);
        assert_close(model.cost_amount(-500.0), 0.0);
        assert_close(model.cost_amount(f64::NAN), 0.0);
        assert_close(model.cost_amount(f64::INFINITY), 0.0);
    }

    #[test]
    fn slippage_moves_fill_against_the_trader() {
        let model = WfCostModel::default();
        // 5 bps slippage on 100.0: buy 100.05, sell 99.95.
        assert_close(model.slipped_price(100.0, Side::Buy), 100.05);
        assert_close(model.slipped_price(100.0, Side::Sell), 99.95);
        // Bad reference prices pass through unchanged.
        assert_close(model.slipped_price(0.0, Side::Buy), 0.0);
        assert!(model.slipped_price(f64::NAN, Side::Sell).is_nan());
    }

    #[test]
    fn sensitivity_sweep_covers_zero_to_twenty_bps() {
        let models = sensitivity_models();
        assert_eq!(models.len(), SENSITIVITY_TOTAL_BPS_PER_SIDE.len());
        for (model, total) in models.iter().zip(SENSITIVITY_TOTAL_BPS_PER_SIDE) {
            assert_close(model.total_bps_per_side(), total);
        }
        // The 15 bps level matches the default model's total and split.
        assert_close(models[3].fee_bps_per_side(), 10.0);
        assert_close(models[3].slippage_bps_per_side(), 5.0);
        // Higher cost strictly lowers the net of a flat round trip.
        let nets: Vec<f64> = models
            .iter()
            .map(|model| model.net_round_trip_return(0.0))
            .collect();
        for pair in nets.windows(2) {
            assert!(pair[0] > pair[1], "nets must decrease: {nets:?}");
        }
    }

    #[test]
    fn invalid_inputs_are_sanitised() {
        let model = WfCostModel::new(-10.0, f64::NAN);
        assert!(model.is_zero());
        let model = WfCostModel::new(f64::INFINITY, 5.0);
        assert_close(model.fee_bps_per_side(), 0.0);
        assert_close(model.slippage_bps_per_side(), 5.0);
        let model = WfCostModel::from_total_bps_per_side(-15.0);
        assert!(model.is_zero());
        assert!(WfCostModel::default()
            .net_round_trip_return(f64::NAN)
            .is_nan());
    }
}
