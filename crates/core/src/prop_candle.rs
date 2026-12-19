//! Property-style tests for candle invariants.
//!
//! This module is fully standalone (std only) and market-agnostic. It
//! defines a minimal OHLCV candle, the invariants every well-formed candle
//! and candle series must satisfy, and a deterministic pseudo-random
//! generator used to exercise those invariants over many generated inputs
//! without any external property-testing crate.
//!
//! Invariants checked here:
//! - all prices and the volume are finite;
//! - prices are strictly positive and volume is non-negative;
//! - `low <= min(open, close) <= max(open, close) <= high`;
//! - the body plus both wicks equals the total range;
//! - series timestamps are strictly increasing by a positive interval.
//!
//! No network access, no API keys, and no venue-specific assumptions are
//! involved: candles are plain data, wherever they came from.

/// Tolerance used when comparing derived floating-point quantities.
pub const EPSILON: f64 = 1e-9;

/// A single OHLCV candle. Prices are plain `f64` values in quote units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Candle open time, milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// First traded price in the interval.
    pub open: f64,
    /// Highest traded price in the interval.
    pub high: f64,
    /// Lowest traded price in the interval.
    pub low: f64,
    /// Last traded price in the interval.
    pub close: f64,
    /// Traded volume in base units; never negative for a valid candle.
    pub volume: f64,
}

impl Candle {
    /// Builds a candle from raw parts without normalising them, so tests
    /// can also construct deliberately invalid candles.
    pub fn new(open_time_ms: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Self {
        Self {
            open_time_ms,
            open,
            high,
            low,
            close,
            volume,
        }
    }

    /// Absolute size of the candle body, `|close - open|`.
    pub fn body(&self) -> f64 {
        (self.close - self.open).abs()
    }

    /// Total traded range, `high - low`.
    pub fn range(&self) -> f64 {
        self.high - self.low
    }

    /// Upper wick length: distance from the body top to the high.
    pub fn upper_wick(&self) -> f64 {
        self.high - self.open.max(self.close)
    }

    /// Lower wick length: distance from the low to the body bottom.
    pub fn lower_wick(&self) -> f64 {
        self.open.min(self.close) - self.low
    }

    /// True when the close is above the open (within no tolerance).
    pub fn is_bullish(&self) -> bool {
        self.close > self.open
    }

    /// True when the close is below the open.
    pub fn is_bearish(&self) -> bool {
        self.close < self.open
    }

    /// True when open and close agree to within [`EPSILON`].
    pub fn is_doji(&self) -> bool {
        self.body() <= EPSILON
    }

    /// Midpoint of the traded range, `(high + low) / 2`.
    pub fn midpoint(&self) -> f64 {
        (self.high + self.low) / 2.0
    }
}

/// A single way a candle or candle series can break its invariants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandleViolation {
    /// A price or the volume was NaN or infinite.
    NonFinite,
    /// A price was zero or negative.
    NonPositivePrice,
    /// The volume was negative.
    NegativeVolume,
    /// `high` was below `max(open, close)`.
    HighBelowBody,
    /// `low` was above `min(open, close)`.
    LowAboveBody,
    /// Body plus wicks did not add up to the range.
    RangeDecomposition,
    /// A timestamp did not strictly increase within a series.
    NonIncreasingTime,
    /// Consecutive timestamps were not spaced by the expected interval.
    WrongInterval,
}

/// Checks every single-candle invariant, returning the first violation.
pub fn check_candle(candle: &Candle) -> Result<(), CandleViolation> {
    let values = [
        candle.open,
        candle.high,
        candle.low,
        candle.close,
        candle.volume,
    ];
    if values.iter().any(|value| !value.is_finite()) {
        return Err(CandleViolation::NonFinite);
    }
    if candle.open <= 0.0 || candle.high <= 0.0 || candle.low <= 0.0 || candle.close <= 0.0 {
        return Err(CandleViolation::NonPositivePrice);
    }
    if candle.volume < 0.0 {
        return Err(CandleViolation::NegativeVolume);
    }
    if candle.high < candle.open.max(candle.close) {
        return Err(CandleViolation::HighBelowBody);
    }
    if candle.low > candle.open.min(candle.close) {
        return Err(CandleViolation::LowAboveBody);
    }
    let decomposed = candle.body() + candle.upper_wick() + candle.lower_wick();
    let scale = candle.range().abs().max(1.0);
    if (decomposed - candle.range()).abs() > EPSILON * scale {
        return Err(CandleViolation::RangeDecomposition);
    }
    Ok(())
}

/// Checks a whole series: every candle valid, timestamps strictly
/// increasing, and — when `expected_interval_ms` is positive — evenly
/// spaced by that interval. Empty and single-candle series are valid.
pub fn check_series(candles: &[Candle], expected_interval_ms: i64) -> Result<(), CandleViolation> {
    for candle in candles {
        check_candle(candle)?;
    }
    for pair in candles.windows(2) {
        let (previous, current) = (pair[0], pair[1]);
        if current.open_time_ms <= previous.open_time_ms {
            return Err(CandleViolation::NonIncreasingTime);
        }
        if expected_interval_ms > 0 {
            let spacing = current
                .open_time_ms
                .checked_sub(previous.open_time_ms)
                .ok_or(CandleViolation::WrongInterval)?;
            if spacing != expected_interval_ms {
                return Err(CandleViolation::WrongInterval);
            }
        }
    }
    Ok(())
}

/// Deterministic SplitMix64 generator: same seed, same stream, on every
/// platform. Used instead of an external RNG so property runs reproduce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeterministicRng {
    /// Current generator state.
    pub state: u64,
}

impl DeterministicRng {
    /// Creates a generator from any seed, including zero.
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Next raw 64-bit value in the stream.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Next value uniformly distributed in `[0.0, 1.0)`.
    pub fn next_unit(&mut self) -> f64 {
        // Keep the top 53 bits so the result is exactly representable.
        let bits = self.next_u64() >> 11;
        #[allow(clippy::cast_precision_loss)]
        let scaled = bits as f64;
        scaled / 9_007_199_254_740_992.0
    }

    /// Next value uniformly distributed in `[low, high)`; returns `low`
    /// when the range is empty, inverted, or non-finite.
    pub fn next_range(&mut self, low: f64, high: f64) -> f64 {
        if !low.is_finite() || !high.is_finite() || high <= low {
            return low;
        }
        low + self.next_unit() * (high - low)
    }
}

/// Generates `count` consecutive valid candles from `seed`.
///
/// The price performs a bounded random walk starting at `start_price`
/// (falling back to `100.0` when that is not positive and finite), each
/// candle opening where the previous one closed. Timestamps start at
/// `start_time_ms` and advance by `interval_ms` (falling back to 60_000
/// when non-positive), saturating instead of overflowing. A `count` of
/// zero yields an empty vector.
pub fn generate_candles(
    seed: u64,
    count: usize,
    start_price: f64,
    start_time_ms: i64,
    interval_ms: i64,
) -> Vec<Candle> {
    let mut rng = DeterministicRng::new(seed);
    let interval = if interval_ms > 0 { interval_ms } else { 60_000 };
    let mut price = if start_price.is_finite() && start_price > 0.0 {
        start_price
    } else {
        100.0
    };
    let mut candles = Vec::with_capacity(count);
    for index in 0..count {
        let open = price;
        // Bounded step: at most +/-2% per candle keeps prices positive.
        let change = rng.next_range(-0.02, 0.02);
        let close = (open * (1.0 + change)).max(f64::MIN_POSITIVE);
        let body_top = open.max(close);
        let body_bottom = open.min(close);
        let high = body_top * (1.0 + rng.next_range(0.0, 0.005));
        let low = (body_bottom * (1.0 - rng.next_range(0.0, 0.005)))
            .min(body_bottom)
            .max(f64::MIN_POSITIVE);
        let volume = rng.next_range(0.0, 1_000.0);
        let offset = i64::try_from(index)
            .unwrap_or(i64::MAX)
            .checked_mul(interval)
            .unwrap_or(i64::MAX);
        let open_time_ms = start_time_ms.checked_add(offset).unwrap_or(i64::MAX);
        candles.push(Candle::new(open_time_ms, open, high, low, close, volume));
        price = close;
    }
    candles
}

/// Summary of a property run over many generated series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropertyReport {
    /// Number of series generated and checked.
    pub series_checked: usize,
    /// Total candles generated and checked.
    pub candles_checked: usize,
    /// Number of invariant violations observed; zero for valid output.
    pub violations: usize,
}

/// Runs the property check: for each of `iterations` seeds derived from
/// `base_seed`, generate a series of varying length and verify every
/// invariant, including that each candle opens at the previous close.
pub fn run_property_checks(base_seed: u64, iterations: usize) -> PropertyReport {
    let mut report = PropertyReport {
        series_checked: 0,
        candles_checked: 0,
        violations: 0,
    };
    for iteration in 0..iterations {
        let seed = base_seed.wrapping_add(iteration as u64);
        let length = 1 + (iteration % 64);
        let candles = generate_candles(seed, length, 100.0, 1_700_000_000_000, 60_000);
        report.series_checked += 1;
        report.candles_checked += candles.len();
        if check_series(&candles, 60_000).is_err() {
            report.violations += 1;
        }
        for pair in candles.windows(2) {
            let scale = pair[0].close.abs().max(1.0);
            if (pair[1].open - pair[0].close).abs() > EPSILON * scale {
                report.violations += 1;
            }
        }
        for candle in &candles {
            if candle.upper_wick() < -EPSILON || candle.lower_wick() < -EPSILON {
                report.violations += 1;
            }
            if candle.body() > candle.range() + EPSILON {
                report.violations += 1;
            }
            if candle.midpoint() < candle.low - EPSILON || candle.midpoint() > candle.high + EPSILON
            {
                report.violations += 1;
            }
            if candle.is_bullish() && candle.is_bearish() {
                report.violations += 1;
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() <= 1e-9 * expected.abs().max(1.0)
    }

    #[test]
    fn generated_series_always_satisfy_invariants() {
        for seed in [0_u64, 1, 42, 12_345, u64::MAX] {
            let candles = generate_candles(seed, 200, 250.0, 1_700_000_000_000, 60_000);
            assert_eq!(candles.len(), 200);
            assert!(check_series(&candles, 60_000).is_ok());
            for candle in &candles {
                assert!(candle.high >= candle.open.max(candle.close));
                assert!(candle.low <= candle.open.min(candle.close));
                assert!(candle.volume >= 0.0);
                let parts = candle.body() + candle.upper_wick() + candle.lower_wick();
                assert!(approx(parts, candle.range()));
            }
        }
    }

    #[test]
    fn property_run_reports_no_violations() {
        let report = run_property_checks(7, 128);
        assert_eq!(report.series_checked, 128);
        assert!(report.candles_checked > 128);
        assert_eq!(report.violations, 0);
        let empty = run_property_checks(7, 0);
        assert_eq!(empty.series_checked, 0);
        assert_eq!(empty.violations, 0);
    }

    #[test]
    fn generation_is_deterministic_for_a_seed() {
        let first = generate_candles(99, 32, 100.0, 0, 1_000);
        let second = generate_candles(99, 32, 100.0, 0, 1_000);
        assert_eq!(first.len(), second.len());
        for (a, b) in first.iter().zip(second.iter()) {
            assert_eq!(a.open_time_ms, b.open_time_ms);
            assert!(approx(a.open, b.open));
            assert!(approx(a.high, b.high));
            assert!(approx(a.low, b.low));
            assert!(approx(a.close, b.close));
            assert!(approx(a.volume, b.volume));
        }
        let other = generate_candles(100, 32, 100.0, 0, 1_000);
        assert!(first
            .iter()
            .zip(other.iter())
            .any(|(a, b)| (a.close - b.close).abs() > EPSILON));
    }

    #[test]
    fn invalid_candles_are_rejected() {
        let good = Candle::new(0, 100.0, 110.0, 90.0, 105.0, 10.0);
        assert!(check_candle(&good).is_ok());
        assert_eq!(
            check_candle(&Candle::new(0, f64::NAN, 110.0, 90.0, 105.0, 10.0)),
            Err(CandleViolation::NonFinite)
        );
        assert_eq!(
            check_candle(&Candle::new(0, 100.0, 110.0, 90.0, 105.0, -1.0)),
            Err(CandleViolation::NegativeVolume)
        );
        assert_eq!(
            check_candle(&Candle::new(0, 100.0, 104.0, 90.0, 105.0, 10.0)),
            Err(CandleViolation::HighBelowBody)
        );
        assert_eq!(
            check_candle(&Candle::new(0, 100.0, 110.0, 101.0, 105.0, 10.0)),
            Err(CandleViolation::LowAboveBody)
        );
        assert_eq!(
            check_candle(&Candle::new(0, 0.0, 110.0, 90.0, 105.0, 10.0)),
            Err(CandleViolation::NonPositivePrice)
        );
    }

    #[test]
    fn series_checks_handle_empty_and_bad_spacing() {
        assert!(check_series(&[], 60_000).is_ok());
        let single = [Candle::new(0, 100.0, 110.0, 90.0, 105.0, 1.0)];
        assert!(check_series(&single, 60_000).is_ok());
        let backwards = [
            Candle::new(60_000, 100.0, 110.0, 90.0, 105.0, 1.0),
            Candle::new(0, 105.0, 115.0, 95.0, 110.0, 1.0),
        ];
        assert_eq!(
            check_series(&backwards, 60_000),
            Err(CandleViolation::NonIncreasingTime)
        );
        let uneven = [
            Candle::new(0, 100.0, 110.0, 90.0, 105.0, 1.0),
            Candle::new(30_000, 105.0, 115.0, 95.0, 110.0, 1.0),
        ];
        assert_eq!(
            check_series(&uneven, 60_000),
            Err(CandleViolation::WrongInterval)
        );
        // A non-positive expected interval only checks monotonicity.
        assert!(check_series(&uneven, 0).is_ok());
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        assert!(generate_candles(1, 0, 100.0, 0, 60_000).is_empty());
        let fallback = generate_candles(1, 8, f64::NAN, i64::MAX - 10, -5);
        assert_eq!(fallback.len(), 8);
        assert!(fallback.iter().all(|candle| candle.open > 0.0));
        let mut rng = DeterministicRng::new(0);
        for _ in 0..1_000 {
            let unit = rng.next_unit();
            assert!((0.0..1.0).contains(&unit));
        }
        assert!(approx(rng.next_range(5.0, 5.0), 5.0));
        assert!(approx(rng.next_range(5.0, 1.0), 5.0));
    }

    #[test]
    fn direction_helpers_agree_with_prices() {
        let bullish = Candle::new(0, 100.0, 110.0, 90.0, 105.0, 1.0);
        assert!(bullish.is_bullish());
        assert!(!bullish.is_bearish());
        assert!(!bullish.is_doji());
        assert!(approx(bullish.body(), 5.0));
        assert!(approx(bullish.upper_wick(), 5.0));
        assert!(approx(bullish.lower_wick(), 10.0));
        assert!(approx(bullish.midpoint(), 100.0));
        let doji = Candle::new(0, 100.0, 110.0, 90.0, 100.0, 1.0);
        assert!(doji.is_doji());
        assert!(!doji.is_bullish());
        assert!(!doji.is_bearish());
    }
}
