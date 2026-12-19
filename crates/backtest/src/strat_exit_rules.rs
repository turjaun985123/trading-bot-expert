//! Exit-rule priority for the Step 5 RSI mean-reversion strategies.
//!
//! A long position (plain RSI or regime-filtered) can be closed by
//! three independent rules, all evaluated on the same closed bar:
//!
//! 1. **Stop-loss** — the close is at or below the fixed stop price
//!    `entry * (1 - stop_loss_bps / 10_000)` (300 bps by default).
//! 2. **RSI exit** — Wilder RSI on the closed bar is at or above the
//!    exit threshold (50 or 60 in the Step 5 grid).
//! 3. **Max-hold** — the position has been held for at least
//!    `max_hold_bars` closed bars (96 bars = 24h of 15m bars), so a
//!    trade that neither recovers nor stops out closes on time.
//!
//! # First-trigger semantics
//!
//! Across bars, the first rule to trigger wins: [`ExitLatch`] records
//! the first decision and reports nothing further until reset for a
//! new position. One position produces at most one exit.
//!
//! Within one bar several rules can trigger together (RSI recovers on
//! the very bar the hold limit expires). The recorded reason then
//! follows a fixed priority: `StopLoss > RsiExit > MaxHold`.
//!
//! * The stop outranks the others because it is the risk limit;
//!   labelling a stop-out as an RSI/time exit would understate how
//!   often the stop fires and corrupt per-reason attribution.
//! * The RSI exit outranks max-hold because it is the strategy's own
//!   signal; max-hold is only a fallback. A signal arriving on the
//!   final permitted bar is credited to the signal.
//!
//! Priority affects *attribution only*, never the fill: whichever rule
//! wins, the exit is decided on the closed bar and fills at the next
//! bar's open with the same fees and slippage. Losing triggers stay
//! visible in [`ExitDecision::triggered`] so co-occurrences can be
//! counted instead of hidden.
//!
//! # Evaluation rules
//!
//! * Closed bars only: the stop tests the close, never the intrabar
//!   low. A wick below the stop that closes back above it holds.
//! * At-or-beyond triggers: close exactly at the stop, RSI exactly at
//!   the threshold, and hold exactly at the limit all fire.
//! * Invalid data disables only its own rule: a non-finite or
//!   non-positive entry/close disables the stop; a missing,
//!   non-finite, or out-of-range (`0..=100`) RSI disables the RSI
//!   exit. Max-hold depends only on the bar count, so it still fires
//!   on bad price data — a gap must not trap a position open forever.
//! * An invalid configuration (see [`ExitConfig::is_valid`]) yields
//!   no decision; validate grid parameters before a run instead of
//!   trading on a broken rule set.
//!
//! This module decides *which* rule closed a trade. It claims nothing
//! about whether any rule helps returns; the out-of-sample
//! walk-forward gate after costs decides that, and a negative result
//! is reported as negative.

/// Basis points in a whole unit: 10_000 bps = 100%.
pub const BASIS_POINTS_PER_WHOLE: f64 = 10_000.0;
/// Stop distance used by the Step 5 RSI strategies: 300 bps (3%).
pub const DEFAULT_STOP_LOSS_BPS: f64 = 300.0;
/// Default RSI exit threshold; the Step 5 grid also tries 60.
pub const DEFAULT_RSI_EXIT_THRESHOLD: f64 = 50.0;
/// Default maximum hold: 96 closed 15m bars (24 hours).
pub const DEFAULT_MAX_HOLD_BARS: usize = 96;

/// Which exit rule closed a position. Declaration order is priority
/// order: on a same-bar tie the earliest variant is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExitReason {
    /// Close at or below the fixed stop price. Highest priority.
    StopLoss,
    /// RSI at or above the exit threshold.
    RsiExit,
    /// Hold limit reached. Lowest priority: a fallback, not a signal.
    MaxHold,
}

impl ExitReason {
    /// All reasons in priority order, highest first.
    pub const ALL: [ExitReason; 3] = [Self::StopLoss, Self::RsiExit, Self::MaxHold];

    /// Priority rank: lower wins a same-bar tie (stop = 0).
    pub fn priority(self) -> u8 {
        match self {
            Self::StopLoss => 0,
            Self::RsiExit => 1,
            Self::MaxHold => 2,
        }
    }

    /// Short stable label for reports, e.g. `"stop_loss"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::StopLoss => "stop_loss",
            Self::RsiExit => "rsi_exit",
            Self::MaxHold => "max_hold",
        }
    }
}

/// Parameters of the three exit rules for one strategy variant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExitConfig {
    /// Exit when closed-bar RSI is at or above this value.
    pub rsi_exit_threshold: f64,
    /// Stop distance below the entry fill price, in basis points.
    pub stop_loss_bps: f64,
    /// Exit once this many closed bars have been held.
    pub max_hold_bars: usize,
}

impl Default for ExitConfig {
    /// Step 5 defaults: RSI exit 50, stop 300 bps, max-hold 96 bars.
    fn default() -> Self {
        Self::new(
            DEFAULT_RSI_EXIT_THRESHOLD,
            DEFAULT_STOP_LOSS_BPS,
            DEFAULT_MAX_HOLD_BARS,
        )
    }
}

impl ExitConfig {
    /// Build a configuration from grid parameters.
    pub fn new(rsi_exit_threshold: f64, stop_loss_bps: f64, max_hold_bars: usize) -> Self {
        Self {
            rsi_exit_threshold,
            stop_loss_bps,
            max_hold_bars,
        }
    }

    /// Whether every parameter is usable: RSI threshold in `(0, 100]`,
    /// stop distance in `(0, 10_000)` bps (0 exits on any close at or
    /// below entry; 10_000 puts the stop at zero, unreachable), and a
    /// hold limit of at least one bar.
    pub fn is_valid(&self) -> bool {
        self.rsi_exit_threshold.is_finite()
            && self.rsi_exit_threshold > 0.0
            && self.rsi_exit_threshold <= 100.0
            && self.stop_loss_bps.is_finite()
            && self.stop_loss_bps > 0.0
            && self.stop_loss_bps < BASIS_POINTS_PER_WHOLE
            && self.max_hold_bars >= 1
    }

    /// Fixed stop price for an entry fill, or `None` if the entry
    /// price or this configuration is invalid.
    pub fn stop_price(&self, entry_price: f64) -> Option<f64> {
        if !self.is_valid() || !is_valid_price(entry_price) {
            return None;
        }
        Some(entry_price * (1.0 - self.stop_loss_bps / BASIS_POINTS_PER_WHOLE))
    }
}

/// Everything the exit rules need to judge one closed bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExitInputs {
    /// Entry fill price the stop is anchored to.
    pub entry_price: f64,
    /// Close of the bar being evaluated.
    pub close: f64,
    /// Wilder RSI on this closed bar, or `None` during warm-up.
    pub rsi: Option<f64>,
    /// Closed bars held including this one; the caller owns the count.
    /// A fill at bar *t*'s open has `bars_held == 1` when bar *t*
    /// closes, so the 96-bar limit fires on the 96th close.
    pub bars_held: usize,
}

/// Which rules triggered on one bar, before priority is applied. Kept
/// on the decision so co-occurrences stay visible.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TriggeredExits {
    /// The close reached the stop price.
    pub stop_loss: bool,
    /// RSI reached the exit threshold.
    pub rsi_exit: bool,
    /// The hold limit was reached.
    pub max_hold: bool,
}

impl TriggeredExits {
    /// Whether at least one rule triggered.
    pub fn any(&self) -> bool {
        self.stop_loss || self.rsi_exit || self.max_hold
    }

    /// How many rules triggered on the same bar (0..=3).
    pub fn count(&self) -> u8 {
        u8::from(self.stop_loss) + u8::from(self.rsi_exit) + u8::from(self.max_hold)
    }

    /// Whether the given reason is among the triggered rules.
    pub fn contains(&self, reason: ExitReason) -> bool {
        match reason {
            ExitReason::StopLoss => self.stop_loss,
            ExitReason::RsiExit => self.rsi_exit,
            ExitReason::MaxHold => self.max_hold,
        }
    }

    /// Winning reason under stop > RSI > max-hold, if any triggered.
    pub fn winner(&self) -> Option<ExitReason> {
        ExitReason::ALL.into_iter().find(|r| self.contains(*r))
    }
}

/// A decided exit: the winning reason plus every rule that triggered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitDecision {
    /// Recorded reason, chosen by priority from `triggered`.
    pub reason: ExitReason,
    /// All rules that triggered on the deciding bar, winner included.
    pub triggered: TriggeredExits,
    /// Closed bars held when the exit was decided.
    pub bars_held: usize,
}

impl ExitDecision {
    /// Whether another rule also triggered, so priority settled it.
    pub fn was_contested(&self) -> bool {
        self.triggered.count() > 1
    }
}

/// Whether a price can anchor or test a stop: finite and positive.
fn is_valid_price(price: f64) -> bool {
    price.is_finite() && price > 0.0
}

/// Test each rule independently against one closed bar. An invalid
/// configuration triggers nothing; otherwise bad price data disables
/// the stop and a missing RSI disables the RSI exit, while max-hold
/// still fires on its bar count alone.
pub fn triggered_exits(config: &ExitConfig, inputs: &ExitInputs) -> TriggeredExits {
    if !config.is_valid() {
        return TriggeredExits::default();
    }
    let stop_loss = match config.stop_price(inputs.entry_price) {
        Some(stop) => is_valid_price(inputs.close) && inputs.close <= stop,
        None => false,
    };
    let rsi_exit = match inputs.rsi {
        Some(rsi) => {
            rsi.is_finite() && (0.0..=100.0).contains(&rsi) && rsi >= config.rsi_exit_threshold
        }
        None => false,
    };
    TriggeredExits {
        stop_loss,
        rsi_exit,
        max_hold: inputs.bars_held >= config.max_hold_bars,
    }
}

/// Decide the exit for one closed bar, or `None` to keep holding.
/// Same-bar ties follow stop-loss, then RSI exit, then max-hold (see
/// module docs). This is a signal on the closed bar; the fill happens
/// at the next bar's open, outside this module.
pub fn evaluate_exit(config: &ExitConfig, inputs: &ExitInputs) -> Option<ExitDecision> {
    let triggered = triggered_exits(config, inputs);
    triggered.winner().map(|reason| ExitDecision {
        reason,
        triggered,
        bars_held: inputs.bars_held,
    })
}

/// First-trigger latch for one open position: feed each closed bar in
/// order; it returns the decision on the first bar any rule triggers
/// and `None` before and after. Reset it when a new position opens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExitLatch {
    decision: Option<ExitDecision>,
    bars_evaluated: usize,
}

impl ExitLatch {
    /// A fresh latch with no decision recorded.
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluate one closed bar, returning the decision only on the
    /// bar the first trigger fires.
    pub fn observe(&mut self, config: &ExitConfig, inputs: &ExitInputs) -> Option<ExitDecision> {
        if self.decision.is_some() {
            return None;
        }
        self.bars_evaluated += 1;
        self.decision = evaluate_exit(config, inputs);
        self.decision
    }

    /// The recorded decision, once any rule has triggered.
    pub fn decision(&self) -> Option<ExitDecision> {
        self.decision
    }

    /// Whether an exit has already been decided for this position.
    pub fn has_triggered(&self) -> bool {
        self.decision.is_some()
    }

    /// Bars evaluated up to and including the deciding bar; bars after
    /// the decision are not counted, the position is closed.
    pub fn bars_evaluated(&self) -> usize {
        self.bars_evaluated
    }

    /// Clear the latch for the next position.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(close: f64, rsi: Option<f64>, bars_held: usize) -> ExitInputs {
        ExitInputs {
            entry_price: 100.0,
            close,
            rsi,
            bars_held,
        }
    }

    #[test]
    fn default_config_matches_step5_rules() {
        let config = ExitConfig::default();
        assert!(config.is_valid());
        assert!((config.rsi_exit_threshold - 50.0).abs() < 1e-9);
        assert!((config.stop_loss_bps - 300.0).abs() < 1e-9);
        assert_eq!(config.max_hold_bars, 96);
        let stop = config.stop_price(100.0).expect("valid stop");
        assert!((stop - 97.0).abs() < 1e-9);
    }

    #[test]
    fn no_rule_triggered_keeps_holding() {
        let config = ExitConfig::default();
        assert_eq!(evaluate_exit(&config, &inputs(99.0, Some(40.0), 10)), None);
        // Just inside every limit: above stop, RSI under 50, bar 95.
        let near = inputs(97.01, Some(49.99), 95);
        assert_eq!(evaluate_exit(&config, &near), None);
        assert_eq!(triggered_exits(&config, &near).winner(), None);
    }

    #[test]
    fn each_rule_triggers_alone_at_its_boundary() {
        let config = ExitConfig::default();
        let stop = evaluate_exit(&config, &inputs(97.0, Some(20.0), 5)).expect("stop");
        assert_eq!(stop.reason, ExitReason::StopLoss);
        assert!(!stop.was_contested());
        let rsi = evaluate_exit(&config, &inputs(101.0, Some(50.0), 5)).expect("rsi");
        assert_eq!(rsi.reason, ExitReason::RsiExit);
        let hold = evaluate_exit(&config, &inputs(101.0, Some(20.0), 96)).expect("hold");
        assert_eq!(hold.reason, ExitReason::MaxHold);
        assert_eq!(hold.bars_held, 96);
    }

    #[test]
    fn stop_wins_a_same_bar_tie_over_rsi_and_max_hold() {
        let config = ExitConfig::default();
        let decision = evaluate_exit(&config, &inputs(96.0, Some(65.0), 120)).expect("exit");
        assert_eq!(decision.reason, ExitReason::StopLoss);
        assert_eq!(decision.triggered.count(), 3);
        assert!(decision.was_contested());
        assert!(decision.triggered.contains(ExitReason::RsiExit));
        assert!(decision.triggered.contains(ExitReason::MaxHold));
    }

    #[test]
    fn rsi_wins_a_same_bar_tie_over_max_hold() {
        let config = ExitConfig::new(60.0, 300.0, 96);
        let decision = evaluate_exit(&config, &inputs(102.0, Some(60.0), 96)).expect("exit");
        assert_eq!(decision.reason, ExitReason::RsiExit);
        assert_eq!(decision.triggered.count(), 2);
        assert!(decision.was_contested());
    }

    #[test]
    fn priority_order_is_stop_then_rsi_then_max_hold() {
        assert!(ExitReason::StopLoss.priority() < ExitReason::RsiExit.priority());
        assert!(ExitReason::RsiExit.priority() < ExitReason::MaxHold.priority());
        assert_eq!(ExitReason::ALL[0], ExitReason::StopLoss);
        assert_eq!(ExitReason::StopLoss.label(), "stop_loss");
        assert_eq!(ExitReason::RsiExit.label(), "rsi_exit");
        assert_eq!(ExitReason::MaxHold.label(), "max_hold");
    }

    #[test]
    fn invalid_data_disables_only_its_own_rule() {
        let config = ExitConfig::default();
        // NaN close and missing RSI: only the time limit can fire.
        let decision = evaluate_exit(&config, &inputs(f64::NAN, None, 96)).expect("hold");
        assert_eq!(decision.reason, ExitReason::MaxHold);
        assert_eq!(decision.triggered.count(), 1);
        // Out-of-range RSI is ignored, not treated as an exit.
        assert_eq!(evaluate_exit(&config, &inputs(101.0, Some(140.0), 5)), None);
        // A bad entry price disables the stop on a deep close.
        let bad_entry = ExitInputs {
            entry_price: 0.0,
            ..inputs(50.0, Some(20.0), 5)
        };
        assert_eq!(evaluate_exit(&config, &bad_entry), None);
    }

    #[test]
    fn invalid_config_produces_no_decision() {
        for config in [
            ExitConfig::new(0.0, 300.0, 96),
            ExitConfig::new(50.0, 0.0, 96),
            ExitConfig::new(50.0, 10_000.0, 96),
            ExitConfig::new(50.0, 300.0, 0),
            ExitConfig::new(f64::NAN, 300.0, 96),
        ] {
            assert!(!config.is_valid());
            assert_eq!(evaluate_exit(&config, &inputs(90.0, Some(90.0), 200)), None);
        }
    }

    #[test]
    fn latch_reports_only_the_first_trigger_across_bars() {
        let config = ExitConfig::default();
        let mut latch = ExitLatch::new();
        assert_eq!(latch.observe(&config, &inputs(99.0, Some(30.0), 1)), None);
        let first = latch
            .observe(&config, &inputs(101.0, Some(55.0), 2))
            .expect("exit");
        assert_eq!(first.reason, ExitReason::RsiExit);
        // A later stop-out is not reported: the position already left.
        assert_eq!(latch.observe(&config, &inputs(90.0, Some(10.0), 3)), None);
        assert!(latch.has_triggered());
        assert_eq!(latch.decision(), Some(first));
        assert_eq!(latch.bars_evaluated(), 2);
        latch.reset();
        assert!(!latch.has_triggered());
        assert_eq!(latch.bars_evaluated(), 0);
        let again = latch
            .observe(&config, &inputs(90.0, Some(10.0), 1))
            .expect("exit");
        assert_eq!(again.reason, ExitReason::StopLoss);
    }
}
