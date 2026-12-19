//! Trend filter based on the slope of a simple moving average (MA).
//!
//! A trend filter answers one narrow question: is the prevailing trend
//! currently pointing up, down, or nowhere clearly enough to act on?
//! It does so by computing a simple moving average of closing prices and
//! measuring how that average has moved over a lookback window.
//!
//! The slope is normalised by the older MA value, so it is expressed as a
//! relative change (for example `0.01` means the MA rose by about 1% over
//! the lookback). Normalisation keeps the threshold meaningful across
//! instruments with very different price levels.
//!
//! This module is market-agnostic and standalone: it works on plain
//! `f64` price slices, performs no I/O, and makes no claim about future
//! prices. A rising MA slope describes the recent past only; whether a
//! strategy should trade with, against, or independently of that slope
//! is a decision for the caller, ideally validated by backtesting and
//! paper trading before any live use.

/// Direction implied by the moving-average slope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrendDirection {
    /// The MA slope is above the configured positive threshold.
    Up,
    /// The MA slope is below the configured negative threshold.
    Down,
    /// The MA slope is within the flat band around zero.
    Flat,
    /// Not enough valid data to compute a slope.
    InsufficientData,
}

impl TrendDirection {
    /// Returns `true` when the trend is [`TrendDirection::Up`].
    pub fn is_up(self) -> bool {
        matches!(self, TrendDirection::Up)
    }

    /// Returns `true` when the trend is [`TrendDirection::Down`].
    pub fn is_down(self) -> bool {
        matches!(self, TrendDirection::Down)
    }

    /// Returns `true` when the trend is [`TrendDirection::Flat`].
    pub fn is_flat(self) -> bool {
        matches!(self, TrendDirection::Flat)
    }

    /// Returns a short lowercase label: `"up"`, `"down"`, `"flat"`, or
    /// `"insufficient_data"`.
    pub fn label(self) -> &'static str {
        match self {
            TrendDirection::Up => "up",
            TrendDirection::Down => "down",
            TrendDirection::Flat => "flat",
            TrendDirection::InsufficientData => "insufficient_data",
        }
    }
}

/// Which side of a trade a caller is considering.
///
/// Used by [`TrendFilter::allows`] to express the common "trade only
/// with the trend" rule without this module knowing anything about
/// orders, positions, or venues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TradeSide {
    /// A long (buy / hold-long) intention.
    Long,
    /// A short (sell / hold-short) intention.
    Short,
}

/// Configuration for [`TrendFilter`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrendFilterConfig {
    /// Number of prices in each moving-average window. Must be at
    /// least 1; `0` is treated as invalid and yields
    /// [`TrendDirection::InsufficientData`].
    pub ma_period: usize,
    /// How many bars back the older MA value is taken from when
    /// measuring the slope. Must be at least 1.
    pub slope_lookback: usize,
    /// Minimum absolute relative slope required to call the trend
    /// `Up` or `Down`. Slopes whose magnitude is at or below this
    /// value are `Flat`. Negative or non-finite values are treated
    /// as `0.0`.
    pub min_slope: f64,
}

impl Default for TrendFilterConfig {
    fn default() -> Self {
        TrendFilterConfig {
            ma_period: 50,
            slope_lookback: 10,
            min_slope: 0.001,
        }
    }
}

impl TrendFilterConfig {
    /// Creates a configuration, returning `None` if `ma_period` or
    /// `slope_lookback` is zero, or if `min_slope` is negative or
    /// non-finite.
    pub fn new(ma_period: usize, slope_lookback: usize, min_slope: f64) -> Option<Self> {
        if ma_period == 0 || slope_lookback == 0 {
            return None;
        }
        if !min_slope.is_finite() || min_slope < 0.0 {
            return None;
        }
        Some(TrendFilterConfig {
            ma_period,
            slope_lookback,
            min_slope,
        })
    }

    /// Number of prices required before a slope can be computed:
    /// `ma_period + slope_lookback`, saturating on overflow.
    pub fn required_len(&self) -> usize {
        self.ma_period.saturating_add(self.slope_lookback)
    }

    /// Returns `true` when this configuration can produce a slope.
    pub fn is_valid(&self) -> bool {
        self.ma_period > 0
            && self.slope_lookback > 0
            && self.min_slope.is_finite()
            && self.min_slope >= 0.0
    }
}

/// Full result of evaluating the trend filter on a price series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrendReading {
    /// Classified trend direction.
    pub direction: TrendDirection,
    /// Most recent MA value, when computable.
    pub ma_current: Option<f64>,
    /// MA value `slope_lookback` bars earlier, when computable.
    pub ma_previous: Option<f64>,
    /// Absolute slope per bar: `(ma_current - ma_previous) / lookback`.
    pub slope_per_bar: Option<f64>,
    /// Relative slope over the whole lookback:
    /// `(ma_current - ma_previous) / ma_previous`. This is the value
    /// compared against `min_slope`.
    pub relative_slope: Option<f64>,
}

impl TrendReading {
    /// A reading with no computable values.
    pub fn insufficient() -> Self {
        TrendReading {
            direction: TrendDirection::InsufficientData,
            ma_current: None,
            ma_previous: None,
            slope_per_bar: None,
            relative_slope: None,
        }
    }
}

/// Computes the simple moving average of the last `period` values in
/// `prices`.
///
/// Returns `None` when `period` is zero, when fewer than `period`
/// prices are available, or when any value in the window is
/// non-finite.
pub fn sma_last(prices: &[f64], period: usize) -> Option<f64> {
    if period == 0 || prices.len() < period {
        return None;
    }
    let start = prices.len() - period;
    sma_window(&prices[start..])
}

/// Computes the simple moving average ending `offset` bars before the
/// end of `prices` (an `offset` of `0` is the same as [`sma_last`]).
///
/// Returns `None` when the window would start before the slice, when
/// `period` is zero, or when any value in the window is non-finite.
pub fn sma_at_offset(prices: &[f64], period: usize, offset: usize) -> Option<f64> {
    if period == 0 {
        return None;
    }
    let end = prices.len().checked_sub(offset)?;
    if end < period {
        return None;
    }
    sma_window(&prices[end - period..end])
}

/// Mean of a non-empty window, or `None` if it is empty or contains a
/// non-finite value.
pub fn sma_window(window: &[f64]) -> Option<f64> {
    if window.is_empty() {
        return None;
    }
    let mut sum = 0.0_f64;
    for &value in window {
        if !value.is_finite() {
            return None;
        }
        sum += value;
    }
    let mean = sum / window.len() as f64;
    if mean.is_finite() {
        Some(mean)
    } else {
        None
    }
}

/// Classifies a relative slope against a flat-band threshold.
///
/// Slopes strictly greater than `min_slope` are `Up`, slopes strictly
/// less than `-min_slope` are `Down`, and everything in between
/// (including exactly on the boundary) is `Flat`. A non-finite slope
/// yields [`TrendDirection::InsufficientData`]; a negative or
/// non-finite threshold is treated as `0.0`.
pub fn classify_slope(relative_slope: f64, min_slope: f64) -> TrendDirection {
    if !relative_slope.is_finite() {
        return TrendDirection::InsufficientData;
    }
    let threshold = if min_slope.is_finite() && min_slope > 0.0 {
        min_slope
    } else {
        0.0
    };
    if relative_slope > threshold {
        TrendDirection::Up
    } else if relative_slope < -threshold {
        TrendDirection::Down
    } else {
        TrendDirection::Flat
    }
}

/// A trend filter holding its configuration.
///
/// Construct with [`TrendFilter::new`] or [`TrendFilter::default`],
/// then call [`TrendFilter::evaluate`] on a chronological slice of
/// closing prices (oldest first, newest last).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TrendFilter {
    /// The configuration used by this filter.
    pub config: TrendFilterConfig,
}

impl TrendFilter {
    /// Creates a filter from `config`.
    pub fn new(config: TrendFilterConfig) -> Self {
        TrendFilter { config }
    }

    /// Creates a filter from raw parameters, returning `None` for an
    /// invalid combination. See [`TrendFilterConfig::new`].
    pub fn with_params(ma_period: usize, slope_lookback: usize, min_slope: f64) -> Option<Self> {
        TrendFilterConfig::new(ma_period, slope_lookback, min_slope).map(TrendFilter::new)
    }

    /// Evaluates the trend on `prices` (oldest first, newest last).
    ///
    /// Never panics: empty, short, or non-finite input produces a
    /// [`TrendDirection::InsufficientData`] reading. A previous MA of
    /// exactly zero also yields `InsufficientData`, because a relative
    /// slope cannot be formed from it.
    pub fn evaluate(&self, prices: &[f64]) -> TrendReading {
        if !self.config.is_valid() || prices.len() < self.config.required_len() {
            return TrendReading::insufficient();
        }
        let ma_current = match sma_last(prices, self.config.ma_period) {
            Some(value) => value,
            None => return TrendReading::insufficient(),
        };
        let ma_previous =
            match sma_at_offset(prices, self.config.ma_period, self.config.slope_lookback) {
                Some(value) => value,
                None => return TrendReading::insufficient(),
            };
        if ma_previous == 0.0 {
            return TrendReading {
                direction: TrendDirection::InsufficientData,
                ma_current: Some(ma_current),
                ma_previous: Some(ma_previous),
                slope_per_bar: None,
                relative_slope: None,
            };
        }
        let delta = ma_current - ma_previous;
        let slope_per_bar = delta / self.config.slope_lookback as f64;
        let relative_slope = delta / ma_previous;
        TrendReading {
            direction: classify_slope(relative_slope, self.config.min_slope),
            ma_current: Some(ma_current),
            ma_previous: Some(ma_previous),
            slope_per_bar: Some(slope_per_bar),
            relative_slope: Some(relative_slope),
        }
    }

    /// Convenience wrapper returning only the direction.
    pub fn direction(&self, prices: &[f64]) -> TrendDirection {
        self.evaluate(prices).direction
    }

    /// Returns `true` when a trade on `side` agrees with the trend in
    /// `prices`: long in an uptrend, short in a downtrend.
    ///
    /// `Flat` and `InsufficientData` allow neither side. This is the
    /// strict "trade only with the trend" rule; callers wanting a
    /// looser rule (for example, allowing longs whenever the trend is
    /// not down) should match on [`TrendFilter::direction`] directly.
    pub fn allows(&self, prices: &[f64], side: TradeSide) -> bool {
        match (self.direction(prices), side) {
            (TrendDirection::Up, TradeSide::Long) => true,
            (TrendDirection::Down, TradeSide::Short) => true,
            _ => false,
        }
    }

    /// Evaluates the filter at every index of `prices` where enough
    /// history exists, returning one reading per input price.
    ///
    /// Readings for indices before `required_len() - 1` are
    /// `InsufficientData`. This is a straightforward O(n * period)
    /// scan, intended for backtests over modest series; it allocates
    /// one [`TrendReading`] per price.
    pub fn evaluate_series(&self, prices: &[f64]) -> Vec<TrendReading> {
        let mut readings = Vec::with_capacity(prices.len());
        for end in 1..=prices.len() {
            readings.push(self.evaluate(&prices[..end]));
        }
        readings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    fn rising(count: usize) -> Vec<f64> {
        (0..count).map(|i| 100.0 + i as f64).collect()
    }

    fn falling(count: usize) -> Vec<f64> {
        (0..count).map(|i| 200.0 - i as f64).collect()
    }

    #[test]
    fn rising_prices_are_up_and_allow_long_only() {
        let filter = TrendFilter::with_params(5, 5, 0.001).expect("valid params");
        let prices = rising(20);
        let reading = filter.evaluate(&prices);
        assert_eq!(reading.direction, TrendDirection::Up);
        assert!(reading.direction.is_up());
        assert_eq!(reading.direction.label(), "up");
        // Last 5 prices are 115..=119 (mean 117); 5 bars earlier the
        // window is 110..=114 (mean 112).
        assert!(approx(reading.ma_current.expect("ma"), 117.0));
        assert!(approx(reading.ma_previous.expect("ma"), 112.0));
        assert!(approx(reading.slope_per_bar.expect("slope"), 1.0));
        assert!(approx(reading.relative_slope.expect("slope"), 5.0 / 112.0));
        assert!(filter.allows(&prices, TradeSide::Long));
        assert!(!filter.allows(&prices, TradeSide::Short));
    }

    #[test]
    fn falling_prices_are_down_and_allow_short_only() {
        let filter = TrendFilter::with_params(5, 5, 0.001).expect("valid params");
        let prices = falling(20);
        let reading = filter.evaluate(&prices);
        assert_eq!(reading.direction, TrendDirection::Down);
        assert!(reading.direction.is_down());
        assert!(reading.slope_per_bar.expect("slope") < 0.0);
        assert!(filter.allows(&prices, TradeSide::Short));
        assert!(!filter.allows(&prices, TradeSide::Long));
    }

    #[test]
    fn constant_prices_are_flat_and_allow_neither_side() {
        let filter = TrendFilter::with_params(4, 3, 0.001).expect("valid params");
        let prices = vec![50.0; 12];
        let reading = filter.evaluate(&prices);
        assert_eq!(reading.direction, TrendDirection::Flat);
        assert!(reading.direction.is_flat());
        assert!(approx(reading.relative_slope.expect("slope"), 0.0));
        assert!(!filter.allows(&prices, TradeSide::Long));
        assert!(!filter.allows(&prices, TradeSide::Short));
    }

    #[test]
    fn small_slope_inside_flat_band_is_flat() {
        // MA rises by 0.1% over the lookback but the threshold is 1%.
        let filter = TrendFilter::with_params(2, 2, 0.01).expect("valid params");
        let prices = vec![100.0, 100.0, 100.1, 100.1];
        assert_eq!(filter.direction(&prices), TrendDirection::Flat);
        // The same move clears a 0.05% threshold.
        let sensitive = TrendFilter::with_params(2, 2, 0.0005).expect("valid params");
        assert_eq!(sensitive.direction(&prices), TrendDirection::Up);
    }

    #[test]
    fn empty_and_short_inputs_are_insufficient() {
        let filter = TrendFilter::with_params(5, 5, 0.001).expect("valid params");
        assert_eq!(filter.direction(&[]), TrendDirection::InsufficientData);
        assert_eq!(
            filter.direction(&rising(9)),
            TrendDirection::InsufficientData
        );
        // Exactly ma_period + slope_lookback prices is enough.
        assert_eq!(filter.direction(&rising(10)), TrendDirection::Up);
        let reading = filter.evaluate(&[]);
        assert!(reading.ma_current.is_none());
        assert!(reading.relative_slope.is_none());
    }

    #[test]
    fn non_finite_and_zero_inputs_do_not_panic() {
        let filter = TrendFilter::with_params(3, 2, 0.0).expect("valid params");
        let with_nan = vec![1.0, 2.0, f64::NAN, 4.0, 5.0];
        assert_eq!(
            filter.direction(&with_nan),
            TrendDirection::InsufficientData
        );
        let with_inf = vec![1.0, 2.0, 3.0, f64::INFINITY, 5.0];
        assert_eq!(
            filter.direction(&with_inf),
            TrendDirection::InsufficientData
        );
        // Previous MA of zero cannot form a relative slope.
        let zeros_then_rise = vec![0.0, 0.0, 0.0, 1.0, 2.0];
        let reading = filter.evaluate(&zeros_then_rise);
        assert_eq!(reading.direction, TrendDirection::InsufficientData);
        assert!(approx(reading.ma_previous.expect("ma"), 0.0));
    }

    #[test]
    fn invalid_configuration_is_rejected() {
        assert!(TrendFilterConfig::new(0, 5, 0.001).is_none());
        assert!(TrendFilterConfig::new(5, 0, 0.001).is_none());
        assert!(TrendFilterConfig::new(5, 5, -0.1).is_none());
        assert!(TrendFilterConfig::new(5, 5, f64::NAN).is_none());
        assert!(TrendFilter::with_params(0, 0, 0.0).is_none());
        // A hand-built invalid config evaluates safely.
        let broken = TrendFilter::new(TrendFilterConfig {
            ma_period: 0,
            slope_lookback: 0,
            min_slope: -1.0,
        });
        assert!(!broken.config.is_valid());
        assert_eq!(
            broken.direction(&rising(100)),
            TrendDirection::InsufficientData
        );
    }

    #[test]
    fn classify_slope_boundaries() {
        assert_eq!(classify_slope(0.02, 0.01), TrendDirection::Up);
        assert_eq!(classify_slope(-0.02, 0.01), TrendDirection::Down);
        // Exactly on the boundary is still flat.
        assert_eq!(classify_slope(0.01, 0.01), TrendDirection::Flat);
        assert_eq!(classify_slope(-0.01, 0.01), TrendDirection::Flat);
        assert_eq!(classify_slope(0.0, 0.0), TrendDirection::Flat);
        assert_eq!(
            classify_slope(f64::NAN, 0.01),
            TrendDirection::InsufficientData
        );
    }

    #[test]
    fn sma_helpers_handle_edges() {
        let prices = vec![1.0, 2.0, 3.0, 4.0];
        assert!(approx(sma_last(&prices, 2).expect("sma"), 3.5));
        assert!(approx(sma_at_offset(&prices, 2, 2).expect("sma"), 1.5));
        assert!(sma_last(&prices, 0).is_none());
        assert!(sma_last(&prices, 5).is_none());
        assert!(sma_at_offset(&prices, 2, 3).is_none());
        assert!(sma_last(&[], 1).is_none());
    }

    #[test]
    fn evaluate_series_aligns_with_prices() {
        let filter = TrendFilter::with_params(3, 2, 0.0).expect("valid params");
        let prices = rising(8);
        let readings = filter.evaluate_series(&prices);
        assert_eq!(readings.len(), prices.len());
        // First required_len() - 1 = 4 readings lack history.
        for reading in &readings[..4] {
            assert_eq!(reading.direction, TrendDirection::InsufficientData);
        }
        for reading in &readings[4..] {
            assert_eq!(reading.direction, TrendDirection::Up);
        }
        assert!(filter.evaluate_series(&[]).is_empty());
    }

    #[test]
    fn default_config_is_valid() {
        let config = TrendFilterConfig::default();
        assert!(config.is_valid());
        assert_eq!(config.required_len(), 60);
        let filter = TrendFilter::default();
        assert_eq!(
            filter.direction(&rising(59)),
            TrendDirection::InsufficientData
        );
        assert_eq!(filter.direction(&rising(60)), TrendDirection::Up);
    }
}
