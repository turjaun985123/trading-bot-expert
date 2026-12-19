//! Margin requirement checks for proposed positions.
//!
//! This module is market-agnostic and performs no network access. It answers
//! one question before a position is opened: does the account hold enough
//! free margin for the initial margin of the proposed trade, with a safety
//! buffer, while staying above its maintenance margin and a minimum margin
//! level? All monetary values are expressed in the account currency and all
//! notionals in the same currency, so callers must convert beforehand.
//!
//! The checks are conservative by design. A trade is only approved when the
//! buffered initial margin fits in free margin, equity covers total
//! maintenance margin after the trade, and the resulting margin level meets
//! the configured minimum. Invalid or non-finite inputs are reported as
//! errors instead of panicking.

/// Errors returned when margin inputs cannot be evaluated safely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginError {
    /// A value was NaN or infinite.
    NonFinite {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A value that must not be negative was negative.
    Negative {
        /// Name of the offending field.
        field: &'static str,
    },
    /// Leverage was below 1.0 or above the configured maximum.
    InvalidLeverage,
    /// A rate was outside its permitted range.
    InvalidRate {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A computed value overflowed to a non-finite result.
    Overflow {
        /// Name of the computed value.
        field: &'static str,
    },
}

impl std::fmt::Display for MarginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonFinite { field } => write!(f, "{field} must be finite"),
            Self::Negative { field } => write!(f, "{field} must not be negative"),
            Self::InvalidLeverage => write!(f, "leverage is outside the permitted range"),
            Self::InvalidRate { field } => write!(f, "{field} is outside its permitted range"),
            Self::Overflow { field } => write!(f, "{field} overflowed"),
        }
    }
}

impl std::error::Error for MarginError {}

/// Outcome category of a margin check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginCheckStatus {
    /// The proposed trade fits within all margin constraints.
    Approved,
    /// Free margin does not cover the buffered initial margin.
    InsufficientFreeMargin,
    /// Equity is below total maintenance margin.
    BelowMaintenanceMargin,
    /// The resulting margin level is below the configured minimum.
    MarginLevelTooLow,
}

impl std::fmt::Display for MarginCheckStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Approved => write!(f, "approved"),
            Self::InsufficientFreeMargin => write!(f, "insufficient free margin"),
            Self::BelowMaintenanceMargin => write!(f, "below maintenance margin"),
            Self::MarginLevelTooLow => write!(f, "margin level too low"),
        }
    }
}

/// Configuration for margin checks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarginConfig {
    /// Highest leverage a proposed trade may use. Must be at least 1.0.
    pub max_leverage: f64,
    /// Maintenance margin as a fraction of notional, in `[0.0, 1.0)`.
    pub maintenance_margin_rate: f64,
    /// Extra fraction of initial margin kept free, in `[0.0, 10.0]`.
    ///
    /// For example `0.10` requires 10% more free margin than the raw
    /// initial margin before a trade is approved.
    pub safety_buffer_rate: f64,
    /// Minimum acceptable margin level after the trade, in percent.
    ///
    /// Margin level is `equity / used_margin * 100`. A value of `150.0`
    /// therefore requires equity to be at least 1.5x used margin.
    pub min_margin_level_percent: f64,
}

impl Default for MarginConfig {
    fn default() -> Self {
        Self {
            max_leverage: 5.0,
            maintenance_margin_rate: 0.005,
            safety_buffer_rate: 0.10,
            min_margin_level_percent: 150.0,
        }
    }
}

impl MarginConfig {
    /// Creates a validated configuration.
    pub fn new(
        max_leverage: f64,
        maintenance_margin_rate: f64,
        safety_buffer_rate: f64,
        min_margin_level_percent: f64,
    ) -> Result<Self, MarginError> {
        let config = Self {
            max_leverage,
            maintenance_margin_rate,
            safety_buffer_rate,
            min_margin_level_percent,
        };
        config.validate()?;
        Ok(config)
    }

    /// Validates every field of this configuration.
    pub fn validate(&self) -> Result<(), MarginError> {
        ensure_finite(self.max_leverage, "max_leverage")?;
        if self.max_leverage < 1.0 {
            return Err(MarginError::InvalidLeverage);
        }
        ensure_finite(self.maintenance_margin_rate, "maintenance_margin_rate")?;
        if !(0.0..1.0).contains(&self.maintenance_margin_rate) {
            return Err(MarginError::InvalidRate {
                field: "maintenance_margin_rate",
            });
        }
        ensure_finite(self.safety_buffer_rate, "safety_buffer_rate")?;
        if !(0.0..=10.0).contains(&self.safety_buffer_rate) {
            return Err(MarginError::InvalidRate {
                field: "safety_buffer_rate",
            });
        }
        ensure_finite(self.min_margin_level_percent, "min_margin_level_percent")?;
        if self.min_margin_level_percent < 0.0 {
            return Err(MarginError::Negative {
                field: "min_margin_level_percent",
            });
        }
        Ok(())
    }
}

/// Snapshot of the margin-relevant state of an account.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarginAccount {
    /// Account equity: balance plus unrealised profit and loss.
    pub equity: f64,
    /// Margin already locked by open positions.
    pub used_margin: f64,
    /// Maintenance margin required by open positions.
    pub maintenance_margin: f64,
}

impl MarginAccount {
    /// Creates a validated account snapshot.
    ///
    /// Equity may be negative for an underwater account; used and
    /// maintenance margin may not.
    pub fn new(
        equity: f64,
        used_margin: f64,
        maintenance_margin: f64,
    ) -> Result<Self, MarginError> {
        let account = Self {
            equity,
            used_margin,
            maintenance_margin,
        };
        account.validate()?;
        Ok(account)
    }

    /// Validates every field of this snapshot.
    pub fn validate(&self) -> Result<(), MarginError> {
        ensure_finite(self.equity, "equity")?;
        ensure_non_negative(self.used_margin, "used_margin")?;
        ensure_non_negative(self.maintenance_margin, "maintenance_margin")?;
        Ok(())
    }

    /// Margin still available for new positions: `equity - used_margin`.
    ///
    /// The result is negative when the account is over-committed.
    pub fn free_margin(&self) -> f64 {
        self.equity - self.used_margin
    }

    /// Current margin level in percent, or `None` when no margin is used.
    pub fn margin_level_percent(&self) -> Option<f64> {
        margin_level_percent(self.equity, self.used_margin)
    }

    /// Fraction of equity locked as used margin.
    ///
    /// Returns `None` when equity is zero or negative, where the ratio is
    /// not meaningful.
    pub fn utilization_ratio(&self) -> Option<f64> {
        if self.equity > 0.0 {
            Some(self.used_margin / self.equity)
        } else {
            None
        }
    }

    /// Equity above maintenance margin; negative means liquidation risk.
    pub fn maintenance_buffer(&self) -> f64 {
        self.equity - self.maintenance_margin
    }
}

/// A proposed position whose margin requirement is to be checked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProposedTrade {
    /// Absolute notional value of the position, in account currency.
    pub notional_value: f64,
    /// Leverage requested for this position. Must be at least 1.0.
    pub leverage: f64,
}

impl ProposedTrade {
    /// Creates a validated proposed trade.
    pub fn new(notional_value: f64, leverage: f64) -> Result<Self, MarginError> {
        let trade = Self {
            notional_value,
            leverage,
        };
        trade.validate()?;
        Ok(trade)
    }

    /// Validates every field of this trade.
    pub fn validate(&self) -> Result<(), MarginError> {
        ensure_non_negative(self.notional_value, "notional_value")?;
        ensure_finite(self.leverage, "leverage")?;
        if self.leverage < 1.0 {
            return Err(MarginError::InvalidLeverage);
        }
        Ok(())
    }

    /// Raw initial margin for this trade: `notional / leverage`.
    pub fn required_initial_margin(&self) -> Result<f64, MarginError> {
        required_initial_margin(self.notional_value, self.leverage)
    }

    /// Maintenance margin for this trade under `config`.
    pub fn required_maintenance_margin(
        &self,
        config: &MarginConfig,
    ) -> Result<f64, MarginError> {
        required_maintenance_margin(self.notional_value, config.maintenance_margin_rate)
    }
}

/// Full result of checking one proposed trade against an account.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarginCheckResult {
    /// Whether the trade is approved, and if not, why.
    pub status: MarginCheckStatus,
    /// Raw initial margin required by the trade.
    pub required_initial_margin: f64,
    /// Initial margin including the configured safety buffer.
    pub buffered_required_margin: f64,
    /// Maintenance margin the trade would add.
    pub required_maintenance_margin: f64,
    /// Free margin before the trade.
    pub free_margin_before: f64,
    /// Free margin after locking the raw initial margin.
    pub free_margin_after: f64,
    /// Used margin after the trade.
    pub used_margin_after: f64,
    /// Total maintenance margin after the trade.
    pub maintenance_margin_after: f64,
    /// Margin level after the trade, or `None` if no margin would be used.
    pub margin_level_after_percent: Option<f64>,
    /// Extra free margin needed for approval; zero when there is no gap.
    pub shortfall: f64,
    /// Largest notional affordable at the trade's leverage right now.
    pub max_affordable_notional: f64,
}

impl MarginCheckResult {
    /// Returns `true` when the trade may proceed.
    pub fn is_approved(&self) -> bool {
        self.status == MarginCheckStatus::Approved
    }

    /// Returns `true` when the trade must not proceed.
    pub fn is_rejected(&self) -> bool {
        !self.is_approved()
    }
}

/// Computes raw initial margin: `notional / leverage`.
pub fn required_initial_margin(notional_value: f64, leverage: f64) -> Result<f64, MarginError> {
    ensure_non_negative(notional_value, "notional_value")?;
    ensure_finite(leverage, "leverage")?;
    if leverage < 1.0 {
        return Err(MarginError::InvalidLeverage);
    }
    ensure_finite(notional_value / leverage, "required_initial_margin")
}

/// Computes maintenance margin: `notional * maintenance_margin_rate`.
pub fn required_maintenance_margin(
    notional_value: f64,
    maintenance_margin_rate: f64,
) -> Result<f64, MarginError> {
    ensure_non_negative(notional_value, "notional_value")?;
    ensure_finite(maintenance_margin_rate, "maintenance_margin_rate")?;
    if !(0.0..1.0).contains(&maintenance_margin_rate) {
        return Err(MarginError::InvalidRate {
            field: "maintenance_margin_rate",
        });
    }
    ensure_finite(
        notional_value * maintenance_margin_rate,
        "required_maintenance_margin",
    )
}

/// Margin level in percent, or `None` when no margin is used.
pub fn margin_level_percent(equity: f64, used_margin: f64) -> Option<f64> {
    if used_margin > 0.0 && equity.is_finite() && used_margin.is_finite() {
        let level = equity / used_margin * 100.0;
        if level.is_finite() {
            return Some(level);
        }
    }
    None
}

/// Largest notional whose buffered initial margin fits in `free_margin`.
///
/// Returns zero when there is no free margin. The result is an upper bound
/// from the free-margin constraint alone; maintenance and margin-level
/// constraints may reduce it further.
pub fn max_notional_for_free_margin(
    free_margin: f64,
    leverage: f64,
    safety_buffer_rate: f64,
) -> Result<f64, MarginError> {
    ensure_finite(free_margin, "free_margin")?;
    ensure_finite(leverage, "leverage")?;
    if leverage < 1.0 {
        return Err(MarginError::InvalidLeverage);
    }
    ensure_finite(safety_buffer_rate, "safety_buffer_rate")?;
    if !(0.0..=10.0).contains(&safety_buffer_rate) {
        return Err(MarginError::InvalidRate {
            field: "safety_buffer_rate",
        });
    }
    if free_margin <= 0.0 {
        return Ok(0.0);
    }
    ensure_finite(
        free_margin / (1.0 + safety_buffer_rate) * leverage,
        "max_affordable_notional",
    )
}

/// Cash that must be added to restore the configured minimum margin level.
///
/// Returns zero when the account already meets the minimum, or when no
/// margin is used.
pub fn margin_call_amount(
    account: &MarginAccount,
    config: &MarginConfig,
) -> Result<f64, MarginError> {
    account.validate()?;
    config.validate()?;
    if account.used_margin <= 0.0 {
        return Ok(0.0);
    }
    let target_equity = ensure_finite(
        account.used_margin * config.min_margin_level_percent / 100.0,
        "target_equity",
    )?;
    Ok((target_equity - account.equity).max(0.0))
}

/// Checks one proposed trade against an account under `config`.
///
/// Approval requires all of the following: equity covers total maintenance
/// margin after the trade, free margin covers the buffered initial margin,
/// and the resulting margin level meets the configured minimum. A zero
/// notional trade needs no margin and is approved for a healthy account.
pub fn check_margin(
    account: &MarginAccount,
    trade: &ProposedTrade,
    config: &MarginConfig,
) -> Result<MarginCheckResult, MarginError> {
    account.validate()?;
    trade.validate()?;
    config.validate()?;
    if trade.leverage > config.max_leverage {
        return Err(MarginError::InvalidLeverage);
    }

    let initial = trade.required_initial_margin()?;
    let buffered = ensure_finite(
        initial * (1.0 + config.safety_buffer_rate),
        "buffered_required_margin",
    )?;
    let maintenance = trade.required_maintenance_margin(config)?;
    let free_before = ensure_finite(account.free_margin(), "free_margin_before")?;
    let used_after = ensure_finite(account.used_margin + initial, "used_margin_after")?;
    let maintenance_after = ensure_finite(
        account.maintenance_margin + maintenance,
        "maintenance_margin_after",
    )?;
    let free_after = ensure_finite(account.equity - used_after, "free_margin_after")?;
    let level_after = margin_level_percent(account.equity, used_after);
    let shortfall = (buffered - free_before).max(0.0);
    let max_affordable =
        max_notional_for_free_margin(free_before, trade.leverage, config.safety_buffer_rate)?;

    let status = if account.equity < maintenance_after {
        MarginCheckStatus::BelowMaintenanceMargin
    } else if shortfall > 0.0 {
        MarginCheckStatus::InsufficientFreeMargin
    } else if level_after.is_some_and(|level| level < config.min_margin_level_percent) {
        MarginCheckStatus::MarginLevelTooLow
    } else {
        MarginCheckStatus::Approved
    };

    Ok(MarginCheckResult {
        status,
        required_initial_margin: initial,
        buffered_required_margin: buffered,
        required_maintenance_margin: maintenance,
        free_margin_before: free_before,
        free_margin_after: free_after,
        used_margin_after: used_after,
        maintenance_margin_after: maintenance_after,
        margin_level_after_percent: level_after,
        shortfall,
        max_affordable_notional: max_affordable,
    })
}

/// Checks a sequence of trades, applying each approved trade to the account.
///
/// Trades are evaluated in order. An approved trade locks its initial and
/// maintenance margin before the next trade is checked; a rejected trade
/// leaves the simulated account unchanged, so later smaller trades can still
/// be approved. An empty slice yields an empty result vector.
pub fn check_margin_batch(
    account: &MarginAccount,
    trades: &[ProposedTrade],
    config: &MarginConfig,
) -> Result<Vec<MarginCheckResult>, MarginError> {
    account.validate()?;
    config.validate()?;
    let mut simulated = *account;
    let mut results = Vec::with_capacity(trades.len());
    for trade in trades {
        let result = check_margin(&simulated, trade, config)?;
        if result.is_approved() {
            simulated.used_margin = result.used_margin_after;
            simulated.maintenance_margin = result.maintenance_margin_after;
        }
        results.push(result);
    }
    Ok(results)
}

fn ensure_finite(value: f64, field: &'static str) -> Result<f64, MarginError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(MarginError::NonFinite { field })
    }
}

fn ensure_non_negative(value: f64, field: &'static str) -> Result<f64, MarginError> {
    ensure_finite(value, field)?;
    if value < 0.0 {
        return Err(MarginError::Negative { field });
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    fn account() -> MarginAccount {
        MarginAccount::new(10_000.0, 2_000.0, 100.0).expect("valid account")
    }

    #[test]
    fn approves_trade_within_free_margin() {
        let config = MarginConfig::default();
        let trade = ProposedTrade::new(20_000.0, 5.0).expect("valid trade");
        let result = check_margin(&account(), &trade, &config).expect("check succeeds");
        assert!(result.is_approved());
        assert_close(result.required_initial_margin, 4_000.0);
        assert_close(result.buffered_required_margin, 4_400.0);
        assert_close(result.free_margin_before, 8_000.0);
        assert_close(result.free_margin_after, 4_000.0);
        assert_close(result.used_margin_after, 6_000.0);
        assert_close(result.required_maintenance_margin, 100.0);
        assert_close(result.shortfall, 0.0);
        let level = result.margin_level_after_percent.expect("level present");
        assert!((level - 166.666_666_7).abs() < 1e-6);
    }

    #[test]
    fn rejects_trade_exceeding_free_margin_with_shortfall() {
        let config = MarginConfig::default();
        let trade = ProposedTrade::new(50_000.0, 5.0).expect("valid trade");
        let result = check_margin(&account(), &trade, &config).expect("check succeeds");
        assert_eq!(result.status, MarginCheckStatus::InsufficientFreeMargin);
        assert!(result.is_rejected());
        // Buffered requirement is 11_000 against 8_000 free margin.
        assert_close(result.shortfall, 3_000.0);
        assert_close(result.max_affordable_notional, 8_000.0 / 1.1 * 5.0);
    }

    #[test]
    fn safety_buffer_can_reject_an_otherwise_affordable_trade() {
        let config = MarginConfig::new(5.0, 0.005, 0.50, 100.0).expect("valid config");
        // Raw initial margin 8_000 exactly equals free margin, but the 50%
        // buffer raises the requirement to 12_000.
        let trade = ProposedTrade::new(40_000.0, 5.0).expect("valid trade");
        let result = check_margin(&account(), &trade, &config).expect("check succeeds");
        assert_eq!(result.status, MarginCheckStatus::InsufficientFreeMargin);
        assert_close(result.shortfall, 4_000.0);
    }

    #[test]
    fn rejects_when_margin_level_would_fall_too_low() {
        let config = MarginConfig::new(5.0, 0.005, 0.0, 200.0).expect("valid config");
        let trade = ProposedTrade::new(20_000.0, 5.0).expect("valid trade");
        let result = check_margin(&account(), &trade, &config).expect("check succeeds");
        // Free margin suffices, but level after is about 166.7% < 200%.
        assert_eq!(result.status, MarginCheckStatus::MarginLevelTooLow);
    }

    #[test]
    fn rejects_account_below_maintenance_margin() {
        let config = MarginConfig::default();
        let weak = MarginAccount::new(50.0, 40.0, 100.0).expect("valid account");
        let trade = ProposedTrade::new(0.0, 1.0).expect("valid trade");
        let result = check_margin(&weak, &trade, &config).expect("check succeeds");
        assert_eq!(result.status, MarginCheckStatus::BelowMaintenanceMargin);
        assert!(weak.maintenance_buffer() < 0.0);
    }

    #[test]
    fn zero_notional_trade_is_approved_for_healthy_account() {
        let config = MarginConfig::default();
        let trade = ProposedTrade::new(0.0, 1.0).expect("valid trade");
        let result = check_margin(&account(), &trade, &config).expect("check succeeds");
        assert!(result.is_approved());
        assert_close(result.required_initial_margin, 0.0);
        assert_close(result.free_margin_after, result.free_margin_before);
    }

    #[test]
    fn batch_applies_approved_trades_and_skips_rejected_ones() {
        let config = MarginConfig::new(5.0, 0.005, 0.0, 100.0).expect("valid config");
        let trades = [
            ProposedTrade::new(25_000.0, 5.0).expect("valid trade"),
            ProposedTrade::new(25_000.0, 5.0).expect("valid trade"),
            ProposedTrade::new(10_000.0, 5.0).expect("valid trade"),
        ];
        let results = check_margin_batch(&account(), &trades, &config).expect("batch succeeds");
        assert_eq!(results.len(), 3);
        assert!(results[0].is_approved());
        assert_eq!(
            results[1].status,
            MarginCheckStatus::InsufficientFreeMargin
        );
        assert!(results[2].is_approved());
        assert_close(results[2].used_margin_after, 9_000.0);
    }

    #[test]
    fn empty_batch_and_no_used_margin_are_handled() {
        let config = MarginConfig::default();
        let empty = check_margin_batch(&account(), &[], &config).expect("batch succeeds");
        assert!(empty.is_empty());
        let flat = MarginAccount::new(1_000.0, 0.0, 0.0).expect("valid account");
        assert!(flat.margin_level_percent().is_none());
        assert_close(margin_call_amount(&flat, &config).expect("call amount"), 0.0);
    }

    #[test]
    fn margin_call_amount_restores_minimum_level() {
        let config = MarginConfig::default();
        let strained = MarginAccount::new(1_200.0, 1_000.0, 50.0).expect("valid account");
        // Target equity at 150% of 1_000 used margin is 1_500.
        assert_close(
            margin_call_amount(&strained, &config).expect("call amount"),
            300.0,
        );
        assert_close(
            margin_call_amount(&account(), &config).expect("call amount"),
            0.0,
        );
    }

    #[test]
    fn invalid_inputs_are_errors_not_panics() {
        let config = MarginConfig::default();
        assert!(ProposedTrade::new(-1.0, 2.0).is_err());
        assert!(ProposedTrade::new(1_000.0, 0.5).is_err());
        assert!(ProposedTrade::new(f64::NAN, 2.0).is_err());
        assert!(MarginAccount::new(1_000.0, -1.0, 0.0).is_err());
        assert!(MarginConfig::new(0.5, 0.005, 0.1, 150.0).is_err());
        assert!(MarginConfig::new(5.0, 1.5, 0.1, 150.0).is_err());
        let over_leveraged = ProposedTrade::new(1_000.0, 10.0).expect("valid trade");
        assert_eq!(
            check_margin(&account(), &over_leveraged, &config),
            Err(MarginError::InvalidLeverage)
        );
        assert!(required_initial_margin(f64::INFINITY, 2.0).is_err());
        assert_close(
            max_notional_for_free_margin(-100.0, 5.0, 0.1).expect("max notional"),
            0.0,
        );
    }
}
