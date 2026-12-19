//! Kill switch state machine for the risk engine.
//!
//! The kill switch is the last line of defence: once tripped it halts all
//! new trading until an operator acknowledges the trip, a cooldown period
//! elapses, and the switch is explicitly reset. Repeated trips inside the
//! configured budget latch the switch, which requires a deliberate forced
//! reset. The module is market-agnostic, uses only `std`, performs no
//! network I/O, and makes no profit or accuracy claims. Time is supplied by
//! the caller as monotonic milliseconds so behaviour is deterministic and
//! testable.

/// Maximum number of transition events retained in the history log.
pub const MAX_HISTORY_EVENTS: usize = 128;

/// Why the kill switch was tripped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KillReason {
    /// An operator pressed the kill switch manually.
    Manual,
    /// Maximum drawdown limit was breached.
    MaxDrawdown,
    /// Daily loss limit was breached.
    DailyLossLimit,
    /// Too many consecutive losing trades.
    ConsecutiveLosses,
    /// Connectivity to the venue was lost.
    ConnectivityLoss,
    /// Market data became stale beyond the allowed age.
    DataStaleness,
    /// Order rejects arrived at an abnormal rate.
    OrderRejectStorm,
    /// A position or exposure limit was breached.
    PositionLimitBreach,
    /// Reason was not classified by the caller.
    Unknown,
}

impl KillReason {
    /// Stable lowercase label for logs and user interfaces.
    pub fn label(self) -> &'static str {
        match self {
            KillReason::Manual => "manual",
            KillReason::MaxDrawdown => "max_drawdown",
            KillReason::DailyLossLimit => "daily_loss_limit",
            KillReason::ConsecutiveLosses => "consecutive_losses",
            KillReason::ConnectivityLoss => "connectivity_loss",
            KillReason::DataStaleness => "data_staleness",
            KillReason::OrderRejectStorm => "order_reject_storm",
            KillReason::PositionLimitBreach => "position_limit_breach",
            KillReason::Unknown => "unknown",
        }
    }

    /// Whether this reason implies the venue or data feed is unhealthy.
    pub fn is_infrastructure(self) -> bool {
        matches!(
            self,
            KillReason::ConnectivityLoss | KillReason::DataStaleness | KillReason::OrderRejectStorm
        )
    }
}

/// Who or what requested a transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KillSource {
    /// A human operator.
    Operator,
    /// The automated risk engine.
    RiskEngine,
    /// A watchdog / health monitor.
    Watchdog,
    /// The system itself (startup, shutdown, recovery).
    System,
}

impl KillSource {
    /// Stable lowercase label for logs and user interfaces.
    pub fn label(self) -> &'static str {
        match self {
            KillSource::Operator => "operator",
            KillSource::RiskEngine => "risk_engine",
            KillSource::Watchdog => "watchdog",
            KillSource::System => "system",
        }
    }
}

/// States of the kill switch.
///
/// Trading is allowed only in [`KillSwitchState::Armed`]. Every other state
/// halts new orders, including `Disabled`, where the switch itself has been
/// taken out of service and trading must not silently continue unprotected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KillSwitchState {
    /// Switch is armed and monitoring; trading is allowed.
    Armed,
    /// Switch has tripped; trading is halted, awaiting acknowledgement.
    Tripped,
    /// Trip acknowledged by an operator; trading still halted.
    Acknowledged,
    /// Cooldown running after acknowledgement; trading still halted.
    CoolingDown,
    /// Tripped too many times; only a forced reset can clear it.
    Latched,
    /// Switch taken out of service; trading halted until re-enabled.
    Disabled,
}

impl KillSwitchState {
    /// Stable lowercase label for logs and user interfaces.
    pub fn label(self) -> &'static str {
        match self {
            KillSwitchState::Armed => "armed",
            KillSwitchState::Tripped => "tripped",
            KillSwitchState::Acknowledged => "acknowledged",
            KillSwitchState::CoolingDown => "cooling_down",
            KillSwitchState::Latched => "latched",
            KillSwitchState::Disabled => "disabled",
        }
    }

    /// Whether new trading is allowed in this state.
    pub fn allows_trading(self) -> bool {
        matches!(self, KillSwitchState::Armed)
    }

    /// Whether trading is halted in this state.
    pub fn is_halted(self) -> bool {
        !self.allows_trading()
    }
}

/// Whether a direct transition between two states is ever permitted.
///
/// This is the coarse transition table; time-based guards (cooldown) and
/// trip-budget guards (latching) are enforced by [`KillSwitch`] methods.
pub fn can_transition(from: KillSwitchState, to: KillSwitchState) -> bool {
    use KillSwitchState::{Acknowledged, Armed, CoolingDown, Disabled, Latched, Tripped};
    matches!(
        (from, to),
        (Armed, Tripped)
            | (Armed, Disabled)
            | (Tripped, Acknowledged)
            | (Tripped, Latched)
            | (Tripped, Disabled)
            | (Acknowledged, CoolingDown)
            | (Acknowledged, Latched)
            | (Acknowledged, Disabled)
            | (CoolingDown, Armed)
            | (CoolingDown, Tripped)
            | (CoolingDown, Disabled)
            | (Latched, Armed)
            | (Latched, Disabled)
            | (Disabled, Armed)
    )
}

/// Configuration for [`KillSwitch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KillSwitchConfig {
    /// Milliseconds that must elapse in cooldown before a normal reset.
    pub cooldown_ms: u64,
    /// Trips allowed before the switch latches. Zero means latch on the
    /// first trip. Values are clamped to at least the semantics above.
    pub max_trips_before_latch: u32,
    /// Whether `tick` may move an elapsed cooldown back to `Armed`
    /// automatically, without an explicit reset call.
    pub auto_reset_after_cooldown: bool,
}

impl Default for KillSwitchConfig {
    fn default() -> Self {
        KillSwitchConfig {
            cooldown_ms: 60_000,
            max_trips_before_latch: 3,
            auto_reset_after_cooldown: false,
        }
    }
}

impl KillSwitchConfig {
    /// A configuration with an explicit cooldown and trip budget.
    pub fn new(cooldown_ms: u64, max_trips_before_latch: u32) -> Self {
        KillSwitchConfig {
            cooldown_ms,
            max_trips_before_latch,
            auto_reset_after_cooldown: false,
        }
    }

    /// Builder-style setter for automatic reset after cooldown.
    pub fn with_auto_reset(mut self, enabled: bool) -> Self {
        self.auto_reset_after_cooldown = enabled;
        self
    }
}

/// One recorded transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KillEvent {
    /// State before the transition.
    pub from: KillSwitchState,
    /// State after the transition.
    pub to: KillSwitchState,
    /// Reason recorded for the transition, if any.
    pub reason: Option<KillReason>,
    /// Who requested the transition.
    pub source: KillSource,
    /// Caller-supplied monotonic timestamp in milliseconds.
    pub at_ms: u64,
}

/// Errors returned by invalid or premature transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillSwitchError {
    /// The requested transition is not allowed from the current state.
    InvalidTransition {
        /// State the switch was in.
        from: KillSwitchState,
        /// State that was requested.
        to: KillSwitchState,
    },
    /// Reset was attempted before the cooldown elapsed.
    CooldownNotElapsed {
        /// Milliseconds still remaining in the cooldown.
        remaining_ms: u64,
    },
    /// The switch is latched and needs a forced reset.
    Latched,
    /// Caller supplied a timestamp earlier than the previous event.
    NonMonotonicTime {
        /// Timestamp of the previous event.
        last_ms: u64,
        /// Timestamp supplied by the caller.
        supplied_ms: u64,
    },
}

impl KillSwitchError {
    /// Stable lowercase label for logs and user interfaces.
    pub fn label(self) -> &'static str {
        match self {
            KillSwitchError::InvalidTransition { .. } => "invalid_transition",
            KillSwitchError::CooldownNotElapsed { .. } => "cooldown_not_elapsed",
            KillSwitchError::Latched => "latched",
            KillSwitchError::NonMonotonicTime { .. } => "non_monotonic_time",
        }
    }
}

/// The kill switch state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KillSwitch {
    /// Active configuration.
    pub config: KillSwitchConfig,
    /// Current state.
    pub state: KillSwitchState,
    /// Reason for the most recent trip, if any.
    pub last_reason: Option<KillReason>,
    /// Source of the most recent trip, if any.
    pub last_source: Option<KillSource>,
    /// Total number of trips since construction or the last forced reset.
    pub trip_count: u32,
    /// Timestamp of the most recent trip.
    pub last_trip_ms: Option<u64>,
    /// Timestamp at which the current cooldown ends, if cooling down.
    pub cooldown_until_ms: Option<u64>,
    /// Timestamp of the most recent recorded event.
    pub last_event_ms: Option<u64>,
    /// Bounded transition history, oldest first.
    pub history: Vec<KillEvent>,
}

impl Default for KillSwitch {
    fn default() -> Self {
        KillSwitch::new(KillSwitchConfig::default())
    }
}

impl KillSwitch {
    /// Create an armed kill switch with the given configuration.
    pub fn new(config: KillSwitchConfig) -> Self {
        KillSwitch {
            config,
            state: KillSwitchState::Armed,
            last_reason: None,
            last_source: None,
            trip_count: 0,
            last_trip_ms: None,
            cooldown_until_ms: None,
            last_event_ms: None,
            history: Vec::new(),
        }
    }

    /// Current state.
    pub fn state(&self) -> KillSwitchState {
        self.state
    }

    /// Whether new trading is currently allowed.
    pub fn is_trading_allowed(&self) -> bool {
        self.state.allows_trading()
    }

    /// Whether trading is currently halted.
    pub fn is_halted(&self) -> bool {
        self.state.is_halted()
    }

    /// Whether the switch is latched and needs a forced reset.
    pub fn is_latched(&self) -> bool {
        matches!(self.state, KillSwitchState::Latched)
    }

    /// Milliseconds remaining in the cooldown at `now_ms` (zero if none).
    pub fn remaining_cooldown_ms(&self, now_ms: u64) -> u64 {
        match self.cooldown_until_ms {
            Some(until) => until.saturating_sub(now_ms),
            None => 0,
        }
    }

    /// Earliest timestamp at which a normal reset could succeed, if known.
    pub fn can_reset_at_ms(&self) -> Option<u64> {
        match self.state {
            KillSwitchState::CoolingDown => self.cooldown_until_ms,
            KillSwitchState::Acknowledged => self
                .last_event_ms
                .map(|at| at.checked_add(self.config.cooldown_ms).unwrap_or(u64::MAX)),
            _ => None,
        }
    }

    /// Trip the switch, halting trading immediately.
    ///
    /// Valid from `Armed` and from `CoolingDown` (a fresh fault during
    /// cooldown re-trips). If the trip budget is exhausted the switch
    /// latches instead of merely tripping. Tripping an already tripped,
    /// acknowledged, latched, or disabled switch is an error so callers do
    /// not silently lose the original reason.
    pub fn trip(
        &mut self,
        now_ms: u64,
        reason: KillReason,
        source: KillSource,
    ) -> Result<KillSwitchState, KillSwitchError> {
        self.check_time(now_ms)?;
        let from = self.state;
        if !matches!(from, KillSwitchState::Armed | KillSwitchState::CoolingDown) {
            return Err(KillSwitchError::InvalidTransition {
                from,
                to: KillSwitchState::Tripped,
            });
        }
        self.trip_count = self.trip_count.checked_add(1).unwrap_or(u32::MAX);
        self.last_reason = Some(reason);
        self.last_source = Some(source);
        self.last_trip_ms = Some(now_ms);
        self.cooldown_until_ms = None;
        let budget = self.config.max_trips_before_latch;
        let to = if budget == 0 || self.trip_count > budget {
            KillSwitchState::Latched
        } else {
            KillSwitchState::Tripped
        };
        self.record(from, to, Some(reason), source, now_ms);
        Ok(to)
    }

    /// Acknowledge a trip. Valid only from `Tripped`.
    pub fn acknowledge(
        &mut self,
        now_ms: u64,
        source: KillSource,
    ) -> Result<KillSwitchState, KillSwitchError> {
        self.check_time(now_ms)?;
        if self.state == KillSwitchState::Latched {
            return Err(KillSwitchError::Latched);
        }
        self.transition(now_ms, KillSwitchState::Acknowledged, None, source)
    }

    /// Begin the cooldown after acknowledgement.
    ///
    /// Valid only from `Acknowledged`. The cooldown deadline is computed
    /// with checked arithmetic and saturates at `u64::MAX`.
    pub fn begin_cooldown(
        &mut self,
        now_ms: u64,
        source: KillSource,
    ) -> Result<KillSwitchState, KillSwitchError> {
        self.check_time(now_ms)?;
        let from = self.state;
        if from != KillSwitchState::Acknowledged {
            return Err(KillSwitchError::InvalidTransition {
                from,
                to: KillSwitchState::CoolingDown,
            });
        }
        let deadline = now_ms
            .checked_add(self.config.cooldown_ms)
            .unwrap_or(u64::MAX);
        self.cooldown_until_ms = Some(deadline);
        self.record(from, KillSwitchState::CoolingDown, None, source, now_ms);
        Ok(self.state)
    }

    /// Reset back to `Armed` after the cooldown has elapsed.
    ///
    /// Valid only from `CoolingDown` once `now_ms` reaches the deadline.
    /// A latched switch returns [`KillSwitchError::Latched`]; use
    /// [`KillSwitch::force_reset`] for that deliberate action.
    pub fn try_reset(
        &mut self,
        now_ms: u64,
        source: KillSource,
    ) -> Result<KillSwitchState, KillSwitchError> {
        self.check_time(now_ms)?;
        match self.state {
            KillSwitchState::Latched => Err(KillSwitchError::Latched),
            KillSwitchState::CoolingDown => {
                let remaining = self.remaining_cooldown_ms(now_ms);
                if remaining > 0 {
                    return Err(KillSwitchError::CooldownNotElapsed {
                        remaining_ms: remaining,
                    });
                }
                self.cooldown_until_ms = None;
                self.transition(now_ms, KillSwitchState::Armed, None, source)
            }
            from => Err(KillSwitchError::InvalidTransition {
                from,
                to: KillSwitchState::Armed,
            }),
        }
    }

    /// Forcibly reset a latched (or any halted) switch and clear the trip
    /// budget. This is the deliberate operator escape hatch; it is never
    /// invoked automatically.
    pub fn force_reset(
        &mut self,
        now_ms: u64,
        source: KillSource,
    ) -> Result<KillSwitchState, KillSwitchError> {
        self.check_time(now_ms)?;
        let from = self.state;
        if from == KillSwitchState::Armed {
            return Err(KillSwitchError::InvalidTransition {
                from,
                to: KillSwitchState::Armed,
            });
        }
        self.trip_count = 0;
        self.cooldown_until_ms = None;
        self.last_reason = None;
        self.last_source = None;
        // Disabled -> Armed and Latched -> Armed are in the table; other
        // halted states are cleared directly by this explicit action.
        self.record(from, KillSwitchState::Armed, None, source, now_ms);
        Ok(self.state)
    }

    /// Take the switch out of service. Trading halts while disabled.
    pub fn disable(
        &mut self,
        now_ms: u64,
        source: KillSource,
    ) -> Result<KillSwitchState, KillSwitchError> {
        self.check_time(now_ms)?;
        if self.state == KillSwitchState::Disabled {
            return Err(KillSwitchError::InvalidTransition {
                from: self.state,
                to: KillSwitchState::Disabled,
            });
        }
        self.cooldown_until_ms = None;
        self.transition(now_ms, KillSwitchState::Disabled, None, source)
    }

    /// Return a disabled switch to service, armed, with a cleared budget.
    pub fn enable(
        &mut self,
        now_ms: u64,
        source: KillSource,
    ) -> Result<KillSwitchState, KillSwitchError> {
        self.check_time(now_ms)?;
        if self.state != KillSwitchState::Disabled {
            return Err(KillSwitchError::InvalidTransition {
                from: self.state,
                to: KillSwitchState::Armed,
            });
        }
        self.trip_count = 0;
        self.transition(now_ms, KillSwitchState::Armed, None, source)
    }

    /// Advance time-based transitions.
    ///
    /// If automatic reset is configured and the cooldown has elapsed, the
    /// switch returns to `Armed`. Otherwise the state is unchanged. A
    /// non-monotonic timestamp is ignored rather than treated as an error,
    /// so a periodic ticker can never crash the risk loop.
    pub fn tick(&mut self, now_ms: u64) -> KillSwitchState {
        if let Some(last) = self.last_event_ms {
            if now_ms < last {
                return self.state;
            }
        }
        if self.config.auto_reset_after_cooldown
            && self.state == KillSwitchState::CoolingDown
            && self.remaining_cooldown_ms(now_ms) == 0
        {
            let from = self.state;
            self.cooldown_until_ms = None;
            self.record(
                from,
                KillSwitchState::Armed,
                None,
                KillSource::System,
                now_ms,
            );
        }
        self.state
    }

    /// Number of trips still allowed before latching (zero when latched or
    /// when the budget is exhausted).
    pub fn trips_remaining_before_latch(&self) -> u32 {
        self.config
            .max_trips_before_latch
            .saturating_sub(self.trip_count)
    }

    /// Most recent recorded event, if any.
    pub fn last_event(&self) -> Option<KillEvent> {
        self.history.last().copied()
    }

    /// Reject timestamps that move backwards.
    pub fn check_time(&self, now_ms: u64) -> Result<(), KillSwitchError> {
        match self.last_event_ms {
            Some(last_ms) if now_ms < last_ms => Err(KillSwitchError::NonMonotonicTime {
                last_ms,
                supplied_ms: now_ms,
            }),
            _ => Ok(()),
        }
    }

    /// Perform a table-checked transition and record it.
    pub fn transition(
        &mut self,
        now_ms: u64,
        to: KillSwitchState,
        reason: Option<KillReason>,
        source: KillSource,
    ) -> Result<KillSwitchState, KillSwitchError> {
        let from = self.state;
        if !can_transition(from, to) {
            return Err(KillSwitchError::InvalidTransition { from, to });
        }
        self.record(from, to, reason, source, now_ms);
        Ok(self.state)
    }

    /// Apply a transition and append it to the bounded history.
    pub fn record(
        &mut self,
        from: KillSwitchState,
        to: KillSwitchState,
        reason: Option<KillReason>,
        source: KillSource,
        now_ms: u64,
    ) {
        self.state = to;
        self.last_event_ms = Some(now_ms);
        if self.history.len() >= MAX_HISTORY_EVENTS {
            self.history.remove(0);
        }
        self.history.push(KillEvent {
            from,
            to,
            reason,
            source,
            at_ms: now_ms,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn switch() -> KillSwitch {
        KillSwitch::new(KillSwitchConfig::new(1_000, 2))
    }

    #[test]
    fn trip_halts_trading_and_records_reason() {
        let mut ks = switch();
        assert!(ks.is_trading_allowed());
        let state = ks
            .trip(100, KillReason::MaxDrawdown, KillSource::RiskEngine)
            .expect("trip from armed");
        assert_eq!(state, KillSwitchState::Tripped);
        assert!(ks.is_halted());
        assert!(!ks.is_trading_allowed());
        assert_eq!(ks.last_reason, Some(KillReason::MaxDrawdown));
        assert_eq!(ks.trip_count, 1);
        assert_eq!(ks.trips_remaining_before_latch(), 1);
        // Re-tripping must not overwrite the original reason.
        let err = ks
            .trip(200, KillReason::Manual, KillSource::Operator)
            .expect_err("double trip rejected");
        assert_eq!(err.label(), "invalid_transition");
        assert_eq!(ks.last_reason, Some(KillReason::MaxDrawdown));
    }

    #[test]
    fn acknowledge_cooldown_and_reset_flow() {
        let mut ks = switch();
        ks.trip(0, KillReason::DailyLossLimit, KillSource::RiskEngine)
            .expect("trip");
        // Cannot reset before acknowledgement / cooldown.
        assert!(ks.try_reset(10, KillSource::Operator).is_err());
        ks.acknowledge(100, KillSource::Operator).expect("ack");
        assert_eq!(ks.can_reset_at_ms(), Some(1_100));
        ks.begin_cooldown(100, KillSource::Operator)
            .expect("cooldown");
        assert_eq!(ks.remaining_cooldown_ms(600), 500);
        let err = ks
            .try_reset(600, KillSource::Operator)
            .expect_err("too early");
        assert_eq!(
            err,
            KillSwitchError::CooldownNotElapsed { remaining_ms: 500 }
        );
        assert!(ks.is_halted());
        let state = ks.try_reset(1_100, KillSource::Operator).expect("reset");
        assert_eq!(state, KillSwitchState::Armed);
        assert!(ks.is_trading_allowed());
        assert_eq!(ks.history.len(), 4);
    }

    #[test]
    fn repeated_trips_latch_and_need_force_reset() {
        let mut ks = switch();
        for cycle in 0..3_u64 {
            let base = cycle * 10_000;
            let state = ks
                .trip(base, KillReason::ConsecutiveLosses, KillSource::RiskEngine)
                .expect("trip");
            if cycle < 2 {
                assert_eq!(state, KillSwitchState::Tripped);
                ks.acknowledge(base + 1, KillSource::Operator).expect("ack");
                ks.begin_cooldown(base + 1, KillSource::Operator)
                    .expect("cooldown");
                ks.try_reset(base + 2_000, KillSource::Operator)
                    .expect("reset");
            } else {
                assert_eq!(state, KillSwitchState::Latched);
            }
        }
        assert!(ks.is_latched());
        assert_eq!(
            ks.try_reset(30_000, KillSource::Operator),
            Err(KillSwitchError::Latched)
        );
        assert_eq!(
            ks.acknowledge(30_000, KillSource::Operator),
            Err(KillSwitchError::Latched)
        );
        ks.force_reset(30_001, KillSource::Operator)
            .expect("force reset");
        assert!(ks.is_trading_allowed());
        assert_eq!(ks.trip_count, 0);
    }

    #[test]
    fn disable_enable_and_non_monotonic_time() {
        let mut ks = switch();
        ks.disable(50, KillSource::Operator).expect("disable");
        assert!(ks.is_halted());
        assert!(ks
            .trip(60, KillReason::Manual, KillSource::Operator)
            .is_err());
        let err = ks.enable(40, KillSource::Operator).expect_err("backwards");
        assert_eq!(err.label(), "non_monotonic_time");
        ks.enable(70, KillSource::Operator).expect("enable");
        assert!(ks.is_trading_allowed());
        assert!(can_transition(
            KillSwitchState::Armed,
            KillSwitchState::Tripped
        ));
        assert!(!can_transition(
            KillSwitchState::Armed,
            KillSwitchState::CoolingDown
        ));
        assert_eq!(KillReason::DataStaleness.label(), "data_staleness");
        assert!(KillReason::ConnectivityLoss.is_infrastructure());
        assert!(!KillReason::Manual.is_infrastructure());
    }

    #[test]
    fn auto_reset_tick_and_history_bound() {
        let config = KillSwitchConfig::new(500, 10).with_auto_reset(true);
        let mut ks = KillSwitch::new(config);
        ks.trip(0, KillReason::DataStaleness, KillSource::Watchdog)
            .expect("trip");
        ks.acknowledge(10, KillSource::Operator).expect("ack");
        ks.begin_cooldown(10, KillSource::Operator)
            .expect("cooldown");
        assert_eq!(ks.tick(100), KillSwitchState::CoolingDown);
        // Backwards tick is ignored, not an error.
        assert_eq!(ks.tick(5), KillSwitchState::CoolingDown);
        assert_eq!(ks.tick(510), KillSwitchState::Armed);
        assert_eq!(
            ks.last_event().map(|event| event.to),
            Some(KillSwitchState::Armed)
        );

        // History stays bounded under many disable/enable cycles.
        let mut busy = KillSwitch::default();
        for i in 0..200_u64 {
            busy.disable(i * 2, KillSource::System).expect("disable");
            busy.enable(i * 2 + 1, KillSource::System).expect("enable");
        }
        assert_eq!(busy.history.len(), MAX_HISTORY_EVENTS);
    }
}
