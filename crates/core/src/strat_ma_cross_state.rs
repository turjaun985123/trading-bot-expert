//! Streaming moving-average crossover state machine.
//!
//! The owner-selected first strategy for Step 3 is a fast/slow simple
//! moving-average crossover on BTCUSDT 15-minute candles, with default
//! periods fast = 9 and slow = 21. This module is the pure, streaming
//! state machine for that strategy: feed it one candle at a time and it
//! emits a cross event only when a *closed* candle moves the fast average
//! from one side of the slow average to the other.
//!
//! Rules that keep the signal honest and replayable:
//!
//! * Unclosed (still-forming) candles are ignored entirely; they never
//!   advance the averages, so a repainting intra-candle cross cannot fire.
//! * No event is emitted during warm-up, before `slow_period` closed
//!   candles have been seen, and the first warm reading only establishes
//!   the starting relation instead of emitting a spurious cross.
//! * A bullish cross is `prev_diff <= 0` and `diff > 0`; a bearish cross
//!   is `prev_diff >= 0` and `diff < 0`, where `diff = fast_ma - slow_ma`.
//!   Staying on the same side emits nothing further.
//! * Candle open times must strictly increase. Duplicate or out-of-order
//!   candles, and non-finite, non-positive, or implausibly large closes,
//!   are rejected without mutating state.
//!
//! This is pure logic only: no network, no file I/O, no order placement,
//! and no claim about profitability or accuracy. A cross event is a
//! deterministic function of the closes fed in, nothing more.

use std::collections::VecDeque;

/// Default fast moving-average period (owner gate: 9).
pub const DEFAULT_FAST_PERIOD: usize = 9;

/// Default slow moving-average period (owner gate: 21).
pub const DEFAULT_SLOW_PERIOD: usize = 21;

/// Largest accepted close price.
///
/// A sanity bound, far above any plausible BTCUSDT price, that also keeps
/// window sums comfortably finite in `f64`.
pub const MAX_CLOSE: f64 = 1.0e15;

/// Direction of a moving-average cross.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CrossDirection {
    /// Fast average crossed from at-or-below to above the slow average.
    Bullish,
    /// Fast average crossed from at-or-above to below the slow average.
    Bearish,
}

impl CrossDirection {
    /// Stable lowercase label for logs and reports.
    pub fn as_str(&self) -> &'static str {
        match self {
            CrossDirection::Bullish => "bullish",
            CrossDirection::Bearish => "bearish",
        }
    }

    /// The opposite direction.
    pub fn opposite(&self) -> CrossDirection {
        match self {
            CrossDirection::Bullish => CrossDirection::Bearish,
            CrossDirection::Bearish => CrossDirection::Bullish,
        }
    }
}

/// Where the fast average currently sits relative to the slow average.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Relation {
    /// Not enough closed candles yet to compute both averages.
    Unknown,
    /// Fast average is strictly above the slow average.
    Above,
    /// Fast average is strictly below the slow average.
    Below,
    /// The two averages are exactly equal.
    Equal,
}

impl Relation {
    /// Stable lowercase label for logs and reports.
    pub fn as_str(&self) -> &'static str {
        match self {
            Relation::Unknown => "unknown",
            Relation::Above => "above",
            Relation::Below => "below",
            Relation::Equal => "equal",
        }
    }

    /// Classify a `fast_ma - slow_ma` difference.
    pub fn from_diff(diff: f64) -> Relation {
        if diff > 0.0 {
            Relation::Above
        } else if diff < 0.0 {
            Relation::Below
        } else {
            Relation::Equal
        }
    }
}

/// Why a configuration was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConfigError {
    /// Fast period was zero.
    FastPeriodZero,
    /// Slow period was zero.
    SlowPeriodZero,
    /// Fast period was not strictly smaller than the slow period.
    FastNotBelowSlow {
        /// The offending fast period.
        fast_period: usize,
        /// The offending slow period.
        slow_period: usize,
    },
}

impl ConfigError {
    /// Stable lowercase label for logs and reports.
    pub fn as_str(&self) -> &'static str {
        match self {
            ConfigError::FastPeriodZero => "fast_period_zero",
            ConfigError::SlowPeriodZero => "slow_period_zero",
            ConfigError::FastNotBelowSlow { .. } => "fast_not_below_slow",
        }
    }
}

/// Period configuration for the crossover state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaCrossConfig {
    /// Fast simple moving-average period, in closed candles.
    pub fast_period: usize,
    /// Slow simple moving-average period, in closed candles.
    pub slow_period: usize,
}

impl MaCrossConfig {
    /// The owner-gate default: fast 9, slow 21.
    pub fn new() -> MaCrossConfig {
        MaCrossConfig {
            fast_period: DEFAULT_FAST_PERIOD,
            slow_period: DEFAULT_SLOW_PERIOD,
        }
    }

    /// Build a configuration, validating `1 <= fast < slow`.
    pub fn try_new(fast_period: usize, slow_period: usize) -> Result<MaCrossConfig, ConfigError> {
        let config = MaCrossConfig {
            fast_period,
            slow_period,
        };
        config.validate()?;
        Ok(config)
    }

    /// Check that the periods form a usable fast/slow pair.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.fast_period == 0 {
            return Err(ConfigError::FastPeriodZero);
        }
        if self.slow_period == 0 {
            return Err(ConfigError::SlowPeriodZero);
        }
        if self.fast_period >= self.slow_period {
            return Err(ConfigError::FastNotBelowSlow {
                fast_period: self.fast_period,
                slow_period: self.slow_period,
            });
        }
        Ok(())
    }

    /// Closed candles needed before both averages exist.
    pub fn warmup_candles(&self) -> usize {
        self.slow_period
    }
}

impl Default for MaCrossConfig {
    fn default() -> MaCrossConfig {
        MaCrossConfig::new()
    }
}

/// One candle offered to the state machine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CandleInput {
    /// Candle open time in milliseconds; must strictly increase across
    /// accepted closed candles.
    pub open_time_ms: i64,
    /// Candle close price.
    pub close: f64,
    /// Whether the candle has closed. Unclosed candles are ignored.
    pub is_closed: bool,
}

impl CandleInput {
    /// A closed candle, the only kind that can move the averages.
    pub fn closed(open_time_ms: i64, close: f64) -> CandleInput {
        CandleInput {
            open_time_ms,
            close,
            is_closed: true,
        }
    }

    /// A still-forming candle, which the state machine ignores.
    pub fn unclosed(open_time_ms: i64, close: f64) -> CandleInput {
        CandleInput {
            open_time_ms,
            close,
            is_closed: false,
        }
    }
}

/// A crossover emitted on a closed candle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrossEvent {
    /// Bullish or bearish.
    pub direction: CrossDirection,
    /// Zero-based index of the closed candle that caused the cross,
    /// counting only accepted closed candles.
    pub candle_index: u64,
    /// Open time of the candle that caused the cross, in milliseconds.
    pub open_time_ms: i64,
    /// Close price of the candle that caused the cross.
    pub close: f64,
    /// Fast average after including the crossing candle.
    pub fast_ma: f64,
    /// Slow average after including the crossing candle.
    pub slow_ma: f64,
    /// `fast_ma - slow_ma` after the crossing candle.
    pub diff: f64,
    /// `fast_ma - slow_ma` on the previous warm candle.
    pub prev_diff: f64,
}

/// Why a closed candle was rejected without mutating state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RejectReason {
    /// Close was NaN or infinite.
    NonFiniteClose,
    /// Close was zero or negative.
    NonPositiveClose,
    /// Close exceeded [`MAX_CLOSE`].
    CloseTooLarge,
    /// Open time did not strictly increase past the last accepted candle.
    OutOfOrder {
        /// Open time of the last accepted closed candle.
        last_open_time_ms: i64,
        /// Open time of the rejected candle.
        got_open_time_ms: i64,
    },
}

impl RejectReason {
    /// Stable lowercase label for logs and reports.
    pub fn as_str(&self) -> &'static str {
        match self {
            RejectReason::NonFiniteClose => "non_finite_close",
            RejectReason::NonPositiveClose => "non_positive_close",
            RejectReason::CloseTooLarge => "close_too_large",
            RejectReason::OutOfOrder { .. } => "out_of_order",
        }
    }
}

/// Result of offering one candle to the state machine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MaCrossOutcome {
    /// The candle was still forming and was ignored.
    IgnoredUnclosed,
    /// The closed candle was rejected; state is unchanged.
    Rejected(RejectReason),
    /// The closed candle was accepted but both averages do not exist yet.
    WarmingUp {
        /// Accepted closed candles so far.
        seen_count: u64,
        /// Closed candles needed to become warm.
        needed: usize,
    },
    /// Both averages exist and no cross happened on this candle. This
    /// includes the first warm candle, which only sets the relation.
    NoCross {
        /// Fast average after this candle.
        fast_ma: f64,
        /// Slow average after this candle.
        slow_ma: f64,
        /// `fast_ma - slow_ma` after this candle.
        diff: f64,
        /// Relation after this candle.
        relation: Relation,
    },
    /// A cross happened on this closed candle.
    Cross(CrossEvent),
}

impl MaCrossOutcome {
    /// Whether this outcome carries a cross event.
    pub fn is_cross(&self) -> bool {
        matches!(self, MaCrossOutcome::Cross(_))
    }

    /// The cross event, if this outcome carries one.
    pub fn event(&self) -> Option<CrossEvent> {
        match self {
            MaCrossOutcome::Cross(event) => Some(*event),
            _ => None,
        }
    }
}

/// Point-in-time view of the state machine, for display and logging.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaCrossSnapshot {
    /// Accepted closed candles so far.
    pub seen_count: u64,
    /// Whether both averages currently exist.
    pub is_warm: bool,
    /// Current fast average, once enough candles have been seen.
    pub fast_ma: Option<f64>,
    /// Current slow average, once warm.
    pub slow_ma: Option<f64>,
    /// Current `fast_ma - slow_ma`, once warm.
    pub diff: Option<f64>,
    /// Current relation of fast to slow.
    pub relation: Relation,
    /// Open time of the last accepted closed candle, if any.
    pub last_open_time_ms: Option<i64>,
    /// Total cross events emitted since construction or reset.
    pub crosses_emitted: u64,
}

/// Streaming fast/slow simple moving-average crossover state machine.
///
/// Feed closed candles in strictly increasing open-time order via
/// [`MaCrossState::on_candle`] or [`MaCrossState::on_closed_candle`].
/// Only the last `slow_period` closes are retained, so memory use is
/// bounded by the configuration, not by stream length.
#[derive(Clone, Debug, PartialEq)]
pub struct MaCrossState {
    /// Period configuration in force.
    pub config: MaCrossConfig,
    /// The most recent closes, oldest first, capped at `slow_period`.
    pub closes: VecDeque<f64>,
    /// Accepted closed candles since construction or reset.
    pub seen_count: u64,
    /// Open time of the last accepted closed candle, if any.
    pub last_open_time_ms: Option<i64>,
    /// `fast_ma - slow_ma` on the previous warm candle, if any.
    pub prev_diff: Option<f64>,
    /// Fast average after the last accepted candle, if computable.
    pub last_fast_ma: Option<f64>,
    /// Slow average after the last accepted candle, if warm.
    pub last_slow_ma: Option<f64>,
    /// Current relation of fast to slow.
    pub relation: Relation,
    /// Total cross events emitted since construction or reset.
    pub crosses_emitted: u64,
}

impl MaCrossState {
    /// A state machine with the default fast 9 / slow 21 periods.
    pub fn new() -> MaCrossState {
        MaCrossState::from_config_unchecked(MaCrossConfig::new())
    }

    /// A state machine with a validated configuration.
    pub fn try_new(config: MaCrossConfig) -> Result<MaCrossState, ConfigError> {
        config.validate()?;
        Ok(MaCrossState::from_config_unchecked(config))
    }

    /// A state machine with the given periods, validating `1 <= fast < slow`.
    pub fn with_periods(
        fast_period: usize,
        slow_period: usize,
    ) -> Result<MaCrossState, ConfigError> {
        let config = MaCrossConfig::try_new(fast_period, slow_period)?;
        Ok(MaCrossState::from_config_unchecked(config))
    }

    /// Build from a configuration already known to be valid.
    pub fn from_config_unchecked(config: MaCrossConfig) -> MaCrossState {
        MaCrossState {
            config,
            closes: VecDeque::new(),
            seen_count: 0,
            last_open_time_ms: None,
            prev_diff: None,
            last_fast_ma: None,
            last_slow_ma: None,
            relation: Relation::Unknown,
            crosses_emitted: 0,
        }
    }

    /// Forget all candles and events, keeping the configuration.
    pub fn reset(&mut self) {
        self.closes.clear();
        self.seen_count = 0;
        self.last_open_time_ms = None;
        self.prev_diff = None;
        self.last_fast_ma = None;
        self.last_slow_ma = None;
        self.relation = Relation::Unknown;
        self.crosses_emitted = 0;
    }

    /// Whether no closed candle has been accepted yet.
    pub fn is_empty(&self) -> bool {
        self.seen_count == 0
    }

    /// Accepted closed candles so far.
    pub fn len(&self) -> u64 {
        self.seen_count
    }

    /// Whether both averages currently exist.
    pub fn is_warm(&self) -> bool {
        self.last_slow_ma.is_some()
    }

    /// Closed candles still needed before both averages exist.
    pub fn warmup_remaining(&self) -> usize {
        self.config.slow_period.saturating_sub(self.closes.len())
    }

    /// Current fast average, once `fast_period` closes have been seen.
    pub fn fast_ma(&self) -> Option<f64> {
        self.last_fast_ma
    }

    /// Current slow average, once warm.
    pub fn slow_ma(&self) -> Option<f64> {
        self.last_slow_ma
    }

    /// Current `fast_ma - slow_ma`, once warm.
    pub fn diff(&self) -> Option<f64> {
        match (self.last_fast_ma, self.last_slow_ma) {
            (Some(fast), Some(slow)) => Some(fast - slow),
            _ => None,
        }
    }

    /// Current relation of fast to slow.
    pub fn relation(&self) -> Relation {
        self.relation
    }

    /// Point-in-time view of the state machine.
    pub fn snapshot(&self) -> MaCrossSnapshot {
        MaCrossSnapshot {
            seen_count: self.seen_count,
            is_warm: self.is_warm(),
            fast_ma: self.last_fast_ma,
            slow_ma: self.last_slow_ma,
            diff: self.diff(),
            relation: self.relation,
            last_open_time_ms: self.last_open_time_ms,
            crosses_emitted: self.crosses_emitted,
        }
    }

    /// Offer one candle. Unclosed candles are ignored; closed candles are
    /// validated, folded into the averages, and checked for a cross.
    pub fn on_candle(&mut self, candle: CandleInput) -> MaCrossOutcome {
        if !candle.is_closed {
            return MaCrossOutcome::IgnoredUnclosed;
        }
        self.on_closed_candle(candle.open_time_ms, candle.close)
    }

    /// Offer one closed candle by open time and close price.
    pub fn on_closed_candle(&mut self, open_time_ms: i64, close: f64) -> MaCrossOutcome {
        if let Some(reason) = self.rejection(open_time_ms, close) {
            return MaCrossOutcome::Rejected(reason);
        }

        let candle_index = self.seen_count;
        self.seen_count = self.seen_count.saturating_add(1);
        self.last_open_time_ms = Some(open_time_ms);
        self.closes.push_back(close);
        while self.closes.len() > self.config.slow_period {
            self.closes.pop_front();
        }

        self.last_fast_ma = average_last(&self.closes, self.config.fast_period);
        self.last_slow_ma = average_last(&self.closes, self.config.slow_period);

        let (fast_ma, slow_ma) = match (self.last_fast_ma, self.last_slow_ma) {
            (Some(fast), Some(slow)) => (fast, slow),
            _ => {
                return MaCrossOutcome::WarmingUp {
                    seen_count: self.seen_count,
                    needed: self.config.slow_period,
                };
            }
        };

        let diff = fast_ma - slow_ma;
        let relation = Relation::from_diff(diff);
        let prev_diff = self.prev_diff;
        self.prev_diff = Some(diff);
        self.relation = relation;

        let direction = match prev_diff {
            Some(prev) if prev <= 0.0 && diff > 0.0 => Some(CrossDirection::Bullish),
            Some(prev) if prev >= 0.0 && diff < 0.0 => Some(CrossDirection::Bearish),
            _ => None,
        };

        match (direction, prev_diff) {
            (Some(direction), Some(prev)) => {
                self.crosses_emitted = self.crosses_emitted.saturating_add(1);
                MaCrossOutcome::Cross(CrossEvent {
                    direction,
                    candle_index,
                    open_time_ms,
                    close,
                    fast_ma,
                    slow_ma,
                    diff,
                    prev_diff: prev,
                })
            }
            _ => MaCrossOutcome::NoCross {
                fast_ma,
                slow_ma,
                diff,
                relation,
            },
        }
    }

    /// Feed a slice of closes as consecutive closed candles, returning
    /// every cross event in order.
    ///
    /// Synthetic open times continue strictly after the last accepted
    /// candle, so this is a convenience for replaying fixture closes, not
    /// a substitute for real candle times. Invalid closes are skipped by
    /// the same rejection rules as [`MaCrossState::on_closed_candle`],
    /// except that a rejected close does not consume its synthetic time.
    pub fn feed_closes(&mut self, closes: &[f64]) -> Vec<CrossEvent> {
        let mut events = Vec::new();
        let mut next_time = match self.last_open_time_ms {
            Some(last) => last.saturating_add(1),
            None => 0,
        };
        for close in closes {
            let outcome = self.on_closed_candle(next_time, *close);
            if !matches!(outcome, MaCrossOutcome::Rejected(_)) {
                next_time = next_time.saturating_add(1);
            }
            if let Some(event) = outcome.event() {
                events.push(event);
            }
        }
        events
    }

    /// Why this closed candle would be rejected, if it would be.
    pub fn rejection(&self, open_time_ms: i64, close: f64) -> Option<RejectReason> {
        if !close.is_finite() {
            return Some(RejectReason::NonFiniteClose);
        }
        if close <= 0.0 {
            return Some(RejectReason::NonPositiveClose);
        }
        if close > MAX_CLOSE {
            return Some(RejectReason::CloseTooLarge);
        }
        if let Some(last) = self.last_open_time_ms {
            if open_time_ms <= last {
                return Some(RejectReason::OutOfOrder {
                    last_open_time_ms: last,
                    got_open_time_ms: open_time_ms,
                });
            }
        }
        None
    }
}

impl Default for MaCrossState {
    fn default() -> MaCrossState {
        MaCrossState::new()
    }
}

/// Mean of the last `period` values, or `None` if fewer are available.
pub fn average_last(values: &VecDeque<f64>, period: usize) -> Option<f64> {
    if period == 0 || values.len() < period {
        return None;
    }
    let skip = values.len() - period;
    let sum: f64 = values.iter().skip(skip).sum();
    let mean = sum / period as f64;
    if mean.is_finite() {
        Some(mean)
    } else {
        None
    }
}

/// Replay closes through a fresh default 9/21 state machine and return
/// every cross event, in order.
pub fn replay_default(closes: &[f64]) -> Vec<CrossEvent> {
    let mut state = MaCrossState::new();
    state.feed_closes(closes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1.0e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn default_config_is_fast_9_slow_21() {
        let state = MaCrossState::new();
        assert_eq!(state.config.fast_period, 9);
        assert_eq!(state.config.slow_period, 21);
        assert!(state.is_empty());
        assert!(!state.is_warm());
        assert_eq!(state.warmup_remaining(), 21);
        assert_eq!(state.relation(), Relation::Unknown);
    }

    #[test]
    fn invalid_periods_are_rejected() {
        assert_eq!(
            MaCrossState::with_periods(0, 21).unwrap_err(),
            ConfigError::FastPeriodZero
        );
        assert_eq!(
            MaCrossState::with_periods(9, 0).unwrap_err(),
            ConfigError::SlowPeriodZero
        );
        assert!(matches!(
            MaCrossState::with_periods(21, 21),
            Err(ConfigError::FastNotBelowSlow { .. })
        ));
        assert!(matches!(
            MaCrossState::with_periods(22, 21),
            Err(ConfigError::FastNotBelowSlow { .. })
        ));
    }

    #[test]
    fn warmup_emits_nothing_until_slow_period() {
        let mut state = MaCrossState::new();
        for i in 0..20_i64 {
            let outcome = state.on_closed_candle(i * 900_000, 100.0 + i as f64);
            assert!(matches!(
                outcome,
                MaCrossOutcome::WarmingUp { needed: 21, .. }
            ));
        }
        assert!(!state.is_warm());
        assert!(state.slow_ma().is_none());
        // The 21st candle is the first warm reading: relation is set, but
        // no cross is emitted for merely becoming warm.
        let outcome = state.on_closed_candle(20 * 900_000, 120.0);
        assert!(matches!(outcome, MaCrossOutcome::NoCross { .. }));
        assert!(state.is_warm());
        assert_eq!(state.relation(), Relation::Above);
        assert_eq!(state.crosses_emitted, 0);
    }

    #[test]
    fn bullish_cross_fires_once_on_closed_candle() {
        let mut state = MaCrossState::with_periods(2, 3).unwrap();
        assert!(matches!(
            state.on_closed_candle(0, 10.0),
            MaCrossOutcome::WarmingUp { .. }
        ));
        assert!(matches!(
            state.on_closed_candle(1, 9.0),
            MaCrossOutcome::WarmingUp { .. }
        ));
        // Warm: fast 8.5, slow 9.0, relation Below, no event yet.
        let warm = state.on_closed_candle(2, 8.0);
        assert!(matches!(
            warm,
            MaCrossOutcome::NoCross {
                relation: Relation::Below,
                ..
            }
        ));
        // Jump: fast 14.0, slow 12.333..., diff flips positive.
        let outcome = state.on_closed_candle(3, 20.0);
        let event = outcome.event().expect("bullish cross expected");
        assert_eq!(event.direction, CrossDirection::Bullish);
        assert_eq!(event.candle_index, 3);
        assert_eq!(event.open_time_ms, 3);
        approx(event.fast_ma, 14.0);
        approx(event.slow_ma, 37.0 / 3.0);
        assert!(event.prev_diff < 0.0);
        assert!(event.diff > 0.0);
        // Staying above emits no repeat event.
        let next = state.on_closed_candle(4, 21.0);
        assert!(matches!(
            next,
            MaCrossOutcome::NoCross {
                relation: Relation::Above,
                ..
            }
        ));
        assert_eq!(state.crosses_emitted, 1);
    }

    #[test]
    fn bearish_cross_fires_on_closed_candle() {
        let mut state = MaCrossState::with_periods(2, 3).unwrap();
        state.on_closed_candle(0, 8.0);
        state.on_closed_candle(1, 9.0);
        let warm = state.on_closed_candle(2, 10.0);
        assert!(matches!(
            warm,
            MaCrossOutcome::NoCross {
                relation: Relation::Above,
                ..
            }
        ));
        let outcome = state.on_closed_candle(3, 1.0);
        let event = outcome.event().expect("bearish cross expected");
        assert_eq!(event.direction, CrossDirection::Bearish);
        approx(event.fast_ma, 5.5);
        approx(event.slow_ma, 20.0 / 3.0);
        assert!(event.prev_diff > 0.0);
        assert!(event.diff < 0.0);
    }

    #[test]
    fn unclosed_candles_are_ignored() {
        let mut state = MaCrossState::with_periods(2, 3).unwrap();
        state.on_closed_candle(0, 10.0);
        state.on_closed_candle(1, 9.0);
        state.on_closed_candle(2, 8.0);
        // A forming candle that would cross if it closed must not fire,
        // advance the count, or consume its open time.
        let outcome = state.on_candle(CandleInput::unclosed(3, 20.0));
        assert_eq!(outcome, MaCrossOutcome::IgnoredUnclosed);
        assert_eq!(state.len(), 3);
        assert_eq!(state.relation(), Relation::Below);
        let closed = state.on_candle(CandleInput::closed(3, 20.0));
        assert!(closed.is_cross());
    }

    #[test]
    fn invalid_and_out_of_order_candles_do_not_mutate_state() {
        let mut state = MaCrossState::with_periods(2, 3).unwrap();
        state.on_closed_candle(100, 10.0);
        for bad in [f64::NAN, f64::INFINITY, 0.0, -5.0, MAX_CLOSE * 2.0] {
            let outcome = state.on_closed_candle(101, bad);
            assert!(matches!(outcome, MaCrossOutcome::Rejected(_)));
        }
        assert!(matches!(
            state.on_closed_candle(100, 11.0),
            MaCrossOutcome::Rejected(RejectReason::OutOfOrder { .. })
        ));
        assert!(matches!(
            state.on_closed_candle(99, 11.0),
            MaCrossOutcome::Rejected(RejectReason::OutOfOrder { .. })
        ));
        assert_eq!(state.len(), 1);
        assert_eq!(state.last_open_time_ms, Some(100));
        // The next valid candle is still accepted normally.
        assert!(matches!(
            state.on_closed_candle(101, 11.0),
            MaCrossOutcome::WarmingUp { seen_count: 2, .. }
        ));
    }

    #[test]
    fn flat_market_then_move_crosses_from_equal() {
        let mut state = MaCrossState::with_periods(2, 3).unwrap();
        state.on_closed_candle(0, 10.0);
        state.on_closed_candle(1, 10.0);
        let warm = state.on_closed_candle(2, 10.0);
        assert!(matches!(
            warm,
            MaCrossOutcome::NoCross {
                relation: Relation::Equal,
                ..
            }
        ));
        let outcome = state.on_closed_candle(3, 13.0);
        let event = outcome.event().expect("cross from equal expected");
        assert_eq!(event.direction, CrossDirection::Bullish);
        approx(event.prev_diff, 0.0);
    }

    #[test]
    fn feed_closes_replays_events_and_reset_clears_state() {
        let mut state = MaCrossState::with_periods(2, 3).unwrap();
        let events = state.feed_closes(&[10.0, 9.0, 8.0, 20.0, 21.0, 1.0, 1.0]);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].direction, CrossDirection::Bullish);
        assert_eq!(events[1].direction, CrossDirection::Bearish);
        assert_eq!(state.snapshot().crosses_emitted, 2);
        // Window is capped at the slow period.
        assert_eq!(state.closes.len(), 3);

        state.reset();
        assert!(state.is_empty());
        assert_eq!(state.relation(), Relation::Unknown);
        assert!(state.fast_ma().is_none());
        assert_eq!(state.warmup_remaining(), 3);
    }

    #[test]
    fn replay_default_needs_more_than_21_closes_to_cross() {
        // Twenty-one falling closes, then a sharp rise: exactly one
        // bullish cross, after warm-up.
        let mut closes: Vec<f64> = (0..21).map(|i| 121.0 - i as f64).collect();
        assert!(replay_default(&closes).is_empty());
        closes.push(200.0);
        let events = replay_default(&closes);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].direction, CrossDirection::Bullish);
        assert_eq!(events[0].candle_index, 21);
    }
}
