//! Property-style checks for ADX and ATR bounds.
//!
//! Standalone Wilder ADX/ATR implementations exercising two invariants:
//! every defined ADX value lies in `[0, 100]`, and every defined ATR value
//! is finite and non-negative. Both hold by construction: DX is
//! `100 * |+DI - -DI| / (+DI + -DI)`, a ratio in `[0, 100]` that Wilder
//! smoothing preserves, and ATR smooths true ranges, which are maxima of
//! absolute distances. Non-finite inputs are sanitised to `0.0` and swapped
//! high/low pairs reordered, so bounds hold even for malformed bars — a
//! guard rail, not a claim such data is meaningful. ADX/ATR describe trend
//! strength and volatility, not future returns or profitability.

/// One price bar reduced to the fields ADX and ATR need.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OhlcBar {
    /// Highest traded price in the bar.
    pub high: f64,
    /// Lowest traded price in the bar.
    pub low: f64,
    /// Closing price of the bar.
    pub close: f64,
}

impl OhlcBar {
    /// Creates a bar from its high, low, and close.
    pub fn new(high: f64, low: f64, close: f64) -> Self {
        Self { high, low, close }
    }
}

/// Returns `value` when finite, otherwise `0.0`.
fn finite_or_zero(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// Returns the bar's `(high, low)` with non-finite values sanitised and a
/// swapped pair reordered so `high >= low` always holds.
fn ordered_high_low(bar: &OhlcBar) -> (f64, f64) {
    let high = finite_or_zero(bar.high);
    let low = finite_or_zero(bar.low);
    if high >= low {
        (high, low)
    } else {
        (low, high)
    }
}

/// True range of one bar against the previous close: the largest of the
/// bar's range and its distances to the previous close. Always finite and
/// non-negative, including for swapped or non-finite inputs.
pub fn true_range(previous_close: f64, high: f64, low: f64) -> f64 {
    let bar = OhlcBar::new(high, low, previous_close);
    let (high, low) = ordered_high_low(&bar);
    let previous_close = finite_or_zero(previous_close);
    (high - low)
        .max((high - previous_close).abs())
        .max((low - previous_close).abs())
        .max(0.0)
}

/// True range for every bar; the first bar uses its own high-low range.
fn true_ranges(bars: &[OhlcBar]) -> Vec<f64> {
    let mut ranges = Vec::with_capacity(bars.len());
    let mut previous_close: Option<f64> = None;
    for bar in bars {
        let (high, low) = ordered_high_low(bar);
        let range = match previous_close {
            Some(previous) => true_range(previous, high, low),
            None => (high - low).max(0.0),
        };
        ranges.push(range);
        previous_close = Some(finite_or_zero(bar.close));
    }
    ranges
}

/// Wilder ATR series aligned with `bars`.
///
/// First defined at index `period - 1` (mean of the first `period` true
/// ranges), then Wilder-smoothed. `period == 0` yields all `None`; every
/// defined value is finite and non-negative.
pub fn atr_series(bars: &[OhlcBar], period: usize) -> Vec<Option<f64>> {
    let mut result = vec![None; bars.len()];
    if period == 0 || bars.len() < period {
        return result;
    }
    let ranges = true_ranges(bars);
    let period_f = period as f64;
    let mut atr = ranges[..period].iter().sum::<f64>() / period_f;
    result[period - 1] = Some(atr.max(0.0));
    for index in period..bars.len() {
        atr = (atr * (period_f - 1.0) + ranges[index]) / period_f;
        result[index] = Some(atr.max(0.0));
    }
    result
}

/// Directional movement `(plus_dm, minus_dm, true_range)` per bar; index
/// `0` is zeros (no previous bar) and at most one DM is non-zero per bar.
fn directional_movements(bars: &[OhlcBar]) -> Vec<(f64, f64, f64)> {
    let mut movements = Vec::with_capacity(bars.len());
    let mut previous: Option<(f64, f64, f64)> = None;
    for bar in bars {
        let (high, low) = ordered_high_low(bar);
        let close = finite_or_zero(bar.close);
        let movement = match previous {
            Some((prev_high, prev_low, prev_close)) => {
                let up = high - prev_high;
                let down = prev_low - low;
                let plus_dm = if up > down && up > 0.0 { up } else { 0.0 };
                let minus_dm = if down > up && down > 0.0 { down } else { 0.0 };
                (plus_dm, minus_dm, true_range(prev_close, high, low))
            }
            None => (0.0, 0.0, 0.0),
        };
        movements.push(movement);
        previous = Some((high, low, close));
    }
    movements
}

/// DX from Wilder-smoothed sums, clamped to `[0, 100]`; a flat market
/// yields `0.0` rather than a division by zero.
fn dx_from_smoothed(smoothed_tr: f64, smoothed_plus: f64, smoothed_minus: f64) -> f64 {
    if smoothed_tr <= 0.0 {
        return 0.0;
    }
    let plus_di = 100.0 * smoothed_plus / smoothed_tr;
    let minus_di = 100.0 * smoothed_minus / smoothed_tr;
    let denominator = plus_di + minus_di;
    if denominator <= 0.0 {
        return 0.0;
    }
    (100.0 * (plus_di - minus_di).abs() / denominator).clamp(0.0, 100.0)
}

/// Wilder DX series aligned with `bars`.
///
/// First defined at index `period`, after summing `period` directional
/// movements (bars `1..=period`); later values Wilder-smooth those sums.
/// `period == 0` yields all `None`; defined values lie in `[0, 100]`.
pub fn dx_series(bars: &[OhlcBar], period: usize) -> Vec<Option<f64>> {
    let mut result = vec![None; bars.len()];
    if period == 0 || bars.len() <= period {
        return result;
    }
    let movements = directional_movements(bars);
    let period_f = period as f64;
    let mut smoothed_plus = 0.0;
    let mut smoothed_minus = 0.0;
    let mut smoothed_tr = 0.0;
    for movement in &movements[1..=period] {
        smoothed_plus += movement.0;
        smoothed_minus += movement.1;
        smoothed_tr += movement.2;
    }
    result[period] = Some(dx_from_smoothed(smoothed_tr, smoothed_plus, smoothed_minus));
    for index in (period + 1)..bars.len() {
        let movement = movements[index];
        smoothed_plus = smoothed_plus - smoothed_plus / period_f + movement.0;
        smoothed_minus = smoothed_minus - smoothed_minus / period_f + movement.1;
        smoothed_tr = smoothed_tr - smoothed_tr / period_f + movement.2;
        result[index] = Some(dx_from_smoothed(smoothed_tr, smoothed_plus, smoothed_minus));
    }
    result
}

/// Wilder ADX series aligned with `bars` (Wilder smoothing of DX).
///
/// First defined at index `2 * period - 1` (mean of the first `period` DX
/// values). `period == 0` or too few bars yields all `None`; every defined
/// value lies in `[0, 100]`.
pub fn adx_series(bars: &[OhlcBar], period: usize) -> Vec<Option<f64>> {
    let mut result = vec![None; bars.len()];
    if period == 0 {
        return result;
    }
    let dx_values: Vec<(usize, f64)> = dx_series(bars, period)
        .into_iter()
        .enumerate()
        .filter_map(|(index, dx)| dx.map(|value| (index, value)))
        .collect();
    if dx_values.len() < period {
        return result;
    }
    let period_f = period as f64;
    let mut adx = dx_values[..period]
        .iter()
        .map(|(_, value)| value)
        .sum::<f64>()
        / period_f;
    result[dx_values[period - 1].0] = Some(adx.clamp(0.0, 100.0));
    for (index, dx) in &dx_values[period..] {
        adx = (adx * (period_f - 1.0) + dx) / period_f;
        result[*index] = Some(adx.clamp(0.0, 100.0));
    }
    result
}

/// Returns `true` when every defined value is finite and in `[0, 100]`.
pub fn all_adx_in_bounds(values: &[Option<f64>]) -> bool {
    values
        .iter()
        .copied()
        .flatten()
        .all(|value| value.is_finite() && (0.0..=100.0).contains(&value))
}

/// Returns `true` when every defined value is finite and non-negative.
pub fn all_atr_non_negative(values: &[Option<f64>]) -> bool {
    values
        .iter()
        .copied()
        .flatten()
        .all(|value| value.is_finite() && value >= 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic xorshift64* generator; property inputs must be
    /// reproducible without external crates.
    struct Generator {
        state: u64,
    }

    impl Generator {
        fn new(seed: u64) -> Self {
            Self { state: seed | 1 }
        }

        fn next_u64(&mut self) -> u64 {
            let mut x = self.state;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.state = x;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        /// Uniform value in `[0, 1)` from the top 53 bits.
        fn next_unit(&mut self) -> f64 {
            (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
        }
    }

    /// Random-walk bars with the given per-bar drift and volatility.
    fn generated_bars(seed: u64, count: usize, drift: f64, volatility: f64) -> Vec<OhlcBar> {
        let mut generator = Generator::new(seed);
        let mut price = 100.0;
        let mut bars = Vec::with_capacity(count);
        for _ in 0..count {
            let open = price;
            let step = drift + (generator.next_unit() - 0.5) * 2.0 * volatility;
            let close = (open + step).max(1.0);
            let high = open.max(close) + generator.next_unit() * volatility;
            let low = (open.min(close) - generator.next_unit() * volatility).max(0.01);
            bars.push(OhlcBar::new(high, low, close));
            price = close;
        }
        bars
    }

    fn assert_close(actual: f64, expected: f64, epsilon: f64) {
        assert!(
            (actual - expected).abs() <= epsilon,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn adx_stays_in_bounds_for_generated_series() {
        for seed in [1_u64, 7, 42, 1_234, 98_765] {
            for (drift, volatility) in [(0.0, 1.0), (0.3, 0.5), (-0.3, 2.0), (0.0, 8.0)] {
                let bars = generated_bars(seed, 300, drift, volatility);
                for period in [2_usize, 7, 14, 21] {
                    let adx = adx_series(&bars, period);
                    assert_eq!(adx.len(), bars.len());
                    assert!(all_adx_in_bounds(&adx), "seed {seed} period {period}");
                    assert!(
                        adx.iter().flatten().count() > 200,
                        "expected many defined ADX values"
                    );
                    assert!(all_adx_in_bounds(&dx_series(&bars, period)));
                }
            }
        }
    }

    #[test]
    fn atr_is_non_negative_for_generated_series() {
        for seed in [3_u64, 11, 99, 5_555, 777_777] {
            for (drift, volatility) in [(0.0, 0.1), (0.5, 1.0), (-0.5, 3.0), (0.0, 20.0)] {
                let bars = generated_bars(seed, 300, drift, volatility);
                for period in [1_usize, 7, 14, 28] {
                    let atr = atr_series(&bars, period);
                    assert_eq!(atr.len(), bars.len());
                    assert!(all_atr_non_negative(&atr), "seed {seed} period {period}");
                }
            }
        }
    }

    #[test]
    fn flat_series_has_zero_atr_and_adx() {
        let bars = vec![OhlcBar::new(50.0, 50.0, 50.0); 80];
        for value in atr_series(&bars, 14).into_iter().flatten() {
            assert_close(value, 0.0, 1e-12);
        }
        let adx = adx_series(&bars, 14);
        assert!(adx.iter().flatten().count() > 0);
        for value in adx.into_iter().flatten() {
            assert_close(value, 0.0, 1e-12);
        }
    }

    #[test]
    fn strong_trends_have_elevated_but_bounded_adx() {
        for direction in [1.0_f64, -1.0] {
            let bars: Vec<OhlcBar> = (0..120)
                .map(|i| {
                    let close = 200.0 + direction * i as f64;
                    OhlcBar::new(close + 0.1, close - 0.1, close)
                })
                .collect();
            let adx = adx_series(&bars, 14);
            assert!(all_adx_in_bounds(&adx));
            let last = adx.iter().flatten().last().copied().unwrap_or(0.0);
            assert!(last > 90.0, "trend ADX should be elevated, got {last}");
            assert!(all_atr_non_negative(&atr_series(&bars, 14)));
        }
    }

    #[test]
    fn choppy_series_stays_in_bounds() {
        let bars: Vec<OhlcBar> = (0..200)
            .map(|i| {
                let close = if i % 2 == 0 { 101.0 } else { 99.0 };
                OhlcBar::new(close + 0.5, close - 0.5, close)
            })
            .collect();
        assert!(all_adx_in_bounds(&adx_series(&bars, 14)));
        assert!(all_atr_non_negative(&atr_series(&bars, 14)));
    }

    #[test]
    fn gapping_series_stays_in_bounds() {
        let mut bars = generated_bars(2_026, 200, 0.0, 1.0);
        for (index, bar) in bars.iter_mut().enumerate() {
            if index % 17 == 16 {
                // A sudden gap: shift the whole bar far from the last close.
                let shift = if index % 34 == 16 { 40.0 } else { -35.0 };
                bar.high = (bar.high + shift).max(1.0);
                bar.low = (bar.low + shift).max(0.5);
                bar.close = (bar.close + shift).max(0.75);
            }
        }
        assert!(all_adx_in_bounds(&adx_series(&bars, 14)));
        assert!(all_atr_non_negative(&atr_series(&bars, 14)));
    }

    #[test]
    fn short_empty_and_zero_period_inputs_are_all_none() {
        let empty: Vec<OhlcBar> = Vec::new();
        assert!(atr_series(&empty, 14).is_empty());
        assert!(adx_series(&empty, 14).is_empty());

        let short = generated_bars(5, 10, 0.1, 1.0);
        assert!(atr_series(&short, 14).iter().all(Option::is_none));
        assert!(adx_series(&short, 14).iter().all(Option::is_none));

        let long = generated_bars(5, 100, 0.1, 1.0);
        assert!(atr_series(&long, 0).iter().all(Option::is_none));
        assert!(dx_series(&long, 0).iter().all(Option::is_none));
        assert!(adx_series(&long, 0).iter().all(Option::is_none));
    }

    #[test]
    fn first_defined_indices_match_wilder_warmup() {
        let bars = generated_bars(9, 100, 0.2, 1.0);
        let atr = atr_series(&bars, 14);
        assert!(atr[..13].iter().all(Option::is_none));
        assert!(atr[13].is_some());

        let dx = dx_series(&bars, 14);
        assert!(dx[..14].iter().all(Option::is_none));
        assert!(dx[14].is_some());

        let adx = adx_series(&bars, 14);
        assert!(adx[..27].iter().all(Option::is_none));
        assert!(adx[27].is_some());
    }

    #[test]
    fn true_range_is_non_negative_for_malformed_inputs() {
        for (previous, high, low) in [
            (100.0, 90.0, 110.0),
            (100.0, f64::NAN, 90.0),
            (f64::INFINITY, 110.0, 90.0),
            (100.0, f64::NEG_INFINITY, f64::NAN),
            (-50.0, -40.0, -60.0),
        ] {
            let range = true_range(previous, high, low);
            assert!(range.is_finite() && range >= 0.0, "got {range}");
        }
        assert_close(true_range(100.0, 105.0, 95.0), 10.0, 1e-12);
        assert_close(true_range(100.0, 120.0, 110.0), 20.0, 1e-12);
    }

    #[test]
    fn malformed_bars_still_satisfy_both_bounds() {
        let mut bars = generated_bars(31, 120, 0.0, 2.0);
        bars[10] = OhlcBar::new(f64::NAN, f64::INFINITY, f64::NAN);
        bars[20] = OhlcBar::new(1.0, 500.0, 250.0);
        assert!(all_adx_in_bounds(&adx_series(&bars, 14)));
        assert!(all_atr_non_negative(&atr_series(&bars, 14)));
    }

    #[test]
    fn atr_scales_with_price_and_adx_is_scale_invariant() {
        let bars = generated_bars(64, 200, 0.1, 1.5);
        let scaled: Vec<OhlcBar> = bars
            .iter()
            .map(|bar| OhlcBar::new(bar.high * 3.0, bar.low * 3.0, bar.close * 3.0))
            .collect();

        let atr = atr_series(&bars, 14);
        let scaled_atr = atr_series(&scaled, 14);
        for (base, tripled) in atr.iter().zip(scaled_atr.iter()) {
            if let (Some(base), Some(tripled)) = (base, tripled) {
                assert_close(*tripled, base * 3.0, 1e-9);
            }
        }

        let adx = adx_series(&bars, 14);
        let scaled_adx = adx_series(&scaled, 14);
        for (base, tripled) in adx.iter().zip(scaled_adx.iter()) {
            if let (Some(base), Some(tripled)) = (base, tripled) {
                assert_close(*tripled, *base, 1e-9);
            }
        }
    }
}
