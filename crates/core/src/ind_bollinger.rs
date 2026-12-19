//! Bollinger Bands indicator.
//!
//! A Bollinger Band set consists of a simple moving average (the middle
//! band) plus upper and lower bands placed a configurable number of
//! population standard deviations away from that average:
//!
//! ```text
//! middle = SMA(prices, period)
//! upper  = middle + multiplier * population_std_dev(prices, period)
//! lower  = middle - multiplier * population_std_dev(prices, period)
//! ```
//!
//! The conventional parameters are a period of 20 and a multiplier of 2.0,
//! exposed through [`BollingerConfig::default`]. This module is purely
//! computational: it performs no I/O, makes no network calls, and makes no
//! claim about future prices. Bands describe the dispersion of the input
//! window only.
//!
//! All functions handle empty or too-short inputs without panicking,
//! returning `None` entries (or `None` overall) where a full window is not
//! available. Windows containing non-finite values (`NaN` or infinities)
//! also produce `None` rather than propagating non-finite bands.

/// Default look-back period, the conventional Bollinger Bands setting.
pub const DEFAULT_PERIOD: usize = 20;

/// Default standard-deviation multiplier, the conventional setting.
pub const DEFAULT_MULTIPLIER: f64 = 2.0;

/// Configuration for a Bollinger Bands calculation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BollingerConfig {
    /// Number of prices in each window. Must be at least 1.
    pub period: usize,
    /// Number of standard deviations between the middle band and each
    /// outer band. Must be finite and non-negative.
    pub multiplier: f64,
}

impl BollingerConfig {
    /// Creates a configuration, returning `None` if `period` is zero or
    /// `multiplier` is negative or non-finite.
    pub fn new(period: usize, multiplier: f64) -> Option<Self> {
        if period == 0 || !multiplier.is_finite() || multiplier < 0.0 {
            return None;
        }
        Some(Self { period, multiplier })
    }

    /// Returns `true` when this configuration can be used for a calculation.
    ///
    /// This matters because the fields are public, so a configuration can
    /// be constructed directly without going through [`BollingerConfig::new`].
    pub fn is_valid(&self) -> bool {
        self.period > 0 && self.multiplier.is_finite() && self.multiplier >= 0.0
    }
}

impl Default for BollingerConfig {
    fn default() -> Self {
        Self {
            period: DEFAULT_PERIOD,
            multiplier: DEFAULT_MULTIPLIER,
        }
    }
}

/// One set of Bollinger Bands for a single window, plus derived measures
/// for the price that closed that window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BollingerBand {
    /// Simple moving average of the window.
    pub middle: f64,
    /// `middle + multiplier * std_dev`.
    pub upper: f64,
    /// `middle - multiplier * std_dev`.
    pub lower: f64,
    /// Population standard deviation of the window.
    pub std_dev: f64,
    /// Relative band width, `(upper - lower) / middle`.
    ///
    /// This is `0.0` when the bands collapse onto the middle band. When
    /// the middle band is exactly zero but the bands have width, the
    /// ratio is undefined and this field is `f64::INFINITY`.
    pub bandwidth: f64,
    /// Where the window's closing price sits within the bands:
    /// `(price - lower) / (upper - lower)`.
    ///
    /// `0.0` is the lower band, `0.5` is the middle band, and `1.0` is
    /// the upper band; values outside `0.0..=1.0` mean the price closed
    /// outside the bands. This is `None` when the bands have zero width,
    /// because the ratio is then undefined.
    pub percent_b: Option<f64>,
}

impl BollingerBand {
    /// Distance between the upper and lower bands.
    pub fn width(&self) -> f64 {
        self.upper - self.lower
    }

    /// Computes `%B` for an arbitrary `price` against these bands.
    ///
    /// Returns `None` when `price` is non-finite or the bands have zero
    /// (or non-finite) width.
    pub fn percent_b_for(&self, price: f64) -> Option<f64> {
        let width = self.width();
        if !price.is_finite() || !width.is_finite() || width <= 0.0 {
            return None;
        }
        Some((price - self.lower) / width)
    }

    /// Returns `true` when `price` lies between the lower and upper bands,
    /// inclusive. Non-finite prices are never contained.
    pub fn contains(&self, price: f64) -> bool {
        price.is_finite() && price >= self.lower && price <= self.upper
    }

    /// Classifies `price` relative to these bands.
    ///
    /// A non-finite price classifies as [`BandPosition::Outside`], since it
    /// cannot be shown to lie within any part of the bands.
    pub fn position(&self, price: f64) -> BandPosition {
        if !price.is_finite() || price < self.lower || price > self.upper {
            return BandPosition::Outside;
        }
        if price < self.middle {
            BandPosition::LowerHalf
        } else if price > self.middle {
            BandPosition::UpperHalf
        } else {
            BandPosition::OnMiddle
        }
    }
}

/// Where a price sits relative to a [`BollingerBand`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BandPosition {
    /// Strictly below the lower band or strictly above the upper band,
    /// or non-finite.
    Outside,
    /// At or above the lower band and below the middle band.
    LowerHalf,
    /// Exactly on the middle band.
    OnMiddle,
    /// Above the middle band and at or below the upper band.
    UpperHalf,
}

/// Computes the simple moving average of `values`.
///
/// Returns `None` for an empty slice or when any value is non-finite.
pub fn mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() || values.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let mut sum = 0.0_f64;
    for value in values {
        sum += value;
    }
    let average = sum / values.len() as f64;
    if average.is_finite() {
        Some(average)
    } else {
        None
    }
}

/// Computes the population standard deviation of `values`.
///
/// Bollinger Bands conventionally use the population form (dividing by
/// `n`, not `n - 1`), because the window is treated as the complete set
/// of observations. Returns `None` for an empty slice or when any value
/// is non-finite. A single value has a standard deviation of `0.0`.
pub fn population_std_dev(values: &[f64]) -> Option<f64> {
    let average = mean(values)?;
    let mut squared_sum = 0.0_f64;
    for value in values {
        let deviation = value - average;
        squared_sum += deviation * deviation;
    }
    let variance = squared_sum / values.len() as f64;
    if variance.is_finite() && variance >= 0.0 {
        Some(variance.sqrt())
    } else {
        None
    }
}

/// Computes the bands for one exact window of prices.
///
/// `window` is used in full, so its length is the period. Returns `None`
/// when the window is empty, contains a non-finite value, or
/// `multiplier` is negative or non-finite. The closing price used for
/// [`BollingerBand::percent_b`] is the last value in `window`.
pub fn band_for_window(window: &[f64], multiplier: f64) -> Option<BollingerBand> {
    if window.is_empty() || !multiplier.is_finite() || multiplier < 0.0 {
        return None;
    }
    let middle = mean(window)?;
    let std_dev = population_std_dev(window)?;
    let offset = multiplier * std_dev;
    let upper = middle + offset;
    let lower = middle - offset;
    if !upper.is_finite() || !lower.is_finite() {
        return None;
    }
    let width = upper - lower;
    let bandwidth = if width <= 0.0 {
        0.0
    } else if middle != 0.0 {
        width / middle
    } else {
        f64::INFINITY
    };
    let closing_price = *window.last()?;
    let percent_b = if width > 0.0 {
        Some((closing_price - lower) / width)
    } else {
        None
    };
    Some(BollingerBand {
        middle,
        upper,
        lower,
        std_dev,
        bandwidth,
        percent_b,
    })
}

/// Computes Bollinger Bands for every position in `prices`.
///
/// The returned vector has the same length as `prices`. Entry `i` is
/// `Some` only once a full window of `config.period` prices ending at
/// `i` is available and finite; earlier entries, and windows containing
/// a non-finite price, are `None`. An invalid configuration yields an
/// all-`None` vector of the same length as `prices`.
///
/// Each window is evaluated with a two-pass mean/variance calculation.
/// That is `O(n * period)`, but it avoids the catastrophic cancellation
/// that a rolling sum-of-squares can suffer with large prices, which is
/// the right trade-off for a correctness-first foundation module.
pub fn bollinger_bands(prices: &[f64], config: BollingerConfig) -> Vec<Option<BollingerBand>> {
    let mut bands = Vec::with_capacity(prices.len());
    if !config.is_valid() {
        bands.resize(prices.len(), None);
        return bands;
    }
    for end in 0..prices.len() {
        // `end + 1` is the number of prices up to and including `end`.
        let available = match end.checked_add(1) {
            Some(count) => count,
            None => {
                bands.push(None);
                continue;
            }
        };
        if available < config.period {
            bands.push(None);
            continue;
        }
        let start = available - config.period;
        bands.push(band_for_window(
            &prices[start..available],
            config.multiplier,
        ));
    }
    bands
}

/// Computes only the most recent Bollinger Bands for `prices`.
///
/// Equivalent to the last entry of [`bollinger_bands`], without building
/// the full series. Returns `None` when fewer than `config.period`
/// prices are available, the final window contains a non-finite value,
/// or the configuration is invalid.
pub fn latest_band(prices: &[f64], config: BollingerConfig) -> Option<BollingerBand> {
    if !config.is_valid() || prices.len() < config.period {
        return None;
    }
    let start = prices.len() - config.period;
    band_for_window(&prices[start..], config.multiplier)
}

/// Stateful convenience wrapper holding a validated [`BollingerConfig`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BollingerBands {
    /// The configuration used for every calculation.
    pub config: BollingerConfig,
}

impl BollingerBands {
    /// Creates an indicator, returning `None` for an invalid period or
    /// multiplier (see [`BollingerConfig::new`]).
    pub fn new(period: usize, multiplier: f64) -> Option<Self> {
        BollingerConfig::new(period, multiplier).map(|config| Self { config })
    }

    /// Computes the full band series for `prices`; see [`bollinger_bands`].
    pub fn calculate(&self, prices: &[f64]) -> Vec<Option<BollingerBand>> {
        bollinger_bands(prices, self.config)
    }

    /// Computes the most recent bands for `prices`; see [`latest_band`].
    pub fn latest(&self, prices: &[f64]) -> Option<BollingerBand> {
        latest_band(prices, self.config)
    }
}

impl Default for BollingerBands {
    fn default() -> Self {
        Self {
            config: BollingerConfig::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPSILON: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPSILON,
            "expected {expected}, got {actual}",
        );
    }

    #[test]
    fn known_window_matches_hand_calculation() {
        // Mean of 1..=5 is 3; population variance is 2, so the standard
        // deviation is sqrt(2) and a 2x offset is about 2.82842712474619.
        let band = band_for_window(&[1.0, 2.0, 3.0, 4.0, 5.0], 2.0).expect("valid window");
        assert_close(band.middle, 3.0);
        assert_close(band.std_dev, std::f64::consts::SQRT_2);
        assert_close(band.upper, 3.0 + 2.0 * std::f64::consts::SQRT_2);
        assert_close(band.lower, 3.0 - 2.0 * std::f64::consts::SQRT_2);
        assert_close(band.width(), 4.0 * std::f64::consts::SQRT_2);
        assert_close(band.bandwidth, band.width() / 3.0);
        let percent_b = band.percent_b.expect("non-zero width");
        assert_close(percent_b, (5.0 - band.lower) / band.width());
        assert!(percent_b > 0.5 && percent_b < 1.0);
    }

    #[test]
    fn constant_prices_collapse_the_bands() {
        let prices = [42.0; 25];
        let band = latest_band(&prices, BollingerConfig::default()).expect("enough prices");
        assert_close(band.middle, 42.0);
        assert_close(band.upper, 42.0);
        assert_close(band.lower, 42.0);
        assert_close(band.std_dev, 0.0);
        assert_close(band.bandwidth, 0.0);
        assert!(band.percent_b.is_none());
        assert!(band.percent_b_for(42.0).is_none());
        assert!(band.contains(42.0));
        assert_eq!(band.position(42.0), BandPosition::OnMiddle);
        assert_eq!(band.position(43.0), BandPosition::Outside);
    }

    #[test]
    fn series_aligns_with_input_and_waits_for_a_full_window() {
        let prices = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let config = BollingerConfig::new(3, 2.0).expect("valid config");
        let bands = bollinger_bands(&prices, config);
        assert_eq!(bands.len(), prices.len());
        assert!(bands[0].is_none());
        assert!(bands[1].is_none());
        for entry in &bands[2..] {
            assert!(entry.is_some());
        }
        // Window [1, 2, 3]: mean 2, population std dev sqrt(2/3).
        let first = bands[2].expect("first full window");
        assert_close(first.middle, 2.0);
        assert_close(first.std_dev, (2.0_f64 / 3.0).sqrt());
        // The latest band must agree with the last series entry.
        let latest = latest_band(&prices, config).expect("enough prices");
        let last = bands[bands.len() - 1].expect("last window");
        assert_close(latest.middle, last.middle);
        assert_close(latest.upper, last.upper);
        assert_close(latest.lower, last.lower);
    }

    #[test]
    fn empty_short_and_invalid_inputs_do_not_panic() {
        let config = BollingerConfig::default();
        assert!(bollinger_bands(&[], config).is_empty());
        assert!(latest_band(&[], config).is_none());
        assert!(latest_band(&[1.0, 2.0], config).is_none());
        assert!(band_for_window(&[], 2.0).is_none());
        assert!(mean(&[]).is_none());
        assert!(population_std_dev(&[]).is_none());
        assert!(BollingerConfig::new(0, 2.0).is_none());
        assert!(BollingerConfig::new(20, -1.0).is_none());
        assert!(BollingerConfig::new(20, f64::NAN).is_none());
        assert!(BollingerBands::new(0, 2.0).is_none());

        // A directly constructed invalid config yields all-None output.
        let invalid = BollingerConfig {
            period: 0,
            multiplier: 2.0,
        };
        let bands = bollinger_bands(&[1.0, 2.0, 3.0], invalid);
        assert_eq!(bands.len(), 3);
        assert!(bands.iter().all(|entry| entry.is_none()));
        assert!(latest_band(&[1.0, 2.0, 3.0], invalid).is_none());
    }

    #[test]
    fn non_finite_prices_poison_only_their_window() {
        let prices = [1.0, 2.0, f64::NAN, 4.0, 5.0, 6.0];
        let config = BollingerConfig::new(3, 2.0).expect("valid config");
        let bands = bollinger_bands(&prices, config);
        // Every 3-price window that includes index 2 is None; the final
        // window [4, 5, 6] is clean again.
        assert!(bands[2].is_none());
        assert!(bands[3].is_none());
        assert!(bands[4].is_none());
        let last = bands[5].expect("clean final window");
        assert_close(last.middle, 5.0);
        assert!(band_for_window(&[1.0, f64::INFINITY], 2.0).is_none());
        assert!(mean(&[1.0, f64::NAN]).is_none());
    }

    #[test]
    fn position_and_percent_b_classify_prices() {
        let band = band_for_window(&[10.0, 12.0, 14.0], 1.0).expect("valid window");
        assert_close(band.middle, 12.0);
        assert_eq!(band.position(band.lower), BandPosition::LowerHalf);
        assert_eq!(band.position(12.0), BandPosition::OnMiddle);
        assert_eq!(band.position(band.upper), BandPosition::UpperHalf);
        assert_eq!(band.position(band.upper + 1.0), BandPosition::Outside);
        assert_eq!(band.position(f64::NAN), BandPosition::Outside);
        assert!(band.contains(band.lower));
        assert!(band.contains(band.upper));
        assert!(!band.contains(band.upper + 1.0));
        let at_middle = band.percent_b_for(12.0).expect("non-zero width");
        assert_close(at_middle, 0.5);
        let at_upper = band.percent_b_for(band.upper).expect("non-zero width");
        assert_close(at_upper, 1.0);
        assert!(band.percent_b_for(f64::INFINITY).is_none());
    }

    #[test]
    fn wrapper_and_defaults_use_conventional_parameters() {
        let indicator = BollingerBands::default();
        assert_eq!(indicator.config.period, DEFAULT_PERIOD);
        assert_close(indicator.config.multiplier, DEFAULT_MULTIPLIER);
        let prices: Vec<f64> = (1..=20).map(|value| value as f64).collect();
        let series = indicator.calculate(&prices);
        assert_eq!(series.len(), 20);
        assert!(series[18].is_none());
        let only = series[19].expect("one full default window");
        assert_close(only.middle, 10.5);
        let latest = indicator.latest(&prices).expect("enough prices");
        assert_close(latest.middle, only.middle);
    }
}
