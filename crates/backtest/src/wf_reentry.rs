//! Re-entry cooldown after an exit in walk-forward backtests.
//!
//! Mechanically blocks new long entries for `n` bars after an exit fill:
//! the first eligible entry bar is `exit_bar + n + 1` (entry/exit bars are
//! fill bars, i.e. next-open after a closed signal bar, so no look-ahead).
//! Zero cooldown still forbids re-entering on the exit bar itself. A
//! cooldown may cut churn/fees or skip good re-entries; no return claim is
//! made here — measure out-of-sample, select any value on train data only.

/// Largest accepted cooldown; far beyond a 7-day/15m fold (672 bars).
pub const MAX_COOLDOWN_BARS: usize = 100_000;

/// Why a cooldown configuration was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReentryError {
    /// Cooldown exceeds [`MAX_COOLDOWN_BARS`].
    CooldownTooLarge {
        cooldown_bars: usize,
        max_bars: usize,
    },
}

/// Validated re-entry cooldown configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReentryConfig {
    cooldown_bars: usize,
}

impl ReentryConfig {
    /// Creates a config, rejecting cooldowns above [`MAX_COOLDOWN_BARS`].
    pub fn try_new(cooldown_bars: usize) -> Result<Self, ReentryError> {
        if cooldown_bars > MAX_COOLDOWN_BARS {
            return Err(ReentryError::CooldownTooLarge {
                cooldown_bars,
                max_bars: MAX_COOLDOWN_BARS,
            });
        }
        Ok(Self { cooldown_bars })
    }

    /// A disabled cooldown: re-entry allowed on the bar after an exit.
    pub fn disabled() -> Self {
        Self { cooldown_bars: 0 }
    }

    /// The cooldown length in bars.
    pub fn cooldown_bars(&self) -> usize {
        self.cooldown_bars
    }
}

/// Outcome of asking the gate about one candidate entry bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReentryDecision {
    /// The entry may proceed at this bar's open.
    Allowed,
    /// The entry is inside the cooldown window after the last exit.
    Blocked {
        /// Bars still to wait, counting the candidate bar itself.
        bars_remaining: usize,
        /// First bar index at which an entry becomes eligible.
        next_eligible_bar: usize,
    },
}

impl ReentryDecision {
    /// Whether this decision permits the entry.
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed)
    }
}

/// First eligible entry bar after `exit_bar` under `cooldown_bars`.
/// `None` only on overflow, unreachable for validated configs.
pub fn next_eligible_bar(exit_bar: usize, cooldown_bars: usize) -> Option<usize> {
    exit_bar.checked_add(cooldown_bars)?.checked_add(1)
}

/// Whether an entry filling at `entry_bar` is blocked by one exit.
pub fn is_blocked_by_exit(entry_bar: usize, exit_bar: usize, cooldown_bars: usize) -> bool {
    match next_eligible_bar(exit_bar, cooldown_bars) {
        Some(eligible) => entry_bar < eligible,
        None => true,
    }
}

/// Stateful cooldown gate for a replay loop. Call `record_exit` when an
/// exit fill flattens the position and `try_enter` once per candidate entry
/// (passing its fill bar); counters count signals, not bars. Reset at each
/// fold boundary unless carrying state across folds is a documented choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReentryGate {
    config: ReentryConfig,
    last_exit_bar: Option<usize>,
    exit_count: usize,
    allowed_count: usize,
    blocked_count: usize,
}

impl ReentryGate {
    /// Creates a gate with no recorded exit.
    pub fn new(config: ReentryConfig) -> Self {
        Self {
            config,
            last_exit_bar: None,
            exit_count: 0,
            allowed_count: 0,
            blocked_count: 0,
        }
    }

    /// Creates a gate directly from a cooldown length in bars.
    pub fn from_bars(cooldown_bars: usize) -> Result<Self, ReentryError> {
        Ok(Self::new(ReentryConfig::try_new(cooldown_bars)?))
    }

    /// The gate's configuration.
    pub fn config(&self) -> ReentryConfig {
        self.config
    }

    /// Records an exit fill; stale/duplicate exits are ignored (`false`).
    pub fn record_exit(&mut self, exit_bar: usize) -> bool {
        if self.last_exit_bar.is_some_and(|last| exit_bar <= last) {
            return false;
        }
        self.last_exit_bar = Some(exit_bar);
        self.exit_count += 1;
        true
    }

    /// Bar index of the most recent recorded exit, if any.
    pub fn last_exit_bar(&self) -> Option<usize> {
        self.last_exit_bar
    }

    /// First eligible entry bar given the last exit, if any occurred.
    pub fn next_eligible_bar(&self) -> Option<usize> {
        self.last_exit_bar
            .and_then(|exit| next_eligible_bar(exit, self.config.cooldown_bars()))
    }

    /// Whether an entry at `entry_bar` would be allowed; pure query.
    pub fn can_enter(&self, entry_bar: usize) -> bool {
        match self.last_exit_bar {
            None => true,
            Some(exit) => !is_blocked_by_exit(entry_bar, exit, self.config.cooldown_bars()),
        }
    }

    /// Bars still to wait at `entry_bar`; zero if eligible or no exit yet.
    pub fn bars_remaining(&self, entry_bar: usize) -> usize {
        match self.next_eligible_bar() {
            Some(eligible) => eligible.saturating_sub(entry_bar),
            None => 0,
        }
    }

    /// Decides one candidate entry, updating allowed/blocked counters.
    pub fn try_enter(&mut self, entry_bar: usize) -> ReentryDecision {
        let decision = match self.next_eligible_bar() {
            Some(eligible) if entry_bar < eligible => ReentryDecision::Blocked {
                bars_remaining: eligible - entry_bar,
                next_eligible_bar: eligible,
            },
            _ => ReentryDecision::Allowed,
        };
        if decision.is_allowed() {
            self.allowed_count += 1;
        } else {
            self.blocked_count += 1;
        }
        decision
    }

    /// Number of exits recorded.
    pub fn exit_count(&self) -> usize {
        self.exit_count
    }

    /// Number of candidate entries allowed.
    pub fn allowed_count(&self) -> usize {
        self.allowed_count
    }

    /// Number of candidate entries blocked.
    pub fn blocked_count(&self) -> usize {
        self.blocked_count
    }

    /// Clears exit history and counters (fold boundary), keeping config.
    pub fn reset(&mut self) {
        self.last_exit_bar = None;
        self.exit_count = 0;
        self.allowed_count = 0;
        self.blocked_count = 0;
    }
}

/// Result of [`filter_entry_bars`]: accepted/blocked bars, ascending.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FilterOutcome {
    pub accepted: Vec<usize>,
    pub blocked: Vec<usize>,
}

/// Splits desired entry bars into accepted/blocked sets. Diagnostic only:
/// exits come from a no-cooldown run, but blocking an entry would change
/// later exits in a real replay — use [`ReentryGate`] in the engine for
/// authoritative results. Inputs may be unsorted; outputs are ascending.
pub fn filter_entry_bars(
    desired_entries: &[usize],
    exit_bars: &[usize],
    cooldown_bars: usize,
) -> Result<FilterOutcome, ReentryError> {
    let config = ReentryConfig::try_new(cooldown_bars)?;
    let mut entries: Vec<usize> = desired_entries.to_vec();
    entries.sort_unstable();
    let mut exits: Vec<usize> = exit_bars.to_vec();
    exits.sort_unstable();
    let mut outcome = FilterOutcome::default();
    for entry in entries {
        let blocked = match exits.iter().rev().find(|&&exit| exit <= entry) {
            Some(&exit) => is_blocked_by_exit(entry, exit, config.cooldown_bars()),
            None => false,
        };
        if blocked {
            outcome.blocked.push(entry);
        } else {
            outcome.accepted.push(entry);
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_exit_means_entry_allowed() {
        let mut gate = ReentryGate::from_bars(4).expect("valid cooldown");
        assert!(gate.can_enter(0));
        assert_eq!(gate.bars_remaining(0), 0);
        assert_eq!(gate.try_enter(0), ReentryDecision::Allowed);
        assert_eq!(gate.allowed_count(), 1);
    }

    #[test]
    fn zero_cooldown_blocks_only_the_exit_bar() {
        let mut gate = ReentryGate::new(ReentryConfig::disabled());
        assert!(gate.record_exit(10));
        assert!(!gate.can_enter(10));
        assert!(gate.can_enter(11));
        assert_eq!(gate.next_eligible_bar(), Some(11));
    }

    #[test]
    fn cooldown_blocks_exactly_n_following_bars() {
        let mut gate = ReentryGate::from_bars(3).expect("valid cooldown");
        assert!(gate.record_exit(10));
        for bar in [10, 11, 12, 13] {
            assert!(!gate.can_enter(bar), "bar {bar} should be blocked");
        }
        assert!(gate.can_enter(14));
        assert_eq!(gate.bars_remaining(11), 3);
        assert_eq!(gate.bars_remaining(14), 0);
    }

    #[test]
    fn try_enter_reports_remaining_and_counts_attempts() {
        let mut gate = ReentryGate::from_bars(2).expect("valid cooldown");
        gate.record_exit(5);
        let blocked = gate.try_enter(6);
        assert_eq!(
            blocked,
            ReentryDecision::Blocked {
                bars_remaining: 2,
                next_eligible_bar: 8,
            }
        );
        assert!(!blocked.is_allowed());
        assert_eq!(gate.try_enter(8), ReentryDecision::Allowed);
        assert_eq!(gate.blocked_count(), 1);
        assert_eq!(gate.allowed_count(), 1);
        assert_eq!(gate.exit_count(), 1);
    }

    #[test]
    fn stale_or_duplicate_exit_is_ignored() {
        let mut gate = ReentryGate::from_bars(1).expect("valid cooldown");
        assert!(gate.record_exit(20));
        assert!(!gate.record_exit(20));
        assert!(!gate.record_exit(7));
        assert_eq!(gate.last_exit_bar(), Some(20));
        assert_eq!(gate.exit_count(), 1);
        assert!(gate.record_exit(30));
        assert_eq!(gate.next_eligible_bar(), Some(32));
    }

    #[test]
    fn reset_clears_state_for_next_fold() {
        let mut gate = ReentryGate::from_bars(8).expect("valid cooldown");
        gate.record_exit(100);
        gate.try_enter(101);
        gate.reset();
        assert_eq!(gate.last_exit_bar(), None);
        assert_eq!(gate.blocked_count(), 0);
        assert!(gate.can_enter(101));
        assert_eq!(gate.config().cooldown_bars(), 8);
    }

    #[test]
    fn config_validation() {
        assert!(ReentryConfig::try_new(MAX_COOLDOWN_BARS).is_ok());
        assert_eq!(
            ReentryConfig::try_new(MAX_COOLDOWN_BARS + 1),
            Err(ReentryError::CooldownTooLarge {
                cooldown_bars: MAX_COOLDOWN_BARS + 1,
                max_bars: MAX_COOLDOWN_BARS,
            })
        );
        let config = ReentryConfig::try_new(4).expect("valid cooldown");
        assert_eq!(config.cooldown_bars(), 4);
    }

    #[test]
    fn filter_splits_entries_against_latest_exit() {
        // Exit 10, cooldown 3 blocks 11..=13; exit 30 blocks 31..=33.
        let outcome =
            filter_entry_bars(&[32, 5, 12, 14, 31, 40], &[30, 10], 3).expect("valid cooldown");
        assert_eq!(outcome.accepted, vec![5, 14, 40]);
        assert_eq!(outcome.blocked, vec![12, 31, 32]);
    }

    #[test]
    fn pure_helpers_match_gate_semantics() {
        assert_eq!(next_eligible_bar(10, 0), Some(11));
        assert_eq!(next_eligible_bar(10, 3), Some(14));
        assert!(is_blocked_by_exit(13, 10, 3));
        assert!(!is_blocked_by_exit(14, 10, 3));
        assert_eq!(next_eligible_bar(usize::MAX, 0), None);
        assert!(is_blocked_by_exit(0, usize::MAX, 0));
    }
}
