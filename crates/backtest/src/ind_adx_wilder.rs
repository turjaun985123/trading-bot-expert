//! Wilder's Average Directional Index (ADX) with +DM / -DM.
//!
//! Step 5 uses ADX14 only as one regime filter for the RSI family: `ADX14 < 25`
//! is treated as "ranging", so mean-reversion entries are allowed only while
//! trend strength is low. ADX measures trend strength, not direction and not
//! profitability; a low ADX does not imply any rule using it passes the
//! out-of-sample, after-cost gate.
//!
//! Definitions (Wilder, 1978), for `period = p`:
//!
//! - For bar `i > 0`: `up = high[i] - high[i-1]`, `down = low[i-1] - low[i]`.
//!   `+DM = up` when `up > down` and `up > 0`, else `0`; `-DM = down` when
//!   `down > up` and `down > 0`, else `0`. At most one is non-zero; equal
//!   excursions (inside/outside bars) give zero for both.
//! - True range is `max(high - low, |high - prev_close|, |low - prev_close|)`.
//! - TR, +DM and -DM are Wilder-smoothed as *sums*, not averages. The seed is
//!   the plain sum of the first `p` values (bars `1..=p`), so the first
//!   +DI / -DI / DX appear at index `p`. Later bars:
//!   `smoothed = smoothed - smoothed / p + current`.
//! - `+DI = 100 * smoothed(+DM) / smoothed(TR)`, likewise -DI; both are `0`
//!   when smoothed TR is `0` (flat bars).
//! - `DX = 100 * |+DI - -DI| / (+DI + -DI)`, or `0` when both DI are `0`.
//! - ADX seeds as the simple mean of the first `p` DX values (indices
//!   `p ..= 2p - 1`), so the first ADX is at index `2p - 1` (27 for ADX14).
//!   Later bars Wilder-smooth: `ADX = (ADX_prev * (p - 1) + DX) / p`.
//!
//! Seeding conventions differ between charting packages; the two-stage
//! seeding above is Wilder's original and is pinned by the tests, so values
//! may differ slightly from other tools during/shortly after warm-up.
//!
//! Semantics: output `i` uses only bars up to `i` (known at that close,
//! fillable at the next open, no look-ahead). Warm-up is `None`, never a
//! partial estimate: indices `< p` have no reading, indices `p .. 2p - 1`
//! have DI/DX but `adx: None`. Period zero yields `None` everywhere. An
//! invalid bar (any of high/low/close non-finite, or `high < low`) resets
//! all state, since the recursions have infinite memory and one bad bar must
//! not poison the tail; a full fresh warm-up is then required. Differing
//! slice lengths truncate to the shortest.

/// Default ADX period used by the Step 5 regime filter.
pub const ADX_DEFAULT_PERIOD: usize = 14;

/// Step 5 ranging threshold: entries require `ADX < 25` (strictly).
pub const ADX_RANGING_MAX: f64 = 25.0;

/// One bar's directional movement inputs: +DM, -DM, true range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirectionalMovement {
    pub plus_dm: f64,
    pub minus_dm: f64,
    pub true_range: f64,
}

/// One bar's directional indicators. `adx` is `None` until the DX
/// seed completes (index `2p - 1`); DI/DX exist from index `p`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdxReading {
    pub plus_di: f64,
    pub minus_di: f64,
    pub dx: f64,
    pub adx: Option<f64>,
}

fn bar_is_valid(high: f64, low: f64, close: f64) -> bool {
    high.is_finite() && low.is_finite() && close.is_finite() && high >= low
}

/// +DM, -DM and true range for one bar vs the previous bar;
/// `None` for non-finite inputs or `high < low`.
pub fn directional_movement(
    high: f64,
    low: f64,
    prev_high: f64,
    prev_low: f64,
    prev_close: f64,
) -> Option<DirectionalMovement> {
    if !bar_is_valid(high, low, prev_close) || !bar_is_valid(prev_high, prev_low, prev_close) {
        return None;
    }
    let up = high - prev_high;
    let down = prev_low - low;
    let plus_dm = if up > down && up > 0.0 { up } else { 0.0 };
    let minus_dm = if down > up && down > 0.0 { down } else { 0.0 };
    let true_range = (high - low)
        .max((high - prev_close).abs())
        .max((low - prev_close).abs());
    if plus_dm.is_finite() && minus_dm.is_finite() && true_range.is_finite() {
        Some(DirectionalMovement {
            plus_dm,
            minus_dm,
            true_range,
        })
    } else {
        None
    }
}

/// Computes DX from +DI/-DI: `100 * |+DI - -DI| / (+DI + -DI)`.
/// Both-zero DI gives `0.0`; negative/non-finite inputs give `None`.
pub fn dx_from_di(plus_di: f64, minus_di: f64) -> Option<f64> {
    if !plus_di.is_finite() || !minus_di.is_finite() || plus_di < 0.0 || minus_di < 0.0 {
        return None;
    }
    let sum = plus_di + minus_di;
    if sum == 0.0 {
        return Some(0.0);
    }
    Some((100.0 * (plus_di - minus_di).abs() / sum).clamp(0.0, 100.0))
}

/// Streaming Wilder ADX, fed one closed bar at a time;
/// equivalent to [`adx_wilder_series`]. Invalid bars reset it.
#[derive(Debug, Clone)]
pub struct WilderAdx {
    period: usize,
    prev_bar: Option<(f64, f64, f64)>,
    seed: (f64, f64, f64), // (TR, +DM, -DM) sums for first `period` bars
    seed_count: usize,
    smoothed: Option<(f64, f64, f64)>, // Wilder-smoothed (TR, +DM, -DM)
    dx_seed_sum: f64,
    dx_seed_count: usize,
    current: Option<AdxReading>,
}

impl WilderAdx {
    /// Creates a Wilder ADX, or `None` when `period` is zero.
    pub fn new(period: usize) -> Option<Self> {
        if period == 0 {
            return None;
        }
        Some(Self {
            period,
            prev_bar: None,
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

    /// Returns the period this instance was created with.
    pub fn period(&self) -> usize {
        self.period
    }

    /// Latest reading (`adx: None` until index `2 * period - 1`).
    pub fn current(&self) -> Option<AdxReading> {
        self.current
    }

    /// Current ADX value, or `None` during warm-up.
    pub fn adx(&self) -> Option<f64> {
        self.current.and_then(|reading| reading.adx)
    }

    /// True once ADX itself (not just DX) is available.
    pub fn is_ready(&self) -> bool {
        self.adx().is_some()
    }

    /// Clears all state, as if no bars had been seen.
    pub fn reset(&mut self) {
        self.prev_bar = None;
        self.seed = (0.0, 0.0, 0.0);
        self.seed_count = 0;
        self.smoothed = None;
        self.dx_seed_sum = 0.0;
        self.dx_seed_count = 0;
        self.current = None;
    }

    /// Feeds one closed bar; `None` during warm-up / invalid bar.
    pub fn update(&mut self, high: f64, low: f64, close: f64) -> Option<AdxReading> {
        if !bar_is_valid(high, low, close) {
            self.reset();
            return None;
        }
        let Some((prev_high, prev_low, prev_close)) = self.prev_bar else {
            self.prev_bar = Some((high, low, close));
            return None;
        };
        let m = directional_movement(high, low, prev_high, prev_low, prev_close)
            .expect("validated bars have directional movement");
        self.prev_bar = Some((high, low, close));
        let period = self.period as f64;
        let (smooth_tr, smooth_plus, smooth_minus) = match self.smoothed {
            Some((tr, plus, minus)) => {
                let next = (
                    tr - tr / period + m.true_range,
                    plus - plus / period + m.plus_dm,
                    minus - minus / period + m.minus_dm,
                );
                self.smoothed = Some(next);
                next
            }
            None => {
                self.seed.0 += m.true_range;
                self.seed.1 += m.plus_dm;
                self.seed.2 += m.minus_dm;
                self.seed_count += 1;
                if self.seed_count < self.period {
                    return None;
                }
                self.smoothed = Some(self.seed);
                self.seed
            }
        };
        let (plus_di, minus_di) = if smooth_tr > 0.0 {
            (
                (100.0 * smooth_plus / smooth_tr).clamp(0.0, 100.0),
                (100.0 * smooth_minus / smooth_tr).clamp(0.0, 100.0),
            )
        } else {
            (0.0, 0.0)
        };
        let dx = dx_from_di(plus_di, minus_di).expect("DI values are finite, non-negative");
        let adx = match self.current.and_then(|reading| reading.adx) {
            Some(prev) => Some(((prev * (period - 1.0) + dx) / period).clamp(0.0, 100.0)),
            None => {
                self.dx_seed_sum += dx;
                self.dx_seed_count += 1;
                if self.dx_seed_count == self.period {
                    Some((self.dx_seed_sum / period).clamp(0.0, 100.0))
                } else {
                    None
                }
            }
        };
        let reading = AdxReading {
            plus_di,
            minus_di,
            dx,
            adx,
        };
        self.current = Some(reading);
        Some(reading)
    }
}

/// Wilder ADX series for parallel high/low/close slices (length
/// = shortest input); `None` before `period`, `adx` from
/// `2 * period - 1`. Zero period yields `None` everywhere.
pub fn adx_wilder_series(
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    period: usize,
) -> Vec<Option<AdxReading>> {
    let n = highs.len().min(lows.len()).min(closes.len());
    let mut out = Vec::with_capacity(n);
    let Some(mut state) = WilderAdx::new(period) else {
        out.resize(n, None);
        return out;
    };
    for ((&high, &low), &close) in highs.iter().zip(lows).zip(closes).take(n) {
        out.push(state.update(high, low, close));
    }
    out
}

/// Just the ADX value series (the regime-filter input): `None`
/// until index `2 * period - 1` for clean data.
pub fn adx_value_series(
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    period: usize,
) -> Vec<Option<f64>> {
    adx_wilder_series(highs, lows, closes, period)
        .into_iter()
        .map(|reading| reading.and_then(|r| r.adx))
        .collect()
}

/// ADX at the last bar, or `None` if warming up / period is zero.
pub fn last_adx(highs: &[f64], lows: &[f64], closes: &[f64], period: usize) -> Option<f64> {
    let mut state = WilderAdx::new(period)?;
    let n = highs.len().min(lows.len()).min(closes.len());
    for ((&high, &low), &close) in highs.iter().zip(lows).zip(closes).take(n) {
        state.update(high, low, close);
    }
    state.adx()
}

/// True when the ranging gate is open: ADX available and strictly
/// below `max_adx` (25 in Step 5). Missing ADX closes the gate.
/// An open gate is not a profit signal.
pub fn ranging_gate_open(adx: Option<f64>, max_adx: f64) -> bool {
    match adx {
        Some(value) => value.is_finite() && max_adx.is_finite() && value < max_adx,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn directional_movement_rules() {
        // Up dominates: +DM only; TR includes the gap term.
        let m = directional_movement(12.0, 9.0, 10.0, 8.0, 9.0).unwrap();
        assert_close(m.plus_dm, 2.0);
        assert_close(m.minus_dm, 0.0);
        assert_close(m.true_range, 3.0);
        // Down dominates: -DM only.
        let m = directional_movement(10.0, 6.0, 11.0, 8.0, 10.0).unwrap();
        assert_close(m.plus_dm, 0.0);
        assert_close(m.minus_dm, 2.0);
        assert_close(m.true_range, 4.0);
        // Equal excursions (outside bar) and inside bar: both zero.
        for args in [(12.0, 6.0, 11.0, 7.0, 9.0), (10.5, 8.5, 11.0, 8.0, 9.0)] {
            let m = directional_movement(args.0, args.1, args.2, args.3, args.4).unwrap();
            assert_close(m.plus_dm, 0.0);
            assert_close(m.minus_dm, 0.0);
        }
        assert_eq!(directional_movement(9.0, 10.0, 11.0, 8.0, 9.0), None);
        assert_eq!(directional_movement(f64::NAN, 8.0, 11.0, 8.0, 9.0), None);
        assert_eq!(
            directional_movement(12.0, 9.0, 11.0, 8.0, f64::INFINITY),
            None
        );
        // DX helper edges.
        assert_close(dx_from_di(0.0, 0.0).unwrap(), 0.0);
        assert_close(dx_from_di(30.0, 10.0).unwrap(), 50.0);
        assert_close(dx_from_di(10.0, 30.0).unwrap(), 50.0);
        assert_close(dx_from_di(25.0, 0.0).unwrap(), 100.0);
        assert_close(dx_from_di(20.0, 20.0).unwrap(), 0.0);
        assert_eq!(dx_from_di(-1.0, 10.0), None);
        assert_eq!(dx_from_di(f64::NAN, 10.0), None);
    }

    #[test]
    fn hand_computed_seeding_and_smoothing_period_two() {
        // Period 2. i=1: +DM 2, -DM 0, TR 3. i=2: DM 0/0, TR 1.5.
        // Seed i=2: sTR 4.5, s+ 2, s- 0 -> +DI 400/9, DX 100.
        // i=3: -DM 1.5, TR 2 -> sTR 4.25, s+ 1, s- 1.5, DX 20;
        // ADX seeds as mean(100, 20) = 60 at i = 2p - 1 = 3.
        // i=4: flat repeat, TR 2 -> DX 20, ADX = (60 + 20) / 2 = 40.
        let highs = [10.0, 12.0, 11.0, 10.0, 10.0];
        let lows = [8.0, 9.0, 9.5, 8.0, 8.0];
        let closes = [9.0, 11.0, 10.0, 8.5, 8.5];
        let series = adx_wilder_series(&highs, &lows, &closes, 2);
        assert_eq!(series[0], None);
        assert_eq!(series[1], None);
        let r2 = series[2].unwrap();
        assert_close(r2.plus_di, 400.0 / 9.0);
        assert_close(r2.dx, 100.0);
        assert_eq!(r2.adx, None);
        let r3 = series[3].unwrap();
        assert_close(r3.plus_di, 100.0 / 4.25);
        assert_close(r3.minus_di, 150.0 / 4.25);
        assert_close(r3.dx, 20.0);
        assert_close(r3.adx.unwrap(), 60.0);
        assert_close(series[4].unwrap().dx, 20.0);
        assert_close(series[4].unwrap().adx.unwrap(), 40.0);
        assert_close(last_adx(&highs, &lows, &closes, 2).unwrap(), 40.0);
    }

    #[test]
    fn warmup_indices_for_adx14() {
        let n = 40;
        let highs: Vec<f64> = (0..n).map(|i| 101.0 + i as f64).collect();
        let lows: Vec<f64> = (0..n).map(|i| 100.0 + i as f64).collect();
        let closes: Vec<f64> = (0..n).map(|i| 100.5 + i as f64).collect();
        let series = adx_wilder_series(&highs, &lows, &closes, ADX_DEFAULT_PERIOD);
        for (i, entry) in series.iter().enumerate() {
            if i < ADX_DEFAULT_PERIOD {
                assert_eq!(*entry, None, "index {i} should have no reading");
            } else if i < 2 * ADX_DEFAULT_PERIOD - 1 {
                assert_eq!(entry.expect("DI/DX ready").adx, None, "index {i}");
            } else {
                assert!(entry.expect("reading").adx.is_some());
            }
        }
        let values = adx_value_series(&highs, &lows, &closes, ADX_DEFAULT_PERIOD);
        assert!(values[..2 * ADX_DEFAULT_PERIOD - 1]
            .iter()
            .all(Option::is_none));
        assert!(values[2 * ADX_DEFAULT_PERIOD - 1].is_some());
        let highs = [10.0, 11.0, 12.0];
        let lows = [9.0, 10.0];
        let closes = [9.5, 10.5, 11.5];
        let series = adx_wilder_series(&highs, &lows, &closes, 0);
        assert_eq!(series.len(), 2);
        assert!(series.iter().all(Option::is_none));
        assert!(adx_wilder_series(&[], &[], &[], 14).is_empty());
        assert_eq!(last_adx(&highs, &lows, &closes, 0), None);
        assert!(WilderAdx::new(0).is_none());
    }

    #[test]
    fn flat_bars_zero_and_steady_trends_adx_100() {
        let n = 60;
        let flat = vec![100.0; n];
        let last = adx_wilder_series(&flat, &flat, &flat, ADX_DEFAULT_PERIOD)[n - 1].unwrap();
        assert_close(last.plus_di, 0.0);
        assert_close(last.minus_di, 0.0);
        assert_close(last.adx.unwrap(), 0.0);
        assert!(ranging_gate_open(last.adx, ADX_RANGING_MAX));

        let rising = |base: f64| (0..n).map(|i| base + i as f64).collect::<Vec<f64>>();
        let up =
            adx_wilder_series(&rising(101.0), &rising(100.0), &rising(100.5), 14)[n - 1].unwrap();
        assert!(up.plus_di > up.minus_di);
        assert_close(up.minus_di, 0.0);
        assert_close(up.adx.unwrap(), 100.0);
        assert!(!ranging_gate_open(up.adx, ADX_RANGING_MAX));

        let falling = |base: f64| (0..n).map(|i| base - i as f64).collect::<Vec<f64>>();
        let down = adx_wilder_series(&falling(200.0), &falling(199.0), &falling(199.5), 14)[n - 1]
            .unwrap();
        assert!(down.minus_di > down.plus_di);
        assert_close(down.plus_di, 0.0);
        assert_close(down.adx.unwrap(), 100.0);
    }

    #[test]
    fn streaming_matches_series_and_bounds_hold() {
        // Deterministic pseudo-random walk, no external crates.
        let mut state = 0x9e37_79b9_u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((state >> 33) % 1000) as f64 / 100.0
        };
        let (mut highs, mut lows, mut closes) = (Vec::new(), Vec::new(), Vec::new());
        let mut price = 100.0;
        for _ in 0..300 {
            let open = price;
            price = (price + next() - 5.0).max(1.0);
            highs.push(open.max(price) + next());
            lows.push(open.min(price) - next());
            closes.push(price);
        }
        let series = adx_wilder_series(&highs, &lows, &closes, ADX_DEFAULT_PERIOD);
        for reading in series.iter().flatten() {
            for v in [reading.plus_di, reading.minus_di, reading.dx] {
                assert!((0.0..=100.0).contains(&v), "value {v} out of range");
            }
            if let Some(adx) = reading.adx {
                assert!((0.0..=100.0).contains(&adx));
            }
        }
        let mut streaming = WilderAdx::default_period();
        assert_eq!(streaming.period(), ADX_DEFAULT_PERIOD);
        for (i, ((&high, &low), &close)) in highs.iter().zip(&lows).zip(&closes).enumerate() {
            let value = streaming.update(high, low, close);
            assert_eq!(value, series[i], "mismatch at index {i}");
            assert_eq!(streaming.current(), value);
        }
        assert!(streaming.is_ready());
        assert_eq!(streaming.adx(), last_adx(&highs, &lows, &closes, 14));
    }

    #[test]
    fn invalid_bar_resets_and_ranging_gate_is_strict() {
        let mut state = WilderAdx::new(2).unwrap();
        let bars = [
            (10.0, 8.0, 9.0),
            (12.0, 9.0, 11.0),
            (11.0, 9.5, 10.0),
            (10.0, 8.0, 8.5),
        ];
        for (high, low, close) in bars {
            state.update(high, low, close);
        }
        assert!(state.is_ready());
        assert_eq!(state.update(f64::NAN, 8.0, 8.5), None);
        assert_eq!(state.current(), None);
        // Same bars again reproduce the hand-computed ADX of 60.
        let mut last = None;
        for (high, low, close) in bars {
            last = state.update(high, low, close);
        }
        assert_close(last.unwrap().adx.unwrap(), 60.0);
        state.reset();
        assert_eq!(state.current(), None);

        assert!(ranging_gate_open(Some(24.999), ADX_RANGING_MAX));
        assert!(!ranging_gate_open(Some(25.0), ADX_RANGING_MAX));
        assert!(!ranging_gate_open(None, ADX_RANGING_MAX));
        assert!(!ranging_gate_open(Some(f64::NAN), ADX_RANGING_MAX));
        assert!(!ranging_gate_open(Some(10.0), f64::NAN));
    }
}
