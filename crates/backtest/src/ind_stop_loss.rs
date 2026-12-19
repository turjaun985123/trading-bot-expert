//! Fixed stop-loss trigger logic, in basis points below the entry price.
//!
//! The Step 5 RSI strategies exit a long position when price falls
//! 300 bps (3%) below the entry fill, if the RSI exit or the 96-bar
//! max-hold has not fired first. Semantics for walk-forward
//! backtesting (closed-bar signal, next-open fill, long-only):
//!
//! * **Fixed anchor, not trailing.** The stop is computed once from
//!   the entry fill: `entry * (1 - bps / 10_000)`. It never ratchets
//!   up, never moves to breakeven, and excludes fees/slippage, so the
//!   realised loss on a stopped trade exceeds the nominal bps.
//! * **Closed-bar evaluation only.** The trigger tests bar *closes*,
//!   never intrabar lows: a wick below the stop that closes back
//!   above it does not trigger. A close at or below the stop does.
//! * **Signal bar is not the fill bar.** A triggering close schedules
//!   the exit at the next bar's open (outside this module); a gap
//!   through the stop makes the realised exit worse than the stop
//!   price, which is never assumed as a fill.
//! * **Latched, gap-tolerant.** One position yields at most one stop
//!   event. Non-finite or non-positive prices are gaps: an invalid
//!   entry is refused, an invalid close neither triggers nor clears
//!   the position and is not counted as an evaluated bar.
//!
//! Whether a stop helps is decided by the out-of-sample
//! walk-forward gate after costs; negative results stay negative.

/// Basis points in a whole unit: 10_000 bps = 100%.
pub const BASIS_POINTS_PER_WHOLE: f64 = 10_000.0;

/// Stop distance used by the Step 5 RSI strategies: 300 bps (3%).
pub const DEFAULT_STOP_LOSS_BPS: f64 = 300.0;

/// Stop-loss distance below entry, in bps. Valid when finite with
/// `0.0 < bps < 10_000.0` (0 triggers at entry; 10_000 puts the
/// stop at zero, unreachable by any valid close).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StopLossConfig {
    /// Permitted loss from entry before the stop triggers, in bps.
    pub bps: f64,
}

impl StopLossConfig {
    /// Create a configuration, or `None` if `bps` is invalid.
    pub fn new(bps: f64) -> Option<Self> {
        let config = Self { bps };
        if config.is_valid() {
            Some(config)
        } else {
            None
        }
    }

    /// The Step 5 default: [`DEFAULT_STOP_LOSS_BPS`] (300 bps).
    pub fn step5_default() -> Self {
        Self {
            bps: DEFAULT_STOP_LOSS_BPS,
        }
    }

    /// Whether the distance is finite and in `(0, 10_000)` bps.
    pub fn is_valid(&self) -> bool {
        self.bps.is_finite() && self.bps > 0.0 && self.bps < BASIS_POINTS_PER_WHOLE
    }

    /// The distance as a fraction of entry (300 bps = 0.03).
    pub fn fraction(&self) -> f64 {
        self.bps / BASIS_POINTS_PER_WHOLE
    }

    /// Stop price for an entry fill, or `None` if either is invalid.
    pub fn stop_price(&self, entry_price: f64) -> Option<f64> {
        stop_price(entry_price, self.bps)
    }
}

impl Default for StopLossConfig {
    fn default() -> Self {
        Self::step5_default()
    }
}

/// Whether a value can be a price: finite and strictly positive.
fn is_valid_price(price: f64) -> bool {
    price.is_finite() && price > 0.0
}

/// Stop price `bps` below `entry_price`, or `None` if invalid.
pub fn stop_price(entry_price: f64, bps: f64) -> Option<f64> {
    if !is_valid_price(entry_price) || StopLossConfig::new(bps).is_none() {
        return None;
    }
    Some(entry_price * (1.0 - bps / BASIS_POINTS_PER_WHOLE))
}

/// Signed loss from entry to `price`, in bps of entry: positive
/// below entry, negative above it. `None` if either is invalid.
pub fn loss_bps(entry_price: f64, price: f64) -> Option<f64> {
    if !is_valid_price(entry_price) || !is_valid_price(price) {
        return None;
    }
    Some((entry_price - price) / entry_price * BASIS_POINTS_PER_WHOLE)
}

/// Remaining distance from `close` to the stop, in bps of entry:
/// positive above it, negative through it. `None` if invalid.
pub fn remaining_buffer_bps(entry_price: f64, close: f64, config: StopLossConfig) -> Option<f64> {
    if !config.is_valid() {
        return None;
    }
    loss_bps(entry_price, close).map(|loss| config.bps - loss)
}

/// Whether a closed bar at `close` triggers a stop `bps` below
/// `entry_price`. Invalid inputs never trigger.
pub fn is_stop_triggered(entry_price: f64, close: f64, bps: f64) -> bool {
    match stop_price(entry_price, bps) {
        Some(stop) => is_valid_price(close) && close <= stop,
        None => false,
    }
}

/// Tracker state for one position's stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StopLossState {
    /// No position open; closes are ignored.
    Idle,
    /// Position open; each valid close is tested against the stop.
    Open,
    /// The stop has fired and is latched until the position closes.
    Triggered,
}

/// One stop-loss trigger, stamped with the closed bar that fired
/// it. No field is a fill price; the exit fills next open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StopLossEvent {
    /// Index of the closed bar whose close reached the stop.
    pub index: usize,
    /// Bar at whose open the entry filled (0 via `open`).
    pub entry_index: usize,
    /// Entry fill price the stop was anchored to.
    pub entry_price: f64,
    /// Fixed stop price, `entry_price * (1 - bps / 10_000)`.
    pub stop_price: f64,
    /// Close of the triggering bar (at or below `stop_price`).
    pub close: f64,
    /// Loss to the triggering close, in bps (>= configured).
    pub loss_bps: f64,
    /// Valid closes evaluated, trigger bar included.
    pub bars_evaluated: usize,
}

impl StopLossEvent {
    /// How far past the stop the close landed, in bps of entry
    /// (non-negative; large values mark a gap through the stop).
    pub fn overshoot_bps(&self, config: StopLossConfig) -> f64 {
        self.loss_bps - config.bps
    }

    /// Loss to the triggering close as a fraction of entry, before
    /// exit fees and slippage.
    pub fn loss_fraction(&self) -> f64 {
        self.loss_bps / BASIS_POINTS_PER_WHOLE
    }
}

/// Stateful stop tracker for bar-by-bar replay, one long position
/// at a time: open at the entry fill, feed closes, and on an event
/// exit next open then [`StopLossTracker::close_position`].
#[derive(Debug, Clone)]
pub struct StopLossTracker {
    config: StopLossConfig,
    state: StopLossState,
    entry_price: Option<f64>,
    entry_index: usize,
    bars_evaluated: usize,
    next_index: usize,
}

impl StopLossTracker {
    /// A fresh tracker in [`StopLossState::Idle`]. An invalid
    /// config makes [`StopLossTracker::open`] always refuse.
    pub fn new(config: StopLossConfig) -> Self {
        Self {
            config,
            state: StopLossState::Idle,
            entry_price: None,
            entry_index: 0,
            bars_evaluated: 0,
            next_index: 0,
        }
    }

    /// The stop distance in use.
    pub fn config(&self) -> StopLossConfig {
        self.config
    }

    /// Current state: idle, open, or triggered (latched).
    pub fn state(&self) -> StopLossState {
        self.state
    }

    /// `true` after the stop fired, until the position is closed.
    pub fn is_triggered(&self) -> bool {
        self.state == StopLossState::Triggered
    }

    /// Entry fill price of the current position, `None` when idle.
    pub fn entry_price(&self) -> Option<f64> {
        self.entry_price
    }

    /// Fixed stop price of the current position, `None` when idle.
    pub fn stop_price(&self) -> Option<f64> {
        self.entry_price
            .and_then(|entry| self.config.stop_price(entry))
    }

    /// Valid closes evaluated for the current position so far.
    pub fn bars_evaluated(&self) -> usize {
        self.bars_evaluated
    }

    /// Open a position anchored at `entry_price`, entry index 0.
    /// Refused (returns `false`, changes nothing) if a position is
    /// already open/triggered or the entry/config is invalid.
    pub fn open(&mut self, entry_price: f64) -> bool {
        self.open_at(0, entry_price)
    }

    /// Open a position filled at bar `entry_index`'s open; the next
    /// [`StopLossTracker::update`] tests that bar's own close.
    /// Refusal rules as in [`StopLossTracker::open`].
    pub fn open_at(&mut self, entry_index: usize, entry_price: f64) -> bool {
        if self.state != StopLossState::Idle
            || !self.config.is_valid()
            || !is_valid_price(entry_price)
        {
            return false;
        }
        self.state = StopLossState::Open;
        self.entry_price = Some(entry_price);
        self.entry_index = entry_index;
        self.bars_evaluated = 0;
        self.next_index = entry_index;
        true
    }

    /// Feed the next closed bar's close, stamping any event with the
    /// internal counter (from the entry index, counting every call).
    pub fn update(&mut self, close: f64) -> Option<StopLossEvent> {
        let index = self.next_index;
        self.update_at(index, close)
    }

    /// Feed one closed bar's close with an explicit index; returns
    /// the event on the first close at or below the stop. Invalid
    /// closes and idle/triggered calls return `None`.
    pub fn update_at(&mut self, index: usize, close: f64) -> Option<StopLossEvent> {
        self.next_index = index.saturating_add(1);
        if self.state != StopLossState::Open || !is_valid_price(close) {
            return None;
        }
        let entry_price = self.entry_price?;
        self.bars_evaluated += 1;
        let stop = self.config.stop_price(entry_price)?;
        if close > stop {
            return None;
        }
        self.state = StopLossState::Triggered;
        Some(StopLossEvent {
            index,
            entry_index: self.entry_index,
            entry_price,
            stop_price: stop,
            close,
            // Both prices are valid here; fall back rather than panic.
            loss_bps: loss_bps(entry_price, close).unwrap_or(self.config.bps),
            bars_evaluated: self.bars_evaluated,
        })
    }

    /// Close the current position (after the exit fill, or when
    /// another exit rule fires first). Safe when idle.
    pub fn close_position(&mut self) {
        self.state = StopLossState::Idle;
        self.entry_price = None;
        self.entry_index = 0;
        self.bars_evaluated = 0;
    }

    /// Fresh tracker: idle, no entry, counter reset, config kept.
    /// Use between independent series or walk-forward folds.
    pub fn reset(&mut self) {
        self.close_position();
        self.next_index = 0;
    }
}

/// First stop trigger in a series of closes entered at
/// `entry_price`, indexed relative to the slice; invalid closes are
/// gaps. `None` if no close reaches the stop or inputs invalid.
pub fn first_stop_loss(
    entry_price: f64,
    closes: &[f64],
    config: StopLossConfig,
) -> Option<StopLossEvent> {
    let mut tracker = StopLossTracker::new(config);
    if !tracker.open(entry_price) {
        return None;
    }
    for (index, &close) in closes.iter().enumerate() {
        if let Some(event) = tracker.update_at(index, close) {
            return Some(event);
        }
    }
    None
}

/// Whether any close in `closes` triggers the stop. See
/// [`first_stop_loss`] for the exact semantics.
pub fn stop_triggered_in_series(entry_price: f64, closes: &[f64], config: StopLossConfig) -> bool {
    first_stop_loss(entry_price, closes, config).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> StopLossConfig {
        StopLossConfig::new(300.0).expect("300 bps is valid")
    }

    #[test]
    fn config_validation_and_default() {
        assert!(StopLossConfig::new(300.0).is_some());
        assert!(StopLossConfig::new(0.5).is_some());
        assert!(StopLossConfig::new(9_999.0).is_some());
        for bad in [0.0, -300.0, 10_000.0, f64::NAN, f64::INFINITY] {
            assert!(StopLossConfig::new(bad).is_none());
        }
        let default = StopLossConfig::default();
        assert!((default.bps - DEFAULT_STOP_LOSS_BPS).abs() < 1e-12);
        assert!((default.fraction() - 0.03).abs() < 1e-12);
        assert!(default.is_valid());
    }

    #[test]
    fn stop_price_and_loss_math() {
        let stop = stop_price(100.0, 300.0).expect("valid inputs");
        assert!((stop - 97.0).abs() < 1e-12);
        let btc_stop = config().stop_price(97_500.0).expect("valid entry");
        assert!((btc_stop - 94_575.0).abs() < 1e-9);
        for bad in [0.0, -100.0, f64::NAN] {
            assert!(stop_price(bad, 300.0).is_none());
        }
        assert!(stop_price(100.0, 0.0).is_none());
        // Loss is signed: below entry positive, at entry zero, above
        // entry negative (a gain).
        assert!((loss_bps(100.0, 97.0).expect("valid") - 300.0).abs() < 1e-9);
        assert!(loss_bps(100.0, 100.0).expect("valid").abs() < 1e-12);
        assert!((loss_bps(100.0, 104.0).expect("valid") + 400.0).abs() < 1e-9);
        assert!(loss_bps(100.0, f64::INFINITY).is_none());
    }

    #[test]
    fn close_at_stop_triggers_just_above_does_not() {
        assert!(!is_stop_triggered(100.0, 97.01, 300.0));
        assert!(is_stop_triggered(100.0, 97.0, 300.0));
        assert!(is_stop_triggered(100.0, 96.99, 300.0));
        assert!(!is_stop_triggered(100.0, f64::NAN, 300.0));
        assert!(!is_stop_triggered(0.0, 50.0, 300.0));
        // Buffer shrinks to zero exactly at the stop, then negative.
        let buffer = remaining_buffer_bps(100.0, 98.5, config()).expect("valid");
        assert!((buffer - 150.0).abs() < 1e-9);
        let at_stop = remaining_buffer_bps(100.0, 97.0, config()).expect("valid");
        assert!(at_stop.abs() < 1e-9);
        let through = remaining_buffer_bps(100.0, 95.0, config()).expect("valid");
        assert!((through + 200.0).abs() < 1e-9);
    }

    #[test]
    fn closed_bar_only_wick_below_stop_is_ignored() {
        // Only closes are fed: bars may have wicked below 97, but
        // every close before index 4 is above the stop. The trigger
        // is stamped with that bar; the next-open exit fill is
        // deliberately not part of the event.
        let closes = [99.0, 97.4, 98.2, 97.05, 96.8, 95.0];
        let event = first_stop_loss(100.0, &closes, config()).expect("96.8 triggers");
        assert_eq!(event.index, 4);
        assert_eq!(event.bars_evaluated, 5);
        assert!((event.close - 96.8).abs() < 1e-12);
        assert!((event.stop_price - 97.0).abs() < 1e-12);
        assert!((event.loss_bps - 320.0).abs() < 1e-9);
        assert!((event.overshoot_bps(config()) - 20.0).abs() < 1e-9);
        assert!((event.loss_fraction() - 0.032).abs() < 1e-12);
        assert!(!stop_triggered_in_series(100.0, &closes[..4], config()));
        assert!(stop_triggered_in_series(100.0, &closes, config()));
        assert!(first_stop_loss(100.0, &[], config()).is_none());
        // Gap far through the stop: overshoot shows the nominal
        // 300 bps was not the realised loss.
        let gap = first_stop_loss(100.0, &[99.5, 90.0], config()).expect("gap");
        assert!((gap.loss_bps - 1_000.0).abs() < 1e-9);
        assert!((gap.overshoot_bps(config()) - 700.0).abs() < 1e-9);
    }

    #[test]
    fn stop_is_fixed_not_trailing() {
        // Run to 120, fall to 98: a trailing stop would have fired
        // near 116.4; the stop anchored at the 100 entry does not.
        let mut tracker = StopLossTracker::new(config());
        assert!(tracker.open(100.0));
        for close in [110.0, 120.0, 112.0, 104.0, 98.0] {
            assert!(tracker.update(close).is_none());
        }
        assert_eq!(tracker.state(), StopLossState::Open);
        let stop = tracker.stop_price().expect("position open");
        assert!((stop - 97.0).abs() < 1e-12);
        let event = tracker.update(97.0).expect("fixed stop reached");
        assert_eq!(event.index, 5);
        assert!(event.overshoot_bps(config()).abs() < 1e-9);
    }

    #[test]
    fn trigger_latches_until_position_closed() {
        let mut tracker = StopLossTracker::new(config());
        assert!(tracker.open_at(10, 100.0));
        assert!(tracker.update_at(10, 99.0).is_none());
        let event = tracker.update_at(11, 96.0).expect("stop fires");
        assert_eq!(event.entry_index, 10);
        assert_eq!(event.bars_evaluated, 2);
        assert!(tracker.is_triggered());
        // Latched: deeper closes report nothing, new entry refused.
        assert!(tracker.update_at(12, 90.0).is_none());
        assert!(!tracker.open_at(13, 90.0));
        tracker.close_position();
        assert_eq!(tracker.state(), StopLossState::Idle);
        assert_eq!(tracker.entry_price(), None);
        assert_eq!(tracker.bars_evaluated(), 0);
        // A fresh position re-anchors at its own entry.
        assert!(tracker.open_at(13, 90.0));
        let stop = tracker.stop_price().expect("position open");
        assert!((stop - 87.3).abs() < 1e-12);
        assert!(tracker.update_at(13, 88.0).is_none());
        assert!(tracker.update_at(14, 87.3).is_some());
        // External exit (RSI/max-hold) also clears the anchor, and
        // reset rewinds the counter for the next fold.
        tracker.close_position();
        assert!(tracker.update(50.0).is_none());
        tracker.reset();
        assert!((tracker.config().bps - 300.0).abs() < 1e-12);
        assert!(tracker.open(50.0));
        let event = tracker.update(48.5).expect("300 bps below 50");
        assert_eq!(event.index, 0);
    }

    #[test]
    fn invalid_prices_are_gaps_not_triggers() {
        let mut tracker = StopLossTracker::new(config());
        assert!(!tracker.open(0.0));
        assert!(!tracker.open(f64::NAN));
        assert_eq!(tracker.state(), StopLossState::Idle);
        assert!(tracker.update(50.0).is_none()); // idle: ignored
        assert!(tracker.open(100.0));
        // Second open refused; the anchor does not move.
        assert!(!tracker.open(80.0));
        assert!((tracker.entry_price().expect("open") - 100.0).abs() < 1e-12);
        // Invalid closes neither trigger nor count as evaluated.
        for bad in [f64::NAN, 0.0, -5.0] {
            assert!(tracker.update(bad).is_none());
        }
        assert_eq!(tracker.state(), StopLossState::Open);
        assert_eq!(tracker.bars_evaluated(), 0);
        let event = tracker.update(96.5).expect("valid close triggers");
        assert_eq!(event.bars_evaluated, 1);
        // Counter counts the three gap closes, entry bar is index 0.
        assert_eq!(event.index, 3);
    }

    #[test]
    fn entry_bar_close_is_first_test_and_buffer_tracks() {
        // Entry fills at bar 40's open; its close is the first test,
        // so a same-bar collapse through the stop fires at once.
        let mut tracker = StopLossTracker::new(config());
        assert!(tracker.open_at(40, 200.0));
        let buffer = remaining_buffer_bps(200.0, 197.0, config()).expect("valid");
        assert!((buffer - 150.0).abs() < 1e-9);
        let event = tracker.update(194.0).expect("entry bar triggers");
        assert_eq!(event.index, 40);
        assert_eq!(event.entry_index, 40);
        assert_eq!(event.bars_evaluated, 1);
        assert!((event.loss_bps - 300.0).abs() < 1e-9);
    }

    #[test]
    fn invalid_config_never_opens_or_triggers() {
        let bad = StopLossConfig { bps: 0.0 };
        assert!(!bad.is_valid());
        assert!(bad.stop_price(100.0).is_none());
        assert!(remaining_buffer_bps(100.0, 90.0, bad).is_none());
        assert!(first_stop_loss(100.0, &[50.0], bad).is_none());
        assert!(first_stop_loss(-100.0, &[50.0], config()).is_none());
        let mut tracker = StopLossTracker::new(bad);
        assert!(!tracker.open(100.0));
        assert!(tracker.update(50.0).is_none());
        assert_eq!(tracker.state(), StopLossState::Idle);
    }
}
