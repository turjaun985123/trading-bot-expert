//! Post-loss cooldown timer logic.
//!
//! A cooldown forces a pause after a run of losses (or one large loss) so a
//! strategy cannot immediately re-enter and compound a drawdown. This module
//! is pure, deterministic logic: the caller supplies the current time as
//! seconds (epoch or monotonic, consistently) and reports trade outcomes.
//! It performs no I/O, reads no clock, and places no orders; it only answers
//! "may trading resume yet, and if not, for how long?".
//!
//! Durations escalate with each additional consecutive loss beyond the
//! trigger threshold and are capped at a configured maximum. A win can reset
//! the loss streak, but it never cancels a cooldown that is already active.

use std::fmt;

/// Configuration for a [`CooldownTimer`].
///
/// All durations are in seconds. Loss magnitudes are in basis points
/// (100 bps = 1%), so `250` means a 2.5% loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CooldownConfig {
    /// Cooldown applied when the trigger first fires. `0` disables cooldowns.
    pub base_cooldown_secs: u64,
    /// Hard cap on any single cooldown. `0` means no cap.
    pub max_cooldown_secs: u64,
    /// Consecutive losses required to trigger a cooldown.
    pub trigger_consecutive_losses: u32,
    /// Growth per extra consecutive loss, in percent: `150` is 1.5x per step,
    /// `100` disables escalation.
    pub escalation_percent: u32,
    /// Single-loss magnitude (bps) that triggers a cooldown immediately,
    /// regardless of streak. `0` disables the large-loss trigger.
    pub large_loss_bps: u32,
    /// Extra multiplier, in percent, applied to a large-loss cooldown.
    pub large_loss_multiplier_percent: u32,
    /// Whether a winning trade resets the consecutive-loss streak to zero.
    pub win_resets_streak: bool,
    /// If the gap since the last loss exceeds this many seconds (and no
    /// cooldown is active), the streak decays to zero before the next loss
    /// is counted. `0` disables decay.
    pub decay_after_secs: u64,
}

impl Default for CooldownConfig {
    fn default() -> Self {
        Self {
            base_cooldown_secs: 900,
            max_cooldown_secs: 86_400,
            trigger_consecutive_losses: 3,
            escalation_percent: 150,
            large_loss_bps: 200,
            large_loss_multiplier_percent: 200,
            win_resets_streak: true,
            decay_after_secs: 3_600,
        }
    }
}

/// Why a cooldown configuration was rejected by [`CooldownConfig::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CooldownConfigError {
    /// `trigger_consecutive_losses` was zero.
    ZeroTrigger,
    /// `max_cooldown_secs` was non-zero but below `base_cooldown_secs`.
    MaxBelowBase,
    /// `escalation_percent` was below 100 (that would shrink durations).
    EscalationBelow100,
    /// `escalation_percent` exceeded the supported maximum of 1000.
    EscalationTooLarge,
    /// `large_loss_multiplier_percent` was below 100.
    LargeLossMultiplierBelow100,
    /// `large_loss_multiplier_percent` exceeded the supported maximum of 1000.
    LargeLossMultiplierTooLarge,
}

impl fmt::Display for CooldownConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::ZeroTrigger => "trigger_consecutive_losses must be at least 1",
            Self::MaxBelowBase => "max_cooldown_secs must be 0 (no cap) or >= base_cooldown_secs",
            Self::EscalationBelow100 => "escalation_percent must be at least 100",
            Self::EscalationTooLarge => "escalation_percent must be at most 1000",
            Self::LargeLossMultiplierBelow100 => {
                "large_loss_multiplier_percent must be at least 100"
            }
            Self::LargeLossMultiplierTooLarge => {
                "large_loss_multiplier_percent must be at most 1000"
            }
        };
        f.write_str(message)
    }
}

impl std::error::Error for CooldownConfigError {}

impl CooldownConfig {
    /// Checks the configuration for values that cannot be honoured as given.
    ///
    /// # Errors
    ///
    /// Returns the first [`CooldownConfigError`] found.
    pub fn validate(&self) -> Result<(), CooldownConfigError> {
        if self.trigger_consecutive_losses == 0 {
            return Err(CooldownConfigError::ZeroTrigger);
        }
        if self.max_cooldown_secs != 0 && self.max_cooldown_secs < self.base_cooldown_secs {
            return Err(CooldownConfigError::MaxBelowBase);
        }
        if self.escalation_percent < 100 {
            return Err(CooldownConfigError::EscalationBelow100);
        }
        if self.escalation_percent > 1_000 {
            return Err(CooldownConfigError::EscalationTooLarge);
        }
        if self.large_loss_multiplier_percent < 100 {
            return Err(CooldownConfigError::LargeLossMultiplierBelow100);
        }
        if self.large_loss_multiplier_percent > 1_000 {
            return Err(CooldownConfigError::LargeLossMultiplierTooLarge);
        }
        Ok(())
    }

    /// Returns a copy clamped into the valid range, for callers that prefer
    /// "always run" over rejecting a configuration.
    pub fn sanitized(&self) -> Self {
        let mut config = *self;
        config.trigger_consecutive_losses = config.trigger_consecutive_losses.max(1);
        config.escalation_percent = config.escalation_percent.clamp(100, 1_000);
        config.large_loss_multiplier_percent =
            config.large_loss_multiplier_percent.clamp(100, 1_000);
        if config.max_cooldown_secs != 0 && config.max_cooldown_secs < config.base_cooldown_secs {
            config.max_cooldown_secs = config.base_cooldown_secs;
        }
        config
    }
}

/// Why trading is currently blocked, or [`CooldownReason::NotCooling`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CooldownReason {
    /// No cooldown is active.
    #[default]
    NotCooling,
    /// The consecutive-loss threshold was reached.
    ConsecutiveLosses,
    /// A single loss met the large-loss threshold.
    LargeLoss,
    /// A cooldown was imposed explicitly via `record_manual_cooldown`.
    Manual,
}

/// The answer to "may trading resume at this time?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CooldownDecision {
    /// Whether a new trade may be opened now.
    pub allowed: bool,
    /// Seconds until the cooldown expires; `0` when allowed.
    pub remaining_secs: u64,
    /// Absolute time (same clock as the caller's `now_secs`) at which the
    /// cooldown expires, if one is active.
    pub cooldown_until_secs: Option<u64>,
    /// Current consecutive-loss streak.
    pub consecutive_losses: u32,
    /// Why trading is blocked, or [`CooldownReason::NotCooling`].
    pub reason: CooldownReason,
}

impl CooldownDecision {
    /// Whether trading is currently blocked by a cooldown.
    pub fn is_blocked(&self) -> bool {
        !self.allowed
    }
}

/// Escalates `base_secs` by `escalation_percent` for each of `steps` extra
/// losses, saturating on overflow and capping at `max_secs` (`0` = no cap).
pub fn escalate_duration_secs(
    base_secs: u64,
    steps: u32,
    escalation_percent: u32,
    max_secs: u64,
) -> u64 {
    let percent = u64::from(escalation_percent.clamp(100, 1_000));
    let mut duration = base_secs;
    // Beyond 64 doublings the value is saturated or capped anyway; bounding
    // the loop keeps absurd streaks from spinning.
    for _ in 0..steps.min(64) {
        if max_secs != 0 && duration >= max_secs {
            return max_secs;
        }
        duration = duration.saturating_mul(percent) / 100;
    }
    if max_secs != 0 && duration > max_secs {
        max_secs
    } else {
        duration
    }
}

/// Computes the cooldown a loss would trigger, without mutating any state.
///
/// Returns `0` when neither the streak threshold nor the large-loss
/// threshold is met, or when cooldowns are disabled (`base_cooldown_secs`
/// is `0`). `consecutive_losses` is the streak *including* this loss and
/// `loss_bps` is this loss's magnitude.
pub fn compute_cooldown_duration_secs(
    config: &CooldownConfig,
    consecutive_losses: u32,
    loss_bps: u32,
) -> u64 {
    let config = config.sanitized();
    if config.base_cooldown_secs == 0 {
        return 0;
    }
    let is_large = config.large_loss_bps != 0 && loss_bps >= config.large_loss_bps;
    if consecutive_losses < config.trigger_consecutive_losses && !is_large {
        return 0;
    }
    let extra_steps = consecutive_losses.saturating_sub(config.trigger_consecutive_losses);
    let mut duration = escalate_duration_secs(
        config.base_cooldown_secs,
        extra_steps,
        config.escalation_percent,
        config.max_cooldown_secs,
    );
    if is_large {
        let percent = u64::from(config.large_loss_multiplier_percent);
        duration = duration.saturating_mul(percent) / 100;
        if config.max_cooldown_secs != 0 && duration > config.max_cooldown_secs {
            duration = config.max_cooldown_secs;
        }
    }
    duration
}

/// Stateful post-loss cooldown timer.
///
/// Feed it outcomes with [`CooldownTimer::record_loss`],
/// [`CooldownTimer::record_win`], or [`CooldownTimer::record_outcome`], and
/// gate new entries on [`CooldownTimer::can_trade`] /
/// [`CooldownTimer::decision`]. All times are caller-supplied seconds; a
/// `now_secs` earlier than a previous event (clock skew) never panics and
/// never shortens an active cooldown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CooldownTimer {
    /// Sanitized configuration in effect.
    pub config: CooldownConfig,
    /// Current consecutive-loss streak.
    pub consecutive_losses: u32,
    /// Total losses recorded.
    pub total_losses: u64,
    /// Total wins recorded.
    pub total_wins: u64,
    /// Absolute expiry of the active cooldown, if any was ever triggered.
    pub cooldown_until_secs: Option<u64>,
    /// When the active cooldown started.
    pub cooldown_started_at_secs: Option<u64>,
    /// Length of the active (or most recent) cooldown.
    pub last_cooldown_duration_secs: u64,
    /// Reason for the active (or most recent) cooldown.
    pub active_reason: CooldownReason,
    /// When the most recent loss was recorded.
    pub last_loss_at_secs: Option<u64>,
    /// When the most recent outcome of any kind was recorded.
    pub last_event_at_secs: Option<u64>,
    /// How many times a cooldown has been triggered.
    pub trigger_count: u64,
    /// Total blocked time imposed, counting extensions only once.
    pub total_cooldown_secs: u64,
}

impl CooldownTimer {
    /// Creates a timer, clamping an invalid configuration into range.
    pub fn new(config: CooldownConfig) -> Self {
        Self {
            config: config.sanitized(),
            consecutive_losses: 0,
            total_losses: 0,
            total_wins: 0,
            cooldown_until_secs: None,
            cooldown_started_at_secs: None,
            last_cooldown_duration_secs: 0,
            active_reason: CooldownReason::NotCooling,
            last_loss_at_secs: None,
            last_event_at_secs: None,
            trigger_count: 0,
            total_cooldown_secs: 0,
        }
    }

    /// Creates a timer, rejecting an invalid configuration.
    ///
    /// # Errors
    ///
    /// Returns the [`CooldownConfigError`] from [`CooldownConfig::validate`].
    pub fn try_new(config: CooldownConfig) -> Result<Self, CooldownConfigError> {
        config.validate()?;
        Ok(Self::new(config))
    }

    /// Records a losing trade of `loss_bps` magnitude at `now_secs` and
    /// returns the resulting decision. Triggers or extends a cooldown when
    /// the streak or large-loss threshold is met; an extension never
    /// shortens an already longer active cooldown.
    pub fn record_loss(&mut self, now_secs: u64, loss_bps: u32) -> CooldownDecision {
        self.apply_decay(now_secs);
        self.consecutive_losses = self.consecutive_losses.saturating_add(1);
        self.total_losses = self.total_losses.saturating_add(1);
        self.last_loss_at_secs = Some(now_secs);
        self.last_event_at_secs = Some(now_secs);

        let duration =
            compute_cooldown_duration_secs(&self.config, self.consecutive_losses, loss_bps);
        if duration > 0 {
            let is_large =
                self.config.large_loss_bps != 0 && loss_bps >= self.config.large_loss_bps;
            let streak_triggered =
                self.consecutive_losses >= self.config.trigger_consecutive_losses;
            let reason = if is_large && !streak_triggered {
                CooldownReason::LargeLoss
            } else {
                CooldownReason::ConsecutiveLosses
            };
            self.impose_cooldown(now_secs, duration, reason);
        }
        self.decision(now_secs)
    }

    /// Records a winning trade at `now_secs`. Resets the streak when
    /// configured, but never cancels an active cooldown.
    pub fn record_win(&mut self, now_secs: u64) -> CooldownDecision {
        self.total_wins = self.total_wins.saturating_add(1);
        self.last_event_at_secs = Some(now_secs);
        if self.config.win_resets_streak {
            self.consecutive_losses = 0;
        }
        self.decision(now_secs)
    }

    /// Records a trade by signed profit/loss in basis points: negative is a
    /// loss of that magnitude, positive is a win, and zero is neutral
    /// (counted as neither and leaves the streak untouched).
    pub fn record_outcome(&mut self, now_secs: u64, pnl_bps: i32) -> CooldownDecision {
        if pnl_bps < 0 {
            self.record_loss(now_secs, pnl_bps.unsigned_abs())
        } else if pnl_bps > 0 {
            self.record_win(now_secs)
        } else {
            self.last_event_at_secs = Some(now_secs);
            self.decision(now_secs)
        }
    }

    /// Imposes a cooldown of `duration_secs` for an external reason (an
    /// operator pause, a data outage, a risk review). A zero duration is a
    /// no-op. Like a loss trigger, it never shortens an active cooldown.
    pub fn record_manual_cooldown(
        &mut self,
        now_secs: u64,
        duration_secs: u64,
    ) -> CooldownDecision {
        self.last_event_at_secs = Some(now_secs);
        if duration_secs > 0 {
            self.impose_cooldown(now_secs, duration_secs, CooldownReason::Manual);
        }
        self.decision(now_secs)
    }

    /// Seconds remaining in the active cooldown at `now_secs`; `0` if none.
    pub fn remaining_secs(&self, now_secs: u64) -> u64 {
        self.cooldown_until_secs
            .map_or(0, |until| until.saturating_sub(now_secs))
    }

    /// Whether a cooldown is active at `now_secs`. The expiry instant
    /// itself is no longer cooling down.
    pub fn is_cooling_down(&self, now_secs: u64) -> bool {
        self.remaining_secs(now_secs) > 0
    }

    /// Whether a new trade may be opened at `now_secs`.
    pub fn can_trade(&self, now_secs: u64) -> bool {
        !self.is_cooling_down(now_secs)
    }

    /// Full decision at `now_secs`, without mutating state.
    pub fn decision(&self, now_secs: u64) -> CooldownDecision {
        let remaining = self.remaining_secs(now_secs);
        if remaining == 0 {
            CooldownDecision {
                allowed: true,
                remaining_secs: 0,
                cooldown_until_secs: None,
                consecutive_losses: self.consecutive_losses,
                reason: CooldownReason::NotCooling,
            }
        } else {
            let reason = if self.active_reason == CooldownReason::NotCooling {
                CooldownReason::Manual
            } else {
                self.active_reason
            };
            CooldownDecision {
                allowed: false,
                remaining_secs: remaining,
                cooldown_until_secs: self.cooldown_until_secs,
                consecutive_losses: self.consecutive_losses,
                reason,
            }
        }
    }

    /// How far through the active cooldown `now_secs` is, as a percentage
    /// (`0..=100`). Returns `100` when no cooldown is active.
    pub fn progress_percent(&self, now_secs: u64) -> u32 {
        if !self.is_cooling_down(now_secs) || self.last_cooldown_duration_secs == 0 {
            return 100;
        }
        let started = self.cooldown_started_at_secs.unwrap_or(now_secs);
        let elapsed = u128::from(now_secs.saturating_sub(started));
        let total = u128::from(self.last_cooldown_duration_secs);
        let percent = elapsed.saturating_mul(100) / total;
        u32::try_from(percent.min(100)).unwrap_or(100)
    }

    /// Duration a loss would trigger if the streak reached
    /// `consecutive_losses` with magnitude `loss_bps`, without recording it.
    pub fn preview_duration_secs(&self, consecutive_losses: u32, loss_bps: u32) -> u64 {
        compute_cooldown_duration_secs(&self.config, consecutive_losses, loss_bps)
    }

    /// Clears an expired cooldown record. Returns `true` if one was cleared.
    /// The loss streak is left untouched; see decay and win handling.
    pub fn clear_expired(&mut self, now_secs: u64) -> bool {
        match self.cooldown_until_secs {
            Some(until) if now_secs >= until => {
                self.cooldown_until_secs = None;
                self.cooldown_started_at_secs = None;
                self.last_cooldown_duration_secs = 0;
                self.active_reason = CooldownReason::NotCooling;
                true
            }
            _ => false,
        }
    }

    /// Resets the streak and any active cooldown, keeping lifetime totals.
    pub fn reset(&mut self) {
        self.consecutive_losses = 0;
        self.cooldown_until_secs = None;
        self.cooldown_started_at_secs = None;
        self.last_cooldown_duration_secs = 0;
        self.active_reason = CooldownReason::NotCooling;
    }

    /// Resets every counter and cooldown, keeping only the configuration.
    pub fn reset_all(&mut self) {
        *self = Self::new(self.config);
    }

    /// Decays a stale streak before a new loss is counted. Public so callers
    /// can also apply decay on a timer tick without recording an outcome.
    pub fn apply_decay(&mut self, now_secs: u64) {
        if self.config.decay_after_secs == 0 || self.is_cooling_down(now_secs) {
            return;
        }
        if let Some(last_loss) = self.last_loss_at_secs {
            let gap = now_secs.saturating_sub(last_loss);
            if now_secs > last_loss && gap > self.config.decay_after_secs {
                self.consecutive_losses = 0;
            }
        }
    }

    /// Starts or extends a cooldown, accounting only for the added time.
    /// Public for symmetry with the other state transitions; prefer
    /// `record_loss` / `record_manual_cooldown` in normal use.
    pub fn impose_cooldown(&mut self, now_secs: u64, duration_secs: u64, reason: CooldownReason) {
        if duration_secs == 0 {
            return;
        }
        self.trigger_count = self.trigger_count.saturating_add(1);
        let new_until = now_secs.saturating_add(duration_secs);
        let was_active = self.is_cooling_down(now_secs);
        let previous_until = self.cooldown_until_secs.unwrap_or(now_secs);
        if new_until <= previous_until && was_active {
            return;
        }
        let blocked_from = if was_active { previous_until } else { now_secs };
        let added = new_until.saturating_sub(blocked_from);
        self.total_cooldown_secs = self.total_cooldown_secs.saturating_add(added);
        if !was_active {
            self.cooldown_started_at_secs = Some(now_secs);
        }
        self.cooldown_until_secs = Some(new_until);
        let started = self.cooldown_started_at_secs.unwrap_or(now_secs);
        self.last_cooldown_duration_secs = new_until.saturating_sub(started);
        self.active_reason = reason;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> CooldownConfig {
        CooldownConfig {
            base_cooldown_secs: 600,
            max_cooldown_secs: 7_200,
            trigger_consecutive_losses: 3,
            escalation_percent: 200,
            large_loss_bps: 300,
            large_loss_multiplier_percent: 200,
            win_resets_streak: true,
            decay_after_secs: 3_600,
        }
    }

    #[test]
    fn triggers_after_threshold_and_expires_exactly() {
        let mut timer = CooldownTimer::new(test_config());
        assert!(timer.record_loss(1_000, 50).allowed);
        assert!(timer.record_loss(1_100, 50).allowed);
        let decision = timer.record_loss(1_200, 50);
        assert!(decision.is_blocked());
        assert_eq!(decision.remaining_secs, 600);
        assert_eq!(decision.cooldown_until_secs, Some(1_800));
        assert_eq!(decision.reason, CooldownReason::ConsecutiveLosses);
        assert!(!timer.can_trade(1_799));
        assert_eq!(timer.remaining_secs(1_500), 300);
        assert!(timer.can_trade(1_800));
        assert_eq!(timer.decision(1_800).reason, CooldownReason::NotCooling);
        assert!(timer.clear_expired(1_800));
        assert!(!timer.clear_expired(1_900));
    }

    #[test]
    fn escalation_doubles_each_extra_loss_and_caps() {
        let config = test_config();
        assert_eq!(compute_cooldown_duration_secs(&config, 2, 50), 0);
        assert_eq!(compute_cooldown_duration_secs(&config, 3, 50), 600);
        assert_eq!(compute_cooldown_duration_secs(&config, 4, 50), 1_200);
        assert_eq!(compute_cooldown_duration_secs(&config, 5, 50), 2_400);
        assert_eq!(compute_cooldown_duration_secs(&config, 20, 50), 7_200);
        assert_eq!(escalate_duration_secs(600, 3, 150, 0), 2_025);
    }

    #[test]
    fn large_loss_triggers_immediately_with_multiplier() {
        let mut timer = CooldownTimer::new(test_config());
        let decision = timer.record_loss(500, 300);
        assert!(decision.is_blocked());
        assert_eq!(decision.reason, CooldownReason::LargeLoss);
        assert_eq!(decision.remaining_secs, 1_200);
        assert_eq!(timer.trigger_count, 1);
        assert_eq!(timer.total_cooldown_secs, 1_200);
    }

    #[test]
    fn win_resets_streak_but_not_active_cooldown() {
        let mut timer = CooldownTimer::new(test_config());
        timer.record_loss(0, 50);
        timer.record_loss(10, 50);
        timer.record_win(20);
        assert_eq!(timer.consecutive_losses, 0);
        assert!(timer.record_loss(30, 50).allowed);
        timer.record_loss(40, 50);
        assert!(timer.record_loss(50, 50).is_blocked());
        let decision = timer.record_win(60);
        assert!(decision.is_blocked());
        assert_eq!(timer.consecutive_losses, 0);
        assert_eq!(timer.total_wins, 2);
    }

    #[test]
    fn streak_decays_after_quiet_gap() {
        let mut timer = CooldownTimer::new(test_config());
        timer.record_loss(0, 50);
        timer.record_loss(10, 50);
        // Gap of more than decay_after_secs since the last loss: the next
        // loss starts a fresh streak instead of triggering a cooldown.
        let decision = timer.record_loss(10 + 3_601, 50);
        assert!(decision.allowed);
        assert_eq!(timer.consecutive_losses, 1);
    }

    #[test]
    fn outcome_signs_and_neutral_trade() {
        let mut timer = CooldownTimer::new(test_config());
        timer.record_outcome(0, -50);
        timer.record_outcome(10, 0);
        assert_eq!(timer.consecutive_losses, 1);
        assert_eq!(timer.total_wins, 0);
        timer.record_outcome(20, 120);
        assert_eq!(timer.consecutive_losses, 0);
        assert_eq!(timer.total_wins, 1);
        let decision = timer.record_outcome(30, -500);
        assert!(decision.is_blocked());
        assert_eq!(decision.reason, CooldownReason::LargeLoss);
    }

    #[test]
    fn manual_cooldown_extends_but_never_shortens() {
        let mut timer = CooldownTimer::new(test_config());
        timer.record_manual_cooldown(1_000, 900);
        assert_eq!(timer.remaining_secs(1_000), 900);
        assert_eq!(timer.progress_percent(1_450), 50);
        // A shorter manual cooldown inside the active one changes nothing.
        timer.record_manual_cooldown(1_100, 60);
        assert_eq!(timer.cooldown_until_secs, Some(1_900));
        assert_eq!(timer.total_cooldown_secs, 900);
        // A longer one extends, counting only the added time.
        timer.record_manual_cooldown(1_100, 1_800);
        assert_eq!(timer.cooldown_until_secs, Some(2_900));
        assert_eq!(timer.total_cooldown_secs, 1_900);
        assert_eq!(timer.decision(1_100).reason, CooldownReason::Manual);
    }

    #[test]
    fn invalid_config_rejected_or_sanitized_and_disabled_base() {
        let mut bad = test_config();
        bad.trigger_consecutive_losses = 0;
        assert_eq!(
            CooldownTimer::try_new(bad).unwrap_err(),
            CooldownConfigError::ZeroTrigger
        );
        let timer = CooldownTimer::new(bad);
        assert_eq!(timer.config.trigger_consecutive_losses, 1);

        let mut disabled = test_config();
        disabled.base_cooldown_secs = 0;
        let mut timer = CooldownTimer::new(disabled);
        assert!(timer.record_loss(0, 10_000).allowed);
        assert_eq!(timer.preview_duration_secs(99, 10_000), 0);
    }

    #[test]
    fn clock_skew_and_overflow_do_not_panic() {
        let mut timer = CooldownTimer::new(test_config());
        timer.record_manual_cooldown(u64::MAX - 10, 1_000);
        assert_eq!(timer.cooldown_until_secs, Some(u64::MAX));
        assert!(timer.is_cooling_down(u64::MAX - 5));
        // A timestamp from before the cooldown started still reports the
        // full remaining time rather than wrapping or panicking.
        assert!(timer.remaining_secs(0) > 0);
        let decision = timer.record_loss(0, 50);
        assert!(decision.is_blocked());
        timer.reset();
        assert!(timer.can_trade(0));
        assert_eq!(timer.progress_percent(0), 100);
    }
}
