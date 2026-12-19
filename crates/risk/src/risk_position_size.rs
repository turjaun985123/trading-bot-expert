//! Position sizing from a risk percent and a stop distance.
//!
//! The core idea is fixed-fractional sizing: decide how much of the account
//! equity may be lost if the stop is hit (`risk_percent`), measure how far
//! the stop is from the entry price, and divide the first by the second to
//! get the quantity.
//!
//! ```text
//! risk_amount   = equity * risk_percent / 100
//! stop_distance = |entry_price - stop_price|   (on the correct side)
//! quantity      = risk_amount / stop_distance
//! ```
//!
//! Optional caps (maximum notional, maximum quantity), an exchange-style
//! quantity step (lot size), and minimum quantity / notional checks can be
//! applied on top. Caps and step rounding only ever shrink the position, so
//! the realised risk never exceeds the planned risk by more than floating
//! point noise.
//!
//! This module is market-agnostic and performs no I/O. It makes no claim
//! about profitability; it only sizes a position so that a stop-out loses
//! approximately the requested fraction of equity, before fees and slippage.

use std::fmt;

/// Direction of the intended position.
///
/// The side decides which side of the entry price a protective stop must
/// sit on: below entry for a long, above entry for a short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Buy first, sell to close; the stop sits below the entry price.
    Long,
    /// Sell first, buy to close; the stop sits above the entry price.
    Short,
}

impl Side {
    /// Returns `true` when `stop_price` is on the protective side of
    /// `entry_price` for this side (strictly below for long, strictly
    /// above for short).
    pub fn stop_is_on_correct_side(self, entry_price: f64, stop_price: f64) -> bool {
        match self {
            Side::Long => stop_price < entry_price,
            Side::Short => stop_price > entry_price,
        }
    }

    /// Sign of the price move from entry to stop: `-1.0` for a long stop
    /// below entry, `+1.0` for a short stop above entry.
    pub fn stop_direction(self) -> f64 {
        match self {
            Side::Long => -1.0,
            Side::Short => 1.0,
        }
    }
}

/// Why the final quantity is smaller than the unconstrained quantity, if it
/// is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CapReason {
    /// No cap bound the position; quantity came straight from the risk
    /// percent and stop distance (step rounding may still have trimmed it).
    NotCapped,
    /// `max_notional` bound the position.
    MaxNotional,
    /// `max_quantity` bound the position.
    MaxQuantity,
}

/// Everything that can go wrong while sizing a position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PositionSizeError {
    /// A field was NaN or infinite.
    NonFinite {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A field that must be strictly positive was zero or negative.
    NonPositive {
        /// Name of the offending field.
        field: &'static str,
        /// The offending value.
        value: f64,
    },
    /// Risk percent outside the allowed range `(0, 100]`.
    RiskPercentOutOfRange {
        /// The offending risk percent.
        value: f64,
    },
    /// Entry and stop prices are identical, so the stop distance is zero
    /// and the implied quantity would be infinite.
    ZeroStopDistance,
    /// The stop is on the wrong side of the entry for the chosen side
    /// (for example above entry for a long), which would be a take-profit
    /// level rather than a protective stop.
    StopOnWrongSide {
        /// The requested side.
        side: Side,
        /// The entry price.
        entry_price: f64,
        /// The stop price.
        stop_price: f64,
    },
    /// After caps and step rounding the quantity fell below the required
    /// minimum (or to zero).
    QuantityBelowMinimum {
        /// The computed quantity.
        quantity: f64,
        /// The minimum that was required.
        minimum: f64,
    },
    /// After caps and step rounding the notional fell below the required
    /// minimum.
    NotionalBelowMinimum {
        /// The computed notional value.
        notional: f64,
        /// The minimum that was required.
        minimum: f64,
    },
}

impl fmt::Display for PositionSizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PositionSizeError::NonFinite { field } => {
                write!(f, "{field} must be a finite number")
            }
            PositionSizeError::NonPositive { field, value } => {
                write!(f, "{field} must be positive, got {value}")
            }
            PositionSizeError::RiskPercentOutOfRange { value } => {
                write!(f, "risk_percent must be in (0, 100], got {value}")
            }
            PositionSizeError::ZeroStopDistance => {
                write!(f, "stop price equals entry price; stop distance is zero")
            }
            PositionSizeError::StopOnWrongSide {
                side,
                entry_price,
                stop_price,
            } => {
                write!(
                    f,
                    "stop price {stop_price} is on the wrong side of entry \
                     {entry_price} for a {side:?} position"
                )
            }
            PositionSizeError::QuantityBelowMinimum { quantity, minimum } => {
                write!(f, "quantity {quantity} is below the minimum {minimum}")
            }
            PositionSizeError::NotionalBelowMinimum { notional, minimum } => {
                write!(f, "notional {notional} is below the minimum {minimum}")
            }
        }
    }
}

impl std::error::Error for PositionSizeError {}

/// Inputs for [`size_position`].
///
/// Build one with [`PositionSizeRequest::new`] for the plain
/// risk-percent/stop-distance calculation, then set the optional constraint
/// fields as needed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionSizeRequest {
    /// Account equity in quote currency. Must be positive.
    pub equity: f64,
    /// Percent of equity to risk if the stop is hit, in `(0, 100]`.
    /// For example `1.0` means one percent.
    pub risk_percent: f64,
    /// Intended entry price. Must be positive.
    pub entry_price: f64,
    /// Protective stop price. Must be positive and on the correct side of
    /// the entry for `side`.
    pub stop_price: f64,
    /// Direction of the position.
    pub side: Side,
    /// Optional cap on `quantity * entry_price`, in quote currency.
    pub max_notional: Option<f64>,
    /// Optional cap on the quantity itself, in base units.
    pub max_quantity: Option<f64>,
    /// Optional quantity step (lot size). The quantity is rounded down to
    /// a whole multiple of this step.
    pub quantity_step: Option<f64>,
    /// Optional minimum acceptable quantity after caps and rounding.
    pub min_quantity: Option<f64>,
    /// Optional minimum acceptable notional after caps and rounding.
    pub min_notional: Option<f64>,
}

impl PositionSizeRequest {
    /// Creates a request with no caps, step, or minimums.
    pub fn new(
        equity: f64,
        risk_percent: f64,
        entry_price: f64,
        stop_price: f64,
        side: Side,
    ) -> Self {
        Self {
            equity,
            risk_percent,
            entry_price,
            stop_price,
            side,
            max_notional: None,
            max_quantity: None,
            quantity_step: None,
            min_quantity: None,
            min_notional: None,
        }
    }

    /// Checks every field for finiteness, positivity, and range, including
    /// the stop being on the correct side of the entry.
    pub fn validate(&self) -> Result<(), PositionSizeError> {
        validate_positive("equity", self.equity)?;
        validate_risk_percent(self.risk_percent)?;
        validate_positive("entry_price", self.entry_price)?;
        validate_positive("stop_price", self.stop_price)?;
        validate_optional_positive("max_notional", self.max_notional)?;
        validate_optional_positive("max_quantity", self.max_quantity)?;
        validate_optional_positive("quantity_step", self.quantity_step)?;
        validate_optional_positive("min_quantity", self.min_quantity)?;
        validate_optional_positive("min_notional", self.min_notional)?;
        stop_distance(self.entry_price, self.stop_price, self.side)?;
        Ok(())
    }
}

/// Result of a successful position-size calculation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionSize {
    /// Final quantity in base units, after caps and step rounding.
    pub quantity: f64,
    /// Final notional value, `quantity * entry_price`, in quote currency.
    pub notional: f64,
    /// Amount that would be lost if the stop is hit at the final quantity,
    /// before fees and slippage: `quantity * stop_distance`.
    pub risk_amount: f64,
    /// Amount the risk percent asked to risk before caps and rounding:
    /// `equity * risk_percent / 100`.
    pub planned_risk_amount: f64,
    /// Loss per unit if the stop is hit; equal to `stop_distance`.
    pub risk_per_unit: f64,
    /// Absolute distance between entry and stop prices.
    pub stop_distance: f64,
    /// Stop distance as a percent of the entry price.
    pub stop_distance_percent: f64,
    /// Realised risk as a percent of equity after caps and rounding.
    /// Never exceeds the requested risk percent by more than float noise.
    pub effective_risk_percent: f64,
    /// Notional divided by equity; values above `1.0` imply leverage or
    /// margin would be needed to hold the position.
    pub implied_leverage: f64,
    /// Which cap, if any, bound the quantity.
    pub cap_reason: CapReason,
}

/// Validates that `value` is finite and strictly positive.
pub fn validate_positive(field: &'static str, value: f64) -> Result<(), PositionSizeError> {
    if !value.is_finite() {
        return Err(PositionSizeError::NonFinite { field });
    }
    if value <= 0.0 {
        return Err(PositionSizeError::NonPositive { field, value });
    }
    Ok(())
}

/// Validates an optional field: `None` always passes, `Some` must be finite
/// and strictly positive.
pub fn validate_optional_positive(
    field: &'static str,
    value: Option<f64>,
) -> Result<(), PositionSizeError> {
    match value {
        Some(inner) => validate_positive(field, inner),
        None => Ok(()),
    }
}

/// Validates a risk percent, which must lie in `(0, 100]`.
pub fn validate_risk_percent(risk_percent: f64) -> Result<(), PositionSizeError> {
    if !risk_percent.is_finite() {
        return Err(PositionSizeError::NonFinite {
            field: "risk_percent",
        });
    }
    if risk_percent <= 0.0 || risk_percent > 100.0 {
        return Err(PositionSizeError::RiskPercentOutOfRange {
            value: risk_percent,
        });
    }
    Ok(())
}

/// Amount of equity put at risk: `equity * risk_percent / 100`.
pub fn risk_amount(equity: f64, risk_percent: f64) -> Result<f64, PositionSizeError> {
    validate_positive("equity", equity)?;
    validate_risk_percent(risk_percent)?;
    let amount = equity * risk_percent / 100.0;
    if !amount.is_finite() {
        return Err(PositionSizeError::NonFinite {
            field: "risk_amount",
        });
    }
    Ok(amount)
}

/// Absolute distance between entry and stop, checking that the stop is on
/// the protective side for `side` and not equal to the entry.
pub fn stop_distance(
    entry_price: f64,
    stop_price: f64,
    side: Side,
) -> Result<f64, PositionSizeError> {
    validate_positive("entry_price", entry_price)?;
    validate_positive("stop_price", stop_price)?;
    let distance = match side {
        Side::Long => entry_price - stop_price,
        Side::Short => stop_price - entry_price,
    };
    if distance < 0.0 {
        return Err(PositionSizeError::StopOnWrongSide {
            side,
            entry_price,
            stop_price,
        });
    }
    if distance <= 0.0 {
        return Err(PositionSizeError::ZeroStopDistance);
    }
    Ok(distance)
}

/// Quantity implied by risking `amount` over a per-unit `distance`:
/// `amount / distance`.
pub fn quantity_from_risk(amount: f64, distance: f64) -> Result<f64, PositionSizeError> {
    validate_positive("risk_amount", amount)?;
    validate_positive("stop_distance", distance)?;
    let quantity = amount / distance;
    if !quantity.is_finite() {
        return Err(PositionSizeError::NonFinite { field: "quantity" });
    }
    Ok(quantity)
}

/// Rounds `quantity` down to a whole multiple of `step` (a lot size).
///
/// Rounding is always down so the risk budget is not exceeded. A tiny
/// epsilon guards against values like `2.9999999998` steps, produced by
/// floating point division, losing a whole step.
pub fn round_down_to_step(quantity: f64, step: f64) -> Result<f64, PositionSizeError> {
    validate_positive("quantity", quantity)?;
    validate_positive("quantity_step", step)?;
    let steps = (quantity / step + 1e-9).floor();
    let rounded = steps * step;
    if !rounded.is_finite() {
        return Err(PositionSizeError::NonFinite { field: "quantity" });
    }
    Ok(rounded)
}

/// Stop price at a given absolute `distance` from the entry, on the
/// protective side for `side`.
pub fn stop_price_from_distance(
    entry_price: f64,
    distance: f64,
    side: Side,
) -> Result<f64, PositionSizeError> {
    validate_positive("entry_price", entry_price)?;
    validate_positive("stop_distance", distance)?;
    let stop_price = entry_price + side.stop_direction() * distance;
    validate_positive("stop_price", stop_price)?;
    Ok(stop_price)
}

/// Stop price a given percent away from the entry, on the protective side
/// for `side`. For example a long entered at `100.0` with `2.0` percent
/// gives a stop at `98.0`.
pub fn stop_price_from_percent(
    entry_price: f64,
    stop_percent: f64,
    side: Side,
) -> Result<f64, PositionSizeError> {
    validate_positive("entry_price", entry_price)?;
    validate_positive("stop_percent", stop_percent)?;
    let distance = entry_price * stop_percent / 100.0;
    stop_price_from_distance(entry_price, distance, side)
}

/// Sizes a position from a full [`PositionSizeRequest`], applying caps,
/// step rounding, and minimum checks in that order.
pub fn size_position(request: &PositionSizeRequest) -> Result<PositionSize, PositionSizeError> {
    request.validate()?;

    let planned_risk_amount = risk_amount(request.equity, request.risk_percent)?;
    let distance = stop_distance(request.entry_price, request.stop_price, request.side)?;
    let mut quantity = quantity_from_risk(planned_risk_amount, distance)?;
    let mut cap_reason = CapReason::NotCapped;

    if let Some(max_quantity) = request.max_quantity {
        if quantity > max_quantity {
            quantity = max_quantity;
            cap_reason = CapReason::MaxQuantity;
        }
    }
    if let Some(max_notional) = request.max_notional {
        let capped_quantity = max_notional / request.entry_price;
        if quantity > capped_quantity {
            quantity = capped_quantity;
            cap_reason = CapReason::MaxNotional;
        }
    }
    if let Some(step) = request.quantity_step {
        quantity = round_down_to_step(quantity, step)?;
    }

    if quantity <= 0.0 {
        let minimum = request
            .min_quantity
            .unwrap_or_else(|| request.quantity_step.unwrap_or(0.0));
        return Err(PositionSizeError::QuantityBelowMinimum { quantity, minimum });
    }
    if let Some(min_quantity) = request.min_quantity {
        if quantity < min_quantity {
            return Err(PositionSizeError::QuantityBelowMinimum {
                quantity,
                minimum: min_quantity,
            });
        }
    }

    let notional = quantity * request.entry_price;
    if !notional.is_finite() {
        return Err(PositionSizeError::NonFinite { field: "notional" });
    }
    if let Some(min_notional) = request.min_notional {
        if notional < min_notional {
            return Err(PositionSizeError::NotionalBelowMinimum {
                notional,
                minimum: min_notional,
            });
        }
    }

    let realised_risk_amount = quantity * distance;
    Ok(PositionSize {
        quantity,
        notional,
        risk_amount: realised_risk_amount,
        planned_risk_amount,
        risk_per_unit: distance,
        stop_distance: distance,
        stop_distance_percent: distance / request.entry_price * 100.0,
        effective_risk_percent: realised_risk_amount / request.equity * 100.0,
        implied_leverage: notional / request.equity,
        cap_reason,
    })
}

/// Convenience wrapper for the plain calculation with no caps, step, or
/// minimums.
pub fn size_position_simple(
    equity: f64,
    risk_percent: f64,
    entry_price: f64,
    stop_price: f64,
    side: Side,
) -> Result<PositionSize, PositionSizeError> {
    let request = PositionSizeRequest::new(equity, risk_percent, entry_price, stop_price, side);
    size_position(&request)
}

/// Sizes a position when the stop is expressed as a percent of the entry
/// price instead of an absolute price.
pub fn size_from_stop_percent(
    equity: f64,
    risk_percent: f64,
    entry_price: f64,
    stop_percent: f64,
    side: Side,
) -> Result<PositionSize, PositionSizeError> {
    let stop_price = stop_price_from_percent(entry_price, stop_percent, side)?;
    size_position_simple(equity, risk_percent, entry_price, stop_price, side)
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
    fn long_sizes_from_risk_percent_and_stop_distance() {
        // 1% of 10_000 is 100 at risk; stop is 5 below entry, so 20 units.
        let sized = size_position_simple(10_000.0, 1.0, 100.0, 95.0, Side::Long)
            .expect("valid long sizing");
        assert_close(sized.quantity, 20.0);
        assert_close(sized.notional, 2_000.0);
        assert_close(sized.risk_amount, 100.0);
        assert_close(sized.planned_risk_amount, 100.0);
        assert_close(sized.stop_distance, 5.0);
        assert_close(sized.stop_distance_percent, 5.0);
        assert_close(sized.effective_risk_percent, 1.0);
        assert_close(sized.implied_leverage, 0.2);
        assert_eq!(sized.cap_reason, CapReason::NotCapped);
    }

    #[test]
    fn short_stop_above_entry_sizes_the_same() {
        let sized = size_position_simple(10_000.0, 2.0, 100.0, 110.0, Side::Short)
            .expect("valid short sizing");
        assert_close(sized.quantity, 20.0);
        assert_close(sized.risk_amount, 200.0);
        assert_close(sized.stop_distance_percent, 10.0);
        assert!(Side::Short.stop_is_on_correct_side(100.0, 110.0));
        assert!(!Side::Long.stop_is_on_correct_side(100.0, 110.0));
    }

    #[test]
    fn max_notional_cap_shrinks_quantity_and_risk() {
        let mut request = PositionSizeRequest::new(10_000.0, 1.0, 100.0, 95.0, Side::Long);
        request.max_notional = Some(1_000.0);
        let sized = size_position(&request).expect("capped sizing");
        assert_close(sized.quantity, 10.0);
        assert_close(sized.notional, 1_000.0);
        assert_close(sized.risk_amount, 50.0);
        assert_close(sized.planned_risk_amount, 100.0);
        assert_close(sized.effective_risk_percent, 0.5);
        assert_eq!(sized.cap_reason, CapReason::MaxNotional);
    }

    #[test]
    fn max_quantity_cap_and_step_rounding_only_shrink() {
        let mut request = PositionSizeRequest::new(1_000.0, 1.0, 33.0, 30.0, Side::Long);
        request.quantity_step = Some(0.5);
        let sized = size_position(&request).expect("step-rounded sizing");
        // Unconstrained quantity is 10 / 3 = 3.333..., rounded down to 3.0.
        assert_close(sized.quantity, 3.0);
        assert!(sized.risk_amount < sized.planned_risk_amount);

        request.max_quantity = Some(2.0);
        let capped = size_position(&request).expect("quantity-capped sizing");
        assert_close(capped.quantity, 2.0);
        assert_eq!(capped.cap_reason, CapReason::MaxQuantity);
    }

    #[test]
    fn stop_on_wrong_side_and_zero_distance_are_errors() {
        let wrong_side = size_position_simple(10_000.0, 1.0, 100.0, 105.0, Side::Long);
        assert!(matches!(
            wrong_side,
            Err(PositionSizeError::StopOnWrongSide { .. })
        ));

        let zero = size_position_simple(10_000.0, 1.0, 100.0, 100.0, Side::Short);
        assert_eq!(zero, Err(PositionSizeError::ZeroStopDistance));
    }

    #[test]
    fn invalid_inputs_are_errors_not_panics() {
        assert!(matches!(
            size_position_simple(0.0, 1.0, 100.0, 95.0, Side::Long),
            Err(PositionSizeError::NonPositive {
                field: "equity",
                ..
            })
        ));
        assert!(matches!(
            size_position_simple(10_000.0, 0.0, 100.0, 95.0, Side::Long),
            Err(PositionSizeError::RiskPercentOutOfRange { .. })
        ));
        assert!(matches!(
            size_position_simple(10_000.0, 101.0, 100.0, 95.0, Side::Long),
            Err(PositionSizeError::RiskPercentOutOfRange { .. })
        ));
        assert!(matches!(
            size_position_simple(f64::NAN, 1.0, 100.0, 95.0, Side::Long),
            Err(PositionSizeError::NonFinite { field: "equity" })
        ));
        assert!(matches!(
            size_position_simple(10_000.0, 1.0, -100.0, 95.0, Side::Long),
            Err(PositionSizeError::NonPositive {
                field: "entry_price",
                ..
            })
        ));
    }

    #[test]
    fn minimums_reject_too_small_positions() {
        let mut request = PositionSizeRequest::new(100.0, 1.0, 100.0, 95.0, Side::Long);
        request.min_quantity = Some(1.0);
        assert!(matches!(
            size_position(&request),
            Err(PositionSizeError::QuantityBelowMinimum { .. })
        ));

        request.min_quantity = None;
        request.min_notional = Some(50.0);
        assert!(matches!(
            size_position(&request),
            Err(PositionSizeError::NotionalBelowMinimum { .. })
        ));
    }

    #[test]
    fn helpers_and_percent_stop_agree_with_direct_sizing() {
        assert_close(risk_amount(5_000.0, 0.5).expect("risk amount"), 25.0);
        assert_close(
            stop_distance(100.0, 97.5, Side::Long).expect("distance"),
            2.5,
        );
        assert_close(quantity_from_risk(25.0, 2.5).expect("quantity"), 10.0);
        assert_close(round_down_to_step(3.37, 0.25).expect("rounded"), 3.25);
        assert_close(
            stop_price_from_percent(100.0, 2.0, Side::Long).expect("stop"),
            98.0,
        );
        assert_close(
            stop_price_from_percent(100.0, 2.0, Side::Short).expect("stop"),
            102.0,
        );

        // 1% of 10_000 over a 2% stop on a 100 entry: 100 / 2 = 50 units.
        let sized = size_from_stop_percent(10_000.0, 1.0, 100.0, 2.0, Side::Long)
            .expect("percent-stop sizing");
        assert_close(sized.quantity, 50.0);
        assert_close(sized.notional, 5_000.0);
    }
}
