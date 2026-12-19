//! Order form state and validation for the GUI.
//!
//! This module models the editable state of a spot order form (symbol, side,
//! order type, quantity and price text fields, and option flags) together
//! with pure validation logic that turns that raw text state into a
//! [`ValidatedOrder`] or a list of [`ValidationError`]s the GUI can display.
//!
//! It is deliberately market-agnostic and self-contained: it performs no
//! network calls, holds no credentials, and knows nothing about any
//! particular exchange. Exchange-specific limits (minimum quantity, tick
//! size, and so on) are supplied by the caller through [`ValidationLimits`].

/// Side of an order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OrderSide {
    /// Buy the base asset.
    #[default]
    Buy,
    /// Sell the base asset.
    Sell,
}

impl OrderSide {
    /// Short uppercase label, e.g. `"BUY"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            OrderSide::Buy => "BUY",
            OrderSide::Sell => "SELL",
        }
    }

    /// The opposite side.
    pub fn opposite(&self) -> OrderSide {
        match self {
            OrderSide::Buy => OrderSide::Sell,
            OrderSide::Sell => OrderSide::Buy,
        }
    }

    /// Whether this is the buy side.
    pub fn is_buy(&self) -> bool {
        matches!(self, OrderSide::Buy)
    }
}

/// Kind of order the form describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OrderType {
    /// Execute immediately at the best available price.
    #[default]
    Market,
    /// Execute only at the limit price or better.
    Limit,
    /// Become a limit order once the stop price is reached.
    StopLimit,
}

impl OrderType {
    /// Short uppercase label, e.g. `"LIMIT"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            OrderType::Market => "MARKET",
            OrderType::Limit => "LIMIT",
            OrderType::StopLimit => "STOP_LIMIT",
        }
    }

    /// Whether the form needs a limit price for this order type.
    pub fn needs_price(&self) -> bool {
        matches!(self, OrderType::Limit | OrderType::StopLimit)
    }

    /// Whether the form needs a stop (trigger) price for this order type.
    pub fn needs_stop_price(&self) -> bool {
        matches!(self, OrderType::StopLimit)
    }

    /// Next order type in form-cycle order: Market -> Limit -> StopLimit.
    pub fn next(&self) -> OrderType {
        match self {
            OrderType::Market => OrderType::Limit,
            OrderType::Limit => OrderType::StopLimit,
            OrderType::StopLimit => OrderType::Market,
        }
    }
}

/// How long an order stays active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TimeInForce {
    /// Good until cancelled.
    #[default]
    Gtc,
    /// Immediate or cancel: fill what is possible now, cancel the rest.
    Ioc,
    /// Fill or kill: fill completely now or cancel entirely.
    Fok,
}

impl TimeInForce {
    /// Short uppercase label, e.g. `"GTC"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            TimeInForce::Gtc => "GTC",
            TimeInForce::Ioc => "IOC",
            TimeInForce::Fok => "FOK",
        }
    }

    /// Next value in form-cycle order: Gtc -> Ioc -> Fok -> Gtc.
    pub fn next(&self) -> TimeInForce {
        match self {
            TimeInForce::Gtc => TimeInForce::Ioc,
            TimeInForce::Ioc => TimeInForce::Fok,
            TimeInForce::Fok => TimeInForce::Gtc,
        }
    }
}

/// Caller-supplied limits an order is validated against.
///
/// A non-positive or non-finite limit disables that particular check, so a
/// caller that does not know an exchange's tick size can simply leave
/// `price_tick` at `0.0`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ValidationLimits {
    /// Smallest acceptable quantity, in base-asset units.
    pub min_quantity: f64,
    /// Largest acceptable quantity, in base-asset units.
    pub max_quantity: f64,
    /// Smallest acceptable notional value (quantity * price).
    pub min_notional: f64,
    /// Largest acceptable notional value (quantity * price).
    pub max_notional: f64,
    /// Price must be a whole multiple of this tick size.
    pub price_tick: f64,
    /// Quantity must be a whole multiple of this step size.
    pub quantity_step: f64,
    /// Optional current market price, used to estimate the notional of a
    /// market order and to sanity-check a stop price's direction.
    pub reference_price: Option<f64>,
}

impl ValidationLimits {
    /// Limits with every check disabled.
    pub fn permissive() -> ValidationLimits {
        ValidationLimits::default()
    }

    /// Copy of these limits with a reference (current market) price set.
    /// A non-positive or non-finite price clears the reference instead.
    pub fn with_reference_price(&self, price: f64) -> ValidationLimits {
        let mut limits = *self;
        limits.reference_price = if price.is_finite() && price > 0.0 {
            Some(price)
        } else {
            None
        };
        limits
    }
}

/// One problem found while validating an [`OrderFormState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    /// The symbol field is empty.
    SymbolEmpty,
    /// The symbol contains characters other than letters and digits, or
    /// has an implausible length.
    SymbolInvalid,
    /// The quantity field is empty.
    QuantityMissing,
    /// The quantity field is not a positive decimal number.
    QuantityInvalid,
    /// The quantity is below the configured minimum.
    QuantityTooSmall,
    /// The quantity is above the configured maximum.
    QuantityTooLarge,
    /// The quantity is not a whole multiple of the configured step size.
    QuantityStepMismatch,
    /// A limit/stop-limit order has no price entered.
    PriceMissing,
    /// The price field is not a positive decimal number.
    PriceInvalid,
    /// The price is not a whole multiple of the configured tick size.
    PriceTickMismatch,
    /// A stop-limit order has no stop price entered.
    StopPriceMissing,
    /// The stop price field is not a positive decimal number.
    StopPriceInvalid,
    /// The stop price is on the wrong side of the reference price for the
    /// chosen side (a buy stop should trigger above the market, a sell
    /// stop below it).
    StopPriceWrongSide,
    /// Quantity * price is below the configured minimum notional.
    NotionalTooSmall,
    /// Quantity * price is above the configured maximum notional.
    NotionalTooLarge,
    /// Post-only was requested for an order type that cannot honour it.
    PostOnlyNotAllowed,
}

impl ValidationError {
    /// Human-readable message suitable for display under the form.
    pub fn message(&self) -> &'static str {
        match self {
            ValidationError::SymbolEmpty => "Enter a symbol.",
            ValidationError::SymbolInvalid => {
                "Symbol must be 3-20 letters or digits, e.g. BTCUSDT."
            }
            ValidationError::QuantityMissing => "Enter a quantity.",
            ValidationError::QuantityInvalid => "Quantity must be a positive number, e.g. 0.25.",
            ValidationError::QuantityTooSmall => "Quantity is below the minimum.",
            ValidationError::QuantityTooLarge => "Quantity is above the maximum.",
            ValidationError::QuantityStepMismatch => {
                "Quantity does not match the allowed step size."
            }
            ValidationError::PriceMissing => "Enter a limit price.",
            ValidationError::PriceInvalid => "Price must be a positive number.",
            ValidationError::PriceTickMismatch => "Price does not match the allowed tick size.",
            ValidationError::StopPriceMissing => "Enter a stop price.",
            ValidationError::StopPriceInvalid => "Stop price must be a positive number.",
            ValidationError::StopPriceWrongSide => {
                "Stop price is on the wrong side of the current price."
            }
            ValidationError::NotionalTooSmall => "Order value is below the minimum notional.",
            ValidationError::NotionalTooLarge => "Order value is above the maximum notional.",
            ValidationError::PostOnlyNotAllowed => "Post-only is only available for limit orders.",
        }
    }
}

/// A fully validated order, ready to hand to the rest of the application.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedOrder {
    /// Normalised symbol, e.g. `"BTCUSDT"`.
    pub symbol: String,
    /// Buy or sell.
    pub side: OrderSide,
    /// Market, limit, or stop-limit.
    pub order_type: OrderType,
    /// Time in force.
    pub time_in_force: TimeInForce,
    /// Quantity in base-asset units; always finite and positive.
    pub quantity: f64,
    /// Limit price, present for limit and stop-limit orders.
    pub price: Option<f64>,
    /// Stop (trigger) price, present for stop-limit orders.
    pub stop_price: Option<f64>,
    /// Estimated notional value (quantity * price), when a price or a
    /// reference price was available to compute it from.
    pub notional: Option<f64>,
    /// Whether the order must only add liquidity.
    pub post_only: bool,
}

impl ValidatedOrder {
    /// One-line summary, e.g. `"BUY 0.25 BTCUSDT @ 65000 (LIMIT, GTC)"`.
    pub fn summary(&self) -> String {
        let price_part = match self.price {
            Some(price) => format!(" @ {}", format_decimal(price, 8)),
            None => " @ market".to_string(),
        };
        format!(
            "{} {} {}{} ({}, {})",
            self.side.as_str(),
            format_decimal(self.quantity, 8),
            self.symbol,
            price_part,
            self.order_type.as_str(),
            self.time_in_force.as_str(),
        )
    }
}

/// Editable state of the order form.
///
/// Numeric fields are kept as raw text, exactly as typed, so the GUI never
/// fights the user mid-edit; parsing happens in [`OrderFormState::validate`]
/// and in the `parsed_*` helpers.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderFormState {
    /// Symbol text, normalised by [`OrderFormState::set_symbol`].
    pub symbol: String,
    /// Buy or sell.
    pub side: OrderSide,
    /// Market, limit, or stop-limit.
    pub order_type: OrderType,
    /// Time in force.
    pub time_in_force: TimeInForce,
    /// Raw quantity text as typed.
    pub quantity_text: String,
    /// Raw limit-price text as typed.
    pub price_text: String,
    /// Raw stop-price text as typed.
    pub stop_price_text: String,
    /// Whether post-only (maker-only) execution is requested.
    pub post_only: bool,
}

impl Default for OrderFormState {
    fn default() -> Self {
        OrderFormState::new("")
    }
}

impl OrderFormState {
    /// A fresh form for `symbol`, defaulting to a GTC market buy with all
    /// numeric fields empty.
    pub fn new(symbol: &str) -> OrderFormState {
        OrderFormState {
            symbol: normalize_symbol(symbol),
            side: OrderSide::Buy,
            order_type: OrderType::Market,
            time_in_force: TimeInForce::Gtc,
            quantity_text: String::new(),
            price_text: String::new(),
            stop_price_text: String::new(),
            post_only: false,
        }
    }

    /// Replace the symbol, normalising case and removing separators so
    /// `"btc/usdt"`, `"BTC-USDT"` and `" btcusdt "` all become `"BTCUSDT"`.
    pub fn set_symbol(&mut self, symbol: &str) {
        self.symbol = normalize_symbol(symbol);
    }

    /// Flip between buy and sell.
    pub fn toggle_side(&mut self) {
        self.side = self.side.opposite();
    }

    /// Advance the order type, clearing fields the new type does not use
    /// (and post-only, which only limit-style orders can honour).
    pub fn cycle_order_type(&mut self) {
        self.order_type = self.order_type.next();
        if !self.order_type.needs_price() {
            self.price_text.clear();
            self.post_only = false;
        }
        if !self.order_type.needs_stop_price() {
            self.stop_price_text.clear();
        }
    }

    /// Advance the time in force: GTC -> IOC -> FOK -> GTC.
    pub fn cycle_time_in_force(&mut self) {
        self.time_in_force = self.time_in_force.next();
    }

    /// Clear every numeric field and option flag, keeping symbol and side.
    pub fn clear_amounts(&mut self) {
        self.quantity_text.clear();
        self.price_text.clear();
        self.stop_price_text.clear();
        self.post_only = false;
    }

    /// Parsed quantity, if the field currently holds a positive number.
    pub fn parsed_quantity(&self) -> Option<f64> {
        parse_positive_decimal(&self.quantity_text)
    }

    /// Parsed limit price, if the field currently holds a positive number.
    pub fn parsed_price(&self) -> Option<f64> {
        parse_positive_decimal(&self.price_text)
    }

    /// Parsed stop price, if the field currently holds a positive number.
    pub fn parsed_stop_price(&self) -> Option<f64> {
        parse_positive_decimal(&self.stop_price_text)
    }

    /// Estimated notional value: quantity times the limit price when one is
    /// entered, otherwise quantity times `reference_price`. Returns `None`
    /// when either factor is missing or the product is not finite.
    pub fn estimated_notional(&self, reference_price: Option<f64>) -> Option<f64> {
        let quantity = self.parsed_quantity()?;
        let price = match self.parsed_price() {
            Some(price) => Some(price),
            None => reference_price.filter(|p| p.is_finite() && *p > 0.0),
        }?;
        let notional = quantity * price;
        if notional.is_finite() && notional > 0.0 {
            Some(notional)
        } else {
            None
        }
    }

    /// Fill the quantity field with `percent` percent of `balance` worth of
    /// the asset at `reference_price` (e.g. the "25% / 50% / Max" buttons).
    ///
    /// Returns `false` and leaves the field unchanged when any input is
    /// non-finite, non-positive, or the computed quantity underflows to
    /// zero. `percent` is clamped to at most 100.
    pub fn apply_balance_percent(
        &mut self,
        balance: f64,
        percent: f64,
        reference_price: f64,
    ) -> bool {
        if !balance.is_finite() || !percent.is_finite() || !reference_price.is_finite() {
            return false;
        }
        if balance <= 0.0 || percent <= 0.0 || reference_price <= 0.0 {
            return false;
        }
        let clamped = percent.min(100.0);
        let quantity = balance * (clamped / 100.0) / reference_price;
        if !quantity.is_finite() || quantity <= 0.0 {
            return false;
        }
        self.quantity_text = format_decimal(quantity, 8);
        !self.quantity_text.is_empty() && self.quantity_text != "0"
    }

    /// Whether the form currently passes validation under `limits`.
    pub fn can_submit(&self, limits: &ValidationLimits) -> bool {
        self.validate(limits).is_ok()
    }

    /// Validate the form, collecting every problem rather than stopping at
    /// the first so the GUI can show them all at once.
    pub fn validate(
        &self,
        limits: &ValidationLimits,
    ) -> Result<ValidatedOrder, Vec<ValidationError>> {
        let mut errors: Vec<ValidationError> = Vec::new();

        if self.symbol.is_empty() {
            errors.push(ValidationError::SymbolEmpty);
        } else if !is_valid_symbol(&self.symbol) {
            errors.push(ValidationError::SymbolInvalid);
        }

        let quantity = self.check_quantity(limits, &mut errors);
        let price = self.check_price(limits, &mut errors);
        let stop_price = self.check_stop_price(limits, &mut errors);

        if self.post_only && !self.order_type.needs_price() {
            errors.push(ValidationError::PostOnlyNotAllowed);
        }

        let notional = match quantity {
            Some(qty) => {
                let basis = match price {
                    Some(p) => Some(p),
                    None => limits.reference_price.filter(|p| p.is_finite() && *p > 0.0),
                };
                basis.map(|p| qty * p).filter(|n| n.is_finite())
            }
            None => None,
        };
        if let Some(value) = notional {
            if is_enabled(limits.min_notional) && value < limits.min_notional {
                errors.push(ValidationError::NotionalTooSmall);
            }
            if is_enabled(limits.max_notional) && value > limits.max_notional {
                errors.push(ValidationError::NotionalTooLarge);
            }
        }

        if errors.is_empty() {
            // Quantity is guaranteed present here: a missing or invalid
            // quantity always pushed an error above.
            Ok(ValidatedOrder {
                symbol: self.symbol.clone(),
                side: self.side,
                order_type: self.order_type,
                time_in_force: self.time_in_force,
                quantity: quantity.unwrap_or(0.0),
                price,
                stop_price,
                notional,
                post_only: self.post_only,
            })
        } else {
            Err(errors)
        }
    }

    /// Validate the quantity field, appending any errors found.
    pub fn check_quantity(
        &self,
        limits: &ValidationLimits,
        errors: &mut Vec<ValidationError>,
    ) -> Option<f64> {
        if self.quantity_text.trim().is_empty() {
            errors.push(ValidationError::QuantityMissing);
            return None;
        }
        let quantity = match parse_positive_decimal(&self.quantity_text) {
            Some(value) => value,
            None => {
                errors.push(ValidationError::QuantityInvalid);
                return None;
            }
        };
        if is_enabled(limits.min_quantity) && quantity < limits.min_quantity {
            errors.push(ValidationError::QuantityTooSmall);
        }
        if is_enabled(limits.max_quantity) && quantity > limits.max_quantity {
            errors.push(ValidationError::QuantityTooLarge);
        }
        if is_enabled(limits.quantity_step) && !is_multiple_of(quantity, limits.quantity_step) {
            errors.push(ValidationError::QuantityStepMismatch);
        }
        Some(quantity)
    }

    /// Validate the limit-price field, appending any errors found. Returns
    /// `None` without error for order types that need no price.
    pub fn check_price(
        &self,
        limits: &ValidationLimits,
        errors: &mut Vec<ValidationError>,
    ) -> Option<f64> {
        if !self.order_type.needs_price() {
            return None;
        }
        if self.price_text.trim().is_empty() {
            errors.push(ValidationError::PriceMissing);
            return None;
        }
        let price = match parse_positive_decimal(&self.price_text) {
            Some(value) => value,
            None => {
                errors.push(ValidationError::PriceInvalid);
                return None;
            }
        };
        if is_enabled(limits.price_tick) && !is_multiple_of(price, limits.price_tick) {
            errors.push(ValidationError::PriceTickMismatch);
        }
        Some(price)
    }

    /// Validate the stop-price field, appending any errors found. Returns
    /// `None` without error for order types that need no stop price.
    pub fn check_stop_price(
        &self,
        limits: &ValidationLimits,
        errors: &mut Vec<ValidationError>,
    ) -> Option<f64> {
        if !self.order_type.needs_stop_price() {
            return None;
        }
        if self.stop_price_text.trim().is_empty() {
            errors.push(ValidationError::StopPriceMissing);
            return None;
        }
        let stop = match parse_positive_decimal(&self.stop_price_text) {
            Some(value) => value,
            None => {
                errors.push(ValidationError::StopPriceInvalid);
                return None;
            }
        };
        if let Some(reference) = limits.reference_price.filter(|p| p.is_finite() && *p > 0.0) {
            let wrong_side = match self.side {
                OrderSide::Buy => stop <= reference,
                OrderSide::Sell => stop >= reference,
            };
            if wrong_side {
                errors.push(ValidationError::StopPriceWrongSide);
            }
        }
        Some(stop)
    }
}

/// Normalise a symbol: trim, uppercase, and drop `/`, `-`, `_` and spaces.
pub fn normalize_symbol(symbol: &str) -> String {
    symbol
        .chars()
        .filter(|c| !matches!(c, '/' | '-' | '_' | ' ' | '\t'))
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Whether `symbol` (already normalised) looks like a trading pair:
/// 3-20 ASCII letters or digits, starting with a letter.
pub fn is_valid_symbol(symbol: &str) -> bool {
    let len = symbol.chars().count();
    if !(3..=20).contains(&len) {
        return false;
    }
    let mut chars = symbol.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    symbol.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Parse a strictly positive decimal number from form text.
///
/// Accepts digits with at most one decimal point (`"12"`, `"0.25"`, `".5"`,
/// `"5."`). Rejects empty text, signs, exponents, thousands separators,
/// `inf`/`NaN`, zero, and values too large to be finite.
pub fn parse_positive_decimal(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 40 {
        return None;
    }
    let mut seen_digit = false;
    let mut seen_dot = false;
    for c in trimmed.chars() {
        match c {
            '0'..='9' => seen_digit = true,
            '.' if !seen_dot => seen_dot = true,
            _ => return None,
        }
    }
    if !seen_digit {
        return None;
    }
    let value: f64 = trimmed.parse().ok()?;
    if value.is_finite() && value > 0.0 {
        Some(value)
    } else {
        None
    }
}

/// Format `value` with at most `decimals` fractional digits (clamped to
/// 12), trimming trailing zeros and a bare decimal point. Non-finite values
/// format as an empty string so a form field never shows `NaN` or `inf`.
pub fn format_decimal(value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let decimals = decimals.min(12);
    let mut text = format!("{:.*}", decimals, value);
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" {
        text = "0".to_string();
    }
    text
}

/// Whether a limit value is switched on (finite and positive).
pub fn is_enabled(limit: f64) -> bool {
    limit.is_finite() && limit > 0.0
}

/// Whether `value` is a whole multiple of `step`, within a small relative
/// tolerance so binary floating-point representation noise does not reject
/// values like `0.3` against a `0.1` step.
pub fn is_multiple_of(value: f64, step: f64) -> bool {
    if !value.is_finite() || !is_enabled(step) {
        return false;
    }
    let ratio = value / step;
    if !ratio.is_finite() {
        return false;
    }
    let nearest = ratio.round();
    let tolerance = 1e-9 * ratio.abs().max(1.0);
    (ratio - nearest).abs() <= tolerance
}

/// Join validation messages into one display string, one per line.
pub fn describe_errors(errors: &[ValidationError]) -> String {
    errors
        .iter()
        .map(|error| error.message())
        .collect::<Vec<&str>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    fn limit_form() -> OrderFormState {
        let mut form = OrderFormState::new("btc/usdt");
        form.order_type = OrderType::Limit;
        form.quantity_text = "0.25".to_string();
        form.price_text = "65000".to_string();
        form
    }

    #[test]
    fn valid_limit_order_validates_with_notional() {
        let form = limit_form();
        assert_eq!(form.symbol, "BTCUSDT");
        let limits = ValidationLimits {
            min_quantity: 0.0001,
            min_notional: 10.0,
            price_tick: 0.5,
            quantity_step: 0.0001,
            ..ValidationLimits::default()
        };
        let order = form.validate(&limits).expect("order should validate");
        assert_eq!(order.side, OrderSide::Buy);
        assert!(approx(order.quantity, 0.25));
        assert!(approx(order.price.unwrap_or(0.0), 65000.0));
        assert!(approx(order.notional.unwrap_or(0.0), 16250.0));
        assert!(form.can_submit(&limits));
        assert!(order.summary().contains("BUY 0.25 BTCUSDT"));
    }

    #[test]
    fn invalid_form_collects_all_errors() {
        let mut form = OrderFormState::new("!!");
        form.order_type = OrderType::Limit;
        form.quantity_text = "abc".to_string();
        form.post_only = false;
        let errors = form
            .validate(&ValidationLimits::permissive())
            .expect_err("form should not validate");
        assert!(errors.contains(&ValidationError::SymbolInvalid));
        assert!(errors.contains(&ValidationError::QuantityInvalid));
        assert!(errors.contains(&ValidationError::PriceMissing));
        assert_eq!(describe_errors(&errors).lines().count(), errors.len());
    }

    #[test]
    fn market_order_rejects_post_only_and_uses_reference_notional() {
        let mut form = OrderFormState::new("ETHUSDT");
        form.quantity_text = "2".to_string();
        form.post_only = true;
        let limits = ValidationLimits::permissive().with_reference_price(3000.0);
        let errors = form.validate(&limits).expect_err("post-only market order");
        assert!(errors.contains(&ValidationError::PostOnlyNotAllowed));

        form.post_only = false;
        let order = form.validate(&limits).expect("market order validates");
        assert_eq!(order.price, None);
        assert!(approx(order.notional.unwrap_or(0.0), 6000.0));
        assert!(approx(
            form.estimated_notional(Some(3000.0)).unwrap_or(0.0),
            6000.0
        ));
    }

    #[test]
    fn limits_catch_step_tick_and_notional_violations() {
        let mut form = limit_form();
        form.quantity_text = "0.00005".to_string();
        form.price_text = "65000.25".to_string();
        let limits = ValidationLimits {
            min_notional: 100.0,
            price_tick: 0.5,
            quantity_step: 0.0001,
            ..ValidationLimits::default()
        };
        let errors = form.validate(&limits).expect_err("limits should bite");
        assert!(errors.contains(&ValidationError::QuantityStepMismatch));
        assert!(errors.contains(&ValidationError::PriceTickMismatch));
        assert!(errors.contains(&ValidationError::NotionalTooSmall));
    }

    #[test]
    fn stop_limit_checks_stop_direction() {
        let mut form = limit_form();
        form.order_type = OrderType::StopLimit;
        form.stop_price_text = "64000".to_string();
        let limits = ValidationLimits::permissive().with_reference_price(65000.0);
        // A buy stop below the market would trigger immediately.
        let errors = form.validate(&limits).expect_err("wrong-side stop");
        assert!(errors.contains(&ValidationError::StopPriceWrongSide));

        form.stop_price_text = "66000".to_string();
        assert!(form.validate(&limits).is_ok());
    }

    #[test]
    fn decimal_parsing_and_formatting_are_strict() {
        assert!(approx(parse_positive_decimal(" .5 ").unwrap_or(0.0), 0.5));
        assert!(approx(parse_positive_decimal("5.").unwrap_or(0.0), 5.0));
        for bad in [
            "", " ", "0", "-1", "+1", "1e3", "1,000", "1.2.3", "NaN", ".",
        ] {
            assert_eq!(parse_positive_decimal(bad), None, "input {:?}", bad);
        }
        assert_eq!(format_decimal(0.2500, 8), "0.25");
        assert_eq!(format_decimal(65000.0, 2), "65000");
        assert_eq!(format_decimal(f64::NAN, 2), "");
        assert!(is_multiple_of(0.3, 0.1));
        assert!(!is_multiple_of(0.35, 0.1));
    }

    #[test]
    fn balance_percent_fills_quantity_and_rejects_bad_inputs() {
        let mut form = OrderFormState::new("BTCUSDT");
        assert!(form.apply_balance_percent(10000.0, 25.0, 50000.0));
        assert!(approx(form.parsed_quantity().unwrap_or(0.0), 0.05));
        // Percent above 100 is clamped, not rejected.
        assert!(form.apply_balance_percent(10000.0, 250.0, 50000.0));
        assert!(approx(form.parsed_quantity().unwrap_or(0.0), 0.2));
        let before = form.quantity_text.clone();
        assert!(!form.apply_balance_percent(0.0, 50.0, 50000.0));
        assert!(!form.apply_balance_percent(10000.0, 50.0, f64::INFINITY));
        assert_eq!(form.quantity_text, before);
    }

    #[test]
    fn cycling_and_clearing_keep_form_consistent() {
        let mut form = limit_form();
        form.post_only = true;
        form.cycle_order_type();
        assert_eq!(form.order_type, OrderType::StopLimit);
        form.stop_price_text = "66000".to_string();
        form.cycle_order_type();
        assert_eq!(form.order_type, OrderType::Market);
        assert!(form.price_text.is_empty());
        assert!(form.stop_price_text.is_empty());
        assert!(!form.post_only);

        form.toggle_side();
        assert_eq!(form.side, OrderSide::Sell);
        form.cycle_time_in_force();
        assert_eq!(form.time_in_force, TimeInForce::Ioc);
        form.quantity_text = "1".to_string();
        form.clear_amounts();
        assert!(form.quantity_text.is_empty());
        assert_eq!(form.symbol, "BTCUSDT");
        assert_eq!(form.side, OrderSide::Sell);
    }
}
