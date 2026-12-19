//! Property-style checks for Wilder RSI bounds and flat-series handling.
//!
//! This module is intentionally standalone and std-only. It provides a small
//! Wilder RSI implementation plus deterministic series generators so tests can
//! assert the invariant that every defined RSI value lies in `[0, 100]`,
//! including for flat, monotonic, alternating, extreme, and pseudo-random
//! price paths.
//!
//! Flat-series convention: when both average gain and average loss are zero,
//! RSI is defined as the neutral value `50.0`. A series with gains but no
//! losses yields `100.0`; a series with losses but no gains yields `0.0`.
//! These conventions keep the output finite and inside the documented bounds
//! instead of propagating `NaN` from a `0 / 0` relative-strength ratio.
//!
//! Nothing here is a claim about strategy profitability. RSI bounds are a
//! numerical sanity property only; whether any RSI rule has an edge is a
//! separate walk-forward question answered with recorded data and costs.

/// Neutral RSI value returned for a perfectly flat series.
pub const RSI_FLAT_NEUTRAL: f64 = 50.0;

/// Lower bound of every defined RSI value produced by this module.
pub const RSI_MIN: f64 = 0.0;

/// Upper bound of every defined RSI value produced by this module.
pub const RSI_MAX: f64 = 100.0;

/// Computes RSI from Wilder-smoothed average gain and average loss.
///
/// The result is always finite and inside `[0, 100]`:
///
/// - both averages zero (flat series) returns [`RSI_FLAT_NEUTRAL`];
/// - positive gain with zero loss returns `100.0`;
/// - zero gain with positive loss returns `0.0`;
/// - non-finite inputs return [`RSI_FLAT_NEUTRAL`] rather than `NaN`, so a
///   bad upstream value cannot silently break the bounds invariant;
/// - negative inputs are treated as zero, since average gain/loss are
///   non-negative by construction.
pub fn rsi_from_averages(avg_gain: f64, avg_loss: f64) -> f64 {
    if !avg_gain.is_finite() || !avg_loss.is_finite() {
        return RSI_FLAT_NEUTRAL;
    }
    let gain = avg_gain.max(0.0);
    let loss = avg_loss.max(0.0);
    if gain == 0.0 && loss == 0.0 {
        RSI_FLAT_NEUTRAL
    } else if loss == 0.0 {
        RSI_MAX
    } else if gain == 0.0 {
        RSI_MIN
    } else {
        let relative_strength = gain / loss;
        (100.0 - 100.0 / (1.0 + relative_strength)).clamp(RSI_MIN, RSI_MAX)
    }
}

/// Computes the Wilder RSI series for `closes` with the given `period`.
///
/// The returned vector has the same length as `closes`. Entries before index
/// `period` are `None` because Wilder RSI needs `period` price changes for
/// its first average. A `period` of zero, fewer than `period + 1` closes, or
/// any non-finite close yields an all-`None` series (fail-closed: no value
/// is better than a value that might violate the bounds invariant).
///
/// Every `Some` value is guaranteed finite and inside `[0, 100]`, including
/// for flat series (neutral `50.0`), strictly rising series (`100.0`), and
/// strictly falling series (`0.0`).
pub fn wilder_rsi(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; closes.len()];
    if period == 0 || closes.len() <= period {
        return out;
    }
    if closes.iter().any(|close| !close.is_finite()) {
        return out;
    }

    let period_f = period as f64;
    let mut avg_gain = 0.0_f64;
    let mut avg_loss = 0.0_f64;
    for window in closes.windows(2).take(period) {
        let delta = window[1] - window[0];
        avg_gain += delta.max(0.0);
        avg_loss += (-delta).max(0.0);
    }
    avg_gain /= period_f;
    avg_loss /= period_f;
    out[period] = Some(rsi_from_averages(avg_gain, avg_loss));

    for (index, window) in closes.windows(2).enumerate().skip(period) {
        let delta = window[1] - window[0];
        let gain = delta.max(0.0);
        let loss = (-delta).max(0.0);
        avg_gain = (avg_gain * (period_f - 1.0) + gain) / period_f;
        avg_loss = (avg_loss * (period_f - 1.0) + loss) / period_f;
        out[index + 1] = Some(rsi_from_averages(avg_gain, avg_loss));
    }
    out
}

/// Returns `true` when every defined value in `series` is finite and inside
/// `[0, 100]`. `None` entries (warm-up bars) are ignored.
pub fn rsi_in_bounds(series: &[Option<f64>]) -> bool {
    series
        .iter()
        .flatten()
        .all(|value| value.is_finite() && *value >= RSI_MIN && *value <= RSI_MAX)
}

/// Counts the defined (`Some`) values in an RSI series.
pub fn count_defined(series: &[Option<f64>]) -> usize {
    series.iter().filter(|value| value.is_some()).count()
}

/// Builds a flat series of `len` copies of `value`.
///
/// Used to exercise the flat-series convention: RSI over this series must be
/// the neutral `50.0` at every defined bar, never `NaN`.
pub fn flat_series(value: f64, len: usize) -> Vec<f64> {
    vec![value; len]
}

/// Builds a deterministic pseudo-random walk for property-style tests.
///
/// A 64-bit linear congruential generator seeded by `seed` drives each step,
/// so a failing case reproduces exactly from its seed with no external
/// crates and no entropy source. Each step moves the price by at most
/// `max_step_fraction` (clamped to `[0, 0.9]`; non-finite means no movement)
/// of the current price, and the price is floored above zero. A non-finite
/// or non-positive `start` falls back to `100.0`.
pub fn deterministic_walk(seed: u64, len: usize, start: f64, max_step_fraction: f64) -> Vec<f64> {
    let step_cap = if max_step_fraction.is_finite() {
        max_step_fraction.clamp(0.0, 0.9)
    } else {
        0.0
    };
    let mut price = if start.is_finite() && start > 0.0 {
        start
    } else {
        100.0
    };
    let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(price);
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // Top 53 bits mapped to [0, 1), then centred on zero.
        let unit = (state >> 11) as f64 / 9_007_199_254_740_992.0;
        let centred = unit * 2.0 - 1.0;
        price = (price * (1.0 + centred * step_cap)).max(0.01);
    }
    out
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

    fn assert_all_defined_equal(series: &[Option<f64>], expected: f64) {
        assert!(count_defined(series) > 0, "expected some defined values");
        for value in series.iter().flatten() {
            assert_close(*value, expected);
        }
    }

    #[test]
    fn flat_series_is_neutral_fifty_everywhere() {
        for period in [1_usize, 7, 14, 50] {
            let closes = flat_series(42_000.0, 200);
            let rsi = wilder_rsi(&closes, period);
            assert!(rsi_in_bounds(&rsi), "period {period} out of bounds");
            assert_all_defined_equal(&rsi, RSI_FLAT_NEUTRAL);
            assert_eq!(count_defined(&rsi), 200 - period);
        }
    }

    #[test]
    fn strictly_rising_series_is_one_hundred() {
        let closes: Vec<f64> = (0..120).map(|i| 100.0 + i as f64).collect();
        for period in [7_usize, 14] {
            let rsi = wilder_rsi(&closes, period);
            assert!(rsi_in_bounds(&rsi));
            assert_all_defined_equal(&rsi, RSI_MAX);
        }
    }

    #[test]
    fn strictly_falling_series_is_zero() {
        let closes: Vec<f64> = (0..120).map(|i| 500.0 - i as f64).collect();
        for period in [7_usize, 14] {
            let rsi = wilder_rsi(&closes, period);
            assert!(rsi_in_bounds(&rsi));
            assert_all_defined_equal(&rsi, RSI_MIN);
        }
    }

    #[test]
    fn alternating_series_stays_in_bounds() {
        let closes: Vec<f64> = (0..300)
            .map(|i| if i % 2 == 0 { 100.0 } else { 103.0 })
            .collect();
        for period in [2_usize, 7, 14, 30] {
            let rsi = wilder_rsi(&closes, period);
            assert!(rsi_in_bounds(&rsi), "period {period} out of bounds");
            assert_eq!(count_defined(&rsi), 300 - period);
        }
    }

    #[test]
    fn deterministic_walks_stay_in_bounds_for_many_seeds() {
        for seed in 0..64_u64 {
            let closes = deterministic_walk(seed, 400, 67_000.0, 0.02);
            for period in [1_usize, 7, 14, 50] {
                let rsi = wilder_rsi(&closes, period);
                assert!(
                    rsi_in_bounds(&rsi),
                    "seed {seed} period {period} out of bounds"
                );
                assert_eq!(count_defined(&rsi), 400 - period);
            }
        }
    }

    #[test]
    fn extreme_jumps_and_crashes_stay_in_bounds() {
        let mut closes = flat_series(100.0, 60);
        closes.extend([100_000.0, 1.0, 50_000.0, 0.5, 25_000.0]);
        closes.extend(flat_series(25_000.0, 60));
        for period in [7_usize, 14] {
            let rsi = wilder_rsi(&closes, period);
            assert!(rsi_in_bounds(&rsi), "period {period} out of bounds");
        }
    }

    #[test]
    fn tiny_moves_around_flat_stay_in_bounds() {
        // Moves at the edge of f64 resolution relative to the price level:
        // the ratio must still not produce NaN or escape [0, 100].
        let closes: Vec<f64> = (0..200)
            .map(|i| 100_000.0 + (i % 3) as f64 * 1e-9)
            .collect();
        let rsi = wilder_rsi(&closes, 14);
        assert!(rsi_in_bounds(&rsi));
    }

    #[test]
    fn insufficient_data_and_zero_period_yield_no_values() {
        assert_eq!(count_defined(&wilder_rsi(&[], 14)), 0);
        assert_eq!(count_defined(&wilder_rsi(&[100.0], 14)), 0);
        assert_eq!(count_defined(&wilder_rsi(&flat_series(1.0, 14), 14)), 0);
        assert_eq!(count_defined(&wilder_rsi(&flat_series(1.0, 100), 0)), 0);
        // Exactly period + 1 closes yields exactly one defined value.
        let rsi = wilder_rsi(&flat_series(1.0, 15), 14);
        assert_eq!(count_defined(&rsi), 1);
        assert!(rsi_in_bounds(&rsi));
    }

    #[test]
    fn non_finite_close_fails_closed() {
        let mut closes = deterministic_walk(7, 100, 100.0, 0.01);
        closes[50] = f64::NAN;
        let rsi = wilder_rsi(&closes, 14);
        assert_eq!(count_defined(&rsi), 0);
        assert!(rsi_in_bounds(&rsi));

        let mut closes = deterministic_walk(7, 100, 100.0, 0.01);
        closes[10] = f64::INFINITY;
        assert_eq!(count_defined(&wilder_rsi(&closes, 14)), 0);
    }

    #[test]
    fn rsi_from_averages_edge_cases() {
        assert_close(rsi_from_averages(0.0, 0.0), RSI_FLAT_NEUTRAL);
        assert_close(rsi_from_averages(1.0, 0.0), RSI_MAX);
        assert_close(rsi_from_averages(0.0, 1.0), RSI_MIN);
        assert_close(rsi_from_averages(1.0, 1.0), 50.0);
        assert_close(rsi_from_averages(f64::NAN, 1.0), RSI_FLAT_NEUTRAL);
        assert_close(rsi_from_averages(1.0, f64::INFINITY), RSI_FLAT_NEUTRAL);
        assert_close(rsi_from_averages(-5.0, -5.0), RSI_FLAT_NEUTRAL);
        // Extreme ratios approach but never escape the bounds.
        let high = rsi_from_averages(1e12, 1e-12);
        assert!((99.0..=RSI_MAX).contains(&high));
        let low = rsi_from_averages(1e-12, 1e12);
        assert!((RSI_MIN..1.0).contains(&low));
    }

    #[test]
    fn flat_then_moving_recovers_from_neutral() {
        // A long flat stretch pins RSI at 50; once prices move, RSI must
        // leave 50 smoothly and remain in bounds throughout.
        let mut closes = flat_series(100.0, 100);
        closes.extend((1..=50).map(|i| 100.0 + i as f64));
        let rsi = wilder_rsi(&closes, 14);
        assert!(rsi_in_bounds(&rsi));
        let at_flat_end = rsi[99].expect("defined during flat stretch");
        assert_close(at_flat_end, RSI_FLAT_NEUTRAL);
        let last = rsi[rsi.len() - 1].expect("defined at end");
        assert!(last > 90.0, "expected RSI to rise after rally, got {last}");
    }

    #[test]
    fn deterministic_walk_is_reproducible_and_positive() {
        let a = deterministic_walk(123, 100, 100.0, 0.05);
        let b = deterministic_walk(123, 100, 100.0, 0.05);
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b.iter()) {
            assert_close(*x, *y);
            assert!(*x > 0.0 && x.is_finite());
        }
        // Zero step cap reproduces a flat series.
        let flat = deterministic_walk(999, 50, 250.0, 0.0);
        assert_all_defined_equal(&wilder_rsi(&flat, 14), RSI_FLAT_NEUTRAL);
    }
}
