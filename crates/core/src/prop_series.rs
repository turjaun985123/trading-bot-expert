//! Property-style invariants for candle series statistics and resampling.
//!
//! This module is deliberately self-contained: it defines its own minimal
//! candle type, a deterministic pseudo-random generator, plain statistics,
//! and a bucket resampler, then expresses the relationships that must hold
//! between inputs and outputs as executable invariant checks.
//!
//! The intended use is Step 3 of Trading Bot Expert (BTCUSDT, 15 minute
//! candles, moving-average crossover). Nothing here performs network or
//! file I/O, holds credentials, or places orders; it is pure logic over
//! in-memory values so it can run in CI with no live dependency. The
//! generated series are synthetic and labelled as such: they are shaped
//! like exchange candles but are not market data, and no claim about
//! accuracy or profitability follows from them.
//!
//! Invariants covered:
//!
//! * Statistics: count, first/last, min/max bounds around the mean,
//!   non-negative variance, standard deviation as the square root of the
//!   variance, and sums reconciling with means.
//! * Resampling: bucket count, per-bucket open/high/low/close/volume,
//!   preservation of total volume and global extremes, identity at a
//!   factor of one, and safe behaviour for empty input or a zero factor.

/// Default tolerance used by [`approx_eq`] and the invariant checks.
pub const EPSILON: f64 = 1e-9;

/// Milliseconds in a 15 minute candle interval.
pub const BASE_INTERVAL_MS: i64 = 900_000;

/// Fallback starting price when a caller supplies an unusable base price.
pub const FALLBACK_BASE_PRICE: f64 = 100.0;

/// Returns `true` when two finite values agree within a scaled tolerance.
///
/// The tolerance scales with magnitude so the same epsilon works for
/// prices near one and for volumes in the thousands. Non-finite values
/// are never approximately equal to anything, including themselves.
pub fn approx_eq(actual: f64, expected: f64, epsilon: f64) -> bool {
    if !actual.is_finite() || !expected.is_finite() || !epsilon.is_finite() {
        return false;
    }
    let scale = actual.abs().max(expected.abs()).max(1.0);
    (actual - expected).abs() <= epsilon.abs() * scale
}

/// Returns `true` when two values agree within [`EPSILON`].
pub fn approx_eq_default(actual: f64, expected: f64) -> bool {
    approx_eq(actual, expected, EPSILON)
}

/// One synthetic OHLCV candle with a millisecond open time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Candle open time in milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// First traded price in the interval.
    pub open: f64,
    /// Highest traded price in the interval.
    pub high: f64,
    /// Lowest traded price in the interval.
    pub low: f64,
    /// Last traded price in the interval.
    pub close: f64,
    /// Traded volume in the interval, never negative for valid candles.
    pub volume: f64,
}

impl Candle {
    /// Builds a candle from its six components without validating them.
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

    /// Returns `true` when every field is finite and OHLC ordering holds.
    pub fn is_valid(&self) -> bool {
        let finite = self.open.is_finite()
            && self.high.is_finite()
            && self.low.is_finite()
            && self.close.is_finite()
            && self.volume.is_finite();
        if !finite {
            return false;
        }
        let body_high = self.open.max(self.close);
        let body_low = self.open.min(self.close);
        self.open > 0.0
            && self.close > 0.0
            && self.low > 0.0
            && self.volume >= 0.0
            && self.high + EPSILON >= body_high
            && self.low <= body_low + EPSILON
            && self.high + EPSILON >= self.low
    }

    /// High minus low, or zero when either extreme is non-finite.
    pub fn range(&self) -> f64 {
        if self.high.is_finite() && self.low.is_finite() {
            (self.high - self.low).max(0.0)
        } else {
            0.0
        }
    }

    /// Returns `true` when the candle closed at or above its open.
    pub fn is_bullish(&self) -> bool {
        self.close.is_finite() && self.open.is_finite() && self.close >= self.open
    }
}

/// A tiny deterministic generator so property tests are reproducible.
///
/// This is a xorshift64 star variant. It is suitable for test fixtures
/// only and must never be used for anything security related.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeterministicRng {
    /// Current generator state; zero is remapped on construction.
    pub state: u64,
}

impl DeterministicRng {
    /// Creates a generator from `seed`, remapping zero to a fixed value.
    pub fn new(seed: u64) -> Self {
        let state = if seed == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            seed
        };
        Self { state }
    }

    /// Advances the state and returns the next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        let mut value = self.state;
        value ^= value >> 12;
        value ^= value << 25;
        value ^= value >> 27;
        self.state = value;
        value.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// Returns the next value uniformly in the half-open range `[0, 1)`.
    pub fn next_unit_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        bits as f64 / (1_u64 << 53) as f64
    }

    /// Returns the next value in `[low, high)`, or `low` if unusable.
    pub fn next_range_f64(&mut self, low: f64, high: f64) -> f64 {
        if !low.is_finite() || !high.is_finite() || high <= low {
            return low;
        }
        low + self.next_unit_f64() * (high - low)
    }

    /// Returns the next value below `bound`, or zero when `bound` is zero.
    pub fn next_usize_below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() % bound as u64) as usize
    }
}

/// Summary statistics over a plain slice of finite values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueStats {
    /// Number of values summarised.
    pub count: usize,
    /// Smallest value seen.
    pub min: f64,
    /// Largest value seen.
    pub max: f64,
    /// Sum of all values.
    pub sum: f64,
    /// Arithmetic mean of all values.
    pub mean: f64,
    /// Population variance of all values.
    pub variance: f64,
    /// Population standard deviation, the square root of the variance.
    pub std_dev: f64,
}

/// Computes statistics for `values`, or `None` if empty or non-finite.
pub fn value_stats(values: &[f64]) -> Option<ValueStats> {
    if values.is_empty() || values.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut sum = 0.0_f64;
    for value in values {
        min = min.min(*value);
        max = max.max(*value);
        sum += *value;
    }
    if !sum.is_finite() {
        return None;
    }
    let mean = sum / values.len() as f64;
    let mut squared = 0.0_f64;
    for value in values {
        let delta = *value - mean;
        squared += delta * delta;
    }
    if !squared.is_finite() {
        return None;
    }
    let variance = squared / values.len() as f64;
    Some(ValueStats {
        count: values.len(),
        min,
        max,
        sum,
        mean,
        variance,
        std_dev: variance.sqrt(),
    })
}

/// Summary statistics over a candle series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeriesStats {
    /// Number of candles summarised.
    pub count: usize,
    /// Open time of the first candle.
    pub first_open_time_ms: i64,
    /// Open time of the last candle.
    pub last_open_time_ms: i64,
    /// Open of the first candle.
    pub first_open: f64,
    /// Close of the last candle.
    pub last_close: f64,
    /// Lowest low across the series.
    pub min_low: f64,
    /// Highest high across the series.
    pub max_high: f64,
    /// Sum of closes.
    pub sum_close: f64,
    /// Mean close.
    pub mean_close: f64,
    /// Population variance of closes.
    pub variance_close: f64,
    /// Population standard deviation of closes.
    pub std_close: f64,
    /// Sum of volumes.
    pub total_volume: f64,
    /// Mean volume per candle.
    pub mean_volume: f64,
}

/// Computes series statistics, or `None` for empty or invalid input.
///
/// Every candle must satisfy [`Candle::is_valid`]; a single malformed
/// candle makes the whole summary `None` rather than silently skewing it.
pub fn series_stats(candles: &[Candle]) -> Option<SeriesStats> {
    let first = candles.first()?;
    let last = candles.last()?;
    if candles.iter().any(|candle| !candle.is_valid()) {
        return None;
    }
    let closes = closes(candles);
    let close_stats = value_stats(&closes)?;
    let mut min_low = f64::INFINITY;
    let mut max_high = f64::NEG_INFINITY;
    let mut total_volume = 0.0_f64;
    for candle in candles {
        min_low = min_low.min(candle.low);
        max_high = max_high.max(candle.high);
        total_volume += candle.volume;
    }
    if !total_volume.is_finite() {
        return None;
    }
    Some(SeriesStats {
        count: candles.len(),
        first_open_time_ms: first.open_time_ms,
        last_open_time_ms: last.open_time_ms,
        first_open: first.open,
        last_close: last.close,
        min_low,
        max_high,
        sum_close: close_stats.sum,
        mean_close: close_stats.mean,
        variance_close: close_stats.variance,
        std_close: close_stats.std_dev,
        total_volume,
        mean_volume: total_volume / candles.len() as f64,
    })
}

/// Returns the close of every candle, in order.
pub fn closes(candles: &[Candle]) -> Vec<f64> {
    candles.iter().map(|candle| candle.close).collect()
}

/// Returns the volume of every candle, in order.
pub fn volumes(candles: &[Candle]) -> Vec<f64> {
    candles.iter().map(|candle| candle.volume).collect()
}

/// Returns `true` when every candle is valid; empty input is valid.
pub fn all_valid(candles: &[Candle]) -> bool {
    candles.iter().all(|candle| candle.is_valid())
}

/// Returns `true` when open times strictly increase along the series.
pub fn open_times_strictly_increasing(candles: &[Candle]) -> bool {
    candles
        .windows(2)
        .all(|pair| pair[1].open_time_ms > pair[0].open_time_ms)
}

/// Generates a deterministic synthetic series of valid candles.
///
/// Prices follow a bounded multiplicative random walk from `base_price`
/// (or [`FALLBACK_BASE_PRICE`] when that is not finite and positive).
/// Open times start at zero and step by [`BASE_INTERVAL_MS`], saturating
/// instead of overflowing for absurd lengths. A length of zero yields an
/// empty series.
pub fn generate_series(seed: u64, len: usize, base_price: f64) -> Vec<Candle> {
    let start = if base_price.is_finite() && base_price > 0.0 {
        base_price
    } else {
        FALLBACK_BASE_PRICE
    };
    let mut rng = DeterministicRng::new(seed);
    let mut series = Vec::with_capacity(len);
    let mut previous_close = start;
    for index in 0..len {
        let open = previous_close;
        let drift = rng.next_range_f64(-0.02, 0.02);
        let close = (open * (1.0 + drift)).max(f64::MIN_POSITIVE);
        let upper_wick = rng.next_range_f64(0.0, 0.005);
        let lower_wick = rng.next_range_f64(0.0, 0.005);
        let high = open.max(close) * (1.0 + upper_wick);
        let low = (open.min(close) * (1.0 - lower_wick)).max(f64::MIN_POSITIVE);
        let volume = rng.next_range_f64(0.5, 50.0);
        let step = i64::try_from(index).unwrap_or(i64::MAX);
        let open_time_ms = step.saturating_mul(BASE_INTERVAL_MS);
        series.push(Candle::new(open_time_ms, open, high, low, close, volume));
        previous_close = close;
    }
    series
}

/// Merges one non-empty bucket of candles into a single candle.
///
/// The result takes the first open time and open, the last close, the
/// maximum high, the minimum low, and the summed volume. Returns `None`
/// for an empty bucket or any invalid candle.
pub fn merge_bucket(bucket: &[Candle]) -> Option<Candle> {
    let first = bucket.first()?;
    let last = bucket.last()?;
    if bucket.iter().any(|candle| !candle.is_valid()) {
        return None;
    }
    let mut high = f64::NEG_INFINITY;
    let mut low = f64::INFINITY;
    let mut volume = 0.0_f64;
    for candle in bucket {
        high = high.max(candle.high);
        low = low.min(candle.low);
        volume += candle.volume;
    }
    if !volume.is_finite() {
        return None;
    }
    Some(Candle::new(
        first.open_time_ms,
        first.open,
        high,
        low,
        last.close,
        volume,
    ))
}

/// Resamples `candles` by grouping `factor` consecutive candles per bucket.
///
/// A trailing partial bucket is kept as its own candle. A factor of zero
/// or an empty input yields an empty vector, and any invalid candle makes
/// the whole result empty rather than partially merged.
pub fn resample(candles: &[Candle], factor: usize) -> Vec<Candle> {
    if factor == 0 || candles.is_empty() || !all_valid(candles) {
        return Vec::new();
    }
    let mut merged = Vec::with_capacity(candles.len().div_ceil(factor));
    for bucket in candles.chunks(factor) {
        match merge_bucket(bucket) {
            Some(candle) => merged.push(candle),
            None => return Vec::new(),
        }
    }
    merged
}

/// Expected bucket count for resampling `len` candles by `factor`.
pub fn expected_bucket_count(len: usize, factor: usize) -> usize {
    if len == 0 || factor == 0 {
        0
    } else {
        len.div_ceil(factor)
    }
}

/// One named invariant outcome inside an [`InvariantReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvariantCheck {
    /// Stable human-readable name of the invariant.
    pub name: &'static str,
    /// Whether the invariant held.
    pub passed: bool,
}

impl InvariantCheck {
    /// Builds a check outcome from its name and result.
    pub fn new(name: &'static str, passed: bool) -> Self {
        Self { name, passed }
    }
}

/// The collected outcome of running a set of invariant checks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InvariantReport {
    /// Every check that was run, in order.
    pub checks: Vec<InvariantCheck>,
}

impl InvariantReport {
    /// Builds a report from already-run checks.
    pub fn new(checks: Vec<InvariantCheck>) -> Self {
        Self { checks }
    }

    /// Number of checks in the report.
    pub fn len(&self) -> usize {
        self.checks.len()
    }

    /// Returns `true` when no checks were run.
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty()
    }

    /// Number of checks that passed.
    pub fn passed_count(&self) -> usize {
        self.checks.iter().filter(|check| check.passed).count()
    }

    /// Number of checks that failed.
    pub fn failed_count(&self) -> usize {
        self.len().saturating_sub(self.passed_count())
    }

    /// Returns `true` only when at least one check ran and all passed.
    pub fn all_passed(&self) -> bool {
        !self.is_empty() && self.checks.iter().all(|check| check.passed)
    }

    /// Names of the failed checks, in order.
    pub fn failures(&self) -> Vec<&'static str> {
        self.checks
            .iter()
            .filter(|check| !check.passed)
            .map(|check| check.name)
            .collect()
    }
}

/// Checks the statistics invariants for one candle series.
///
/// Empty or invalid input must produce no statistics; valid input must
/// produce statistics whose bounds, moments, and sums all reconcile with
/// an independent recomputation from the raw candles.
pub fn check_stats_invariants(candles: &[Candle]) -> InvariantReport {
    let stats = series_stats(candles);
    if candles.is_empty() || !all_valid(candles) {
        return InvariantReport::new(vec![
            InvariantCheck::new("empty_or_invalid_has_no_stats", stats.is_none()),
            InvariantCheck::new("value_stats_rejects_empty", value_stats(&[]).is_none()),
        ]);
    }
    let Some(stats) = stats else {
        return InvariantReport::new(vec![InvariantCheck::new("valid_series_has_stats", false)]);
    };
    let close_values = closes(candles);
    let volume_values = volumes(candles);
    let close_sum: f64 = close_values.iter().sum();
    let volume_sum: f64 = volume_values.iter().sum();
    let first = candles.first().copied();
    let last = candles.last().copied();
    let endpoints_match = match (first, last) {
        (Some(first_candle), Some(last_candle)) => {
            approx_eq_default(stats.first_open, first_candle.open)
                && approx_eq_default(stats.last_close, last_candle.close)
                && stats.first_open_time_ms == first_candle.open_time_ms
                && stats.last_open_time_ms == last_candle.open_time_ms
        }
        _ => false,
    };
    let count = stats.count as f64;
    InvariantReport::new(vec![
        InvariantCheck::new("count_matches_input", stats.count == candles.len()),
        InvariantCheck::new("endpoints_match_input", endpoints_match),
        InvariantCheck::new(
            "mean_close_within_extremes",
            stats.mean_close + EPSILON >= stats.min_low
                && stats.mean_close <= stats.max_high + EPSILON,
        ),
        InvariantCheck::new(
            "min_low_not_above_max_high",
            stats.min_low <= stats.max_high + EPSILON,
        ),
        InvariantCheck::new("variance_non_negative", stats.variance_close >= 0.0),
        InvariantCheck::new(
            "std_is_sqrt_of_variance",
            approx_eq_default(stats.std_close, stats.variance_close.sqrt()),
        ),
        InvariantCheck::new(
            "sum_close_reconciles",
            approx_eq_default(stats.sum_close, close_sum)
                && approx_eq_default(stats.mean_close * count, close_sum),
        ),
        InvariantCheck::new(
            "total_volume_reconciles",
            approx_eq_default(stats.total_volume, volume_sum)
                && approx_eq_default(stats.mean_volume * count, volume_sum),
        ),
        InvariantCheck::new("total_volume_non_negative", stats.total_volume >= 0.0),
        InvariantCheck::new(
            "all_candles_valid",
            all_valid(candles) && open_times_strictly_increasing(candles),
        ),
    ])
}

/// Checks the resampling invariants for one series and bucket factor.
///
/// Beyond the bucket count, each merged candle is compared field by
/// field against its source bucket, and global properties (total volume,
/// global high and low, first open, last close) must be preserved.
pub fn check_resample_invariants(candles: &[Candle], factor: usize) -> InvariantReport {
    let merged = resample(candles, factor);
    if factor == 0 || candles.is_empty() || !all_valid(candles) {
        return InvariantReport::new(vec![
            InvariantCheck::new("degenerate_resample_is_empty", merged.is_empty()),
            InvariantCheck::new(
                "expected_bucket_count_is_zero",
                expected_bucket_count(candles.len(), factor) == 0 || !all_valid(candles),
            ),
        ]);
    }
    let mut buckets_match = merged.len() == expected_bucket_count(candles.len(), factor);
    for (bucket, output) in candles.chunks(factor).zip(merged.iter()) {
        let bucket_high = bucket
            .iter()
            .map(|candle| candle.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let bucket_low = bucket
            .iter()
            .map(|candle| candle.low)
            .fold(f64::INFINITY, f64::min);
        let bucket_volume: f64 = bucket.iter().map(|candle| candle.volume).sum();
        let fields_match = match (bucket.first(), bucket.last()) {
            (Some(first), Some(last)) => {
                output.open_time_ms == first.open_time_ms
                    && approx_eq_default(output.open, first.open)
                    && approx_eq_default(output.close, last.close)
                    && approx_eq_default(output.high, bucket_high)
                    && approx_eq_default(output.low, bucket_low)
                    && approx_eq_default(output.volume, bucket_volume)
            }
            _ => false,
        };
        buckets_match &= fields_match && output.is_valid();
    }
    let input_volume: f64 = candles.iter().map(|candle| candle.volume).sum();
    let output_volume: f64 = merged.iter().map(|candle| candle.volume).sum();
    let input_high = candles
        .iter()
        .map(|candle| candle.high)
        .fold(f64::NEG_INFINITY, f64::max);
    let output_high = merged
        .iter()
        .map(|candle| candle.high)
        .fold(f64::NEG_INFINITY, f64::max);
    let input_low = candles
        .iter()
        .map(|candle| candle.low)
        .fold(f64::INFINITY, f64::min);
    let output_low = merged
        .iter()
        .map(|candle| candle.low)
        .fold(f64::INFINITY, f64::min);
    let endpoints_match = match (
        candles.first(),
        candles.last(),
        merged.first(),
        merged.last(),
    ) {
        (Some(first_in), Some(last_in), Some(first_out), Some(last_out)) => {
            approx_eq_default(first_out.open, first_in.open)
                && approx_eq_default(last_out.close, last_in.close)
        }
        _ => false,
    };
    InvariantReport::new(vec![
        InvariantCheck::new(
            "bucket_count_matches",
            merged.len() == expected_bucket_count(candles.len(), factor),
        ),
        InvariantCheck::new("each_bucket_fields_match", buckets_match),
        InvariantCheck::new(
            "total_volume_preserved",
            approx_eq_default(output_volume, input_volume),
        ),
        InvariantCheck::new(
            "global_extremes_preserved",
            approx_eq_default(output_high, input_high) && approx_eq_default(output_low, input_low),
        ),
        InvariantCheck::new("endpoints_preserved", endpoints_match),
        InvariantCheck::new(
            "output_times_increasing",
            open_times_strictly_increasing(&merged),
        ),
        InvariantCheck::new("output_all_valid", all_valid(&merged)),
    ])
}

/// Runs both invariant suites over many generated series and factors.
///
/// Returns the combined report; callers can inspect
/// [`InvariantReport::failures`] for the names of any broken invariants.
/// The seed, length, and factor grids are fixed so failures reproduce.
pub fn run_property_sweep() -> InvariantReport {
    let seeds = [1_u64, 7, 42, 1_000, 98_765];
    let lengths = [0_usize, 1, 2, 3, 9, 21, 64, 100];
    let factors = [0_usize, 1, 2, 3, 4, 7, 21, 200];
    let mut checks = Vec::new();
    for seed in seeds {
        for len in lengths {
            let series = generate_series(seed, len, 67_000.0);
            let stats_report = check_stats_invariants(&series);
            checks.push(InvariantCheck::new(
                "sweep_stats_invariants",
                stats_report.all_passed(),
            ));
            for factor in factors {
                let resample_report = check_resample_invariants(&series, factor);
                checks.push(InvariantCheck::new(
                    "sweep_resample_invariants",
                    resample_report.all_passed(),
                ));
            }
        }
    }
    InvariantReport::new(checks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_series_are_valid_deterministic_and_timed() {
        for seed in [0_u64, 1, 42, 123_456] {
            for len in [0_usize, 1, 5, 50] {
                let first = generate_series(seed, len, 100.0);
                let second = generate_series(seed, len, 100.0);
                assert_eq!(first.len(), len);
                assert_eq!(first, second);
                assert!(all_valid(&first), "seed {seed} len {len}");
                assert!(open_times_strictly_increasing(&first));
                for (index, candle) in first.iter().enumerate() {
                    let expected_time = index as i64 * BASE_INTERVAL_MS;
                    assert_eq!(candle.open_time_ms, expected_time);
                    assert!(candle.range() >= 0.0);
                }
            }
        }
        let fallback = generate_series(3, 4, f64::NAN);
        assert!(all_valid(&fallback));
        assert!(approx_eq_default(fallback[0].open, FALLBACK_BASE_PRICE));
    }

    #[test]
    fn stats_invariants_hold_across_seeds_and_lengths() {
        for seed in [2_u64, 9, 77, 5_000] {
            for len in [1_usize, 2, 9, 21, 80] {
                let series = generate_series(seed, len, 250.0);
                let report = check_stats_invariants(&series);
                assert!(
                    report.all_passed(),
                    "seed {seed} len {len} failures {:?}",
                    report.failures()
                );
                assert_eq!(report.failed_count(), 0);
                assert_eq!(report.passed_count(), report.len());
            }
        }
    }

    #[test]
    fn stats_reject_empty_and_malformed_input() {
        assert!(series_stats(&[]).is_none());
        assert!(value_stats(&[]).is_none());
        assert!(value_stats(&[1.0, f64::INFINITY]).is_none());
        let bad = vec![
            Candle::new(0, 10.0, 11.0, 9.0, 10.5, 3.0),
            Candle::new(1, 10.0, 9.0, 11.0, 10.0, 1.0),
        ];
        assert!(!all_valid(&bad));
        assert!(series_stats(&bad).is_none());
        assert!(check_stats_invariants(&bad).all_passed());
        assert!(check_stats_invariants(&[]).all_passed());
        let single = vec![Candle::new(0, 10.0, 12.0, 8.0, 11.0, 4.0)];
        let stats = series_stats(&single).expect("single candle stats");
        assert_eq!(stats.count, 1);
        assert!(approx_eq_default(stats.mean_close, 11.0));
        assert!(approx_eq_default(stats.variance_close, 0.0));
        assert!(approx_eq_default(stats.total_volume, 4.0));
    }

    #[test]
    fn value_stats_match_hand_computed_values() {
        let stats = value_stats(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0])
            .expect("finite values have stats");
        assert_eq!(stats.count, 8);
        assert!(approx_eq_default(stats.min, 2.0));
        assert!(approx_eq_default(stats.max, 9.0));
        assert!(approx_eq_default(stats.sum, 40.0));
        assert!(approx_eq_default(stats.mean, 5.0));
        assert!(approx_eq_default(stats.variance, 4.0));
        assert!(approx_eq_default(stats.std_dev, 2.0));
        assert!(stats.min <= stats.mean && stats.mean <= stats.max);
    }

    #[test]
    fn resample_invariants_hold_across_factors() {
        for seed in [3_u64, 11, 99] {
            for len in [1_usize, 7, 21, 63] {
                let series = generate_series(seed, len, 1_000.0);
                for factor in [1_usize, 2, 3, 4, 9, 21, 500] {
                    let report = check_resample_invariants(&series, factor);
                    assert!(
                        report.all_passed(),
                        "seed {seed} len {len} factor {factor} failures {:?}",
                        report.failures()
                    );
                    let merged = resample(&series, factor);
                    assert_eq!(merged.len(), expected_bucket_count(len, factor));
                }
            }
        }
    }

    #[test]
    fn resample_identity_and_whole_series_bucket() {
        let series = generate_series(42, 30, 500.0);
        assert_eq!(resample(&series, 1), series);
        let whole = resample(&series, 1_000);
        assert_eq!(whole.len(), 1);
        let stats = series_stats(&series).expect("series stats");
        assert!(approx_eq_default(whole[0].open, stats.first_open));
        assert!(approx_eq_default(whole[0].close, stats.last_close));
        assert!(approx_eq_default(whole[0].high, stats.max_high));
        assert!(approx_eq_default(whole[0].low, stats.min_low));
        assert!(approx_eq_default(whole[0].volume, stats.total_volume));
        assert!(resample(&series, 0).is_empty());
        assert!(resample(&[], 4).is_empty());
        assert_eq!(expected_bucket_count(0, 4), 0);
        assert_eq!(expected_bucket_count(10, 0), 0);
        assert_eq!(expected_bucket_count(10, 3), 4);
    }

    #[test]
    fn resample_partial_bucket_and_manual_merge() {
        let candles = vec![
            Candle::new(0, 10.0, 13.0, 9.0, 12.0, 1.0),
            Candle::new(1, 12.0, 14.0, 11.0, 11.5, 2.0),
            Candle::new(2, 11.5, 12.0, 10.0, 10.5, 4.0),
        ];
        let merged = resample(&candles, 2);
        assert_eq!(merged.len(), 2);
        assert!(approx_eq_default(merged[0].open, 10.0));
        assert!(approx_eq_default(merged[0].high, 14.0));
        assert!(approx_eq_default(merged[0].low, 9.0));
        assert!(approx_eq_default(merged[0].close, 11.5));
        assert!(approx_eq_default(merged[0].volume, 3.0));
        assert_eq!(merged[1].open_time_ms, 2);
        assert!(approx_eq_default(merged[1].volume, 4.0));
        assert!(merge_bucket(&[]).is_none());
        let invalid = vec![Candle::new(0, -1.0, 2.0, 0.5, 1.0, 1.0)];
        assert!(merge_bucket(&invalid).is_none());
        assert!(resample(&invalid, 1).is_empty());
        assert!(check_resample_invariants(&invalid, 1).all_passed());
        assert!(check_resample_invariants(&candles, 0).all_passed());
    }

    #[test]
    fn rng_and_approx_helpers_are_bounded() {
        let mut rng = DeterministicRng::new(0);
        for _ in 0..1_000 {
            let unit = rng.next_unit_f64();
            assert!((0.0..1.0).contains(&unit));
            assert!(rng.next_usize_below(10) < 10);
            let ranged = rng.next_range_f64(5.0, 6.0);
            assert!((5.0..6.0).contains(&ranged));
        }
        assert_eq!(rng.next_usize_below(0), 0);
        assert!(approx_eq_default(rng.next_range_f64(5.0, 5.0), 5.0));
        assert!(approx_eq(1_000_000.0, 1_000_000.000_5, EPSILON));
        assert!(!approx_eq_default(f64::NAN, f64::NAN));
        assert!(!approx_eq_default(1.0, 2.0));
    }

    #[test]
    fn report_counts_and_full_sweep() {
        let empty = InvariantReport::default();
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert!(!empty.all_passed());
        let mixed = InvariantReport::new(vec![
            InvariantCheck::new("ok", true),
            InvariantCheck::new("bad", false),
        ]);
        assert_eq!(mixed.passed_count(), 1);
        assert_eq!(mixed.failed_count(), 1);
        assert_eq!(mixed.failures(), vec!["bad"]);
        let sweep = run_property_sweep();
        assert!(!sweep.is_empty());
        assert!(sweep.all_passed(), "sweep failures {:?}", sweep.failures());
    }
}
