//! Signal gate: the last risk checkpoint between a strategy signal and an order.
//!
//! A strategy (for example the BTCUSDT 15m MA 9/21 crossover) proposes a
//! [`Signal`]; this module decides, purely from a [`GateConfig`] and a
//! [`GateState`] snapshot, whether that signal may proceed. The result is a
//! [`GateDecision`]: either allowed (with the projected position after the
//! trade) or blocked with a specific [`BlockReason`].
//!
//! Checks, in order, for a risk-increasing entry:
//!
//! 1. The signal itself is well formed (finite, positive price and quantity,
//!    strength within `0.0..=1.0`).
//! 2. The configuration and state are sane. Anything non-finite or negative
//!    where a magnitude is expected fails closed: entries are blocked.
//! 3. The kill switch is not engaged.
//! 4. The daily loss limit has not been reached
//!    (`daily_pnl <= -max_daily_loss` blocks, so the boundary itself blocks).
//! 5. The projected position stays within both the maximum position notional
//!    and the maximum position quantity.
//!
//! Risk-reducing exits are deliberately treated differently: an exit is
//! allowed even while the kill switch is engaged or the daily loss limit is
//! hit, because blocking an exit would trap the account in the very position
//! the risk controls exist to shrink. An exit is only blocked when it is
//! malformed, when there is no open position to exit, or when it asks to sell
//! more than is held.
//!
//! This module is pure logic: no I/O, no network, no clock. The caller owns
//! updating [`GateState`] (daily PnL, current position, kill switch) and must
//! re-evaluate every signal against fresh state.

use std::fmt;

/// Tolerance used when comparing an exit quantity against the held quantity,
/// so that selling "all of it" is not rejected over floating-point dust.
pub const QUANTITY_EPSILON: f64 = 1e-9;

/// What a strategy signal is asking to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignalSide {
    /// Open or add to a long position (risk-increasing).
    EnterLong,
    /// Close or reduce a long position (risk-reducing).
    ExitLong,
    /// Do nothing this bar.
    Hold,
}

impl SignalSide {
    /// Whether this side increases exposure and must pass every risk check.
    pub fn is_risk_increasing(self) -> bool {
        matches!(self, SignalSide::EnterLong)
    }

    /// Whether this side reduces exposure.
    pub fn is_risk_reducing(self) -> bool {
        matches!(self, SignalSide::ExitLong)
    }
}

impl fmt::Display for SignalSide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            SignalSide::EnterLong => "enter-long",
            SignalSide::ExitLong => "exit-long",
            SignalSide::Hold => "hold",
        };
        write!(f, "{label}")
    }
}

/// A single strategy signal presented to the gate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Signal {
    /// Direction of the proposed trade.
    pub side: SignalSide,
    /// Reference price the signal was generated at (quote currency per unit).
    pub price: f64,
    /// Proposed trade size in base-asset units.
    pub quantity: f64,
    /// Strategy conviction in `0.0..=1.0`; informational for the gate, but
    /// validated so a broken strategy cannot smuggle nonsense downstream.
    pub strength: f64,
}

impl Signal {
    /// Build an entry signal with full strength.
    pub fn enter_long(price: f64, quantity: f64) -> Self {
        Signal {
            side: SignalSide::EnterLong,
            price,
            quantity,
            strength: 1.0,
        }
    }

    /// Build an exit signal with full strength.
    pub fn exit_long(price: f64, quantity: f64) -> Self {
        Signal {
            side: SignalSide::ExitLong,
            price,
            quantity,
            strength: 1.0,
        }
    }

    /// Build a hold signal; price and quantity are irrelevant and zeroed.
    pub fn hold() -> Self {
        Signal {
            side: SignalSide::Hold,
            price: 0.0,
            quantity: 0.0,
            strength: 0.0,
        }
    }

    /// Return a copy of this signal with a different strength value.
    pub fn with_strength(mut self, strength: f64) -> Self {
        self.strength = strength;
        self
    }

    /// Notional value of the proposed trade (`price * quantity`).
    ///
    /// May be non-finite for malformed signals; the gate checks that before
    /// using the value.
    pub fn notional(&self) -> f64 {
        self.price * self.quantity
    }
}

/// Static risk limits for the gate.
///
/// All limits are positive magnitudes. A non-positive or non-finite limit is
/// a configuration error and blocks entries (fail closed) rather than being
/// interpreted as "no limit".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateConfig {
    /// Maximum tolerated loss for the day, as a positive amount. Entries
    /// block once `daily_pnl <= -max_daily_loss`.
    pub max_daily_loss: f64,
    /// Maximum total position value, in quote currency.
    pub max_position_notional: f64,
    /// Maximum total position size, in base-asset units.
    pub max_position_quantity: f64,
}

impl GateConfig {
    /// Create a configuration from its three limits.
    pub fn new(
        max_daily_loss: f64,
        max_position_notional: f64,
        max_position_quantity: f64,
    ) -> Self {
        GateConfig {
            max_daily_loss,
            max_position_notional,
            max_position_quantity,
        }
    }

    /// Name of the first invalid limit, if any.
    pub fn invalid_field(&self) -> Option<&'static str> {
        if !is_positive_finite(self.max_daily_loss) {
            Some("max_daily_loss")
        } else if !is_positive_finite(self.max_position_notional) {
            Some("max_position_notional")
        } else if !is_positive_finite(self.max_position_quantity) {
            Some("max_position_quantity")
        } else {
            None
        }
    }

    /// Whether every limit is a positive, finite magnitude.
    pub fn is_valid(&self) -> bool {
        self.invalid_field().is_none()
    }
}

impl Default for GateConfig {
    /// Conservative placeholder limits. Callers are expected to set limits
    /// appropriate to their account; these defaults only guarantee that a
    /// forgotten configuration still fails safe instead of trading unbounded.
    fn default() -> Self {
        GateConfig {
            max_daily_loss: 100.0,
            max_position_notional: 1_000.0,
            max_position_quantity: 0.1,
        }
    }
}

/// Live account snapshot the gate evaluates against.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GateState {
    /// When true, all entries are blocked; exits still pass.
    pub kill_switch_engaged: bool,
    /// Realized plus unrealized PnL for the current day (negative is a loss).
    pub daily_pnl: f64,
    /// Current open position value, in quote currency (non-negative).
    pub current_position_notional: f64,
    /// Current open position size, in base-asset units (non-negative).
    pub current_position_quantity: f64,
}

impl GateState {
    /// A flat account (no open position) with the given daily PnL.
    pub fn flat(daily_pnl: f64) -> Self {
        GateState {
            kill_switch_engaged: false,
            daily_pnl,
            current_position_notional: 0.0,
            current_position_quantity: 0.0,
        }
    }

    /// An account holding a position, with the given daily PnL.
    pub fn with_position(daily_pnl: f64, position_notional: f64, position_quantity: f64) -> Self {
        GateState {
            kill_switch_engaged: false,
            daily_pnl,
            current_position_notional: position_notional,
            current_position_quantity: position_quantity,
        }
    }

    /// Return a copy of this state with the kill switch set as given.
    pub fn with_kill_switch(mut self, engaged: bool) -> Self {
        self.kill_switch_engaged = engaged;
        self
    }

    /// Whether a position is currently open.
    pub fn has_position(&self) -> bool {
        self.current_position_quantity > QUANTITY_EPSILON
    }

    /// Name of the first malformed state field, if any.
    pub fn invalid_field(&self) -> Option<&'static str> {
        if !self.daily_pnl.is_finite() {
            Some("daily_pnl")
        } else if !is_non_negative_finite(self.current_position_notional) {
            Some("current_position_notional")
        } else if !is_non_negative_finite(self.current_position_quantity) {
            Some("current_position_quantity")
        } else {
            None
        }
    }
}

/// Why a signal was blocked. Carries the numbers behind the decision so logs
/// and UIs can explain the block without re-deriving anything.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlockReason {
    /// The signal was a hold; there is no trade to allow.
    HoldSignal,
    /// The kill switch is engaged; entries are suspended.
    KillSwitchEngaged,
    /// The daily loss limit has been reached.
    DailyLossLimitReached {
        /// Daily PnL at evaluation time.
        daily_pnl: f64,
        /// Configured maximum daily loss (positive magnitude).
        max_daily_loss: f64,
    },
    /// The trade would push position value past the configured maximum.
    MaxPositionNotionalExceeded {
        /// Position notional if the trade went through.
        projected_notional: f64,
        /// Configured maximum position notional.
        max_position_notional: f64,
    },
    /// The trade would push position size past the configured maximum.
    MaxPositionQuantityExceeded {
        /// Position quantity if the trade went through.
        projected_quantity: f64,
        /// Configured maximum position quantity.
        max_position_quantity: f64,
    },
    /// An exit was requested but no position is open.
    NoPositionToExit,
    /// An exit asked to sell more than is currently held.
    ExitExceedsPosition {
        /// Quantity the exit requested.
        requested_quantity: f64,
        /// Quantity actually held.
        held_quantity: f64,
    },
    /// The signal itself was malformed; names the offending field.
    InvalidSignal {
        /// Which signal field was invalid.
        field: &'static str,
    },
    /// The gate configuration was invalid; names the offending limit.
    InvalidConfiguration {
        /// Which configuration field was invalid.
        field: &'static str,
    },
    /// The account state snapshot was malformed; names the offending field.
    InvalidState {
        /// Which state field was invalid.
        field: &'static str,
    },
}

impl fmt::Display for BlockReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            BlockReason::HoldSignal => write!(f, "hold signal: no trade requested"),
            BlockReason::KillSwitchEngaged => {
                write!(f, "kill switch engaged: entries suspended")
            }
            BlockReason::DailyLossLimitReached {
                daily_pnl,
                max_daily_loss,
            } => write!(
                f,
                "daily loss limit reached: pnl {daily_pnl:.2} at or below -{max_daily_loss:.2}"
            ),
            BlockReason::MaxPositionNotionalExceeded {
                projected_notional,
                max_position_notional,
            } => write!(
                f,
                "max position notional exceeded: projected {projected_notional:.2} \
                 over limit {max_position_notional:.2}"
            ),
            BlockReason::MaxPositionQuantityExceeded {
                projected_quantity,
                max_position_quantity,
            } => write!(
                f,
                "max position quantity exceeded: projected {projected_quantity:.8} \
                 over limit {max_position_quantity:.8}"
            ),
            BlockReason::NoPositionToExit => {
                write!(f, "exit requested but no position is open")
            }
            BlockReason::ExitExceedsPosition {
                requested_quantity,
                held_quantity,
            } => write!(
                f,
                "exit exceeds position: requested {requested_quantity:.8} \
                 but only {held_quantity:.8} held"
            ),
            BlockReason::InvalidSignal { field } => {
                write!(f, "invalid signal: field {field} is malformed")
            }
            BlockReason::InvalidConfiguration { field } => {
                write!(f, "invalid gate configuration: limit {field} is malformed")
            }
            BlockReason::InvalidState { field } => {
                write!(f, "invalid gate state: field {field} is malformed")
            }
        }
    }
}

/// Outcome of evaluating one signal against the gate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GateDecision {
    /// The trade may proceed; carries the projected position afterwards.
    Allow {
        /// Position notional after the trade.
        projected_notional: f64,
        /// Position quantity after the trade.
        projected_quantity: f64,
    },
    /// The trade must not proceed, for the given reason.
    Block(BlockReason),
}

impl GateDecision {
    /// Whether the signal was allowed through.
    pub fn is_allowed(&self) -> bool {
        matches!(self, GateDecision::Allow { .. })
    }

    /// Whether the signal was blocked.
    pub fn is_blocked(&self) -> bool {
        matches!(self, GateDecision::Block(_))
    }

    /// The block reason, when blocked.
    pub fn reason(&self) -> Option<BlockReason> {
        match *self {
            GateDecision::Allow { .. } => None,
            GateDecision::Block(reason) => Some(reason),
        }
    }
}

impl fmt::Display for GateDecision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            GateDecision::Allow {
                projected_notional,
                projected_quantity,
            } => write!(
                f,
                "allow: projected position {projected_quantity:.8} units \
                 ({projected_notional:.2} notional)"
            ),
            GateDecision::Block(reason) => write!(f, "block: {reason}"),
        }
    }
}

/// A configured signal gate. Stateless apart from its limits; every call
/// takes a fresh [`GateState`] snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SignalGate {
    /// Risk limits applied to every evaluation.
    pub config: GateConfig,
}

impl SignalGate {
    /// Create a gate with the given limits.
    pub fn new(config: GateConfig) -> Self {
        SignalGate { config }
    }

    /// Evaluate one signal against a state snapshot.
    pub fn evaluate(&self, signal: &Signal, state: &GateState) -> GateDecision {
        evaluate_signal(&self.config, state, signal)
    }

    /// Convenience predicate: would this signal be allowed right now?
    pub fn allows(&self, signal: &Signal, state: &GateState) -> bool {
        self.evaluate(signal, state).is_allowed()
    }

    /// How much more loss the day can absorb before entries block.
    ///
    /// Zero when the limit is already reached or the inputs are malformed.
    pub fn remaining_daily_loss_budget(&self, state: &GateState) -> f64 {
        if !self.config.is_valid() || !state.daily_pnl.is_finite() {
            return 0.0;
        }
        let budget = state.daily_pnl + self.config.max_daily_loss;
        if budget.is_finite() && budget > 0.0 {
            budget
        } else {
            0.0
        }
    }

    /// Additional position notional that could still be added under the cap.
    pub fn remaining_notional_capacity(&self, state: &GateState) -> f64 {
        remaining_capacity(
            self.config.max_position_notional,
            state.current_position_notional,
        )
    }

    /// Additional position quantity that could still be added under the cap.
    pub fn remaining_quantity_capacity(&self, state: &GateState) -> f64 {
        remaining_capacity(
            self.config.max_position_quantity,
            state.current_position_quantity,
        )
    }

    /// Largest entry quantity at `price` that satisfies both position caps.
    ///
    /// Zero when the price or configuration is malformed, or no capacity is
    /// left. Note this ignores the kill switch and daily loss checks; it is a
    /// sizing helper, not an approval.
    pub fn max_entry_quantity(&self, state: &GateState, price: f64) -> f64 {
        if !self.config.is_valid() || !is_positive_finite(price) {
            return 0.0;
        }
        let by_notional = self.remaining_notional_capacity(state) / price;
        let by_quantity = self.remaining_quantity_capacity(state);
        let quantity = by_notional.min(by_quantity);
        if quantity.is_finite() && quantity > 0.0 {
            quantity
        } else {
            0.0
        }
    }
}

/// Evaluate one signal against explicit limits and state.
///
/// This is the free-function form of [`SignalGate::evaluate`]; see the module
/// documentation for the check order and the exit policy.
pub fn evaluate_signal(config: &GateConfig, state: &GateState, signal: &Signal) -> GateDecision {
    if signal.side == SignalSide::Hold {
        return GateDecision::Block(BlockReason::HoldSignal);
    }
    if let Some(field) = invalid_signal_field(signal) {
        return GateDecision::Block(BlockReason::InvalidSignal { field });
    }
    if signal.side.is_risk_reducing() {
        return evaluate_exit(state, signal);
    }
    evaluate_entry(config, state, signal)
}

/// Entry path: every risk check applies, failing closed on bad inputs.
fn evaluate_entry(config: &GateConfig, state: &GateState, signal: &Signal) -> GateDecision {
    if let Some(field) = config.invalid_field() {
        return GateDecision::Block(BlockReason::InvalidConfiguration { field });
    }
    if let Some(field) = state.invalid_field() {
        return GateDecision::Block(BlockReason::InvalidState { field });
    }
    if state.kill_switch_engaged {
        return GateDecision::Block(BlockReason::KillSwitchEngaged);
    }
    if state.daily_pnl <= -config.max_daily_loss {
        return GateDecision::Block(BlockReason::DailyLossLimitReached {
            daily_pnl: state.daily_pnl,
            max_daily_loss: config.max_daily_loss,
        });
    }
    let projected_quantity = state.current_position_quantity + signal.quantity;
    if !projected_quantity.is_finite() || projected_quantity > config.max_position_quantity {
        return GateDecision::Block(BlockReason::MaxPositionQuantityExceeded {
            projected_quantity,
            max_position_quantity: config.max_position_quantity,
        });
    }
    let projected_notional = state.current_position_notional + signal.notional();
    if !projected_notional.is_finite() || projected_notional > config.max_position_notional {
        return GateDecision::Block(BlockReason::MaxPositionNotionalExceeded {
            projected_notional,
            max_position_notional: config.max_position_notional,
        });
    }
    GateDecision::Allow {
        projected_notional,
        projected_quantity,
    }
}

/// Exit path: risk-reducing, so the kill switch, daily loss limit, and
/// position caps do not apply. Only position sanity is enforced.
fn evaluate_exit(state: &GateState, signal: &Signal) -> GateDecision {
    if let Some(field) = state.invalid_field() {
        return GateDecision::Block(BlockReason::InvalidState { field });
    }
    if !state.has_position() {
        return GateDecision::Block(BlockReason::NoPositionToExit);
    }
    if signal.quantity > state.current_position_quantity + QUANTITY_EPSILON {
        return GateDecision::Block(BlockReason::ExitExceedsPosition {
            requested_quantity: signal.quantity,
            held_quantity: state.current_position_quantity,
        });
    }
    let remaining_quantity = (state.current_position_quantity - signal.quantity).max(0.0);
    let remaining_notional = (state.current_position_notional - signal.notional()).max(0.0);
    GateDecision::Allow {
        projected_notional: remaining_notional,
        projected_quantity: remaining_quantity,
    }
}

/// Name of the first malformed field of a non-hold signal, if any.
fn invalid_signal_field(signal: &Signal) -> Option<&'static str> {
    if !is_positive_finite(signal.price) {
        Some("price")
    } else if !is_positive_finite(signal.quantity) {
        Some("quantity")
    } else if !signal.strength.is_finite() || !(0.0..=1.0).contains(&signal.strength) {
        Some("strength")
    } else if !signal.notional().is_finite() {
        Some("notional")
    } else {
        None
    }
}

/// Whether a value is a usable positive magnitude.
fn is_positive_finite(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

/// Whether a value is a usable non-negative magnitude.
fn is_non_negative_finite(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

/// Headroom between a cap and current usage, clamped at zero and safe
/// against malformed inputs.
fn remaining_capacity(cap: f64, used: f64) -> f64 {
    if !is_positive_finite(cap) || !is_non_negative_finite(used) {
        return 0.0;
    }
    let remaining = cap - used;
    if remaining.is_finite() && remaining > 0.0 {
        remaining
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> SignalGate {
        SignalGate::new(GateConfig::new(100.0, 1_000.0, 0.5))
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn entry_within_all_limits_is_allowed() {
        let decision = gate().evaluate(&Signal::enter_long(50_000.0, 0.01), &GateState::flat(0.0));
        match decision {
            GateDecision::Allow {
                projected_notional,
                projected_quantity,
            } => {
                assert_close(projected_notional, 500.0);
                assert_close(projected_quantity, 0.01);
            }
            other => panic!("expected allow, got {other}"),
        }
    }

    #[test]
    fn kill_switch_blocks_entry_but_not_exit() {
        let state = GateState::with_position(0.0, 500.0, 0.01).with_kill_switch(true);
        let entry = gate().evaluate(&Signal::enter_long(50_000.0, 0.01), &state);
        assert_eq!(entry.reason(), Some(BlockReason::KillSwitchEngaged));
        let exit = gate().evaluate(&Signal::exit_long(50_000.0, 0.01), &state);
        assert!(exit.is_allowed());
    }

    #[test]
    fn daily_loss_limit_blocks_at_the_boundary() {
        let at_limit = gate().evaluate(
            &Signal::enter_long(50_000.0, 0.01),
            &GateState::flat(-100.0),
        );
        assert!(matches!(
            at_limit.reason(),
            Some(BlockReason::DailyLossLimitReached { .. })
        ));
        let just_above = gate().evaluate(
            &Signal::enter_long(50_000.0, 0.01),
            &GateState::flat(-99.99),
        );
        assert!(just_above.is_allowed());
        let in_profit =
            gate().evaluate(&Signal::enter_long(50_000.0, 0.01), &GateState::flat(250.0));
        assert!(in_profit.is_allowed());
    }

    #[test]
    fn daily_loss_does_not_block_exit() {
        let state = GateState::with_position(-500.0, 500.0, 0.01);
        let exit = gate().evaluate(&Signal::exit_long(50_000.0, 0.01), &state);
        assert!(exit.is_allowed());
    }

    #[test]
    fn max_position_notional_blocks_oversized_entry() {
        let state = GateState::with_position(0.0, 900.0, 0.018);
        let decision = gate().evaluate(&Signal::enter_long(50_000.0, 0.01), &state);
        match decision.reason() {
            Some(BlockReason::MaxPositionNotionalExceeded {
                projected_notional,
                max_position_notional,
            }) => {
                assert_close(projected_notional, 1_400.0);
                assert_close(max_position_notional, 1_000.0);
            }
            other => panic!("expected notional block, got {other:?}"),
        }
    }

    #[test]
    fn max_position_quantity_blocks_oversized_entry() {
        // Cheap price keeps notional small so the quantity cap is what binds.
        let decision = gate().evaluate(&Signal::enter_long(10.0, 0.6), &GateState::flat(0.0));
        assert!(matches!(
            decision.reason(),
            Some(BlockReason::MaxPositionQuantityExceeded { .. })
        ));
        let exactly_at_cap = gate().evaluate(&Signal::enter_long(10.0, 0.5), &GateState::flat(0.0));
        assert!(exactly_at_cap.is_allowed());
    }

    #[test]
    fn hold_signal_is_blocked_as_no_trade() {
        let decision = gate().evaluate(&Signal::hold(), &GateState::flat(0.0));
        assert_eq!(decision.reason(), Some(BlockReason::HoldSignal));
        assert!(decision.is_blocked());
    }

    #[test]
    fn exit_requires_an_open_position_of_sufficient_size() {
        let flat_exit = gate().evaluate(&Signal::exit_long(50_000.0, 0.01), &GateState::flat(0.0));
        assert_eq!(flat_exit.reason(), Some(BlockReason::NoPositionToExit));
        let state = GateState::with_position(0.0, 500.0, 0.01);
        let oversized = gate().evaluate(&Signal::exit_long(50_000.0, 0.02), &state);
        assert!(matches!(
            oversized.reason(),
            Some(BlockReason::ExitExceedsPosition { .. })
        ));
        let partial = gate().evaluate(&Signal::exit_long(50_000.0, 0.004), &state);
        match partial {
            GateDecision::Allow {
                projected_notional,
                projected_quantity,
            } => {
                assert_close(projected_notional, 300.0);
                assert_close(projected_quantity, 0.006);
            }
            other => panic!("expected allow, got {other}"),
        }
    }

    #[test]
    fn malformed_signals_block_without_panicking() {
        let bad_signals = [
            Signal::enter_long(f64::NAN, 0.01),
            Signal::enter_long(50_000.0, f64::INFINITY),
            Signal::enter_long(-1.0, 0.01),
            Signal::enter_long(50_000.0, 0.0),
            Signal::enter_long(50_000.0, 0.01).with_strength(1.5),
            Signal::enter_long(50_000.0, 0.01).with_strength(f64::NAN),
            Signal::enter_long(1e308, 1e308),
            Signal::exit_long(0.0, 0.01),
        ];
        for signal in bad_signals {
            let decision = gate().evaluate(&signal, &GateState::flat(0.0));
            assert!(
                matches!(decision.reason(), Some(BlockReason::InvalidSignal { .. })),
                "signal {signal:?} should be invalid, got {decision}"
            );
        }
    }

    #[test]
    fn malformed_config_and_state_fail_closed_for_entries() {
        let bad_gate = SignalGate::new(GateConfig::new(0.0, 1_000.0, 0.5));
        let decision =
            bad_gate.evaluate(&Signal::enter_long(50_000.0, 0.01), &GateState::flat(0.0));
        assert!(matches!(
            decision.reason(),
            Some(BlockReason::InvalidConfiguration { .. })
        ));
        let nan_state = GateState::flat(f64::NAN);
        let decision = gate().evaluate(&Signal::enter_long(50_000.0, 0.01), &nan_state);
        assert!(matches!(
            decision.reason(),
            Some(BlockReason::InvalidState { .. })
        ));
        let negative_position = GateState::with_position(0.0, -10.0, 0.01);
        let decision = gate().evaluate(&Signal::enter_long(50_000.0, 0.01), &negative_position);
        assert!(matches!(
            decision.reason(),
            Some(BlockReason::InvalidState { .. })
        ));
    }

    #[test]
    fn capacity_helpers_report_headroom() {
        let state = GateState::with_position(-40.0, 400.0, 0.2);
        assert_close(gate().remaining_daily_loss_budget(&state), 60.0);
        assert_close(gate().remaining_notional_capacity(&state), 600.0);
        assert_close(gate().remaining_quantity_capacity(&state), 0.3);
        // Notional headroom (600 / 50_000 = 0.012) binds before quantity.
        assert_close(gate().max_entry_quantity(&state, 50_000.0), 0.012);
        assert_close(gate().max_entry_quantity(&state, f64::NAN), 0.0);
        let exhausted = GateState::with_position(-150.0, 1_500.0, 0.9);
        assert_close(gate().remaining_daily_loss_budget(&exhausted), 0.0);
        assert_close(gate().remaining_notional_capacity(&exhausted), 0.0);
        assert_close(gate().max_entry_quantity(&exhausted, 50_000.0), 0.0);
    }

    #[test]
    fn check_order_prefers_kill_switch_over_daily_loss() {
        let state = GateState::flat(-500.0).with_kill_switch(true);
        let decision = gate().evaluate(&Signal::enter_long(50_000.0, 0.01), &state);
        assert_eq!(decision.reason(), Some(BlockReason::KillSwitchEngaged));
        assert!(format!("{decision}").contains("kill switch"));
    }
}
