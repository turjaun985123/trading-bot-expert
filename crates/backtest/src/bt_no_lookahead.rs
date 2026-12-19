//! No-look-ahead guard for backtest signal/fill pairing.
//!
//! A strategy signal is computed from data available at the close of bar
//! `i` (for example, a 9/21 moving-average crossover on 15-minute bars).
//! Acting on that signal inside bar `i` itself would use information that
//! was not yet known when bar `i` traded, which inflates backtest results.
//! The earliest honest fill is therefore the open of bar `i + 1`, and this
//! module enforces that rule (or a stricter configured delay) for every
//! signal/fill pair a backtest produces.
//!
//! The module is pure logic: no network, no file I/O, no market data. It
//! only checks bar indices and open timestamps supplied by the caller.

use std::fmt;

/// Direction of a strategy signal emitted at the close of a bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignalKind {
    /// Enter or add to a long position.
    Buy,
    /// Exit or reduce a long position.
    Sell,
    /// No action; a hold signal never produces a fill.
    Hold,
}

impl SignalKind {
    /// Returns `true` when the signal is expected to produce a fill.
    pub fn is_actionable(self) -> bool {
        !matches!(self, SignalKind::Hold)
    }
}

/// A strategy signal computed at the close of `bar_index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Signal {
    /// Zero-based index of the bar whose close produced the signal.
    pub bar_index: usize,
    /// Open time of the signal bar, in milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// What the strategy wants to do.
    pub kind: SignalKind,
}

impl Signal {
    /// Creates a signal for `bar_index` opening at `open_time_ms`.
    pub fn new(bar_index: usize, open_time_ms: i64, kind: SignalKind) -> Self {
        Self {
            bar_index,
            open_time_ms,
            kind,
        }
    }
}

/// A fill attributed to the signal emitted at `signal_bar_index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fill {
    /// Zero-based index of the bar whose close produced the signal.
    pub signal_bar_index: usize,
    /// Zero-based index of the bar in which the fill executed.
    pub fill_bar_index: usize,
    /// Open time of the fill bar, in milliseconds since the Unix epoch.
    pub open_time_ms: i64,
}

impl Fill {
    /// Creates a fill for a signal from `signal_bar_index` executed in
    /// `fill_bar_index`, which opens at `open_time_ms`.
    pub fn new(signal_bar_index: usize, fill_bar_index: usize, open_time_ms: i64) -> Self {
        Self {
            signal_bar_index,
            fill_bar_index,
            open_time_ms,
        }
    }

    /// Number of bars between the signal bar and the fill bar.
    ///
    /// Returns `None` when the fill bar precedes the signal bar.
    pub fn delay_bars(&self) -> Option<usize> {
        self.fill_bar_index.checked_sub(self.signal_bar_index)
    }
}

/// Why a signal/fill pair violates the no-look-ahead rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViolationReason {
    /// The fill bar is earlier than the signal bar.
    FillBeforeSignal,
    /// The fill executed in the same bar that produced the signal.
    SameBarFill,
    /// The fill is after the signal bar but sooner than the configured
    /// minimum delay allows.
    InsufficientDelay,
    /// The fill bar does not open strictly after the signal bar opens.
    FillTimeNotAfterSignal,
    /// The fill is attributed to a different signal bar than the signal
    /// it was validated against.
    SignalBarMismatch,
    /// Fills are not ordered by non-decreasing fill bar.
    FillOutOfOrder,
    /// Computing the earliest allowed fill bar overflowed `usize`.
    EarliestBarOverflow,
}

impl fmt::Display for ViolationReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            ViolationReason::FillBeforeSignal => "fill bar precedes signal bar",
            ViolationReason::SameBarFill => "fill executed in the signal bar",
            ViolationReason::InsufficientDelay => "fill sooner than minimum delay",
            ViolationReason::FillTimeNotAfterSignal => {
                "fill bar does not open after the signal bar"
            }
            ViolationReason::SignalBarMismatch => "fill attributed to another signal bar",
            ViolationReason::FillOutOfOrder => "fills not ordered by fill bar",
            ViolationReason::EarliestBarOverflow => "earliest fill bar overflowed",
        };
        f.write_str(text)
    }
}

/// One detected no-look-ahead violation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Violation {
    /// Bar whose close produced the signal.
    pub signal_bar_index: usize,
    /// Bar in which the offending fill executed.
    pub fill_bar_index: usize,
    /// Earliest fill bar the guard would have allowed, when computable.
    pub earliest_allowed_bar: Option<usize>,
    /// Why the pair was rejected.
    pub reason: ViolationReason,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.earliest_allowed_bar {
            Some(earliest) => write!(
                f,
                "look-ahead: signal bar {}, fill bar {}, earliest allowed {}, {}",
                self.signal_bar_index, self.fill_bar_index, earliest, self.reason
            ),
            None => write!(
                f,
                "look-ahead: signal bar {}, fill bar {}, {}",
                self.signal_bar_index, self.fill_bar_index, self.reason
            ),
        }
    }
}

impl std::error::Error for Violation {}

/// Outcome of validating a batch of fills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationReport {
    /// How many fills were examined.
    pub checked_count: usize,
    /// Every violation found, in input order.
    pub violations: Vec<Violation>,
}

impl ValidationReport {
    /// Creates an empty report that checked nothing.
    pub fn empty() -> Self {
        Self {
            checked_count: 0,
            violations: Vec::new(),
        }
    }

    /// Returns `true` when no violation was found.
    pub fn is_valid(&self) -> bool {
        self.violations.is_empty()
    }

    /// Number of violations found.
    pub fn violation_count(&self) -> usize {
        self.violations.len()
    }

    /// Returns `true` when the report holds no violations.
    pub fn is_empty(&self) -> bool {
        self.violations.is_empty()
    }

    /// Number of fills that passed validation.
    pub fn accepted_count(&self) -> usize {
        self.checked_count.saturating_sub(self.violations.len())
    }
}

impl Default for ValidationReport {
    fn default() -> Self {
        Self::empty()
    }
}

/// A signal paired with the earliest bar in which it may fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExecutableSignal {
    /// The original signal.
    pub signal: Signal,
    /// Earliest bar index at which the signal may fill.
    pub fill_bar_index: usize,
}

/// Guard enforcing that a signal from bar `i` fills no earlier than
/// bar `i + min_delay_bars`.
///
/// The minimum delay is clamped to at least one bar: a delay of zero would
/// permit same-bar fills, which is exactly the look-ahead this guard
/// exists to prevent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NoLookaheadGuard {
    min_delay_bars: usize,
}

impl NoLookaheadGuard {
    /// Creates a guard requiring at least `min_delay_bars` bars between
    /// signal and fill. Values below one are clamped to one.
    pub fn new(min_delay_bars: usize) -> Self {
        Self {
            min_delay_bars: min_delay_bars.max(1),
        }
    }

    /// The standard guard: signal at bar `i` fills at bar `i + 1` or later.
    pub fn next_bar() -> Self {
        Self { min_delay_bars: 1 }
    }

    /// Minimum bars required between signal bar and fill bar.
    pub fn min_delay_bars(&self) -> usize {
        self.min_delay_bars
    }

    /// Earliest bar in which a signal from `signal_bar_index` may fill.
    ///
    /// Returns `None` on `usize` overflow instead of wrapping.
    pub fn earliest_fill_bar(&self, signal_bar_index: usize) -> Option<usize> {
        signal_bar_index.checked_add(self.min_delay_bars)
    }

    /// Returns `true` when a fill in `fill_bar_index` is allowed for a
    /// signal from `signal_bar_index`.
    pub fn is_fill_allowed(&self, signal_bar_index: usize, fill_bar_index: usize) -> bool {
        match self.earliest_fill_bar(signal_bar_index) {
            Some(earliest) => fill_bar_index >= earliest,
            None => false,
        }
    }

    /// Validates one fill against the delay rule.
    pub fn validate_fill(&self, fill: &Fill) -> Result<(), Violation> {
        let earliest = self.earliest_fill_bar(fill.signal_bar_index);
        let reason = if earliest.is_none() {
            Some(ViolationReason::EarliestBarOverflow)
        } else if fill.fill_bar_index < fill.signal_bar_index {
            Some(ViolationReason::FillBeforeSignal)
        } else if fill.fill_bar_index == fill.signal_bar_index {
            Some(ViolationReason::SameBarFill)
        } else if !self.is_fill_allowed(fill.signal_bar_index, fill.fill_bar_index) {
            Some(ViolationReason::InsufficientDelay)
        } else {
            None
        };
        match reason {
            Some(reason) => Err(Violation {
                signal_bar_index: fill.signal_bar_index,
                fill_bar_index: fill.fill_bar_index,
                earliest_allowed_bar: earliest,
                reason,
            }),
            None => Ok(()),
        }
    }

    /// Validates a fill against its originating signal, checking bar
    /// attribution, the delay rule, and that the fill bar opens strictly
    /// after the signal bar.
    pub fn validate_signal_and_fill(&self, signal: &Signal, fill: &Fill) -> Result<(), Violation> {
        if fill.signal_bar_index != signal.bar_index {
            return Err(Violation {
                signal_bar_index: signal.bar_index,
                fill_bar_index: fill.fill_bar_index,
                earliest_allowed_bar: self.earliest_fill_bar(signal.bar_index),
                reason: ViolationReason::SignalBarMismatch,
            });
        }
        self.validate_fill(fill)?;
        if fill.open_time_ms <= signal.open_time_ms {
            return Err(Violation {
                signal_bar_index: signal.bar_index,
                fill_bar_index: fill.fill_bar_index,
                earliest_allowed_bar: self.earliest_fill_bar(signal.bar_index),
                reason: ViolationReason::FillTimeNotAfterSignal,
            });
        }
        Ok(())
    }

    /// Validates every fill, collecting all violations instead of stopping
    /// at the first one. Empty input yields a valid, empty report.
    pub fn validate_fills(&self, fills: &[Fill]) -> ValidationReport {
        let mut violations = Vec::new();
        for fill in fills {
            if let Err(violation) = self.validate_fill(fill) {
                violations.push(violation);
            }
        }
        ValidationReport {
            checked_count: fills.len(),
            violations,
        }
    }

    /// Validates fills and additionally requires fill bars to be
    /// non-decreasing, as they are in any chronological replay.
    pub fn validate_fills_in_order(&self, fills: &[Fill]) -> ValidationReport {
        let mut report = self.validate_fills(fills);
        let mut previous_fill_bar: Option<usize> = None;
        for fill in fills {
            if let Some(previous) = previous_fill_bar {
                if fill.fill_bar_index < previous {
                    report.violations.push(Violation {
                        signal_bar_index: fill.signal_bar_index,
                        fill_bar_index: fill.fill_bar_index,
                        earliest_allowed_bar: self.earliest_fill_bar(fill.signal_bar_index),
                        reason: ViolationReason::FillOutOfOrder,
                    });
                }
            }
            previous_fill_bar = Some(fill.fill_bar_index);
        }
        report
    }

    /// Pairs each actionable signal with its earliest fill bar, dropping
    /// signals whose earliest fill falls outside `total_bars` (for example
    /// a crossover on the final bar, which can never honestly fill).
    pub fn executable_signals(
        &self,
        signals: &[Signal],
        total_bars: usize,
    ) -> Vec<ExecutableSignal> {
        let mut executable = Vec::new();
        for signal in signals {
            if !signal.kind.is_actionable() {
                continue;
            }
            if let Some(fill_bar_index) = self.earliest_fill_bar(signal.bar_index) {
                if fill_bar_index < total_bars {
                    executable.push(ExecutableSignal {
                        signal: *signal,
                        fill_bar_index,
                    });
                }
            }
        }
        executable
    }

    /// Counts actionable signals that cannot fill within `total_bars`.
    pub fn unfillable_signal_count(&self, signals: &[Signal], total_bars: usize) -> usize {
        let actionable = signals
            .iter()
            .filter(|signal| signal.kind.is_actionable())
            .count();
        actionable.saturating_sub(self.executable_signals(signals, total_bars).len())
    }
}

impl Default for NoLookaheadGuard {
    fn default() -> Self {
        Self::next_bar()
    }
}

/// Earliest fill bar for a signal from `signal_bar_index` under a minimum
/// delay of `min_delay_bars` (clamped to at least one). Returns `None` on
/// overflow.
pub fn earliest_fill_bar(signal_bar_index: usize, min_delay_bars: usize) -> Option<usize> {
    NoLookaheadGuard::new(min_delay_bars).earliest_fill_bar(signal_bar_index)
}

/// Validates `fills` under a minimum delay of `min_delay_bars` (clamped to
/// at least one) and returns a full report.
pub fn validate_no_lookahead(fills: &[Fill], min_delay_bars: usize) -> ValidationReport {
    NoLookaheadGuard::new(min_delay_bars).validate_fills(fills)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(signal_bar: usize, fill_bar: usize) -> Fill {
        Fill::new(signal_bar, fill_bar, 0)
    }

    #[test]
    fn next_bar_fill_is_allowed() {
        let guard = NoLookaheadGuard::next_bar();
        assert!(guard.is_fill_allowed(10, 11));
        assert!(guard.is_fill_allowed(10, 25));
        assert_eq!(guard.earliest_fill_bar(10), Some(11));
        assert!(guard.validate_fill(&fill(10, 11)).is_ok());
    }

    #[test]
    fn same_bar_fill_is_rejected() {
        let guard = NoLookaheadGuard::default();
        let violation = guard.validate_fill(&fill(10, 10)).unwrap_err();
        assert_eq!(violation.reason, ViolationReason::SameBarFill);
        assert_eq!(violation.earliest_allowed_bar, Some(11));
        assert!(!guard.is_fill_allowed(10, 10));
    }

    #[test]
    fn fill_before_signal_is_rejected() {
        let guard = NoLookaheadGuard::next_bar();
        let violation = guard.validate_fill(&fill(10, 9)).unwrap_err();
        assert_eq!(violation.reason, ViolationReason::FillBeforeSignal);
        assert_eq!(fill(10, 9).delay_bars(), None);
        assert_eq!(fill(10, 13).delay_bars(), Some(3));
    }

    #[test]
    fn stricter_delay_is_enforced_and_zero_is_clamped() {
        let guard = NoLookaheadGuard::new(3);
        assert_eq!(guard.min_delay_bars(), 3);
        assert_eq!(guard.earliest_fill_bar(10), Some(13));
        let violation = guard.validate_fill(&fill(10, 12)).unwrap_err();
        assert_eq!(violation.reason, ViolationReason::InsufficientDelay);
        assert!(guard.validate_fill(&fill(10, 13)).is_ok());

        let clamped = NoLookaheadGuard::new(0);
        assert_eq!(clamped.min_delay_bars(), 1);
        assert!(!clamped.is_fill_allowed(4, 4));
        assert_eq!(earliest_fill_bar(4, 0), Some(5));
    }

    #[test]
    fn batch_validation_collects_every_violation() {
        let fills = [fill(0, 1), fill(5, 5), fill(8, 7), fill(9, 12)];
        let report = validate_no_lookahead(&fills, 1);
        assert_eq!(report.checked_count, 4);
        assert_eq!(report.violation_count(), 2);
        assert_eq!(report.accepted_count(), 2);
        assert!(!report.is_valid());
        assert!(!report.is_empty());
        assert_eq!(report.violations[0].reason, ViolationReason::SameBarFill);
        assert_eq!(
            report.violations[1].reason,
            ViolationReason::FillBeforeSignal
        );
    }

    #[test]
    fn empty_input_is_valid() {
        let guard = NoLookaheadGuard::next_bar();
        let report = guard.validate_fills(&[]);
        assert!(report.is_valid());
        assert!(report.is_empty());
        assert_eq!(report.checked_count, 0);
        assert_eq!(ValidationReport::default(), report);
        assert!(guard.executable_signals(&[], 100).is_empty());
        assert_eq!(guard.unfillable_signal_count(&[], 0), 0);
    }

    #[test]
    fn signal_and_fill_checks_attribution_and_time() {
        let guard = NoLookaheadGuard::next_bar();
        let signal = Signal::new(10, 1_000, SignalKind::Buy);
        assert!(guard
            .validate_signal_and_fill(&signal, &Fill::new(10, 11, 1_900))
            .is_ok());

        let mismatch = guard
            .validate_signal_and_fill(&signal, &Fill::new(9, 11, 1_900))
            .unwrap_err();
        assert_eq!(mismatch.reason, ViolationReason::SignalBarMismatch);

        let stale_time = guard
            .validate_signal_and_fill(&signal, &Fill::new(10, 11, 1_000))
            .unwrap_err();
        assert_eq!(stale_time.reason, ViolationReason::FillTimeNotAfterSignal);
    }

    #[test]
    fn executable_signals_drop_hold_and_final_bar() {
        let guard = NoLookaheadGuard::next_bar();
        let signals = [
            Signal::new(0, 0, SignalKind::Buy),
            Signal::new(3, 0, SignalKind::Hold),
            Signal::new(8, 0, SignalKind::Sell),
            Signal::new(9, 0, SignalKind::Buy),
        ];
        let executable = guard.executable_signals(&signals, 10);
        assert_eq!(executable.len(), 2);
        assert_eq!(executable[0].fill_bar_index, 1);
        assert_eq!(executable[1].fill_bar_index, 9);
        assert_eq!(guard.unfillable_signal_count(&signals, 10), 1);
    }

    #[test]
    fn out_of_order_fills_are_flagged() {
        let guard = NoLookaheadGuard::next_bar();
        let fills = [fill(0, 5), fill(2, 3), fill(4, 6)];
        let report = guard.validate_fills_in_order(&fills);
        assert_eq!(report.violation_count(), 1);
        assert_eq!(report.violations[0].reason, ViolationReason::FillOutOfOrder);
        assert!(guard.validate_fills(&fills).is_valid());
    }

    #[test]
    fn overflow_never_wraps_or_panics() {
        let guard = NoLookaheadGuard::next_bar();
        assert_eq!(guard.earliest_fill_bar(usize::MAX), None);
        assert!(!guard.is_fill_allowed(usize::MAX, usize::MAX));
        let violation = guard
            .validate_fill(&fill(usize::MAX, usize::MAX))
            .unwrap_err();
        assert_eq!(violation.reason, ViolationReason::EarliestBarOverflow);
        assert_eq!(violation.earliest_allowed_bar, None);
    }
}
