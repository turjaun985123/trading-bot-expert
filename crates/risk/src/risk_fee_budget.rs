//! Fee budget tracker: total fees versus a budget expressed as a percent
//! of equity.
//!
//! Pure logic only: no network, file I/O, API keys, or order placement.
//! The tracker aggregates fees actually charged (for example during a
//! deterministic replay or paper session) and compares the running total
//! against `equity * budget_percent_of_equity / 100`. Callers decide what
//! to do when the budget is approached or exceeded; this module only
//! reports the state and answers "would this next fee fit?" questions.
//!
//! All monetary values are in the account's quote currency (for example
//! USDT for BTCUSDT). Invalid inputs (negative, NaN, infinite) never
//! panic: constructors sanitize them and recording methods reject them.

use std::fmt;

/// Default budget: fees may total at most 1% of equity.
pub const DEFAULT_BUDGET_PERCENT_OF_EQUITY: f64 = 1.0;

/// Default warning threshold: warn once 80% of the budget is consumed.
pub const DEFAULT_WARN_FRACTION: f64 = 0.8;

/// Errors returned when recording a fee or building a strict config.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeeBudgetError {
    /// Fee amount was negative, NaN, or infinite.
    InvalidFeeAmount,
    /// Notional used to derive a fee was negative, NaN, or infinite.
    InvalidNotional,
    /// Fee rate percent was negative, NaN, infinite, or above 100.
    InvalidFeeRatePercent,
    /// Budget percent was negative, NaN, infinite, or above 100.
    InvalidBudgetPercent,
    /// Warning fraction was outside `0.0..=1.0` or non-finite.
    InvalidWarnFraction,
}

impl fmt::Display for FeeBudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidFeeAmount => "invalid fee amount",
            Self::InvalidNotional => "invalid notional",
            Self::InvalidFeeRatePercent => "invalid fee rate percent",
            Self::InvalidBudgetPercent => "invalid budget percent of equity",
            Self::InvalidWarnFraction => "invalid warn fraction",
        };
        write!(f, "{message}")
    }
}

impl std::error::Error for FeeBudgetError {}

/// Where the running fee total stands relative to the budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeeBudgetStatus {
    /// Total fees are below the warning threshold.
    WithinBudget,
    /// Total fees reached the warning fraction but not the full budget.
    Warning,
    /// Total fees exceed the budget (or equity is zero with fees paid).
    Exceeded,
}

/// Configuration for a [`FeeBudgetTracker`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeeBudgetConfig {
    /// Maximum total fees allowed, as a percent of equity (`0.0..=100.0`).
    pub budget_percent_of_equity: f64,
    /// Fraction of the budget at which status becomes
    /// [`FeeBudgetStatus::Warning`] (`0.0..=1.0`; `0.0` disables warning
    /// only in the sense that any positive spend warns immediately, so
    /// prefer a value such as `0.8`).
    pub warn_fraction: f64,
}

impl Default for FeeBudgetConfig {
    fn default() -> Self {
        Self {
            budget_percent_of_equity: DEFAULT_BUDGET_PERCENT_OF_EQUITY,
            warn_fraction: DEFAULT_WARN_FRACTION,
        }
    }
}

impl FeeBudgetConfig {
    /// Creates a config, sanitizing out-of-range values by clamping and
    /// replacing non-finite values with the defaults.
    pub fn new(budget_percent_of_equity: f64, warn_fraction: f64) -> Self {
        Self {
            budget_percent_of_equity: sanitize_percent(budget_percent_of_equity),
            warn_fraction: sanitize_fraction(warn_fraction),
        }
    }

    /// Creates a config only from strictly valid values.
    pub fn try_new(
        budget_percent_of_equity: f64,
        warn_fraction: f64,
    ) -> Result<Self, FeeBudgetError> {
        if !budget_percent_of_equity.is_finite()
            || !(0.0..=100.0).contains(&budget_percent_of_equity)
        {
            return Err(FeeBudgetError::InvalidBudgetPercent);
        }
        if !warn_fraction.is_finite() || !(0.0..=1.0).contains(&warn_fraction) {
            return Err(FeeBudgetError::InvalidWarnFraction);
        }
        Ok(Self {
            budget_percent_of_equity,
            warn_fraction,
        })
    }

    /// Budget amount in quote currency for the given equity.
    /// Non-positive or non-finite equity yields a zero budget.
    pub fn budget_amount_for_equity(&self, equity: f64) -> f64 {
        let equity = sanitize_positive(equity);
        let amount = equity * sanitize_percent(self.budget_percent_of_equity) / 100.0;
        if amount.is_finite() {
            amount
        } else {
            f64::MAX
        }
    }
}

/// Point-in-time view of fees versus budget for a given equity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeeBudgetSnapshot {
    /// Equity the snapshot was computed against (sanitized, `>= 0.0`).
    pub equity: f64,
    /// Running total of recorded fees.
    pub total_fees: f64,
    /// Number of fee charges recorded.
    pub trade_count: u64,
    /// Mean fee per recorded charge (`0.0` when none recorded).
    pub average_fee: f64,
    /// Budget amount: `equity * budget_percent_of_equity / 100`.
    pub budget_amount: f64,
    /// `budget_amount - total_fees`; negative once over budget.
    pub remaining: f64,
    /// Total fees as a percent of equity. Infinite when equity is zero
    /// and fees were paid; `0.0` when both are zero.
    pub used_percent_of_equity: f64,
    /// Total fees as a fraction of the budget (`1.0` means fully spent).
    /// Infinite when the budget is zero and fees were paid.
    pub used_fraction_of_budget: f64,
    /// Budget status derived from the fields above.
    pub status: FeeBudgetStatus,
}

impl FeeBudgetSnapshot {
    /// True when total fees exceed the budget.
    pub fn is_exceeded(&self) -> bool {
        self.status == FeeBudgetStatus::Exceeded
    }

    /// True when the warning threshold has been reached.
    pub fn is_warning(&self) -> bool {
        self.status == FeeBudgetStatus::Warning
    }

    /// Remaining budget clamped at zero, for display purposes.
    pub fn remaining_clamped(&self) -> f64 {
        if self.remaining > 0.0 {
            self.remaining
        } else {
            0.0
        }
    }

    /// Amount by which fees exceed the budget (`0.0` when within budget).
    pub fn overage(&self) -> f64 {
        if self.remaining < 0.0 {
            -self.remaining
        } else {
            0.0
        }
    }
}

/// Aggregates recorded fees and compares them with an equity-percent budget.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeeBudgetTracker {
    /// Budget configuration.
    pub config: FeeBudgetConfig,
    /// Running total of recorded fees.
    pub total_fees: f64,
    /// Number of fee charges recorded.
    pub trade_count: u64,
    /// Largest single fee recorded (`0.0` when none recorded).
    pub max_single_fee: f64,
    /// Smallest single fee recorded, if any.
    pub min_single_fee: Option<f64>,
    /// Most recently recorded fee, if any.
    pub last_fee: Option<f64>,
}

impl FeeBudgetTracker {
    /// Creates an empty tracker with the given configuration.
    pub fn new(config: FeeBudgetConfig) -> Self {
        Self {
            config: FeeBudgetConfig::new(config.budget_percent_of_equity, config.warn_fraction),
            total_fees: 0.0,
            trade_count: 0,
            max_single_fee: 0.0,
            min_single_fee: None,
            last_fee: None,
        }
    }

    /// Creates an empty tracker from a budget percent and warn fraction,
    /// sanitizing both values.
    pub fn with_percent(budget_percent_of_equity: f64, warn_fraction: f64) -> Self {
        Self::new(FeeBudgetConfig::new(
            budget_percent_of_equity,
            warn_fraction,
        ))
    }

    /// True when no fee charge has been recorded yet.
    pub fn is_empty(&self) -> bool {
        self.trade_count == 0
    }

    /// Number of fee charges recorded.
    pub fn len(&self) -> u64 {
        self.trade_count
    }

    /// Mean fee per recorded charge (`0.0` when none recorded).
    pub fn average_fee(&self) -> f64 {
        if self.trade_count == 0 {
            0.0
        } else {
            self.total_fees / self.trade_count as f64
        }
    }

    /// Records one fee charge. Zero is accepted (a genuinely free fill);
    /// negative or non-finite amounts are rejected and change nothing.
    /// Returns the new running total on success.
    pub fn record_fee(&mut self, amount: f64) -> Result<f64, FeeBudgetError> {
        if !amount.is_finite() || amount < 0.0 {
            return Err(FeeBudgetError::InvalidFeeAmount);
        }
        let total = self.total_fees + amount;
        self.total_fees = if total.is_finite() { total } else { f64::MAX };
        self.trade_count = self.trade_count.saturating_add(1);
        if amount > self.max_single_fee {
            self.max_single_fee = amount;
        }
        self.min_single_fee = Some(match self.min_single_fee {
            Some(current) if current <= amount => current,
            _ => amount,
        });
        self.last_fee = Some(amount);
        Ok(self.total_fees)
    }

    /// Fee charged on a notional at a rate expressed in percent
    /// (for example `0.1` for a 0.1% taker fee). Returns `None` for
    /// invalid inputs.
    pub fn fee_for_notional(notional: f64, fee_rate_percent: f64) -> Option<f64> {
        if !notional.is_finite() || notional < 0.0 {
            return None;
        }
        if !fee_rate_percent.is_finite() || !(0.0..=100.0).contains(&fee_rate_percent) {
            return None;
        }
        let fee = notional * fee_rate_percent / 100.0;
        if fee.is_finite() {
            Some(fee)
        } else {
            None
        }
    }

    /// Derives a fee from notional and rate percent, then records it.
    /// Returns the recorded fee amount on success.
    pub fn record_fee_for_notional(
        &mut self,
        notional: f64,
        fee_rate_percent: f64,
    ) -> Result<f64, FeeBudgetError> {
        if !notional.is_finite() || notional < 0.0 {
            return Err(FeeBudgetError::InvalidNotional);
        }
        let fee = Self::fee_for_notional(notional, fee_rate_percent)
            .ok_or(FeeBudgetError::InvalidFeeRatePercent)?;
        self.record_fee(fee)?;
        Ok(fee)
    }

    /// Budget amount in quote currency for the given equity.
    pub fn budget_amount_for_equity(&self, equity: f64) -> f64 {
        self.config.budget_amount_for_equity(equity)
    }

    /// Snapshot of total fees versus budget for the given equity.
    pub fn snapshot(&self, equity: f64) -> FeeBudgetSnapshot {
        let equity = sanitize_positive(equity);
        let budget_amount = self.config.budget_amount_for_equity(equity);
        let total_fees = sanitize_positive(self.total_fees);
        let remaining = budget_amount - total_fees;
        let used_percent_of_equity = ratio_percent(total_fees, equity);
        let used_fraction_of_budget = ratio_fraction(total_fees, budget_amount);
        let warn_fraction = sanitize_fraction(self.config.warn_fraction);
        let status = if total_fees > budget_amount {
            FeeBudgetStatus::Exceeded
        } else if total_fees > 0.0 && used_fraction_of_budget >= warn_fraction {
            FeeBudgetStatus::Warning
        } else {
            FeeBudgetStatus::WithinBudget
        };
        FeeBudgetSnapshot {
            equity,
            total_fees,
            trade_count: self.trade_count,
            average_fee: self.average_fee(),
            budget_amount,
            remaining,
            used_percent_of_equity,
            used_fraction_of_budget,
            status,
        }
    }

    /// True when total fees already exceed the budget for this equity.
    pub fn is_exceeded(&self, equity: f64) -> bool {
        self.snapshot(equity).is_exceeded()
    }

    /// True when the warning threshold is reached for this equity.
    pub fn is_warning(&self, equity: f64) -> bool {
        self.snapshot(equity).is_warning()
    }

    /// Remaining budget for this equity; negative once over budget.
    pub fn remaining_for_equity(&self, equity: f64) -> f64 {
        self.snapshot(equity).remaining
    }

    /// True if recording `additional_fee` would push total fees strictly
    /// above the budget for this equity. Invalid additional fees count
    /// as exceeding, so callers fail closed.
    pub fn would_exceed(&self, equity: f64, additional_fee: f64) -> bool {
        if !additional_fee.is_finite() || additional_fee < 0.0 {
            return true;
        }
        let budget_amount = self.config.budget_amount_for_equity(equity);
        let projected = sanitize_positive(self.total_fees) + additional_fee;
        !projected.is_finite() || projected > budget_amount
    }

    /// True if `additional_fee` fits inside the remaining budget.
    pub fn can_afford(&self, equity: f64, additional_fee: f64) -> bool {
        !self.would_exceed(equity, additional_fee)
    }

    /// Snapshot as it would look after recording `additional_fee`,
    /// without mutating the tracker. `None` for an invalid fee.
    pub fn projected_snapshot(
        &self,
        equity: f64,
        additional_fee: f64,
    ) -> Option<FeeBudgetSnapshot> {
        let mut projected = *self;
        projected.record_fee(additional_fee).ok()?;
        Some(projected.snapshot(equity))
    }

    /// How many further charges at the current average fee would fit in
    /// the remaining budget. `None` when no positive average fee exists
    /// yet; `Some(0)` when the budget is already exhausted.
    pub fn headroom_trades_at_average_fee(&self, equity: f64) -> Option<u64> {
        let average = self.average_fee();
        if !average.is_finite() || average <= 0.0 {
            return None;
        }
        let remaining = self.remaining_for_equity(equity);
        if remaining <= 0.0 {
            return Some(0);
        }
        let trades = (remaining / average).floor();
        if !trades.is_finite() || trades >= u64::MAX as f64 {
            Some(u64::MAX)
        } else if trades <= 0.0 {
            Some(0)
        } else {
            Some(trades as u64)
        }
    }

    /// Clears all recorded fees, keeping the configuration.
    pub fn reset(&mut self) {
        self.total_fees = 0.0;
        self.trade_count = 0;
        self.max_single_fee = 0.0;
        self.min_single_fee = None;
        self.last_fee = None;
    }
}

/// Replaces negative or non-finite values with `0.0`.
pub fn sanitize_positive(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Clamps a percent into `0.0..=100.0`; non-finite becomes the default.
pub fn sanitize_percent(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 100.0)
    } else {
        DEFAULT_BUDGET_PERCENT_OF_EQUITY
    }
}

/// Clamps a fraction into `0.0..=1.0`; non-finite becomes the default.
pub fn sanitize_fraction(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        DEFAULT_WARN_FRACTION
    }
}

/// Numerator as a percent of denominator; infinite when the denominator
/// is zero and the numerator is positive, `0.0` when both are zero.
pub fn ratio_percent(numerator: f64, denominator: f64) -> f64 {
    if denominator > 0.0 {
        numerator / denominator * 100.0
    } else if numerator > 0.0 {
        f64::INFINITY
    } else {
        0.0
    }
}

/// Numerator as a fraction of denominator; infinite when the denominator
/// is zero and the numerator is positive, `0.0` when both are zero.
pub fn ratio_fraction(numerator: f64, denominator: f64) -> f64 {
    if denominator > 0.0 {
        numerator / denominator
    } else if numerator > 0.0 {
        f64::INFINITY
    } else {
        0.0
    }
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

    #[test]
    fn budget_is_percent_of_equity() {
        let mut tracker = FeeBudgetTracker::with_percent(1.0, 0.8);
        tracker.record_fee(4.0).expect("valid fee");
        tracker.record_fee(6.0).expect("valid fee");
        let snapshot = tracker.snapshot(2_000.0);
        assert_close(snapshot.budget_amount, 20.0);
        assert_close(snapshot.total_fees, 10.0);
        assert_close(snapshot.remaining, 10.0);
        assert_close(snapshot.used_percent_of_equity, 0.5);
        assert_close(snapshot.used_fraction_of_budget, 0.5);
        assert_eq!(snapshot.status, FeeBudgetStatus::WithinBudget);
        assert_eq!(snapshot.trade_count, 2);
        assert_close(snapshot.average_fee, 5.0);
    }

    #[test]
    fn warning_then_exceeded_transitions() {
        let mut tracker = FeeBudgetTracker::with_percent(2.0, 0.8);
        // Equity 1_000 -> budget 20, warning at 16.
        tracker.record_fee(16.0).expect("valid fee");
        assert!(tracker.is_warning(1_000.0));
        assert!(!tracker.is_exceeded(1_000.0));
        tracker.record_fee(4.0).expect("valid fee");
        // Exactly at budget: warning, not exceeded.
        assert_eq!(tracker.snapshot(1_000.0).status, FeeBudgetStatus::Warning);
        tracker.record_fee(0.01).expect("valid fee");
        let snapshot = tracker.snapshot(1_000.0);
        assert!(snapshot.is_exceeded());
        assert_close(snapshot.overage(), 0.01);
        assert_close(snapshot.remaining_clamped(), 0.0);
    }

    #[test]
    fn would_exceed_and_projected_snapshot_do_not_mutate() {
        let mut tracker = FeeBudgetTracker::with_percent(1.0, 0.8);
        tracker.record_fee(9.0).expect("valid fee");
        // Equity 1_000 -> budget 10, remaining 1.
        assert!(tracker.can_afford(1_000.0, 1.0));
        assert!(tracker.would_exceed(1_000.0, 1.01));
        assert!(tracker.would_exceed(1_000.0, -1.0));
        assert!(tracker.would_exceed(1_000.0, f64::NAN));
        let projected = tracker
            .projected_snapshot(1_000.0, 2.0)
            .expect("valid projection");
        assert!(projected.is_exceeded());
        assert_close(tracker.total_fees, 9.0);
        assert_eq!(tracker.trade_count, 1);
        assert!(tracker.projected_snapshot(1_000.0, f64::INFINITY).is_none());
    }

    #[test]
    fn invalid_fees_are_rejected_without_state_change() {
        let mut tracker = FeeBudgetTracker::default();
        assert!(tracker.is_empty());
        assert_eq!(
            tracker.record_fee(-0.5),
            Err(FeeBudgetError::InvalidFeeAmount)
        );
        assert_eq!(
            tracker.record_fee(f64::NAN),
            Err(FeeBudgetError::InvalidFeeAmount)
        );
        assert_eq!(
            tracker.record_fee(f64::INFINITY),
            Err(FeeBudgetError::InvalidFeeAmount)
        );
        assert!(tracker.is_empty());
        assert_close(tracker.total_fees, 0.0);
        // Zero fee is a legitimate free fill.
        tracker.record_fee(0.0).expect("zero fee");
        assert_eq!(tracker.len(), 1);
        assert_eq!(tracker.last_fee, Some(0.0));
    }

    #[test]
    fn fee_for_notional_uses_rate_percent() {
        // 0.1% of 50_000 notional is 50.
        let fee = FeeBudgetTracker::fee_for_notional(50_000.0, 0.1).expect("valid");
        assert_close(fee, 50.0);
        assert!(FeeBudgetTracker::fee_for_notional(-1.0, 0.1).is_none());
        assert!(FeeBudgetTracker::fee_for_notional(100.0, 101.0).is_none());
        assert!(FeeBudgetTracker::fee_for_notional(f64::NAN, 0.1).is_none());

        let mut tracker = FeeBudgetTracker::with_percent(1.0, 0.8);
        let recorded = tracker
            .record_fee_for_notional(10_000.0, 0.1)
            .expect("valid notional fee");
        assert_close(recorded, 10.0);
        assert_close(tracker.total_fees, 10.0);
        assert_eq!(
            tracker.record_fee_for_notional(-5.0, 0.1),
            Err(FeeBudgetError::InvalidNotional)
        );
        assert_eq!(
            tracker.record_fee_for_notional(100.0, -0.1),
            Err(FeeBudgetError::InvalidFeeRatePercent)
        );
    }

    #[test]
    fn zero_or_invalid_equity_fails_closed() {
        let mut tracker = FeeBudgetTracker::with_percent(1.0, 0.8);
        let empty = tracker.snapshot(0.0);
        assert_eq!(empty.status, FeeBudgetStatus::WithinBudget);
        assert_close(empty.used_percent_of_equity, 0.0);
        tracker.record_fee(1.0).expect("valid fee");
        for equity in [0.0, -100.0, f64::NAN, f64::INFINITY] {
            let snapshot = tracker.snapshot(equity);
            assert!(snapshot.is_exceeded(), "equity {equity}");
            assert!(snapshot.used_percent_of_equity.is_infinite());
            assert!(tracker.would_exceed(equity, 0.0));
        }
    }

    #[test]
    fn aggregates_headroom_and_reset() {
        let mut tracker = FeeBudgetTracker::with_percent(1.0, 0.8);
        assert_eq!(tracker.headroom_trades_at_average_fee(10_000.0), None);
        tracker.record_fee(2.0).expect("valid fee");
        tracker.record_fee(6.0).expect("valid fee");
        tracker.record_fee(4.0).expect("valid fee");
        assert_close(tracker.average_fee(), 4.0);
        assert_close(tracker.max_single_fee, 6.0);
        assert_eq!(tracker.min_single_fee, Some(2.0));
        assert_eq!(tracker.last_fee, Some(4.0));
        // Equity 10_000 -> budget 100, remaining 88, average 4 -> 22 trades.
        assert_eq!(tracker.headroom_trades_at_average_fee(10_000.0), Some(22));
        // Equity 1_000 -> budget 10, already spent 12 -> no headroom.
        assert_eq!(tracker.headroom_trades_at_average_fee(1_000.0), Some(0));
        tracker.reset();
        assert!(tracker.is_empty());
        assert_close(tracker.total_fees, 0.0);
        assert_eq!(tracker.min_single_fee, None);
        assert_eq!(tracker.last_fee, None);
    }

    #[test]
    fn config_sanitizes_and_try_new_validates() {
        let clamped = FeeBudgetConfig::new(250.0, 2.0);
        assert_close(clamped.budget_percent_of_equity, 100.0);
        assert_close(clamped.warn_fraction, 1.0);
        let fallback = FeeBudgetConfig::new(f64::NAN, f64::INFINITY);
        assert_close(
            fallback.budget_percent_of_equity,
            DEFAULT_BUDGET_PERCENT_OF_EQUITY,
        );
        assert_close(fallback.warn_fraction, DEFAULT_WARN_FRACTION);
        assert_eq!(
            FeeBudgetConfig::try_new(-1.0, 0.8),
            Err(FeeBudgetError::InvalidBudgetPercent)
        );
        assert_eq!(
            FeeBudgetConfig::try_new(1.0, 1.5),
            Err(FeeBudgetError::InvalidWarnFraction)
        );
        let strict = FeeBudgetConfig::try_new(0.5, 0.9).expect("valid config");
        assert_close(strict.budget_amount_for_equity(4_000.0), 20.0);
        assert_close(strict.budget_amount_for_equity(-4_000.0), 0.0);
    }
}
