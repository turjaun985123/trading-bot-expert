//! RSI mean-reversion signal.
//!
//! The Relative Strength Index (RSI) measures recent momentum on a
//! 0..=100 scale. A mean-reversion reading treats very low RSI values
//! as oversold (price may revert upward) and very high values as
//! overbought (price may revert downward). This module turns that
//! reading into a deterministic signal; it makes no claim that any
//! signal is profitable or accurate.
//!
//! Two entry styles are supported:
//!
//! * Level trigger (default): RSI at or below the oversold threshold
//!   is a long entry, RSI at or above the overbought threshold is a
//!   short entry.
//! * Cross-back trigger (`require_cross_back`): entry only when RSI
//!   crosses back out of the extreme zone, which waits for the first
//!   sign of reversion instead of catching a still-falling market.
//!
//! A small stateful wrapper additionally tracks an open position and
//! emits an exit once RSI returns to a configurable exit level
//! (the midline, 50, by default).
//!
//! The module is market-agnostic, uses only `std`, performs no
//! network access, and never panics on empty, short, or non-finite
//! input: such input yields a `Hold` signal instead.

use std::fmt;

/// Default RSI look-back period (Wilder's original choice).
pub const DEFAULT_PERIOD: usize = 14;
/// Default oversold threshold.
pub const DEFAULT_OVERSOLD: f64 = 30.0;
/// Default overbought threshold.
pub const DEFAULT_OVERBOUGHT: f64 = 70.0;
/// Default exit level: the RSI midline.
pub const DEFAULT_EXIT_LEVEL: f64 = 50.0;

/// Why a configuration was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RsiReversionError {
    /// Period must be at least 2 for a meaningful average.
    PeriodTooSmall,
    /// Oversold threshold must be finite and inside (0, 50).
    InvalidOversold,
    /// Overbought threshold must be finite and inside (50, 100).
    InvalidOverbought,
    /// Exit level must be finite and between the two thresholds.
    InvalidExitLevel,
}

impl fmt::Display for RsiReversionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::PeriodTooSmall => "RSI period must be at least 2",
            Self::InvalidOversold => "oversold threshold must be inside (0, 50)",
            Self::InvalidOverbought => "overbought threshold must be inside (50, 100)",
            Self::InvalidExitLevel => "exit level must lie between the thresholds",
        };
        f.write_str(message)
    }
}

impl std::error::Error for RsiReversionError {}

/// Configuration for the RSI mean-reversion signal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RsiReversionConfig {
    /// RSI look-back period, in bars. Must be at least 2.
    pub period: usize,
    /// RSI at or below this level counts as oversold, inside (0, 50).
    pub oversold: f64,
    /// RSI at or above this level counts as overbought, inside (50, 100).
    pub overbought: f64,
    /// RSI level at which an open position is exited, between the
    /// oversold and overbought thresholds.
    pub exit_level: f64,
    /// When true, entries require RSI to cross back out of the
    /// extreme zone rather than merely being inside it.
    pub require_cross_back: bool,
}

impl Default for RsiReversionConfig {
    fn default() -> Self {
        Self {
            period: DEFAULT_PERIOD,
            oversold: DEFAULT_OVERSOLD,
            overbought: DEFAULT_OVERBOUGHT,
            exit_level: DEFAULT_EXIT_LEVEL,
            require_cross_back: false,
        }
    }
}

impl RsiReversionConfig {
    /// Builds a configuration with the default exit level (50) and
    /// level-triggered entries, validating every field.
    pub fn new(period: usize, oversold: f64, overbought: f64) -> Result<Self, RsiReversionError> {
        let config = Self {
            period,
            oversold,
            overbought,
            exit_level: DEFAULT_EXIT_LEVEL,
            require_cross_back: false,
        };
        config.validate()?;
        Ok(config)
    }

    /// Returns a copy with a different exit level, after validation.
    pub fn with_exit_level(self, exit_level: f64) -> Result<Self, RsiReversionError> {
        let config = Self { exit_level, ..self };
        config.validate()?;
        Ok(config)
    }

    /// Returns a copy with cross-back entry behaviour set as given.
    #[must_use]
    pub fn with_require_cross_back(self, require_cross_back: bool) -> Self {
        Self {
            require_cross_back,
            ..self
        }
    }

    /// Checks every field. Fields are public, so callers that mutate
    /// a configuration directly should re-validate before use; the
    /// evaluation functions also validate defensively.
    pub fn validate(&self) -> Result<(), RsiReversionError> {
        if self.period < 2 {
            return Err(RsiReversionError::PeriodTooSmall);
        }
        if !self.oversold.is_finite() || self.oversold <= 0.0 || self.oversold >= 50.0 {
            return Err(RsiReversionError::InvalidOversold);
        }
        if !self.overbought.is_finite() || self.overbought <= 50.0 || self.overbought >= 100.0 {
            return Err(RsiReversionError::InvalidOverbought);
        }
        if !self.exit_level.is_finite()
            || self.exit_level <= self.oversold
            || self.exit_level >= self.overbought
        {
            return Err(RsiReversionError::InvalidExitLevel);
        }
        Ok(())
    }
}

/// The action suggested by one evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RsiSignal {
    /// Enter a long position (oversold reversion).
    LongEntry,
    /// Enter a short position (overbought reversion).
    ShortEntry,
    /// Close the currently open position.
    Exit,
    /// Do nothing.
    #[default]
    Hold,
}

/// Why a signal was produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RsiSignalReason {
    /// RSI is at or below the oversold threshold.
    Oversold,
    /// RSI is at or above the overbought threshold.
    Overbought,
    /// RSI crossed back above the oversold threshold.
    CrossedUpFromOversold,
    /// RSI crossed back below the overbought threshold.
    CrossedDownFromOverbought,
    /// RSI is inside the neutral zone.
    Neutral,
    /// RSI is still extreme and cross-back mode is waiting.
    AwaitingCrossBack,
    /// A position is open and the exit level has not been reached.
    PositionOpen,
    /// RSI returned to the exit level.
    ExitLevelReached,
    /// Not enough bars to compute RSI yet.
    InsufficientData,
    /// Input contained non-finite or out-of-range values.
    InvalidInput,
    /// The configuration failed validation.
    InvalidConfig,
}

/// One evaluation result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RsiSignalReport {
    /// The suggested action.
    pub signal: RsiSignal,
    /// Current RSI, when it could be computed.
    pub rsi: Option<f64>,
    /// Previous bar's RSI, when available.
    pub previous_rsi: Option<f64>,
    /// Signal strength in 0.0..=1.0; 0.0 for `Hold`. For level
    /// entries it grows the deeper RSI sits in the extreme zone.
    pub strength: f64,
    /// Why this signal was produced.
    pub reason: RsiSignalReason,
}

impl RsiSignalReport {
    /// A `Hold` report carrying the given reason and no RSI values.
    #[must_use]
    pub fn hold(reason: RsiSignalReason) -> Self {
        Self {
            signal: RsiSignal::Hold,
            rsi: None,
            previous_rsi: None,
            strength: 0.0,
            reason,
        }
    }
}

/// Position tracked by [`RsiReversionStrategy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RsiPosition {
    /// No open position.
    #[default]
    Flat,
    /// Long position open.
    Long,
    /// Short position open.
    Short,
}

/// Converts Wilder's average gain/loss into an RSI value in 0..=100.
///
/// A flat market (both averages zero) reads as the neutral 50; gains
/// with no losses read as 100 and losses with no gains as 0.
/// Non-finite or negative averages read as the neutral 50 rather
/// than propagating `NaN`.
#[must_use]
pub fn rsi_from_averages(avg_gain: f64, avg_loss: f64) -> f64 {
    if !avg_gain.is_finite() || !avg_loss.is_finite() || avg_gain < 0.0 || avg_loss < 0.0 {
        return 50.0;
    }
    if avg_loss <= 0.0 {
        if avg_gain <= 0.0 {
            return 50.0;
        }
        return 100.0;
    }
    if avg_gain <= 0.0 {
        return 0.0;
    }
    let relative_strength = avg_gain / avg_loss;
    100.0 - 100.0 / (1.0 + relative_strength)
}

/// Computes the Wilder RSI series for `closes`.
///
/// The returned vector has one entry per close. Entries before index
/// `period` are `None` because RSI needs `period` price changes;
/// later entries use Wilder's smoothing
/// (`avg = (avg * (period - 1) + current) / period`).
///
/// A zero period, too few closes, or any non-finite close yields an
/// all-`None` series of the same length instead of panicking.
#[must_use]
pub fn compute_rsi_series(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut series = vec![None; closes.len()];
    if period == 0 || closes.len() <= period {
        return series;
    }
    if closes.iter().any(|close| !close.is_finite()) {
        return series;
    }

    let period_f = period as f64;
    let mut avg_gain = 0.0;
    let mut avg_loss = 0.0;
    for pair in closes.windows(2).take(period) {
        let change = pair[1] - pair[0];
        if change > 0.0 {
            avg_gain += change;
        } else {
            avg_loss -= change;
        }
    }
    avg_gain /= period_f;
    avg_loss /= period_f;
    series[period] = Some(rsi_from_averages(avg_gain, avg_loss));

    for (index, pair) in closes.windows(2).enumerate().skip(period) {
        let change = pair[1] - pair[0];
        let gain = if change > 0.0 { change } else { 0.0 };
        let loss = if change < 0.0 { -change } else { 0.0 };
        avg_gain = (avg_gain * (period_f - 1.0) + gain) / period_f;
        avg_loss = (avg_loss * (period_f - 1.0) + loss) / period_f;
        series[index + 1] = Some(rsi_from_averages(avg_gain, avg_loss));
    }
    series
}

/// Returns the most recent RSI for `closes`, or `None` when there is
/// not enough valid data.
#[must_use]
pub fn latest_rsi(closes: &[f64], period: usize) -> Option<f64> {
    compute_rsi_series(closes, period)
        .into_iter()
        .last()
        .flatten()
}

/// Clamps a raw strength score into 0.0..=1.0, mapping non-finite
/// values to 0.0.
#[must_use]
pub fn clamp_strength(raw: f64) -> f64 {
    if raw.is_finite() {
        raw.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Returns true when `value` is a usable RSI reading.
#[must_use]
pub fn is_valid_rsi(value: f64) -> bool {
    value.is_finite() && (0.0..=100.0).contains(&value)
}

/// Evaluates the entry signal for one RSI reading.
///
/// `previous_rsi` is only consulted in cross-back mode. A missing
/// current reading yields `Hold`/`InsufficientData`; an out-of-range
/// reading yields `Hold`/`InvalidInput`; an invalid configuration
/// yields `Hold`/`InvalidConfig`. Exits are the stateful wrapper's
/// job, so this function never returns [`RsiSignal::Exit`].
#[must_use]
pub fn evaluate_rsi(
    previous_rsi: Option<f64>,
    current_rsi: Option<f64>,
    config: &RsiReversionConfig,
) -> RsiSignalReport {
    if config.validate().is_err() {
        return RsiSignalReport::hold(RsiSignalReason::InvalidConfig);
    }
    let current = match current_rsi {
        None => return RsiSignalReport::hold(RsiSignalReason::InsufficientData),
        Some(value) if is_valid_rsi(value) => value,
        Some(_) => return RsiSignalReport::hold(RsiSignalReason::InvalidInput),
    };
    let previous = previous_rsi.filter(|value| is_valid_rsi(*value));

    let mut report = RsiSignalReport {
        signal: RsiSignal::Hold,
        rsi: Some(current),
        previous_rsi: previous,
        strength: 0.0,
        reason: RsiSignalReason::Neutral,
    };

    if config.require_cross_back {
        match previous {
            Some(prev) if prev <= config.oversold && current > config.oversold => {
                report.signal = RsiSignal::LongEntry;
                report.reason = RsiSignalReason::CrossedUpFromOversold;
                report.strength = clamp_strength(
                    (current - config.oversold) / (config.exit_level - config.oversold),
                );
            }
            Some(prev) if prev >= config.overbought && current < config.overbought => {
                report.signal = RsiSignal::ShortEntry;
                report.reason = RsiSignalReason::CrossedDownFromOverbought;
                report.strength = clamp_strength(
                    (config.overbought - current) / (config.overbought - config.exit_level),
                );
            }
            _ if current <= config.oversold || current >= config.overbought => {
                report.reason = RsiSignalReason::AwaitingCrossBack;
            }
            _ => {}
        }
        return report;
    }

    if current <= config.oversold {
        report.signal = RsiSignal::LongEntry;
        report.reason = RsiSignalReason::Oversold;
        report.strength = clamp_strength((config.oversold - current) / config.oversold);
    } else if current >= config.overbought {
        report.signal = RsiSignal::ShortEntry;
        report.reason = RsiSignalReason::Overbought;
        report.strength =
            clamp_strength((current - config.overbought) / (100.0 - config.overbought));
    }
    report
}

/// Evaluates the entry signal from a close-price history.
///
/// Uses the last two RSI values of the series so cross-back mode
/// works. Short or non-finite histories yield `Hold`.
#[must_use]
pub fn evaluate_closes(closes: &[f64], config: &RsiReversionConfig) -> RsiSignalReport {
    if config.validate().is_err() {
        return RsiSignalReport::hold(RsiSignalReason::InvalidConfig);
    }
    let series = compute_rsi_series(closes, config.period);
    let current = series.last().copied().flatten();
    let previous = series
        .len()
        .checked_sub(2)
        .and_then(|index| series.get(index).copied().flatten());
    evaluate_rsi(previous, current, config)
}

/// Stateful mean-reversion strategy: entry signals plus exits.
///
/// Feed it one RSI reading per bar with [`Self::on_rsi`], or the
/// full close history per bar with [`Self::on_closes`]. While a
/// position is open it holds until RSI reaches the exit level, then
/// emits [`RsiSignal::Exit`] and returns to flat. It never flips
/// directly from long to short or vice versa.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RsiReversionStrategy {
    /// Signal configuration.
    pub config: RsiReversionConfig,
    /// Currently tracked position.
    pub position: RsiPosition,
    /// RSI seen on the previous bar, when any.
    pub previous_rsi: Option<f64>,
    /// Number of bars processed so far.
    pub bars_seen: usize,
}

impl Default for RsiReversionStrategy {
    fn default() -> Self {
        Self::new(RsiReversionConfig::default())
    }
}

impl RsiReversionStrategy {
    /// Creates a flat strategy with the given configuration.
    #[must_use]
    pub fn new(config: RsiReversionConfig) -> Self {
        Self {
            config,
            position: RsiPosition::Flat,
            previous_rsi: None,
            bars_seen: 0,
        }
    }

    /// Clears the tracked position and bar history, keeping the
    /// configuration.
    pub fn reset(&mut self) {
        self.position = RsiPosition::Flat;
        self.previous_rsi = None;
        self.bars_seen = 0;
    }

    /// Processes one bar's RSI reading.
    pub fn on_rsi(&mut self, current_rsi: f64) -> RsiSignalReport {
        let previous = self.previous_rsi;
        self.on_rsi_with_previous(previous, current_rsi)
    }

    /// Processes one bar's RSI reading with an explicit previous
    /// reading, for callers that recompute RSI from full history.
    pub fn on_rsi_with_previous(
        &mut self,
        previous_rsi: Option<f64>,
        current_rsi: f64,
    ) -> RsiSignalReport {
        if self.config.validate().is_err() {
            return RsiSignalReport::hold(RsiSignalReason::InvalidConfig);
        }
        if !is_valid_rsi(current_rsi) {
            return RsiSignalReport::hold(RsiSignalReason::InvalidInput);
        }
        let previous = previous_rsi.filter(|value| is_valid_rsi(*value));

        let report = match self.position {
            RsiPosition::Long if current_rsi >= self.config.exit_level => {
                self.position = RsiPosition::Flat;
                RsiSignalReport {
                    signal: RsiSignal::Exit,
                    rsi: Some(current_rsi),
                    previous_rsi: previous,
                    strength: clamp_strength(
                        (current_rsi - self.config.exit_level) / (100.0 - self.config.exit_level),
                    ),
                    reason: RsiSignalReason::ExitLevelReached,
                }
            }
            RsiPosition::Short if current_rsi <= self.config.exit_level => {
                self.position = RsiPosition::Flat;
                RsiSignalReport {
                    signal: RsiSignal::Exit,
                    rsi: Some(current_rsi),
                    previous_rsi: previous,
                    strength: clamp_strength(
                        (self.config.exit_level - current_rsi) / self.config.exit_level,
                    ),
                    reason: RsiSignalReason::ExitLevelReached,
                }
            }
            RsiPosition::Flat => {
                let entry = evaluate_rsi(previous, Some(current_rsi), &self.config);
                match entry.signal {
                    RsiSignal::LongEntry => self.position = RsiPosition::Long,
                    RsiSignal::ShortEntry => self.position = RsiPosition::Short,
                    RsiSignal::Exit | RsiSignal::Hold => {}
                }
                entry
            }
            RsiPosition::Long | RsiPosition::Short => RsiSignalReport {
                signal: RsiSignal::Hold,
                rsi: Some(current_rsi),
                previous_rsi: previous,
                strength: 0.0,
                reason: RsiSignalReason::PositionOpen,
            },
        };

        self.previous_rsi = Some(current_rsi);
        self.bars_seen = self.bars_seen.saturating_add(1);
        report
    }

    /// Processes one bar given the full close history up to and
    /// including that bar. Insufficient or non-finite history yields
    /// `Hold` and leaves the tracked state untouched.
    pub fn on_closes(&mut self, closes: &[f64]) -> RsiSignalReport {
        if self.config.validate().is_err() {
            return RsiSignalReport::hold(RsiSignalReason::InvalidConfig);
        }
        let series = compute_rsi_series(closes, self.config.period);
        let current = series.last().copied().flatten();
        let previous = series
            .len()
            .checked_sub(2)
            .and_then(|index| series.get(index).copied().flatten());
        match current {
            Some(value) => self.on_rsi_with_previous(previous, value),
            None => RsiSignalReport::hold(RsiSignalReason::InsufficientData),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    fn falling_closes() -> Vec<f64> {
        (0..30).map(|i| 100.0 - f64::from(i)).collect()
    }

    fn rising_closes() -> Vec<f64> {
        (0..30).map(|i| 100.0 + f64::from(i)).collect()
    }

    #[test]
    fn rsi_series_matches_hand_computed_wilder_values() {
        // Changes: +1, -1, +1 with period 2.
        // First averages: gain 0.5, loss 0.5 -> RSI 50.
        // Smoothed: gain 0.75, loss 0.25 -> RS 3 -> RSI 75.
        let series = compute_rsi_series(&[10.0, 11.0, 10.0, 11.0], 2);
        assert_eq!(series.len(), 4);
        assert_eq!(series[0], None);
        assert_eq!(series[1], None);
        assert_close(series[2].expect("rsi at index 2"), 50.0);
        assert_close(series[3].expect("rsi at index 3"), 75.0);
    }

    #[test]
    fn oversold_market_gives_long_entry() {
        let config = RsiReversionConfig::default();
        let report = evaluate_closes(&falling_closes(), &config);
        assert_eq!(report.signal, RsiSignal::LongEntry);
        assert_eq!(report.reason, RsiSignalReason::Oversold);
        assert_close(report.rsi.expect("rsi"), 0.0);
        assert_close(report.strength, 1.0);
    }

    #[test]
    fn overbought_market_gives_short_entry() {
        let config = RsiReversionConfig::default();
        let report = evaluate_closes(&rising_closes(), &config);
        assert_eq!(report.signal, RsiSignal::ShortEntry);
        assert_eq!(report.reason, RsiSignalReason::Overbought);
        assert_close(report.rsi.expect("rsi"), 100.0);
        assert_close(report.strength, 1.0);
    }

    #[test]
    fn flat_market_holds_at_midline() {
        let config = RsiReversionConfig::default();
        let closes = vec![50.0; 30];
        let report = evaluate_closes(&closes, &config);
        assert_eq!(report.signal, RsiSignal::Hold);
        assert_eq!(report.reason, RsiSignalReason::Neutral);
        assert_close(report.rsi.expect("rsi"), 50.0);
        assert_close(report.strength, 0.0);
    }

    #[test]
    fn empty_short_and_non_finite_inputs_hold_without_panicking() {
        let config = RsiReversionConfig::default();
        for closes in [&[][..], &[1.0, 2.0][..], &[f64::NAN; 30][..]] {
            let report = evaluate_closes(closes, &config);
            assert_eq!(report.signal, RsiSignal::Hold);
            assert_eq!(report.reason, RsiSignalReason::InsufficientData);
            assert_eq!(report.rsi, None);
        }
        assert_eq!(latest_rsi(&[], 14), None);
        assert_eq!(compute_rsi_series(&[1.0, 2.0], 0), vec![None, None]);
        let bad = evaluate_rsi(None, Some(f64::NAN), &config);
        assert_eq!(bad.reason, RsiSignalReason::InvalidInput);
    }

    #[test]
    fn cross_back_mode_waits_for_the_cross() {
        let config = RsiReversionConfig::default().with_require_cross_back(true);

        let still_falling = evaluate_rsi(Some(20.0), Some(25.0), &config);
        assert_eq!(still_falling.signal, RsiSignal::Hold);
        assert_eq!(still_falling.reason, RsiSignalReason::AwaitingCrossBack);

        let crossed_up = evaluate_rsi(Some(25.0), Some(35.0), &config);
        assert_eq!(crossed_up.signal, RsiSignal::LongEntry);
        assert_eq!(crossed_up.reason, RsiSignalReason::CrossedUpFromOversold);
        assert!(crossed_up.strength > 0.0 && crossed_up.strength <= 1.0);

        let crossed_down = evaluate_rsi(Some(75.0), Some(65.0), &config);
        assert_eq!(crossed_down.signal, RsiSignal::ShortEntry);
        assert_eq!(
            crossed_down.reason,
            RsiSignalReason::CrossedDownFromOverbought
        );
    }

    #[test]
    fn strategy_enters_holds_then_exits_at_midline() {
        let mut strategy = RsiReversionStrategy::default();

        let entry = strategy.on_rsi(20.0);
        assert_eq!(entry.signal, RsiSignal::LongEntry);
        assert_eq!(strategy.position, RsiPosition::Long);

        let hold = strategy.on_rsi(40.0);
        assert_eq!(hold.signal, RsiSignal::Hold);
        assert_eq!(hold.reason, RsiSignalReason::PositionOpen);
        assert_eq!(strategy.position, RsiPosition::Long);

        let exit = strategy.on_rsi(55.0);
        assert_eq!(exit.signal, RsiSignal::Exit);
        assert_eq!(exit.reason, RsiSignalReason::ExitLevelReached);
        assert_eq!(strategy.position, RsiPosition::Flat);
        assert_eq!(strategy.bars_seen, 3);

        let short_entry = strategy.on_rsi(80.0);
        assert_eq!(short_entry.signal, RsiSignal::ShortEntry);
        let short_exit = strategy.on_rsi(45.0);
        assert_eq!(short_exit.signal, RsiSignal::Exit);
        assert_eq!(strategy.position, RsiPosition::Flat);
    }

    #[test]
    fn strategy_on_closes_tracks_position() {
        let mut strategy = RsiReversionStrategy::default();
        let report = strategy.on_closes(&falling_closes());
        assert_eq!(report.signal, RsiSignal::LongEntry);
        assert_eq!(strategy.position, RsiPosition::Long);

        strategy.reset();
        assert_eq!(strategy.position, RsiPosition::Flat);
        assert_eq!(strategy.bars_seen, 0);
        let short = strategy.on_closes(&rising_closes());
        assert_eq!(short.signal, RsiSignal::ShortEntry);
    }

    #[test]
    fn invalid_configurations_are_rejected() {
        assert_eq!(
            RsiReversionConfig::new(1, 30.0, 70.0),
            Err(RsiReversionError::PeriodTooSmall)
        );
        assert_eq!(
            RsiReversionConfig::new(14, 50.0, 70.0),
            Err(RsiReversionError::InvalidOversold)
        );
        assert_eq!(
            RsiReversionConfig::new(14, 30.0, 100.0),
            Err(RsiReversionError::InvalidOverbought)
        );
        let config = RsiReversionConfig::default();
        assert_eq!(
            config.with_exit_level(80.0),
            Err(RsiReversionError::InvalidExitLevel)
        );
        assert!(config.with_exit_level(55.0).is_ok());

        // A hand-mutated invalid config degrades to Hold, not a panic.
        let broken = RsiReversionConfig {
            oversold: f64::NAN,
            ..RsiReversionConfig::default()
        };
        let report = evaluate_rsi(None, Some(10.0), &broken);
        assert_eq!(report.signal, RsiSignal::Hold);
        assert_eq!(report.reason, RsiSignalReason::InvalidConfig);
    }

    #[test]
    fn strength_grows_with_extremity_and_stays_bounded() {
        let config = RsiReversionConfig::default();
        let mild = evaluate_rsi(None, Some(27.0), &config);
        let deep = evaluate_rsi(None, Some(5.0), &config);
        assert_eq!(mild.signal, RsiSignal::LongEntry);
        assert!(deep.strength > mild.strength);
        assert!(deep.strength <= 1.0);
        assert_close(clamp_strength(f64::INFINITY), 0.0);
        assert_close(rsi_from_averages(0.0, 0.0), 50.0);
    }
}
