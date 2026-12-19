//! Cooldown bars after an exit before the next entry is allowed.
//!
//! After a position closes, a strategy often should sit out for a fixed
//! number of bars instead of immediately re-entering on the next signal.
//! This module is the pure, bar-index based gate for that rule: record an
//! exit, advance it as new bars arrive, and ask whether an entry is
//! allowed yet.
//!
//! Semantics (deliberately simple and documented so backtest and live
//! paper-trading agree):
//!
//! * An exit on bar `E` with a required cooldown of `N` bars makes bar
//!   `E + N` the earliest entry bar. A cooldown of `0` therefore allows
//!   re-entry on the exit bar itself, `1` allows the next bar, and so on.
//! * Entries are blocked while `current_bar < E + N`.
//! * Stop-loss and risk-halt exits can add extra bars on top of the base
//!   cooldown, and consecutive stop-losses can escalate the wait further.
//! * Duplicate or out-of-order bar updates are ignored, never rewinding
//!   the gate. Gaps (missed bars) count in full: time passing is time
//!   passing, whether or not every bar was observed.
//!
//! The module is pure logic only: no I/O, no clock, no network. Callers
//! supply monotonically increasing bar indices (for example a candle
//! counter for the 15-minute timeframe).

use std::fmt;

/// Largest cooldown value accepted without clamping, in bars.
///
/// At 15 minutes per bar this is far beyond any sane setting; it exists
/// only to keep arithmetic and configuration mistakes bounded.
pub const MAX_COOLDOWN_BARS: u32 = 100_000;

/// Default base cooldown after any exit, in bars (45 minutes at 15m).
pub const DEFAULT_BASE_BARS: u32 = 3;

/// Default extra bars added after a stop-loss exit.
pub const DEFAULT_STOP_LOSS_EXTRA_BARS: u32 = 3;

/// Default extra bars added after a risk-halt exit.
pub const DEFAULT_RISK_HALT_EXTRA_BARS: u32 = 9;

/// Default extra bars added per consecutive stop-loss beyond the first.
pub const DEFAULT_LOSS_STREAK_EXTRA_BARS: u32 = 2;

/// Default hard cap on a single cooldown, in bars (12 hours at 15m).
pub const DEFAULT_MAX_BARS: u32 = 48;

/// Why a position was closed, which decides how long the cooldown is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExitKind {
    /// Position closed at its profit target.
    TakeProfit,
    /// Position closed by its stop-loss.
    StopLoss,
    /// Position closed because the strategy signal reversed.
    SignalReverse,
    /// Position closed manually by the operator.
    Manual,
    /// Position closed because a risk guard halted trading.
    RiskHalt,
}

impl ExitKind {
    /// Whether this exit counts as a loss for streak escalation.
    pub fn is_loss(self) -> bool {
        matches!(self, ExitKind::StopLoss)
    }

    /// Short stable label for logs and reports.
    pub fn label(self) -> &'static str {
        match self {
            ExitKind::TakeProfit => "take_profit",
            ExitKind::StopLoss => "stop_loss",
            ExitKind::SignalReverse => "signal_reverse",
            ExitKind::Manual => "manual",
            ExitKind::RiskHalt => "risk_halt",
        }
    }

    /// Extra cooldown bars this exit kind adds under `config`.
    pub fn extra_bars(self, config: &CooldownConfig) -> u32 {
        match self {
            ExitKind::TakeProfit | ExitKind::SignalReverse => 0,
            ExitKind::StopLoss => config.stop_loss_extra_bars,
            ExitKind::Manual => config.manual_extra_bars,
            ExitKind::RiskHalt => config.risk_halt_extra_bars,
        }
    }
}

/// Configuration for the cooldown gate. All values are in bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CooldownConfig {
    /// Bars to wait after every exit, before any extras.
    pub base_bars: u32,
    /// Extra bars after a stop-loss exit.
    pub stop_loss_extra_bars: u32,
    /// Extra bars after a risk-halt exit.
    pub risk_halt_extra_bars: u32,
    /// Extra bars after a manual exit.
    pub manual_extra_bars: u32,
    /// Extra bars per consecutive stop-loss beyond the first.
    pub loss_streak_extra_bars_per_loss: u32,
    /// Hard cap on one cooldown. `0` means no cap (other than
    /// [`MAX_COOLDOWN_BARS`]).
    pub max_bars: u32,
}

impl Default for CooldownConfig {
    fn default() -> Self {
        Self {
            base_bars: DEFAULT_BASE_BARS,
            stop_loss_extra_bars: DEFAULT_STOP_LOSS_EXTRA_BARS,
            risk_halt_extra_bars: DEFAULT_RISK_HALT_EXTRA_BARS,
            manual_extra_bars: 0,
            loss_streak_extra_bars_per_loss: DEFAULT_LOSS_STREAK_EXTRA_BARS,
            max_bars: DEFAULT_MAX_BARS,
        }
    }
}

impl CooldownConfig {
    /// A configuration with only a base cooldown and no extras or cap.
    pub fn base_only(base_bars: u32) -> Self {
        Self {
            base_bars,
            stop_loss_extra_bars: 0,
            risk_halt_extra_bars: 0,
            manual_extra_bars: 0,
            loss_streak_extra_bars_per_loss: 0,
            max_bars: 0,
        }
    }

    /// A configuration that never blocks re-entry.
    pub fn disabled() -> Self {
        Self::base_only(0)
    }

    /// Whether this configuration can ever block an entry.
    pub fn is_enabled(&self) -> bool {
        self.base_bars > 0
            || self.stop_loss_extra_bars > 0
            || self.risk_halt_extra_bars > 0
            || self.manual_extra_bars > 0
            || self.loss_streak_extra_bars_per_loss > 0
    }

    /// Clamp every field into the supported range.
    ///
    /// Each field is capped at [`MAX_COOLDOWN_BARS`]. A non-zero
    /// `max_bars` below `base_bars` is raised to `base_bars`, so the cap
    /// can trim extras but never silently shrinks the base wait.
    pub fn normalized(self) -> Self {
        let base_bars = self.base_bars.min(MAX_COOLDOWN_BARS);
        let mut max_bars = self.max_bars.min(MAX_COOLDOWN_BARS);
        if max_bars > 0 && max_bars < base_bars {
            max_bars = base_bars;
        }
        Self {
            base_bars,
            stop_loss_extra_bars: self.stop_loss_extra_bars.min(MAX_COOLDOWN_BARS),
            risk_halt_extra_bars: self.risk_halt_extra_bars.min(MAX_COOLDOWN_BARS),
            manual_extra_bars: self.manual_extra_bars.min(MAX_COOLDOWN_BARS),
            loss_streak_extra_bars_per_loss: self
                .loss_streak_extra_bars_per_loss
                .min(MAX_COOLDOWN_BARS),
            max_bars,
        }
    }

    /// Validate without clamping; see [`CooldownConfigError`].
    pub fn validate(&self) -> Result<(), CooldownConfigError> {
        let fields = [
            ("base_bars", self.base_bars),
            ("stop_loss_extra_bars", self.stop_loss_extra_bars),
            ("risk_halt_extra_bars", self.risk_halt_extra_bars),
            ("manual_extra_bars", self.manual_extra_bars),
            (
                "loss_streak_extra_bars_per_loss",
                self.loss_streak_extra_bars_per_loss,
            ),
            ("max_bars", self.max_bars),
        ];
        for (field, value) in fields {
            if value > MAX_COOLDOWN_BARS {
                return Err(CooldownConfigError::FieldTooLarge { field, value });
            }
        }
        Ok(())
    }
}

/// Why a [`CooldownConfig`] was rejected by strict validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CooldownConfigError {
    /// A field exceeded [`MAX_COOLDOWN_BARS`].
    FieldTooLarge {
        /// Name of the offending field.
        field: &'static str,
        /// The rejected value.
        value: u32,
    },
}

impl fmt::Display for CooldownConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CooldownConfigError::FieldTooLarge { field, value } => write!(
                f,
                "cooldown config field {field} = {value} exceeds max {MAX_COOLDOWN_BARS} bars"
            ),
        }
    }
}

impl std::error::Error for CooldownConfigError {}

/// Required cooldown bars for an exit, given the loss streak *including*
/// this exit (so the first stop-loss has a streak of 1 and adds no streak
/// extra; the second adds one step, and so on).
pub fn required_cooldown_bars(
    config: &CooldownConfig,
    kind: ExitKind,
    loss_streak_including_this_exit: u32,
) -> u32 {
    let config = config.normalized();
    let streak_steps = if kind.is_loss() {
        loss_streak_including_this_exit.saturating_sub(1)
    } else {
        0
    };
    let streak_extra = streak_steps.saturating_mul(config.loss_streak_extra_bars_per_loss);
    let total = config
        .base_bars
        .saturating_add(kind.extra_bars(&config))
        .saturating_add(streak_extra);
    let capped = if config.max_bars > 0 {
        total.min(config.max_bars)
    } else {
        total
    };
    capped.min(MAX_COOLDOWN_BARS)
}

/// Earliest bar index at which entry is allowed after an exit.
pub fn earliest_entry_bar(exit_bar: u64, required_bars: u32) -> u64 {
    exit_bar.saturating_add(u64::from(required_bars))
}

/// Whether the cooldown from `exit_bar` has completed by `current_bar`.
pub fn is_cooldown_complete(exit_bar: u64, current_bar: u64, required_bars: u32) -> bool {
    current_bar >= earliest_entry_bar(exit_bar, required_bars)
}

/// Bars still to wait at `current_bar`; `0` once the cooldown completes.
pub fn remaining_cooldown_bars(exit_bar: u64, current_bar: u64, required_bars: u32) -> u64 {
    earliest_entry_bar(exit_bar, required_bars).saturating_sub(current_bar)
}

/// Snapshot of the gate at the last seen bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CooldownStatus {
    /// No cooldown is active; an entry may be taken.
    Ready,
    /// A cooldown is active and entries are blocked.
    Cooling {
        /// Bars still to wait from the last seen bar.
        remaining_bars: u64,
        /// First bar index at which entry becomes allowed.
        ready_at_bar: u64,
        /// Exit that started (or last extended) this cooldown.
        exit_kind: ExitKind,
    },
}

impl CooldownStatus {
    /// Whether entries are allowed in this state.
    pub fn is_ready(&self) -> bool {
        matches!(self, CooldownStatus::Ready)
    }

    /// Bars remaining, or `0` when ready.
    pub fn remaining_bars(&self) -> u64 {
        match self {
            CooldownStatus::Ready => 0,
            CooldownStatus::Cooling { remaining_bars, .. } => *remaining_bars,
        }
    }
}

/// Decision returned when an entry is requested through the gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryDecision {
    /// The cooldown has completed; entry is allowed.
    Allowed,
    /// The cooldown is still running; entry is blocked.
    Blocked {
        /// Bars still to wait from the queried bar.
        remaining_bars: u64,
        /// First bar index at which entry becomes allowed.
        ready_at_bar: u64,
        /// Exit that started (or last extended) this cooldown.
        exit_kind: ExitKind,
    },
}

impl EntryDecision {
    /// Whether the entry was allowed.
    pub fn is_allowed(&self) -> bool {
        matches!(self, EntryDecision::Allowed)
    }
}

/// Stateful cooldown gate: record exits, advance bars, gate entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CooldownBars {
    config: CooldownConfig,
    exit_kind: Option<ExitKind>,
    exit_bar: Option<u64>,
    ready_at_bar: Option<u64>,
    last_seen_bar: Option<u64>,
    loss_streak: u32,
    exits_recorded: u64,
    checks_allowed: u64,
    checks_blocked: u64,
    overrides: u64,
    ignored_bar_updates: u64,
}

impl Default for CooldownBars {
    fn default() -> Self {
        Self::new(CooldownConfig::default())
    }
}

impl CooldownBars {
    /// Create a gate, clamping `config` via [`CooldownConfig::normalized`].
    pub fn new(config: CooldownConfig) -> Self {
        Self {
            config: config.normalized(),
            exit_kind: None,
            exit_bar: None,
            ready_at_bar: None,
            last_seen_bar: None,
            loss_streak: 0,
            exits_recorded: 0,
            checks_allowed: 0,
            checks_blocked: 0,
            overrides: 0,
            ignored_bar_updates: 0,
        }
    }

    /// Create a gate, rejecting an out-of-range config instead of clamping.
    pub fn try_new(config: CooldownConfig) -> Result<Self, CooldownConfigError> {
        config.validate()?;
        Ok(Self::new(config))
    }

    /// The normalized configuration in use.
    pub fn config(&self) -> CooldownConfig {
        self.config
    }

    /// Replace the configuration. An already-running cooldown keeps its
    /// original ready bar; the new config applies to future exits.
    pub fn set_config(&mut self, config: CooldownConfig) {
        self.config = config.normalized();
    }

    /// Record a position exit on `exit_bar` and start the cooldown.
    ///
    /// Returns the required cooldown bars for this exit. If a cooldown is
    /// already running (which should not happen without a position, but
    /// is handled safely), the later of the two ready bars wins, so a
    /// second exit can extend but never shorten the wait. A take-profit
    /// or signal-reverse exit resets the loss streak; a stop-loss grows
    /// it; manual and risk-halt exits leave it unchanged.
    pub fn on_exit(&mut self, kind: ExitKind, exit_bar: u64) -> u32 {
        if kind.is_loss() {
            self.loss_streak = self.loss_streak.saturating_add(1);
        } else if matches!(kind, ExitKind::TakeProfit | ExitKind::SignalReverse) {
            self.loss_streak = 0;
        }
        let required = required_cooldown_bars(&self.config, kind, self.loss_streak);
        let ready_at = earliest_entry_bar(exit_bar, required);
        self.ready_at_bar = Some(match self.ready_at_bar {
            Some(existing) if self.is_cooling_at(exit_bar) => existing.max(ready_at),
            _ => ready_at,
        });
        self.exit_kind = Some(kind);
        self.exit_bar = Some(exit_bar);
        self.last_seen_bar = Some(match self.last_seen_bar {
            Some(seen) => seen.max(exit_bar),
            None => exit_bar,
        });
        self.exits_recorded = self.exits_recorded.saturating_add(1);
        required
    }

    /// Advance the gate to a newly observed bar and return the status.
    ///
    /// Duplicate or out-of-order bars are ignored (and counted) rather
    /// than rewinding the gate. Gaps count in full.
    pub fn on_new_bar(&mut self, bar: u64) -> CooldownStatus {
        if let Some(seen) = self.last_seen_bar {
            if bar <= seen {
                self.ignored_bar_updates = self.ignored_bar_updates.saturating_add(1);
                return self.status();
            }
        }
        self.last_seen_bar = Some(bar);
        self.status()
    }

    /// Whether an entry is allowed on `bar`, without mutating state.
    pub fn can_enter_at(&self, bar: u64) -> bool {
        match self.ready_at_bar {
            None => true,
            Some(ready_at) => bar >= ready_at,
        }
    }

    /// Whether an entry is allowed at the last seen bar. Before any bar
    /// or exit has been seen, entry is allowed.
    pub fn can_enter_now(&self) -> bool {
        match self.last_seen_bar.or(self.exit_bar) {
            Some(bar) => self.can_enter_at(bar),
            None => true,
        }
    }

    /// Whether a cooldown is still running at `bar`.
    pub fn is_cooling_at(&self, bar: u64) -> bool {
        !self.can_enter_at(bar)
    }

    /// Ask the gate for an entry decision at `bar`, counting the check.
    pub fn check_entry_at(&mut self, bar: u64) -> EntryDecision {
        match self.last_seen_bar {
            Some(seen) if bar <= seen => {}
            _ => self.last_seen_bar = Some(bar),
        }
        match (self.ready_at_bar, self.exit_kind) {
            (Some(ready_at), Some(kind)) if bar < ready_at => {
                self.checks_blocked = self.checks_blocked.saturating_add(1);
                EntryDecision::Blocked {
                    remaining_bars: ready_at.saturating_sub(bar),
                    ready_at_bar: ready_at,
                    exit_kind: kind,
                }
            }
            _ => {
                self.checks_allowed = self.checks_allowed.saturating_add(1);
                EntryDecision::Allowed
            }
        }
    }

    /// Status at the last seen bar (or the exit bar if none was seen).
    pub fn status(&self) -> CooldownStatus {
        let now = self.last_seen_bar.or(self.exit_bar).unwrap_or(0);
        self.status_at(now)
    }

    /// Status as it would be on `bar`, without mutating state.
    pub fn status_at(&self, bar: u64) -> CooldownStatus {
        match (self.ready_at_bar, self.exit_kind) {
            (Some(ready_at), Some(kind)) if bar < ready_at => CooldownStatus::Cooling {
                remaining_bars: ready_at.saturating_sub(bar),
                ready_at_bar: ready_at,
                exit_kind: kind,
            },
            _ => CooldownStatus::Ready,
        }
    }

    /// Bars still to wait from the last seen bar; `0` when ready.
    pub fn remaining_bars(&self) -> u64 {
        self.status().remaining_bars()
    }

    /// Bars still to wait from `bar`; `0` once ready at that bar.
    pub fn remaining_bars_at(&self, bar: u64) -> u64 {
        self.status_at(bar).remaining_bars()
    }

    /// First bar at which entry is allowed, if an exit was recorded.
    pub fn ready_at_bar(&self) -> Option<u64> {
        self.ready_at_bar
    }

    /// Bar index of the most recent exit, if any.
    pub fn last_exit_bar(&self) -> Option<u64> {
        self.exit_bar
    }

    /// Kind of the most recent exit, if any.
    pub fn last_exit_kind(&self) -> Option<ExitKind> {
        self.exit_kind
    }

    /// Last bar index observed through exits, bar updates, or checks.
    pub fn last_seen_bar(&self) -> Option<u64> {
        self.last_seen_bar
    }

    /// Current consecutive stop-loss streak.
    pub fn loss_streak(&self) -> u32 {
        self.loss_streak
    }

    /// Total length of the current/last cooldown in bars, including any
    /// extensions. `0` when no exit has been recorded.
    pub fn total_cooldown_bars(&self) -> u64 {
        match (self.exit_bar, self.ready_at_bar) {
            (Some(exit), Some(ready_at)) => ready_at.saturating_sub(exit),
            _ => 0,
        }
    }

    /// Bars elapsed since the last exit at the last seen bar.
    pub fn bars_since_exit(&self) -> Option<u64> {
        match (self.exit_bar, self.last_seen_bar) {
            (Some(exit), Some(seen)) => Some(seen.saturating_sub(exit)),
            _ => None,
        }
    }

    /// Fraction of the current cooldown elapsed at the last seen bar,
    /// in `[0.0, 1.0]`. `1.0` when ready or no exit was recorded.
    pub fn progress(&self) -> f64 {
        let total = self.total_cooldown_bars();
        if total == 0 {
            return 1.0;
        }
        let elapsed = self.bars_since_exit().unwrap_or(0).min(total);
        elapsed as f64 / total as f64
    }

    /// Extend the current cooldown by `extra_bars` from now.
    ///
    /// Works whether the gate is still cooling or already ready (in
    /// which case it re-enters cooldown). Returns `false` when no exit
    /// has been recorded, since there is nothing to extend.
    pub fn extend_by(&mut self, extra_bars: u32) -> bool {
        let (Some(ready_at), Some(_)) = (self.ready_at_bar, self.exit_bar) else {
            return false;
        };
        let now = self.last_seen_bar.unwrap_or(ready_at);
        let anchor = ready_at.max(now);
        self.ready_at_bar = Some(anchor.saturating_add(u64::from(extra_bars)));
        true
    }

    /// Shorten the current cooldown by `bars`, never before the last
    /// seen bar. Returns the bars actually removed.
    pub fn shorten_by(&mut self, bars: u32) -> u64 {
        let Some(ready_at) = self.ready_at_bar else {
            return 0;
        };
        let floor = self.last_seen_bar.unwrap_or(0);
        let new_ready = ready_at.saturating_sub(u64::from(bars)).max(floor);
        self.ready_at_bar = Some(new_ready);
        ready_at.saturating_sub(new_ready)
    }

    /// Operator override: end the cooldown immediately.
    ///
    /// Returns `true` if a cooldown was actually running. Overrides are
    /// counted so they stay visible in reports.
    pub fn force_ready(&mut self) -> bool {
        if self.can_enter_now() {
            return false;
        }
        if let Some(seen) = self.last_seen_bar {
            self.ready_at_bar = Some(seen);
        } else if let Some(exit) = self.exit_bar {
            self.ready_at_bar = Some(exit);
        }
        self.overrides = self.overrides.saturating_add(1);
        true
    }

    /// Clear the active cooldown and loss streak, keeping counters.
    pub fn clear_cooldown(&mut self) {
        self.exit_kind = None;
        self.exit_bar = None;
        self.ready_at_bar = None;
        self.loss_streak = 0;
    }

    /// Reset everything except the configuration, counters included.
    pub fn reset(&mut self) {
        let config = self.config;
        *self = Self::new(config);
    }

    /// Number of exits recorded.
    pub fn exits_recorded(&self) -> u64 {
        self.exits_recorded
    }

    /// Number of entry checks that were allowed.
    pub fn checks_allowed(&self) -> u64 {
        self.checks_allowed
    }

    /// Number of entry checks that were blocked.
    pub fn checks_blocked(&self) -> u64 {
        self.checks_blocked
    }

    /// Number of operator overrides applied.
    pub fn overrides(&self) -> u64 {
        self.overrides
    }

    /// Number of duplicate or out-of-order bar updates ignored.
    pub fn ignored_bar_updates(&self) -> u64 {
        self.ignored_bar_updates
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> CooldownBars {
        CooldownBars::new(CooldownConfig::default())
    }

    #[test]
    fn fresh_gate_allows_entry() {
        let gate = gate();
        assert!(gate.can_enter_now());
        assert!(gate.can_enter_at(0));
        assert_eq!(gate.status(), CooldownStatus::Ready);
        assert_eq!(gate.remaining_bars(), 0);
        assert!((gate.progress() - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn base_cooldown_blocks_until_ready_bar() {
        let mut gate = gate();
        // Take-profit: base 3 bars, exit on bar 100, ready on bar 103.
        let required = gate.on_exit(ExitKind::TakeProfit, 100);
        assert_eq!(required, DEFAULT_BASE_BARS);
        assert_eq!(gate.ready_at_bar(), Some(103));
        assert!(!gate.can_enter_at(100));
        assert!(!gate.can_enter_at(102));
        assert!(gate.can_enter_at(103));
        assert!(gate.can_enter_at(200));
        assert_eq!(gate.remaining_bars_at(101), 2);
    }

    #[test]
    fn zero_cooldown_allows_same_bar_reentry() {
        let mut gate = CooldownBars::new(CooldownConfig::disabled());
        assert!(!gate.config().is_enabled());
        assert_eq!(gate.on_exit(ExitKind::StopLoss, 10), 0);
        assert!(gate.can_enter_at(10));
        assert!(gate.can_enter_now());
    }

    #[test]
    fn stop_loss_and_risk_halt_add_extra_bars() {
        let config = CooldownConfig::default();
        assert_eq!(required_cooldown_bars(&config, ExitKind::TakeProfit, 0), 3);
        assert_eq!(required_cooldown_bars(&config, ExitKind::StopLoss, 1), 6);
        assert_eq!(required_cooldown_bars(&config, ExitKind::RiskHalt, 0), 12);
        assert_eq!(required_cooldown_bars(&config, ExitKind::Manual, 0), 3);
    }

    #[test]
    fn loss_streak_escalates_and_resets_on_win() {
        let mut gate = gate();
        assert_eq!(gate.on_exit(ExitKind::StopLoss, 0), 6);
        assert_eq!(gate.loss_streak(), 1);
        // Second consecutive stop-loss: 3 base + 3 extra + 2 streak.
        assert_eq!(gate.on_exit(ExitKind::StopLoss, 20), 8);
        assert_eq!(gate.loss_streak(), 2);
        // Third: one more streak step.
        assert_eq!(gate.on_exit(ExitKind::StopLoss, 40), 10);
        // A win resets the streak, so the next loss starts over.
        assert_eq!(gate.on_exit(ExitKind::TakeProfit, 60), 3);
        assert_eq!(gate.loss_streak(), 0);
        assert_eq!(gate.on_exit(ExitKind::StopLoss, 80), 6);
    }

    #[test]
    fn max_bars_caps_the_cooldown() {
        let config = CooldownConfig {
            base_bars: 10,
            stop_loss_extra_bars: 10,
            risk_halt_extra_bars: 100,
            manual_extra_bars: 0,
            loss_streak_extra_bars_per_loss: 10,
            max_bars: 15,
        };
        assert_eq!(required_cooldown_bars(&config, ExitKind::RiskHalt, 0), 15);
        assert_eq!(required_cooldown_bars(&config, ExitKind::StopLoss, 5), 15);
    }

    #[test]
    fn bar_updates_advance_and_ignore_duplicates() {
        let mut gate = gate();
        gate.on_exit(ExitKind::TakeProfit, 100);
        let status = gate.on_new_bar(101);
        assert_eq!(status.remaining_bars(), 2);
        assert!(!status.is_ready());
        // Duplicate and out-of-order updates are ignored, not rewound.
        assert_eq!(gate.on_new_bar(101).remaining_bars(), 2);
        assert_eq!(gate.on_new_bar(50).remaining_bars(), 2);
        assert_eq!(gate.ignored_bar_updates(), 2);
        // A gap counts in full and completes the cooldown.
        assert_eq!(gate.on_new_bar(110), CooldownStatus::Ready);
        assert!(gate.can_enter_now());
        assert_eq!(gate.bars_since_exit(), Some(10));
    }

    #[test]
    fn check_entry_counts_allowed_and_blocked() {
        let mut gate = gate();
        gate.on_exit(ExitKind::StopLoss, 10);
        let blocked = gate.check_entry_at(12);
        assert!(!blocked.is_allowed());
        match blocked {
            EntryDecision::Blocked {
                remaining_bars,
                ready_at_bar,
                exit_kind,
            } => {
                assert_eq!(remaining_bars, 4);
                assert_eq!(ready_at_bar, 16);
                assert_eq!(exit_kind, ExitKind::StopLoss);
            }
            EntryDecision::Allowed => panic!("expected blocked decision"),
        }
        assert!(gate.check_entry_at(16).is_allowed());
        assert_eq!(gate.checks_blocked(), 1);
        assert_eq!(gate.checks_allowed(), 1);
        assert_eq!(gate.exits_recorded(), 1);
    }

    #[test]
    fn extend_shorten_and_force_ready() {
        let mut gate = gate();
        assert!(!gate.extend_by(5));
        gate.on_exit(ExitKind::TakeProfit, 100);
        assert!(gate.extend_by(2));
        assert_eq!(gate.ready_at_bar(), Some(105));
        gate.on_new_bar(104);
        // Shortening cannot move readiness before the last seen bar.
        assert_eq!(gate.shorten_by(10), 1);
        assert_eq!(gate.ready_at_bar(), Some(104));
        assert!(gate.can_enter_now());
        assert!(!gate.force_ready());
        // Extending a ready gate re-enters cooldown from now.
        assert!(gate.extend_by(3));
        assert_eq!(gate.ready_at_bar(), Some(107));
        assert!(!gate.can_enter_now());
        assert!(gate.force_ready());
        assert!(gate.can_enter_now());
        assert_eq!(gate.overrides(), 1);
    }

    #[test]
    fn second_exit_never_shortens_running_cooldown() {
        let mut gate = gate();
        gate.on_exit(ExitKind::RiskHalt, 100);
        assert_eq!(gate.ready_at_bar(), Some(112));
        // A (spurious) second exit with a shorter wait keeps bar 112.
        gate.on_exit(ExitKind::TakeProfit, 101);
        assert_eq!(gate.ready_at_bar(), Some(112));
        assert_eq!(gate.exits_recorded(), 2);
    }

    #[test]
    fn progress_tracks_elapsed_fraction() {
        let mut gate = CooldownBars::new(CooldownConfig::base_only(4));
        gate.on_exit(ExitKind::Manual, 10);
        assert!((gate.progress() - 0.0).abs() < f64::EPSILON);
        gate.on_new_bar(12);
        assert!((gate.progress() - 0.5).abs() < f64::EPSILON);
        gate.on_new_bar(99);
        assert!((gate.progress() - 1.0).abs() < f64::EPSILON);
        assert_eq!(gate.total_cooldown_bars(), 4);
    }

    #[test]
    fn config_validation_and_normalization() {
        let bad = CooldownConfig {
            base_bars: MAX_COOLDOWN_BARS + 1,
            ..CooldownConfig::default()
        };
        assert!(bad.validate().is_err());
        assert!(CooldownBars::try_new(bad).is_err());
        // The clamping constructor accepts and bounds it instead.
        let gate = CooldownBars::new(bad);
        assert_eq!(gate.config().base_bars, MAX_COOLDOWN_BARS);
        // A cap below the base is raised to the base.
        let raised = CooldownConfig {
            base_bars: 10,
            max_bars: 4,
            ..CooldownConfig::base_only(10)
        }
        .normalized();
        assert_eq!(raised.max_bars, 10);
    }

    #[test]
    fn pure_helpers_and_saturating_arithmetic() {
        assert_eq!(earliest_entry_bar(100, 3), 103);
        assert!(is_cooldown_complete(100, 103, 3));
        assert!(!is_cooldown_complete(100, 102, 3));
        assert_eq!(remaining_cooldown_bars(100, 101, 3), 2);
        assert_eq!(remaining_cooldown_bars(100, 500, 3), 0);
        assert_eq!(earliest_entry_bar(u64::MAX - 1, 10), u64::MAX);
        let mut gate = gate();
        gate.on_exit(ExitKind::RiskHalt, u64::MAX - 1);
        assert!(!gate.can_enter_at(u64::MAX - 1));
        assert!(gate.can_enter_at(u64::MAX));
    }

    #[test]
    fn clear_and_reset_restore_ready_state() {
        let mut gate = gate();
        gate.on_exit(ExitKind::StopLoss, 10);
        gate.check_entry_at(11);
        gate.clear_cooldown();
        assert!(gate.can_enter_now());
        assert_eq!(gate.loss_streak(), 0);
        assert_eq!(gate.checks_blocked(), 1);
        gate.on_exit(ExitKind::StopLoss, 20);
        gate.reset();
        assert!(gate.can_enter_now());
        assert_eq!(gate.exits_recorded(), 0);
        assert_eq!(gate.checks_blocked(), 0);
        assert_eq!(gate.config(), CooldownConfig::default());
    }
}
