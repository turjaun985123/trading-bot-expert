//! Long/flat signal state machine for walk-forward backtesting.
//!
//! Long-only: desired exposure is fully long or flat, never short or
//! leveraged. Signals come from moving averages of a *closed* bar, so the
//! caller fills transitions at the next bar's open. This module decides
//! transitions only; it places no orders, models no fees/slippage, and
//! claims no signal is profitable.
//!
//! Fast above slow desires long, fast below slow desires flat, an exact
//! tie holds the current position (no churn), and a missing/non-finite
//! average (warmup) also holds rather than inventing a signal. Callers can
//! [`SignalState::force_flat`] at a fold boundary so exposure never leaks
//! silently into the next fold.

/// Current exposure of the long-only strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Position {
    Flat,
    Long,
}

impl Position {
    /// Returns `true` when this position is long.
    pub fn is_long(self) -> bool {
        matches!(self, Position::Long)
    }

    /// Returns `true` when this position is flat.
    pub fn is_flat(self) -> bool {
        matches!(self, Position::Flat)
    }
}

/// Signal derived from one pair of closed-bar moving averages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Signal {
    Bullish,
    Bearish,
    Neutral,
    Unavailable,
}

impl Signal {
    /// Desired position, or `None` when the signal says to hold.
    pub fn desired_position(self) -> Option<Position> {
        match self {
            Signal::Bullish => Some(Position::Long),
            Signal::Bearish => Some(Position::Flat),
            Signal::Neutral | Signal::Unavailable => None,
        }
    }
}

/// What happened when one closed bar was fed to the state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transition {
    EnterLong,
    ExitLong,
    HoldLong,
    StayFlat,
}

impl Transition {
    /// Returns `true` when exposure changed and a fill is required.
    pub fn changed_position(self) -> bool {
        matches!(self, Transition::EnterLong | Transition::ExitLong)
    }

    /// Position held after this transition.
    pub fn resulting_position(self) -> Position {
        match self {
            Transition::EnterLong | Transition::HoldLong => Position::Long,
            Transition::ExitLong | Transition::StayFlat => Position::Flat,
        }
    }
}

/// Classifies a fast/slow moving-average pair from a closed bar.
///
/// Returns [`Signal::Unavailable`] if either value is `None` or non-finite,
/// so warmup bars can never fabricate an entry or an exit.
pub fn classify(fast: Option<f64>, slow: Option<f64>) -> Signal {
    let (Some(fast), Some(slow)) = (fast, slow) else {
        return Signal::Unavailable;
    };
    if !fast.is_finite() || !slow.is_finite() {
        return Signal::Unavailable;
    }
    match fast.partial_cmp(&slow) {
        Some(std::cmp::Ordering::Greater) => Signal::Bullish,
        Some(std::cmp::Ordering::Less) => Signal::Bearish,
        Some(std::cmp::Ordering::Equal) => Signal::Neutral,
        None => Signal::Unavailable,
    }
}

/// Computes the transition between two positions.
pub fn transition_between(from: Position, to: Position) -> Transition {
    match (from, to) {
        (Position::Flat, Position::Long) => Transition::EnterLong,
        (Position::Long, Position::Flat) => Transition::ExitLong,
        (Position::Long, Position::Long) => Transition::HoldLong,
        (Position::Flat, Position::Flat) => Transition::StayFlat,
    }
}

/// Stateful long/flat machine fed one closed bar at a time.
///
/// Counters are measured facts about the bars fed in: `bars_seen` counts
/// every bar, `bars_long` counts bars whose resulting position was long,
/// and `entries`/`exits` count exposure changes. They describe exposure,
/// not performance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignalState {
    position: Position,
    last_signal: Signal,
    bars_seen: u64,
    bars_long: u64,
    entries: u64,
    exits: u64,
    unavailable_bars: u64,
}

impl Default for SignalState {
    fn default() -> Self {
        Self::new()
    }
}

impl SignalState {
    /// Creates a machine that starts flat, as every fold should.
    pub fn new() -> Self {
        Self {
            position: Position::Flat,
            last_signal: Signal::Unavailable,
            bars_seen: 0,
            bars_long: 0,
            entries: 0,
            exits: 0,
            unavailable_bars: 0,
        }
    }

    pub fn position(&self) -> Position {
        self.position
    }

    pub fn is_long(&self) -> bool {
        self.position.is_long()
    }

    pub fn last_signal(&self) -> Signal {
        self.last_signal
    }

    pub fn bars_seen(&self) -> u64 {
        self.bars_seen
    }

    pub fn bars_long(&self) -> u64 {
        self.bars_long
    }

    pub fn entries(&self) -> u64 {
        self.entries
    }

    pub fn exits(&self) -> u64 {
        self.exits
    }

    pub fn unavailable_bars(&self) -> u64 {
        self.unavailable_bars
    }

    /// Fraction of seen bars spent long, in `[0.0, 1.0]`; `0.0` if none.
    pub fn exposure_fraction(&self) -> f64 {
        if self.bars_seen == 0 {
            0.0
        } else {
            self.bars_long as f64 / self.bars_seen as f64
        }
    }

    /// Feeds one closed bar; fill any change at the next bar's open.
    pub fn on_closed_bar(&mut self, fast: Option<f64>, slow: Option<f64>) -> Transition {
        self.on_signal(classify(fast, slow))
    }

    /// Feeds one pre-classified signal and returns the transition.
    pub fn on_signal(&mut self, signal: Signal) -> Transition {
        self.bars_seen += 1;
        self.last_signal = signal;
        if signal == Signal::Unavailable {
            self.unavailable_bars += 1;
        }
        let target = signal.desired_position().unwrap_or(self.position);
        let transition = transition_between(self.position, target);
        self.apply(transition);
        transition
    }

    /// Forces flat (e.g. fold end), counting an exit if long, no bar seen.
    pub fn force_flat(&mut self) -> Transition {
        let transition = transition_between(self.position, Position::Flat);
        if transition == Transition::ExitLong {
            self.exits += 1;
            self.position = Position::Flat;
        }
        transition
    }

    /// Resets to the initial flat state with zeroed counters.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    fn apply(&mut self, transition: Transition) {
        match transition {
            Transition::EnterLong => self.entries += 1,
            Transition::ExitLong => self.exits += 1,
            Transition::HoldLong | Transition::StayFlat => {}
        }
        self.position = transition.resulting_position();
        if self.position.is_long() {
            self.bars_long += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_orders_averages_and_handles_ties() {
        assert_eq!(classify(Some(11.0), Some(10.0)), Signal::Bullish);
        assert_eq!(classify(Some(9.0), Some(10.0)), Signal::Bearish);
        assert_eq!(classify(Some(10.0), Some(10.0)), Signal::Neutral);
    }

    #[test]
    fn classify_rejects_missing_and_non_finite_values() {
        assert_eq!(classify(None, Some(10.0)), Signal::Unavailable);
        assert_eq!(classify(Some(10.0), None), Signal::Unavailable);
        assert_eq!(classify(Some(f64::NAN), Some(10.0)), Signal::Unavailable);
        assert_eq!(
            classify(Some(f64::INFINITY), Some(10.0)),
            Signal::Unavailable
        );
    }

    #[test]
    fn starts_flat_and_enters_on_first_bullish_bar() {
        let mut state = SignalState::new();
        assert!(state.position().is_flat());
        let transition = state.on_closed_bar(Some(11.0), Some(10.0));
        assert_eq!(transition, Transition::EnterLong);
        assert!(transition.changed_position());
        assert!(state.is_long());
        assert_eq!(state.entries(), 1);
        assert_eq!(state.exits(), 0);
    }

    #[test]
    fn repeated_bullish_bars_hold_without_extra_entries() {
        let mut state = SignalState::new();
        assert_eq!(state.on_signal(Signal::Bullish), Transition::EnterLong);
        assert_eq!(state.on_signal(Signal::Bullish), Transition::HoldLong);
        assert_eq!(state.on_signal(Signal::Bullish), Transition::HoldLong);
        assert_eq!(state.entries(), 1);
        assert_eq!(state.bars_long(), 3);
        assert_eq!(state.bars_seen(), 3);
    }

    #[test]
    fn bearish_bar_exits_and_further_bearish_bars_stay_flat() {
        let mut state = SignalState::new();
        state.on_signal(Signal::Bullish);
        assert_eq!(state.on_signal(Signal::Bearish), Transition::ExitLong);
        assert_eq!(state.on_signal(Signal::Bearish), Transition::StayFlat);
        assert!(state.position().is_flat());
        assert_eq!(state.exits(), 1);
        assert_eq!(state.bars_long(), 1);
    }

    #[test]
    fn neutral_and_unavailable_bars_hold_current_position() {
        let mut state = SignalState::new();
        assert_eq!(state.on_signal(Signal::Neutral), Transition::StayFlat);
        assert_eq!(state.on_closed_bar(None, None), Transition::StayFlat);
        state.on_signal(Signal::Bullish);
        assert_eq!(state.on_signal(Signal::Neutral), Transition::HoldLong);
        assert_eq!(
            state.on_closed_bar(Some(f64::NAN), Some(1.0)),
            Transition::HoldLong
        );
        assert_eq!(state.entries(), 1);
        assert_eq!(state.exits(), 0);
        assert_eq!(state.unavailable_bars(), 2);
    }

    #[test]
    fn reentry_after_exit_counts_a_second_trade() {
        let mut state = SignalState::new();
        for signal in [
            Signal::Bullish,
            Signal::Bearish,
            Signal::Bullish,
            Signal::Bearish,
        ] {
            state.on_signal(signal);
        }
        assert_eq!(state.entries(), 2);
        assert_eq!(state.exits(), 2);
        assert_eq!(state.bars_long(), 2);
        assert!((state.exposure_fraction() - 0.5).abs() < 1e-12);
    }

    #[test]
    fn force_flat_at_fold_end_counts_exit_without_a_bar() {
        let mut state = SignalState::new();
        state.on_signal(Signal::Bullish);
        assert_eq!(state.force_flat(), Transition::ExitLong);
        assert!(state.position().is_flat());
        assert_eq!(state.exits(), 1);
        assert_eq!(state.bars_seen(), 1);
        assert_eq!(state.force_flat(), Transition::StayFlat);
        assert_eq!(state.exits(), 1);
    }

    #[test]
    fn reset_and_empty_exposure_are_clean() {
        let mut state = SignalState::new();
        assert!((state.exposure_fraction() - 0.0).abs() < 1e-12);
        state.on_signal(Signal::Bullish);
        state.reset();
        assert_eq!(state, SignalState::new());
        assert_eq!(state.last_signal(), Signal::Unavailable);
        assert_eq!(
            transition_between(Position::Flat, Position::Flat),
            Transition::StayFlat
        );
    }
}
