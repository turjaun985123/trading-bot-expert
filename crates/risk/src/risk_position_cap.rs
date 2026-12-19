//! Position size cap derived from an equity percent and a price.
//!
//! The rule is deliberately simple: a single position may use at most a
//! configured percent of account equity. Given the current price, that
//! notional budget converts directly into a maximum quantity:
//!
//! ```text
//! max_notional = equity * equity_percent / 100
//! max_quantity = max_notional / price
//! ```
//!
//! On top of the plain calculation this module accounts for a position
//! that is already open (only the remaining headroom may be added),
//! optional absolute quantity/notional caps that can only tighten the
//! equity-percent cap, an exchange-style quantity step (lot size) that
//! rounds quantities down, and minimum quantity/notional checks.
//!
//! The equity percent is limited to `(0, 100]`: this is a spot-style cap
//! with no leverage, so a position may never be budgeted more than the
//! whole account. Caps and step rounding only ever shrink the permitted
//! quantity, never grow it.
//!
//! This module is market-agnostic pure arithmetic: no I/O, no network,
//! no credentials. It makes no claim about profitability; it only bounds
//! how large one position may become relative to equity.

use std::fmt;

/// Largest equity percent a position cap may use: the whole account.
pub const MAX_EQUITY_PERCENT: f64 = 100.0;

/// Relative tolerance used when deciding whether a requested quantity is
/// at, within, or above the remaining headroom. It absorbs floating point
/// noise from the notional/price division without materially loosening
/// the cap.
pub const CAP_TOLERANCE_FRACTION: f64 = 1e-12;

/// Everything that can go wrong while computing or checking a cap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PositionCapError {
    /// A field was NaN or infinite, or a computed value overflowed.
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
    /// A field that must be zero or positive was negative.
    Negative {
        /// Name of the offending field.
        field: &'static str,
        /// The offending value.
        value: f64,
    },
    /// Equity percent outside the allowed range `(0, 100]`.
    EquityPercentOutOfRange {
        /// The offending equity percent.
        value: f64,
    },
    /// The permitted quantity fell below the required minimum (or to
    /// zero after step rounding).
    QuantityBelowMinimum {
        /// The permitted quantity.
        quantity: f64,
        /// The minimum that was required.
        minimum: f64,
    },
    /// The permitted notional fell below the required minimum.
    NotionalBelowMinimum {
        /// The permitted notional value.
        notional: f64,
        /// The minimum that was required.
        minimum: f64,
    },
}

impl fmt::Display for PositionCapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PositionCapError::NonFinite { field } => {
                write!(f, "{field} must be a finite number")
            }
            PositionCapError::NonPositive { field, value } => {
                write!(f, "{field} must be positive, got {value}")
            }
            PositionCapError::Negative { field, value } => {
                write!(f, "{field} must not be negative, got {value}")
            }
            PositionCapError::EquityPercentOutOfRange { value } => {
                write!(f, "equity_percent must be in (0, 100], got {value}")
            }
            PositionCapError::QuantityBelowMinimum { quantity, minimum } => {
                write!(f, "quantity {quantity} is below the minimum {minimum}")
            }
            PositionCapError::NotionalBelowMinimum { notional, minimum } => {
                write!(f, "notional {notional} is below the minimum {minimum}")
            }
        }
    }
}

impl std::error::Error for PositionCapError {}

/// Which constraint determined the final cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CapBinding {
    /// The equity percent itself; no absolute cap was tighter.
    EquityPercent,
    /// `absolute_max_notional` was tighter than the equity percent.
    AbsoluteNotional,
    /// `absolute_max_quantity` was tighter than the equity percent.
    AbsoluteQuantity,
}

/// Outcome of checking a requested additional quantity against a cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CapVerdict {
    /// The request fits inside the remaining headroom.
    WithinCap,
    /// The request exactly consumes the remaining headroom (within
    /// floating point tolerance), including a zero request when no
    /// headroom remains.
    AtCap,
    /// The request exceeds the remaining headroom and must be reduced
    /// to the allowed quantity or rejected.
    ExceedsCap,
}

impl CapVerdict {
    /// Returns `true` when the request may proceed as asked.
    pub fn is_permitted(self) -> bool {
        matches!(self, CapVerdict::WithinCap | CapVerdict::AtCap)
    }
}

/// Inputs for [`position_cap`].
///
/// Build one with [`PositionCapRequest::new`] for the plain
/// equity-percent/price calculation, then layer on the optional fields
/// with the `with_*` methods or by setting them directly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionCapRequest {
    /// Account equity in quote currency. Must be positive.
    pub equity: f64,
    /// Percent of equity one position may use, in `(0, 100]`.
    /// For example `25.0` means a quarter of the account.
    pub equity_percent: f64,
    /// Current price per unit, in quote currency. Must be positive.
    pub price: f64,
    /// Quantity already held in this position, in base units. Only the
    /// headroom above this may still be added. Must not be negative;
    /// it may exceed the cap, in which case no headroom remains.
    pub existing_quantity: f64,
    /// Optional absolute cap on the total quantity, in base units.
    /// Only ever tightens the equity-percent cap.
    pub absolute_max_quantity: Option<f64>,
    /// Optional absolute cap on the total notional, in quote currency.
    /// Only ever tightens the equity-percent cap.
    pub absolute_max_notional: Option<f64>,
    /// Optional quantity step (lot size). The maximum quantity, and any
    /// allowed additional quantity, are rounded down to a whole
    /// multiple of this step.
    pub quantity_step: Option<f64>,
    /// Optional minimum acceptable quantity. The cap itself must reach
    /// it, and a positive addition must be allowed at least this much.
    pub min_quantity: Option<f64>,
    /// Optional minimum acceptable notional, with the same semantics
    /// as `min_quantity`.
    pub min_notional: Option<f64>,
}

impl PositionCapRequest {
    /// Creates a request with no existing position and no optional
    /// caps, step, or minimums.
    pub fn new(equity: f64, equity_percent: f64, price: f64) -> Self {
        Self {
            equity,
            equity_percent,
            price,
            existing_quantity: 0.0,
            absolute_max_quantity: None,
            absolute_max_notional: None,
            quantity_step: None,
            min_quantity: None,
            min_notional: None,
        }
    }

    /// Sets the quantity already held in this position.
    pub fn with_existing_quantity(mut self, existing_quantity: f64) -> Self {
        self.existing_quantity = existing_quantity;
        self
    }

    /// Sets an absolute cap on the total quantity.
    pub fn with_absolute_max_quantity(mut self, absolute_max_quantity: f64) -> Self {
        self.absolute_max_quantity = Some(absolute_max_quantity);
        self
    }

    /// Sets an absolute cap on the total notional.
    pub fn with_absolute_max_notional(mut self, absolute_max_notional: f64) -> Self {
        self.absolute_max_notional = Some(absolute_max_notional);
        self
    }

    /// Sets the quantity step quantities are rounded down to.
    pub fn with_quantity_step(mut self, quantity_step: f64) -> Self {
        self.quantity_step = Some(quantity_step);
        self
    }

    /// Sets the minimum acceptable quantity and notional.
    pub fn with_minimums(mut self, min_quantity: f64, min_notional: f64) -> Self {
        self.min_quantity = Some(min_quantity);
        self.min_notional = Some(min_notional);
        self
    }

    /// Checks every field for finiteness, sign, and range.
    pub fn validate(&self) -> Result<(), PositionCapError> {
        validate_positive("equity", self.equity)?;
        validate_equity_percent(self.equity_percent)?;
        validate_positive("price", self.price)?;
        validate_non_negative("existing_quantity", self.existing_quantity)?;
        validate_optional_positive("absolute_max_quantity", self.absolute_max_quantity)?;
        validate_optional_positive("absolute_max_notional", self.absolute_max_notional)?;
        validate_optional_positive("quantity_step", self.quantity_step)?;
        validate_optional_positive("min_quantity", self.min_quantity)?;
        validate_optional_positive("min_notional", self.min_notional)?;
        Ok(())
    }
}

/// A computed position cap: how much may be held in total, how much is
/// already held, and how much headroom remains.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionCap {
    /// Account equity the cap was computed from, in quote currency.
    pub equity: f64,
    /// Equity percent the cap was computed from, in `(0, 100]`.
    pub equity_percent: f64,
    /// Price the cap was computed at, in quote currency per unit.
    pub price: f64,
    /// Maximum total notional, in quote currency. After step rounding
    /// this equals `max_quantity * price` and never exceeds
    /// `equity * equity_percent / 100`.
    pub max_notional: f64,
    /// Maximum total quantity, in base units.
    pub max_quantity: f64,
    /// Quantity already held, in base units.
    pub existing_quantity: f64,
    /// Notional already held: `existing_quantity * price`.
    pub existing_notional: f64,
    /// Additional quantity that may still be added. Zero when the
    /// existing position meets or exceeds the cap.
    pub remaining_quantity: f64,
    /// Additional notional that may still be added:
    /// `remaining_quantity * price`.
    pub remaining_notional: f64,
    /// Existing notional as a percent of `max_notional`. Above `100.0`
    /// when the existing position already exceeds the cap.
    pub utilization_percent: f64,
    /// Remaining notional as a percent of equity.
    pub headroom_percent_of_equity: f64,
    /// Which constraint determined `max_quantity`/`max_notional`.
    pub binding: CapBinding,
    /// Quantity step carried over from the request, if any.
    pub quantity_step: Option<f64>,
    /// Minimum quantity carried over from the request, if any.
    pub min_quantity: Option<f64>,
    /// Minimum notional carried over from the request, if any.
    pub min_notional: Option<f64>,
}

impl PositionCap {
    /// Returns `true` when no additional quantity fits under the cap.
    pub fn is_exhausted(&self) -> bool {
        self.remaining_quantity <= 0.0
    }

    /// Fraction of the cap still available, in `[0.0, 1.0]`:
    /// `remaining_quantity / max_quantity`.
    pub fn remaining_fraction(&self) -> f64 {
        if self.max_quantity <= 0.0 {
            return 0.0;
        }
        (self.remaining_quantity / self.max_quantity).clamp(0.0, 1.0)
    }

    /// Checks a requested additional quantity against the remaining
    /// headroom, reporting the verdict, the quantity that would be
    /// allowed after clamping and step rounding, and the resulting
    /// position if that allowed quantity were added.
    ///
    /// A positive request whose allowed quantity falls below a
    /// configured minimum is an error rather than a verdict, so a
    /// dust-sized addition is never silently permitted.
    pub fn check_quantity(&self, requested_quantity: f64) -> Result<CapCheck, PositionCapError> {
        validate_non_negative("requested_quantity", requested_quantity)?;

        let tolerance = self.remaining_quantity.abs().max(1.0) * CAP_TOLERANCE_FRACTION;
        let verdict = if requested_quantity > self.remaining_quantity + tolerance {
            CapVerdict::ExceedsCap
        } else if (self.remaining_quantity - requested_quantity).abs() <= tolerance {
            CapVerdict::AtCap
        } else {
            CapVerdict::WithinCap
        };

        let mut allowed_quantity = requested_quantity.min(self.remaining_quantity);
        if let Some(step) = self.quantity_step {
            allowed_quantity = round_down_to_step(allowed_quantity, step)?;
        }

        let allowed_notional = ensure_finite("allowed_notional", allowed_quantity * self.price)?;
        if requested_quantity > 0.0 {
            if let Some(min_quantity) = self.min_quantity {
                if allowed_quantity < min_quantity {
                    return Err(PositionCapError::QuantityBelowMinimum {
                        quantity: allowed_quantity,
                        minimum: min_quantity,
                    });
                }
            }
            if let Some(min_notional) = self.min_notional {
                if allowed_notional < min_notional {
                    return Err(PositionCapError::NotionalBelowMinimum {
                        notional: allowed_notional,
                        minimum: min_notional,
                    });
                }
            }
        }

        let excess_quantity = if verdict == CapVerdict::ExceedsCap {
            requested_quantity - self.remaining_quantity
        } else {
            0.0
        };
        let resulting_quantity = self.existing_quantity + allowed_quantity;
        let resulting_notional =
            ensure_finite("resulting_notional", resulting_quantity * self.price)?;
        let resulting_equity_percent = ensure_finite(
            "resulting_equity_percent",
            resulting_notional / self.equity * 100.0,
        )?;
        let utilization_percent = ensure_finite(
            "utilization_percent",
            resulting_notional / self.max_notional * 100.0,
        )?;

        Ok(CapCheck {
            requested_quantity,
            requested_notional: ensure_finite(
                "requested_notional",
                requested_quantity * self.price,
            )?,
            allowed_quantity,
            allowed_notional,
            verdict,
            excess_quantity,
            excess_notional: ensure_finite("excess_notional", excess_quantity * self.price)?,
            resulting_quantity,
            resulting_notional,
            resulting_equity_percent,
            utilization_percent,
        })
    }

    /// Clamps a requested additional quantity down to what the cap
    /// allows (remaining headroom, then step rounding). The result is
    /// never larger than the request.
    pub fn clamp_quantity(&self, requested_quantity: f64) -> Result<f64, PositionCapError> {
        Ok(self.check_quantity(requested_quantity)?.allowed_quantity)
    }

    /// Returns `true` when the requested additional quantity fits
    /// under the cap as asked and clears any configured minimums.
    pub fn allows_quantity(&self, requested_quantity: f64) -> Result<bool, PositionCapError> {
        match self.check_quantity(requested_quantity) {
            Ok(check) => Ok(check.verdict.is_permitted()),
            Err(PositionCapError::QuantityBelowMinimum { .. })
            | Err(PositionCapError::NotionalBelowMinimum { .. }) => Ok(false),
            Err(error) => Err(error),
        }
    }
}

/// Result of checking one requested addition against a [`PositionCap`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CapCheck {
    /// Additional quantity that was requested, in base units.
    pub requested_quantity: f64,
    /// Notional of the request: `requested_quantity * price`.
    pub requested_notional: f64,
    /// Additional quantity the cap allows, after clamping to the
    /// remaining headroom and rounding down to the quantity step.
    pub allowed_quantity: f64,
    /// Notional of the allowed quantity: `allowed_quantity * price`.
    pub allowed_notional: f64,
    /// Whether the request fits, exactly fills, or exceeds the cap.
    pub verdict: CapVerdict,
    /// Quantity by which the request exceeds the headroom; zero when
    /// the request is permitted.
    pub excess_quantity: f64,
    /// Notional of the excess: `excess_quantity * price`.
    pub excess_notional: f64,
    /// Total quantity if the allowed quantity were added:
    /// `existing_quantity + allowed_quantity`.
    pub resulting_quantity: f64,
    /// Total notional if the allowed quantity were added.
    pub resulting_notional: f64,
    /// Resulting notional as a percent of equity. Never exceeds the
    /// configured equity percent by more than float noise, unless the
    /// existing position already did.
    pub resulting_equity_percent: f64,
    /// Resulting notional as a percent of the cap's `max_notional`.
    pub utilization_percent: f64,
}

/// Validates that `value` is finite and strictly positive.
pub fn validate_positive(field: &'static str, value: f64) -> Result<(), PositionCapError> {
    if !value.is_finite() {
        return Err(PositionCapError::NonFinite { field });
    }
    if value <= 0.0 {
        return Err(PositionCapError::NonPositive { field, value });
    }
    Ok(())
}

/// Validates that `value` is finite and zero or positive.
pub fn validate_non_negative(field: &'static str, value: f64) -> Result<(), PositionCapError> {
    if !value.is_finite() {
        return Err(PositionCapError::NonFinite { field });
    }
    if value < 0.0 {
        return Err(PositionCapError::Negative { field, value });
    }
    Ok(())
}

/// Validates an optional field: `None` always passes, `Some` must be
/// finite and strictly positive.
pub fn validate_optional_positive(
    field: &'static str,
    value: Option<f64>,
) -> Result<(), PositionCapError> {
    match value {
        Some(inner) => validate_positive(field, inner),
        None => Ok(()),
    }
}

/// Validates an equity percent, which must lie in `(0, 100]`.
pub fn validate_equity_percent(equity_percent: f64) -> Result<(), PositionCapError> {
    if !equity_percent.is_finite() {
        return Err(PositionCapError::NonFinite {
            field: "equity_percent",
        });
    }
    if equity_percent <= 0.0 || equity_percent > MAX_EQUITY_PERCENT {
        return Err(PositionCapError::EquityPercentOutOfRange {
            value: equity_percent,
        });
    }
    Ok(())
}

/// Returns `value` when finite, otherwise a [`PositionCapError::NonFinite`]
/// naming `field`. Guards every computed quantity against overflow.
pub fn ensure_finite(field: &'static str, value: f64) -> Result<f64, PositionCapError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(PositionCapError::NonFinite { field })
    }
}

/// Notional budget for one position: `equity * equity_percent / 100`.
pub fn max_notional_from_equity(equity: f64, equity_percent: f64) -> Result<f64, PositionCapError> {
    validate_positive("equity", equity)?;
    validate_equity_percent(equity_percent)?;
    ensure_finite("max_notional", equity * equity_percent / 100.0)
}

/// Quantity a notional buys at `price`: `notional / price`.
pub fn quantity_for_notional(notional: f64, price: f64) -> Result<f64, PositionCapError> {
    validate_non_negative("notional", notional)?;
    validate_positive("price", price)?;
    ensure_finite("quantity", notional / price)
}

/// Notional value of a quantity at `price`: `quantity * price`.
pub fn notional_for_quantity(quantity: f64, price: f64) -> Result<f64, PositionCapError> {
    validate_non_negative("quantity", quantity)?;
    validate_positive("price", price)?;
    ensure_finite("notional", quantity * price)
}

/// Maximum quantity for one position, straight from equity, equity
/// percent, and price, with no absolute caps or step rounding.
pub fn max_quantity_from_equity(
    equity: f64,
    equity_percent: f64,
    price: f64,
) -> Result<f64, PositionCapError> {
    let max_notional = max_notional_from_equity(equity, equity_percent)?;
    quantity_for_notional(max_notional, price)
}

/// A notional expressed as a percent of equity:
/// `notional / equity * 100`.
pub fn equity_percent_for_notional(equity: f64, notional: f64) -> Result<f64, PositionCapError> {
    validate_positive("equity", equity)?;
    validate_non_negative("notional", notional)?;
    ensure_finite("equity_percent", notional / equity * 100.0)
}

/// A quantity at `price` expressed as a percent of equity.
pub fn equity_percent_for_quantity(
    equity: f64,
    price: f64,
    quantity: f64,
) -> Result<f64, PositionCapError> {
    let notional = notional_for_quantity(quantity, price)?;
    equity_percent_for_notional(equity, notional)
}

/// Rounds `quantity` down to a whole multiple of `step` (a lot size).
///
/// Rounding is always down so the cap is never exceeded. A tiny epsilon
/// guards against values like `2.9999999998` steps, produced by floating
/// point division, losing a whole step. Zero rounds to zero.
pub fn round_down_to_step(quantity: f64, step: f64) -> Result<f64, PositionCapError> {
    validate_non_negative("quantity", quantity)?;
    validate_positive("quantity_step", step)?;
    let steps = (quantity / step + 1e-9).floor();
    ensure_finite("quantity", steps * step)
}

/// Computes the full [`PositionCap`] for a request: equity-percent
/// budget first, then absolute caps, then step rounding, then minimum
/// checks against the cap itself, and finally headroom above the
/// existing position.
pub fn position_cap(request: &PositionCapRequest) -> Result<PositionCap, PositionCapError> {
    request.validate()?;

    let mut binding = CapBinding::EquityPercent;
    let mut max_notional = max_notional_from_equity(request.equity, request.equity_percent)?;
    if let Some(absolute_max_notional) = request.absolute_max_notional {
        if absolute_max_notional < max_notional {
            max_notional = absolute_max_notional;
            binding = CapBinding::AbsoluteNotional;
        }
    }

    let mut max_quantity = quantity_for_notional(max_notional, request.price)?;
    if let Some(absolute_max_quantity) = request.absolute_max_quantity {
        if absolute_max_quantity < max_quantity {
            max_quantity = absolute_max_quantity;
            binding = CapBinding::AbsoluteQuantity;
        }
    }

    if let Some(step) = request.quantity_step {
        max_quantity = round_down_to_step(max_quantity, step)?;
    }
    // Recompute so quantity and notional always agree at this price,
    // and step rounding can only have shrunk the budget.
    max_notional = notional_for_quantity(max_quantity, request.price)?;

    if max_quantity <= 0.0 {
        let minimum = request
            .min_quantity
            .unwrap_or_else(|| request.quantity_step.unwrap_or(0.0));
        return Err(PositionCapError::QuantityBelowMinimum {
            quantity: max_quantity,
            minimum,
        });
    }
    if let Some(min_quantity) = request.min_quantity {
        if max_quantity < min_quantity {
            return Err(PositionCapError::QuantityBelowMinimum {
                quantity: max_quantity,
                minimum: min_quantity,
            });
        }
    }
    if max_notional <= 0.0 {
        let minimum = request.min_notional.unwrap_or(0.0);
        return Err(PositionCapError::NotionalBelowMinimum {
            notional: max_notional,
            minimum,
        });
    }
    if let Some(min_notional) = request.min_notional {
        if max_notional < min_notional {
            return Err(PositionCapError::NotionalBelowMinimum {
                notional: max_notional,
                minimum: min_notional,
            });
        }
    }

    let existing_notional = notional_for_quantity(request.existing_quantity, request.price)?;
    let remaining_quantity = (max_quantity - request.existing_quantity).max(0.0);
    let remaining_notional = notional_for_quantity(remaining_quantity, request.price)?;
    let utilization_percent = ensure_finite(
        "utilization_percent",
        existing_notional / max_notional * 100.0,
    )?;
    let headroom_percent_of_equity = ensure_finite(
        "headroom_percent_of_equity",
        remaining_notional / request.equity * 100.0,
    )?;

    Ok(PositionCap {
        equity: request.equity,
        equity_percent: request.equity_percent,
        price: request.price,
        max_notional,
        max_quantity,
        existing_quantity: request.existing_quantity,
        existing_notional,
        remaining_quantity,
        remaining_notional,
        utilization_percent,
        headroom_percent_of_equity,
        binding,
        quantity_step: request.quantity_step,
        min_quantity: request.min_quantity,
        min_notional: request.min_notional,
    })
}

/// Convenience wrapper for the plain calculation with no existing
/// position and no optional caps, step, or minimums.
pub fn position_cap_simple(
    equity: f64,
    equity_percent: f64,
    price: f64,
) -> Result<PositionCap, PositionCapError> {
    position_cap(&PositionCapRequest::new(equity, equity_percent, price))
}

/// Computes the cap for `request` and checks a requested additional
/// quantity against it in one call.
pub fn check_against_cap(
    request: &PositionCapRequest,
    requested_quantity: f64,
) -> Result<CapCheck, PositionCapError> {
    position_cap(request)?.check_quantity(requested_quantity)
}

/// Computes the cap for `request` and clamps a requested additional
/// quantity down to what it allows, in one call.
pub fn clamp_to_cap(
    request: &PositionCapRequest,
    requested_quantity: f64,
) -> Result<f64, PositionCapError> {
    position_cap(request)?.clamp_quantity(requested_quantity)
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
    fn cap_is_equity_percent_of_equity_divided_by_price() {
        // 25% of 10_000 is a 2_500 notional budget; at price 50 that is
        // a maximum of 50 units, all of it still available.
        let cap = position_cap_simple(10_000.0, 25.0, 50.0).expect("valid cap");
        assert_close(cap.max_notional, 2_500.0);
        assert_close(cap.max_quantity, 50.0);
        assert_close(cap.existing_quantity, 0.0);
        assert_close(cap.remaining_quantity, 50.0);
        assert_close(cap.remaining_notional, 2_500.0);
        assert_close(cap.utilization_percent, 0.0);
        assert_close(cap.headroom_percent_of_equity, 25.0);
        assert_close(cap.remaining_fraction(), 1.0);
        assert!(!cap.is_exhausted());
        assert_eq!(cap.binding, CapBinding::EquityPercent);
    }

    #[test]
    fn helpers_agree_with_the_full_calculation() {
        assert_close(
            max_notional_from_equity(10_000.0, 25.0).expect("notional"),
            2_500.0,
        );
        assert_close(
            max_quantity_from_equity(10_000.0, 25.0, 50.0).expect("quantity"),
            50.0,
        );
        assert_close(
            quantity_for_notional(2_500.0, 50.0).expect("quantity"),
            50.0,
        );
        assert_close(
            notional_for_quantity(50.0, 50.0).expect("notional"),
            2_500.0,
        );
        assert_close(
            equity_percent_for_notional(10_000.0, 2_500.0).expect("percent"),
            25.0,
        );
        assert_close(
            equity_percent_for_quantity(10_000.0, 50.0, 50.0).expect("percent"),
            25.0,
        );
        assert_close(round_down_to_step(3.37, 0.25).expect("rounded"), 3.25);
        assert_close(round_down_to_step(0.0, 0.25).expect("zero"), 0.0);
    }

    #[test]
    fn existing_position_consumes_headroom() {
        let request = PositionCapRequest::new(10_000.0, 25.0, 50.0).with_existing_quantity(30.0);
        let cap = position_cap(&request).expect("cap with existing position");
        assert_close(cap.existing_notional, 1_500.0);
        assert_close(cap.remaining_quantity, 20.0);
        assert_close(cap.remaining_notional, 1_000.0);
        assert_close(cap.utilization_percent, 60.0);
        assert_close(cap.headroom_percent_of_equity, 10.0);
        assert_close(cap.remaining_fraction(), 0.4);

        let within = cap.check_quantity(10.0).expect("within-cap check");
        assert_eq!(within.verdict, CapVerdict::WithinCap);
        assert!(within.verdict.is_permitted());
        assert_close(within.allowed_quantity, 10.0);
        assert_close(within.excess_quantity, 0.0);
        assert_close(within.resulting_quantity, 40.0);
        assert_close(within.resulting_notional, 2_000.0);
        assert_close(within.resulting_equity_percent, 20.0);
        assert_close(within.utilization_percent, 80.0);

        let at_cap = cap.check_quantity(20.0).expect("at-cap check");
        assert_eq!(at_cap.verdict, CapVerdict::AtCap);
        assert_close(at_cap.resulting_equity_percent, 25.0);

        let over = check_against_cap(&request, 25.0).expect("over-cap check");
        assert_eq!(over.verdict, CapVerdict::ExceedsCap);
        assert!(!over.verdict.is_permitted());
        assert_close(over.allowed_quantity, 20.0);
        assert_close(over.allowed_notional, 1_000.0);
        assert_close(over.excess_quantity, 5.0);
        assert_close(over.excess_notional, 250.0);
        assert_close(clamp_to_cap(&request, 25.0).expect("clamped"), 20.0);
        assert!(cap.allows_quantity(20.0).expect("allows at cap"));
        assert!(!cap.allows_quantity(25.0).expect("rejects over cap"));
    }

    #[test]
    fn existing_position_over_cap_leaves_no_headroom() {
        let request = PositionCapRequest::new(10_000.0, 25.0, 50.0).with_existing_quantity(60.0);
        let cap = position_cap(&request).expect("over-cap existing position");
        assert_close(cap.remaining_quantity, 0.0);
        assert_close(cap.remaining_notional, 0.0);
        assert_close(cap.utilization_percent, 120.0);
        assert_close(cap.remaining_fraction(), 0.0);
        assert!(cap.is_exhausted());

        let over = cap.check_quantity(1.0).expect("over-cap check");
        assert_eq!(over.verdict, CapVerdict::ExceedsCap);
        assert_close(over.allowed_quantity, 0.0);
        assert_close(over.excess_quantity, 1.0);

        let zero = cap.check_quantity(0.0).expect("zero check");
        assert_eq!(zero.verdict, CapVerdict::AtCap);
        assert_close(zero.allowed_quantity, 0.0);
    }

    #[test]
    fn absolute_caps_only_tighten_the_equity_percent_cap() {
        let request =
            PositionCapRequest::new(10_000.0, 25.0, 50.0).with_absolute_max_notional(1_000.0);
        let by_notional = position_cap(&request).expect("notional-capped");
        assert_close(by_notional.max_notional, 1_000.0);
        assert_close(by_notional.max_quantity, 20.0);
        assert_eq!(by_notional.binding, CapBinding::AbsoluteNotional);

        let request =
            PositionCapRequest::new(10_000.0, 25.0, 50.0).with_absolute_max_quantity(10.0);
        let by_quantity = position_cap(&request).expect("quantity-capped");
        assert_close(by_quantity.max_quantity, 10.0);
        assert_close(by_quantity.max_notional, 500.0);
        assert_eq!(by_quantity.binding, CapBinding::AbsoluteQuantity);

        // Looser absolute caps change nothing.
        let request = PositionCapRequest::new(10_000.0, 25.0, 50.0)
            .with_absolute_max_notional(9_000.0)
            .with_absolute_max_quantity(90.0);
        let loose = position_cap(&request).expect("loose absolute caps");
        assert_close(loose.max_quantity, 50.0);
        assert_eq!(loose.binding, CapBinding::EquityPercent);
    }

    #[test]
    fn quantity_step_rounds_the_cap_and_additions_down() {
        // 10% of 1_000 is 100 notional; at price 30 that is 3.333...
        // units, rounded down to 3.0 by a 0.5 step.
        let request = PositionCapRequest::new(1_000.0, 10.0, 30.0).with_quantity_step(0.5);
        let cap = position_cap(&request).expect("step-rounded cap");
        assert_close(cap.max_quantity, 3.0);
        assert_close(cap.max_notional, 90.0);
        assert!(cap.max_notional < 100.0);

        let check = cap.check_quantity(2.7).expect("step-rounded check");
        assert_eq!(check.verdict, CapVerdict::WithinCap);
        assert_close(check.allowed_quantity, 2.5);
        assert_close(cap.clamp_quantity(99.0).expect("clamped"), 3.0);
    }

    #[test]
    fn full_equity_and_high_price_caps() {
        let full = position_cap_simple(10_000.0, 100.0, 50.0).expect("full equity");
        assert_close(full.max_notional, 10_000.0);
        assert_close(full.max_quantity, 200.0);

        // 20% of 10_000 is 2_000 notional; at a 50_000 price that is a
        // fractional maximum quantity of 0.04 units.
        let pricey = position_cap_simple(10_000.0, 20.0, 50_000.0).expect("high price");
        assert_close(pricey.max_notional, 2_000.0);
        assert_close(pricey.max_quantity, 0.04);
        assert_close(pricey.headroom_percent_of_equity, 20.0);
    }

    #[test]
    fn minimums_reject_caps_and_additions_that_are_too_small() {
        // The 2_500 cap itself is below a 3_000 minimum notional.
        let request = PositionCapRequest::new(10_000.0, 25.0, 50.0).with_minimums(1.0, 3_000.0);
        assert!(matches!(
            position_cap(&request),
            Err(PositionCapError::NotionalBelowMinimum { .. })
        ));

        // Cap reaches the minimum, but only 5 units of headroom remain
        // against a 10-unit minimum addition.
        let request = PositionCapRequest::new(10_000.0, 25.0, 50.0)
            .with_existing_quantity(45.0)
            .with_minimums(10.0, 100.0);
        let cap = position_cap(&request).expect("cap reaching minimums");
        assert!(matches!(
            cap.check_quantity(5.0),
            Err(PositionCapError::QuantityBelowMinimum { .. })
        ));
        assert!(!cap.allows_quantity(5.0).expect("below-minimum addition"));
        // A zero addition is not a trade and stays permitted.
        assert!(cap.allows_quantity(0.0).expect("zero addition"));
    }

    #[test]
    fn invalid_inputs_are_errors_not_panics() {
        assert!(matches!(
            position_cap_simple(0.0, 25.0, 50.0),
            Err(PositionCapError::NonPositive {
                field: "equity",
                ..
            })
        ));
        assert!(matches!(
            position_cap_simple(10_000.0, 0.0, 50.0),
            Err(PositionCapError::EquityPercentOutOfRange { .. })
        ));
        assert!(matches!(
            position_cap_simple(10_000.0, 100.1, 50.0),
            Err(PositionCapError::EquityPercentOutOfRange { .. })
        ));
        assert!(matches!(
            position_cap_simple(10_000.0, 25.0, -50.0),
            Err(PositionCapError::NonPositive { field: "price", .. })
        ));
        assert!(matches!(
            position_cap_simple(f64::NAN, 25.0, 50.0),
            Err(PositionCapError::NonFinite { field: "equity" })
        ));
        assert!(matches!(
            position_cap_simple(10_000.0, 25.0, f64::INFINITY),
            Err(PositionCapError::NonFinite { field: "price" })
        ));

        let request = PositionCapRequest::new(10_000.0, 25.0, 50.0).with_existing_quantity(-1.0);
        assert!(matches!(
            position_cap(&request),
            Err(PositionCapError::Negative {
                field: "existing_quantity",
                ..
            })
        ));

        let request = PositionCapRequest::new(10_000.0, 25.0, 50.0).with_quantity_step(0.0);
        assert!(matches!(
            position_cap(&request),
            Err(PositionCapError::NonPositive {
                field: "quantity_step",
                ..
            })
        ));

        let cap = position_cap_simple(10_000.0, 25.0, 50.0).expect("valid cap");
        assert!(matches!(
            cap.check_quantity(-1.0),
            Err(PositionCapError::Negative {
                field: "requested_quantity",
                ..
            })
        ));

        let message = PositionCapError::EquityPercentOutOfRange { value: 101.0 }.to_string();
        assert!(message.contains("equity_percent"));
    }
}
