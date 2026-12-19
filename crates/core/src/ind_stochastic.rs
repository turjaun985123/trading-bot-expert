//! Stochastic oscillator (%K / %D) indicator.
//!
//! The stochastic oscillator locates the latest close inside the
//! high-low range of the most recent `k_period` bars:
//!
//! ```text
//! raw %K = 100 * (close - lowest low) / (highest high - lowest low)
//! %K     = SMA(raw %K, smooth_period)   (smooth_period == 1: "fast")
//! %D     = SMA(%K, d_period)
//! ```
//!
//! With the conventional slow settings (14, 3, 3) the reported %K is
//! already smoothed once and %D smooths it again. Setting
//! `smooth_period` to 1 gives the classic fast stochastic, where %K
//! is the raw value and %D is its moving average.
//!
//! Conventions used throughout:
//! - Any zero period is invalid; constructors return `None` and batch
//!   functions return an empty vector instead of panicking.
//! - Outputs are aligned with the input: positions without a full
//!   window of defined values yield `None` fields.
//! - A bar with a non-finite high, low, or close, or with
//!   `high < low`, poisons every window that contains it, mirroring
//!   how a gap in market data should invalidate the indicator rather
//!   than silently skew it.
//! - A perfectly flat window (highest high equals lowest low) yields
//!   a raw %K of 50.0, the neutral midpoint of the range.
//! - Raw %K is clamped to `0.0..=100.0`, so inconsistent input (for
//!   example a close outside the window's high-low range) cannot
//!   produce an out-of-range reading.
//!
//! This is a descriptive statistic of past prices. It makes no claim
//! about future prices and carries no accuracy or profit guarantee.

use std::collections::VecDeque;

/// One OHLC bar reduced to the fields the stochastic oscillator needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StochasticBar {
    /// Highest traded price of the bar.
    pub high: f64,
    /// Lowest traded price of the bar.
    pub low: f64,
    /// Closing price of the bar.
    pub close: f64,
}

impl StochasticBar {
    /// Creates a bar from its high, low, and close.
    pub fn new(high: f64, low: f64, close: f64) -> Self {
        Self { high, low, close }
    }

    /// Returns `true` when all fields are finite and `high >= low`.
    pub fn is_valid(&self) -> bool {
        self.high.is_finite()
            && self.low.is_finite()
            && self.close.is_finite()
            && self.high >= self.low
    }
}

/// Period settings for the stochastic oscillator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StochasticConfig {
    /// Lookback window, in bars, for the high-low range of raw %K.
    pub k_period: usize,
    /// Moving-average length applied to %K to produce %D.
    pub d_period: usize,
    /// Moving-average length applied to raw %K to produce %K.
    /// A value of 1 disables smoothing (fast stochastic).
    pub smooth_period: usize,
}

impl StochasticConfig {
    /// Creates a config, or `None` when any period is zero.
    pub fn new(k_period: usize, d_period: usize, smooth_period: usize) -> Option<Self> {
        let config = Self {
            k_period,
            d_period,
            smooth_period,
        };
        if config.is_valid() {
            Some(config)
        } else {
            None
        }
    }

    /// Creates a fast-stochastic config (no %K smoothing), or `None`
    /// when either period is zero.
    pub fn fast(k_period: usize, d_period: usize) -> Option<Self> {
        Self::new(k_period, d_period, 1)
    }

    /// Returns `true` when every period is at least 1.
    pub fn is_valid(&self) -> bool {
        self.k_period > 0 && self.d_period > 0 && self.smooth_period > 0
    }

    /// Returns how many bars must be seen before %D is first defined.
    ///
    /// This is `k_period + smooth_period + d_period - 2`, saturating
    /// at `usize::MAX` for absurd period combinations.
    pub fn warmup_bars(&self) -> usize {
        self.k_period
            .saturating_add(self.smooth_period)
            .saturating_add(self.d_period)
            .saturating_sub(2)
    }
}

impl Default for StochasticConfig {
    /// The conventional slow stochastic: 14, 3, 3.
    fn default() -> Self {
        Self {
            k_period: 14,
            d_period: 3,
            smooth_period: 3,
        }
    }
}

/// One aligned output point of the stochastic oscillator.
///
/// Each field is `None` until enough defined values exist for it:
/// `raw_k` needs `k_period` valid bars, `k` additionally needs
/// `smooth_period` defined raw values, and `d` additionally needs
/// `d_period` defined %K values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StochasticPoint {
    /// Unsmoothed %K for this bar, in `0.0..=100.0`.
    pub raw_k: Option<f64>,
    /// Smoothed %K (equal to `raw_k` when `smooth_period == 1`).
    pub k: Option<f64>,
    /// %D: the moving average of %K.
    pub d: Option<f64>,
}

impl StochasticPoint {
    /// The point with nothing defined yet.
    pub const EMPTY: Self = Self {
        raw_k: None,
        k: None,
        d: None,
    };

    /// Returns `true` once %D is defined, i.e. the indicator has
    /// fully warmed up at this point.
    pub fn is_ready(&self) -> bool {
        self.d.is_some()
    }
}

/// Computes raw %K for one window of bars.
///
/// The close of the last bar in `window` is located inside the
/// window's high-low range and scaled to `0.0..=100.0`. Returns
/// `None` when `window` is empty or any bar in it is invalid (see
/// [`StochasticBar::is_valid`]). A flat window yields `Some(50.0)`.
pub fn raw_percent_k(window: &[StochasticBar]) -> Option<f64> {
    let last = window.last()?;
    let mut highest = f64::NEG_INFINITY;
    let mut lowest = f64::INFINITY;
    for bar in window {
        if !bar.is_valid() {
            return None;
        }
        if bar.high > highest {
            highest = bar.high;
        }
        if bar.low < lowest {
            lowest = bar.low;
        }
    }
    let range = highest - lowest;
    if range <= 0.0 {
        return Some(50.0);
    }
    Some((100.0 * (last.close - lowest) / range).clamp(0.0, 100.0))
}

/// Mean of the last `period` entries, or `None` unless exactly that
/// many entries exist and all of them are `Some` and finite.
fn trailing_mean(values: &VecDeque<Option<f64>>, period: usize) -> Option<f64> {
    if period == 0 || values.len() < period {
        return None;
    }
    let mut sum = 0.0_f64;
    for value in values.iter().skip(values.len() - period) {
        match value {
            Some(v) if v.is_finite() => sum += v,
            _ => return None,
        }
    }
    Some(sum / period as f64)
}

/// Computes the stochastic oscillator for `bars` under `config`.
///
/// Returns a vector the same length as `bars`, aligned by index, or
/// an empty vector when `config` is invalid or `bars` is empty.
pub fn stochastic(bars: &[StochasticBar], config: StochasticConfig) -> Vec<StochasticPoint> {
    if !config.is_valid() || bars.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(bars.len());
    let mut raw_history: VecDeque<Option<f64>> = VecDeque::new();
    let mut k_history: VecDeque<Option<f64>> = VecDeque::new();
    for i in 0..bars.len() {
        let raw_k = if i + 1 >= config.k_period {
            raw_percent_k(&bars[i + 1 - config.k_period..=i])
        } else {
            None
        };
        raw_history.push_back(raw_k);
        if raw_history.len() > config.smooth_period {
            raw_history.pop_front();
        }
        let k = trailing_mean(&raw_history, config.smooth_period);
        k_history.push_back(k);
        if k_history.len() > config.d_period {
            k_history.pop_front();
        }
        let d = trailing_mean(&k_history, config.d_period);
        out.push(StochasticPoint { raw_k, k, d });
    }
    out
}

/// Computes the stochastic oscillator from parallel price slices.
///
/// Equivalent to [`stochastic`] over bars zipped from `highs`,
/// `lows`, and `closes`. Returns an empty vector when the slices
/// have different lengths, since silently truncating market data
/// would misalign every subsequent reading.
pub fn stochastic_from_slices(
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    config: StochasticConfig,
) -> Vec<StochasticPoint> {
    if highs.len() != lows.len() || highs.len() != closes.len() {
        return Vec::new();
    }
    let bars: Vec<StochasticBar> = highs
        .iter()
        .zip(lows.iter())
        .zip(closes.iter())
        .map(|((&high, &low), &close)| StochasticBar::new(high, low, close))
        .collect();
    stochastic(&bars, config)
}

/// Returns only the most recent point for `bars` under `config`.
///
/// Equivalent to the last element of [`stochastic`]. Returns `None`
/// when `config` is invalid or `bars` is empty; otherwise the point
/// is returned even if some of its fields are still `None`.
pub fn stochastic_last(
    bars: &[StochasticBar],
    config: StochasticConfig,
) -> Option<StochasticPoint> {
    stochastic(bars, config).into_iter().last()
}

/// Streaming stochastic oscillator.
///
/// Feed bars one at a time with [`Stochastic::push`]; each push
/// returns the aligned [`StochasticPoint`] for that bar, identical
/// to the corresponding entry of the batch [`stochastic`] function.
/// Memory use is O(k_period + smooth_period + d_period).
#[derive(Debug, Clone)]
pub struct Stochastic {
    config: StochasticConfig,
    bars: VecDeque<StochasticBar>,
    raw_history: VecDeque<Option<f64>>,
    k_history: VecDeque<Option<f64>>,
    count: usize,
    last: StochasticPoint,
}

impl Stochastic {
    /// Creates a streaming oscillator, or `None` when `config` is
    /// invalid (any zero period).
    pub fn new(config: StochasticConfig) -> Option<Self> {
        if !config.is_valid() {
            return None;
        }
        Some(Self {
            config,
            bars: VecDeque::new(),
            raw_history: VecDeque::new(),
            k_history: VecDeque::new(),
            count: 0,
            last: StochasticPoint::EMPTY,
        })
    }

    /// Returns the config this oscillator was created with.
    pub fn config(&self) -> StochasticConfig {
        self.config
    }

    /// Returns how many bars have been pushed since creation or the
    /// last [`Stochastic::reset`], saturating at `usize::MAX`.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Returns `true` once the latest point has a defined %D.
    pub fn is_ready(&self) -> bool {
        self.last.is_ready()
    }

    /// Pushes one bar and returns the oscillator point for it.
    pub fn push(&mut self, bar: StochasticBar) -> StochasticPoint {
        self.bars.push_back(bar);
        if self.bars.len() > self.config.k_period {
            self.bars.pop_front();
        }
        let raw_k = if self.bars.len() == self.config.k_period {
            raw_percent_k(self.bars.make_contiguous())
        } else {
            None
        };
        self.raw_history.push_back(raw_k);
        if self.raw_history.len() > self.config.smooth_period {
            self.raw_history.pop_front();
        }
        let k = trailing_mean(&self.raw_history, self.config.smooth_period);
        self.k_history.push_back(k);
        if self.k_history.len() > self.config.d_period {
            self.k_history.pop_front();
        }
        let d = trailing_mean(&self.k_history, self.config.d_period);
        self.count = self.count.saturating_add(1);
        self.last = StochasticPoint { raw_k, k, d };
        self.last
    }

    /// Returns the most recent point without pushing a new bar, or
    /// [`StochasticPoint::EMPTY`] before the first push.
    pub fn value(&self) -> StochasticPoint {
        self.last
    }

    /// Clears all pushed bars, returning to the just-created state
    /// while keeping the same config.
    pub fn reset(&mut self) {
        self.bars.clear();
        self.raw_history.clear();
        self.k_history.clear();
        self.count = 0;
        self.last = StochasticPoint::EMPTY;
    }
}

/// Descriptive zone of a %K or %D reading relative to two thresholds.
///
/// This is a classification of where the reading sits in its range;
/// it is not a trading signal and implies nothing about future
/// movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StochasticZone {
    /// At or below the oversold threshold.
    Oversold,
    /// Strictly between the two thresholds.
    Neutral,
    /// At or above the overbought threshold.
    Overbought,
}

/// Classifies `value` against `oversold` and `overbought` thresholds.
///
/// The conventional thresholds are 20 and 80. Returns `None` when
/// `value` is non-finite or the thresholds do not satisfy
/// `0.0 <= oversold < overbought <= 100.0`.
pub fn classify(value: f64, oversold: f64, overbought: f64) -> Option<StochasticZone> {
    let thresholds_valid = oversold.is_finite()
        && overbought.is_finite()
        && oversold >= 0.0
        && oversold < overbought
        && overbought <= 100.0;
    if !value.is_finite() || !thresholds_valid {
        return None;
    }
    if value <= oversold {
        Some(StochasticZone::Oversold)
    } else if value >= overbought {
        Some(StochasticZone::Overbought)
    } else {
        Some(StochasticZone::Neutral)
    }
}

/// Relationship between %K and %D at one point.
///
/// Purely descriptive; it is not a trading signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StochasticRelation {
    /// %K is above %D by more than the tolerance.
    KAboveD,
    /// %K is below %D by more than the tolerance.
    KBelowD,
    /// %K and %D are within the tolerance of each other.
    Aligned,
}

/// Classifies the %K-vs-%D relationship of `point`.
///
/// `epsilon` is the absolute tolerance for
/// [`StochasticRelation::Aligned`]; negative or non-finite values
/// are treated as zero. Returns `None` when %K or %D is undefined.
pub fn k_d_relation(point: StochasticPoint, epsilon: f64) -> Option<StochasticRelation> {
    let k = point.k?;
    let d = point.d?;
    if !k.is_finite() || !d.is_finite() {
        return None;
    }
    let tolerance = if epsilon.is_finite() && epsilon > 0.0 {
        epsilon
    } else {
        0.0
    };
    let diff = k - d;
    if diff > tolerance {
        Some(StochasticRelation::KAboveD)
    } else if diff < -tolerance {
        Some(StochasticRelation::KBelowD)
    } else {
        Some(StochasticRelation::Aligned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected Some value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    fn assert_point_close(actual: StochasticPoint, expected: StochasticPoint) {
        for (a, e) in [
            (actual.raw_k, expected.raw_k),
            (actual.k, expected.k),
            (actual.d, expected.d),
        ] {
            match (a, e) {
                (None, None) => {}
                (Some(a), Some(e)) => {
                    assert!((a - e).abs() < 1e-9, "expected {e}, got {a}");
                }
                other => panic!("point mismatch: {other:?}"),
            }
        }
    }

    fn sample_bars() -> Vec<StochasticBar> {
        vec![
            StochasticBar::new(10.0, 0.0, 5.0),
            StochasticBar::new(10.0, 0.0, 5.0),
            StochasticBar::new(10.0, 0.0, 10.0),
            StochasticBar::new(10.0, 0.0, 0.0),
            StochasticBar::new(20.0, 10.0, 15.0),
        ]
    }

    #[test]
    fn fast_stochastic_matches_hand_computed_values() {
        let config = StochasticConfig::fast(3, 2).expect("valid config");
        let out = stochastic(&sample_bars(), config);
        assert_eq!(out.len(), 5);
        assert_eq!(out[0], StochasticPoint::EMPTY);
        assert_eq!(out[1], StochasticPoint::EMPTY);
        // Window highs/lows span 0..=10, close 10: raw %K = 100.
        assert_close(out[2].raw_k, 100.0);
        assert_close(out[2].k, 100.0);
        assert_eq!(out[2].d, None);
        assert!(!out[2].is_ready());
        // Close 0 at the bottom of the range: %K = 0, %D = 50.
        assert_close(out[3].k, 0.0);
        assert_close(out[3].d, 50.0);
        assert!(out[3].is_ready());
        // Window spans 0..=20, close 15: %K = 75, %D = 37.5.
        assert_close(out[4].k, 75.0);
        assert_close(out[4].d, 37.5);
        assert_eq!(config.warmup_bars(), 4);
    }

    #[test]
    fn slow_stochastic_smooths_k_before_d() {
        // k_period 1 makes raw %K track the close directly.
        let config = StochasticConfig::new(1, 2, 2).expect("valid config");
        let bars = [
            StochasticBar::new(10.0, 0.0, 0.0),
            StochasticBar::new(10.0, 0.0, 10.0),
            StochasticBar::new(10.0, 0.0, 5.0),
        ];
        let out = stochastic(&bars, config);
        assert_close(out[0].raw_k, 0.0);
        assert_eq!(out[0].k, None);
        assert_close(out[1].raw_k, 100.0);
        assert_close(out[1].k, 50.0);
        assert_eq!(out[1].d, None);
        assert_close(out[2].raw_k, 50.0);
        assert_close(out[2].k, 75.0);
        assert_close(out[2].d, 62.5);
        assert_eq!(config.warmup_bars(), 3);
    }

    #[test]
    fn flat_window_is_neutral_and_out_of_range_close_clamps() {
        let flat = [StochasticBar::new(5.0, 5.0, 5.0); 3];
        assert_close(raw_percent_k(&flat), 50.0);
        let above = [StochasticBar::new(10.0, 0.0, 12.0)];
        assert_close(raw_percent_k(&above), 100.0);
        let below = [StochasticBar::new(10.0, 0.0, -2.0)];
        assert_close(raw_percent_k(&below), 0.0);
        assert_eq!(raw_percent_k(&[]), None);
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let config = StochasticConfig::default();
        assert_eq!(config.k_period, 14);
        assert!(stochastic(&[], config).is_empty());
        assert_eq!(stochastic_last(&[], config), None);
        assert!(StochasticConfig::new(0, 3, 3).is_none());
        assert!(StochasticConfig::new(14, 0, 3).is_none());
        assert!(StochasticConfig::fast(14, 0).is_none());
        let invalid = StochasticConfig {
            k_period: 0,
            d_period: 3,
            smooth_period: 3,
        };
        assert!(!invalid.is_valid());
        assert!(stochastic(&sample_bars(), invalid).is_empty());
        assert!(Stochastic::new(invalid).is_none());
        // Short input: aligned output, nothing defined yet.
        let short = stochastic(&sample_bars()[..2], config);
        assert_eq!(short, vec![StochasticPoint::EMPTY; 2]);
        // Mismatched slices are rejected, matched slices agree.
        let fast = StochasticConfig::fast(3, 2).expect("valid config");
        assert!(stochastic_from_slices(&[10.0], &[0.0, 0.0], &[5.0], fast).is_empty());
        let highs = [10.0, 10.0, 10.0, 10.0, 20.0];
        let lows = [0.0, 0.0, 0.0, 0.0, 10.0];
        let closes = [5.0, 5.0, 10.0, 0.0, 15.0];
        let from_slices = stochastic_from_slices(&highs, &lows, &closes, fast);
        let expected = stochastic(&sample_bars(), fast);
        assert_eq!(from_slices.len(), expected.len());
        for (actual, want) in from_slices.iter().zip(expected.iter()) {
            assert_point_close(*actual, *want);
        }
        let last = stochastic_last(&sample_bars(), fast).expect("last point");
        assert_close(last.d, 37.5);
    }

    #[test]
    fn invalid_bars_poison_windows_until_evicted() {
        let config = StochasticConfig::fast(2, 1).expect("valid config");
        let bars = [
            StochasticBar::new(10.0, 0.0, 5.0),
            StochasticBar::new(f64::NAN, 0.0, 5.0),
            StochasticBar::new(10.0, 0.0, 10.0),
            StochasticBar::new(10.0, 0.0, 10.0),
            StochasticBar::new(0.0, 10.0, 5.0),
            StochasticBar::new(10.0, 0.0, 0.0),
            StochasticBar::new(10.0, 0.0, 0.0),
        ];
        assert!(!bars[1].is_valid());
        assert!(!bars[4].is_valid());
        let out = stochastic(&bars, config);
        assert_eq!(out[1].raw_k, None);
        assert_eq!(out[2].raw_k, None);
        assert_close(out[3].k, 100.0);
        assert_eq!(out[4].raw_k, None);
        assert_eq!(out[5].raw_k, None);
        assert_close(out[6].k, 0.0);
    }

    #[test]
    fn streaming_agrees_with_batch_and_resets() {
        let config = StochasticConfig::new(3, 2, 2).expect("valid config");
        let bars = sample_bars();
        let batch = stochastic(&bars, config);
        let mut stream = Stochastic::new(config).expect("valid config");
        assert_eq!(stream.config(), config);
        assert_eq!(stream.value(), StochasticPoint::EMPTY);
        assert!(!stream.is_ready());
        for (i, &bar) in bars.iter().enumerate() {
            let got = stream.push(bar);
            assert_point_close(got, batch[i]);
        }
        assert_eq!(stream.count(), bars.len());
        assert_point_close(stream.value(), batch[bars.len() - 1]);
        stream.reset();
        assert_eq!(stream.count(), 0);
        assert_eq!(stream.value(), StochasticPoint::EMPTY);
        assert_eq!(stream.push(bars[0]), StochasticPoint::EMPTY);
    }

    #[test]
    fn classification_and_relation() {
        assert_eq!(classify(20.0, 20.0, 80.0), Some(StochasticZone::Oversold));
        assert_eq!(classify(50.0, 20.0, 80.0), Some(StochasticZone::Neutral));
        assert_eq!(
            classify(80.0, 20.0, 80.0),
            Some(StochasticZone::Overbought)
        );
        assert_eq!(classify(f64::NAN, 20.0, 80.0), None);
        assert_eq!(classify(50.0, 80.0, 20.0), None);
        assert_eq!(classify(50.0, -1.0, 80.0), None);
        assert_eq!(classify(50.0, 20.0, 101.0), None);

        let above = StochasticPoint {
            raw_k: Some(75.0),
            k: Some(75.0),
            d: Some(37.5),
        };
        assert_eq!(
            k_d_relation(above, 1e-9),
            Some(StochasticRelation::KAboveD)
        );
        let below = StochasticPoint {
            raw_k: Some(0.0),
            k: Some(0.0),
            d: Some(50.0),
        };
        assert_eq!(
            k_d_relation(below, 1e-9),
            Some(StochasticRelation::KBelowD)
        );
        let aligned = StochasticPoint {
            raw_k: Some(50.0),
            k: Some(50.0),
            d: Some(50.0),
        };
        assert_eq!(
            k_d_relation(aligned, 1e-9),
            Some(StochasticRelation::Aligned)
        );
        assert_eq!(k_d_relation(StochasticPoint::EMPTY, 1e-9), None);
    }
}
