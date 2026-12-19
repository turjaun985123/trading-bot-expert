//! Moving-average crossover signal.
//!
//! This module compares a fast simple moving average (SMA) of closing
//! prices against a slower SMA. A bullish cross occurs when the fast
//! average moves from at or below the slow average to above it; a
//! bearish cross is the mirror image. The module is market-agnostic:
//! it consumes plain `f64` close prices in chronological order and
//! performs no I/O, networking, or order placement.
//!
//! A crossover is a descriptive signal over past prices only. It
//! carries no claim about future prices or profitability.
//!
//! All functions handle empty, short, and non-finite inputs without
//! panicking, returning `None` averages and [`CrossSignal::NoCross`]
//! when there is not enough usable data.

/// Configuration for a moving-average crossover.
///
/// `fast_period` must be at least 1 and strictly smaller than
/// `slow_period`. Use [`MaCrossConfig::new`] to validate a pair of
/// periods; constructing the struct directly with invalid periods is
/// tolerated by the evaluation functions, which then report no signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaCrossConfig {
    /// Number of closes in the fast moving average.
    pub fast_period: usize,
    /// Number of closes in the slow moving average.
    pub slow_period: usize,
}

impl MaCrossConfig {
    /// Creates a validated configuration.
    ///
    /// Returns `None` when `fast_period` is zero or when it is not
    /// strictly smaller than `slow_period`.
    pub fn new(fast_period: usize, slow_period: usize) -> Option<Self> {
        if fast_period == 0 || fast_period >= slow_period {
            return None;
        }
        Some(Self {
            fast_period,
            slow_period,
        })
    }

    /// Returns `true` when the periods form a usable configuration.
    pub fn is_valid(&self) -> bool {
        self.fast_period > 0 && self.fast_period < self.slow_period
    }
}

impl Default for MaCrossConfig {
    /// Defaults to a 9-period fast average and a 21-period slow one.
    fn default() -> Self {
        Self {
            fast_period: 9,
            slow_period: 21,
        }
    }
}

/// Direction of a moving-average crossover at the latest close.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrossSignal {
    /// Fast average crossed from at or below the slow average to
    /// above it on the latest close.
    Bullish,
    /// Fast average crossed from at or above the slow average to
    /// below it on the latest close.
    Bearish,
    /// No crossover on the latest close, or not enough data to tell.
    NoCross,
}

/// Result of evaluating the crossover over a series of closes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaCrossReading {
    /// Fast SMA over the most recent closes, if computable.
    pub fast: Option<f64>,
    /// Slow SMA over the most recent closes, if computable.
    pub slow: Option<f64>,
    /// `fast - slow`, present only when both averages are present.
    pub spread: Option<f64>,
    /// Crossover that occurred on the latest close, if any.
    pub signal: CrossSignal,
}

impl MaCrossReading {
    /// Returns a reading with no averages and no signal.
    pub fn empty() -> Self {
        Self {
            fast: None,
            slow: None,
            spread: None,
            signal: CrossSignal::NoCross,
        }
    }

    /// Returns `true` when the fast average is above the slow one.
    pub fn is_fast_above_slow(&self) -> bool {
        matches!(self.spread, Some(spread) if spread > 0.0)
    }
}

/// Computes the simple moving average of the last `period` values.
///
/// Returns `None` when `period` is zero, when fewer than `period`
/// values are available, or when any value in the window (or the
/// resulting average) is not finite.
pub fn simple_moving_average(values: &[f64], period: usize) -> Option<f64> {
    if period == 0 || period > values.len() {
        return None;
    }
    let start = values.len() - period;
    let window = &values[start..];
    let mut sum = 0.0_f64;
    for value in window {
        if !value.is_finite() {
            return None;
        }
        sum += value;
        if !sum.is_finite() {
            return None;
        }
    }
    let average = sum / period as f64;
    if average.is_finite() {
        Some(average)
    } else {
        None
    }
}

/// Evaluates the crossover signal at the latest close in `closes`.
///
/// `closes` must be in chronological order, oldest first. A cross
/// needs both the current averages and the averages one close
/// earlier, so at least `slow_period + 1` closes are required for a
/// [`CrossSignal::Bullish`] or [`CrossSignal::Bearish`] result; with
/// exactly `slow_period` closes the averages are reported with
/// [`CrossSignal::NoCross`]. Invalid configurations and non-finite
/// prices inside the relevant windows yield no signal.
pub fn evaluate(closes: &[f64], config: MaCrossConfig) -> MaCrossReading {
    if !config.is_valid() {
        return MaCrossReading::empty();
    }
    let fast = simple_moving_average(closes, config.fast_period);
    let slow = simple_moving_average(closes, config.slow_period);
    let spread = match (fast, slow) {
        (Some(fast_value), Some(slow_value)) => Some(fast_value - slow_value),
        _ => None,
    };
    let signal = match (fast, slow, closes.len().checked_sub(1)) {
        (Some(fast_now), Some(slow_now), Some(previous_len)) if previous_len > 0 => {
            let previous = &closes[..previous_len];
            let fast_before = simple_moving_average(previous, config.fast_period);
            let slow_before = simple_moving_average(previous, config.slow_period);
            match (fast_before, slow_before) {
                (Some(fast_before), Some(slow_before))
                    if fast_before <= slow_before && fast_now > slow_now =>
                {
                    CrossSignal::Bullish
                }
                (Some(fast_before), Some(slow_before))
                    if fast_before >= slow_before && fast_now < slow_now =>
                {
                    CrossSignal::Bearish
                }
                _ => CrossSignal::NoCross,
            }
        }
        _ => CrossSignal::NoCross,
    };
    MaCrossReading {
        fast,
        slow,
        spread,
        signal,
    }
}

/// Returns the crossover signal for every prefix of `closes`.
///
/// The returned vector has the same length as `closes`; element `i`
/// is the signal computed from `closes[..=i]`. This is a convenience
/// for backtests and charting and runs in quadratic time in the
/// length of `closes`, so prefer [`evaluate`] for a single reading
/// over a long series.
pub fn signal_series(closes: &[f64], config: MaCrossConfig) -> Vec<CrossSignal> {
    let mut signals = Vec::with_capacity(closes.len());
    for end in 1..=closes.len() {
        signals.push(evaluate(&closes[..end], config).signal);
    }
    signals
}

/// A moving-average crossover strategy bound to one configuration.
///
/// This is a thin wrapper around [`evaluate`] and [`signal_series`]
/// for callers that prefer holding the configuration in a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaCrossStrategy {
    /// Periods used by this strategy.
    pub config: MaCrossConfig,
}

impl MaCrossStrategy {
    /// Creates a strategy from validated periods.
    ///
    /// Returns `None` for the same invalid period pairs as
    /// [`MaCrossConfig::new`].
    pub fn new(fast_period: usize, slow_period: usize) -> Option<Self> {
        MaCrossConfig::new(fast_period, slow_period).map(|config| Self { config })
    }

    /// Evaluates the crossover at the latest close in `closes`.
    pub fn evaluate(&self, closes: &[f64]) -> MaCrossReading {
        evaluate(closes, self.config)
    }

    /// Returns only the signal at the latest close in `closes`.
    pub fn signal(&self, closes: &[f64]) -> CrossSignal {
        evaluate(closes, self.config).signal
    }

    /// Returns the signal for every prefix of `closes`.
    pub fn signal_series(&self, closes: &[f64]) -> Vec<CrossSignal> {
        signal_series(closes, self.config)
    }
}

impl Default for MaCrossStrategy {
    /// Creates a strategy with the default 9/21 configuration.
    fn default() -> Self {
        Self {
            config: MaCrossConfig::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a computed average");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    #[test]
    fn sma_uses_only_the_last_period_values() {
        let values = [100.0, 1.0, 2.0, 3.0];
        assert_close(simple_moving_average(&values, 3), 2.0);
        assert_close(simple_moving_average(&values, 4), 26.5);
        assert_close(simple_moving_average(&values, 1), 3.0);
    }

    #[test]
    fn sma_rejects_empty_short_and_non_finite_inputs() {
        assert_eq!(simple_moving_average(&[], 1), None);
        assert_eq!(simple_moving_average(&[1.0, 2.0], 3), None);
        assert_eq!(simple_moving_average(&[1.0, 2.0], 0), None);
        assert_eq!(simple_moving_average(&[1.0, f64::NAN], 2), None);
        assert_eq!(simple_moving_average(&[1.0, f64::INFINITY], 2), None);
    }

    #[test]
    fn config_validation_requires_fast_below_slow() {
        assert!(MaCrossConfig::new(9, 21).is_some());
        assert_eq!(MaCrossConfig::new(0, 21), None);
        assert_eq!(MaCrossConfig::new(21, 21), None);
        assert_eq!(MaCrossConfig::new(30, 21), None);
        assert!(MaCrossConfig::default().is_valid());
        assert!(MaCrossStrategy::new(2, 3).is_some());
        assert_eq!(MaCrossStrategy::new(3, 3), None);
    }

    #[test]
    fn detects_bullish_cross() {
        // Previous closes [3, 2, 1]: fast 1.5 below slow 2.0.
        // Latest close lifts fast to 5.5 above slow 13/3.
        let strategy = MaCrossStrategy::new(2, 3).expect("valid periods");
        let reading = strategy.evaluate(&[3.0, 2.0, 1.0, 10.0]);
        assert_eq!(reading.signal, CrossSignal::Bullish);
        assert_close(reading.fast, 5.5);
        assert_close(reading.slow, 13.0 / 3.0);
        assert_close(reading.spread, 5.5 - 13.0 / 3.0);
        assert!(reading.is_fast_above_slow());
    }

    #[test]
    fn detects_bearish_cross() {
        // Previous closes [1, 2, 3]: fast 2.5 above slow 2.0.
        // Latest close drops fast to 1.5 below slow 5/3.
        let strategy = MaCrossStrategy::new(2, 3).expect("valid periods");
        let reading = strategy.evaluate(&[1.0, 2.0, 3.0, 0.0]);
        assert_eq!(reading.signal, CrossSignal::Bearish);
        assert_close(reading.fast, 1.5);
        assert_close(reading.slow, 5.0 / 3.0);
        assert!(!reading.is_fast_above_slow());
    }

    #[test]
    fn flat_and_short_series_report_no_cross() {
        let strategy = MaCrossStrategy::new(2, 3).expect("valid periods");
        let flat = strategy.evaluate(&[5.0, 5.0, 5.0, 5.0]);
        assert_eq!(flat.signal, CrossSignal::NoCross);
        assert_close(flat.spread, 0.0);

        // Exactly slow_period closes: averages exist, no cross yet.
        let exact = strategy.evaluate(&[1.0, 2.0, 3.0]);
        assert_eq!(exact.signal, CrossSignal::NoCross);
        assert_close(exact.fast, 2.5);
        assert_close(exact.slow, 2.0);

        // Too short or empty: no averages, no panic.
        let short = strategy.evaluate(&[1.0, 2.0]);
        assert_eq!(short.signal, CrossSignal::NoCross);
        assert_eq!(short.slow, None);
        assert_close(short.fast, 1.5);
        assert_eq!(strategy.evaluate(&[]), MaCrossReading::empty());
    }

    #[test]
    fn invalid_config_and_non_finite_prices_yield_no_signal() {
        let invalid = MaCrossConfig {
            fast_period: 5,
            slow_period: 5,
        };
        assert_eq!(
            evaluate(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], invalid),
            MaCrossReading::empty()
        );

        let strategy = MaCrossStrategy::new(2, 3).expect("valid periods");
        let reading = strategy.evaluate(&[3.0, 2.0, 1.0, f64::NAN]);
        assert_eq!(reading.signal, CrossSignal::NoCross);
        assert_eq!(reading.fast, None);
        assert_eq!(reading.spread, None);
    }

    #[test]
    fn signal_series_marks_only_the_crossing_close() {
        let strategy = MaCrossStrategy::new(2, 3).expect("valid periods");
        let closes = [3.0, 2.0, 1.0, 10.0, 11.0];
        let signals = strategy.signal_series(&closes);
        assert_eq!(signals.len(), closes.len());
        assert_eq!(
            signals,
            vec![
                CrossSignal::NoCross,
                CrossSignal::NoCross,
                CrossSignal::NoCross,
                CrossSignal::Bullish,
                CrossSignal::NoCross,
            ]
        );
        assert!(strategy.signal_series(&[]).is_empty());
    }
}
