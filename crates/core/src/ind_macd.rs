//! Moving Average Convergence Divergence (MACD) indicator.
//!
//! MACD is the difference between a fast and a slow exponential moving
//! average (EMA) of a price series. The signal line is an EMA of the MACD
//! line itself, and the histogram is the difference between the two:
//!
//! ```text
//! macd      = ema(fast_period) - ema(slow_period)
//! signal    = ema(macd, signal_period)
//! histogram = macd - signal
//! ```
//!
//! The classic parameters are fast = 12, slow = 26 and signal = 9, which
//! are the defaults provided by [`MacdConfig::default`].
//!
//! Each EMA is seeded with the simple moving average of its first
//! `period` inputs, so the MACD line first becomes available at index
//! `slow_period - 1` and the signal line (and therefore the histogram)
//! at index `slow_period + signal_period - 2`. Earlier positions simply
//! produce no point, or a point whose `signal`/`histogram` are `None`;
//! short or empty inputs never panic.
//!
//! This module is market-agnostic, uses only the standard library, and
//! makes no claim about predictive accuracy: it is a descriptive
//! transform of past prices.

/// Errors returned when a MACD (or EMA) configuration or input is invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacdError {
    /// A period of zero was supplied; every period must be at least 1.
    ZeroPeriod,
    /// The fast period must be strictly smaller than the slow period.
    FastNotLessThanSlow,
    /// The input series contained a NaN or infinite value at `index`.
    NonFiniteValue {
        /// Zero-based position of the offending value in the input.
        index: usize,
    },
}

/// Parameters for the MACD indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacdConfig {
    /// Period of the fast EMA (classic value: 12).
    pub fast_period: usize,
    /// Period of the slow EMA (classic value: 26).
    pub slow_period: usize,
    /// Period of the signal-line EMA over the MACD line (classic: 9).
    pub signal_period: usize,
}

impl Default for MacdConfig {
    fn default() -> Self {
        Self {
            fast_period: 12,
            slow_period: 26,
            signal_period: 9,
        }
    }
}

impl MacdConfig {
    /// Creates a validated configuration.
    ///
    /// Returns [`MacdError::ZeroPeriod`] if any period is zero and
    /// [`MacdError::FastNotLessThanSlow`] if `fast_period >= slow_period`.
    pub fn new(
        fast_period: usize,
        slow_period: usize,
        signal_period: usize,
    ) -> Result<Self, MacdError> {
        let config = Self {
            fast_period,
            slow_period,
            signal_period,
        };
        config.validate()?;
        Ok(config)
    }

    /// Checks that this configuration is usable.
    pub fn validate(&self) -> Result<(), MacdError> {
        if self.fast_period == 0 || self.slow_period == 0 || self.signal_period == 0 {
            return Err(MacdError::ZeroPeriod);
        }
        if self.fast_period >= self.slow_period {
            return Err(MacdError::FastNotLessThanSlow);
        }
        Ok(())
    }

    /// Index of the first input at which the MACD line is defined.
    pub fn first_macd_index(&self) -> usize {
        self.slow_period.saturating_sub(1)
    }

    /// Index of the first input at which signal and histogram are defined.
    pub fn first_signal_index(&self) -> usize {
        self.slow_period
            .saturating_add(self.signal_period)
            .saturating_sub(2)
    }
}

/// One MACD observation, aligned to an input position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MacdPoint {
    /// Zero-based index of the input value this point corresponds to.
    pub index: usize,
    /// MACD line value: fast EMA minus slow EMA.
    pub macd: f64,
    /// Signal line value, once enough MACD values have been seen.
    pub signal: Option<f64>,
    /// Histogram value (`macd - signal`), once the signal line exists.
    pub histogram: Option<f64>,
}

/// The result of running MACD over a whole series.
///
/// Points start at [`MacdConfig::first_macd_index`]; positions before
/// that have no defined MACD value and are omitted.
#[derive(Debug, Clone, PartialEq)]
pub struct MacdSeries {
    /// Points in input order, one per input from the first defined index.
    pub points: Vec<MacdPoint>,
}

impl MacdSeries {
    /// Number of points in the series.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether the series contains no points (input too short).
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// The most recent point, if any.
    pub fn last(&self) -> Option<&MacdPoint> {
        self.points.last()
    }

    /// The most recent point that has a defined signal/histogram, if any.
    pub fn last_with_signal(&self) -> Option<&MacdPoint> {
        self.points
            .iter()
            .rev()
            .find(|point| point.signal.is_some())
    }
}

/// Direction of a MACD/signal crossover between two consecutive points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crossover {
    /// Histogram crossed from non-positive to positive (MACD above signal).
    Bullish,
    /// Histogram crossed from non-negative to negative (MACD below signal).
    Bearish,
    /// No crossover, or either point lacks a histogram value.
    None,
}

/// Streaming exponential moving average state.
///
/// The EMA is seeded with the simple average of the first `period`
/// inputs; before that many inputs have been seen it reports `None`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmaState {
    /// EMA period (number of inputs in the seed average).
    pub period: usize,
    /// Number of finite inputs accepted so far.
    pub count: usize,
    /// Running sum of inputs collected for the seed average.
    pub seed_sum: f64,
    /// Current EMA value, once seeded.
    pub value: Option<f64>,
}

impl EmaState {
    /// Creates an EMA state for `period`.
    ///
    /// Returns [`MacdError::ZeroPeriod`] if `period` is zero.
    pub fn new(period: usize) -> Result<Self, MacdError> {
        if period == 0 {
            return Err(MacdError::ZeroPeriod);
        }
        Ok(Self {
            period,
            count: 0,
            seed_sum: 0.0,
            value: None,
        })
    }

    /// Smoothing factor `2 / (period + 1)`.
    pub fn smoothing_factor(&self) -> f64 {
        2.0 / (self.period as f64 + 1.0)
    }

    /// Whether the EMA has been seeded and now produces values.
    pub fn is_ready(&self) -> bool {
        self.value.is_some()
    }

    /// Feeds one input and returns the EMA value after it, if seeded.
    ///
    /// Non-finite inputs (NaN or infinite) are ignored: the state is
    /// left unchanged and the previous value (possibly `None`) is
    /// returned.
    pub fn update(&mut self, input: f64) -> Option<f64> {
        if !input.is_finite() {
            return self.value;
        }
        match self.value {
            Some(previous) => {
                let k = self.smoothing_factor();
                self.value = Some(previous + k * (input - previous));
            }
            None => {
                self.seed_sum += input;
                if self.count.saturating_add(1) >= self.period {
                    self.value = Some(self.seed_sum / self.period as f64);
                }
            }
        }
        self.count = self.count.saturating_add(1);
        self.value
    }

    /// Resets the state to its freshly constructed form.
    pub fn reset(&mut self) {
        self.count = 0;
        self.seed_sum = 0.0;
        self.value = None;
    }
}

/// Streaming MACD state: feed prices one at a time with
/// [`MacdState::update`]. Results match [`macd_series`] exactly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MacdState {
    /// Configuration this state was created with.
    pub config: MacdConfig,
    /// Fast EMA over the input prices.
    pub fast: EmaState,
    /// Slow EMA over the input prices.
    pub slow: EmaState,
    /// Signal EMA over the MACD line values.
    pub signal: EmaState,
    /// Number of finite inputs accepted so far.
    pub count: usize,
}

impl MacdState {
    /// Creates a streaming MACD state from a validated configuration.
    pub fn new(config: MacdConfig) -> Result<Self, MacdError> {
        config.validate()?;
        Ok(Self {
            config,
            fast: EmaState::new(config.fast_period)?,
            slow: EmaState::new(config.slow_period)?,
            signal: EmaState::new(config.signal_period)?,
            count: 0,
        })
    }

    /// Creates a streaming MACD state with the classic 12/26/9 periods.
    pub fn with_default_config() -> Self {
        // The default configuration is valid by construction.
        Self {
            config: MacdConfig::default(),
            fast: EmaState {
                period: 12,
                count: 0,
                seed_sum: 0.0,
                value: None,
            },
            slow: EmaState {
                period: 26,
                count: 0,
                seed_sum: 0.0,
                value: None,
            },
            signal: EmaState {
                period: 9,
                count: 0,
                seed_sum: 0.0,
                value: None,
            },
            count: 0,
        }
    }

    /// Feeds one price and returns the MACD point for it, once the slow
    /// EMA is seeded; before that it returns `None`.
    ///
    /// Non-finite prices are ignored (state unchanged, `None` returned)
    /// and do not consume an index position.
    pub fn update(&mut self, price: f64) -> Option<MacdPoint> {
        if !price.is_finite() {
            return None;
        }
        let index = self.count;
        self.count = self.count.saturating_add(1);
        // Update both EMAs unconditionally: short-circuiting on the fast
        // EMA would starve the slow EMA of its first seed input.
        let fast = self.fast.update(price);
        let slow = self.slow.update(price);
        let (fast, slow) = match (fast, slow) {
            (Some(fast), Some(slow)) => (fast, slow),
            _ => return None,
        };
        let macd = fast - slow;
        let signal = self.signal.update(macd);
        let histogram = signal.map(|signal_value| macd - signal_value);
        Some(MacdPoint {
            index,
            macd,
            signal,
            histogram,
        })
    }

    /// Resets the state so it can be reused for a fresh series.
    pub fn reset(&mut self) {
        self.fast.reset();
        self.slow.reset();
        self.signal.reset();
        self.count = 0;
    }
}

/// Computes an EMA over `values`, aligned to the input positions.
///
/// Entries before index `period - 1` are `None`. Returns
/// [`MacdError::ZeroPeriod`] for a zero period and
/// [`MacdError::NonFiniteValue`] if any input is NaN or infinite.
pub fn ema_series(values: &[f64], period: usize) -> Result<Vec<Option<f64>>, MacdError> {
    let mut state = EmaState::new(period)?;
    let mut output = Vec::with_capacity(values.len());
    for (index, &value) in values.iter().enumerate() {
        if !value.is_finite() {
            return Err(MacdError::NonFiniteValue { index });
        }
        output.push(state.update(value));
    }
    Ok(output)
}

/// Computes MACD line, signal line and histogram over a price series.
///
/// Points begin at [`MacdConfig::first_macd_index`]; an input shorter
/// than the slow period yields an empty series rather than an error.
/// Returns [`MacdError::NonFiniteValue`] if any input is NaN or
/// infinite, and propagates configuration errors from
/// [`MacdConfig::validate`].
pub fn macd_series(values: &[f64], config: MacdConfig) -> Result<MacdSeries, MacdError> {
    let mut state = MacdState::new(config)?;
    let mut points = Vec::new();
    for (index, &value) in values.iter().enumerate() {
        if !value.is_finite() {
            return Err(MacdError::NonFiniteValue { index });
        }
        if let Some(point) = state.update(value) {
            points.push(point);
        }
    }
    Ok(MacdSeries { points })
}

/// Computes only the most recent MACD point for a price series.
///
/// Returns `Ok(None)` when the series is too short for the slow EMA.
pub fn macd_last(values: &[f64], config: MacdConfig) -> Result<Option<MacdPoint>, MacdError> {
    let series = macd_series(values, config)?;
    Ok(series.points.into_iter().last())
}

/// Detects a MACD/signal crossover between two consecutive points.
///
/// A bullish crossover is a histogram move from non-positive to
/// positive; bearish is the mirror image. If either point has no
/// histogram yet, the result is [`Crossover::None`].
pub fn detect_crossover(previous: &MacdPoint, current: &MacdPoint) -> Crossover {
    match (previous.histogram, current.histogram) {
        (Some(before), Some(after)) if before <= 0.0 && after > 0.0 => Crossover::Bullish,
        (Some(before), Some(after)) if before >= 0.0 && after < 0.0 => Crossover::Bearish,
        _ => Crossover::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}",
        );
    }

    #[test]
    fn default_config_is_classic_12_26_9() {
        let config = MacdConfig::default();
        assert_eq!(config.fast_period, 12);
        assert_eq!(config.slow_period, 26);
        assert_eq!(config.signal_period, 9);
        assert_eq!(config.first_macd_index(), 25);
        assert_eq!(config.first_signal_index(), 33);
        assert!(config.validate().is_ok());
    }

    #[test]
    fn invalid_configs_are_rejected() {
        assert_eq!(MacdConfig::new(0, 26, 9), Err(MacdError::ZeroPeriod));
        assert_eq!(MacdConfig::new(12, 26, 0), Err(MacdError::ZeroPeriod));
        assert_eq!(
            MacdConfig::new(26, 26, 9),
            Err(MacdError::FastNotLessThanSlow),
        );
        assert_eq!(
            MacdConfig::new(30, 26, 9),
            Err(MacdError::FastNotLessThanSlow),
        );
        assert_eq!(EmaState::new(0), Err(MacdError::ZeroPeriod));
    }

    #[test]
    fn empty_and_short_inputs_produce_no_points() {
        let config = MacdConfig::default();
        let empty = macd_series(&[], config).expect("empty input is not an error");
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert!(empty.last().is_none());

        let short = macd_series(&[1.0, 2.0, 3.0], config).expect("short input is ok");
        assert!(short.is_empty());
        assert_eq!(macd_last(&[1.0, 2.0], config), Ok(None));

        let ema = ema_series(&[5.0, 6.0], 3).expect("short ema input is ok");
        assert_eq!(ema, vec![None, None]);
    }

    #[test]
    fn constant_series_has_zero_macd_signal_and_histogram() {
        let config = MacdConfig::new(2, 3, 2).expect("valid config");
        let values = [10.0_f64; 10];
        let series = macd_series(&values, config).expect("finite input");
        // MACD starts at index 2, so 10 inputs give 8 points.
        assert_eq!(series.len(), 8);
        assert_eq!(series.points[0].index, 2);
        assert!(series.points[0].signal.is_none());
        assert!(series.points[0].histogram.is_none());
        let last = series.last().expect("series is non-empty");
        assert_close(last.macd, 0.0);
        assert_close(last.signal.expect("signal is defined"), 0.0);
        assert_close(last.histogram.expect("histogram is defined"), 0.0);
        assert!(series.last_with_signal().is_some());
    }

    #[test]
    fn rising_series_has_positive_macd() {
        let config = MacdConfig::new(2, 4, 2).expect("valid config");
        let values: Vec<f64> = (1..=20).map(|n| n as f64).collect();
        let last = macd_last(&values, config)
            .expect("finite input")
            .expect("series is long enough");
        // The fast EMA tracks the rise more closely than the slow EMA.
        assert!(
            last.macd > 0.0,
            "macd should be positive, got {}",
            last.macd
        );
        let signal = last.signal.expect("signal is defined");
        let histogram = last.histogram.expect("histogram is defined");
        assert_close(histogram, last.macd - signal);
    }

    #[test]
    fn ema_is_seeded_with_simple_average() {
        // Period 3 over 1, 2, 3 seeds at 2.0; k = 0.5, so the next
        // input 4.0 moves the EMA to 2.0 + 0.5 * (4.0 - 2.0) = 3.0.
        let ema = ema_series(&[1.0, 2.0, 3.0, 4.0], 3).expect("finite input");
        assert_eq!(ema[0], None);
        assert_eq!(ema[1], None);
        assert_close(ema[2].expect("seeded"), 2.0);
        assert_close(ema[3].expect("seeded"), 3.0);
    }

    #[test]
    fn streaming_matches_batch() {
        let config = MacdConfig::new(3, 6, 3).expect("valid config");
        let values = [
            10.0, 11.0, 10.5, 12.0, 13.0, 12.5, 14.0, 15.0, 14.5, 16.0, 17.0, 16.5,
        ];
        let batch = macd_series(&values, config).expect("finite input");
        let mut state = MacdState::new(config).expect("valid config");
        let streamed: Vec<MacdPoint> = values
            .iter()
            .filter_map(|&price| state.update(price))
            .collect();
        assert_eq!(streamed.len(), batch.len());
        for (streamed_point, batch_point) in streamed.iter().zip(batch.points.iter()) {
            assert_eq!(streamed_point.index, batch_point.index);
            assert_close(streamed_point.macd, batch_point.macd);
            match (streamed_point.signal, batch_point.signal) {
                (Some(a), Some(b)) => assert_close(a, b),
                (None, None) => {}
                other => panic!("signal mismatch: {other:?}"),
            }
        }
        state.reset();
        assert_eq!(state.count, 0);
        assert!(state.update(10.0).is_none());
    }

    #[test]
    fn non_finite_inputs_are_reported_or_ignored() {
        let config = MacdConfig::new(2, 3, 2).expect("valid config");
        assert_eq!(
            macd_series(&[1.0, f64::NAN, 3.0], config),
            Err(MacdError::NonFiniteValue { index: 1 }),
        );
        assert_eq!(
            ema_series(&[1.0, f64::INFINITY], 2),
            Err(MacdError::NonFiniteValue { index: 1 }),
        );
        let mut state = MacdState::new(config).expect("valid config");
        assert!(state.update(f64::NAN).is_none());
        assert_eq!(state.count, 0);
    }

    #[test]
    fn crossover_detection_uses_histogram_sign() {
        let point = |histogram: Option<f64>| MacdPoint {
            index: 0,
            macd: 0.0,
            signal: histogram.map(|value| -value),
            histogram,
        };
        assert_eq!(
            detect_crossover(&point(Some(-0.5)), &point(Some(0.25))),
            Crossover::Bullish,
        );
        assert_eq!(
            detect_crossover(&point(Some(0.5)), &point(Some(-0.25))),
            Crossover::Bearish,
        );
        assert_eq!(
            detect_crossover(&point(Some(0.5)), &point(Some(0.25))),
            Crossover::None,
        );
        assert_eq!(
            detect_crossover(&point(None), &point(Some(0.25))),
            Crossover::None,
        );
    }
}
