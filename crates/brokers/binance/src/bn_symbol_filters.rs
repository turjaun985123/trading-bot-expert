//! Binance Spot symbol filter types: price, quantity, and notional checks.
//!
//! Binance publishes per-symbol trading rules (filters) in its exchange-info
//! response. An order that violates a filter is rejected by the exchange, so
//! a client should validate locally before submitting. This module models
//! the three filter families that gate ordinary spot orders:
//!
//! * `PRICE_FILTER` — minimum/maximum price and the tick size (the price
//!   must be a whole multiple of the tick size).
//! * `LOT_SIZE` / `MARKET_LOT_SIZE` — minimum/maximum quantity and the step
//!   size (the quantity must be a whole multiple of the step size). The
//!   market variant applies to market orders when present.
//! * `NOTIONAL` (formerly `MIN_NOTIONAL`) — minimum/maximum order value,
//!   where notional is `price * quantity`.
//!
//! Binance encodes a disabled bound as `0`. Accordingly, a zero minimum,
//! maximum, tick, or step disables that particular check here. All values
//! are plain `f64`; comparisons use a small epsilon so that values produced
//! by decimal arithmetic (for example `0.1 + 0.2`) are not spuriously
//! rejected. This module is pure data plus validation: it performs no
//! network calls and holds no credentials.

use std::fmt;

/// Relative tolerance used when deciding whether a value sits on a tick or
/// step boundary, and when comparing against filter bounds.
pub const EPSILON: f64 = 1e-9;

/// Why an order candidate failed symbol-filter validation.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterError {
    /// A filter definition itself is inconsistent (for example a negative
    /// bound, a non-finite value, or a minimum above the maximum).
    InvalidFilter {
        /// Name of the offending filter, such as `"PRICE_FILTER"`.
        filter: &'static str,
        /// Human-readable explanation of the inconsistency.
        reason: String,
    },
    /// The candidate value (price or quantity) is not a usable number.
    InvalidValue {
        /// Which value was rejected: `"price"` or `"quantity"`.
        field: &'static str,
        /// The rejected value.
        value: f64,
    },
    /// Price is below the `PRICE_FILTER` minimum.
    PriceBelowMin {
        /// Candidate price.
        price: f64,
        /// Filter minimum price.
        min_price: f64,
    },
    /// Price is above the `PRICE_FILTER` maximum.
    PriceAboveMax {
        /// Candidate price.
        price: f64,
        /// Filter maximum price.
        max_price: f64,
    },
    /// Price is not a whole multiple of the tick size.
    PriceNotOnTick {
        /// Candidate price.
        price: f64,
        /// Filter tick size.
        tick_size: f64,
    },
    /// Quantity is below the lot-size minimum.
    QtyBelowMin {
        /// Candidate quantity.
        qty: f64,
        /// Filter minimum quantity.
        min_qty: f64,
    },
    /// Quantity is above the lot-size maximum.
    QtyAboveMax {
        /// Candidate quantity.
        qty: f64,
        /// Filter maximum quantity.
        max_qty: f64,
    },
    /// Quantity is not a whole multiple of the step size.
    QtyNotOnStep {
        /// Candidate quantity.
        qty: f64,
        /// Filter step size.
        step_size: f64,
    },
    /// `price * quantity` is below the minimum notional.
    NotionalBelowMin {
        /// Computed notional value.
        notional: f64,
        /// Filter minimum notional.
        min_notional: f64,
    },
    /// `price * quantity` is above the maximum notional.
    NotionalAboveMax {
        /// Computed notional value.
        notional: f64,
        /// Filter maximum notional.
        max_notional: f64,
    },
}

impl fmt::Display for FilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FilterError::InvalidFilter { filter, reason } => {
                write!(f, "invalid {filter} filter: {reason}")
            }
            FilterError::InvalidValue { field, value } => {
                write!(f, "invalid {field} value: {value}")
            }
            FilterError::PriceBelowMin { price, min_price } => {
                write!(f, "price {price} is below minimum {min_price}")
            }
            FilterError::PriceAboveMax { price, max_price } => {
                write!(f, "price {price} is above maximum {max_price}")
            }
            FilterError::PriceNotOnTick { price, tick_size } => {
                write!(f, "price {price} is not a multiple of tick {tick_size}")
            }
            FilterError::QtyBelowMin { qty, min_qty } => {
                write!(f, "quantity {qty} is below minimum {min_qty}")
            }
            FilterError::QtyAboveMax { qty, max_qty } => {
                write!(f, "quantity {qty} is above maximum {max_qty}")
            }
            FilterError::QtyNotOnStep { qty, step_size } => {
                write!(f, "quantity {qty} is not a multiple of step {step_size}")
            }
            FilterError::NotionalBelowMin {
                notional,
                min_notional,
            } => write!(f, "notional {notional} is below minimum {min_notional}"),
            FilterError::NotionalAboveMax {
                notional,
                max_notional,
            } => write!(f, "notional {notional} is above maximum {max_notional}"),
        }
    }
}

impl std::error::Error for FilterError {}

/// Returns `true` when `value` is a whole multiple of `step`.
///
/// A non-positive or non-finite `step` disables the check and returns
/// `true`, matching Binance's convention that `0` means "no constraint".
/// Non-finite values are never considered multiples.
pub fn is_multiple_of(value: f64, step: f64) -> bool {
    if !step.is_finite() || step <= 0.0 {
        return true;
    }
    if !value.is_finite() {
        return false;
    }
    let ratio = value / step;
    if !ratio.is_finite() {
        return false;
    }
    let tolerance = EPSILON * ratio.abs().max(1.0);
    (ratio - ratio.round()).abs() <= tolerance
}

/// Rounds `value` down to the nearest whole multiple of `step`.
///
/// Returns `value` unchanged when `step` is non-positive/non-finite or when
/// `value` is not finite. The result may be `0.0` when `value < step`.
pub fn quantize_down(value: f64, step: f64) -> f64 {
    if !value.is_finite() || !step.is_finite() || step <= 0.0 {
        return value;
    }
    let units = (value / step + EPSILON).floor();
    units * step
}

/// Rounds `value` up to the nearest whole multiple of `step`.
///
/// Returns `value` unchanged when `step` is non-positive/non-finite or when
/// `value` is not finite.
pub fn quantize_up(value: f64, step: f64) -> f64 {
    if !value.is_finite() || !step.is_finite() || step <= 0.0 {
        return value;
    }
    let units = (value / step - EPSILON).ceil();
    units * step
}

/// Rounds `value` to the nearest whole multiple of `step` (half rounds up).
///
/// Returns `value` unchanged when `step` is non-positive/non-finite or when
/// `value` is not finite.
pub fn quantize_nearest(value: f64, step: f64) -> f64 {
    if !value.is_finite() || !step.is_finite() || step <= 0.0 {
        return value;
    }
    (value / step).round() * step
}

/// Number of decimal places implied by a tick/step size.
///
/// For example `0.01` yields `2` and `1.0` yields `0`. Returns `0` for a
/// non-positive or non-finite step. The result is capped at `18`, beyond
/// which `f64` cannot represent decimal places meaningfully.
pub fn decimal_places(step: f64) -> u32 {
    if !step.is_finite() || step <= 0.0 || step >= 1.0 {
        return 0;
    }
    let mut places = 0_u32;
    let mut scaled = step;
    while places < 18 && (scaled - scaled.round()).abs() > EPSILON {
        scaled *= 10.0;
        places += 1;
    }
    places
}

fn check_bound(filter: &'static str, name: &str, value: f64) -> Result<(), FilterError> {
    if !value.is_finite() || value < 0.0 {
        return Err(FilterError::InvalidFilter {
            filter,
            reason: format!("{name} must be finite and non-negative, got {value}"),
        });
    }
    Ok(())
}

fn check_range(filter: &'static str, min: f64, max: f64) -> Result<(), FilterError> {
    if min > 0.0 && max > 0.0 && min > max {
        return Err(FilterError::InvalidFilter {
            filter,
            reason: format!("minimum {min} exceeds maximum {max}"),
        });
    }
    Ok(())
}

/// Binance `PRICE_FILTER`: allowed price range and tick size.
///
/// Any field set to `0.0` disables that check.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceFilter {
    /// Minimum allowed price; `0.0` disables the lower bound.
    pub min_price: f64,
    /// Maximum allowed price; `0.0` disables the upper bound.
    pub max_price: f64,
    /// Price must be a multiple of this; `0.0` disables the tick check.
    pub tick_size: f64,
}

impl PriceFilter {
    /// Creates a price filter, rejecting negative/non-finite fields and a
    /// minimum above a (non-zero) maximum.
    pub fn new(min_price: f64, max_price: f64, tick_size: f64) -> Result<Self, FilterError> {
        check_bound("PRICE_FILTER", "min_price", min_price)?;
        check_bound("PRICE_FILTER", "max_price", max_price)?;
        check_bound("PRICE_FILTER", "tick_size", tick_size)?;
        check_range("PRICE_FILTER", min_price, max_price)?;
        Ok(Self {
            min_price,
            max_price,
            tick_size,
        })
    }

    /// A filter that imposes no price constraints.
    pub fn unrestricted() -> Self {
        Self {
            min_price: 0.0,
            max_price: 0.0,
            tick_size: 0.0,
        }
    }

    /// Validates a candidate price against range and tick size.
    pub fn check(&self, price: f64) -> Result<(), FilterError> {
        if !price.is_finite() || price <= 0.0 {
            return Err(FilterError::InvalidValue {
                field: "price",
                value: price,
            });
        }
        if self.min_price > 0.0 && price < self.min_price - EPSILON {
            return Err(FilterError::PriceBelowMin {
                price,
                min_price: self.min_price,
            });
        }
        if self.max_price > 0.0 && price > self.max_price + EPSILON {
            return Err(FilterError::PriceAboveMax {
                price,
                max_price: self.max_price,
            });
        }
        if !is_multiple_of(price, self.tick_size) {
            return Err(FilterError::PriceNotOnTick {
                price,
                tick_size: self.tick_size,
            });
        }
        Ok(())
    }

    /// Returns `true` when [`PriceFilter::check`] would succeed.
    pub fn is_valid(&self, price: f64) -> bool {
        self.check(price).is_ok()
    }

    /// Rounds a price down onto the tick grid (useful for buy limits).
    pub fn quantize_down(&self, price: f64) -> f64 {
        quantize_down(price, self.tick_size)
    }

    /// Rounds a price up onto the tick grid (useful for sell limits).
    pub fn quantize_up(&self, price: f64) -> f64 {
        quantize_up(price, self.tick_size)
    }

    /// Decimal places implied by the tick size.
    pub fn tick_decimals(&self) -> u32 {
        decimal_places(self.tick_size)
    }
}

impl Default for PriceFilter {
    fn default() -> Self {
        Self::unrestricted()
    }
}

/// Binance `LOT_SIZE` / `MARKET_LOT_SIZE`: quantity range and step size.
///
/// Any field set to `0.0` disables that check.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LotSizeFilter {
    /// Minimum allowed quantity; `0.0` disables the lower bound.
    pub min_qty: f64,
    /// Maximum allowed quantity; `0.0` disables the upper bound.
    pub max_qty: f64,
    /// Quantity must be a multiple of this; `0.0` disables the step check.
    pub step_size: f64,
}

impl LotSizeFilter {
    /// Creates a lot-size filter, rejecting negative/non-finite fields and
    /// a minimum above a (non-zero) maximum.
    pub fn new(min_qty: f64, max_qty: f64, step_size: f64) -> Result<Self, FilterError> {
        check_bound("LOT_SIZE", "min_qty", min_qty)?;
        check_bound("LOT_SIZE", "max_qty", max_qty)?;
        check_bound("LOT_SIZE", "step_size", step_size)?;
        check_range("LOT_SIZE", min_qty, max_qty)?;
        Ok(Self {
            min_qty,
            max_qty,
            step_size,
        })
    }

    /// A filter that imposes no quantity constraints.
    pub fn unrestricted() -> Self {
        Self {
            min_qty: 0.0,
            max_qty: 0.0,
            step_size: 0.0,
        }
    }

    /// Validates a candidate quantity against range and step size.
    pub fn check(&self, qty: f64) -> Result<(), FilterError> {
        if !qty.is_finite() || qty <= 0.0 {
            return Err(FilterError::InvalidValue {
                field: "quantity",
                value: qty,
            });
        }
        if self.min_qty > 0.0 && qty < self.min_qty - EPSILON {
            return Err(FilterError::QtyBelowMin {
                qty,
                min_qty: self.min_qty,
            });
        }
        if self.max_qty > 0.0 && qty > self.max_qty + EPSILON {
            return Err(FilterError::QtyAboveMax {
                qty,
                max_qty: self.max_qty,
            });
        }
        if !is_multiple_of(qty, self.step_size) {
            return Err(FilterError::QtyNotOnStep {
                qty,
                step_size: self.step_size,
            });
        }
        Ok(())
    }

    /// Returns `true` when [`LotSizeFilter::check`] would succeed.
    pub fn is_valid(&self, qty: f64) -> bool {
        self.check(qty).is_ok()
    }

    /// Rounds a quantity down onto the step grid, so a computed size never
    /// exceeds the intended amount.
    pub fn quantize_down(&self, qty: f64) -> f64 {
        quantize_down(qty, self.step_size)
    }

    /// Rounds a quantity up onto the step grid.
    pub fn quantize_up(&self, qty: f64) -> f64 {
        quantize_up(qty, self.step_size)
    }

    /// Largest valid quantity not exceeding `qty`, clamped to `max_qty`
    /// when a maximum is set. Returns `0.0` when nothing valid fits (for
    /// example `qty` below one step or below `min_qty`).
    pub fn clamp_down(&self, qty: f64) -> f64 {
        if !qty.is_finite() || qty <= 0.0 {
            return 0.0;
        }
        let mut capped = qty;
        if self.max_qty > 0.0 && capped > self.max_qty {
            capped = self.max_qty;
        }
        let quantized = self.quantize_down(capped);
        if quantized <= 0.0 {
            return 0.0;
        }
        if self.min_qty > 0.0 && quantized < self.min_qty - EPSILON {
            return 0.0;
        }
        quantized
    }

    /// Decimal places implied by the step size.
    pub fn step_decimals(&self) -> u32 {
        decimal_places(self.step_size)
    }
}

impl Default for LotSizeFilter {
    fn default() -> Self {
        Self::unrestricted()
    }
}

/// Binance `NOTIONAL` filter: allowed order value (`price * quantity`).
///
/// A `min_notional` or `max_notional` of `0.0` disables that bound. The
/// `apply_*_to_market` flags mirror Binance's fields of the same name: when
/// `false`, that bound is skipped for market orders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NotionalFilter {
    /// Minimum allowed notional; `0.0` disables the lower bound.
    pub min_notional: f64,
    /// Maximum allowed notional; `0.0` disables the upper bound.
    pub max_notional: f64,
    /// Whether the minimum also applies to market orders.
    pub apply_min_to_market: bool,
    /// Whether the maximum also applies to market orders.
    pub apply_max_to_market: bool,
}

impl NotionalFilter {
    /// Creates a notional filter, rejecting negative/non-finite bounds and
    /// a minimum above a (non-zero) maximum.
    pub fn new(
        min_notional: f64,
        max_notional: f64,
        apply_min_to_market: bool,
        apply_max_to_market: bool,
    ) -> Result<Self, FilterError> {
        check_bound("NOTIONAL", "min_notional", min_notional)?;
        check_bound("NOTIONAL", "max_notional", max_notional)?;
        check_range("NOTIONAL", min_notional, max_notional)?;
        Ok(Self {
            min_notional,
            max_notional,
            apply_min_to_market,
            apply_max_to_market,
        })
    }

    /// Convenience constructor for the older `MIN_NOTIONAL` shape, where
    /// only a minimum exists and it applies to market orders too.
    pub fn min_only(min_notional: f64) -> Result<Self, FilterError> {
        Self::new(min_notional, 0.0, true, true)
    }

    /// A filter that imposes no notional constraints.
    pub fn unrestricted() -> Self {
        Self {
            min_notional: 0.0,
            max_notional: 0.0,
            apply_min_to_market: true,
            apply_max_to_market: true,
        }
    }

    /// Notional value of an order: `price * qty`, or `None` when either
    /// input is non-finite/non-positive or the product overflows.
    pub fn notional(price: f64, qty: f64) -> Option<f64> {
        if !price.is_finite() || !qty.is_finite() || price <= 0.0 || qty <= 0.0 {
            return None;
        }
        let value = price * qty;
        if value.is_finite() {
            Some(value)
        } else {
            None
        }
    }

    /// Validates the notional implied by `price` and `qty`.
    ///
    /// `is_market` selects whether the `apply_*_to_market` flags gate the
    /// bounds. For a market order the caller supplies the reference price
    /// (for example the last traded price) used to estimate notional.
    pub fn check(&self, price: f64, qty: f64, is_market: bool) -> Result<(), FilterError> {
        let notional = match Self::notional(price, qty) {
            Some(value) => value,
            None => {
                return Err(FilterError::InvalidValue {
                    field: if price.is_finite() && price > 0.0 {
                        "quantity"
                    } else {
                        "price"
                    },
                    value: if price.is_finite() && price > 0.0 {
                        qty
                    } else {
                        price
                    },
                });
            }
        };
        let min_applies = !is_market || self.apply_min_to_market;
        if min_applies && self.min_notional > 0.0 && notional < self.min_notional - EPSILON {
            return Err(FilterError::NotionalBelowMin {
                notional,
                min_notional: self.min_notional,
            });
        }
        let max_applies = !is_market || self.apply_max_to_market;
        if max_applies && self.max_notional > 0.0 && notional > self.max_notional + EPSILON {
            return Err(FilterError::NotionalAboveMax {
                notional,
                max_notional: self.max_notional,
            });
        }
        Ok(())
    }

    /// Returns `true` when [`NotionalFilter::check`] would succeed.
    pub fn is_valid(&self, price: f64, qty: f64, is_market: bool) -> bool {
        self.check(price, qty, is_market).is_ok()
    }

    /// Smallest quantity whose notional reaches `min_notional` at `price`,
    /// or `None` when there is no minimum or `price` is unusable.
    pub fn min_qty_for_price(&self, price: f64) -> Option<f64> {
        if self.min_notional <= 0.0 || !price.is_finite() || price <= 0.0 {
            return None;
        }
        let qty = self.min_notional / price;
        if qty.is_finite() {
            Some(qty)
        } else {
            None
        }
    }
}

impl Default for NotionalFilter {
    fn default() -> Self {
        Self::unrestricted()
    }
}

/// The full set of price/quantity/notional filters for one symbol.
///
/// Each filter is optional because Binance may omit any of them; a missing
/// filter imposes no constraint. `market_lot_size`, when present, replaces
/// `lot_size` for market orders.
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolFilters {
    /// Trading pair symbol, for example `"BTCUSDT"`.
    pub symbol: String,
    /// `PRICE_FILTER`, if published for this symbol.
    pub price: Option<PriceFilter>,
    /// `LOT_SIZE`, if published for this symbol.
    pub lot_size: Option<LotSizeFilter>,
    /// `MARKET_LOT_SIZE`, if published for this symbol.
    pub market_lot_size: Option<LotSizeFilter>,
    /// `NOTIONAL` / `MIN_NOTIONAL`, if published for this symbol.
    pub notional: Option<NotionalFilter>,
}

impl SymbolFilters {
    /// Creates an empty (unconstrained) filter set for `symbol`.
    pub fn new(symbol: impl Into<String>) -> Self {
        Self {
            symbol: symbol.into(),
            price: None,
            lot_size: None,
            market_lot_size: None,
            notional: None,
        }
    }

    /// The lot-size filter governing an order of the given kind.
    pub fn lot_filter_for(&self, is_market: bool) -> Option<&LotSizeFilter> {
        if is_market {
            self.market_lot_size.as_ref().or(self.lot_size.as_ref())
        } else {
            self.lot_size.as_ref()
        }
    }

    /// Validates price, quantity, and notional, returning the first failure.
    ///
    /// For market orders, `price` is the reference price used only for the
    /// notional estimate; the price filter itself is skipped because a
    /// market order carries no limit price.
    pub fn check_order(&self, price: f64, qty: f64, is_market: bool) -> Result<(), FilterError> {
        if !is_market {
            if let Some(filter) = &self.price {
                filter.check(price)?;
            } else if !price.is_finite() || price <= 0.0 {
                return Err(FilterError::InvalidValue {
                    field: "price",
                    value: price,
                });
            }
        }
        if let Some(filter) = self.lot_filter_for(is_market) {
            filter.check(qty)?;
        } else if !qty.is_finite() || qty <= 0.0 {
            return Err(FilterError::InvalidValue {
                field: "quantity",
                value: qty,
            });
        }
        if let Some(filter) = &self.notional {
            filter.check(price, qty, is_market)?;
        }
        Ok(())
    }

    /// Like [`SymbolFilters::check_order`], but collects every failure
    /// instead of stopping at the first. An empty vector means valid.
    pub fn validate_order(&self, price: f64, qty: f64, is_market: bool) -> Vec<FilterError> {
        let mut errors = Vec::new();
        if !is_market {
            match &self.price {
                Some(filter) => {
                    if let Err(err) = filter.check(price) {
                        errors.push(err);
                    }
                }
                None => {
                    if !price.is_finite() || price <= 0.0 {
                        errors.push(FilterError::InvalidValue {
                            field: "price",
                            value: price,
                        });
                    }
                }
            }
        }
        match self.lot_filter_for(is_market) {
            Some(filter) => {
                if let Err(err) = filter.check(qty) {
                    errors.push(err);
                }
            }
            None => {
                if !qty.is_finite() || qty <= 0.0 {
                    errors.push(FilterError::InvalidValue {
                        field: "quantity",
                        value: qty,
                    });
                }
            }
        }
        if let Some(filter) = &self.notional {
            if let Err(err) = filter.check(price, qty, is_market) {
                errors.push(err);
            }
        }
        errors
    }

    /// Returns `true` when the order passes every published filter.
    pub fn is_valid_order(&self, price: f64, qty: f64, is_market: bool) -> bool {
        self.check_order(price, qty, is_market).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn sample_filters() -> SymbolFilters {
        let mut filters = SymbolFilters::new("BTCUSDT");
        filters.price = Some(PriceFilter::new(0.01, 1_000_000.0, 0.01).unwrap());
        filters.lot_size = Some(LotSizeFilter::new(0.00001, 9000.0, 0.00001).unwrap());
        filters.market_lot_size = Some(LotSizeFilter::new(0.0, 100.0, 0.00001).unwrap());
        filters.notional = Some(NotionalFilter::min_only(5.0).unwrap());
        filters
    }

    #[test]
    fn price_filter_enforces_range_and_tick() {
        let filter = PriceFilter::new(10.0, 100.0, 0.5).unwrap();
        assert!(filter.is_valid(50.0));
        assert!(filter.is_valid(10.0));
        assert!(filter.is_valid(100.0));
        assert!(matches!(
            filter.check(9.5),
            Err(FilterError::PriceBelowMin { .. })
        ));
        assert!(matches!(
            filter.check(100.5),
            Err(FilterError::PriceAboveMax { .. })
        ));
        assert!(matches!(
            filter.check(50.25),
            Err(FilterError::PriceNotOnTick { .. })
        ));
        assert!(matches!(
            filter.check(f64::NAN),
            Err(FilterError::InvalidValue { .. })
        ));
        assert!(approx_eq(filter.quantize_down(50.9), 50.5));
        assert!(approx_eq(filter.quantize_up(50.1), 50.5));
        assert_eq!(filter.tick_decimals(), 1);
    }

    #[test]
    fn lot_size_filter_enforces_range_step_and_clamp() {
        let filter = LotSizeFilter::new(0.001, 10.0, 0.001).unwrap();
        assert!(filter.is_valid(1.234));
        assert!(matches!(
            filter.check(0.0005),
            Err(FilterError::QtyBelowMin { .. })
        ));
        assert!(matches!(
            filter.check(10.001),
            Err(FilterError::QtyAboveMax { .. })
        ));
        assert!(matches!(
            filter.check(1.2345),
            Err(FilterError::QtyNotOnStep { .. })
        ));
        assert!(approx_eq(filter.quantize_down(1.2349), 1.234));
        assert!(approx_eq(filter.clamp_down(25.0), 10.0));
        assert!(approx_eq(filter.clamp_down(0.0009), 0.0));
        assert_eq!(filter.step_decimals(), 3);
    }

    #[test]
    fn notional_filter_checks_value_and_market_flags() {
        let filter = NotionalFilter::new(5.0, 1_000.0, false, true).unwrap();
        assert!(filter.is_valid(100.0, 0.1, false));
        assert!(matches!(
            filter.check(100.0, 0.01, false),
            Err(FilterError::NotionalBelowMin { .. })
        ));
        // Minimum does not apply to market orders for this filter.
        assert!(filter.is_valid(100.0, 0.01, true));
        assert!(matches!(
            filter.check(100.0, 20.0, true),
            Err(FilterError::NotionalAboveMax { .. })
        ));
        assert!(approx_eq(filter.min_qty_for_price(100.0).unwrap(), 0.05));
        assert!(NotionalFilter::notional(f64::MAX, 2.0).is_none());
        assert!(NotionalFilter::notional(-1.0, 1.0).is_none());
    }

    #[test]
    fn symbol_filters_validate_whole_order() {
        let filters = sample_filters();
        assert!(filters.is_valid_order(50_000.0, 0.001, false));
        // Notional 50_000 * 0.00001 = 0.5 is below the 5.0 minimum.
        assert!(matches!(
            filters.check_order(50_000.0, 0.00001, false),
            Err(FilterError::NotionalBelowMin { .. })
        ));
        // Market orders use MARKET_LOT_SIZE (max 100) and skip price filter.
        assert!(filters.is_valid_order(50_000.0, 0.001, true));
        assert!(matches!(
            filters.check_order(50_000.0, 200.0, true),
            Err(FilterError::QtyAboveMax { .. })
        ));
        let errors = filters.validate_order(0.001, 0.000001, false);
        assert_eq!(errors.len(), 3);
    }

    #[test]
    fn zero_bounds_disable_checks_and_bad_filters_are_rejected() {
        let price = PriceFilter::unrestricted();
        assert!(price.is_valid(123_456.789));
        assert!(!price.is_valid(0.0));
        assert!(PriceFilter::new(-1.0, 0.0, 0.0).is_err());
        assert!(PriceFilter::new(100.0, 10.0, 0.0).is_err());
        assert!(LotSizeFilter::new(0.0, f64::INFINITY, 0.0).is_err());
        assert!(NotionalFilter::new(10.0, 5.0, true, true).is_err());
        assert!(is_multiple_of(1.2, 0.1));
        assert!(!is_multiple_of(1.25, 0.1));
        assert!(is_multiple_of(1.25, 0.0));
        assert!(approx_eq(quantize_nearest(1.26, 0.1), 1.3));
        assert_eq!(decimal_places(0.00001), 5);
        assert_eq!(decimal_places(1.0), 0);
    }
}
