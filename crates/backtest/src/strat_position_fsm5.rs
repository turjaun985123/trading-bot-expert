//! Long-only position state machine for strategy backtests.
//!
//! Exactly two states, [`PositionState::Flat`] and
//! [`PositionState::Long`]; shorts do not exist here by design, so a
//! sell signal can only close an open long, never open a short.
//!
//! While long, the machine tracks the entry bar and entry (fill) price,
//! plus the highest and lowest marked prices seen since entry, so callers
//! can evaluate stop-loss and max-hold rules against one source of truth.
//! Closing yields a [`ClosedTrade`] with the gross (pre-fee, pre-slippage)
//! return; costs live elsewhere, so this makes no profitability claim.
//!
//! Transitions are checked: entering while long, exiting while flat,
//! bad prices, and backwards bars are rejected with [`FsmError`] and
//! leave the state unchanged.

/// The two states of the long-only position machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PositionState {
    /// No open position.
    #[default]
    Flat,
    /// A long position is open.
    Long,
}

/// Why a long position was closed, recorded on every [`ClosedTrade`]
/// so reports can split exits by cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitReason {
    /// The strategy's own exit signal fired.
    Signal,
    /// The stop-loss threshold was hit.
    StopLoss,
    /// The maximum holding period elapsed.
    MaxHold,
    /// The data (or fold) ended with the position still open.
    EndOfData,
    /// Closed explicitly by the caller for any other reason.
    Manual,
}

/// A rejected transition. The machine state is unchanged on error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsmError {
    /// `enter` was called while a long position is already open.
    AlreadyLong,
    /// `exit` or `mark` was called while flat.
    NotLong,
    /// Price was not finite and strictly positive.
    InvalidPrice,
    /// Bar index is before the entry bar of the open position.
    BarBeforeEntry,
    /// Bar index is before the previous transition's bar.
    NonMonotonicBar,
}

impl std::fmt::Display for FsmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            FsmError::AlreadyLong => "enter called while already long",
            FsmError::NotLong => "operation requires an open long position",
            FsmError::InvalidPrice => "price must be finite and strictly positive",
            FsmError::BarBeforeEntry => "bar index is before the entry bar",
            FsmError::NonMonotonicBar => "bar index moved backwards",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for FsmError {}

/// Record of an accepted entry transition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entry {
    /// Bar index at which the entry filled.
    pub bar: usize,
    /// Fill price of the entry.
    pub price: f64,
}

/// A completed round trip, returned when a long position closes.
///
/// `gross_return` is the simple price return `exit / entry - 1` before
/// fees and slippage; it is not a net or compounded figure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClosedTrade {
    /// Bar index at which the entry filled.
    pub entry_bar: usize,
    /// Fill price of the entry.
    pub entry_price: f64,
    /// Bar index at which the exit filled.
    pub exit_bar: usize,
    /// Fill price of the exit.
    pub exit_price: f64,
    /// Highest marked price observed while the position was open.
    pub peak_price: f64,
    /// Lowest marked price observed while the position was open.
    pub trough_price: f64,
    /// Why the position was closed.
    pub reason: ExitReason,
}

impl ClosedTrade {
    /// Bars between entry and exit; a same-bar round trip reports `0`.
    pub fn bars_held(&self) -> usize {
        self.exit_bar - self.entry_bar
    }

    /// Gross simple return before fees and slippage.
    pub fn gross_return(&self) -> f64 {
        self.exit_price / self.entry_price - 1.0
    }

    /// Gross return in basis points (1 bp = 0.01%), before costs.
    pub fn gross_return_bps(&self) -> f64 {
        self.gross_return() * 10_000.0
    }

    /// Worst marked excursion from entry, as a simple return.
    pub fn max_adverse_return(&self) -> f64 {
        self.trough_price / self.entry_price - 1.0
    }

    /// Best marked excursion from entry, as a simple return.
    pub fn max_favourable_return(&self) -> f64 {
        self.peak_price / self.entry_price - 1.0
    }
}

/// Internal bookkeeping for the currently open long, if any.
#[derive(Debug, Clone, Copy, PartialEq)]
struct OpenLong {
    entry_bar: usize,
    entry_price: f64,
    peak_price: f64,
    trough_price: f64,
}

/// Long-only flat/long position state machine: one instance per
/// instrument per run/fold. Bars are non-decreasing across transitions;
/// prices must be finite and strictly positive.
#[derive(Debug, Clone, Default)]
pub struct PositionFsm {
    open: Option<OpenLong>,
    last_transition_bar: Option<usize>,
    trades_completed: usize,
}

impl PositionFsm {
    /// Creates a machine in the flat state with no history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Current state: flat or long.
    pub fn state(&self) -> PositionState {
        if self.open.is_some() {
            PositionState::Long
        } else {
            PositionState::Flat
        }
    }

    /// Whether no position is open.
    pub fn is_flat(&self) -> bool {
        self.open.is_none()
    }

    /// Whether a long position is open.
    pub fn is_long(&self) -> bool {
        self.open.is_some()
    }

    /// Number of round trips completed so far.
    pub fn trades_completed(&self) -> usize {
        self.trades_completed
    }

    /// Entry bar of the open position, or `None` while flat.
    pub fn entry_bar(&self) -> Option<usize> {
        self.open.map(|o| o.entry_bar)
    }

    /// Entry fill price of the open position, or `None` while flat.
    pub fn entry_price(&self) -> Option<f64> {
        self.open.map(|o| o.entry_price)
    }

    /// Highest marked price since entry, or `None` while flat.
    pub fn peak_price(&self) -> Option<f64> {
        self.open.map(|o| o.peak_price)
    }

    /// Lowest marked price since entry, or `None` while flat.
    pub fn trough_price(&self) -> Option<f64> {
        self.open.map(|o| o.trough_price)
    }

    /// Bars held as of `current_bar`, or `None` while flat or when
    /// `current_bar` precedes the entry bar.
    pub fn bars_held(&self, current_bar: usize) -> Option<usize> {
        self.open.and_then(|o| current_bar.checked_sub(o.entry_bar))
    }

    /// Unrealized gross return at `current_price`, or `None` while flat
    /// or when the price is not finite and strictly positive.
    pub fn unrealized_return(&self, current_price: f64) -> Option<f64> {
        if !valid_price(current_price) {
            return None;
        }
        self.open.map(|o| current_price / o.entry_price - 1.0)
    }

    /// Whether the open position has been held at least `max_bars` bars
    /// as of `current_bar`. Always `false` while flat.
    pub fn max_hold_reached(&self, current_bar: usize, max_bars: usize) -> bool {
        self.bars_held(current_bar)
            .is_some_and(|held| held >= max_bars)
    }

    /// Whether the unrealized gross return at `current_price` is at or
    /// below `-stop_bps` basis points. Always `false` while flat or on
    /// an invalid price.
    pub fn stop_loss_hit(&self, current_price: f64, stop_bps: f64) -> bool {
        self.unrealized_return(current_price)
            .is_some_and(|ret| ret <= -stop_bps / 10_000.0)
    }

    /// Opens a long filled at `price` on `bar`. Fails if already long,
    /// on a bad price, or if `bar` precedes the previous transition.
    pub fn enter(&mut self, bar: usize, price: f64) -> Result<Entry, FsmError> {
        if self.open.is_some() {
            return Err(FsmError::AlreadyLong);
        }
        if !valid_price(price) {
            return Err(FsmError::InvalidPrice);
        }
        if self.last_transition_bar.is_some_and(|last| bar < last) {
            return Err(FsmError::NonMonotonicBar);
        }
        self.open = Some(OpenLong {
            entry_bar: bar,
            entry_price: price,
            peak_price: price,
            trough_price: price,
        });
        self.last_transition_bar = Some(bar);
        Ok(Entry { bar, price })
    }

    /// Marks the open position at `price` on `bar`, updating the peak
    /// and trough. Returns the unrealized gross return at that price.
    ///
    /// Callers that only mark closes see close-based excursions.
    pub fn mark(&mut self, bar: usize, price: f64) -> Result<f64, FsmError> {
        let open = self.open.as_mut().ok_or(FsmError::NotLong)?;
        if !valid_price(price) {
            return Err(FsmError::InvalidPrice);
        }
        if bar < open.entry_bar {
            return Err(FsmError::BarBeforeEntry);
        }
        open.peak_price = open.peak_price.max(price);
        open.trough_price = open.trough_price.min(price);
        Ok(price / open.entry_price - 1.0)
    }

    /// Closes the open long at `price` on `bar` for `reason`, returning
    /// the round trip and going flat. The exit price is folded into the
    /// peak/trough. Fails while flat, on a bad price, or before entry.
    pub fn exit(
        &mut self,
        bar: usize,
        price: f64,
        reason: ExitReason,
    ) -> Result<ClosedTrade, FsmError> {
        let open = self.open.ok_or(FsmError::NotLong)?;
        if !valid_price(price) {
            return Err(FsmError::InvalidPrice);
        }
        if bar < open.entry_bar {
            return Err(FsmError::BarBeforeEntry);
        }
        self.open = None;
        self.last_transition_bar = Some(bar);
        self.trades_completed += 1;
        Ok(ClosedTrade {
            entry_bar: open.entry_bar,
            entry_price: open.entry_price,
            exit_bar: bar,
            exit_price: price,
            peak_price: open.peak_price.max(price),
            trough_price: open.trough_price.min(price),
            reason,
        })
    }

    /// Resets to flat with no history. For use between runs; mid-fold
    /// it would erase an open position without recording a trade.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// A usable fill/mark price: finite and strictly positive.
fn valid_price(price: f64) -> bool {
    price.is_finite() && price > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-12;

    #[test]
    fn starts_flat_with_no_history() {
        let fsm = PositionFsm::new();
        assert_eq!(fsm.state(), PositionState::Flat);
        assert!(fsm.is_flat());
        assert!(!fsm.is_long());
        assert_eq!(fsm.entry_bar(), None);
        assert_eq!(fsm.entry_price(), None);
        assert_eq!(fsm.trades_completed(), 0);
        assert_eq!(fsm.bars_held(10), None);
        assert_eq!(fsm.unrealized_return(100.0), None);
    }

    #[test]
    fn enter_then_exit_records_round_trip() {
        let mut fsm = PositionFsm::new();
        let entry = fsm.enter(5, 100.0).expect("entry accepted");
        assert_eq!(entry.bar, 5);
        assert!((entry.price - 100.0).abs() < EPS);
        assert_eq!(fsm.state(), PositionState::Long);
        assert_eq!(fsm.entry_bar(), Some(5));

        let trade = fsm.exit(15, 110.0, ExitReason::Signal).expect("exit ok");
        assert_eq!(trade.entry_bar, 5);
        assert_eq!(trade.exit_bar, 15);
        assert_eq!(trade.bars_held(), 10);
        assert!((trade.gross_return() - 0.10).abs() < EPS);
        assert!((trade.gross_return_bps() - 1_000.0).abs() < 1e-9);
        assert_eq!(trade.reason, ExitReason::Signal);
        assert!(fsm.is_flat());
        assert_eq!(fsm.trades_completed(), 1);
    }

    #[test]
    fn losing_trade_reports_negative_gross_return() {
        let mut fsm = PositionFsm::new();
        fsm.enter(0, 200.0).expect("entry accepted");
        let trade = fsm.exit(3, 194.0, ExitReason::StopLoss).expect("exit ok");
        assert!((trade.gross_return() - (-0.03)).abs() < EPS);
        assert_eq!(trade.reason, ExitReason::StopLoss);
    }

    #[test]
    fn double_entry_is_rejected_and_state_kept() {
        let mut fsm = PositionFsm::new();
        fsm.enter(1, 100.0).expect("entry accepted");
        assert_eq!(fsm.enter(2, 101.0), Err(FsmError::AlreadyLong));
        assert_eq!(fsm.entry_bar(), Some(1));
        assert!((fsm.entry_price().expect("long") - 100.0).abs() < EPS);
    }

    #[test]
    fn exit_and_mark_while_flat_are_rejected() {
        let mut fsm = PositionFsm::new();
        assert_eq!(
            fsm.exit(0, 100.0, ExitReason::Signal),
            Err(FsmError::NotLong)
        );
        assert_eq!(fsm.mark(0, 100.0), Err(FsmError::NotLong));
        assert!(fsm.is_flat());
        assert_eq!(fsm.trades_completed(), 0);
    }

    #[test]
    fn invalid_prices_are_rejected() {
        let mut fsm = PositionFsm::new();
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(fsm.enter(0, bad), Err(FsmError::InvalidPrice));
        }
        assert!(fsm.is_flat());
        fsm.enter(0, 100.0).expect("entry accepted");
        assert_eq!(
            fsm.exit(1, f64::NAN, ExitReason::Signal),
            Err(FsmError::InvalidPrice)
        );
        assert!(fsm.is_long(), "failed exit must keep the position open");
    }

    #[test]
    fn bars_cannot_move_backwards() {
        let mut fsm = PositionFsm::new();
        fsm.enter(10, 100.0).expect("entry accepted");
        assert_eq!(fsm.mark(9, 101.0), Err(FsmError::BarBeforeEntry));
        assert_eq!(
            fsm.exit(9, 101.0, ExitReason::Signal),
            Err(FsmError::BarBeforeEntry)
        );
        fsm.exit(12, 101.0, ExitReason::Signal).expect("exit ok");
        assert_eq!(fsm.enter(11, 102.0), Err(FsmError::NonMonotonicBar));
        fsm.enter(12, 102.0).expect("same-bar re-entry accepted");
    }

    #[test]
    fn marks_track_peak_trough_and_excursions() {
        let mut fsm = PositionFsm::new();
        fsm.enter(0, 100.0).expect("entry accepted");
        let ret = fsm.mark(1, 95.0).expect("mark accepted");
        assert!((ret - (-0.05)).abs() < EPS);
        fsm.mark(2, 120.0).expect("mark accepted");
        assert!((fsm.peak_price().expect("long") - 120.0).abs() < EPS);
        assert!((fsm.trough_price().expect("long") - 95.0).abs() < EPS);

        let trade = fsm.exit(3, 105.0, ExitReason::MaxHold).expect("exit ok");
        assert!((trade.max_adverse_return() - (-0.05)).abs() < EPS);
        assert!((trade.max_favourable_return() - 0.20).abs() < EPS);
        assert_eq!(trade.reason, ExitReason::MaxHold);
    }

    #[test]
    fn hold_and_stop_helpers_follow_open_position() {
        let mut fsm = PositionFsm::new();
        assert!(!fsm.max_hold_reached(1_000, 96));
        assert!(!fsm.stop_loss_hit(1.0, 300.0));
        fsm.enter(10, 100.0).expect("entry accepted");
        assert_eq!(fsm.bars_held(10), Some(0));
        assert_eq!(fsm.bars_held(9), None);
        assert!(!fsm.max_hold_reached(105, 96));
        assert!(fsm.max_hold_reached(106, 96));
        assert!(!fsm.stop_loss_hit(97.5, 300.0));
        assert!(fsm.stop_loss_hit(97.0, 300.0));
        assert!(!fsm.stop_loss_hit(f64::NAN, 300.0));
        let unrealized = fsm.unrealized_return(103.0).expect("long");
        assert!((unrealized - 0.03).abs() < EPS);
    }

    #[test]
    fn reentry_after_exit_counts_each_trade_and_reset_clears() {
        let mut fsm = PositionFsm::new();
        fsm.enter(0, 100.0).expect("entry accepted");
        fsm.exit(1, 101.0, ExitReason::Signal).expect("exit ok");
        fsm.enter(2, 101.0).expect("re-entry accepted");
        let trade = fsm.exit(2, 101.0, ExitReason::EndOfData).expect("exit ok");
        assert_eq!(trade.bars_held(), 0);
        assert!(trade.gross_return().abs() < EPS);
        assert_eq!(fsm.trades_completed(), 2);

        fsm.reset();
        assert!(fsm.is_flat());
        assert_eq!(fsm.trades_completed(), 0);
        fsm.enter(0, 50.0).expect("entry after reset accepted");
    }
}
