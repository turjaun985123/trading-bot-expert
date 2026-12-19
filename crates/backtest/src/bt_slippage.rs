//! Slippage modelling for backtests.
//!
//! Slippage is the adverse difference between the price a strategy
//! expects (for example a candle close or a quoted mid price) and the
//! price it is assumed to actually fill at. Ignoring it makes a
//! backtest systematically optimistic, so this module provides several
//! composable, deterministic models:
//!
//! * fixed slippage in basis points, absolute price units, or ticks;
//! * a fraction of the quoted bid/ask spread (half-spread by default
//!   in spirit, but the fraction is explicit);
//! * slippage proportional to recent volatility;
//! * market impact that grows with order size, either linearly or
//!   with the square-root law commonly used for impact estimates.
//!
//! Buys fill above the reference price and sells fill below it.
//! All inputs are validated: non-finite or negative parameters are
//! rejected with an error instead of silently producing nonsense.
//! This module is market-agnostic, performs no I/O, and makes no
//! claim about what slippage any real venue will produce; the caller
//! chooses parameters appropriate to the instrument being simulated.

/// Number of basis points in one whole unit (100%).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Side of a simulated order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Buying: adverse slippage moves the fill price up.
    Buy,
    /// Selling: adverse slippage moves the fill price down.
    Sell,
}

impl Side {
    /// Sign applied to the per-unit slippage amount: `+1.0` for buys,
    /// `-1.0` for sells.
    pub fn sign(self) -> f64 {
        match self {
            Side::Buy => 1.0,
            Side::Sell => -1.0,
        }
    }

    /// The opposite side.
    pub fn opposite(self) -> Side {
        match self {
            Side::Buy => Side::Sell,
            Side::Sell => Side::Buy,
        }
    }

    /// Whether this is a buy.
    pub fn is_buy(self) -> bool {
        matches!(self, Side::Buy)
    }
}

/// Why a slippage computation was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlippageError {
    /// Reference price was not finite and strictly positive.
    InvalidPrice,
    /// Quantity was not finite or was negative.
    InvalidQuantity,
    /// A model parameter was not finite, was negative where that is
    /// meaningless, or was zero where a positive value is required.
    /// The payload names the offending parameter.
    InvalidParameter(&'static str),
    /// Slippage on a sell would push the fill price to zero or below,
    /// or a buy fill overflowed to a non-finite value.
    SlippageExceedsPrice,
}

impl std::fmt::Display for SlippageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SlippageError::InvalidPrice => {
                write!(f, "reference price must be finite and positive")
            }
            SlippageError::InvalidQuantity => {
                write!(f, "quantity must be finite and non-negative")
            }
            SlippageError::InvalidParameter(name) => {
                write!(f, "invalid slippage parameter: {name}")
            }
            SlippageError::SlippageExceedsPrice => {
                write!(f, "slippage would produce a non-positive fill price")
            }
        }
    }
}

impl std::error::Error for SlippageError {}

/// A single slippage model. Parameters are validated on use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SlippageModel {
    /// No slippage: fills happen exactly at the reference price.
    Zero,
    /// Fixed slippage in basis points of the reference price.
    /// `10.0` means 0.10% adverse movement.
    FixedBps(f64),
    /// Fixed slippage in absolute price units per unit traded.
    FixedAbsolute(f64),
    /// Fixed slippage expressed in ticks: `ticks * tick_size`.
    FixedTicks {
        /// Number of ticks of adverse movement (may be fractional).
        ticks: f64,
        /// Price size of one tick; must be positive.
        tick_size: f64,
    },
    /// A fraction of the quoted spread, where the spread itself is
    /// expressed in basis points of the reference price. A fraction
    /// of `0.5` models crossing half the spread from the mid price.
    SpreadFraction {
        /// Full bid/ask spread in basis points.
        spread_bps: f64,
        /// Fraction of the spread paid as slippage.
        fraction: f64,
    },
    /// Slippage proportional to volatility: the adverse move is
    /// `coefficient * volatility`, where `volatility` is a fraction
    /// (for example `0.02` for 2% per-bar volatility).
    Volatility {
        /// Multiplier applied to volatility; `0.1` pays a tenth of
        /// one volatility unit.
        coefficient: f64,
        /// Volatility as a fraction of price.
        volatility: f64,
    },
    /// Square-root market impact: slippage in basis points is
    /// `coefficient_bps * sqrt(quantity / reference_quantity)`.
    /// Quadrupling the order size doubles the impact.
    SqrtImpact {
        /// Impact in basis points at the reference quantity.
        coefficient_bps: f64,
        /// Quantity at which impact equals `coefficient_bps`;
        /// must be positive.
        reference_quantity: f64,
    },
    /// Linear market impact: slippage in basis points is
    /// `bps_per_unit * quantity`.
    LinearImpact {
        /// Additional basis points of slippage per unit traded.
        bps_per_unit: f64,
    },
}

/// Result of applying a slippage model to one simulated order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillEstimate {
    /// Side of the simulated order.
    pub side: Side,
    /// Price the strategy expected before slippage.
    pub reference_price: f64,
    /// Assumed fill price after adverse slippage.
    pub fill_price: f64,
    /// Quantity traded.
    pub quantity: f64,
    /// Adverse price movement per unit, always non-negative.
    pub slippage_per_unit: f64,
    /// Adverse movement in basis points of the reference price.
    pub slippage_bps: f64,
    /// Total cost of slippage: `slippage_per_unit * quantity`.
    pub total_slippage_cost: f64,
}

/// Converts basis points to a fraction: `25.0` bps becomes `0.0025`.
pub fn bps_to_fraction(bps: f64) -> f64 {
    bps / BPS_PER_UNIT
}

/// Converts a fraction to basis points: `0.0025` becomes `25.0` bps.
pub fn fraction_to_bps(fraction: f64) -> f64 {
    fraction * BPS_PER_UNIT
}

/// Returns `true` when `value` is finite and strictly positive.
pub fn is_valid_positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

/// Returns `true` when `value` is finite and non-negative.
pub fn is_valid_non_negative(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

/// Validates a reference price.
pub fn validate_price(price: f64) -> Result<(), SlippageError> {
    if is_valid_positive(price) {
        Ok(())
    } else {
        Err(SlippageError::InvalidPrice)
    }
}

/// Validates an order quantity. Zero is allowed and models a
/// no-trade fill whose total slippage cost is zero.
pub fn validate_quantity(quantity: f64) -> Result<(), SlippageError> {
    if is_valid_non_negative(quantity) {
        Ok(())
    } else {
        Err(SlippageError::InvalidQuantity)
    }
}

/// Validates a non-negative model parameter.
pub fn validate_parameter(name: &'static str, value: f64) -> Result<(), SlippageError> {
    if is_valid_non_negative(value) {
        Ok(())
    } else {
        Err(SlippageError::InvalidParameter(name))
    }
}

/// Validates a strictly positive model parameter.
pub fn validate_positive_parameter(name: &'static str, value: f64) -> Result<(), SlippageError> {
    if is_valid_positive(value) {
        Ok(())
    } else {
        Err(SlippageError::InvalidParameter(name))
    }
}

impl SlippageModel {
    /// Adverse slippage in basis points for an order of `quantity`
    /// at `reference_price`. Price is only needed to express
    /// absolute/tick models in basis points.
    pub fn slippage_bps(self, reference_price: f64, quantity: f64) -> Result<f64, SlippageError> {
        let per_unit = self.slippage_per_unit(reference_price, quantity)?;
        Ok(fraction_to_bps(per_unit / reference_price))
    }

    /// Adverse price movement per unit traded, always non-negative.
    pub fn slippage_per_unit(
        self,
        reference_price: f64,
        quantity: f64,
    ) -> Result<f64, SlippageError> {
        validate_price(reference_price)?;
        validate_quantity(quantity)?;
        let per_unit = match self {
            SlippageModel::Zero => 0.0,
            SlippageModel::FixedBps(bps) => {
                validate_parameter("fixed_bps", bps)?;
                reference_price * bps_to_fraction(bps)
            }
            SlippageModel::FixedAbsolute(amount) => {
                validate_parameter("fixed_absolute", amount)?;
                amount
            }
            SlippageModel::FixedTicks { ticks, tick_size } => {
                validate_parameter("ticks", ticks)?;
                validate_positive_parameter("tick_size", tick_size)?;
                ticks * tick_size
            }
            SlippageModel::SpreadFraction {
                spread_bps,
                fraction,
            } => {
                validate_parameter("spread_bps", spread_bps)?;
                validate_parameter("spread_fraction", fraction)?;
                reference_price * bps_to_fraction(spread_bps * fraction)
            }
            SlippageModel::Volatility {
                coefficient,
                volatility,
            } => {
                validate_parameter("volatility_coefficient", coefficient)?;
                validate_parameter("volatility", volatility)?;
                reference_price * coefficient * volatility
            }
            SlippageModel::SqrtImpact {
                coefficient_bps,
                reference_quantity,
            } => {
                validate_parameter("impact_coefficient_bps", coefficient_bps)?;
                validate_positive_parameter("reference_quantity", reference_quantity)?;
                let ratio = quantity / reference_quantity;
                reference_price * bps_to_fraction(coefficient_bps * ratio.sqrt())
            }
            SlippageModel::LinearImpact { bps_per_unit } => {
                validate_parameter("bps_per_unit", bps_per_unit)?;
                reference_price * bps_to_fraction(bps_per_unit * quantity)
            }
        };
        if per_unit.is_finite() && per_unit >= 0.0 {
            Ok(per_unit)
        } else {
            Err(SlippageError::SlippageExceedsPrice)
        }
    }

    /// Applies this model to one order, returning the fill estimate.
    pub fn apply(
        self,
        side: Side,
        reference_price: f64,
        quantity: f64,
    ) -> Result<FillEstimate, SlippageError> {
        let per_unit = self.slippage_per_unit(reference_price, quantity)?;
        build_fill(side, reference_price, quantity, per_unit)
    }

    /// Applies this model with the adverse move capped at `max_bps`
    /// basis points of the reference price. Useful for stress tests
    /// that bound worst-case execution assumptions.
    pub fn apply_capped(
        self,
        side: Side,
        reference_price: f64,
        quantity: f64,
        max_bps: f64,
    ) -> Result<FillEstimate, SlippageError> {
        validate_parameter("max_bps", max_bps)?;
        let per_unit = self.slippage_per_unit(reference_price, quantity)?;
        let cap = reference_price * bps_to_fraction(max_bps);
        build_fill(side, reference_price, quantity, per_unit.min(cap))
    }
}

/// Builds a [`FillEstimate`] from a validated per-unit slippage.
pub fn build_fill(
    side: Side,
    reference_price: f64,
    quantity: f64,
    slippage_per_unit: f64,
) -> Result<FillEstimate, SlippageError> {
    validate_price(reference_price)?;
    validate_quantity(quantity)?;
    validate_parameter("slippage_per_unit", slippage_per_unit)?;
    let fill_price = reference_price + side.sign() * slippage_per_unit;
    if !fill_price.is_finite() || fill_price <= 0.0 {
        return Err(SlippageError::SlippageExceedsPrice);
    }
    let total_slippage_cost = slippage_per_unit * quantity;
    if !total_slippage_cost.is_finite() {
        return Err(SlippageError::SlippageExceedsPrice);
    }
    Ok(FillEstimate {
        side,
        reference_price,
        fill_price,
        quantity,
        slippage_per_unit,
        slippage_bps: fraction_to_bps(slippage_per_unit / reference_price),
        total_slippage_cost,
    })
}

/// Convenience wrapper around [`SlippageModel::apply`].
pub fn apply_slippage(
    model: SlippageModel,
    side: Side,
    reference_price: f64,
    quantity: f64,
) -> Result<FillEstimate, SlippageError> {
    model.apply(side, reference_price, quantity)
}

/// Applies one model to many reference prices at the same quantity.
/// An empty slice yields an empty vector; the first invalid price
/// aborts the whole batch with an error.
pub fn apply_to_prices(
    model: SlippageModel,
    side: Side,
    reference_prices: &[f64],
    quantity: f64,
) -> Result<Vec<FillEstimate>, SlippageError> {
    validate_quantity(quantity)?;
    let mut fills = Vec::with_capacity(reference_prices.len());
    for price in reference_prices {
        fills.push(model.apply(side, *price, quantity)?);
    }
    Ok(fills)
}

/// Adverse slippage in basis points between an expected and an actual
/// fill price. Positive means the fill was worse than expected:
/// above expectation for a buy, below it for a sell. Negative means
/// price improvement. Returns `None` for invalid prices.
pub fn adverse_slippage_bps(side: Side, expected_price: f64, actual_price: f64) -> Option<f64> {
    if !is_valid_positive(expected_price) || !is_valid_positive(actual_price) {
        return None;
    }
    let adverse = side.sign() * (actual_price - expected_price);
    let bps = fraction_to_bps(adverse / expected_price);
    if bps.is_finite() {
        Some(bps)
    } else {
        None
    }
}

/// Total slippage cost across fills. Non-finite entries (which
/// [`build_fill`] never produces) are skipped rather than poisoning
/// the sum. An empty slice totals zero.
pub fn total_slippage_cost(fills: &[FillEstimate]) -> f64 {
    fills
        .iter()
        .map(|fill| fill.total_slippage_cost)
        .filter(|cost| cost.is_finite())
        .sum()
}

/// Quantity-weighted average slippage in basis points across fills.
/// Returns `None` when there are no fills or total quantity is zero.
pub fn weighted_average_slippage_bps(fills: &[FillEstimate]) -> Option<f64> {
    let mut weighted_sum = 0.0_f64;
    let mut total_quantity = 0.0_f64;
    for fill in fills {
        if fill.slippage_bps.is_finite() && is_valid_non_negative(fill.quantity) {
            weighted_sum += fill.slippage_bps * fill.quantity;
            total_quantity += fill.quantity;
        }
    }
    if total_quantity > 0.0 && weighted_sum.is_finite() {
        Some(weighted_sum / total_quantity)
    } else {
        None
    }
}

/// Simple (unweighted) mean slippage in basis points across fills.
/// Returns `None` for an empty slice.
pub fn mean_slippage_bps(fills: &[FillEstimate]) -> Option<f64> {
    let mut sum = 0.0_f64;
    let mut count = 0_usize;
    for fill in fills {
        if fill.slippage_bps.is_finite() {
            sum += fill.slippage_bps;
            count = count.saturating_add(1);
        }
    }
    if count == 0 {
        None
    } else {
        Some(sum / count as f64)
    }
}

/// Largest slippage in basis points among fills, or `None` when the
/// slice is empty.
pub fn worst_slippage_bps(fills: &[FillEstimate]) -> Option<f64> {
    fills
        .iter()
        .map(|fill| fill.slippage_bps)
        .filter(|bps| bps.is_finite())
        .fold(None, |worst: Option<f64>, bps| match worst {
            Some(current) if current >= bps => Some(current),
            _ => Some(bps),
        })
}

/// A combined model that sums several slippage components, which is
/// how execution cost is usually decomposed: a fixed floor, plus
/// spread crossing, plus a volatility term, plus size impact.
/// Every component defaults to zero, so callers enable only the
/// terms they want.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombinedSlippage {
    /// Fixed floor in basis points.
    pub fixed_bps: f64,
    /// Full bid/ask spread in basis points.
    pub spread_bps: f64,
    /// Fraction of the spread paid (for example `0.5`).
    pub spread_fraction: f64,
    /// Multiplier applied to `volatility`.
    pub volatility_coefficient: f64,
    /// Volatility as a fraction of price (for example `0.02`).
    pub volatility: f64,
    /// Square-root impact in basis points at `reference_quantity`.
    /// Ignored when zero.
    pub impact_coefficient_bps: f64,
    /// Reference quantity for the impact term; must be positive
    /// when `impact_coefficient_bps` is non-zero.
    pub reference_quantity: f64,
}

impl Default for CombinedSlippage {
    fn default() -> Self {
        CombinedSlippage {
            fixed_bps: 0.0,
            spread_bps: 0.0,
            spread_fraction: 0.0,
            volatility_coefficient: 0.0,
            volatility: 0.0,
            impact_coefficient_bps: 0.0,
            reference_quantity: 1.0,
        }
    }
}

impl CombinedSlippage {
    /// A combined model with only a fixed basis-point floor.
    pub fn fixed_only(fixed_bps: f64) -> Self {
        CombinedSlippage {
            fixed_bps,
            ..CombinedSlippage::default()
        }
    }

    /// Total adverse slippage in basis points for `quantity`.
    pub fn total_bps(&self, quantity: f64) -> Result<f64, SlippageError> {
        validate_quantity(quantity)?;
        validate_parameter("fixed_bps", self.fixed_bps)?;
        validate_parameter("spread_bps", self.spread_bps)?;
        validate_parameter("spread_fraction", self.spread_fraction)?;
        validate_parameter("volatility_coefficient", self.volatility_coefficient)?;
        validate_parameter("volatility", self.volatility)?;
        validate_parameter("impact_coefficient_bps", self.impact_coefficient_bps)?;
        let mut bps = self.fixed_bps
            + self.spread_bps * self.spread_fraction
            + fraction_to_bps(self.volatility_coefficient * self.volatility);
        if self.impact_coefficient_bps > 0.0 {
            validate_positive_parameter("reference_quantity", self.reference_quantity)?;
            let ratio = quantity / self.reference_quantity;
            bps += self.impact_coefficient_bps * ratio.sqrt();
        }
        if bps.is_finite() && bps >= 0.0 {
            Ok(bps)
        } else {
            Err(SlippageError::SlippageExceedsPrice)
        }
    }

    /// Applies the combined model to one order.
    pub fn apply(
        &self,
        side: Side,
        reference_price: f64,
        quantity: f64,
    ) -> Result<FillEstimate, SlippageError> {
        validate_price(reference_price)?;
        let bps = self.total_bps(quantity)?;
        let per_unit = reference_price * bps_to_fraction(bps);
        build_fill(side, reference_price, quantity, per_unit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        let tolerance = 1e-9 * expected.abs().max(1.0);
        assert!(
            (actual - expected).abs() <= tolerance,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn fixed_bps_moves_buy_up_and_sell_down() {
        let model = SlippageModel::FixedBps(10.0);
        let buy = model.apply(Side::Buy, 200.0, 3.0).expect("valid buy");
        assert_close(buy.fill_price, 200.2);
        assert_close(buy.slippage_per_unit, 0.2);
        assert_close(buy.slippage_bps, 10.0);
        assert_close(buy.total_slippage_cost, 0.6);

        let sell = model.apply(Side::Sell, 200.0, 3.0).expect("valid sell");
        assert_close(sell.fill_price, 199.8);
        assert_close(sell.total_slippage_cost, 0.6);
    }

    #[test]
    fn zero_and_tick_models() {
        let zero = SlippageModel::Zero
            .apply(Side::Buy, 50.0, 10.0)
            .expect("zero model");
        assert_close(zero.fill_price, 50.0);
        assert_close(zero.total_slippage_cost, 0.0);

        let ticks = SlippageModel::FixedTicks {
            ticks: 2.0,
            tick_size: 0.05,
        };
        let fill = ticks.apply(Side::Sell, 50.0, 4.0).expect("tick model");
        assert_close(fill.fill_price, 49.9);
        assert_close(fill.slippage_bps, 20.0);
    }

    #[test]
    fn half_spread_and_volatility_models() {
        let spread = SlippageModel::SpreadFraction {
            spread_bps: 8.0,
            fraction: 0.5,
        };
        assert_close(spread.slippage_bps(100.0, 1.0).expect("spread bps"), 4.0);

        let vol = SlippageModel::Volatility {
            coefficient: 0.1,
            volatility: 0.02,
        };
        // 0.1 * 2% = 0.2% = 20 bps.
        assert_close(vol.slippage_bps(100.0, 1.0).expect("vol bps"), 20.0);
    }

    #[test]
    fn sqrt_impact_scales_with_square_root_of_size() {
        let model = SlippageModel::SqrtImpact {
            coefficient_bps: 5.0,
            reference_quantity: 100.0,
        };
        let at_ref = model.slippage_bps(100.0, 100.0).expect("at ref");
        let at_quad = model.slippage_bps(100.0, 400.0).expect("at quad");
        let at_zero = model.slippage_bps(100.0, 0.0).expect("at zero");
        assert_close(at_ref, 5.0);
        assert_close(at_quad, 10.0);
        assert_close(at_zero, 0.0);
    }

    #[test]
    fn linear_impact_and_cap() {
        let model = SlippageModel::LinearImpact { bps_per_unit: 2.0 };
        assert_close(model.slippage_bps(100.0, 10.0).expect("linear bps"), 20.0);
        let capped = model
            .apply_capped(Side::Buy, 100.0, 10.0, 15.0)
            .expect("capped fill");
        assert_close(capped.slippage_bps, 15.0);
        assert_close(capped.fill_price, 100.15);
    }

    #[test]
    fn invalid_inputs_are_rejected_without_panicking() {
        let model = SlippageModel::FixedBps(10.0);
        assert_eq!(
            model.apply(Side::Buy, 0.0, 1.0),
            Err(SlippageError::InvalidPrice)
        );
        assert_eq!(
            model.apply(Side::Buy, f64::NAN, 1.0),
            Err(SlippageError::InvalidPrice)
        );
        assert_eq!(
            model.apply(Side::Buy, 100.0, -1.0),
            Err(SlippageError::InvalidQuantity)
        );
        assert_eq!(
            SlippageModel::FixedBps(-5.0).apply(Side::Buy, 100.0, 1.0),
            Err(SlippageError::InvalidParameter("fixed_bps"))
        );
        // A sell whose slippage exceeds the price is impossible.
        assert_eq!(
            SlippageModel::FixedAbsolute(150.0).apply(Side::Sell, 100.0, 1.0),
            Err(SlippageError::SlippageExceedsPrice)
        );
    }

    #[test]
    fn adverse_slippage_sign_convention() {
        // Buy filled above expectation: adverse, positive.
        assert_close(
            adverse_slippage_bps(Side::Buy, 100.0, 100.1).expect("buy"),
            10.0,
        );
        // Sell filled below expectation: adverse, positive.
        assert_close(
            adverse_slippage_bps(Side::Sell, 100.0, 99.9).expect("sell"),
            10.0,
        );
        // Buy filled below expectation: improvement, negative.
        assert_close(
            adverse_slippage_bps(Side::Buy, 100.0, 99.9).expect("better"),
            -10.0,
        );
        assert_eq!(adverse_slippage_bps(Side::Buy, 0.0, 100.0), None);
    }

    #[test]
    fn batch_and_aggregates_handle_empty_input() {
        let model = SlippageModel::FixedBps(10.0);
        let empty = apply_to_prices(model, Side::Buy, &[], 1.0).expect("empty batch");
        assert!(empty.is_empty());
        assert_close(total_slippage_cost(&empty), 0.0);
        assert_eq!(weighted_average_slippage_bps(&empty), None);
        assert_eq!(mean_slippage_bps(&empty), None);
        assert_eq!(worst_slippage_bps(&empty), None);

        let fills = apply_to_prices(model, Side::Buy, &[100.0, 200.0], 2.0).expect("batch");
        assert_eq!(fills.len(), 2);
        assert_close(total_slippage_cost(&fills), 0.6);
        assert_close(
            weighted_average_slippage_bps(&fills).expect("weighted"),
            10.0,
        );
        assert_close(worst_slippage_bps(&fills).expect("worst"), 10.0);
    }

    #[test]
    fn combined_model_sums_components() {
        let combined = CombinedSlippage {
            fixed_bps: 2.0,
            spread_bps: 8.0,
            spread_fraction: 0.5,
            volatility_coefficient: 0.1,
            volatility: 0.02,
            impact_coefficient_bps: 5.0,
            reference_quantity: 100.0,
        };
        // 2 + 4 + 20 + 5 (at reference quantity) = 31 bps.
        assert_close(combined.total_bps(100.0).expect("total bps"), 31.0);
        let fill = combined
            .apply(Side::Sell, 100.0, 100.0)
            .expect("combined fill");
        assert_close(fill.fill_price, 99.69);
        assert_close(fill.total_slippage_cost, 31.0);

        let fixed = CombinedSlippage::fixed_only(3.0);
        assert_close(fixed.total_bps(999.0).expect("fixed only"), 3.0);
        assert_close(
            CombinedSlippage::default()
                .total_bps(10.0)
                .expect("default zero"),
            0.0,
        );
    }

    #[test]
    fn bps_conversion_round_trips() {
        assert_close(bps_to_fraction(25.0), 0.0025);
        assert_close(fraction_to_bps(0.0025), 25.0);
        assert_eq!(Side::Buy.opposite(), Side::Sell);
        assert!(Side::Buy.is_buy());
        assert!(!Side::Sell.is_buy());
    }
}
