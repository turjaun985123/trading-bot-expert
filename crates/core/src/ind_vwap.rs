//! Volume weighted average price (VWAP) indicator.
//!
//! VWAP is the average price weighted by traded volume:
//! `sum(price * volume) / sum(volume)`. This module provides a
//! cumulative (session-style) VWAP, a rolling-window VWAP, batch
//! functions over slices, and streaming types that update in O(1)
//! per bar. Prices may be supplied directly or derived from a bar's
//! high, low, and close via [`typical_price`].
//!
//! Conventions used throughout:
//! - A bar is valid when its price is finite and its volume is
//!   finite and non-negative. Negative volume is invalid input,
//!   never treated as a short sale or a correction.
//! - Zero-volume bars contribute nothing. The cumulative VWAP is
//!   unchanged by them and is `None` until some positive volume
//!   has been seen.
//! - In the cumulative calculations an invalid bar yields `None`
//!   for that position and leaves the running sums untouched, so
//!   later valid bars resume from the pre-gap state. In the
//!   rolling calculations an invalid bar poisons its window,
//!   yielding `None` until it is evicted, mirroring how a gap in
//!   market data should invalidate a fixed-window statistic.
//! - Slice inputs of differing lengths are truncated to the
//!   shortest length; outputs align with that truncated input.
//! - A rolling `period` of zero is invalid; constructors and batch
//!   functions return `None` / empty results instead of panicking.
//!
//! VWAP is a descriptive statistic of past trades. It makes no
//! claim about future prices and carries no accuracy or profit
//! guarantee.

/// Returns the typical price `(high + low + close) / 3` of a bar.
///
/// Returns `None` when any input is non-finite. The inputs are not
/// checked for ordering (for example `high >= low`); validating bar
/// geometry is the caller's responsibility.
pub fn typical_price(high: f64, low: f64, close: f64) -> Option<f64> {
    if high.is_finite() && low.is_finite() && close.is_finite() {
        let value = (high + low + close) / 3.0;
        if value.is_finite() {
            return Some(value);
        }
    }
    None
}

/// Returns `true` when a price/volume pair can enter a VWAP sum.
fn is_valid_bar(price: f64, volume: f64) -> bool {
    price.is_finite() && volume.is_finite() && volume >= 0.0
}

/// Divides accumulated sums, returning `None` for an empty or
/// non-finite accumulation (for example after overflow to infinity).
fn divide_sums(sum_price_volume: f64, sum_volume: f64) -> Option<f64> {
    if sum_volume > 0.0 && sum_price_volume.is_finite() && sum_volume.is_finite() {
        let value = sum_price_volume / sum_volume;
        if value.is_finite() {
            return Some(value);
        }
    }
    None
}

/// Computes the cumulative VWAP of `prices` weighted by `volumes`.
///
/// Returns a vector aligned with the shorter of the two inputs.
/// Entry `i` is the VWAP over all valid bars up to and including
/// `i`, or `None` when bar `i` is invalid or no positive volume
/// has been seen yet. A zero-volume valid bar repeats the previous
/// VWAP (or `None` if there is none yet).
pub fn vwap(prices: &[f64], volumes: &[f64]) -> Vec<Option<f64>> {
    let len = prices.len().min(volumes.len());
    let mut out = Vec::with_capacity(len);
    let mut sum_price_volume = 0.0_f64;
    let mut sum_volume = 0.0_f64;
    for (&price, &volume) in prices.iter().zip(volumes.iter()) {
        if is_valid_bar(price, volume) {
            sum_price_volume += price * volume;
            sum_volume += volume;
            out.push(divide_sums(sum_price_volume, sum_volume));
        } else {
            out.push(None);
        }
    }
    out
}

/// Computes the cumulative VWAP using each bar's typical price.
///
/// Equivalent to [`vwap`] over [`typical_price`] values, with bars
/// whose high, low, or close is non-finite treated as invalid.
/// Inputs are truncated to the shortest of the four slices.
pub fn vwap_typical(
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    volumes: &[f64],
) -> Vec<Option<f64>> {
    let len = highs
        .len()
        .min(lows.len())
        .min(closes.len())
        .min(volumes.len());
    let mut out = Vec::with_capacity(len);
    let mut sum_price_volume = 0.0_f64;
    let mut sum_volume = 0.0_f64;
    let bars = highs
        .iter()
        .zip(lows.iter())
        .zip(closes.iter())
        .zip(volumes.iter());
    for (((&high, &low), &close), &volume) in bars {
        match typical_price(high, low, close) {
            Some(price) if is_valid_bar(price, volume) => {
                sum_price_volume += price * volume;
                sum_volume += volume;
                out.push(divide_sums(sum_price_volume, sum_volume));
            }
            _ => out.push(None),
        }
    }
    out
}

/// Computes only the final cumulative VWAP for `prices`/`volumes`.
///
/// Invalid bars are skipped rather than poisoning the result, so
/// this may return `Some` even when the last entry of [`vwap`] is
/// `None` because the final bar itself was invalid. Returns `None`
/// when no valid bar with positive volume exists.
pub fn vwap_last(prices: &[f64], volumes: &[f64]) -> Option<f64> {
    let mut sum_price_volume = 0.0_f64;
    let mut sum_volume = 0.0_f64;
    for (&price, &volume) in prices.iter().zip(volumes.iter()) {
        if is_valid_bar(price, volume) {
            sum_price_volume += price * volume;
            sum_volume += volume;
        }
    }
    divide_sums(sum_price_volume, sum_volume)
}

/// Computes the rolling VWAP over a window of `period` bars.
///
/// Returns a vector aligned with the shorter input. Entry `i` is
/// the VWAP of bars `i + 1 - period..=i`, or `None` when the
/// window is not yet full, contains an invalid bar, or contains
/// no positive volume. Returns an empty vector when `period == 0`.
pub fn rolling_vwap(prices: &[f64], volumes: &[f64], period: usize) -> Vec<Option<f64>> {
    if period == 0 {
        return Vec::new();
    }
    let len = prices.len().min(volumes.len());
    let mut out = Vec::with_capacity(len);
    let mut sum_price_volume = 0.0_f64;
    let mut sum_volume = 0.0_f64;
    let mut invalid = 0_usize;
    for (i, (&price, &volume)) in prices.iter().zip(volumes.iter()).enumerate() {
        if is_valid_bar(price, volume) {
            sum_price_volume += price * volume;
            sum_volume += volume;
        } else {
            invalid = invalid.saturating_add(1);
        }
        if i >= period {
            let leaving = i - period;
            if is_valid_bar(prices[leaving], volumes[leaving]) {
                sum_price_volume -= prices[leaving] * volumes[leaving];
                sum_volume -= volumes[leaving];
            } else {
                invalid = invalid.saturating_sub(1);
            }
        }
        if i + 1 >= period && invalid == 0 {
            out.push(divide_sums(sum_price_volume, sum_volume));
        } else {
            out.push(None);
        }
    }
    out
}

/// Computes only the most recent rolling VWAP value.
///
/// Equivalent to the last element of [`rolling_vwap`]. Returns
/// `None` when `period == 0`, when fewer than `period` bars are
/// available, or when the final window is invalid or volumeless.
pub fn rolling_vwap_last(prices: &[f64], volumes: &[f64], period: usize) -> Option<f64> {
    if period == 0 {
        return None;
    }
    let len = prices.len().min(volumes.len());
    if len < period {
        return None;
    }
    let start = len - period;
    let mut sum_price_volume = 0.0_f64;
    let mut sum_volume = 0.0_f64;
    let window = prices[start..len].iter().zip(volumes[start..len].iter());
    for (&price, &volume) in window {
        if !is_valid_bar(price, volume) {
            return None;
        }
        sum_price_volume += price * volume;
        sum_volume += volume;
    }
    divide_sums(sum_price_volume, sum_volume)
}

/// VWAP with symmetric standard-deviation bands around it.
///
/// The bands are descriptive: `upper` and `lower` sit a chosen
/// number of volume-weighted standard deviations from the VWAP.
/// They are not support/resistance levels and predict nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VwapBands {
    /// The cumulative VWAP at the centre of the bands.
    pub vwap: f64,
    /// `vwap + multiplier * std_dev`.
    pub upper: f64,
    /// `vwap - multiplier * std_dev`.
    pub lower: f64,
    /// Volume-weighted standard deviation of price around VWAP.
    pub std_dev: f64,
}

/// Streaming cumulative (session-style) VWAP with O(1) updates.
///
/// Feed bars one at a time with [`Vwap::push`]; call [`Vwap::reset`]
/// at a session boundary to start a fresh accumulation. Invalid
/// bars are ignored by the sums and make that push return `None`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Vwap {
    sum_price_volume: f64,
    sum_volume: f64,
    sum_volume_price_sq: f64,
    count: usize,
}

impl Vwap {
    /// Creates an empty cumulative VWAP with no bars seen.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns how many valid bars (including zero-volume bars)
    /// have been accepted since creation or the last reset. The
    /// count saturates at `usize::MAX` rather than overflowing.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Returns the total accepted volume since creation or reset.
    pub fn total_volume(&self) -> f64 {
        self.sum_volume
    }

    /// Pushes one bar and returns the updated VWAP.
    ///
    /// Returns `None` when the bar is invalid (the sums are left
    /// unchanged) or when no positive volume has been seen yet.
    pub fn push(&mut self, price: f64, volume: f64) -> Option<f64> {
        if !is_valid_bar(price, volume) {
            return None;
        }
        self.sum_price_volume += price * volume;
        self.sum_volume += volume;
        self.sum_volume_price_sq += volume * price * price;
        self.count = self.count.saturating_add(1);
        self.value()
    }

    /// Pushes one bar by its high, low, and close, weighting the
    /// bar's [`typical_price`] by `volume`.
    ///
    /// Returns `None` under the same conditions as [`Vwap::push`],
    /// and also when any of high, low, or close is non-finite.
    pub fn push_typical(&mut self, high: f64, low: f64, close: f64, volume: f64) -> Option<f64> {
        match typical_price(high, low, close) {
            Some(price) => self.push(price, volume),
            None => None,
        }
    }

    /// Returns the current VWAP without pushing a new bar.
    ///
    /// `None` until a valid bar with positive volume is accepted.
    pub fn value(&self) -> Option<f64> {
        divide_sums(self.sum_price_volume, self.sum_volume)
    }

    /// Returns the volume-weighted standard deviation of price
    /// around the VWAP, or `None` when the VWAP itself is undefined.
    pub fn std_dev(&self) -> Option<f64> {
        let mean = self.value()?;
        if !self.sum_volume_price_sq.is_finite() {
            return None;
        }
        let variance = self.sum_volume_price_sq / self.sum_volume - mean * mean;
        if variance.is_finite() {
            Some(variance.max(0.0).sqrt())
        } else {
            None
        }
    }

    /// Returns VWAP bands at `multiplier` standard deviations.
    ///
    /// Returns `None` when the VWAP or its standard deviation is
    /// undefined, or when `multiplier` is negative or non-finite.
    pub fn bands(&self, multiplier: f64) -> Option<VwapBands> {
        if !multiplier.is_finite() || multiplier < 0.0 {
            return None;
        }
        let mean = self.value()?;
        let std_dev = self.std_dev()?;
        let offset = multiplier * std_dev;
        let upper = mean + offset;
        let lower = mean - offset;
        if upper.is_finite() && lower.is_finite() {
            Some(VwapBands {
                vwap: mean,
                upper,
                lower,
                std_dev,
            })
        } else {
            None
        }
    }

    /// Returns `(price - vwap) / vwap`, the fractional distance of
    /// `price` from the VWAP (for example `0.01` is 1% above).
    ///
    /// Returns `None` when `price` is non-finite, the VWAP is
    /// undefined, or the VWAP is exactly zero.
    pub fn deviation_ratio(&self, price: f64) -> Option<f64> {
        if !price.is_finite() {
            return None;
        }
        let mean = self.value()?;
        if mean == 0.0 {
            return None;
        }
        let ratio = (price - mean) / mean;
        if ratio.is_finite() {
            Some(ratio)
        } else {
            None
        }
    }

    /// Clears all accumulated bars, returning to the just-created
    /// state. Call this at a session boundary for session VWAP.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Streaming rolling-window VWAP with O(1) updates.
///
/// Feed bars one at a time with [`RollingVwap::push`]; once
/// `period` bars have been seen, each push returns the VWAP of the
/// latest window unless that window contains an invalid bar or no
/// positive volume. Memory use is O(period) for the ring buffer.
#[derive(Debug, Clone)]
pub struct RollingVwap {
    period: usize,
    buffer: Vec<(f64, f64, bool)>,
    index: usize,
    count: usize,
    sum_price_volume: f64,
    sum_volume: f64,
    invalid: usize,
}

impl RollingVwap {
    /// Creates a streaming rolling VWAP with the given window size.
    ///
    /// Returns `None` when `period == 0`.
    pub fn new(period: usize) -> Option<Self> {
        if period == 0 {
            return None;
        }
        Some(Self {
            period,
            buffer: vec![(0.0, 0.0, false); period],
            index: 0,
            count: 0,
            sum_price_volume: 0.0,
            sum_volume: 0.0,
            invalid: 0,
        })
    }

    /// Returns the window length this indicator was created with.
    pub fn period(&self) -> usize {
        self.period
    }

    /// Returns how many bars (valid or invalid) have been pushed
    /// since creation or the last reset, saturating at `usize::MAX`.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Returns `true` once at least `period` bars have been pushed,
    /// i.e. when the window is full (its VWAP may still be `None`
    /// if the window is invalid or has no positive volume).
    pub fn is_ready(&self) -> bool {
        self.count >= self.period
    }

    /// Returns the total valid volume inside the current window.
    pub fn window_volume(&self) -> f64 {
        self.sum_volume
    }

    /// Pushes one bar and returns the current rolling VWAP.
    ///
    /// Invalid bars occupy a window slot and poison the result
    /// until evicted. Returns `None` while the window is not yet
    /// full, is poisoned, or holds no positive volume.
    pub fn push(&mut self, price: f64, volume: f64) -> Option<f64> {
        if self.count >= self.period {
            let (old_price, old_volume, old_valid) = self.buffer[self.index];
            if old_valid {
                self.sum_price_volume -= old_price * old_volume;
                self.sum_volume -= old_volume;
            } else {
                self.invalid = self.invalid.saturating_sub(1);
            }
        }
        let valid = is_valid_bar(price, volume);
        self.buffer[self.index] = (price, volume, valid);
        if valid {
            self.sum_price_volume += price * volume;
            self.sum_volume += volume;
        } else {
            self.invalid = self.invalid.saturating_add(1);
        }
        self.index += 1;
        if self.index == self.period {
            self.index = 0;
        }
        self.count = self.count.saturating_add(1);
        self.value()
    }

    /// Pushes one bar by its high, low, and close, weighting the
    /// bar's [`typical_price`] by `volume`.
    ///
    /// A bar with a non-finite high, low, or close is pushed as an
    /// invalid bar, so it poisons the window until evicted.
    pub fn push_typical(&mut self, high: f64, low: f64, close: f64, volume: f64) -> Option<f64> {
        match typical_price(high, low, close) {
            Some(price) => self.push(price, volume),
            None => self.push(f64::NAN, volume),
        }
    }

    /// Returns the current rolling VWAP without pushing a new bar.
    pub fn value(&self) -> Option<f64> {
        if self.count >= self.period && self.invalid == 0 {
            divide_sums(self.sum_price_volume, self.sum_volume)
        } else {
            None
        }
    }

    /// Clears all pushed bars, returning to the just-created state
    /// while keeping the same period.
    pub fn reset(&mut self) {
        for slot in &mut self.buffer {
            *slot = (0.0, 0.0, false);
        }
        self.index = 0;
        self.count = 0;
        self.sum_price_volume = 0.0;
        self.sum_volume = 0.0;
        self.invalid = 0;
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

    #[test]
    fn typical_price_is_mean_of_high_low_close() {
        assert_close(typical_price(12.0, 9.0, 12.0), 11.0);
        assert_eq!(typical_price(f64::NAN, 9.0, 12.0), None);
        assert_eq!(typical_price(12.0, f64::INFINITY, 12.0), None);
    }

    #[test]
    fn cumulative_vwap_matches_hand_computed_values() {
        let prices = [10.0, 20.0, 30.0];
        let volumes = [1.0, 3.0, 0.0];
        let out = vwap(&prices, &volumes);
        assert_eq!(out.len(), 3);
        assert_close(out[0], 10.0);
        assert_close(out[1], 17.5);
        // Zero-volume bar leaves the VWAP unchanged.
        assert_close(out[2], 17.5);
        assert_close(vwap_last(&prices, &volumes), 17.5);
    }

    #[test]
    fn cumulative_vwap_handles_degenerate_inputs() {
        assert!(vwap(&[], &[]).is_empty());
        assert_eq!(vwap(&[10.0], &[0.0]), vec![None]);
        assert_eq!(vwap_last(&[], &[]), None);
        assert_eq!(vwap_last(&[10.0, 20.0], &[0.0, 0.0]), None);
        // Mismatched lengths truncate to the shorter input.
        let out = vwap(&[10.0, 20.0, 30.0], &[1.0, 1.0]);
        assert_eq!(out.len(), 2);
        assert_close(out[1], 15.0);
        // Negative volume and non-finite price are invalid bars:
        // they yield None in place but do not corrupt later values.
        let out = vwap(&[10.0, 99.0, 20.0], &[1.0, -5.0, 1.0]);
        assert_close(out[0], 10.0);
        assert_eq!(out[1], None);
        assert_close(out[2], 15.0);
        assert_close(vwap_last(&[10.0, f64::NAN], &[1.0, 1.0]), 10.0);
    }

    #[test]
    fn typical_vwap_uses_typical_prices() {
        let highs = [12.0, 22.0];
        let lows = [9.0, 19.0];
        let closes = [12.0, 22.0];
        let volumes = [1.0, 1.0];
        // Typical prices are 11 and 21, equally weighted.
        let out = vwap_typical(&highs, &lows, &closes, &volumes);
        assert_close(out[0], 11.0);
        assert_close(out[1], 16.0);
        assert!(vwap_typical(&[], &lows, &closes, &volumes).is_empty());
    }

    #[test]
    fn rolling_vwap_matches_hand_computed_values() {
        let prices = [10.0, 20.0, 30.0];
        let volumes = [1.0, 1.0, 2.0];
        let out = rolling_vwap(&prices, &volumes, 2);
        assert_eq!(out[0], None);
        assert_close(out[1], 15.0);
        assert_close(out[2], 80.0 / 3.0);
        assert_close(rolling_vwap_last(&prices, &volumes, 2), 80.0 / 3.0);
        assert!(rolling_vwap(&prices, &volumes, 0).is_empty());
        assert_eq!(rolling_vwap_last(&prices, &volumes, 0), None);
        assert_eq!(rolling_vwap_last(&prices, &volumes, 4), None);
        // A full window with no volume has no VWAP.
        assert_eq!(rolling_vwap(&[10.0, 20.0], &[0.0, 0.0], 2)[1], None);
    }

    #[test]
    fn streaming_cumulative_agrees_with_batch_and_resets() {
        let prices = [10.0, 11.0, 12.0, 9.0, 14.0];
        let volumes = [2.0, 1.0, 3.0, 0.0, 4.0];
        let batch = vwap(&prices, &volumes);
        let mut stream = Vwap::new();
        assert_eq!(stream.value(), None);
        for (i, (&price, &volume)) in prices.iter().zip(volumes.iter()).enumerate() {
            let got = stream.push(price, volume);
            match (got, batch[i]) {
                (None, None) => {}
                (Some(a), Some(b)) => {
                    assert!((a - b).abs() < 1e-9, "index {i}: {a} vs {b}");
                }
                other => panic!("mismatch at index {i}: {other:?}"),
            }
        }
        assert_eq!(stream.count(), prices.len());
        assert!((stream.total_volume() - 10.0).abs() < 1e-9);
        // Invalid bars are rejected without touching the sums.
        assert_eq!(stream.push(f64::NAN, 1.0), None);
        assert_eq!(stream.push(10.0, -1.0), None);
        assert_eq!(stream.count(), prices.len());
        stream.reset();
        assert_eq!(stream.count(), 0);
        assert_eq!(stream.value(), None);
        assert_close(stream.push_typical(12.0, 9.0, 12.0, 2.0), 11.0);
    }

    #[test]
    fn streaming_rolling_agrees_with_batch() {
        let prices = [10.0, 11.0, 12.0, 9.0, 14.0, 14.0, 7.0];
        let volumes = [1.0, 2.0, 1.0, 3.0, 1.0, 2.0, 5.0];
        let batch = rolling_vwap(&prices, &volumes, 3);
        let mut stream = RollingVwap::new(3).expect("valid period");
        assert_eq!(stream.period(), 3);
        assert!(!stream.is_ready());
        for (i, (&price, &volume)) in prices.iter().zip(volumes.iter()).enumerate() {
            let got = stream.push(price, volume);
            match (got, batch[i]) {
                (None, None) => {}
                (Some(a), Some(b)) => {
                    assert!((a - b).abs() < 1e-9, "index {i}: {a} vs {b}");
                }
                other => panic!("mismatch at index {i}: {other:?}"),
            }
        }
        assert!(stream.is_ready());
        assert_eq!(stream.count(), prices.len());
        assert!((stream.window_volume() - 8.0).abs() < 1e-9);
        stream.reset();
        assert_eq!(stream.count(), 0);
        assert!(!stream.is_ready());
        assert_eq!(stream.value(), None);
    }

    #[test]
    fn rolling_invalid_bar_poisons_window_until_evicted() {
        assert!(RollingVwap::new(0).is_none());
        let prices = [10.0, f64::NAN, 20.0, 30.0];
        let volumes = [1.0, 1.0, 1.0, 1.0];
        let out = rolling_vwap(&prices, &volumes, 2);
        assert_eq!(out[0], None);
        assert_eq!(out[1], None);
        assert_eq!(out[2], None);
        assert_close(out[3], 25.0);

        let mut stream = RollingVwap::new(2).expect("valid period");
        assert_eq!(stream.push(10.0, 1.0), None);
        assert_eq!(stream.push_typical(f64::NAN, 9.0, 12.0, 1.0), None);
        assert_eq!(stream.push(20.0, 1.0), None);
        assert_close(stream.push(30.0, 1.0), 25.0);
    }

    #[test]
    fn bands_and_deviation_match_hand_computed_values() {
        let mut stream = Vwap::new();
        assert_eq!(stream.bands(1.0), None);
        assert_eq!(stream.deviation_ratio(15.0), None);
        assert_close(stream.push(10.0, 1.0), 10.0);
        assert_close(stream.push(20.0, 1.0), 15.0);
        // Equal weights at 10 and 20: variance 25, std dev 5.
        assert_close(stream.std_dev(), 5.0);
        let bands = stream.bands(1.0).expect("bands defined");
        assert!((bands.vwap - 15.0).abs() < 1e-9);
        assert!((bands.upper - 20.0).abs() < 1e-9);
        assert!((bands.lower - 10.0).abs() < 1e-9);
        assert!((bands.std_dev - 5.0).abs() < 1e-9);
        assert_eq!(stream.bands(-1.0), None);
        assert_eq!(stream.bands(f64::NAN), None);
        assert_close(stream.deviation_ratio(16.5), 0.1);
        assert_eq!(stream.deviation_ratio(f64::INFINITY), None);
    }
}
