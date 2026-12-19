//! Max-hold-bars exit logic and bars-in-position counting.
//!
//! Step 5 RSI strategies cap each long at [`DEFAULT_MAX_HOLD_BARS`]
//! bars (96 x 15m = 24h), alongside the RSI exit and 300 bps stop.
//! This module owns only the time exit and claims no profitability.
//!
//! Counting (closed-bar signal, next-open fill): `entry_bar` is the
//! bar whose open filled the entry; at its close 1 bar is held, and
//! at the close of `b >= entry_bar`, held is `b - entry_bar + 1`.
//! The exit signals at the close of `entry_bar + cap - 1` and fills
//! at the next open, so exactly `cap` bars are held between fills.
//! If another exit closes first, call [`MaxHoldTracker::close`] so
//! no stale event fires. Counting is by index over a contiguous
//! series and does not reset at fold boundaries unless closed.

/// Max-hold cap in the Step 5 RSI grid, in bars.
pub const DEFAULT_MAX_HOLD_BARS: usize = 96;
/// Span of the default cap: 96 bars x 15 minutes = 1440 (24 hours).
pub const DEFAULT_MAX_HOLD_MINUTES: usize = DEFAULT_MAX_HOLD_BARS * 15;

/// Validated max-hold cap, at least 1 bar. No "disabled" zero: a
/// strategy without a time exit simply does not use this module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaxHoldConfig {
    max_hold_bars: usize,
}

impl MaxHoldConfig {
    /// Create a configuration, or `None` if `max_hold_bars` is zero.
    pub fn new(max_hold_bars: usize) -> Option<Self> {
        if max_hold_bars == 0 {
            None
        } else {
            Some(Self { max_hold_bars })
        }
    }

    /// The Step 5 grid value: [`DEFAULT_MAX_HOLD_BARS`] (96 bars).
    pub fn step5_default() -> Self {
        Self {
            max_hold_bars: DEFAULT_MAX_HOLD_BARS,
        }
    }

    /// The cap, in bars held between entry fill and exit fill.
    pub fn max_hold_bars(&self) -> usize {
        self.max_hold_bars
    }

}

/// Bars held at the close of `current_bar`: `current - entry + 1`.
/// `None` before the entry fill, so warm-up bars never count.
pub fn bars_in_position(entry_bar: usize, current_bar: usize) -> Option<usize> {
    current_bar
        .checked_sub(entry_bar)
        .map(|elapsed| elapsed.saturating_add(1))
}

/// Bars held between entry and exit fills: `exit - entry`. `None`
/// unless the exit fill is strictly after the entry fill, as
/// next-open fills require.
pub fn holding_bars_between_fills(entry_fill_bar: usize, exit_fill_bar: usize) -> Option<usize> {
    exit_fill_bar
        .checked_sub(entry_fill_bar)
        .filter(|&held| held > 0)
}

/// Bar whose close signals the exit: `entry + cap - 1`. `None` for
/// a zero cap or on overflow.
pub fn max_hold_signal_bar(entry_bar: usize, max_hold_bars: usize) -> Option<usize> {
    if max_hold_bars == 0 {
        None
    } else {
        entry_bar.checked_add(max_hold_bars - 1)
    }
}

/// Bar whose open fills the exit: `entry + cap`. `None` for a zero
/// cap or on overflow.
pub fn max_hold_fill_bar(entry_bar: usize, max_hold_bars: usize) -> Option<usize> {
    if max_hold_bars == 0 {
        None
    } else {
        entry_bar.checked_add(max_hold_bars)
    }
}

/// Whether the exit is due at the close of `current_bar`. Stays
/// `true` on later bars; use [`MaxHoldTracker`] to fire once.
pub fn should_exit_at_close(entry_bar: usize, current_bar: usize, max_hold_bars: usize) -> bool {
    if max_hold_bars == 0 {
        return false;
    }
    match bars_in_position(entry_bar, current_bar) {
        Some(held) => held >= max_hold_bars,
        None => false,
    }
}

/// Bars still allowed after the close of `current_bar`, saturating
/// at zero. `None` for a zero cap or a pre-entry bar.
pub fn bars_remaining(
    entry_bar: usize,
    current_bar: usize,
    max_hold_bars: usize,
) -> Option<usize> {
    if max_hold_bars == 0 {
        return None;
    }
    bars_in_position(entry_bar, current_bar).map(|held| max_hold_bars.saturating_sub(held))
}

/// Whether the exit fill bar exists in a series of `series_len`
/// bars. `false` when the signal fires on the last bar (no next
/// open), the cap is zero, or the fill overflows.
pub fn exit_fill_within_series(entry_bar: usize, max_hold_bars: usize, series_len: usize) -> bool {
    match max_hold_fill_bar(entry_bar, max_hold_bars) {
        Some(fill_bar) => fill_bar < series_len,
        None => false,
    }
}

/// Tracker state for one position slot (long-only, one at a time).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaxHoldState {
    /// No position open; nothing is counting.
    Flat,
    /// Position open, cap not yet reached.
    Holding,
    /// Exit signalled; awaiting next-open fill or explicit close.
    ExitDue,
}

/// One max-hold exit signal, emitted exactly once per position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaxHoldExitEvent {
    /// Bar whose open filled the entry.
    pub entry_bar: usize,
    /// Closed bar that emitted the signal.
    pub signal_bar: usize,
    /// Exit fill bar: `signal_bar + 1` (saturating).
    pub fill_bar: usize,
    /// Bars in position at the signal bar's close.
    pub bars_held: usize,
    /// The cap that was reached.
    pub max_hold_bars: usize,
    /// Bars past the cap when signalled; zero on schedule.
    pub overdue_bars: usize,
}

impl MaxHoldExitEvent {
    /// `true` when the signal fired on the scheduled bar.
    pub fn is_on_time(&self) -> bool {
        self.overdue_bars == 0
    }
}

/// Stateful tracker for bar-by-bar replay of one position. Open at
/// the entry fill bar, call [`MaxHoldTracker::on_bar_close`] per
/// closed bar, and [`MaxHoldTracker::close`] when the position ends
/// for any reason. Reopening starts a fresh count.
#[derive(Debug, Clone)]
pub struct MaxHoldTracker {
    config: MaxHoldConfig,
    entry_bar: Option<usize>,
    exit_signalled: bool,
}

impl MaxHoldTracker {
    /// A flat tracker with the given cap.
    pub fn new(config: MaxHoldConfig) -> Self {
        Self {
            config,
            entry_bar: None,
            exit_signalled: false,
        }
    }

    /// A flat tracker with the Step 5 cap of 96 bars.
    pub fn step5_default() -> Self {
        Self::new(MaxHoldConfig::step5_default())
    }

    /// The cap in use.
    pub fn config(&self) -> MaxHoldConfig {
        self.config
    }

    /// Current state: flat, holding, or exit due.
    pub fn state(&self) -> MaxHoldState {
        match (self.entry_bar, self.exit_signalled) {
            (None, _) => MaxHoldState::Flat,
            (Some(_), false) => MaxHoldState::Holding,
            (Some(_), true) => MaxHoldState::ExitDue,
        }
    }

    /// `true` while a position is open, including after its exit
    /// signal but before the caller closes the tracker.
    pub fn is_in_position(&self) -> bool {
        self.entry_bar.is_some()
    }

    /// Bar whose open filled the current entry, if any.
    pub fn entry_bar(&self) -> Option<usize> {
        self.entry_bar
    }

    /// Start counting for a fill at `entry_bar`'s open. Returns
    /// `false`, changing nothing, if a position is already open:
    /// replacing the entry would restart the count past the cap.
    pub fn open(&mut self, entry_bar: usize) -> bool {
        if self.entry_bar.is_some() {
            return false;
        }
        self.entry_bar = Some(entry_bar);
        self.exit_signalled = false;
        true
    }

    /// End the position for any reason and return its entry bar, or
    /// `None` if flat. No event can fire until a new position opens.
    pub fn close(&mut self) -> Option<usize> {
        self.exit_signalled = false;
        self.entry_bar.take()
    }

    /// Back to flat, keeping the cap; use between independent
    /// series or folds that must not share position state.
    pub fn reset(&mut self) {
        self.entry_bar = None;
        self.exit_signalled = false;
    }

    /// Bars in position at the close of `bar`; `None` when flat or
    /// `bar` precedes the entry fill.
    pub fn bars_in_position_at(&self, bar: usize) -> Option<usize> {
        self.entry_bar.and_then(|entry| bars_in_position(entry, bar))
    }

    /// Bars still allowed after the close of `bar`, saturating at
    /// zero; `None` when flat or `bar` precedes the entry fill.
    pub fn bars_remaining_at(&self, bar: usize) -> Option<usize> {
        let cap = self.config.max_hold_bars();
        self.entry_bar
            .and_then(|entry| bars_remaining(entry, bar, cap))
    }

    /// Scheduled signal bar for the current position, if any.
    pub fn expected_signal_bar(&self) -> Option<usize> {
        self.entry_bar
            .and_then(|entry| max_hold_signal_bar(entry, self.config.max_hold_bars()))
    }

    /// Scheduled exit fill bar for the current position, if any.
    pub fn expected_fill_bar(&self) -> Option<usize> {
        self.entry_bar
            .and_then(|entry| max_hold_fill_bar(entry, self.config.max_hold_bars()))
    }

    /// Whether the cap is reached by the close of `bar`.
    pub fn is_exit_due_at(&self, bar: usize) -> bool {
        match self.entry_bar {
            Some(entry) => should_exit_at_close(entry, bar, self.config.max_hold_bars()),
            None => false,
        }
    }

    /// Observe the close of `bar`; returns the exit event the first
    /// time the cap is reached, else `None`. Flat and pre-entry
    /// bars are ignored, repeat/later checks never re-fire, and a
    /// late first check reports [`MaxHoldExitEvent::overdue_bars`].
    pub fn on_bar_close(&mut self, bar: usize) -> Option<MaxHoldExitEvent> {
        let entry_bar = self.entry_bar?;
        if self.exit_signalled {
            return None;
        }
        let held = bars_in_position(entry_bar, bar)?;
        let cap = self.config.max_hold_bars();
        if held < cap {
            return None;
        }
        self.exit_signalled = true;
        Some(MaxHoldExitEvent {
            entry_bar,
            signal_bar: bar,
            fill_bar: bar.saturating_add(1),
            bars_held: held,
            max_hold_bars: cap,
            overdue_bars: held - cap,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker(max_hold_bars: usize) -> MaxHoldTracker {
        let config = MaxHoldConfig::new(max_hold_bars).expect("non-zero cap");
        MaxHoldTracker::new(config)
    }

    #[test]
    fn config_validation_and_step5_default() {
        assert!(MaxHoldConfig::new(0).is_none());
        assert_eq!(MaxHoldConfig::new(1).map(|c| c.max_hold_bars()), Some(1));
        let default = MaxHoldConfig::step5_default();
        assert_eq!(default.max_hold_bars(), 96);
        assert_eq!(DEFAULT_MAX_HOLD_MINUTES, 1440);
        assert_eq!(max_hold_signal_bar(10, default.max_hold_bars()), Some(105));
    }

    #[test]
    fn counting_starts_at_one_on_entry_bar() {
        assert_eq!(bars_in_position(10, 9), None);
        assert_eq!(bars_in_position(10, 10), Some(1));
        assert_eq!(bars_in_position(10, 105), Some(96));
        let mut hold = tracker(4);
        assert_eq!(hold.bars_in_position_at(10), None);
        assert!(hold.open(10));
        assert_eq!(hold.bars_in_position_at(9), None);
        assert_eq!(hold.bars_in_position_at(10), Some(1));
        assert_eq!(hold.bars_remaining_at(10), Some(3));
        assert_eq!(hold.bars_remaining_at(20), Some(0));
    }

    #[test]
    fn exit_fires_exactly_at_96_bars_and_only_once() {
        let mut hold = MaxHoldTracker::step5_default();
        assert_eq!(hold.state(), MaxHoldState::Flat);
        assert!(hold.open(10));
        assert_eq!(hold.state(), MaxHoldState::Holding);
        assert_eq!(hold.expected_signal_bar(), Some(105));
        assert_eq!(hold.expected_fill_bar(), Some(106));
        assert!(!hold.is_exit_due_at(104));
        assert!(hold.on_bar_close(104).is_none());
        assert!(hold.is_exit_due_at(105));
        let event = hold.on_bar_close(105).expect("cap reached");
        assert_eq!(event.entry_bar, 10);
        assert_eq!(event.signal_bar, 105);
        assert_eq!(event.fill_bar, 106);
        assert_eq!(event.bars_held, 96);
        assert_eq!(event.max_hold_bars, 96);
        assert_eq!(event.overdue_bars, 0);
        assert!(event.is_on_time());
        assert_eq!(holding_bars_between_fills(10, event.fill_bar), Some(96));
        assert_eq!(hold.state(), MaxHoldState::ExitDue);
        assert!(hold.is_in_position());
        assert!(hold.on_bar_close(105).is_none());
        assert!(hold.on_bar_close(106).is_none());
    }

    #[test]
    fn cap_of_one_and_late_check_overdue() {
        let mut hold = tracker(1);
        assert!(hold.open(7));
        assert_eq!(hold.expected_signal_bar(), Some(7));
        let event = hold.on_bar_close(7).expect("1-bar cap");
        assert_eq!(event.bars_held, 1);
        assert_eq!(event.fill_bar, 8);

        // Cap reached at bar 2, first check at bar 10: held 11, not 3.
        let mut late = tracker(3);
        assert!(late.open(0));
        assert!(late.on_bar_close(1).is_none());
        let event = late.on_bar_close(10).expect("overdue exit");
        assert_eq!(event.signal_bar, 10);
        assert_eq!(event.fill_bar, 11);
        assert_eq!(event.bars_held, 11);
        assert_eq!(event.overdue_bars, 8);
        assert!(!event.is_on_time());
    }

    #[test]
    fn reopening_resets_and_double_open_rejected() {
        let mut hold = tracker(3);
        assert!(hold.open(5));
        assert!(!hold.open(6));
        assert_eq!(hold.entry_bar(), Some(5));
        assert_eq!(hold.close(), Some(5));
        assert_eq!(hold.close(), None);
        assert!(hold.on_bar_close(100).is_none());
        assert!(hold.open(20));
        assert_eq!(hold.bars_in_position_at(20), Some(1));
        assert!(hold.on_bar_close(21).is_none());
        let event = hold.on_bar_close(22).expect("cap at 22");
        assert_eq!(event.entry_bar, 20);
        assert_eq!(event.bars_held, 3);
        hold.reset();
        assert_eq!(hold.state(), MaxHoldState::Flat);
        assert_eq!(hold.config().max_hold_bars(), 3);
    }

    #[test]
    fn external_exit_prevents_stale_max_hold() {
        let mut hold = tracker(3);
        assert!(hold.open(0));
        assert!(hold.on_bar_close(1).is_none());
        assert_eq!(hold.close(), Some(0));
        assert!(hold.on_bar_close(2).is_none());
        assert!(hold.on_bar_close(50).is_none());
        assert!(!hold.is_exit_due_at(50));
        assert_eq!(hold.expected_signal_bar(), None);
        assert_eq!(hold.expected_fill_bar(), None);
    }

    #[test]
    fn pure_helpers_and_zero_cap() {
        assert_eq!(max_hold_signal_bar(10, 96), Some(105));
        assert_eq!(max_hold_fill_bar(10, 96), Some(106));
        assert_eq!(max_hold_signal_bar(10, 0), None);
        assert_eq!(max_hold_fill_bar(10, 0), None);
        assert!(!should_exit_at_close(10, 200, 0));
        assert_eq!(bars_remaining(10, 200, 0), None);
        assert!(!should_exit_at_close(10, 104, 96));
        assert!(should_exit_at_close(10, 105, 96));
        assert!(!should_exit_at_close(10, 9, 96));
        assert_eq!(bars_remaining(10, 104, 96), Some(1));
        assert_eq!(bars_remaining(10, 105, 96), Some(0));
        assert_eq!(holding_bars_between_fills(10, 10), None);
        assert_eq!(holding_bars_between_fills(10, 9), None);
    }

    #[test]
    fn fill_within_series_respects_series_end() {
        assert!(exit_fill_within_series(0, 3, 22));
        // Signal on final bar 21, fill bar 22 does not exist.
        assert!(!exit_fill_within_series(19, 3, 22));
        assert!(!exit_fill_within_series(20, 3, 22));
        assert!(!exit_fill_within_series(0, 0, 22));
        assert!(!exit_fill_within_series(0, 3, 0));
    }

    #[test]
    fn overflow_is_none_not_wrap() {
        assert_eq!(max_hold_signal_bar(usize::MAX, 2), None);
        assert_eq!(max_hold_fill_bar(usize::MAX, 1), None);
        assert_eq!(max_hold_signal_bar(usize::MAX, 1), Some(usize::MAX));
        let mut hold = tracker(1);
        assert!(hold.open(usize::MAX));
        let event = hold.on_bar_close(usize::MAX).expect("cap reached");
        assert_eq!(event.fill_bar, usize::MAX);
        assert_eq!(event.bars_held, 1);
    }
}
