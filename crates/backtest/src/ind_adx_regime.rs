//! Wilder's Average Directional Index (ADX) and regime classes.
//!
//! Step 5 uses ADX14 as one regime filter for the RSI family: entries are
//! only allowed while `ADX14 < 25`, the conventional "ranging" reading.
//! `25 <= ADX < 40` is trending, `ADX >= 40` a strong trend. Those are
//! Wilder's conventions, not fitted values, and a regime label only
//! describes recent price movement; it carries no profit claim.
//!
//! Definitions (Wilder, 1978), per bar after the first: `+DM` is
//! `high - prev_high` when that exceeds `prev_low - low` and is positive,
//! otherwise zero; `-DM` mirrors it, equal moves give zero for both.
//! True range is the largest of `high - low`,
//! `|high - prev_close|`, `|low - prev_close|`. True range and
//! both DMs are Wilder-smoothed running sums (seeded with the sum
//! of the first `period` observations, then `S = S - S/period +
//! new`). With `+DI = 100*smoothed(+DM)/smoothed(TR)`, `-DI`
//! likewise, `DX = 100*|+DI - -DI|/(+DI + -DI)` (0 if both DIs 0);
//! ADX smooths DX likewise, seeded by its first mean.
//!
//! ADX is directionless (a steady downtrend scores as high as an uptrend)
//! and lagging. Output `i` uses only bars up to `i`, so a signal from it
//! is known at that close and can fill at the next open, no look-ahead.
//! The first ADX needs `2 * period` bars (index `2 * period - 1` clean);
//! earlier indices are `None`, never partial, zero period `None` always.
//! An invalid bar (non-finite high/low/close, or `high < low`) resets
//! the state, requiring fresh warm-up. Slices truncate to the shortest.

/// Default ADX period used by the Step 5 regime filter.
pub const ADX_DEFAULT_PERIOD: usize = 14;
/// ADX at/above this is trending; Step 5 requires strictly below.
pub const ADX_TRENDING_THRESHOLD: f64 = 25.0;
/// ADX at or above this value is classified as a strong trend.
pub const ADX_STRONG_THRESHOLD: f64 = 40.0;

/// Market regime implied by an ADX reading, partitioning `[0, 100]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdxRegime {
    /// `ADX < 25`: no dominant directional movement.
    Ranging,
    /// `25 <= ADX < 40`: a trend is present.
    Trending,
    /// `ADX >= 40`: a strong trend is present.
    StrongTrend,
}

/// Classifies one ADX value; `None` when non-finite or outside
/// `[0, 100]`. Boundaries go to the higher class (25, 40).
pub fn classify_adx(adx: f64) -> Option<AdxRegime> {
    if !adx.is_finite() || !(0.0..=100.0).contains(&adx) {
        None
    } else if adx < ADX_TRENDING_THRESHOLD {
        Some(AdxRegime::Ranging)
    } else if adx < ADX_STRONG_THRESHOLD {
        Some(AdxRegime::Trending)
    } else {
        Some(AdxRegime::StrongTrend)
    }
}

/// Classifies an optional ADX value, preserving `None` (warm-up).
pub fn classify_adx_option(adx: Option<f64>) -> Option<AdxRegime> {
    adx.and_then(classify_adx)
}

/// True when the Step 5 ranging gate is open: ADX available and
/// strictly below [`ADX_TRENDING_THRESHOLD`]. Missing ADX closes it.
pub fn adx_ranging_gate_open(adx: Option<f64>) -> bool {
    matches!(classify_adx_option(adx), Some(AdxRegime::Ranging))
}

/// True when high/low/close are usable: finite and `high >= low`.
fn bar_is_valid(high: f64, low: f64, close: f64) -> bool {
    high.is_finite() && low.is_finite() && close.is_finite() && high >= low
}

/// Wilder's directional movement `(+DM, -DM)` vs the previous
/// bar; at most one component is non-zero. `None` on bad input.
pub fn directional_movement(
    high: f64,
    low: f64,
    prev_high: f64,
    prev_low: f64,
) -> Option<(f64, f64)> {
    if !high.is_finite() || !low.is_finite() || !prev_high.is_finite() || !prev_low.is_finite() {
        return None;
    }
    if high < low || prev_high < prev_low {
        return None;
    }
    let up = high - prev_high;
    let down = prev_low - low;
    let plus = if up > down && up > 0.0 { up } else { 0.0 };
    let minus = if down > up && down > 0.0 { down } else { 0.0 };
    Some((plus, minus))
}

/// Streaming Wilder ADX state, fed one closed bar at a time.
#[derive(Debug, Clone)]
pub struct WilderAdx {
    period: usize,
    prev: Option<(f64, f64, f64)>,
    seed: (f64, f64, f64),
    seed_count: usize,
    smoothed: Option<(f64, f64, f64)>,
    dx_seed_sum: f64,
    dx_seed_count: usize,
    current: Option<f64>,
}

impl WilderAdx {
    /// Creates a Wilder ADX, or `None` when `period` is zero.
    pub fn new(period: usize) -> Option<Self> {
        if period == 0 {
            return None;
        }
        Some(Self {
            period,
            prev: None,
            seed: (0.0, 0.0, 0.0),
            seed_count: 0,
            smoothed: None,
            dx_seed_sum: 0.0,
            dx_seed_count: 0,
            current: None,
        })
    }

    /// Creates a Wilder ADX with the default period of 14.
    pub fn default_period() -> Self {
        Self::new(ADX_DEFAULT_PERIOD).expect("default ADX period is non-zero")
    }

    /// The period this instance was created with.
    pub fn period(&self) -> usize {
        self.period
    }

    /// Current ADX, or `None` during warm-up / after a reset.
    pub fn value(&self) -> Option<f64> {
        self.current
    }

    /// Current regime, or `None` while ADX is unknown.
    pub fn regime(&self) -> Option<AdxRegime> {
        classify_adx_option(self.current)
    }

    /// Clears all state, as if no bars had been seen.
    pub fn reset(&mut self) {
        self.prev = None;
        self.seed = (0.0, 0.0, 0.0);
        self.seed_count = 0;
        self.smoothed = None;
        self.dx_seed_sum = 0.0;
        self.dx_seed_count = 0;
        self.current = None;
    }

    /// Feeds one closed bar; `None` while warming up / invalid.
    pub fn update(&mut self, high: f64, low: f64, close: f64) -> Option<f64> {
        if !bar_is_valid(high, low, close) {
            self.reset();
            return None;
        }
        let (prev_high, prev_low, prev_close) = match self.prev {
            Some(prev) => prev,
            None => {
                self.prev = Some((high, low, close));
                return None;
            }
        };
        self.prev = Some((high, low, close));
        // Both bars were validated, so this cannot be `None`.
        let (plus_dm, minus_dm) =
            directional_movement(high, low, prev_high, prev_low).unwrap_or((0.0, 0.0));
        let true_range = (high - low)
            .max((high - prev_close).abs())
            .max((low - prev_close).abs());
        let period = self.period as f64;
        let (smooth_tr, smooth_plus, smooth_minus) = match self.smoothed {
            Some((tr, plus, minus)) => {
                let next = (
                    tr - tr / period + true_range,
                    plus - plus / period + plus_dm,
                    minus - minus / period + minus_dm,
                );
                self.smoothed = Some(next);
                next
            }
            None => {
                self.seed.0 += true_range;
                self.seed.1 += plus_dm;
                self.seed.2 += minus_dm;
                self.seed_count += 1;
                if self.seed_count < self.period {
                    return None;
                }
                self.smoothed = Some(self.seed);
                self.seed
            }
        };
        let dx = if smooth_tr > 0.0 {
            let plus_di = 100.0 * smooth_plus / smooth_tr;
            let minus_di = 100.0 * smooth_minus / smooth_tr;
            let total = plus_di + minus_di;
            if total > 0.0 {
                100.0 * (plus_di - minus_di).abs() / total
            } else {
                0.0
            }
        } else {
            0.0
        };
        match self.current {
            Some(prev_adx) => {
                let adx = ((period - 1.0) * prev_adx + dx) / period;
                self.current = Some(adx);
                Some(adx)
            }
            None => {
                self.dx_seed_sum += dx;
                self.dx_seed_count += 1;
                if self.dx_seed_count == self.period {
                    let adx = self.dx_seed_sum / period;
                    self.current = Some(adx);
                    Some(adx)
                } else {
                    None
                }
            }
        }
    }
}

/// Wilder ADX series for parallel high/low/close slices (shortest
/// wins); `Some` after `2 * period` valid bars, zero period `None`.
pub fn adx_series(highs: &[f64], lows: &[f64], closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let n = highs.len().min(lows.len()).min(closes.len());
    let mut out = Vec::with_capacity(n);
    let Some(mut adx) = WilderAdx::new(period) else {
        out.resize(n, None);
        return out;
    };
    for ((&high, &low), &close) in highs.iter().zip(lows).zip(closes).take(n) {
        out.push(adx.update(high, low, close));
    }
    out
}

/// Regime series; `None` wherever ADX is warming up / invalid.
pub fn adx_regime_series(
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    period: usize,
) -> Vec<Option<AdxRegime>> {
    adx_series(highs, lows, closes, period)
        .into_iter()
        .map(classify_adx_option)
        .collect()
}

/// Tallies of regime labels; `unknown` is warm-up/invalid bars.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AdxRegimeCounts {
    /// Bars classified [`AdxRegime::Ranging`] (`ADX < 25`).
    pub ranging: usize,
    /// Bars classified [`AdxRegime::Trending`] (`25 <= ADX < 40`).
    pub trending: usize,
    /// Bars classified [`AdxRegime::StrongTrend`] (`ADX >= 40`).
    pub strong_trend: usize,
    /// Bars with no ADX (warm-up or invalid data).
    pub unknown: usize,
}

/// Counts regime labels, e.g. from [`adx_regime_series`].
pub fn adx_regime_counts(regimes: &[Option<AdxRegime>]) -> AdxRegimeCounts {
    let mut counts = AdxRegimeCounts::default();
    for regime in regimes {
        match regime {
            Some(AdxRegime::Ranging) => counts.ranging += 1,
            Some(AdxRegime::Trending) => counts.trending += 1,
            Some(AdxRegime::StrongTrend) => counts.strong_trend += 1,
            None => counts.unknown += 1,
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use AdxRegime::{Ranging, StrongTrend, Trending};

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn classify_boundaries_and_invalid_values() {
        let values = [0.0, 24.999, 25.0, 39.999, 40.0, 100.0];
        let expected = [
            Ranging,
            Ranging,
            Trending,
            Trending,
            StrongTrend,
            StrongTrend,
        ];
        for (adx, expected) in values.into_iter().zip(expected) {
            assert_eq!(classify_adx(adx), Some(expected), "adx {adx}");
        }
        for bad in [-0.1, 100.1, f64::NAN, f64::INFINITY] {
            assert_eq!(classify_adx(bad), None);
        }
        assert_eq!(classify_adx_option(None), None);
        assert!(adx_ranging_gate_open(Some(24.9)));
        assert!(!adx_ranging_gate_open(Some(25.0)));
        assert!(!adx_ranging_gate_open(None));
    }

    #[test]
    fn directional_movement_picks_the_larger_side_only() {
        // Larger side wins; equal moves / no new extreme give zero.
        let check = |h, l, ph, pl, want_plus, want_minus| {
            let (plus, minus) = directional_movement(h, l, ph, pl).unwrap();
            assert_close(plus, want_plus);
            assert_close(minus, want_minus);
        };
        check(13.0, 9.0, 10.0, 10.0, 3.0, 0.0);
        check(11.0, 7.0, 10.0, 10.0, 0.0, 3.0);
        check(11.0, 9.0, 10.0, 10.0, 0.0, 0.0);
        check(10.0, 10.0, 11.0, 9.0, 0.0, 0.0);
        assert_eq!(directional_movement(9.0, 10.0, 10.0, 9.0), None);
        assert_eq!(directional_movement(f64::NAN, 9.0, 10.0, 9.0), None);
    }

    #[test]
    fn hand_computed_period_two_series() {
        // Bars 1-2 seed TR=6, +DM=3, -DM=0 (DX=100); bar 3 gives
        // DX=20, so ADX seed mean(100,20)=60 at index 3; bar 4
        // DX=100/3, so ADX=(60 + 100/3)/2 = 140/3.
        let highs = [10.0, 12.0, 13.0, 12.0, 11.0];
        let lows = [8.0, 9.0, 10.0, 9.0, 8.0];
        let closes = [9.0, 11.0, 12.0, 10.0, 9.0];
        let adx = adx_series(&highs, &lows, &closes, 2);
        assert_eq!(&adx[..3], &[None, None, None]);
        assert_close(adx[3].unwrap(), 60.0);
        assert_close(adx[4].unwrap(), 140.0 / 3.0);
        assert_eq!(
            adx_regime_series(&highs, &lows, &closes, 2)[3],
            Some(StrongTrend)
        );
    }

    #[test]
    fn steady_trend_scores_100_in_either_direction() {
        // Directionless: clean drift up or down both saturate.
        for step in [2.0, -2.0] {
            let (mut highs, mut lows, mut closes) = (Vec::new(), Vec::new(), Vec::new());
            for i in 0..60 {
                let base = 100.0 + step * i as f64;
                let (low, high) = if step >= 0.0 {
                    (base, base + 1.0)
                } else {
                    (base - 1.0, base)
                };
                lows.push(low);
                highs.push(high);
                closes.push(if step >= 0.0 { high } else { low });
            }
            let adx = adx_series(&highs, &lows, &closes, ADX_DEFAULT_PERIOD);
            assert_eq!(adx[2 * ADX_DEFAULT_PERIOD - 2], None, "step {step} warm-up");
            assert_close(adx[2 * ADX_DEFAULT_PERIOD - 1].unwrap(), 100.0);
            assert_close(adx[59].unwrap(), 100.0);
            assert!(!adx_ranging_gate_open(adx[59]));
        }
    }

    #[test]
    fn flat_and_choppy_markets_are_ranging() {
        let n = 60;
        let adx = adx_series(&vec![110.0; n], &vec![100.0; n], &vec![105.0; n], 14);
        assert_close(adx[n - 1].unwrap(), 0.0);
        assert!(adx_ranging_gate_open(adx[n - 1]));
        // Alternating bars: +DM and -DM cancel over time.
        let (mut highs, mut lows, mut closes) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..80_usize {
            let shift = if i.is_multiple_of(2) { 0.0 } else { 2.0 };
            highs.push(110.0 + shift);
            lows.push(100.0 + shift);
            closes.push(105.0 + shift);
        }
        let adx = adx_series(&highs, &lows, &closes, ADX_DEFAULT_PERIOD);
        let last = adx[79].unwrap();
        assert!(last < ADX_TRENDING_THRESHOLD, "choppy ADX was {last}");
        assert_eq!(classify_adx(last), Some(Ranging));
    }

    #[test]
    fn zero_period_empty_mismatched_and_period_one() {
        let (highs, lows, closes) = ([10.0, 11.0, 12.0], [9.0, 10.0], [9.5, 10.5, 11.5]);
        assert_eq!(adx_series(&highs, &lows, &closes, 14).len(), 2);
        assert_eq!(adx_series(&highs, &lows, &closes, 0), vec![None, None]);
        assert!(adx_series(&[], &[], &[], 14).is_empty());
        assert!(WilderAdx::new(0).is_none());
        // Period 1 seeds both stages from one observation.
        let adx = adx_series(&[101.0, 103.0], &[100.0, 102.0], &[101.0, 103.0], 1);
        assert_eq!(adx[0], None);
        assert_close(adx[1].unwrap(), 100.0);
    }

    #[test]
    fn invalid_bar_resets_and_requires_fresh_warm_up() {
        let bars = [
            (10.0, 8.0, 9.0),
            (12.0, 9.0, 11.0),
            (13.0, 10.0, 12.0),
            (12.0, 9.0, 10.0),
        ];
        let mut adx = WilderAdx::new(2).unwrap();
        assert_eq!(adx.period(), 2);
        for &(h, l, c) in &bars[..3] {
            assert_eq!(adx.update(h, l, c), None);
        }
        assert_close(adx.update(bars[3].0, bars[3].1, bars[3].2).unwrap(), 60.0);
        assert_eq!(adx.regime(), Some(StrongTrend));
        assert_eq!(adx.update(f64::NAN, 9.0, 10.0), None);
        assert_eq!(adx.value(), None);
        assert_eq!(adx.regime(), None);
        for &(h, l, c) in &bars[..3] {
            assert_eq!(adx.update(h, l, c), None);
        }
        assert_close(adx.update(bars[3].0, bars[3].1, bars[3].2).unwrap(), 60.0);
    }

    #[test]
    fn streaming_matches_series() {
        // Deterministic pseudo-random walk, no external crates.
        let mut state = 0x9e37_u64;
        let mut next = move || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((state >> 33) % 1000) as f64 / 100.0
        };
        let (mut highs, mut lows, mut closes) = (Vec::new(), Vec::new(), Vec::new());
        let mut price = 100.0;
        for _ in 0..200 {
            let open = price;
            price = (price + next() - 5.0).max(1.0);
            highs.push(open.max(price) + next());
            lows.push(open.min(price) - next());
            closes.push(price);
        }
        let series = adx_series(&highs, &lows, &closes, ADX_DEFAULT_PERIOD);
        let mut streaming = WilderAdx::default_period();
        for i in 0..highs.len() {
            match (streaming.update(highs[i], lows[i], closes[i]), series[i]) {
                (None, None) => assert_eq!(streaming.value(), None),
                (Some(a), Some(b)) => {
                    assert_close(a, b);
                    assert!((0.0..=100.0).contains(&a), "ADX out of range: {a}");
                }
                _ => panic!("streaming/series mismatch at index {i}"),
            }
        }
        assert!(streaming.value().is_some());
    }

    #[test]
    fn regime_counts_tally_labels_and_unknowns() {
        let regimes = [
            None,
            Some(Ranging),
            Some(Ranging),
            Some(Trending),
            Some(StrongTrend),
            None,
        ];
        let counts = adx_regime_counts(&regimes);
        let expected = AdxRegimeCounts {
            ranging: 2,
            trending: 1,
            strong_trend: 1,
            unknown: 2,
        };
        assert_eq!(counts, expected);
        assert_eq!(adx_regime_counts(&[]), AdxRegimeCounts::default());
        assert_eq!(adx_regime_counts(&[None]).unknown, 1);
    }
}
