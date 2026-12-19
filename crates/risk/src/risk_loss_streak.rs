//! Loss-streak circuit breaker: halt trading after `N` consecutive losing
//! trades, with explicit reset rules.
//!
//! This module is pure, standalone logic (std only, no I/O, no network). It
//! makes no claim about strategy profitability; it only enforces a
//! pre-committed stopping rule so a run of losses cannot keep compounding
//! through unchecked order flow. In Trading Bot Expert Step 3 the strategy
//! under test is BTCUSDT on the 15m timeframe with a 9/21 moving-average
//! crossover, exercised against Binance Spot testnet-shaped fixtures only.
//!
//! # Reset rules
//!
//! * A win resets the current loss streak to zero under
//!   [`ResetRule::OnWin`] and [`ResetRule::OnWinOrBreakeven`], and clears an
//!   active halt (a trade recorded while halted is still accounted for).
//! * A breakeven trade resets the streak (and clears a halt) only under
//!   [`ResetRule::OnWinOrBreakeven`]; otherwise it leaves the streak intact,
//!   so `loss, breakeven, loss` still counts as two consecutive losses.
//! * Under [`ResetRule::ManualOnly`] neither wins nor breakevens reset the
//!   streak or clear a halt; only [`LossStreakGuard::manual_reset`] (or an
//!   elapsed cooldown, below) does.
//! * If `halt_duration_secs` is configured, a halt also clears automatically
//!   once that many seconds have elapsed since the halt began, resetting the
//!   streak to zero. Time is supplied by the caller as Unix seconds, keeping
//!   this module deterministic and testable.

/// Classification of a single closed trade by its realised profit/loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TradeOutcome {
    /// Realised PnL strictly above the breakeven epsilon.
    Win,
    /// Realised PnL strictly below the negative breakeven epsilon.
    Loss,
    /// Realised PnL within the breakeven epsilon band (or non-finite).
    Breakeven,
}

impl TradeOutcome {
    /// Classify a realised PnL value against a breakeven epsilon band.
    ///
    /// A non-finite `pnl` (NaN or infinite) is classified as
    /// [`TradeOutcome::Breakeven`] so malformed input can never manufacture
    /// a win or a loss. A negative or non-finite `epsilon` is treated as
    /// `0.0`.
    pub fn from_pnl(pnl: f64, epsilon: f64) -> Self {
        classify_pnl(pnl, epsilon)
    }

    /// Returns `true` for [`TradeOutcome::Loss`].
    pub fn is_loss(self) -> bool {
        matches!(self, Self::Loss)
    }

    /// Returns `true` for [`TradeOutcome::Win`].
    pub fn is_win(self) -> bool {
        matches!(self, Self::Win)
    }

    /// Returns `true` for [`TradeOutcome::Breakeven`].
    pub fn is_breakeven(self) -> bool {
        matches!(self, Self::Breakeven)
    }
}

/// Which outcomes reset the loss streak and clear an active halt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ResetRule {
    /// A win resets the streak and clears a halt; breakeven does neither.
    #[default]
    OnWin,
    /// A win or a breakeven resets the streak and clears a halt.
    OnWinOrBreakeven,
    /// Nothing resets automatically; only a manual reset or an elapsed
    /// cooldown clears the streak and any halt.
    ManualOnly,
}

impl ResetRule {
    /// Returns `true` if `outcome` resets the streak under this rule.
    pub fn resets_on(self, outcome: TradeOutcome) -> bool {
        match self {
            Self::OnWin => outcome.is_win(),
            Self::OnWinOrBreakeven => outcome.is_win() || outcome.is_breakeven(),
            Self::ManualOnly => false,
        }
    }
}

/// Severity of the current streak, for display and pre-trade checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StreakRisk {
    /// No losses in the current streak.
    Normal,
    /// A streak is building but at least two losses remain before a halt.
    Warning,
    /// One more consecutive loss will trigger a halt.
    Critical,
    /// Trading is halted.
    Halted,
}

/// Configuration for [`LossStreakGuard`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LossStreakConfig {
    /// Halt after this many consecutive losing trades. Must be at least 1.
    pub max_consecutive_losses: u32,
    /// Which outcomes reset the streak and clear a halt.
    pub reset_rule: ResetRule,
    /// Half-width of the breakeven band applied to realised PnL. Must be
    /// finite and non-negative. Use `0.0` to treat any non-zero PnL as a
    /// win or loss.
    pub breakeven_epsilon: f64,
    /// Optional automatic halt expiry, in seconds since the halt began.
    /// `None` means a halt persists until a resetting outcome or a manual
    /// reset. When set, it must be greater than zero.
    pub halt_duration_secs: Option<u64>,
}

impl Default for LossStreakConfig {
    fn default() -> Self {
        Self {
            max_consecutive_losses: 3,
            reset_rule: ResetRule::OnWin,
            breakeven_epsilon: 0.0,
            halt_duration_secs: None,
        }
    }
}

impl LossStreakConfig {
    /// Build a configuration halting after `max_consecutive_losses` losses,
    /// with the default reset rule and no cooldown expiry.
    pub fn new(max_consecutive_losses: u32) -> Self {
        Self {
            max_consecutive_losses,
            ..Self::default()
        }
    }

    /// Validate the configuration, returning the first problem found.
    pub fn validate(&self) -> Result<(), LossStreakError> {
        if self.max_consecutive_losses == 0 {
            return Err(LossStreakError::ZeroMaxLosses);
        }
        if !self.breakeven_epsilon.is_finite() || self.breakeven_epsilon < 0.0 {
            return Err(LossStreakError::InvalidEpsilon);
        }
        if self.halt_duration_secs == Some(0) {
            return Err(LossStreakError::ZeroHaltDuration);
        }
        Ok(())
    }

    /// Return a copy with invalid fields replaced by safe values: a zero
    /// limit becomes 1, an invalid epsilon becomes `0.0`, and a zero halt
    /// duration becomes `None`.
    pub fn normalized(self) -> Self {
        Self {
            max_consecutive_losses: self.max_consecutive_losses.max(1),
            reset_rule: self.reset_rule,
            breakeven_epsilon: sanitize_epsilon(self.breakeven_epsilon),
            halt_duration_secs: self.halt_duration_secs.filter(|secs| *secs > 0),
        }
    }
}

/// Errors returned by checked constructors and recording methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LossStreakError {
    /// `max_consecutive_losses` was zero; a limit of at least 1 is required.
    ZeroMaxLosses,
    /// `breakeven_epsilon` was negative or non-finite.
    InvalidEpsilon,
    /// `halt_duration_secs` was `Some(0)`.
    ZeroHaltDuration,
    /// A recorded PnL was NaN or infinite (checked recording only).
    NonFinitePnl,
}

impl std::fmt::Display for LossStreakError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::ZeroMaxLosses => "max_consecutive_losses must be at least 1",
            Self::InvalidEpsilon => "breakeven_epsilon must be finite and non-negative",
            Self::ZeroHaltDuration => "halt_duration_secs must be greater than zero when set",
            Self::NonFinitePnl => "pnl must be finite",
        };
        f.write_str(message)
    }
}

impl std::error::Error for LossStreakError {}

/// Outcome of recording one trade in a [`LossStreakGuard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordResult {
    /// Classification of the trade that was recorded.
    pub outcome: TradeOutcome,
    /// Consecutive-loss streak after recording this trade.
    pub streak_after: u32,
    /// Whether trading is halted after recording this trade.
    pub halted: bool,
    /// Whether this trade is the one that triggered the halt.
    pub just_halted: bool,
    /// Whether this trade cleared a previously active halt.
    pub halt_cleared: bool,
    /// Further consecutive losses allowed before a halt; zero when halted.
    pub remaining_before_halt: u32,
}

/// Point-in-time view of a [`LossStreakGuard`], for reporting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LossStreakSnapshot {
    /// Current consecutive-loss streak.
    pub current_streak: u32,
    /// Longest consecutive-loss streak ever observed.
    pub longest_streak: u32,
    /// Configured halt threshold.
    pub max_consecutive_losses: u32,
    /// Whether trading is currently halted.
    pub halted: bool,
    /// Unix seconds at which the current halt began, if known.
    pub halted_at_unix_secs: Option<u64>,
    /// Number of times a halt has been triggered.
    pub halt_count: u64,
    /// Total winning trades recorded.
    pub total_wins: u64,
    /// Total losing trades recorded.
    pub total_losses: u64,
    /// Total breakeven trades recorded.
    pub total_breakevens: u64,
    /// Most recently recorded outcome, if any.
    pub last_outcome: Option<TradeOutcome>,
    /// Sum of finite realised PnL recorded via the PnL methods.
    pub total_pnl: f64,
    /// Current streak severity.
    pub risk: StreakRisk,
}

impl LossStreakSnapshot {
    /// Total trades recorded across all outcomes.
    pub fn total_trades(&self) -> u64 {
        self.total_wins
            .saturating_add(self.total_losses)
            .saturating_add(self.total_breakevens)
    }

    /// Fraction of recorded trades that were wins, in `[0.0, 1.0]`.
    /// Returns `0.0` when no trades have been recorded.
    pub fn win_rate(&self) -> f64 {
        let total = self.total_trades();
        if total == 0 {
            0.0
        } else {
            self.total_wins as f64 / total as f64
        }
    }
}

/// Stateful loss-streak circuit breaker.
///
/// Feed every closed trade through [`LossStreakGuard::record_outcome`] or
/// [`LossStreakGuard::record_pnl`], and consult
/// [`LossStreakGuard::can_trade`] (or
/// [`LossStreakGuard::can_trade_at`] when a cooldown is configured) before
/// opening a new position.
#[derive(Debug, Clone, PartialEq)]
pub struct LossStreakGuard {
    config: LossStreakConfig,
    current_streak: u32,
    longest_streak: u32,
    halted: bool,
    halted_at_unix_secs: Option<u64>,
    halt_count: u64,
    total_wins: u64,
    total_losses: u64,
    total_breakevens: u64,
    last_outcome: Option<TradeOutcome>,
    total_pnl: f64,
}

impl Default for LossStreakGuard {
    fn default() -> Self {
        Self::new(LossStreakConfig::default())
    }
}

impl LossStreakGuard {
    /// Create a guard, normalizing any invalid configuration fields to safe
    /// values (see [`LossStreakConfig::normalized`]). Never panics.
    pub fn new(config: LossStreakConfig) -> Self {
        Self {
            config: config.normalized(),
            current_streak: 0,
            longest_streak: 0,
            halted: false,
            halted_at_unix_secs: None,
            halt_count: 0,
            total_wins: 0,
            total_losses: 0,
            total_breakevens: 0,
            last_outcome: None,
            total_pnl: 0.0,
        }
    }

    /// Create a guard, rejecting an invalid configuration instead of
    /// normalizing it.
    pub fn try_new(config: LossStreakConfig) -> Result<Self, LossStreakError> {
        config.validate()?;
        Ok(Self::new(config))
    }

    /// Create a guard halting after `max_consecutive_losses` losses with
    /// otherwise default settings.
    pub fn with_max_losses(max_consecutive_losses: u32) -> Self {
        Self::new(LossStreakConfig::new(max_consecutive_losses))
    }

    /// The (normalized) configuration in force.
    pub fn config(&self) -> LossStreakConfig {
        self.config
    }

    /// Current consecutive-loss streak.
    pub fn current_streak(&self) -> u32 {
        self.current_streak
    }

    /// Longest consecutive-loss streak ever observed.
    pub fn longest_streak(&self) -> u32 {
        self.longest_streak
    }

    /// Whether trading is currently halted, without applying cooldown
    /// expiry. Use [`LossStreakGuard::can_trade_at`] for a time-aware check.
    pub fn is_halted(&self) -> bool {
        self.halted
    }

    /// Whether a new trade may be opened right now, ignoring cooldown
    /// expiry (no clock is consulted).
    pub fn can_trade(&self) -> bool {
        !self.halted
    }

    /// Number of times a halt has been triggered.
    pub fn halt_count(&self) -> u64 {
        self.halt_count
    }

    /// Unix seconds at which the current halt began, if it was recorded
    /// with a timestamp.
    pub fn halted_at_unix_secs(&self) -> Option<u64> {
        self.halted_at_unix_secs
    }

    /// Further consecutive losses allowed before a halt; zero when halted.
    pub fn remaining_before_halt(&self) -> u32 {
        if self.halted {
            0
        } else {
            self.config
                .max_consecutive_losses
                .saturating_sub(self.current_streak)
        }
    }

    /// Current streak severity.
    pub fn risk(&self) -> StreakRisk {
        if self.halted {
            StreakRisk::Halted
        } else if self.current_streak == 0 {
            StreakRisk::Normal
        } else if self.remaining_before_halt() <= 1 {
            StreakRisk::Critical
        } else {
            StreakRisk::Warning
        }
    }

    /// Point-in-time snapshot for reporting.
    pub fn snapshot(&self) -> LossStreakSnapshot {
        LossStreakSnapshot {
            current_streak: self.current_streak,
            longest_streak: self.longest_streak,
            max_consecutive_losses: self.config.max_consecutive_losses,
            halted: self.halted,
            halted_at_unix_secs: self.halted_at_unix_secs,
            halt_count: self.halt_count,
            total_wins: self.total_wins,
            total_losses: self.total_losses,
            total_breakevens: self.total_breakevens,
            last_outcome: self.last_outcome,
            total_pnl: self.total_pnl,
            risk: self.risk(),
        }
    }

    /// Record a closed trade by outcome, without a timestamp.
    ///
    /// A halt triggered here has no start time, so a configured cooldown
    /// cannot expire it; use [`LossStreakGuard::record_outcome_at`] when a
    /// cooldown is configured.
    pub fn record_outcome(&mut self, outcome: TradeOutcome) -> RecordResult {
        self.record_inner(outcome, None)
    }

    /// Record a closed trade by outcome at `now_unix_secs`.
    ///
    /// If a halt is active and its cooldown has elapsed by `now_unix_secs`,
    /// the halt and streak are cleared before this trade is recorded.
    pub fn record_outcome_at(&mut self, outcome: TradeOutcome, now_unix_secs: u64) -> RecordResult {
        self.maybe_expire_halt(now_unix_secs);
        self.record_inner(outcome, Some(now_unix_secs))
    }

    /// Record a closed trade by realised PnL, classified with the
    /// configured breakeven epsilon. Non-finite PnL is treated as
    /// breakeven and does not change the accumulated total.
    pub fn record_pnl(&mut self, pnl: f64) -> RecordResult {
        self.accumulate_pnl(pnl);
        let outcome = classify_pnl(pnl, self.config.breakeven_epsilon);
        self.record_inner(outcome, None)
    }

    /// Record a closed trade by realised PnL at `now_unix_secs`, applying
    /// cooldown expiry first. Non-finite PnL is treated as breakeven.
    pub fn record_pnl_at(&mut self, pnl: f64, now_unix_secs: u64) -> RecordResult {
        self.maybe_expire_halt(now_unix_secs);
        self.accumulate_pnl(pnl);
        let outcome = classify_pnl(pnl, self.config.breakeven_epsilon);
        self.record_inner(outcome, Some(now_unix_secs))
    }

    /// Checked variant of [`LossStreakGuard::record_pnl`]: rejects
    /// non-finite PnL without changing any state.
    pub fn record_pnl_checked(&mut self, pnl: f64) -> Result<RecordResult, LossStreakError> {
        if !pnl.is_finite() {
            return Err(LossStreakError::NonFinitePnl);
        }
        Ok(self.record_pnl(pnl))
    }

    /// Time-aware pre-trade check: applies cooldown expiry for
    /// `now_unix_secs`, then reports whether trading may proceed.
    pub fn can_trade_at(&mut self, now_unix_secs: u64) -> bool {
        self.maybe_expire_halt(now_unix_secs);
        self.can_trade()
    }

    /// Seconds remaining in the current halt cooldown at `now_unix_secs`.
    ///
    /// Returns `None` when not halted, when no cooldown is configured, or
    /// when the halt has no recorded start time. Returns `Some(0)` once the
    /// cooldown has elapsed (the halt itself clears on the next
    /// time-aware call).
    pub fn cooldown_remaining_secs(&self, now_unix_secs: u64) -> Option<u64> {
        if !self.halted {
            return None;
        }
        let duration = self.config.halt_duration_secs?;
        let started = self.halted_at_unix_secs?;
        let elapsed = now_unix_secs.saturating_sub(started);
        Some(duration.saturating_sub(elapsed))
    }

    /// Manually clear the streak and any active halt, keeping lifetime
    /// totals. This is the operator override, and the only automatic-rule
    /// escape under [`ResetRule::ManualOnly`] besides cooldown expiry.
    pub fn manual_reset(&mut self) {
        self.current_streak = 0;
        self.halted = false;
        self.halted_at_unix_secs = None;
    }

    /// Reset everything, including lifetime totals and the longest streak,
    /// keeping the configuration. Intended for a fresh session or backtest
    /// run.
    pub fn reset_all(&mut self) {
        *self = Self::new(self.config);
    }

    /// Replay a slice of outcomes into a fresh guard with `config` and
    /// return the resulting guard. Pure and deterministic; an empty slice
    /// yields a fresh, unhalted guard.
    pub fn evaluate_history(config: LossStreakConfig, outcomes: &[TradeOutcome]) -> Self {
        let mut guard = Self::new(config);
        for outcome in outcomes {
            guard.record_outcome(*outcome);
        }
        guard
    }

    fn accumulate_pnl(&mut self, pnl: f64) {
        if pnl.is_finite() {
            let updated = self.total_pnl + pnl;
            if updated.is_finite() {
                self.total_pnl = updated;
            }
        }
    }

    fn maybe_expire_halt(&mut self, now_unix_secs: u64) {
        if !self.halted {
            return;
        }
        let Some(duration) = self.config.halt_duration_secs else {
            return;
        };
        let Some(started) = self.halted_at_unix_secs else {
            return;
        };
        if now_unix_secs.saturating_sub(started) >= duration {
            self.manual_reset();
        }
    }

    fn record_inner(&mut self, outcome: TradeOutcome, now_unix_secs: Option<u64>) -> RecordResult {
        let was_halted = self.halted;
        match outcome {
            TradeOutcome::Win => self.total_wins = self.total_wins.saturating_add(1),
            TradeOutcome::Loss => self.total_losses = self.total_losses.saturating_add(1),
            TradeOutcome::Breakeven => {
                self.total_breakevens = self.total_breakevens.saturating_add(1);
            }
        }
        self.last_outcome = Some(outcome);

        if outcome.is_loss() {
            self.current_streak = self.current_streak.saturating_add(1);
            self.longest_streak = self.longest_streak.max(self.current_streak);
        } else if self.config.reset_rule.resets_on(outcome) {
            self.current_streak = 0;
            self.halted = false;
            self.halted_at_unix_secs = None;
        }

        let mut just_halted = false;
        if !self.halted && self.current_streak >= self.config.max_consecutive_losses {
            self.halted = true;
            self.halted_at_unix_secs = now_unix_secs;
            self.halt_count = self.halt_count.saturating_add(1);
            just_halted = true;
        }

        RecordResult {
            outcome,
            streak_after: self.current_streak,
            halted: self.halted,
            just_halted,
            halt_cleared: was_halted && !self.halted,
            remaining_before_halt: self.remaining_before_halt(),
        }
    }
}

/// Classify a realised PnL against a breakeven epsilon band.
///
/// Non-finite `pnl` classifies as [`TradeOutcome::Breakeven`]; a negative or
/// non-finite `epsilon` is treated as `0.0`.
pub fn classify_pnl(pnl: f64, epsilon: f64) -> TradeOutcome {
    if !pnl.is_finite() {
        return TradeOutcome::Breakeven;
    }
    let band = sanitize_epsilon(epsilon);
    if pnl > band {
        TradeOutcome::Win
    } else if pnl < -band {
        TradeOutcome::Loss
    } else {
        TradeOutcome::Breakeven
    }
}

/// Count losses trailing at the end of `outcomes`, applying `reset_rule`.
///
/// A breakeven only breaks the trailing run under
/// [`ResetRule::OnWinOrBreakeven`]; under [`ResetRule::ManualOnly`] neither
/// wins nor breakevens break it, so the count runs to the start of the
/// slice. An empty slice counts zero.
pub fn trailing_loss_streak(outcomes: &[TradeOutcome], reset_rule: ResetRule) -> u32 {
    let mut streak: u32 = 0;
    for outcome in outcomes.iter().rev() {
        if outcome.is_loss() {
            streak = streak.saturating_add(1);
        } else if reset_rule.resets_on(*outcome) {
            break;
        }
    }
    streak
}

/// Longest run of consecutive losses anywhere in `outcomes`, applying
/// `reset_rule` to decide what breaks a run. An empty slice counts zero.
pub fn longest_loss_streak(outcomes: &[TradeOutcome], reset_rule: ResetRule) -> u32 {
    let mut longest: u32 = 0;
    let mut current: u32 = 0;
    for outcome in outcomes {
        if outcome.is_loss() {
            current = current.saturating_add(1);
            longest = longest.max(current);
        } else if reset_rule.resets_on(*outcome) {
            current = 0;
        }
    }
    longest
}

/// Whether `outcomes` would leave a guard with `config` halted, without
/// constructing one explicitly. Equivalent to replaying the history and
/// checking [`LossStreakGuard::is_halted`].
pub fn would_halt(config: LossStreakConfig, outcomes: &[TradeOutcome]) -> bool {
    LossStreakGuard::evaluate_history(config, outcomes).is_halted()
}

/// Replace an invalid epsilon (negative or non-finite) with `0.0`.
pub fn sanitize_epsilon(epsilon: f64) -> f64 {
    if epsilon.is_finite() && epsilon >= 0.0 {
        epsilon
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(max_losses: u32) -> LossStreakGuard {
        LossStreakGuard::with_max_losses(max_losses)
    }

    #[test]
    fn halts_after_n_consecutive_losses() {
        let mut g = guard(3);
        let first = g.record_outcome(TradeOutcome::Loss);
        assert!(!first.halted);
        assert_eq!(first.streak_after, 1);
        assert_eq!(first.remaining_before_halt, 2);
        assert!(g.can_trade());

        let second = g.record_outcome(TradeOutcome::Loss);
        assert!(!second.halted);
        assert_eq!(second.remaining_before_halt, 1);
        assert_eq!(g.risk(), StreakRisk::Critical);

        let third = g.record_outcome(TradeOutcome::Loss);
        assert!(third.halted);
        assert!(third.just_halted);
        assert_eq!(third.remaining_before_halt, 0);
        assert!(g.is_halted());
        assert!(!g.can_trade());
        assert_eq!(g.halt_count(), 1);
        assert_eq!(g.risk(), StreakRisk::Halted);
    }

    #[test]
    fn win_resets_streak_and_clears_halt_by_default() {
        let mut g = guard(2);
        g.record_outcome(TradeOutcome::Loss);
        let reset = g.record_outcome(TradeOutcome::Win);
        assert_eq!(reset.streak_after, 0);
        assert!(!reset.halted);
        g.record_outcome(TradeOutcome::Loss);
        assert!(!g.is_halted());

        g.record_outcome(TradeOutcome::Loss);
        assert!(g.is_halted());
        let cleared = g.record_outcome(TradeOutcome::Win);
        assert!(cleared.halt_cleared);
        assert!(!cleared.halted);
        assert_eq!(cleared.streak_after, 0);
        assert!(g.can_trade());
        assert_eq!(g.longest_streak(), 2);
    }

    #[test]
    fn breakeven_keeps_streak_unless_rule_says_otherwise() {
        let mut g = guard(2);
        g.record_outcome(TradeOutcome::Loss);
        let be = g.record_outcome(TradeOutcome::Breakeven);
        assert_eq!(be.streak_after, 1);
        assert!(!be.halted);
        g.record_outcome(TradeOutcome::Loss);
        assert!(g.is_halted());

        let config = LossStreakConfig {
            reset_rule: ResetRule::OnWinOrBreakeven,
            ..LossStreakConfig::new(2)
        };
        let mut g2 = LossStreakGuard::new(config);
        g2.record_outcome(TradeOutcome::Loss);
        let be2 = g2.record_outcome(TradeOutcome::Breakeven);
        assert_eq!(be2.streak_after, 0);
        g2.record_outcome(TradeOutcome::Loss);
        assert!(!g2.is_halted());
    }

    #[test]
    fn manual_only_rule_requires_manual_reset() {
        let config = LossStreakConfig {
            reset_rule: ResetRule::ManualOnly,
            ..LossStreakConfig::new(2)
        };
        let mut g = LossStreakGuard::new(config);
        g.record_outcome(TradeOutcome::Loss);
        let win = g.record_outcome(TradeOutcome::Win);
        assert_eq!(win.streak_after, 1);
        g.record_outcome(TradeOutcome::Loss);
        assert!(g.is_halted());
        let win2 = g.record_outcome(TradeOutcome::Win);
        assert!(win2.halted);
        assert!(!win2.halt_cleared);

        g.manual_reset();
        assert!(!g.is_halted());
        assert_eq!(g.current_streak(), 0);
        assert!(g.can_trade());
        // Lifetime totals survive a manual reset.
        let snap = g.snapshot();
        assert_eq!(snap.total_losses, 2);
        assert_eq!(snap.total_wins, 2);
        assert_eq!(snap.halt_count, 1);
    }

    #[test]
    fn cooldown_expiry_clears_halt_and_streak() {
        let config = LossStreakConfig {
            halt_duration_secs: Some(900),
            ..LossStreakConfig::new(2)
        };
        let mut g = LossStreakGuard::new(config);
        g.record_outcome_at(TradeOutcome::Loss, 1_000);
        let halted = g.record_outcome_at(TradeOutcome::Loss, 1_100);
        assert!(halted.just_halted);
        assert_eq!(g.halted_at_unix_secs(), Some(1_100));
        assert_eq!(g.cooldown_remaining_secs(1_400), Some(600));
        assert!(!g.can_trade_at(1_999));
        assert_eq!(g.cooldown_remaining_secs(2_000), Some(0));
        assert!(g.can_trade_at(2_000));
        assert_eq!(g.current_streak(), 0);
        assert_eq!(g.cooldown_remaining_secs(2_000), None);
    }

    #[test]
    fn pnl_classification_uses_epsilon_band() {
        assert_eq!(classify_pnl(10.0, 0.5), TradeOutcome::Win);
        assert_eq!(classify_pnl(-10.0, 0.5), TradeOutcome::Loss);
        assert_eq!(classify_pnl(0.25, 0.5), TradeOutcome::Breakeven);
        assert_eq!(classify_pnl(-0.5, 0.5), TradeOutcome::Breakeven);
        assert_eq!(classify_pnl(0.0, 0.0), TradeOutcome::Breakeven);
        assert_eq!(classify_pnl(f64::NAN, 0.0), TradeOutcome::Breakeven);
        assert_eq!(classify_pnl(f64::INFINITY, 0.0), TradeOutcome::Breakeven);
        assert_eq!(classify_pnl(-1.0, -3.0), TradeOutcome::Loss);

        let config = LossStreakConfig {
            breakeven_epsilon: 1.0,
            ..LossStreakConfig::new(2)
        };
        let mut g = LossStreakGuard::new(config);
        let small = g.record_pnl(-0.5);
        assert_eq!(small.outcome, TradeOutcome::Breakeven);
        assert_eq!(small.streak_after, 0);
        g.record_pnl(-5.0);
        let halted = g.record_pnl(-5.0);
        assert!(halted.halted);
        let snap = g.snapshot();
        assert!((snap.total_pnl - (-10.5)).abs() < 1e-9);
    }

    #[test]
    fn checked_recording_rejects_non_finite_pnl() {
        let mut g = guard(2);
        assert_eq!(
            g.record_pnl_checked(f64::NAN),
            Err(LossStreakError::NonFinitePnl)
        );
        assert_eq!(
            g.record_pnl_checked(f64::NEG_INFINITY),
            Err(LossStreakError::NonFinitePnl)
        );
        assert_eq!(g.snapshot().total_trades(), 0);
        assert!(g.record_pnl_checked(-2.0).is_ok());
        assert_eq!(g.current_streak(), 1);
    }

    #[test]
    fn invalid_config_is_rejected_or_normalized() {
        assert_eq!(
            LossStreakGuard::try_new(LossStreakConfig::new(0)).unwrap_err(),
            LossStreakError::ZeroMaxLosses
        );
        let bad_epsilon = LossStreakConfig {
            breakeven_epsilon: -1.0,
            ..LossStreakConfig::default()
        };
        assert_eq!(
            LossStreakGuard::try_new(bad_epsilon).unwrap_err(),
            LossStreakError::InvalidEpsilon
        );
        let bad_duration = LossStreakConfig {
            halt_duration_secs: Some(0),
            ..LossStreakConfig::default()
        };
        assert_eq!(
            LossStreakGuard::try_new(bad_duration).unwrap_err(),
            LossStreakError::ZeroHaltDuration
        );

        let mut g = LossStreakGuard::new(LossStreakConfig::new(0));
        assert_eq!(g.config().max_consecutive_losses, 1);
        let first = g.record_outcome(TradeOutcome::Loss);
        assert!(first.halted);
    }

    #[test]
    fn history_helpers_handle_empty_and_mixed_slices() {
        use TradeOutcome::{Breakeven, Loss, Win};
        assert_eq!(trailing_loss_streak(&[], ResetRule::OnWin), 0);
        assert_eq!(longest_loss_streak(&[], ResetRule::OnWin), 0);
        assert!(!would_halt(LossStreakConfig::new(3), &[]));

        let history = [Loss, Loss, Win, Loss, Breakeven, Loss];
        assert_eq!(trailing_loss_streak(&history, ResetRule::OnWin), 2);
        assert_eq!(
            trailing_loss_streak(&history, ResetRule::OnWinOrBreakeven),
            1
        );
        assert_eq!(longest_loss_streak(&history, ResetRule::OnWin), 2);
        assert!(would_halt(LossStreakConfig::new(2), &history));
        assert!(!would_halt(LossStreakConfig::new(3), &history));

        let g = LossStreakGuard::evaluate_history(LossStreakConfig::new(2), &history);
        assert!(g.is_halted());
        assert_eq!(g.longest_streak(), 2);
        let snap = g.snapshot();
        assert_eq!(snap.total_trades(), 6);
        assert!((snap.win_rate() - (1.0 / 6.0)).abs() < 1e-9);
    }

    #[test]
    fn extra_losses_while_halted_do_not_retrigger_halt() {
        let mut g = guard(2);
        g.record_outcome(TradeOutcome::Loss);
        g.record_outcome(TradeOutcome::Loss);
        assert_eq!(g.halt_count(), 1);
        let extra = g.record_outcome(TradeOutcome::Loss);
        assert!(extra.halted);
        assert!(!extra.just_halted);
        assert_eq!(extra.streak_after, 3);
        assert_eq!(g.halt_count(), 1);
        assert_eq!(g.longest_streak(), 3);

        g.reset_all();
        assert!(!g.is_halted());
        assert_eq!(g.snapshot().total_trades(), 0);
        assert_eq!(g.longest_streak(), 0);
        assert_eq!(g.risk(), StreakRisk::Normal);
    }
}
