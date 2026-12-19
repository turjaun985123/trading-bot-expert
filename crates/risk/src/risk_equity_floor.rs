//! Equity floor halt guard.
//!
//! Pure, standalone risk logic: trading must halt when account equity drops
//! strictly below a configured percentage of its starting equity. For
//! example, a starting equity of `10_000.0` with a floor of `80.0` percent
//! halts below `8_000.0`. Equity exactly at the floor has not breached it.
//!
//! The guard fails closed: non-finite equity, non-positive equity, and an
//! invalid configuration all produce a halt rather than an allowance. By
//! default a confirmed halt latches, so a later recovery does not silently
//! resume trading; an explicit reset is required. An optional warning band
//! above the floor and an optional number of consecutive breach ticks give
//! callers an early signal without weakening the floor itself.
//!
//! This module performs no network or file I/O and places no orders. It
//! only answers whether a caller may continue, should be warned, or must
//! halt. It makes no claim about profitability or strategy accuracy.

use std::fmt;

/// Configuration for an [`EquityFloorGuard`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquityFloorConfig {
    /// Equity at the start of the session or mandate, in account currency.
    pub starting_equity: f64,
    /// Floor as a percentage of starting equity, in `(0.0, 100.0]`.
    pub floor_percent: f64,
    /// Warning level as a percentage of starting equity. Must be at least
    /// `floor_percent` and at most `100.0`. Set it equal to the floor to
    /// disable the warning band.
    pub warn_percent: f64,
    /// Consecutive ticks below the floor required to confirm a halt.
    /// `1` halts on the first breach. Must be at least `1`.
    pub required_breach_ticks: u32,
    /// When `true`, a confirmed halt stays in force until [`EquityFloorGuard::reset`]
    /// is called, even if equity recovers above the floor.
    pub latch_halt: bool,
}

impl EquityFloorConfig {
    /// Creates a validated configuration with one-tick confirmation and a
    /// latching halt.
    pub fn try_new(
        starting_equity: f64,
        floor_percent: f64,
        warn_percent: f64,
    ) -> Result<Self, EquityFloorError> {
        let config = Self {
            starting_equity,
            floor_percent,
            warn_percent,
            required_breach_ticks: 1,
            latch_halt: true,
        };
        config.validate()?;
        Ok(config)
    }

    /// Returns a copy requiring `ticks` consecutive breaches to halt.
    pub fn with_required_breach_ticks(mut self, ticks: u32) -> Self {
        self.required_breach_ticks = ticks;
        self
    }

    /// Returns a copy with the given latch behaviour.
    pub fn with_latch_halt(mut self, latch_halt: bool) -> Self {
        self.latch_halt = latch_halt;
        self
    }

    /// Validates every field, returning the first problem found.
    pub fn validate(&self) -> Result<(), EquityFloorError> {
        if !self.starting_equity.is_finite() {
            return Err(EquityFloorError::NonFiniteStartingEquity);
        }
        if self.starting_equity <= 0.0 {
            return Err(EquityFloorError::NonPositiveStartingEquity);
        }
        if !self.floor_percent.is_finite()
            || self.floor_percent <= 0.0
            || self.floor_percent > 100.0
        {
            return Err(EquityFloorError::InvalidFloorPercent);
        }
        if !self.warn_percent.is_finite() || self.warn_percent <= 0.0 || self.warn_percent > 100.0 {
            return Err(EquityFloorError::InvalidWarnPercent);
        }
        if self.warn_percent < self.floor_percent {
            return Err(EquityFloorError::WarnBelowFloor);
        }
        if self.required_breach_ticks == 0 {
            return Err(EquityFloorError::InvalidRequiredBreachTicks);
        }
        Ok(())
    }

    /// Absolute equity value of the floor. Returns `0.0` for an invalid
    /// configuration instead of panicking.
    pub fn floor_value(&self) -> f64 {
        floor_value(self.starting_equity, self.floor_percent)
    }

    /// Absolute equity value of the warning level. Returns `0.0` for an
    /// invalid configuration instead of panicking.
    pub fn warn_value(&self) -> f64 {
        floor_value(self.starting_equity, self.warn_percent)
    }
}

impl Default for EquityFloorConfig {
    /// A conservative placeholder: `10_000.0` start, halt below 80 percent,
    /// warn below 90 percent. Callers should set their real starting equity.
    fn default() -> Self {
        Self {
            starting_equity: 10_000.0,
            floor_percent: 80.0,
            warn_percent: 90.0,
            required_breach_ticks: 1,
            latch_halt: true,
        }
    }
}

/// Why a configuration was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquityFloorError {
    /// Starting equity was NaN or infinite.
    NonFiniteStartingEquity,
    /// Starting equity was zero or negative.
    NonPositiveStartingEquity,
    /// Floor percent was non-finite or outside `(0.0, 100.0]`.
    InvalidFloorPercent,
    /// Warn percent was non-finite or outside `(0.0, 100.0]`.
    InvalidWarnPercent,
    /// Warn percent was below the floor percent.
    WarnBelowFloor,
    /// Required breach ticks was zero.
    InvalidRequiredBreachTicks,
}

impl fmt::Display for EquityFloorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::NonFiniteStartingEquity => "starting equity must be finite",
            Self::NonPositiveStartingEquity => "starting equity must be positive",
            Self::InvalidFloorPercent => "floor percent must be in (0.0, 100.0]",
            Self::InvalidWarnPercent => "warn percent must be in (0.0, 100.0]",
            Self::WarnBelowFloor => "warn percent must not be below floor percent",
            Self::InvalidRequiredBreachTicks => "required breach ticks must be at least 1",
        };
        f.write_str(message)
    }
}

impl std::error::Error for EquityFloorError {}

/// Why the guard halted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquityFloorHaltReason {
    /// Equity dropped below the floor for the required number of ticks.
    BelowFloor,
    /// Equity was zero or negative.
    NonPositiveEquity,
    /// Equity was NaN or infinite, so its true value is unknown.
    InvalidEquity,
    /// The guard was built from an invalid configuration.
    InvalidConfiguration,
}

/// The guard's answer for one equity observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquityFloorDecision {
    /// Equity is at or above the warning level; trading may continue.
    Allow,
    /// Equity is below the warning level but not below the floor.
    Warn,
    /// Equity is below the floor but the required consecutive breach ticks
    /// have not yet been reached. Callers should treat this as a strong
    /// warning and must not assume the halt will be avoided.
    PendingHalt,
    /// The floor is breached (or equity is invalid); trading must halt now.
    Halt,
    /// A latched halt from an earlier breach is still in force.
    AlreadyHalted,
}

impl EquityFloorDecision {
    /// Returns `true` when trading must not continue.
    pub fn is_halt(&self) -> bool {
        matches!(self, Self::Halt | Self::AlreadyHalted)
    }

    /// Returns `true` when trading may continue, possibly with caution.
    pub fn allows_trading(&self) -> bool {
        matches!(self, Self::Allow | Self::Warn | Self::PendingHalt)
    }
}

/// A point-in-time view of equity relative to the floor. All values are
/// finite; invalid inputs are reported as `0.0` percentages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquityFloorSnapshot {
    /// The equity that was evaluated, as supplied by the caller.
    pub equity: f64,
    /// Starting equity the percentages are measured against.
    pub starting_equity: f64,
    /// Absolute floor value.
    pub floor_value: f64,
    /// Absolute warning value.
    pub warn_value: f64,
    /// Equity as a percentage of starting equity (`100.0` at the start).
    pub percent_of_start: f64,
    /// `equity - floor_value`; negative once the floor is breached.
    pub distance_to_floor: f64,
    /// `percent_of_start - floor_percent`, in percentage points.
    pub distance_percent_points: f64,
    /// Loss from the start as a percentage; `0.0` at or above the start.
    pub drawdown_from_start_percent: f64,
    /// Headroom above the floor as a percentage of the floor value.
    pub headroom_percent_of_floor: f64,
    /// Whether equity is strictly below the floor (fail-closed on invalid
    /// equity).
    pub below_floor: bool,
    /// Whether equity is in the warning band: below warn, not below floor.
    pub in_warn_band: bool,
}

/// The result of evaluating one equity observation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquityFloorEvaluation {
    /// What the caller should do.
    pub decision: EquityFloorDecision,
    /// Equity relative to the floor at this observation.
    pub snapshot: EquityFloorSnapshot,
    /// Consecutive ticks spent below the floor, including this one.
    pub breach_streak: u32,
    /// Why the guard is halted, if it is.
    pub halt_reason: Option<EquityFloorHaltReason>,
}

/// Stateful equity floor guard. Feed it each new equity value with
/// [`EquityFloorGuard::evaluate`] and honour the returned decision.
#[derive(Debug, Clone, PartialEq)]
pub struct EquityFloorGuard {
    /// The configuration in force.
    pub config: EquityFloorConfig,
    /// Whether a halt is currently in force.
    pub halted: bool,
    /// Why the guard halted, if it has.
    pub halt_reason: Option<EquityFloorHaltReason>,
    /// Consecutive ticks below the floor.
    pub breach_streak: u32,
    /// Total observations evaluated since construction or reset.
    pub checks: u64,
    /// Most recent finite equity observed, if any.
    pub last_equity: Option<f64>,
    /// Lowest finite equity observed, if any.
    pub min_equity: Option<f64>,
    /// Highest finite equity observed, if any.
    pub max_equity: Option<f64>,
}

impl EquityFloorGuard {
    /// Creates a guard from a validated configuration.
    pub fn try_new(config: EquityFloorConfig) -> Result<Self, EquityFloorError> {
        config.validate()?;
        Ok(Self::from_valid_config(config))
    }

    /// Creates a guard without panicking on a bad configuration: an invalid
    /// configuration yields a guard that is already halted (fail-closed).
    pub fn new(config: EquityFloorConfig) -> Self {
        if config.validate().is_ok() {
            Self::from_valid_config(config)
        } else {
            let mut guard = Self::from_valid_config(EquityFloorConfig::default());
            guard.config = config;
            guard.halted = true;
            guard.halt_reason = Some(EquityFloorHaltReason::InvalidConfiguration);
            guard
        }
    }

    fn from_valid_config(config: EquityFloorConfig) -> Self {
        Self {
            config,
            halted: false,
            halt_reason: None,
            breach_streak: 0,
            checks: 0,
            last_equity: None,
            min_equity: None,
            max_equity: None,
        }
    }

    /// Absolute floor value under the current configuration.
    pub fn floor_value(&self) -> f64 {
        self.config.floor_value()
    }

    /// Absolute warning value under the current configuration.
    pub fn warn_value(&self) -> f64 {
        self.config.warn_value()
    }

    /// Whether a halt is currently in force.
    pub fn is_halted(&self) -> bool {
        self.halted
    }

    /// Computes a snapshot for `equity` without changing guard state.
    pub fn snapshot_for(&self, equity: f64) -> EquityFloorSnapshot {
        snapshot_for(&self.config, equity)
    }

    /// Snapshot for the last observed equity, or for the starting equity
    /// before any observation.
    pub fn current_snapshot(&self) -> EquityFloorSnapshot {
        self.snapshot_for(self.last_equity.unwrap_or(self.config.starting_equity))
    }

    /// Evaluates one equity observation and updates the guard.
    ///
    /// Non-finite or non-positive equity halts immediately, regardless of
    /// the configured breach-tick requirement, because the account state
    /// cannot be trusted. A latched halt reports
    /// [`EquityFloorDecision::AlreadyHalted`] until [`Self::reset`].
    pub fn evaluate(&mut self, equity: f64) -> EquityFloorEvaluation {
        self.checks = self.checks.saturating_add(1);
        let snapshot = self.snapshot_for(equity);

        if equity.is_finite() {
            self.last_equity = Some(equity);
            self.min_equity = Some(match self.min_equity {
                Some(current) => current.min(equity),
                None => equity,
            });
            self.max_equity = Some(match self.max_equity {
                Some(current) => current.max(equity),
                None => equity,
            });
        }

        if self.halted && self.config.latch_halt {
            return self.evaluation(EquityFloorDecision::AlreadyHalted, snapshot);
        }

        if !equity.is_finite() {
            return self.halt(EquityFloorHaltReason::InvalidEquity, snapshot);
        }
        if equity <= 0.0 {
            return self.halt(EquityFloorHaltReason::NonPositiveEquity, snapshot);
        }

        if snapshot.below_floor {
            self.breach_streak = self.breach_streak.saturating_add(1);
            if self.breach_streak >= self.config.required_breach_ticks {
                return self.halt(EquityFloorHaltReason::BelowFloor, snapshot);
            }
            return self.evaluation(EquityFloorDecision::PendingHalt, snapshot);
        }

        self.breach_streak = 0;
        if !self.config.latch_halt {
            self.halted = false;
            self.halt_reason = None;
        }
        let decision = if snapshot.in_warn_band {
            EquityFloorDecision::Warn
        } else {
            EquityFloorDecision::Allow
        };
        self.evaluation(decision, snapshot)
    }

    fn halt(
        &mut self,
        reason: EquityFloorHaltReason,
        snapshot: EquityFloorSnapshot,
    ) -> EquityFloorEvaluation {
        self.halted = true;
        self.halt_reason = Some(reason);
        self.evaluation(EquityFloorDecision::Halt, snapshot)
    }

    fn evaluation(
        &self,
        decision: EquityFloorDecision,
        snapshot: EquityFloorSnapshot,
    ) -> EquityFloorEvaluation {
        EquityFloorEvaluation {
            decision,
            snapshot,
            breach_streak: self.breach_streak,
            halt_reason: self.halt_reason,
        }
    }

    /// Clears any halt, breach streak, and observation history, keeping the
    /// configuration. This is the only way out of a latched halt, and
    /// callers should require an explicit human or policy decision first.
    /// A guard built from an invalid configuration stays halted.
    pub fn reset(&mut self) {
        self.breach_streak = 0;
        self.checks = 0;
        self.last_equity = None;
        self.min_equity = None;
        self.max_equity = None;
        if self.config.validate().is_ok() {
            self.halted = false;
            self.halt_reason = None;
        } else {
            self.halted = true;
            self.halt_reason = Some(EquityFloorHaltReason::InvalidConfiguration);
        }
    }

    /// Starts a fresh mandate at a new starting equity and resets the guard.
    /// On error the guard is left unchanged.
    pub fn reset_with_starting_equity(
        &mut self,
        starting_equity: f64,
    ) -> Result<(), EquityFloorError> {
        let mut config = self.config;
        config.starting_equity = starting_equity;
        config.validate()?;
        self.config = config;
        self.reset();
        Ok(())
    }
}

impl Default for EquityFloorGuard {
    fn default() -> Self {
        Self::from_valid_config(EquityFloorConfig::default())
    }
}

/// Absolute floor value for a starting equity and floor percent. Returns
/// `0.0` when either input is invalid instead of panicking.
pub fn floor_value(starting_equity: f64, floor_percent: f64) -> f64 {
    if !starting_equity.is_finite()
        || starting_equity <= 0.0
        || !floor_percent.is_finite()
        || floor_percent <= 0.0
    {
        return 0.0;
    }
    let value = starting_equity * floor_percent / 100.0;
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// Equity as a percentage of starting equity. Returns `0.0` for invalid
/// inputs instead of panicking or dividing by zero.
pub fn percent_of_start(equity: f64, starting_equity: f64) -> f64 {
    if !equity.is_finite() || !starting_equity.is_finite() || starting_equity <= 0.0 {
        return 0.0;
    }
    let percent = equity / starting_equity * 100.0;
    if percent.is_finite() {
        percent
    } else {
        0.0
    }
}

/// Whether equity is strictly below the floor. Fails closed: invalid equity
/// or an invalid floor definition counts as below the floor.
pub fn is_below_floor(equity: f64, starting_equity: f64, floor_percent: f64) -> bool {
    if !equity.is_finite() || equity <= 0.0 {
        return true;
    }
    let floor = floor_value(starting_equity, floor_percent);
    if floor <= 0.0 {
        return true;
    }
    equity < floor
}

/// Signed distance from equity to the floor; negative below the floor.
pub fn distance_to_floor(equity: f64, starting_equity: f64, floor_percent: f64) -> f64 {
    if !equity.is_finite() {
        return 0.0;
    }
    equity - floor_value(starting_equity, floor_percent)
}

/// Percentage gain from current equity needed to climb back to the floor.
/// Returns `Some(0.0)` at or above the floor and `None` when recovery
/// cannot be expressed (non-positive or invalid equity, invalid floor).
pub fn required_recovery_percent(
    equity: f64,
    starting_equity: f64,
    floor_percent: f64,
) -> Option<f64> {
    let floor = floor_value(starting_equity, floor_percent);
    if !equity.is_finite() || equity <= 0.0 || floor <= 0.0 {
        return None;
    }
    if equity >= floor {
        return Some(0.0);
    }
    let needed = (floor - equity) / equity * 100.0;
    if needed.is_finite() {
        Some(needed)
    } else {
        None
    }
}

/// Builds a snapshot for `equity` under `config` without any state.
pub fn snapshot_for(config: &EquityFloorConfig, equity: f64) -> EquityFloorSnapshot {
    let floor = config.floor_value();
    let warn = config.warn_value();
    let percent = percent_of_start(equity, config.starting_equity);
    let finite_equity = if equity.is_finite() { equity } else { 0.0 };
    let headroom = if floor > 0.0 && equity.is_finite() {
        (equity - floor) / floor * 100.0
    } else {
        0.0
    };
    let headroom = if headroom.is_finite() { headroom } else { 0.0 };
    let below = is_below_floor(equity, config.starting_equity, config.floor_percent);
    EquityFloorSnapshot {
        equity,
        starting_equity: config.starting_equity,
        floor_value: floor,
        warn_value: warn,
        percent_of_start: percent,
        distance_to_floor: finite_equity - floor,
        distance_percent_points: percent - config.floor_percent,
        drawdown_from_start_percent: (100.0 - percent).max(0.0),
        headroom_percent_of_floor: headroom,
        below_floor: below,
        in_warn_band: !below && equity.is_finite() && warn > floor && equity < warn,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    fn guard() -> EquityFloorGuard {
        let config =
            EquityFloorConfig::try_new(10_000.0, 80.0, 90.0).expect("test config is valid");
        EquityFloorGuard::try_new(config).expect("test config is valid")
    }

    #[test]
    fn floor_value_and_percent_math() {
        approx(floor_value(10_000.0, 80.0), 8_000.0);
        approx(floor_value(2_500.0, 75.0), 1_875.0);
        approx(percent_of_start(8_000.0, 10_000.0), 80.0);
        approx(percent_of_start(12_000.0, 10_000.0), 120.0);
        approx(distance_to_floor(8_500.0, 10_000.0, 80.0), 500.0);
        approx(distance_to_floor(7_500.0, 10_000.0, 80.0), -500.0);
    }

    #[test]
    fn allows_above_warn_and_warns_in_band() {
        let mut guard = guard();
        let ok = guard.evaluate(9_500.0);
        assert_eq!(ok.decision, EquityFloorDecision::Allow);
        assert!(ok.decision.allows_trading());
        assert!(!ok.decision.is_halt());

        let warned = guard.evaluate(8_500.0);
        assert_eq!(warned.decision, EquityFloorDecision::Warn);
        assert!(warned.snapshot.in_warn_band);
        assert!(!warned.snapshot.below_floor);
        approx(warned.snapshot.percent_of_start, 85.0);
        approx(warned.snapshot.drawdown_from_start_percent, 15.0);
        assert!(!guard.is_halted());
    }

    #[test]
    fn exactly_at_floor_does_not_breach_but_below_halts() {
        let mut guard = guard();
        let at_floor = guard.evaluate(8_000.0);
        assert_ne!(at_floor.decision, EquityFloorDecision::Halt);
        assert!(!at_floor.snapshot.below_floor);

        let breached = guard.evaluate(7_999.99);
        assert_eq!(breached.decision, EquityFloorDecision::Halt);
        assert!(breached.decision.is_halt());
        assert_eq!(
            breached.halt_reason,
            Some(EquityFloorHaltReason::BelowFloor)
        );
        assert!(guard.is_halted());
    }

    #[test]
    fn halt_latches_until_explicit_reset() {
        let mut guard = guard();
        assert_eq!(guard.evaluate(7_000.0).decision, EquityFloorDecision::Halt);
        // Recovery alone must not resume trading.
        let recovered = guard.evaluate(11_000.0);
        assert_eq!(recovered.decision, EquityFloorDecision::AlreadyHalted);
        assert!(guard.is_halted());

        guard.reset();
        assert!(!guard.is_halted());
        assert_eq!(
            guard.evaluate(11_000.0).decision,
            EquityFloorDecision::Allow
        );
    }

    #[test]
    fn non_latching_guard_clears_on_recovery() {
        let config = EquityFloorConfig::try_new(10_000.0, 80.0, 90.0)
            .expect("valid")
            .with_latch_halt(false);
        let mut guard = EquityFloorGuard::try_new(config).expect("valid");
        assert_eq!(guard.evaluate(7_000.0).decision, EquityFloorDecision::Halt);
        assert_eq!(guard.evaluate(9_500.0).decision, EquityFloorDecision::Allow);
        assert!(!guard.is_halted());
        assert_eq!(guard.halt_reason, None);
    }

    #[test]
    fn breach_ticks_require_consecutive_breaches() {
        let config = EquityFloorConfig::try_new(10_000.0, 80.0, 90.0)
            .expect("valid")
            .with_required_breach_ticks(3);
        let mut guard = EquityFloorGuard::try_new(config).expect("valid");

        let first = guard.evaluate(7_900.0);
        assert_eq!(first.decision, EquityFloorDecision::PendingHalt);
        assert_eq!(first.breach_streak, 1);
        // A tick back above the floor resets the streak.
        assert_eq!(guard.evaluate(8_100.0).decision, EquityFloorDecision::Warn);
        assert_eq!(guard.breach_streak, 0);

        assert_eq!(
            guard.evaluate(7_900.0).decision,
            EquityFloorDecision::PendingHalt
        );
        assert_eq!(
            guard.evaluate(7_800.0).decision,
            EquityFloorDecision::PendingHalt
        );
        let third = guard.evaluate(7_700.0);
        assert_eq!(third.decision, EquityFloorDecision::Halt);
        assert_eq!(third.breach_streak, 3);
    }

    #[test]
    fn invalid_equity_fails_closed() {
        for equity in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut guard = guard();
            let result = guard.evaluate(equity);
            assert_eq!(result.decision, EquityFloorDecision::Halt);
            assert_eq!(
                result.halt_reason,
                Some(EquityFloorHaltReason::InvalidEquity)
            );
            assert!(result.snapshot.below_floor);
        }
        for equity in [0.0, -250.0] {
            let mut guard = guard();
            let result = guard.evaluate(equity);
            assert_eq!(result.decision, EquityFloorDecision::Halt);
            assert_eq!(
                result.halt_reason,
                Some(EquityFloorHaltReason::NonPositiveEquity)
            );
        }
        assert!(is_below_floor(f64::NAN, 10_000.0, 80.0));
        assert!(is_below_floor(9_000.0, 0.0, 80.0));
        assert!(!is_below_floor(8_000.0, 10_000.0, 80.0));
    }

    #[test]
    fn invalid_configuration_is_rejected_and_guard_fails_closed() {
        assert_eq!(
            EquityFloorConfig::try_new(f64::NAN, 80.0, 90.0),
            Err(EquityFloorError::NonFiniteStartingEquity)
        );
        assert_eq!(
            EquityFloorConfig::try_new(0.0, 80.0, 90.0),
            Err(EquityFloorError::NonPositiveStartingEquity)
        );
        assert_eq!(
            EquityFloorConfig::try_new(10_000.0, 0.0, 90.0),
            Err(EquityFloorError::InvalidFloorPercent)
        );
        assert_eq!(
            EquityFloorConfig::try_new(10_000.0, 101.0, 101.0),
            Err(EquityFloorError::InvalidFloorPercent)
        );
        assert_eq!(
            EquityFloorConfig::try_new(10_000.0, 80.0, 70.0),
            Err(EquityFloorError::WarnBelowFloor)
        );

        let bad = EquityFloorConfig {
            required_breach_ticks: 0,
            ..EquityFloorConfig::default()
        };
        assert_eq!(
            EquityFloorGuard::try_new(bad).err(),
            Some(EquityFloorError::InvalidRequiredBreachTicks)
        );
        let mut guard = EquityFloorGuard::new(bad);
        assert!(guard.is_halted());
        assert_eq!(
            guard.evaluate(50_000.0).decision,
            EquityFloorDecision::AlreadyHalted
        );
        guard.reset();
        assert!(guard.is_halted(), "invalid config must stay halted");
    }

    #[test]
    fn snapshot_and_recovery_helpers() {
        let guard = guard();
        let snapshot = guard.snapshot_for(7_200.0);
        approx(snapshot.floor_value, 8_000.0);
        approx(snapshot.warn_value, 9_000.0);
        approx(snapshot.percent_of_start, 72.0);
        approx(snapshot.distance_to_floor, -800.0);
        approx(snapshot.distance_percent_points, -8.0);
        approx(snapshot.headroom_percent_of_floor, -10.0);
        assert!(snapshot.below_floor);
        assert!(!snapshot.in_warn_band);

        // From 7_200 back to the 8_000 floor needs about an 11.11% gain.
        let needed =
            required_recovery_percent(7_200.0, 10_000.0, 80.0).expect("recovery is expressible");
        assert!((needed - 11.111_111).abs() < 1e-6, "got {needed}");
        approx(
            required_recovery_percent(9_000.0, 10_000.0, 80.0).expect("above floor"),
            0.0,
        );
        assert_eq!(required_recovery_percent(0.0, 10_000.0, 80.0), None);
        assert_eq!(required_recovery_percent(f64::NAN, 10_000.0, 80.0), None);
    }

    #[test]
    fn tracks_extremes_and_reset_with_new_start() {
        let mut guard = guard();
        guard.evaluate(10_500.0);
        guard.evaluate(9_200.0);
        guard.evaluate(9_800.0);
        assert_eq!(guard.checks, 3);
        approx(guard.max_equity.expect("observed"), 10_500.0);
        approx(guard.min_equity.expect("observed"), 9_200.0);
        approx(guard.current_snapshot().equity, 9_800.0);

        guard
            .reset_with_starting_equity(5_000.0)
            .expect("valid new start");
        approx(guard.floor_value(), 4_000.0);
        assert_eq!(guard.checks, 0);
        assert_eq!(guard.last_equity, None);
        assert_eq!(guard.evaluate(3_900.0).decision, EquityFloorDecision::Halt);

        // A rejected new start leaves the guard unchanged.
        assert!(guard.reset_with_starting_equity(-1.0).is_err());
        approx(guard.config.starting_equity, 5_000.0);
    }

    #[test]
    fn helpers_never_panic_on_malformed_input() {
        approx(floor_value(f64::NAN, 80.0), 0.0);
        approx(floor_value(10_000.0, f64::INFINITY), 0.0);
        approx(percent_of_start(100.0, 0.0), 0.0);
        approx(distance_to_floor(f64::NAN, 10_000.0, 80.0), 0.0);
        let snapshot = snapshot_for(&EquityFloorConfig::default(), f64::NAN);
        assert!(snapshot.below_floor);
        assert!(snapshot.percent_of_start.is_finite());
        assert!(snapshot.distance_to_floor.is_finite());
    }
}
