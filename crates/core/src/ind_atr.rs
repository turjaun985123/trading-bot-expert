//! Average True Range (ATR) indicator.
//!
//! ATR measures market volatility as a smoothed average of the *true range*
//! of each bar. The true range of a bar is the largest of:
//!
//! * `high - low`,
//! * `|high - previous close|`,
//! * `|low - previous close|`.
//!
//! For the first bar there is no previous close, so its true range is simply
//! `high - low`.
//!
//! This module provides both batch functions over slices
//! ([`true_ranges`], [`atr_wilder`], [`atr_sma`]) and an incremental
//! streaming type ([`Atr`]) that produces the same Wilder-smoothed values
//! one bar at a time. It is market-agnostic, uses only `std`, performs no
//! I/O, and makes no claim about future prices: ATR describes how much a
//! market has moved recently, nothing more.
//!
//! # Invalid input
//!
//! A bar is valid when `high`, `low`, and `close` are all finite and
//! `high >= low`. Invalid bars never panic: batch functions yield `None`
//! at that position and do not advance the smoothing state, and
//! [`Atr::update`] returns the current value (or `None` before seeding)
//! without changing state. A `period` of zero yields all-`None` output
//! from batch functions and a never-seeding [`Atr`].

/// Default ATR look-back period (Wilder's original 14 bars).
pub const DEFAULT_PERIOD: usize = 14;

/// A single OHLC bar, reduced to the fields ATR needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// Highest traded price of the bar.
    pub high: f64,
    /// Lowest traded price of the bar.
    pub low: f64,
    /// Closing price of the bar.
    pub close: f64,
}

impl Bar {
    /// Creates a bar from its high, low, and close.
    pub fn new(high: f64, low: f64, close: f64) -> Self {
        Self { high, low, close }
    }

    /// Returns `true` when all fields are finite and `high >= low`.
    pub fn is_valid(&self) -> bool {
        is_valid_bar(self.high, self.low, self.close)
    }
}

/// Returns `true` when `high`, `low`, and `close` are finite and
/// `high >= low`.
pub fn is_valid_bar(high: f64, low: f64, close: f64) -> bool {
    high.is_finite() && low.is_finite() && close.is_finite() && high >= low
}

/// True range of one bar, or `None` when the bar (or a supplied previous
/// close) is invalid.
///
/// When `prev_close` is `None` the true range is `high - low`.
pub fn true_range(high: f64, low: f64, prev_close: Option<f64>) -> Option<f64> {
    if !high.is_finite() || !low.is_finite() || high < low {
        return None;
    }
    let range = high - low;
    match prev_close {
        None => Some(range),
        Some(prev) => {
            if !prev.is_finite() {
                return None;
            }
            Some(range.max((high - prev).abs()).max((low - prev).abs()))
        }
    }
}

/// True range of every bar in `bars`, aligned with the input.
///
/// The previous close is taken from the most recent *valid* bar, so an
/// invalid bar yields `None` and does not poison the following bar.
pub fn true_ranges(bars: &[Bar]) -> Vec<Option<f64>> {
    let mut out = Vec::with_capacity(bars.len());
    let mut prev_close: Option<f64> = None;
    for bar in bars {
        if bar.is_valid() {
            out.push(true_range(bar.high, bar.low, prev_close));
            prev_close = Some(bar.close);
        } else {
            out.push(None);
        }
    }
    out
}

/// True ranges from parallel high/low/close slices.
///
/// The slices are truncated to the length of the shortest one; see
/// [`true_ranges`] for the per-bar semantics.
pub fn true_ranges_from_slices(highs: &[f64], lows: &[f64], closes: &[f64]) -> Vec<Option<f64>> {
    let len = highs.len().min(lows.len()).min(closes.len());
    let bars: Vec<Bar> = highs
        .iter()
        .zip(lows.iter())
        .zip(closes.iter())
        .take(len)
        .map(|((&high, &low), &close)| Bar::new(high, low, close))
        .collect();
    true_ranges(&bars)
}

/// Wilder-smoothed ATR over `bars`, aligned with the input.
///
/// The first value appears once `period` valid true ranges have been seen
/// and is their simple average (the seed). Each later value is
/// `((previous * (period - 1)) + true_range) / period`. Positions before
/// seeding, invalid bars, and every position when `period == 0` are `None`.
pub fn atr_wilder(bars: &[Bar], period: usize) -> Vec<Option<f64>> {
    let mut state = Atr::new(period);
    bars.iter()
        .map(|bar| {
            if bar.is_valid() {
                state.update(bar.high, bar.low, bar.close)
            } else {
                None
            }
        })
        .collect()
}

/// Wilder-smoothed ATR from parallel high/low/close slices.
///
/// The slices are truncated to the length of the shortest one; see
/// [`atr_wilder`] for the smoothing semantics.
pub fn atr_wilder_from_slices(
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    period: usize,
) -> Vec<Option<f64>> {
    let len = highs.len().min(lows.len()).min(closes.len());
    let bars: Vec<Bar> = highs
        .iter()
        .zip(lows.iter())
        .zip(closes.iter())
        .take(len)
        .map(|((&high, &low), &close)| Bar::new(high, low, close))
        .collect();
    atr_wilder(&bars, period)
}

/// Simple-moving-average ATR over `bars`, aligned with the input.
///
/// Each value is the plain mean of the most recent `period` valid true
/// ranges. This reacts faster than Wilder smoothing and drops old bars
/// abruptly; it is offered for comparison, not as the default. Positions
/// before `period` valid true ranges, invalid bars, and every position
/// when `period == 0` are `None`.
pub fn atr_sma(bars: &[Bar], period: usize) -> Vec<Option<f64>> {
    if period == 0 {
        return vec![None; bars.len()];
    }
    let mut out = Vec::with_capacity(bars.len());
    let mut window: Vec<f64> = Vec::with_capacity(period.min(bars.len()));
    let mut prev_close: Option<f64> = None;
    for bar in bars {
        if !bar.is_valid() {
            out.push(None);
            continue;
        }
        if let Some(tr) = true_range(bar.high, bar.low, prev_close) {
            window.push(tr);
            if window.len() > period {
                window.remove(0);
            }
        }
        prev_close = Some(bar.close);
        if window.len() == period {
            let sum: f64 = window.iter().sum();
            out.push(Some(sum / period as f64));
        } else {
            out.push(None);
        }
    }
    out
}

/// The most recent Wilder ATR value for `bars`, if it has seeded.
pub fn latest_atr(bars: &[Bar], period: usize) -> Option<f64> {
    atr_wilder(bars, period).into_iter().rev().flatten().next()
}

/// ATR expressed as a percentage of price: `100 * atr / price`.
///
/// Returns `None` when either input is non-finite, `atr` is negative, or
/// `price` is not positive. Useful for comparing volatility across
/// instruments with very different price levels.
pub fn atr_percent(atr: f64, price: f64) -> Option<f64> {
    if !atr.is_finite() || !price.is_finite() || atr < 0.0 || price <= 0.0 {
        return None;
    }
    Some(100.0 * atr / price)
}

/// Incremental Wilder ATR: feed bars one at a time with [`Atr::update`].
///
/// Produces exactly the values [`atr_wilder`] produces for the same valid
/// bars. Invalid bars are ignored (state unchanged) and the current value
/// is returned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Atr {
    /// Look-back period; zero means the indicator never seeds.
    pub period: usize,
    /// Number of valid bars accepted so far.
    pub count: usize,
    /// Close of the most recent valid bar, if any.
    pub prev_close: Option<f64>,
    /// Running sum of true ranges while seeding.
    pub seed_sum: f64,
    /// Current ATR value once seeded.
    pub current: Option<f64>,
}

impl Default for Atr {
    fn default() -> Self {
        Self::new(DEFAULT_PERIOD)
    }
}

impl Atr {
    /// Creates an ATR with the given period (`0` never seeds).
    pub fn new(period: usize) -> Self {
        Self {
            period,
            count: 0,
            prev_close: None,
            seed_sum: 0.0,
            current: None,
        }
    }

    /// Creates an ATR with [`DEFAULT_PERIOD`].
    pub fn with_default_period() -> Self {
        Self::new(DEFAULT_PERIOD)
    }

    /// Returns `true` once enough valid bars have seeded a value.
    pub fn is_seeded(&self) -> bool {
        self.current.is_some()
    }

    /// The current ATR value, or `None` before seeding.
    pub fn value(&self) -> Option<f64> {
        self.current
    }

    /// Clears all state, keeping the configured period.
    pub fn reset(&mut self) {
        self.count = 0;
        self.prev_close = None;
        self.seed_sum = 0.0;
        self.current = None;
    }

    /// Feeds one bar and returns the ATR after it (`None` until seeded).
    ///
    /// Invalid bars (non-finite fields or `high < low`) and a zero period
    /// leave the state unchanged.
    pub fn update(&mut self, high: f64, low: f64, close: f64) -> Option<f64> {
        if self.period == 0 || !is_valid_bar(high, low, close) {
            return self.current;
        }
        let tr = true_range(high, low, self.prev_close)?;
        self.prev_close = Some(close);
        self.count = self.count.checked_add(1).unwrap_or(usize::MAX);
        match self.current {
            None => {
                self.seed_sum += tr;
                if self.count >= self.period {
                    self.current = Some(self.seed_sum / self.period as f64);
                }
            }
            Some(prev) => {
                let p = self.period as f64;
                self.current = Some(((prev * (p - 1.0)) + tr) / p);
            }
        }
        self.current
    }

    /// Feeds one [`Bar`]; equivalent to [`Atr::update`] on its fields.
    pub fn update_bar(&mut self, bar: Bar) -> Option<f64> {
        self.update(bar.high, bar.low, bar.close)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    fn sample_bars() -> Vec<Bar> {
        vec![
            Bar::new(10.0, 8.0, 9.0),
            Bar::new(11.0, 9.0, 10.0),
            Bar::new(12.0, 10.0, 11.0),
            Bar::new(11.0, 9.0, 10.0),
        ]
    }

    #[test]
    fn true_range_covers_gaps_and_first_bar() {
        approx(true_range(10.0, 8.0, None), 2.0);
        // Gap up: high - prev close dominates.
        approx(true_range(15.0, 13.0, Some(10.0)), 5.0);
        // Gap down: prev close - low dominates.
        approx(true_range(7.0, 5.0, Some(10.0)), 5.0);
        // Inside bar: plain range dominates.
        approx(true_range(10.5, 9.5, Some(10.0)), 1.0);
        assert!(true_range(8.0, 10.0, None).is_none());
        assert!(true_range(f64::NAN, 8.0, None).is_none());
        assert!(true_range(10.0, 8.0, Some(f64::INFINITY)).is_none());
    }

    #[test]
    fn wilder_seeds_with_average_then_smooths() {
        // True ranges: 2, 2, 2, 2 -> seed 2.0 at index 2, stays 2.0.
        let out = atr_wilder(&sample_bars(), 3);
        assert_eq!(out.len(), 4);
        assert!(out[0].is_none());
        assert!(out[1].is_none());
        approx(out[2], 2.0);
        approx(out[3], 2.0);
        approx(latest_atr(&sample_bars(), 3), 2.0);

        // True ranges 2, 4, 1 with period 2: seed (2+4)/2 = 3,
        // then ((3 * 1) + 1) / 2 = 2.
        let bars = vec![
            Bar::new(10.0, 8.0, 10.0),
            Bar::new(14.0, 10.0, 14.0),
            Bar::new(14.5, 13.5, 14.0),
        ];
        let out = atr_wilder(&bars, 2);
        assert!(out[0].is_none());
        approx(out[1], 3.0);
        approx(out[2], 2.0);
    }

    #[test]
    fn streaming_matches_batch() {
        let bars = sample_bars();
        let batch = atr_wilder(&bars, 2);
        let mut state = Atr::new(2);
        for (bar, expected) in bars.iter().zip(batch.iter()) {
            let got = state.update_bar(*bar);
            match (got, expected) {
                (None, None) => {}
                (Some(a), Some(b)) => assert!((a - b).abs() < 1e-9),
                _ => panic!("streaming {got:?} != batch {expected:?}"),
            }
        }
        assert!(state.is_seeded());
        assert_eq!(state.count, 4);
        state.reset();
        assert!(state.value().is_none());
        assert_eq!(state.count, 0);
    }

    #[test]
    fn sma_variant_and_percent() {
        // True ranges all 2.0, so every full window averages 2.0.
        let out = atr_sma(&sample_bars(), 2);
        assert!(out[0].is_none());
        approx(out[1], 2.0);
        approx(out[3], 2.0);
        approx(atr_percent(2.0, 50.0), 4.0);
        assert!(atr_percent(2.0, 0.0).is_none());
        assert!(atr_percent(-1.0, 50.0).is_none());
    }

    #[test]
    fn empty_short_and_invalid_inputs_do_not_panic() {
        assert!(atr_wilder(&[], 14).is_empty());
        assert!(true_ranges(&[]).is_empty());
        assert!(latest_atr(&sample_bars(), 14).is_none());
        assert!(atr_wilder(&sample_bars(), 0).iter().all(|v| v.is_none()));
        assert!(atr_sma(&sample_bars(), 0).iter().all(|v| v.is_none()));

        // An invalid bar yields None and does not break the chain:
        // valid true ranges are 2, 2, 2, seeding period 3 at the end.
        let bars = vec![
            Bar::new(10.0, 8.0, 9.0),
            Bar::new(f64::NAN, 0.0, 0.0),
            Bar::new(11.0, 9.0, 10.0),
            Bar::new(12.0, 10.0, 11.0),
        ];
        let out = atr_wilder(&bars, 3);
        assert!(out[1].is_none());
        approx(out[3], 2.0);

        let mut state = Atr::new(0);
        assert!(state.update(10.0, 8.0, 9.0).is_none());
        assert_eq!(state.count, 0);
    }

    #[test]
    fn slice_helpers_truncate_to_shortest() {
        let highs = [10.0, 11.0, 12.0];
        let lows = [8.0, 9.0];
        let closes = [9.0, 10.0, 11.0];
        let trs = true_ranges_from_slices(&highs, &lows, &closes);
        assert_eq!(trs.len(), 2);
        approx(trs[0], 2.0);
        approx(trs[1], 2.0);
        let out = atr_wilder_from_slices(&highs, &lows, &closes, 2);
        assert_eq!(out.len(), 2);
        approx(out[1], 2.0);
    }
}
