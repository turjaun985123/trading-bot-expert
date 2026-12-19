//! Next-open fill scheduling for walk-forward backtests.
//!
//! A signal is computed from a *closed* bar `i` (e.g. an MA crossover
//! known only at that bar's close), so the earliest honest fill is the
//! open of bar `i + 1`. Filling on bar `i` would be look-ahead; filling
//! later would silently change the strategy being measured. This module
//! therefore accepts exactly one delay: one bar.
//!
//! Consequences callers must accept: a signal on the final bar has no
//! next open and is dropped (never filled at that bar's close); a signal
//! on a test window's last bar is dropped rather than filled in the next
//! fold; duplicate signals on one bar collapse to the last one. This
//! module only schedules fills — no fees, slippage, sizing, or claims
//! about how any strategy performs.

use std::collections::BTreeMap;

/// Direction of a long-only strategy signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignalKind {
    /// Open (or keep) a long position.
    EnterLong,
    /// Close any long position and go flat.
    ExitLong,
}

/// A signal generated at the close of `bar_index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Signal {
    /// Index of the closed bar that produced the signal.
    pub bar_index: usize,
    /// Whether the signal enters or exits a long position.
    pub kind: SignalKind,
}

impl Signal {
    /// Creates a signal for the given closed bar.
    pub fn new(bar_index: usize, kind: SignalKind) -> Self {
        Self { bar_index, kind }
    }
}

/// A fill at the open of the bar after its signal bar. The invariant
/// `fill_bar == signal_bar + 1` is enforced by [`ScheduledFill::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScheduledFill {
    /// Index of the closed bar that produced the signal.
    pub signal_bar: usize,
    /// Index of the bar whose open price fills the signal.
    pub fill_bar: usize,
    /// Whether the fill enters or exits a long position.
    pub kind: SignalKind,
}

impl ScheduledFill {
    /// Creates a scheduled fill, returning `None` unless `fill_bar` is
    /// exactly `signal_bar + 1`.
    pub fn new(signal_bar: usize, fill_bar: usize, kind: SignalKind) -> Option<Self> {
        if signal_bar.checked_add(1) == Some(fill_bar) {
            Some(Self {
                signal_bar,
                fill_bar,
                kind,
            })
        } else {
            None
        }
    }

    /// Bars between signal close and fill open; always `1` here.
    pub fn delay_bars(&self) -> usize {
        self.fill_bar.saturating_sub(self.signal_bar)
    }

    /// `true` when the fill bar is strictly after the signal bar.
    pub fn is_no_lookahead(&self) -> bool {
        self.fill_bar > self.signal_bar
    }

    /// Returns `true` once replay has reached the fill bar's open.
    pub fn is_due_at(&self, current_bar: usize) -> bool {
        current_bar >= self.fill_bar
    }
}

/// Fill bar for a signal on `signal_bar`, or `None` when no next bar
/// exists within `total_bars` (final bar or out-of-range index).
pub fn fill_bar_index(signal_bar: usize, total_bars: usize) -> Option<usize> {
    signal_bar
        .checked_add(1)
        .filter(|&fill_bar| fill_bar < total_bars)
}

/// Schedules one signal at the next bar's open, or returns `None` when
/// no next bar exists in the data.
pub fn schedule_fill(signal: Signal, total_bars: usize) -> Option<ScheduledFill> {
    let fill_bar = fill_bar_index(signal.bar_index, total_bars)?;
    ScheduledFill::new(signal.bar_index, fill_bar, signal.kind)
}

/// Schedules every signal with a next bar, sorted by signal bar.
/// Duplicates on one bar collapse to the last; see [`dropped_signals`].
pub fn schedule_fills(signals: &[Signal], total_bars: usize) -> Vec<ScheduledFill> {
    deduped(signals)
        .into_iter()
        .filter_map(|signal| schedule_fill(signal, total_bars))
        .collect()
}

/// Returns the deduplicated signals that cannot be scheduled because
/// they have no next bar, sorted by signal bar.
pub fn dropped_signals(signals: &[Signal], total_bars: usize) -> Vec<Signal> {
    deduped(signals)
        .into_iter()
        .filter(|signal| fill_bar_index(signal.bar_index, total_bars).is_none())
        .collect()
}

/// Schedules a signal only when signal and fill bars both lie inside
/// `[window_start, window_end)`, clipped to `total_bars`. Folds start
/// flat: pre-window signals carry nothing in, last-bar signals drop.
pub fn schedule_in_window(
    signal: Signal,
    window_start: usize,
    window_end: usize,
    total_bars: usize,
) -> Option<ScheduledFill> {
    if signal.bar_index < window_start {
        return None;
    }
    let fill = schedule_fill(signal, total_bars.min(window_end))?;
    if fill.fill_bar < window_end {
        Some(fill)
    } else {
        None
    }
}

/// Returns the open price that fills `fill`, or `None` when the bar is
/// missing from `opens` or its open is not a positive finite price.
pub fn fill_price(opens: &[f64], fill: &ScheduledFill) -> Option<f64> {
    let price = *opens.get(fill.fill_bar)?;
    if price.is_finite() && price > 0.0 {
        Some(price)
    } else {
        None
    }
}

/// Returns the next bar's open after `signal_bar`, or `None` when there
/// is no next bar or its open is not a positive finite price.
pub fn next_open_price(opens: &[f64], signal_bar: usize) -> Option<f64> {
    let fill_bar = fill_bar_index(signal_bar, opens.len())?;
    let price = *opens.get(fill_bar)?;
    if price.is_finite() && price > 0.0 {
        Some(price)
    } else {
        None
    }
}

/// Collapses duplicate signal bars to the last signal, sorted by bar.
fn deduped(signals: &[Signal]) -> Vec<Signal> {
    let mut by_bar: BTreeMap<usize, SignalKind> = BTreeMap::new();
    for signal in signals {
        by_bar.insert(signal.bar_index, signal.kind);
    }
    by_bar
        .into_iter()
        .map(|(bar_index, kind)| Signal::new(bar_index, kind))
        .collect()
}

/// Pending-fill queue for bar-by-bar replay. Signals are pushed as
/// their bars close; [`FillScheduler::drain_due`] releases each fill at
/// its fill bar. A second signal for a queued bar replaces its fill.
#[derive(Debug, Clone)]
pub struct FillScheduler {
    total_bars: usize,
    pending: Vec<ScheduledFill>,
}

impl FillScheduler {
    /// Creates an empty scheduler for `total_bars` bars of data.
    pub fn new(total_bars: usize) -> Self {
        Self {
            total_bars,
            pending: Vec::new(),
        }
    }

    /// Queues a signal for the next open; `None` if it has no next bar.
    pub fn push(&mut self, signal: Signal) -> Option<ScheduledFill> {
        let fill = schedule_fill(signal, self.total_bars)?;
        self.pending
            .retain(|queued| queued.fill_bar != fill.fill_bar);
        self.pending.push(fill);
        self.pending.sort_by_key(|queued| queued.fill_bar);
        Some(fill)
    }

    /// Pending fills, earliest fill bar first.
    pub fn pending(&self) -> &[ScheduledFill] {
        &self.pending
    }

    /// Returns `true` when no fills are pending.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Removes fills due at or before `current_bar`, earliest first.
    /// Never released early; a jumped-over fill is released late.
    pub fn drain_due(&mut self, current_bar: usize) -> Vec<ScheduledFill> {
        let mut due = Vec::new();
        self.pending.retain(|fill| {
            if fill.is_due_at(current_bar) {
                due.push(*fill);
                false
            } else {
                true
            }
        });
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(bar_index: usize) -> Signal {
        Signal::new(bar_index, SignalKind::EnterLong)
    }

    fn exit(bar_index: usize) -> Signal {
        Signal::new(bar_index, SignalKind::ExitLong)
    }

    #[test]
    fn signal_fills_at_next_bar_open() {
        let fill = schedule_fill(entry(41), 100).expect("next bar exists");
        assert_eq!(fill.signal_bar, 41);
        assert_eq!(fill.fill_bar, 42);
        assert_eq!(fill.delay_bars(), 1);
        assert!(fill.is_no_lookahead());
        assert_eq!(fill.kind, SignalKind::EnterLong);
        assert!(!fill.is_due_at(41));
        assert!(fill.is_due_at(42));
    }

    #[test]
    fn last_bar_and_out_of_range_signals_are_dropped() {
        assert_eq!(schedule_fill(entry(99), 100), None);
        assert_eq!(schedule_fill(entry(100), 100), None);
        assert_eq!(schedule_fill(entry(0), 0), None);
        assert_eq!(fill_bar_index(usize::MAX, usize::MAX), None);
        let dropped = dropped_signals(&[entry(3), exit(99)], 100);
        assert_eq!(dropped, vec![exit(99)]);
    }

    #[test]
    fn scheduled_fill_rejects_same_bar_and_longer_delays() {
        assert_eq!(ScheduledFill::new(10, 10, SignalKind::EnterLong), None);
        assert_eq!(ScheduledFill::new(10, 12, SignalKind::EnterLong), None);
        assert_eq!(ScheduledFill::new(10, 9, SignalKind::EnterLong), None);
        assert!(ScheduledFill::new(10, 11, SignalKind::ExitLong).is_some());
    }

    #[test]
    fn schedule_fills_sorts_and_last_duplicate_wins() {
        let fills = schedule_fills(&[exit(20), entry(5), entry(20), entry(99)], 100);
        assert_eq!(fills.len(), 2);
        assert_eq!(fills[0].signal_bar, 5);
        assert_eq!(fills[1].signal_bar, 20);
        assert_eq!(fills[1].kind, SignalKind::EnterLong);
        assert_eq!(fills[1].fill_bar, 21);
    }

    #[test]
    fn window_scheduling_keeps_fill_inside_the_fold() {
        // Window [100, 200): signal at 198 fills at 199, inside.
        let inside = schedule_in_window(entry(198), 100, 200, 1_000);
        assert_eq!(inside.map(|fill| fill.fill_bar), Some(199));
        // Signal on the last window bar would fill in the next fold.
        assert_eq!(schedule_in_window(entry(199), 100, 200, 1_000), None);
        // A pre-window signal does not carry a position into the fold.
        assert_eq!(schedule_in_window(entry(99), 100, 200, 1_000), None);
        // The data end clips the window even if the window runs past it.
        assert_eq!(schedule_in_window(entry(149), 100, 200, 150), None);
    }

    #[test]
    fn fill_price_uses_next_open_not_signal_bar() {
        let opens = [10.0, 11.0, 12.5, 13.0];
        let fill = schedule_fill(entry(1), opens.len()).expect("next bar exists");
        let price = fill_price(&opens, &fill).expect("valid open");
        assert!((price - 12.5).abs() < 1e-9);
        let next = next_open_price(&opens, 2).expect("valid open");
        assert!((next - 13.0).abs() < 1e-9);
        assert_eq!(next_open_price(&opens, 3), None);
    }

    #[test]
    fn invalid_open_prices_are_rejected() {
        assert_eq!(next_open_price(&[10.0, f64::NAN], 0), None);
        assert_eq!(next_open_price(&[10.0, 0.0], 0), None);
        assert_eq!(next_open_price(&[10.0, -5.0], 0), None);
        assert_eq!(next_open_price(&[10.0, f64::INFINITY], 0), None);
    }

    #[test]
    fn scheduler_releases_fills_only_when_due() {
        let mut scheduler = FillScheduler::new(100);
        assert!(scheduler.is_empty());
        scheduler.push(entry(10)).expect("next bar exists");
        scheduler.push(exit(20)).expect("next bar exists");
        assert_eq!(scheduler.pending().len(), 2);
        // Bar 10 has only just closed; its fill is not due yet.
        assert!(scheduler.drain_due(10).is_empty());
        let due = scheduler.drain_due(11);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].kind, SignalKind::EnterLong);
        // Jumping past a fill bar releases it late rather than losing it.
        let late = scheduler.drain_due(50);
        assert_eq!(late.len(), 1);
        assert_eq!(late[0].fill_bar, 21);
        assert!(scheduler.is_empty());
    }

    #[test]
    fn scheduler_replaces_pending_fill_for_same_bar() {
        let mut scheduler = FillScheduler::new(100);
        scheduler.push(entry(10)).expect("next bar exists");
        let replaced = scheduler.push(exit(10)).expect("next bar exists");
        assert_eq!(replaced.kind, SignalKind::ExitLong);
        assert_eq!(scheduler.pending().len(), 1);
        assert_eq!(scheduler.pending()[0].kind, SignalKind::ExitLong);
        // A signal on the final bar cannot be queued at all.
        assert_eq!(scheduler.push(entry(99)), None);
    }
}
