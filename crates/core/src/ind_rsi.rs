//! Relative Strength Index (RSI) indicator.
//!
//! RSI is a momentum oscillator in the range `0.0..=100.0` computed from
//! the average magnitude of recent gains versus recent losses. This
//! module implements Wilder's original smoothing: the first average is a
//! simple mean over the first `period` price changes, and every later
//! average is smoothed as
//! `avg = (avg * (period - 1) + current) / period`.
//!
//! The first value therefore needs `period + 1` prices. Shorter inputs
//! yield `None` for the warm-up positions instead of panicking, and
//! non-finite prices are ignored by the streaming type (they neither
//! update the previous price nor produce a value).
//!
//! RSI is descriptive only: a reading above the overbought threshold or
//! below the oversold threshold is not a prediction and carries no
//! claim about future prices.

/// Configuration for RSI calculation and threshold classification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RsiConfig {
    /// Number of price changes in the smoothing window (default 14).
    pub period: usize,
    /// Reading at or above this level is classified overbought.
    pub overbought: f64,
    /// Reading at or below this level is classified oversold.
    pub oversold: f64,
}

impl Default for RsiConfig {
    fn default() -> Self {
        Self {
            period: 14,
            overbought: 70.0,
            oversold: 30.0,
        }
    }
}

impl RsiConfig {
    /// Creates a config with the conventional 70/30 thresholds.
    ///
    /// A `period` of zero is raised to one so the config is always
    /// usable; use [`RsiConfig::try_new`] to reject invalid input.
    pub fn new(period: usize) -> Self {
        Self {
            period: period.max(1),
            ..Self::default()
        }
    }

    /// Creates a config, rejecting a zero period, non-finite or
    /// out-of-range thresholds, and `oversold >= overbought`.
    pub fn try_new(period: usize, overbought: f64, oversold: f64) -> Option<Self> {
        let valid = period >= 1
            && overbought.is_finite()
            && oversold.is_finite()
            && (0.0..=100.0).contains(&overbought)
            && (0.0..=100.0).contains(&oversold)
            && oversold < overbought;
        if valid {
            Some(Self {
                period,
                overbought,
                oversold,
            })
        } else {
            None
        }
    }

    /// Whether this config satisfies the [`RsiConfig::try_new`] rules.
    pub fn is_valid(&self) -> bool {
        Self::try_new(self.period, self.overbought, self.oversold).is_some()
    }
}

/// Threshold classification of an RSI reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsiSignal {
    /// At or above the overbought threshold.
    Overbought,
    /// At or below the oversold threshold.
    Oversold,
    /// Between the thresholds, or not a finite reading.
    Neutral,
}

/// Classifies `value` against the thresholds in `config`.
///
/// Non-finite values are [`RsiSignal::Neutral`].
pub fn classify(value: f64, config: &RsiConfig) -> RsiSignal {
    if !value.is_finite() {
        RsiSignal::Neutral
    } else if value >= config.overbought {
        RsiSignal::Overbought
    } else if value <= config.oversold {
        RsiSignal::Oversold
    } else {
        RsiSignal::Neutral
    }
}

/// Whether RSI crossed up through the overbought threshold.
///
/// True only when `previous` was strictly below the threshold and
/// `current` is at or above it; non-finite inputs never cross.
pub fn crossed_into_overbought(previous: f64, current: f64, config: &RsiConfig) -> bool {
    previous.is_finite()
        && current.is_finite()
        && previous < config.overbought
        && current >= config.overbought
}

/// Whether RSI crossed down through the oversold threshold.
///
/// True only when `previous` was strictly above the threshold and
/// `current` is at or below it; non-finite inputs never cross.
pub fn crossed_into_oversold(previous: f64, current: f64, config: &RsiConfig) -> bool {
    previous.is_finite()
        && current.is_finite()
        && previous > config.oversold
        && current <= config.oversold
}

/// Computes RSI from Wilder average gain and average loss.
///
/// Returns `100.0` when there are gains but no losses, `0.0` when there
/// are losses but no gains, and `50.0` for a perfectly flat series
/// (both averages zero). Negative or non-finite averages yield `None`.
pub fn rsi_from_averages(avg_gain: f64, avg_loss: f64) -> Option<f64> {
    if !avg_gain.is_finite() || !avg_loss.is_finite() || avg_gain < 0.0 || avg_loss < 0.0 {
        return None;
    }
    if avg_loss == 0.0 {
        return Some(if avg_gain == 0.0 { 50.0 } else { 100.0 });
    }
    if avg_gain == 0.0 {
        return Some(0.0);
    }
    let rs = avg_gain / avg_loss;
    Some(100.0 - 100.0 / (1.0 + rs))
}

/// Streaming RSI state: feed prices one at a time with [`Rsi::update`].
#[derive(Debug, Clone, PartialEq)]
pub struct Rsi {
    period: usize,
    previous: Option<f64>,
    seed_gain: f64,
    seed_loss: f64,
    seed_count: usize,
    avg_gain: Option<f64>,
    avg_loss: Option<f64>,
    last: Option<f64>,
}

impl Rsi {
    /// Creates a streaming RSI; a `period` of zero is raised to one.
    pub fn new(period: usize) -> Self {
        Self {
            period: period.max(1),
            previous: None,
            seed_gain: 0.0,
            seed_loss: 0.0,
            seed_count: 0,
            avg_gain: None,
            avg_loss: None,
            last: None,
        }
    }

    /// Creates a streaming RSI, rejecting a zero period.
    pub fn try_new(period: usize) -> Option<Self> {
        if period == 0 {
            None
        } else {
            Some(Self::new(period))
        }
    }

    /// The smoothing period in use.
    pub fn period(&self) -> usize {
        self.period
    }

    /// The most recent RSI value, if the warm-up has completed.
    pub fn value(&self) -> Option<f64> {
        self.last
    }

    /// Whether enough prices have been seen to produce a value.
    pub fn is_ready(&self) -> bool {
        self.last.is_some()
    }

    /// Discards all history, keeping the period.
    pub fn reset(&mut self) {
        *self = Self::new(self.period);
    }

    /// Feeds one price and returns the RSI after it, if available.
    ///
    /// The first `period` prices return `None` (warm-up); the value at
    /// price `period + 1` is seeded from the first `period` changes.
    /// Non-finite prices are ignored entirely and return `None`
    /// without disturbing the state.
    pub fn update(&mut self, price: f64) -> Option<f64> {
        if !price.is_finite() {
            return None;
        }
        let previous = match self.previous {
            Some(previous) => previous,
            None => {
                self.previous = Some(price);
                return None;
            }
        };
        self.previous = Some(price);
        let change = price - previous;
        let gain = change.max(0.0);
        let loss = (-change).max(0.0);
        let period = self.period as f64;
        match (self.avg_gain, self.avg_loss) {
            (Some(avg_gain), Some(avg_loss)) => {
                self.avg_gain = Some((avg_gain * (period - 1.0) + gain) / period);
                self.avg_loss = Some((avg_loss * (period - 1.0) + loss) / period);
            }
            _ => {
                self.seed_gain += gain;
                self.seed_loss += loss;
                self.seed_count = self.seed_count.saturating_add(1);
                if self.seed_count < self.period {
                    return None;
                }
                self.avg_gain = Some(self.seed_gain / period);
                self.avg_loss = Some(self.seed_loss / period);
            }
        }
        self.last = match (self.avg_gain, self.avg_loss) {
            (Some(avg_gain), Some(avg_loss)) => rsi_from_averages(avg_gain, avg_loss),
            _ => None,
        };
        self.last
    }
}

/// Computes RSI for every position in `closes`.
///
/// The result has the same length as the input; the first `period`
/// entries are `None` (warm-up), as is every entry when `period` is
/// zero or the input has at most `period` prices. Non-finite prices
/// produce `None` at their position and are otherwise ignored, so the
/// following finite price is compared with the last finite one.
pub fn rsi_series(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    if period == 0 {
        return vec![None; closes.len()];
    }
    let mut rsi = Rsi::new(period);
    closes.iter().map(|&close| rsi.update(close)).collect()
}

/// The most recent RSI value for `closes`, or `None` if the input is
/// too short (at most `period` finite prices) or `period` is zero.
pub fn latest_rsi(closes: &[f64], period: usize) -> Option<f64> {
    rsi_series(closes, period)
        .into_iter()
        .rev()
        .flatten()
        .next()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected an RSI value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    #[test]
    fn hand_computed_wilder_values() {
        // Changes: +1, -1 seed avg gain/loss 0.5/0.5 -> RSI 50.
        // Next change +1 smooths to 0.75/0.25, RS = 3 -> RSI 75.
        let series = rsi_series(&[10.0, 11.0, 10.0, 11.0], 2);
        assert_eq!(series.len(), 4);
        assert_eq!(series[0], None);
        assert_eq!(series[1], None);
        assert_close(series[2], 50.0);
        assert_close(series[3], 75.0);
        assert_close(latest_rsi(&[10.0, 11.0, 10.0, 11.0], 2), 75.0);
    }

    #[test]
    fn monotonic_and_flat_series_hit_the_extremes() {
        let rising: Vec<f64> = (0..20).map(|i| 100.0 + i as f64).collect();
        assert_close(latest_rsi(&rising, 14), 100.0);
        let falling: Vec<f64> = (0..20).map(|i| 100.0 - i as f64).collect();
        assert_close(latest_rsi(&falling, 14), 0.0);
        assert_close(latest_rsi(&[42.0; 20], 14), 50.0);
        assert_close(rsi_from_averages(0.0, 0.0), 50.0);
        assert_eq!(rsi_from_averages(-1.0, 1.0), None);
        assert_eq!(rsi_from_averages(f64::NAN, 1.0), None);
    }

    #[test]
    fn short_empty_and_zero_period_inputs_do_not_panic() {
        assert!(rsi_series(&[], 14).is_empty());
        assert_eq!(rsi_series(&[1.0, 2.0], 14), vec![None, None]);
        assert_eq!(rsi_series(&[1.0, 2.0, 3.0], 0), vec![None, None, None]);
        assert_eq!(latest_rsi(&[], 14), None);
        assert_eq!(latest_rsi(&[1.0, 2.0], 0), None);
        assert!(Rsi::try_new(0).is_none());
        assert_eq!(Rsi::new(0).period(), 1);
    }

    #[test]
    fn streaming_matches_series_and_ignores_non_finite() {
        let closes = [10.0, 11.0, f64::NAN, 10.0, 11.0, 12.0];
        let series = rsi_series(&closes, 2);
        assert_eq!(series[2], None);
        let mut rsi = Rsi::new(2);
        for (index, &close) in closes.iter().enumerate() {
            assert_eq!(rsi.update(close), series[index]);
        }
        assert!(rsi.is_ready());
        assert_eq!(rsi.value(), series[5]);
        rsi.reset();
        assert!(!rsi.is_ready());
        assert_eq!(rsi.update(10.0), None);
    }

    #[test]
    fn config_validation_and_classification() {
        let config = RsiConfig::default();
        assert_eq!(config.period, 14);
        assert!(config.is_valid());
        assert_eq!(classify(70.0, &config), RsiSignal::Overbought);
        assert_eq!(classify(30.0, &config), RsiSignal::Oversold);
        assert_eq!(classify(50.0, &config), RsiSignal::Neutral);
        assert_eq!(classify(f64::NAN, &config), RsiSignal::Neutral);
        assert!(crossed_into_overbought(69.0, 70.0, &config));
        assert!(!crossed_into_overbought(71.0, 72.0, &config));
        assert!(crossed_into_oversold(31.0, 30.0, &config));
        assert!(!crossed_into_oversold(29.0, 28.0, &config));
        assert!(RsiConfig::try_new(14, 70.0, 30.0).is_some());
        assert!(RsiConfig::try_new(0, 70.0, 30.0).is_none());
        assert!(RsiConfig::try_new(14, 30.0, 70.0).is_none());
        assert!(RsiConfig::try_new(14, 101.0, 30.0).is_none());
        assert_eq!(RsiConfig::new(0).period, 1);
    }
}
