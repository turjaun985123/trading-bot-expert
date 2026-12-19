//! GUI state transition invariants for Trading Bot Expert.
//!
//! This module models the desktop GUI as a small, explicit state machine.
//! Every change goes through [`GuiState::apply`], which either accepts an
//! [`Event`] and moves to a new consistent state, or rejects it with a
//! [`TransitionError`] and leaves the state untouched.
//!
//! The invariants enforced here are safety-oriented and market-agnostic:
//!
//! * Orders can only be submitted while connected to the testnet, with a
//!   symbol selected and the risk notice acknowledged. There is no live
//!   trading state at all.
//! * Disconnecting, revoking the risk acknowledgement, or clearing an
//!   error is blocked while orders are still pending, so the GUI can never
//!   silently lose track of in-flight work.
//! * An error message exists exactly while the connection is in the error
//!   state, and a selected symbol is always a normalized, non-empty code.
//! * Pending-order and transition counters use checked arithmetic and
//!   saturate by rejection rather than overflowing.
//!
//! [`GuiState::check_invariants`] re-verifies these properties on demand,
//! which makes the module suitable for property-style tests that drive
//! long random event sequences and assert consistency after every step.

use std::fmt;

/// Maximum number of orders the GUI may track as pending at once.
pub const MAX_PENDING_ORDERS: u32 = 64;

/// Shortest accepted symbol code, e.g. `BTC`.
pub const MIN_SYMBOL_LEN: usize = 3;

/// Longest accepted symbol code, e.g. `1000SHIBUSDT`.
pub const MAX_SYMBOL_LEN: usize = 20;

/// Connection lifecycle of the GUI's market-data / order session.
///
/// Note there is deliberately no "live" variant: this build only ever
/// connects to a testnet environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ConnectionState {
    /// No session; the initial state.
    #[default]
    Disconnected,
    /// A connection attempt is in progress.
    Connecting,
    /// Connected to the testnet environment.
    ConnectedTestnet,
    /// The last attempt or session failed; see `last_error`.
    Error,
}

impl ConnectionState {
    /// Returns `true` only in the connected-to-testnet state.
    pub fn is_connected(self) -> bool {
        matches!(self, ConnectionState::ConnectedTestnet)
    }

    /// Returns `true` while a connection attempt is in progress.
    pub fn is_connecting(self) -> bool {
        matches!(self, ConnectionState::Connecting)
    }
}

/// Top-level screen shown by the GUI. Navigation is always allowed and
/// never affects connection or order safety.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum View {
    /// Account and market overview.
    #[default]
    Dashboard,
    /// Price chart for the selected symbol.
    Chart,
    /// Order entry and pending orders.
    Orders,
    /// Application settings.
    Settings,
}

/// An event that may change [`GuiState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// User asked to connect to the testnet.
    ConnectRequested,
    /// The connection attempt succeeded.
    Connected,
    /// User asked to disconnect.
    DisconnectRequested,
    /// The session ended (acknowledgement of a disconnect request).
    Disconnected,
    /// The connection attempt or session failed with this message.
    ConnectionFailed(String),
    /// User selected a trading symbol (normalized before storage).
    SelectSymbol(String),
    /// User cleared the symbol selection.
    ClearSymbol,
    /// User acknowledged the risk notice.
    AcknowledgeRisk,
    /// User withdrew the risk acknowledgement.
    RevokeRisk,
    /// User navigated to another screen.
    Navigate(View),
    /// An order was submitted and is now pending.
    OrderSubmitted,
    /// A pending order settled (filled, cancelled, or rejected).
    OrderSettled,
    /// User dismissed the error banner.
    ClearError,
}

impl Event {
    /// Short stable name of the event, used in error reporting.
    pub fn name(&self) -> &'static str {
        match self {
            Event::ConnectRequested => "ConnectRequested",
            Event::Connected => "Connected",
            Event::DisconnectRequested => "DisconnectRequested",
            Event::Disconnected => "Disconnected",
            Event::ConnectionFailed(_) => "ConnectionFailed",
            Event::SelectSymbol(_) => "SelectSymbol",
            Event::ClearSymbol => "ClearSymbol",
            Event::AcknowledgeRisk => "AcknowledgeRisk",
            Event::RevokeRisk => "RevokeRisk",
            Event::Navigate(_) => "Navigate",
            Event::OrderSubmitted => "OrderSubmitted",
            Event::OrderSettled => "OrderSettled",
            Event::ClearError => "ClearError",
        }
    }
}

/// Why an [`Event`] was rejected. The state is unchanged in every case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransitionError {
    /// The event is not valid from the current connection state.
    InvalidTransition {
        /// Connection state the event was attempted from.
        from: ConnectionState,
        /// Name of the rejected event.
        event: &'static str,
    },
    /// An order was submitted without a selected symbol.
    SymbolRequired,
    /// The supplied symbol was empty or contained invalid characters.
    InvalidSymbol,
    /// An order was submitted before the risk notice was acknowledged.
    RiskNotAcknowledged,
    /// The pending-order limit has been reached.
    TooManyPendingOrders,
    /// An order settled while none were pending.
    NoPendingOrders,
    /// The action is blocked while orders are pending.
    PendingOrdersBlock {
        /// Name of the blocked event.
        event: &'static str,
        /// Number of orders still pending.
        pending: u32,
    },
    /// The transition counter would overflow.
    CounterOverflow,
}

impl fmt::Display for TransitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransitionError::InvalidTransition { from, event } => {
                write!(f, "event {event} is not valid from state {from:?}")
            }
            TransitionError::SymbolRequired => {
                write!(f, "a symbol must be selected before submitting an order")
            }
            TransitionError::InvalidSymbol => {
                write!(
                    f,
                    "symbol must be {MIN_SYMBOL_LEN}-{MAX_SYMBOL_LEN} alphanumeric characters"
                )
            }
            TransitionError::RiskNotAcknowledged => {
                write!(f, "the risk notice must be acknowledged first")
            }
            TransitionError::TooManyPendingOrders => {
                write!(f, "pending order limit of {MAX_PENDING_ORDERS} reached")
            }
            TransitionError::NoPendingOrders => {
                write!(f, "no pending orders to settle")
            }
            TransitionError::PendingOrdersBlock { event, pending } => {
                write!(f, "event {event} is blocked by {pending} pending order(s)")
            }
            TransitionError::CounterOverflow => {
                write!(f, "transition counter overflow")
            }
        }
    }
}

impl std::error::Error for TransitionError {}

/// A broken state invariant, as reported by [`GuiState::check_invariants`].
///
/// A state built only through [`GuiState::apply`] can never produce one;
/// these exist so hand-constructed or deserialized states can be audited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvariantViolation {
    /// Selected symbol is not normalized or has an invalid length.
    InvalidSymbol,
    /// Pending-order count exceeds [`MAX_PENDING_ORDERS`].
    TooManyPendingOrders,
    /// Orders are pending without a selected symbol.
    PendingWithoutSymbol,
    /// Orders are pending without a risk acknowledgement.
    PendingWithoutRiskAcknowledgement,
    /// Risk is acknowledged while neither connected nor in error state.
    RiskAcknowledgedWhileOffline,
    /// Error state and error message disagree, or the message is empty.
    ErrorMessageMismatch,
}

impl fmt::Display for InvariantViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            InvariantViolation::InvalidSymbol => "selected symbol is not normalized",
            InvariantViolation::TooManyPendingOrders => "pending order limit exceeded",
            InvariantViolation::PendingWithoutSymbol => "pending orders without a symbol",
            InvariantViolation::PendingWithoutRiskAcknowledgement => {
                "pending orders without risk acknowledgement"
            }
            InvariantViolation::RiskAcknowledgedWhileOffline => "risk acknowledged while offline",
            InvariantViolation::ErrorMessageMismatch => "error state and error message disagree",
        };
        write!(f, "{message}")
    }
}

impl std::error::Error for InvariantViolation {}

/// Record of one accepted transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transition {
    /// Connection state before the event.
    pub from_connection: ConnectionState,
    /// Connection state after the event.
    pub to_connection: ConnectionState,
    /// Monotonic sequence number, starting at 1 for the first event.
    pub sequence: u64,
}

/// The complete GUI state guarded by the transition invariants.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GuiState {
    /// Current connection lifecycle state.
    pub connection: ConnectionState,
    /// Currently displayed screen.
    pub view: View,
    /// Normalized selected symbol, if any.
    pub selected_symbol: Option<String>,
    /// Whether the user acknowledged the risk notice for this session.
    pub risk_acknowledged: bool,
    /// Orders submitted but not yet settled.
    pub pending_orders: u32,
    /// Total accepted transitions since creation.
    pub transition_count: u64,
    /// Failure message, present exactly in the error state.
    pub last_error: Option<String>,
}

/// Normalizes a raw symbol: trims whitespace and uppercases ASCII.
///
/// Returns `None` for empty, overlong, or non-alphanumeric input.
pub fn normalize_symbol(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < MIN_SYMBOL_LEN || trimmed.len() > MAX_SYMBOL_LEN {
        return None;
    }
    if !trimmed.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(trimmed.to_ascii_uppercase())
}

impl GuiState {
    /// Creates a fresh state: disconnected, on the dashboard, nothing
    /// selected, risk not acknowledged, no pending orders.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when an order may be submitted right now:
    /// connected to the testnet, symbol selected, risk acknowledged,
    /// and below the pending-order limit.
    pub fn can_submit_order(&self) -> bool {
        self.connection.is_connected()
            && self.selected_symbol.is_some()
            && self.risk_acknowledged
            && self.pending_orders < MAX_PENDING_ORDERS
    }

    /// Returns `true` when a new connection attempt may start.
    pub fn can_connect(&self) -> bool {
        matches!(
            self.connection,
            ConnectionState::Disconnected | ConnectionState::Error
        )
    }

    /// Verifies every state invariant, returning the first violation.
    pub fn check_invariants(&self) -> Result<(), InvariantViolation> {
        if let Some(symbol) = &self.selected_symbol {
            if normalize_symbol(symbol).as_deref() != Some(symbol.as_str()) {
                return Err(InvariantViolation::InvalidSymbol);
            }
        }
        if self.pending_orders > MAX_PENDING_ORDERS {
            return Err(InvariantViolation::TooManyPendingOrders);
        }
        if self.pending_orders > 0 && self.selected_symbol.is_none() {
            return Err(InvariantViolation::PendingWithoutSymbol);
        }
        if self.pending_orders > 0 && !self.risk_acknowledged {
            return Err(InvariantViolation::PendingWithoutRiskAcknowledgement);
        }
        if self.risk_acknowledged
            && !matches!(
                self.connection,
                ConnectionState::ConnectedTestnet | ConnectionState::Error
            )
        {
            return Err(InvariantViolation::RiskAcknowledgedWhileOffline);
        }
        let in_error = self.connection == ConnectionState::Error;
        let has_message = self
            .last_error
            .as_deref()
            .is_some_and(|message| !message.trim().is_empty());
        if in_error != has_message {
            return Err(InvariantViolation::ErrorMessageMismatch);
        }
        Ok(())
    }

    /// Returns `true` when [`GuiState::check_invariants`] passes.
    pub fn is_consistent(&self) -> bool {
        self.check_invariants().is_ok()
    }

    /// Applies one event, returning the accepted transition.
    ///
    /// On `Err` the state is guaranteed to be exactly as it was before
    /// the call, so rejected events can be logged and ignored safely.
    pub fn apply(&mut self, event: Event) -> Result<Transition, TransitionError> {
        let from_connection = self.connection;
        let next_count = self
            .transition_count
            .checked_add(1)
            .ok_or(TransitionError::CounterOverflow)?;

        match event {
            Event::ConnectRequested => {
                if !self.can_connect() {
                    return Err(self.invalid("ConnectRequested"));
                }
                self.connection = ConnectionState::Connecting;
                self.last_error = None;
                self.risk_acknowledged = false;
            }
            Event::Connected => {
                if !self.connection.is_connecting() {
                    return Err(self.invalid("Connected"));
                }
                self.connection = ConnectionState::ConnectedTestnet;
            }
            Event::DisconnectRequested | Event::Disconnected => {
                let name = if matches!(event, Event::DisconnectRequested) {
                    "DisconnectRequested"
                } else {
                    "Disconnected"
                };
                if self.connection == ConnectionState::Disconnected {
                    return Err(self.invalid(name));
                }
                self.ensure_no_pending(name)?;
                self.connection = ConnectionState::Disconnected;
                self.last_error = None;
                self.risk_acknowledged = false;
            }
            Event::ConnectionFailed(message) => {
                if !matches!(
                    self.connection,
                    ConnectionState::Connecting | ConnectionState::ConnectedTestnet
                ) {
                    return Err(self.invalid("ConnectionFailed"));
                }
                let message = if message.trim().is_empty() {
                    "connection failed".to_string()
                } else {
                    message
                };
                self.connection = ConnectionState::Error;
                self.last_error = Some(message);
            }
            Event::SelectSymbol(raw) => {
                let symbol = normalize_symbol(&raw).ok_or(TransitionError::InvalidSymbol)?;
                self.selected_symbol = Some(symbol);
            }
            Event::ClearSymbol => {
                self.ensure_no_pending("ClearSymbol")?;
                self.selected_symbol = None;
            }
            Event::AcknowledgeRisk => {
                if !self.connection.is_connected() {
                    return Err(self.invalid("AcknowledgeRisk"));
                }
                self.risk_acknowledged = true;
            }
            Event::RevokeRisk => {
                self.ensure_no_pending("RevokeRisk")?;
                self.risk_acknowledged = false;
            }
            Event::Navigate(view) => {
                self.view = view;
            }
            Event::OrderSubmitted => {
                if !self.connection.is_connected() {
                    return Err(self.invalid("OrderSubmitted"));
                }
                if self.selected_symbol.is_none() {
                    return Err(TransitionError::SymbolRequired);
                }
                if !self.risk_acknowledged {
                    return Err(TransitionError::RiskNotAcknowledged);
                }
                self.pending_orders = self
                    .pending_orders
                    .checked_add(1)
                    .filter(|count| *count <= MAX_PENDING_ORDERS)
                    .ok_or(TransitionError::TooManyPendingOrders)?;
            }
            Event::OrderSettled => {
                self.pending_orders = self
                    .pending_orders
                    .checked_sub(1)
                    .ok_or(TransitionError::NoPendingOrders)?;
            }
            Event::ClearError => {
                if self.connection != ConnectionState::Error {
                    return Err(self.invalid("ClearError"));
                }
                self.ensure_no_pending("ClearError")?;
                self.connection = ConnectionState::Disconnected;
                self.last_error = None;
                self.risk_acknowledged = false;
            }
        }

        self.transition_count = next_count;
        debug_assert!(self.is_consistent());
        Ok(Transition {
            from_connection,
            to_connection: self.connection,
            sequence: next_count,
        })
    }

    /// Builds an invalid-transition error for the current state.
    pub fn invalid(&self, event: &'static str) -> TransitionError {
        TransitionError::InvalidTransition {
            from: self.connection,
            event,
        }
    }

    /// Returns an error if any orders are still pending.
    pub fn ensure_no_pending(&self, event: &'static str) -> Result<(), TransitionError> {
        if self.pending_orders > 0 {
            return Err(TransitionError::PendingOrdersBlock {
                event,
                pending: self.pending_orders,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected_state() -> GuiState {
        let mut state = GuiState::new();
        state.apply(Event::ConnectRequested).unwrap();
        state.apply(Event::Connected).unwrap();
        state
    }

    fn ready_state() -> GuiState {
        let mut state = connected_state();
        state
            .apply(Event::SelectSymbol(" btcusdt ".to_string()))
            .unwrap();
        state.apply(Event::AcknowledgeRisk).unwrap();
        state
    }

    #[test]
    fn happy_path_order_flow_keeps_invariants() {
        let mut state = ready_state();
        assert_eq!(state.selected_symbol.as_deref(), Some("BTCUSDT"));
        assert!(state.can_submit_order());

        let transition = state.apply(Event::OrderSubmitted).unwrap();
        assert_eq!(
            transition.from_connection,
            ConnectionState::ConnectedTestnet
        );
        assert_eq!(transition.to_connection, ConnectionState::ConnectedTestnet);
        assert_eq!(state.pending_orders, 1);
        assert!(state.is_consistent());

        state.apply(Event::OrderSettled).unwrap();
        assert_eq!(state.pending_orders, 0);
        assert!(state.is_consistent());
        assert_eq!(state.transition_count, transition.sequence + 1);
    }

    #[test]
    fn order_requires_connection_symbol_and_risk_ack() {
        let mut state = GuiState::new();
        assert!(matches!(
            state.apply(Event::OrderSubmitted),
            Err(TransitionError::InvalidTransition { .. })
        ));

        let mut state = connected_state();
        assert_eq!(
            state.apply(Event::OrderSubmitted),
            Err(TransitionError::SymbolRequired)
        );
        state
            .apply(Event::SelectSymbol("ETHUSDT".to_string()))
            .unwrap();
        assert_eq!(
            state.apply(Event::OrderSubmitted),
            Err(TransitionError::RiskNotAcknowledged)
        );
        assert_eq!(state.pending_orders, 0);
        assert!(state.is_consistent());
    }

    #[test]
    fn rejected_events_leave_state_unchanged() {
        let mut state = ready_state();
        state.apply(Event::OrderSubmitted).unwrap();
        let before = state.clone();

        for event in [
            Event::DisconnectRequested,
            Event::RevokeRisk,
            Event::ClearSymbol,
            Event::ConnectRequested,
            Event::SelectSymbol("!!".to_string()),
        ] {
            assert!(state.apply(event).is_err());
            assert_eq!(state, before);
        }
    }

    #[test]
    fn error_state_recovers_and_resets_risk() {
        let mut state = ready_state();
        state
            .apply(Event::ConnectionFailed("socket closed".to_string()))
            .unwrap();
        assert_eq!(state.connection, ConnectionState::Error);
        assert_eq!(state.last_error.as_deref(), Some("socket closed"));
        assert!(state.is_consistent());
        assert!(!state.can_submit_order());

        state.apply(Event::ClearError).unwrap();
        assert_eq!(state.connection, ConnectionState::Disconnected);
        assert_eq!(state.last_error, None);
        assert!(!state.risk_acknowledged);
        assert!(state.is_consistent());
    }

    #[test]
    fn symbol_normalization_rejects_bad_input() {
        assert_eq!(normalize_symbol(" ethusdt "), Some("ETHUSDT".to_string()));
        assert_eq!(normalize_symbol(""), None);
        assert_eq!(normalize_symbol("ab"), None);
        assert_eq!(normalize_symbol("BTC/USDT"), None);
        assert_eq!(normalize_symbol(&"A".repeat(MAX_SYMBOL_LEN + 1)), None);
    }

    #[test]
    fn pending_limit_and_settle_underflow_are_rejected() {
        let mut state = ready_state();
        assert_eq!(
            state.apply(Event::OrderSettled),
            Err(TransitionError::NoPendingOrders)
        );
        for _ in 0..MAX_PENDING_ORDERS {
            state.apply(Event::OrderSubmitted).unwrap();
        }
        assert!(!state.can_submit_order());
        assert_eq!(
            state.apply(Event::OrderSubmitted),
            Err(TransitionError::TooManyPendingOrders)
        );
        assert_eq!(state.pending_orders, MAX_PENDING_ORDERS);
        assert!(state.is_consistent());
    }

    #[test]
    fn long_mixed_sequence_stays_consistent() {
        let mut state = GuiState::new();
        let events = [
            Event::Navigate(View::Chart),
            Event::SelectSymbol("SOLUSDT".to_string()),
            Event::ConnectRequested,
            Event::ConnectionFailed(String::new()),
            Event::ConnectRequested,
            Event::Connected,
            Event::AcknowledgeRisk,
            Event::Navigate(View::Orders),
            Event::OrderSubmitted,
            Event::OrderSubmitted,
            Event::OrderSettled,
            Event::OrderSettled,
            Event::DisconnectRequested,
        ];
        for (index, event) in events.into_iter().enumerate() {
            let transition = state.apply(event).unwrap();
            assert_eq!(transition.sequence, index as u64 + 1);
            assert!(state.is_consistent());
        }
        assert_eq!(state.connection, ConnectionState::Disconnected);
        assert_eq!(state.view, View::Orders);
        assert!(!state.risk_acknowledged);
    }
}
