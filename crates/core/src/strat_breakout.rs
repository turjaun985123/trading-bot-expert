//! Donchian channel breakout signal.
//!
//! A Donchian channel is the highest high and lowest low over a lookback
//! window. In the classic Turtle-style formulation used here, a close above
//! the prior `entry_period` channel is a long entry, a close below it is a
//! short entry, and an open position exits when price closes through the
//! opposite side of a shorter `exit_period` channel.
//!
//! The current bar is never part of its own channel: channels are computed
//! from the bars strictly before it, so a signal cannot be caused by the
//! bar widening its own reference range. An optional buffer, expressed as
//! a fraction of channel width, requires price to clear the channel by a
//! margin before signalling, which suppresses marginal breakouts.
//!
//! This module is market-agnostic, performs no I/O, and makes no claim
//! about profitability. It only classifies price action into signals;
//! position sizing, risk checks, and order placement live elsewhere.

use std::fmt;

/// One OHLC-style bar reduced to the fields a Donchian channel needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// Highest traded price during the bar.
    pub high: f64,
    /// Lowest traded price during the bar.
    pub low: f64,
    /// Closing price of the bar; breakout decisions use the close.
    pub close: f64,
}

impl Bar {
    /// Creates a bar. Validity is checked by [`Bar::is_valid`] and by the
    /// evaluation functions, so construction itself never fails.
    pub fn new(high: f64, low: f64, close: f64) -> Self {
        Self { high, low, close }
    }

    /// Returns `true` when all prices are finite and `high >= low`.
    pub fn is_valid(&self) -> bool {
        self.high.is_finite()
            && self.low.is_finite()
            && self.close.is_finite()
            && self.high >= self.low
    }
}

/// Configuration for the breakout strategy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakoutConfig {
    /// Lookback (in bars) for the entry channel. Must be at least 1.
    pub entry_period: usize,
    /// Lookback (in bars) for the exit channel. Must be at least 1.
    /// Conventionally shorter than `entry_period`, but any value works.
    pub exit_period: usize,
    /// Extra distance beyond the channel, as a fraction of channel width,
    /// that the close must clear. `0.0` signals on any close outside the
    /// channel. Must be finite and non-negative.
    pub buffer_fraction: f64,
}

impl Default for BreakoutConfig {
    /// Classic Turtle parameters: 20-bar entry, 10-bar exit, no buffer.
    fn default() -> Self {
        Self {
            entry_period: 20,
            exit_period: 10,
            buffer_fraction: 0.0,
        }
    }
}

impl BreakoutConfig {
    /// Creates a configuration and validates it.
    pub fn new(
        entry_period: usize,
        exit_period: usize,
        buffer_fraction: f64,
    ) -> Result<Self, BreakoutError> {
        let config = Self {
            entry_period,
            exit_period,
            buffer_fraction,
        };
        config.validate()?;
        Ok(config)
    }

    /// Checks that periods are non-zero and the buffer is usable.
    pub fn validate(&self) -> Result<(), BreakoutError> {
        if self.entry_period == 0 || self.exit_period == 0 {
            return Err(BreakoutError::ZeroPeriod);
        }
        if !self.buffer_fraction.is_finite() || self.buffer_fraction < 0.0 {
            return Err(BreakoutError::InvalidBuffer);
        }
        Ok(())
    }

    /// Bars required before the first signal can be evaluated: the longer
    /// channel window plus the current bar. `None` on arithmetic overflow.
    pub fn required_bars(&self) -> Option<usize> {
        self.entry_period.max(self.exit_period).checked_add(1)
    }
}

/// Errors returned by breakout evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakoutError {
    /// An entry or exit period of zero was supplied.
    ZeroPeriod,
    /// The buffer fraction was negative, NaN, or infinite.
    InvalidBuffer,
    /// A bar in the input was non-finite or had `high < low`.
    InvalidBar {
        /// Index of the offending bar in the input slice.
        index: usize,
    },
    /// Period arithmetic overflowed `usize`.
    PeriodOverflow,
}

impl fmt::Display for BreakoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroPeriod => write!(f, "breakout period must be at least 1"),
            Self::InvalidBuffer => {
                write!(f, "buffer fraction must be finite and non-negative")
            }
            Self::InvalidBar { index } => {
                write!(f, "bar at index {index} is invalid")
            }
            Self::PeriodOverflow => write!(f, "breakout period overflow"),
        }
    }
}

impl std::error::Error for BreakoutError {}

/// A Donchian channel computed over a window of bars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DonchianChannel {
    /// Highest high in the window.
    pub upper: f64,
    /// Lowest low in the window.
    pub lower: f64,
    /// Midpoint between `upper` and `lower`.
    pub middle: f64,
    /// `upper - lower`; zero for a perfectly flat window.
    pub width: f64,
    /// Number of bars in the window.
    pub period: usize,
}

impl DonchianChannel {
    /// Close level that must be exceeded for an upside breakout,
    /// including the configured buffer.
    pub fn upper_trigger(&self, buffer_fraction: f64) -> f64 {
        self.upper + self.width * buffer_fraction
    }

    /// Close level that must be undercut for a downside breakout,
    /// including the configured buffer.
    pub fn lower_trigger(&self, buffer_fraction: f64) -> f64 {
        self.lower - self.width * buffer_fraction
    }
}

/// Computes the Donchian channel over the last `period` bars of `bars`.
///
/// Returns `None` when `period` is zero, fewer than `period` bars are
/// available, or any bar in the window is invalid.
pub fn donchian_channel(bars: &[Bar], period: usize) -> Option<DonchianChannel> {
    if period == 0 || bars.len() < period {
        return None;
    }
    let window = &bars[bars.len() - period..];
    channel_of_window(window)
}

/// Computes the channel over an exact window, validating every bar.
pub fn channel_of_window(window: &[Bar]) -> Option<DonchianChannel> {
    if window.is_empty() || window.iter().any(|bar| !bar.is_valid()) {
        return None;
    }
    let mut upper = f64::NEG_INFINITY;
    let mut lower = f64::INFINITY;
    for bar in window {
        upper = upper.max(bar.high);
        lower = lower.min(bar.low);
    }
    Some(DonchianChannel {
        upper,
        lower,
        middle: (upper + lower) / 2.0,
        width: upper - lower,
        period: window.len(),
    })
}

/// Position the strategy believes it currently holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Position {
    /// No open position; only entry signals are produced.
    #[default]
    Flat,
    /// Long position open; only a long-exit signal is produced.
    Long,
    /// Short position open; only a short-exit signal is produced.
    Short,
}

/// Kind of signal produced for one bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SignalKind {
    /// No action: inside the channel, or still warming up.
    #[default]
    None,
    /// Close broke above the entry channel while flat.
    LongEntry,
    /// Close broke below the entry channel while flat.
    ShortEntry,
    /// Close fell below the exit channel while long.
    LongExit,
    /// Close rose above the exit channel while short.
    ShortExit,
}

impl SignalKind {
    /// Returns `true` for entry signals.
    pub fn is_entry(&self) -> bool {
        matches!(self, Self::LongEntry | Self::ShortEntry)
    }

    /// Returns `true` for exit signals.
    pub fn is_exit(&self) -> bool {
        matches!(self, Self::LongExit | Self::ShortExit)
    }

    /// Position that results from acting on this signal.
    pub fn resulting_position(&self, current: Position) -> Position {
        match self {
            Self::LongEntry => Position::Long,
            Self::ShortEntry => Position::Short,
            Self::LongExit | Self::ShortExit => Position::Flat,
            Self::None => current,
        }
    }
}

/// Full result of evaluating the most recent bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakoutEvaluation {
    /// Signal for the most recent bar.
    pub signal: SignalKind,
    /// Close of the most recent bar, if any bar was supplied.
    pub close: Option<f64>,
    /// Entry channel from the bars before the most recent bar.
    /// `None` during warm-up.
    pub entry_channel: Option<DonchianChannel>,
    /// Exit channel from the bars before the most recent bar.
    /// `None` during warm-up.
    pub exit_channel: Option<DonchianChannel>,
    /// How far the close cleared the relevant channel edge, in units of
    /// channel width. Zero when there is no signal or the channel is
    /// flat (in the flat case it is the raw price distance instead).
    pub strength: f64,
    /// Position before this bar, as supplied by the caller.
    pub position_before: Position,
    /// Position after acting on `signal`.
    pub position_after: Position,
}

impl BreakoutEvaluation {
    /// Warm-up / no-data evaluation carrying no signal.
    pub fn idle(position: Position, close: Option<f64>) -> Self {
        Self {
            signal: SignalKind::None,
            close,
            entry_channel: None,
            exit_channel: None,
            strength: 0.0,
            position_before: position,
            position_after: position,
        }
    }
}

/// Distance beyond a channel edge, normalised by width when possible.
pub fn breakout_strength(distance: f64, width: f64) -> f64 {
    if width > 0.0 {
        distance / width
    } else {
        distance
    }
}

/// Evaluates the last bar of `bars` against channels formed by the bars
/// before it, given the caller's current `position`.
///
/// During warm-up (fewer bars than [`BreakoutConfig::required_bars`]) the
/// result is a [`SignalKind::None`] evaluation rather than an error, so
/// streaming callers can feed bars from the first one onward. Invalid
/// configuration or invalid bars inside the used windows are errors.
pub fn evaluate_latest(
    bars: &[Bar],
    config: &BreakoutConfig,
    position: Position,
) -> Result<BreakoutEvaluation, BreakoutError> {
    config.validate()?;
    let required = config
        .required_bars()
        .ok_or(BreakoutError::PeriodOverflow)?;
    let Some(current) = bars.last() else {
        return Ok(BreakoutEvaluation::idle(position, None));
    };
    if bars.len() < required {
        return Ok(BreakoutEvaluation::idle(position, Some(current.close)));
    }
    let history = &bars[..bars.len() - 1];
    let entry_start = history.len() - config.entry_period;
    let exit_start = history.len() - config.exit_period;
    for (offset, bar) in history[entry_start.min(exit_start)..].iter().enumerate() {
        if !bar.is_valid() {
            return Err(BreakoutError::InvalidBar {
                index: entry_start.min(exit_start) + offset,
            });
        }
    }
    if !current.is_valid() {
        return Err(BreakoutError::InvalidBar {
            index: bars.len() - 1,
        });
    }
    let entry_channel = channel_of_window(&history[entry_start..]);
    let exit_channel = channel_of_window(&history[exit_start..]);
    let (Some(entry), Some(exit)) = (entry_channel, exit_channel) else {
        return Ok(BreakoutEvaluation::idle(position, Some(current.close)));
    };

    let close = current.close;
    let buffer = config.buffer_fraction;
    let (signal, strength) = match position {
        Position::Flat if close > entry.upper_trigger(buffer) => (
            SignalKind::LongEntry,
            breakout_strength(close - entry.upper, entry.width),
        ),
        Position::Flat if close < entry.lower_trigger(buffer) => (
            SignalKind::ShortEntry,
            breakout_strength(entry.lower - close, entry.width),
        ),
        Position::Long if close < exit.lower_trigger(buffer) => (
            SignalKind::LongExit,
            breakout_strength(exit.lower - close, exit.width),
        ),
        Position::Short if close > exit.upper_trigger(buffer) => (
            SignalKind::ShortExit,
            breakout_strength(close - exit.upper, exit.width),
        ),
        _ => (SignalKind::None, 0.0),
    };

    Ok(BreakoutEvaluation {
        signal,
        close: Some(close),
        entry_channel: Some(entry),
        exit_channel: Some(exit),
        strength,
        position_before: position,
        position_after: signal.resulting_position(position),
    })
}

/// Stateful Donchian breakout strategy tracking its own position.
///
/// Feed the full bar history (or a trailing window at least
/// [`BreakoutConfig::required_bars`] long) to [`DonchianBreakout::on_bars`]
/// each time a new bar closes; the strategy updates its position from the
/// signal it emits. Callers that manage position externally should use
/// [`evaluate_latest`] directly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DonchianBreakout {
    /// Strategy configuration.
    pub config: BreakoutConfig,
    /// Position currently held according to emitted signals.
    pub position: Position,
}

impl DonchianBreakout {
    /// Creates a flat strategy, validating `config`.
    pub fn new(config: BreakoutConfig) -> Result<Self, BreakoutError> {
        config.validate()?;
        Ok(Self {
            config,
            position: Position::Flat,
        })
    }

    /// Returns the strategy to flat without changing its configuration.
    pub fn reset(&mut self) {
        self.position = Position::Flat;
    }

    /// Evaluates the last bar of `bars` and adopts the resulting position.
    pub fn on_bars(&mut self, bars: &[Bar]) -> Result<BreakoutEvaluation, BreakoutError> {
        let evaluation = evaluate_latest(bars, &self.config, self.position)?;
        self.position = evaluation.position_after;
        Ok(evaluation)
    }
}

/// Runs the strategy over a whole series, returning one evaluation per bar.
///
/// Each bar is evaluated against the bars before it, with position carried
/// from bar to bar. Warm-up bars yield [`SignalKind::None`] evaluations,
/// so the returned vector always has the same length as `bars`.
pub fn backtest_signals(
    bars: &[Bar],
    config: &BreakoutConfig,
) -> Result<Vec<BreakoutEvaluation>, BreakoutError> {
    let mut strategy = DonchianBreakout::new(*config)?;
    let mut evaluations = Vec::with_capacity(bars.len());
    for end in 1..=bars.len() {
        evaluations.push(strategy.on_bars(&bars[..end])?);
    }
    Ok(evaluations)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn flat_bars(count: usize, price: f64) -> Vec<Bar> {
        (0..count)
            .map(|_| Bar::new(price + 1.0, price - 1.0, price))
            .collect()
    }

    fn small_config() -> BreakoutConfig {
        BreakoutConfig::new(3, 2, 0.0).expect("valid config")
    }

    #[test]
    fn channel_uses_highest_high_and_lowest_low() {
        let bars = vec![
            Bar::new(10.0, 8.0, 9.0),
            Bar::new(12.0, 9.0, 11.0),
            Bar::new(11.0, 7.0, 10.0),
            Bar::new(99.0, 1.0, 50.0),
        ];
        let channel = donchian_channel(&bars[..3], 3).expect("channel");
        assert!((channel.upper - 12.0).abs() < EPS);
        assert!((channel.lower - 7.0).abs() < EPS);
        assert!((channel.middle - 9.5).abs() < EPS);
        assert!((channel.width - 5.0).abs() < EPS);
        assert_eq!(channel.period, 3);
        // Trailing window only: the extreme fourth bar is included when
        // the full slice is used, the first bar drops out.
        let trailing = donchian_channel(&bars, 3).expect("trailing");
        assert!((trailing.upper - 99.0).abs() < EPS);
        assert!(donchian_channel(&bars, 0).is_none());
        assert!(donchian_channel(&bars, 5).is_none());
        assert!(donchian_channel(&[], 1).is_none());
    }

    #[test]
    fn long_and_short_breakouts_from_flat() {
        let config = small_config();
        let mut bars = flat_bars(3, 100.0);
        bars.push(Bar::new(103.0, 100.0, 102.0));
        let eval = evaluate_latest(&bars, &config, Position::Flat).expect("long evaluation");
        assert_eq!(eval.signal, SignalKind::LongEntry);
        assert_eq!(eval.position_after, Position::Long);
        // Channel is 99..101 (width 2); close 102 is 1.0 beyond upper.
        assert!((eval.strength - 0.5).abs() < EPS);

        let mut bars = flat_bars(3, 100.0);
        bars.push(Bar::new(100.0, 97.0, 98.0));
        let eval = evaluate_latest(&bars, &config, Position::Flat).expect("short evaluation");
        assert_eq!(eval.signal, SignalKind::ShortEntry);
        assert_eq!(eval.position_after, Position::Short);
        assert!((eval.strength - 0.5).abs() < EPS);
    }

    #[test]
    fn inside_channel_and_warmup_produce_no_signal() {
        let config = small_config();
        let mut bars = flat_bars(3, 100.0);
        bars.push(Bar::new(101.0, 99.0, 100.5));
        let eval = evaluate_latest(&bars, &config, Position::Flat).expect("inside evaluation");
        assert_eq!(eval.signal, SignalKind::None);
        assert!(eval.strength.abs() < EPS);
        assert!(eval.entry_channel.is_some());

        // Warm-up and empty input are idle, not errors or panics.
        let warm =
            evaluate_latest(&bars[..2], &config, Position::Flat).expect("warm-up evaluation");
        assert_eq!(warm.signal, SignalKind::None);
        assert!(warm.entry_channel.is_none());
        let empty = evaluate_latest(&[], &config, Position::Long).expect("empty evaluation");
        assert_eq!(empty.signal, SignalKind::None);
        assert_eq!(empty.position_after, Position::Long);
        assert!(empty.close.is_none());
    }

    #[test]
    fn exit_channel_closes_open_positions() {
        let config = small_config();
        // Long exits when close drops below the prior 2-bar low (99).
        let mut bars = flat_bars(3, 100.0);
        bars.push(Bar::new(100.0, 98.0, 98.5));
        let eval = evaluate_latest(&bars, &config, Position::Long).expect("long exit evaluation");
        assert_eq!(eval.signal, SignalKind::LongExit);
        assert_eq!(eval.position_after, Position::Flat);
        assert!(eval.signal.is_exit());

        // The same bar from flat is a short entry, not an exit: signal
        // meaning depends on the position supplied.
        let eval = evaluate_latest(&bars, &config, Position::Flat).expect("flat evaluation");
        assert_eq!(eval.signal, SignalKind::ShortEntry);
        assert!(eval.signal.is_entry());

        // Short exits when close rises above the prior 2-bar high (101).
        let mut bars = flat_bars(3, 100.0);
        bars.push(Bar::new(102.0, 100.0, 101.5));
        let eval = evaluate_latest(&bars, &config, Position::Short).expect("short exit evaluation");
        assert_eq!(eval.signal, SignalKind::ShortExit);
        assert_eq!(eval.position_after, Position::Flat);
    }

    #[test]
    fn buffer_suppresses_marginal_breakout() {
        // Width is 2, buffer 0.5 requires clearing upper by 1.0 (to 102).
        let config = BreakoutConfig::new(3, 2, 0.5).expect("valid config");
        let mut bars = flat_bars(3, 100.0);
        bars.push(Bar::new(102.0, 100.0, 101.5));
        let eval = evaluate_latest(&bars, &config, Position::Flat).expect("marginal evaluation");
        assert_eq!(eval.signal, SignalKind::None);

        let mut bars = flat_bars(3, 100.0);
        bars.push(Bar::new(103.0, 101.0, 102.5));
        let eval = evaluate_latest(&bars, &config, Position::Flat).expect("clear evaluation");
        assert_eq!(eval.signal, SignalKind::LongEntry);
    }

    #[test]
    fn backtest_carries_position_across_bars() {
        let config = small_config();
        let mut bars = flat_bars(3, 100.0);
        bars.push(Bar::new(103.0, 100.0, 102.0)); // long entry
        bars.push(Bar::new(104.0, 101.0, 103.0)); // hold long
        bars.push(Bar::new(101.0, 99.0, 99.5)); // below 2-bar low: exit
        let evaluations = backtest_signals(&bars, &config).expect("backtest");
        assert_eq!(evaluations.len(), bars.len());
        let signals: Vec<SignalKind> = evaluations.iter().map(|e| e.signal).collect();
        assert_eq!(
            signals,
            vec![
                SignalKind::None,
                SignalKind::None,
                SignalKind::None,
                SignalKind::LongEntry,
                SignalKind::None,
                SignalKind::LongExit,
            ]
        );
        assert_eq!(evaluations[5].position_after, Position::Flat);
    }

    #[test]
    fn invalid_config_and_bars_are_errors() {
        assert_eq!(
            BreakoutConfig::new(0, 2, 0.0),
            Err(BreakoutError::ZeroPeriod)
        );
        assert_eq!(
            BreakoutConfig::new(3, 2, -0.1),
            Err(BreakoutError::InvalidBuffer)
        );
        assert_eq!(
            BreakoutConfig::new(3, 2, f64::NAN),
            Err(BreakoutError::InvalidBuffer)
        );

        let config = small_config();
        let mut bars = flat_bars(3, 100.0);
        bars[1] = Bar::new(90.0, 110.0, 100.0); // high below low
        bars.push(Bar::new(103.0, 100.0, 102.0));
        assert_eq!(
            evaluate_latest(&bars, &config, Position::Flat),
            Err(BreakoutError::InvalidBar { index: 1 })
        );
    }

    #[test]
    fn stateful_strategy_tracks_and_resets_position() {
        let mut strategy = DonchianBreakout::new(small_config()).expect("strategy");
        let mut bars = flat_bars(3, 100.0);
        bars.push(Bar::new(103.0, 100.0, 102.0));
        let eval = strategy.on_bars(&bars).expect("entry");
        assert_eq!(eval.signal, SignalKind::LongEntry);
        assert_eq!(strategy.position, Position::Long);
        strategy.reset();
        assert_eq!(strategy.position, Position::Flat);
        assert_eq!(BreakoutConfig::default().entry_period, 20);
        assert_eq!(BreakoutConfig::default().required_bars(), Some(21));
    }
}
