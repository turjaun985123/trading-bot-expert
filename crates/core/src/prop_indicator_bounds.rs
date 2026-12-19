//! Bounds tests and helpers for normalized oscillator math.
//!
//! Oscillators such as stochastic %K, Williams %R, and RSI are only
//! meaningful while their outputs stay inside a known range: `[0, 1]`,
//! `[0, 100]`, `[-1, 1]`, or `[-100, 0]`. This module provides the small,
//! market-agnostic normalization primitives behind those indicators plus
//! deterministic, property-style checks that exercise them over many
//! generated inputs, including flat ranges, reversed or invalid bounds,
//! infinities, `NaN`, empty series, and values far outside the range.
//!
//! Every public function is total: invalid input yields `None` (or an
//! empty report) instead of panicking, and finite results are clamped
//! into their documented bounds. No network, account, or market data is
//! involved, and no claim about trading performance is made or implied.

/// Default tolerance for approximate float comparisons in this module.
pub const EPSILON: f64 = 1e-9;

/// Lower bound of a unit-normalized oscillator.
pub const UNIT_MIN: f64 = 0.0;

/// Upper bound of a unit-normalized oscillator.
pub const UNIT_MAX: f64 = 1.0;

/// Lower bound of a percent-normalized oscillator.
pub const PERCENT_MIN: f64 = 0.0;

/// Upper bound of a percent-normalized oscillator.
pub const PERCENT_MAX: f64 = 100.0;

/// Lower bound of a signed (centered) oscillator.
pub const SIGNED_MIN: f64 = -1.0;

/// Upper bound of a signed (centered) oscillator.
pub const SIGNED_MAX: f64 = 1.0;

/// Lower bound of a Williams %R style oscillator.
pub const WILLIAMS_MIN: f64 = -100.0;

/// Upper bound of a Williams %R style oscillator.
pub const WILLIAMS_MAX: f64 = 0.0;

/// Maximum length of a deterministically generated test series.
///
/// The cap keeps a mistaken huge request from attempting an unbounded
/// allocation; series checks themselves accept slices of any length.
pub const MAX_SERIES_LEN: usize = 1_000_000;

/// Returns `true` when `a` and `b` agree within `epsilon`.
///
/// Same-signed infinities agree; `NaN` agrees with nothing, including
/// itself. A negative `epsilon` is treated as its absolute value.
pub fn approx_eq(a: f64, b: f64, epsilon: f64) -> bool {
    if a.is_nan() || b.is_nan() || epsilon.is_nan() {
        return false;
    }
    if a.is_infinite() || b.is_infinite() {
        return a.is_infinite() && b.is_infinite() && a.is_sign_positive() == b.is_sign_positive();
    }
    (a - b).abs() <= epsilon.abs()
}

/// Clamps `value` into `[min, max]`, saturating infinities to the bounds.
///
/// Returns `None` for a `NaN` value, non-finite bounds, or `min > max`.
pub fn clamp_finite(value: f64, min: f64, max: f64) -> Option<f64> {
    if value.is_nan() || !min.is_finite() || !max.is_finite() || min > max {
        return None;
    }
    if value.is_infinite() && value.is_sign_positive() {
        return Some(max);
    }
    if value.is_infinite() && value.is_sign_negative() {
        return Some(min);
    }
    Some(value.clamp(min, max))
}

/// Normalizes `value` from `[low, high]` into `[0, 1]`, clamped.
///
/// A flat range (`low == high`) maps every finite value to the midpoint
/// `0.5`, matching the usual convention for a window with no movement.
/// Returns `None` for `NaN`, non-finite bounds, or `low > high`.
/// Infinities saturate to `1.0` and `0.0` respectively.
pub fn normalize_unit(value: f64, low: f64, high: f64) -> Option<f64> {
    if value.is_nan() || !low.is_finite() || !high.is_finite() || low > high {
        return None;
    }
    if value.is_infinite() && value.is_sign_positive() {
        return Some(UNIT_MAX);
    }
    if value.is_infinite() && value.is_sign_negative() {
        return Some(UNIT_MIN);
    }
    let range = high - low;
    if range <= 0.0 {
        return Some(0.5);
    }
    let offset = value - low;
    let ratio = if range.is_finite() && offset.is_finite() {
        offset / range
    } else {
        // Halving first keeps the subtraction finite for bounds near
        // opposite ends of the f64 range, where `high - low` overflows.
        (value * 0.5 - low * 0.5) / (high * 0.5 - low * 0.5)
    };
    if ratio.is_nan() {
        return None;
    }
    Some(ratio.clamp(UNIT_MIN, UNIT_MAX))
}

/// Normalizes `value` from `[low, high]` into `[0, 100]`, clamped.
///
/// See [`normalize_unit`] for the flat-range and invalid-input rules.
pub fn normalize_percent(value: f64, low: f64, high: f64) -> Option<f64> {
    let unit = normalize_unit(value, low, high)?;
    Some((unit * PERCENT_MAX).clamp(PERCENT_MIN, PERCENT_MAX))
}

/// Normalizes `value` from `[low, high]` into `[-1, 1]`, clamped.
///
/// The midpoint of the range maps to `0.0`. See [`normalize_unit`] for
/// the flat-range and invalid-input rules.
pub fn normalize_signed(value: f64, low: f64, high: f64) -> Option<f64> {
    let unit = normalize_unit(value, low, high)?;
    Some((unit * 2.0 - 1.0).clamp(SIGNED_MIN, SIGNED_MAX))
}

/// Maps a unit value back into `[low, high]`, clamping the unit first.
///
/// Returns `None` for `NaN` input, non-finite bounds, or `low > high`.
/// Infinities saturate to the corresponding bound.
pub fn denormalize_unit(unit: f64, low: f64, high: f64) -> Option<f64> {
    let clamped = clamp_finite(unit, UNIT_MIN, UNIT_MAX)?;
    if !low.is_finite() || !high.is_finite() || low > high {
        return None;
    }
    // Interpolation form avoids `high - low` overflowing for extreme
    // bounds; each term is at most the larger bound in magnitude.
    let value = low * (1.0 - clamped) + high * clamped;
    clamp_finite(value, low, high)
}

/// Maps a percent value in `[0, 100]` back into `[low, high]`.
///
/// The percent is clamped first. Returns `None` under the same
/// conditions as [`denormalize_unit`].
pub fn denormalize_percent(percent: f64, low: f64, high: f64) -> Option<f64> {
    let clamped = clamp_finite(percent, PERCENT_MIN, PERCENT_MAX)?;
    denormalize_unit(clamped / PERCENT_MAX, low, high)
}

/// Stochastic %K: position of `close` within `[lowest_low, highest_high]`.
///
/// The result is always in `[0, 100]`; a flat window yields `50.0`.
/// Returns `None` for `NaN` input, non-finite bounds, or an inverted
/// window (`lowest_low > highest_high`).
pub fn stochastic_k(close: f64, lowest_low: f64, highest_high: f64) -> Option<f64> {
    normalize_percent(close, lowest_low, highest_high)
}

/// Williams %R: negative distance of `close` below `highest_high`.
///
/// The result is always in `[-100, 0]`; a flat window yields `-50.0`.
/// Returns `None` under the same conditions as [`stochastic_k`].
pub fn williams_r(highest_high: f64, lowest_low: f64, close: f64) -> Option<f64> {
    let percent = normalize_percent(close, lowest_low, highest_high)?;
    Some((percent - PERCENT_MAX).clamp(WILLIAMS_MIN, WILLIAMS_MAX))
}

/// RSI-style value in `[0, 100]` from average gains and average losses.
///
/// Both inputs must be finite and non-negative. No movement at all
/// yields `50.0`, gains with no losses yield `100.0`, and losses with
/// no gains yield `0.0`.
pub fn rsi_from_gains(avg_gain: f64, avg_loss: f64) -> Option<f64> {
    if !avg_gain.is_finite() || !avg_loss.is_finite() {
        return None;
    }
    if avg_gain < 0.0 || avg_loss < 0.0 {
        return None;
    }
    if avg_gain <= 0.0 && avg_loss <= 0.0 {
        return Some(50.0);
    }
    if avg_loss <= 0.0 {
        return Some(PERCENT_MAX);
    }
    if avg_gain <= 0.0 {
        return Some(PERCENT_MIN);
    }
    // The ratio may overflow to infinity for extreme inputs; the
    // formula then tends to 100 and the clamp keeps it in bounds.
    let ratio = avg_gain / avg_loss;
    let rsi = PERCENT_MAX - PERCENT_MAX / (1.0 + ratio);
    if rsi.is_nan() {
        return None;
    }
    Some(rsi.clamp(PERCENT_MIN, PERCENT_MAX))
}

/// Centers a percent oscillator into `[-1, 1]`, clamping first.
///
/// `0` maps to `-1`, `50` maps to `0`, and `100` maps to `1`.
/// Returns `None` only for `NaN`.
pub fn center_percent(percent: f64) -> Option<f64> {
    let clamped = clamp_finite(percent, PERCENT_MIN, PERCENT_MAX)?;
    let centered = (clamped - 50.0) / 50.0;
    Some(centered.clamp(SIGNED_MIN, SIGNED_MAX))
}

/// Expands a centered oscillator in `[-1, 1]` back to `[0, 100]`.
///
/// The input is clamped first. Returns `None` only for `NaN`.
pub fn percent_from_centered(centered: f64) -> Option<f64> {
    let clamped = clamp_finite(centered, SIGNED_MIN, SIGNED_MAX)?;
    let percent = (clamped + 1.0) * 50.0;
    Some(percent.clamp(PERCENT_MIN, PERCENT_MAX))
}

/// Squashes any real value into `(-1, 1)` via `x / (1 + |x|)`.
///
/// The map is strictly increasing, fixes `0`, and saturates infinities
/// to `-1` and `1`. Returns `None` only for `NaN`.
pub fn squash_signed(value: f64) -> Option<f64> {
    if value.is_nan() {
        return None;
    }
    if value.is_infinite() && value.is_sign_positive() {
        return Some(SIGNED_MAX);
    }
    if value.is_infinite() && value.is_sign_negative() {
        return Some(SIGNED_MIN);
    }
    let squashed = value / (1.0 + value.abs());
    if squashed.is_nan() {
        return None;
    }
    Some(squashed.clamp(SIGNED_MIN, SIGNED_MAX))
}

/// Squashes any real value into `[0, 100]` via [`squash_signed`].
///
/// Returns `None` only for `NaN`.
pub fn squash_percent(value: f64) -> Option<f64> {
    let signed = squash_signed(value)?;
    percent_from_centered(signed)
}

/// A validated pair of oscillator bounds with `min <= max`, both finite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OscillatorBounds {
    /// Inclusive lower bound.
    pub min: f64,
    /// Inclusive upper bound.
    pub max: f64,
}

impl OscillatorBounds {
    /// Creates bounds, rejecting non-finite values and `min > max`.
    pub fn new(min: f64, max: f64) -> Option<Self> {
        if !min.is_finite() || !max.is_finite() || min > max {
            return None;
        }
        Some(Self { min, max })
    }

    /// Bounds for a unit oscillator, `[0, 1]`.
    pub fn unit() -> Self {
        Self {
            min: UNIT_MIN,
            max: UNIT_MAX,
        }
    }

    /// Bounds for a percent oscillator, `[0, 100]`.
    pub fn percent() -> Self {
        Self {
            min: PERCENT_MIN,
            max: PERCENT_MAX,
        }
    }

    /// Bounds for a signed oscillator, `[-1, 1]`.
    pub fn signed() -> Self {
        Self {
            min: SIGNED_MIN,
            max: SIGNED_MAX,
        }
    }

    /// Bounds for a Williams %R oscillator, `[-100, 0]`.
    pub fn williams() -> Self {
        Self {
            min: WILLIAMS_MIN,
            max: WILLIAMS_MAX,
        }
    }

    /// Width of the range, saturating to infinity for extreme bounds.
    pub fn width(&self) -> f64 {
        self.max - self.min
    }

    /// Midpoint of the range, computed without overflow.
    pub fn midpoint(&self) -> f64 {
        self.min * 0.5 + self.max * 0.5
    }

    /// Returns `true` when `value` lies within the inclusive bounds.
    ///
    /// `NaN` and infinities are never contained in finite bounds.
    pub fn contains(&self, value: f64) -> bool {
        (self.min..=self.max).contains(&value)
    }

    /// Returns `true` when `value` lies strictly inside the bounds.
    pub fn contains_strict(&self, value: f64) -> bool {
        value > self.min && value < self.max
    }

    /// Clamps `value` into the bounds; `None` only for `NaN`.
    pub fn clamp(&self, value: f64) -> Option<f64> {
        clamp_finite(value, self.min, self.max)
    }

    /// Normalizes `value` from these bounds into `[0, 1]`, clamped.
    pub fn normalize_unit(&self, value: f64) -> Option<f64> {
        normalize_unit(value, self.min, self.max)
    }

    /// Normalizes `value` from these bounds into `[0, 100]`, clamped.
    pub fn normalize_percent(&self, value: f64) -> Option<f64> {
        normalize_percent(value, self.min, self.max)
    }

    /// Distance by which `value` lies outside the bounds.
    ///
    /// Zero inside the bounds, positive outside, infinite for infinite
    /// input, and `None` for `NaN`.
    pub fn violation(&self, value: f64) -> Option<f64> {
        if value.is_nan() {
            return None;
        }
        if value < self.min {
            return Some(self.min - value);
        }
        if value > self.max {
            return Some(value - self.max);
        }
        Some(0.0)
    }
}

impl Default for OscillatorBounds {
    /// The default bounds are the unit range `[0, 1]`.
    fn default() -> Self {
        Self::unit()
    }
}

/// Summary of checking a series of oscillator values against bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundsReport {
    /// Total values examined.
    pub total: usize,
    /// Finite values inside the inclusive bounds.
    pub in_bounds: usize,
    /// Values outside the bounds, including non-finite values.
    pub out_of_bounds: usize,
    /// Values that were `NaN` or infinite.
    pub non_finite: usize,
    /// Smallest finite value seen, if any.
    pub min_seen: Option<f64>,
    /// Largest finite value seen, if any.
    pub max_seen: Option<f64>,
    /// Index of the first out-of-bounds or non-finite value, if any.
    pub first_violation: Option<usize>,
}

impl BoundsReport {
    /// An empty report, as produced for an empty series.
    pub fn empty() -> Self {
        Self {
            total: 0,
            in_bounds: 0,
            out_of_bounds: 0,
            non_finite: 0,
            min_seen: None,
            max_seen: None,
            first_violation: None,
        }
    }

    /// Returns `true` when every examined value was within bounds.
    ///
    /// An empty series passes vacuously.
    pub fn all_in_bounds(&self) -> bool {
        self.out_of_bounds == 0
    }
}

impl Default for BoundsReport {
    fn default() -> Self {
        Self::empty()
    }
}

/// Checks every value in `values` against `bounds` without panicking.
///
/// Empty input yields [`BoundsReport::empty`]. Counts use saturating
/// addition so they can never overflow, however long the slice is.
pub fn check_series_bounds(values: &[f64], bounds: OscillatorBounds) -> BoundsReport {
    let mut report = BoundsReport::empty();
    for (index, &value) in values.iter().enumerate() {
        report.total = report.total.saturating_add(1);
        if !value.is_finite() {
            report.non_finite = report.non_finite.saturating_add(1);
            report.out_of_bounds = report.out_of_bounds.saturating_add(1);
            if report.first_violation.is_none() {
                report.first_violation = Some(index);
            }
            continue;
        }
        report.min_seen = Some(match report.min_seen {
            Some(current) => current.min(value),
            None => value,
        });
        report.max_seen = Some(match report.max_seen {
            Some(current) => current.max(value),
            None => value,
        });
        if bounds.contains(value) {
            report.in_bounds = report.in_bounds.saturating_add(1);
        } else {
            report.out_of_bounds = report.out_of_bounds.saturating_add(1);
            if report.first_violation.is_none() {
                report.first_violation = Some(index);
            }
        }
    }
    report
}

/// Returns `true` when every value lies within `bounds`.
///
/// Empty input passes vacuously; `NaN` and infinities always fail
/// against finite bounds.
pub fn all_within_bounds(values: &[f64], bounds: OscillatorBounds) -> bool {
    values.iter().all(|&value| bounds.contains(value))
}

/// Largest distance any value lies outside `bounds`.
///
/// `NaN` values are ignored. Returns `None` for empty input or input
/// containing only `NaN`, and `Some(0.0)` when all values are inside.
pub fn max_violation(values: &[f64], bounds: OscillatorBounds) -> Option<f64> {
    let mut worst: Option<f64> = None;
    for &value in values {
        if let Some(distance) = bounds.violation(value) {
            worst = Some(match worst {
                Some(current) => current.max(distance),
                None => distance,
            });
        }
    }
    worst
}

/// Deterministic 64-bit linear congruential generator for test data.
///
/// Fixed seeds make property-style bounds tests reproducible on every
/// platform. This is test scaffolding, not a source of randomness for
/// any trading decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lcg {
    /// Current generator state.
    pub state: u64,
}

impl Lcg {
    /// Creates a generator from `seed`; any seed, including zero, works.
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Advances the state and returns the next 64-bit value.
    ///
    /// Wrapping arithmetic is intentional: the recurrence is defined
    /// modulo 2^64, so overflow is part of the algorithm, not an error.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state
    }

    /// Returns the next value uniformly in `[0, 1)`.
    ///
    /// Uses the top 53 bits so the result is an exactly representable
    /// multiple of 2^-53 and can never reach `1.0`.
    pub fn next_unit_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64) * (1.0 / 9_007_199_254_740_992.0)
    }

    /// Returns the next value within `[low, high]`, or `None` for invalid
    /// bounds (non-finite, or `low > high`). A flat range yields `low`.
    pub fn next_range(&mut self, low: f64, high: f64) -> Option<f64> {
        if !low.is_finite() || !high.is_finite() || low > high {
            return None;
        }
        let unit = self.next_unit_f64();
        denormalize_unit(unit, low, high)
    }

    /// Returns the next value in `[0, 100)`.
    pub fn next_percent(&mut self) -> f64 {
        self.next_unit_f64() * PERCENT_MAX
    }
}

/// Builds a deterministic series of `count` values within `[low, high]`.
///
/// Returns `None` for invalid bounds or a `count` above
/// [`MAX_SERIES_LEN`]; `count == 0` yields an empty vector.
pub fn deterministic_series(seed: u64, count: usize, low: f64, high: f64) -> Option<Vec<f64>> {
    if count > MAX_SERIES_LEN {
        return None;
    }
    if !low.is_finite() || !high.is_finite() || low > high {
        return None;
    }
    let mut rng = Lcg::new(seed);
    let mut series = Vec::with_capacity(count);
    for _ in 0..count {
        series.push(rng.next_range(low, high)?);
    }
    Some(series)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_approx(actual: f64, expected: f64) {
        assert!(
            approx_eq(actual, expected, 1e-9),
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn normalize_unit_stays_in_bounds_for_generated_inputs() {
        let mut rng = Lcg::new(0x5eed_0001);
        for _ in 0..10_000 {
            let low = rng.next_range(-1_000.0, 0.0).expect("valid bounds");
            let high = rng.next_range(0.0, 1_000.0).expect("valid bounds");
            // Deliberately sample well outside [low, high] too.
            let value = rng.next_range(-5_000.0, 5_000.0).expect("valid");
            let unit = normalize_unit(value, low, high).expect("finite");
            assert!(OscillatorBounds::unit().contains(unit), "unit {unit}");
            let percent = normalize_percent(value, low, high).expect("finite");
            assert!(OscillatorBounds::percent().contains(percent));
            let signed = normalize_signed(value, low, high).expect("finite");
            assert!(OscillatorBounds::signed().contains(signed));
            assert_approx(percent, unit * 100.0);
            assert_approx(signed, unit * 2.0 - 1.0);
        }
    }

    #[test]
    fn normalize_endpoints_midpoint_and_clamping() {
        assert_approx(normalize_unit(10.0, 10.0, 20.0).expect("ok"), 0.0);
        assert_approx(normalize_unit(20.0, 10.0, 20.0).expect("ok"), 1.0);
        assert_approx(normalize_unit(15.0, 10.0, 20.0).expect("ok"), 0.5);
        assert_approx(normalize_unit(-99.0, 10.0, 20.0).expect("ok"), 0.0);
        assert_approx(normalize_unit(99.0, 10.0, 20.0).expect("ok"), 1.0);
        assert_approx(normalize_percent(15.0, 10.0, 20.0).expect("ok"), 50.0);
        assert_approx(normalize_signed(15.0, 10.0, 20.0).expect("ok"), 0.0);
        // Flat range maps to the midpoint in every scale.
        assert_approx(normalize_unit(7.0, 7.0, 7.0).expect("ok"), 0.5);
        assert_approx(normalize_percent(7.0, 7.0, 7.0).expect("ok"), 50.0);
        assert_approx(normalize_signed(7.0, 7.0, 7.0).expect("ok"), 0.0);
    }

    #[test]
    fn normalize_rejects_invalid_and_saturates_infinities() {
        assert!(normalize_unit(f64::NAN, 0.0, 1.0).is_none());
        assert!(normalize_unit(0.5, 1.0, 0.0).is_none());
        assert!(normalize_unit(0.5, f64::NEG_INFINITY, 1.0).is_none());
        assert!(normalize_unit(0.5, 0.0, f64::INFINITY).is_none());
        assert!(normalize_percent(f64::NAN, 0.0, 1.0).is_none());
        assert_approx(normalize_unit(f64::INFINITY, 0.0, 1.0).expect("ok"), 1.0);
        assert_approx(
            normalize_unit(f64::NEG_INFINITY, 0.0, 1.0).expect("ok"),
            0.0,
        );
        // Extreme bounds must not overflow into NaN or out of range.
        let extreme = normalize_unit(0.0, -1.0e308, 1.0e308).expect("finite");
        assert!(OscillatorBounds::unit().contains(extreme));
        assert_approx(extreme, 0.5);
    }

    #[test]
    fn denormalize_round_trips_within_bounds() {
        let mut rng = Lcg::new(0x5eed_0002);
        for _ in 0..1_000 {
            let low = rng.next_range(-500.0, 0.0).expect("valid bounds");
            let high = rng.next_range(0.0, 500.0).expect("valid bounds");
            let value = rng.next_range(low, high).expect("valid bounds");
            let unit = normalize_unit(value, low, high).expect("finite");
            let back = denormalize_unit(unit, low, high).expect("finite");
            assert!(((low - EPSILON)..=(high + EPSILON)).contains(&back));
            assert!(approx_eq(back, value, 1e-6), "{back} vs {value}");
        }
        assert_approx(denormalize_unit(2.0, 10.0, 20.0).expect("ok"), 20.0);
        assert_approx(denormalize_unit(-1.0, 10.0, 20.0).expect("ok"), 10.0);
        assert_approx(denormalize_percent(25.0, 10.0, 20.0).expect("ok"), 12.5);
        assert!(denormalize_unit(f64::NAN, 0.0, 1.0).is_none());
        assert!(denormalize_unit(0.5, 1.0, 0.0).is_none());
    }

    #[test]
    fn stochastic_and_williams_respect_their_bounds() {
        let mut rng = Lcg::new(0x5eed_0003);
        for _ in 0..10_000 {
            let low = rng.next_range(0.0, 100.0).expect("valid bounds");
            let high = low + rng.next_range(0.0, 100.0).expect("valid");
            let close = rng.next_range(-50.0, 250.0).expect("valid");
            let k = stochastic_k(close, low, high).expect("finite");
            assert!(OscillatorBounds::percent().contains(k), "%K {k}");
            let r = williams_r(high, low, close).expect("finite");
            assert!(OscillatorBounds::williams().contains(r), "%R {r}");
            assert_approx(r, k - 100.0);
        }
        assert_approx(stochastic_k(5.0, 5.0, 5.0).expect("ok"), 50.0);
        assert_approx(williams_r(5.0, 5.0, 5.0).expect("ok"), -50.0);
        assert!(stochastic_k(1.0, 2.0, 1.0).is_none());
        assert!(williams_r(1.0, 2.0, 1.0).is_none());
    }

    #[test]
    fn rsi_from_gains_is_bounded_and_monotone() {
        assert_approx(rsi_from_gains(0.0, 0.0).expect("ok"), 50.0);
        assert_approx(rsi_from_gains(1.0, 0.0).expect("ok"), 100.0);
        assert_approx(rsi_from_gains(0.0, 1.0).expect("ok"), 0.0);
        assert_approx(rsi_from_gains(1.0, 1.0).expect("ok"), 50.0);
        assert!(rsi_from_gains(-1.0, 1.0).is_none());
        assert!(rsi_from_gains(1.0, f64::NAN).is_none());
        assert!(rsi_from_gains(f64::INFINITY, 1.0).is_none());
        let mut rng = Lcg::new(0x5eed_0004);
        let mut previous = -1.0_f64;
        for step in 0..=100_u32 {
            let gain = f64::from(step);
            let rsi = rsi_from_gains(gain, 10.0).expect("finite");
            assert!(OscillatorBounds::percent().contains(rsi));
            assert!(rsi >= previous, "RSI must not decrease as gains grow");
            previous = rsi;
        }
        for _ in 0..1_000 {
            let gain = rng.next_range(0.0, 1.0e6).expect("valid bounds");
            let loss = rng.next_range(0.0, 1.0e6).expect("valid bounds");
            let rsi = rsi_from_gains(gain, loss).expect("finite");
            assert!(OscillatorBounds::percent().contains(rsi), "rsi {rsi}");
        }
    }

    #[test]
    fn centering_and_squashing_stay_in_bounds() {
        assert_approx(center_percent(0.0).expect("ok"), -1.0);
        assert_approx(center_percent(50.0).expect("ok"), 0.0);
        assert_approx(center_percent(100.0).expect("ok"), 1.0);
        assert_approx(center_percent(250.0).expect("ok"), 1.0);
        assert_approx(percent_from_centered(-1.0).expect("ok"), 0.0);
        assert_approx(percent_from_centered(0.0).expect("ok"), 50.0);
        assert!(center_percent(f64::NAN).is_none());
        assert!(percent_from_centered(f64::NAN).is_none());
        assert_approx(squash_signed(0.0).expect("ok"), 0.0);
        assert_approx(squash_signed(f64::INFINITY).expect("ok"), 1.0);
        assert_approx(squash_signed(f64::NEG_INFINITY).expect("ok"), -1.0);
        assert!(squash_signed(f64::NAN).is_none());
        let mut rng = Lcg::new(0x5eed_0005);
        for _ in 0..10_000 {
            let value = rng.next_range(-1.0e9, 1.0e9).expect("valid");
            let signed = squash_signed(value).expect("finite");
            assert!(OscillatorBounds::signed().contains(signed));
            let percent = squash_percent(value).expect("finite");
            assert!(OscillatorBounds::percent().contains(percent));
            // Squash preserves sign and the centered round trip.
            assert!(
                signed.is_sign_positive() == value.is_sign_positive()
                    || approx_eq(signed, 0.0, EPSILON)
            );
            let round_trip =
                percent_from_centered(center_percent(percent).expect("ok")).expect("finite");
            assert!(approx_eq(round_trip, percent, 1e-9));
        }
    }

    #[test]
    fn bounds_struct_validates_and_measures_violations() {
        assert!(OscillatorBounds::new(1.0, 0.0).is_none());
        assert!(OscillatorBounds::new(f64::NAN, 1.0).is_none());
        assert!(OscillatorBounds::new(0.0, f64::INFINITY).is_none());
        let bounds = OscillatorBounds::percent();
        assert!(bounds.contains(0.0));
        assert!(bounds.contains(100.0));
        assert!(!bounds.contains(-EPSILON));
        assert!(!bounds.contains(f64::NAN));
        assert!(!bounds.contains(f64::INFINITY));
        assert!(bounds.contains_strict(50.0));
        assert!(!bounds.contains_strict(0.0));
        assert_approx(bounds.width(), 100.0);
        assert_approx(bounds.midpoint(), 50.0);
        assert_approx(bounds.violation(50.0).expect("ok"), 0.0);
        assert_approx(bounds.violation(-5.0).expect("ok"), 5.0);
        assert_approx(bounds.violation(130.0).expect("ok"), 30.0);
        assert!(bounds.violation(f64::NAN).is_none());
        assert!(bounds.violation(f64::INFINITY).expect("ok").is_infinite());
        assert_approx(bounds.clamp(250.0).expect("ok"), 100.0);
        assert_approx(bounds.normalize_unit(25.0).expect("ok"), 0.25);
        assert_approx(bounds.normalize_percent(25.0).expect("ok"), 25.0);
        assert_approx(OscillatorBounds::default().max, 1.0);
        // Midpoint of extreme bounds must stay finite.
        let extreme = OscillatorBounds::new(-1.0e308, 1.0e308).expect("valid");
        assert_approx(extreme.midpoint(), 0.0);
    }

    #[test]
    fn series_checks_handle_empty_short_and_dirty_input() {
        let bounds = OscillatorBounds::percent();
        let empty = check_series_bounds(&[], bounds);
        assert_eq!(empty, BoundsReport::empty());
        assert!(empty.all_in_bounds());
        assert!(all_within_bounds(&[], bounds));
        assert!(max_violation(&[], bounds).is_none());
        assert!(max_violation(&[f64::NAN], bounds).is_none());

        let clean = [0.0, 25.0, 50.0, 100.0];
        let report = check_series_bounds(&clean, bounds);
        assert_eq!(report.total, 4);
        assert_eq!(report.in_bounds, 4);
        assert_eq!(report.out_of_bounds, 0);
        assert_eq!(report.first_violation, None);
        assert_approx(report.min_seen.expect("seen"), 0.0);
        assert_approx(report.max_seen.expect("seen"), 100.0);
        assert!(all_within_bounds(&clean, bounds));
        assert_approx(max_violation(&clean, bounds).expect("ok"), 0.0);

        let dirty = [50.0, -10.0, f64::NAN, 120.0, f64::INFINITY];
        let report = check_series_bounds(&dirty, bounds);
        assert_eq!(report.total, 5);
        assert_eq!(report.in_bounds, 1);
        assert_eq!(report.out_of_bounds, 4);
        assert_eq!(report.non_finite, 2);
        assert_eq!(report.first_violation, Some(1));
        assert!(!report.all_in_bounds());
        assert!(!all_within_bounds(&dirty, bounds));
        assert!(max_violation(&dirty, bounds).expect("ok").is_infinite());
        assert_approx(max_violation(&[-10.0, 120.0], bounds).expect("ok"), 20.0);
    }

    #[test]
    fn generated_series_are_deterministic_and_bounded() {
        let first = deterministic_series(42, 1_000, 0.0, 100.0).expect("valid");
        let second = deterministic_series(42, 1_000, 0.0, 100.0).expect("valid");
        assert_eq!(first.len(), 1_000);
        for (a, b) in first.iter().zip(second.iter()) {
            assert_approx(*a, *b);
        }
        assert!(all_within_bounds(&first, OscillatorBounds::percent()));
        let report = check_series_bounds(&first, OscillatorBounds::percent());
        assert!(report.all_in_bounds());
        assert_eq!(report.in_bounds, 1_000);

        let empty = deterministic_series(42, 0, 0.0, 100.0).expect("valid");
        assert!(empty.is_empty());
        assert!(deterministic_series(42, 10, 100.0, 0.0).is_none());
        assert!(deterministic_series(42, 10, f64::NAN, 1.0).is_none());
        assert!(deterministic_series(42, MAX_SERIES_LEN + 1, 0.0, 1.0).is_none());

        let mut rng = Lcg::new(7);
        for _ in 0..10_000 {
            let unit = rng.next_unit_f64();
            assert!((0.0..1.0).contains(&unit), "unit {unit}");
            let percent = rng.next_percent();
            assert!((0.0..100.0).contains(&percent));
        }
        assert!(rng.next_range(1.0, 0.0).is_none());
        assert_approx(rng.next_range(3.0, 3.0).expect("ok"), 3.0);
    }

    #[test]
    fn clamp_and_approx_eq_edge_cases() {
        assert_approx(clamp_finite(5.0, 0.0, 10.0).expect("ok"), 5.0);
        assert_approx(clamp_finite(-5.0, 0.0, 10.0).expect("ok"), 0.0);
        assert_approx(clamp_finite(f64::INFINITY, 0.0, 10.0).expect("ok"), 10.0);
        assert_approx(clamp_finite(f64::NEG_INFINITY, 0.0, 10.0).expect("ok"), 0.0);
        assert!(clamp_finite(f64::NAN, 0.0, 10.0).is_none());
        assert!(clamp_finite(5.0, 10.0, 0.0).is_none());
        assert!(approx_eq(1.0, 1.0 + 1e-10, EPSILON));
        assert!(!approx_eq(1.0, 1.1, EPSILON));
        assert!(approx_eq(f64::INFINITY, f64::INFINITY, EPSILON));
        assert!(!approx_eq(f64::INFINITY, f64::NEG_INFINITY, EPSILON));
        assert!(!approx_eq(f64::NAN, f64::NAN, EPSILON));
    }
}
