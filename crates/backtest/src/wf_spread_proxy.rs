//! Spread proxy statistics derived from candle high-low ranges.
//!
//! Recorded klines carry no bid/ask quotes, so the true spread paid on a
//! fill cannot be read from the data. The per-bar high-low range, expressed
//! in basis points of the bar midpoint, is used here as a crude proxy: it
//! bounds how far price travelled inside the bar and therefore how wrong a
//! next-open fill assumption could plausibly be.
//!
//! Limits, stated plainly: the range is mostly volatility, not spread. It
//! overstates the quoted spread, often by a large multiple on 15-minute
//! bars, and it says nothing about order-book depth. These statistics are
//! a sanity check on the assumed slippage allowance (5 bps per side by
//! default in Step 4), not a measurement of execution cost and not
//! evidence for or against profitability.

/// Basis points in a whole unit (100%).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Default fraction of the median range taken as a one-side slippage
/// proxy. A heuristic only; see the module docs for its limits.
pub const DEFAULT_RANGE_FRACTION: f64 = 0.05;

/// Default floor for a suggested slippage proxy, in bps per side.
pub const DEFAULT_PROXY_MIN_BPS: f64 = 1.0;

/// Default ceiling for a suggested slippage proxy, in bps per side.
pub const DEFAULT_PROXY_MAX_BPS: f64 = 20.0;

/// Summary statistics over a set of high-low ranges, in basis points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpreadProxyStats {
    /// Number of usable bars that fed the statistics.
    pub count: usize,
    /// Number of bars rejected as unusable (non-finite, non-positive, or
    /// high below low).
    pub skipped: usize,
    /// Arithmetic mean range, in bps.
    pub mean_bps: f64,
    /// Median (50th percentile) range, in bps.
    pub median_bps: f64,
    /// 25th percentile range, in bps.
    pub p25_bps: f64,
    /// 75th percentile range, in bps.
    pub p75_bps: f64,
    /// 90th percentile range, in bps.
    pub p90_bps: f64,
    /// 95th percentile range, in bps.
    pub p95_bps: f64,
    /// Smallest observed range, in bps.
    pub min_bps: f64,
    /// Largest observed range, in bps.
    pub max_bps: f64,
    /// Population standard deviation of the ranges, in bps.
    pub stddev_bps: f64,
}

impl SpreadProxyStats {
    /// Interquartile range (`p75 - p25`), in bps.
    #[must_use]
    pub fn iqr_bps(&self) -> f64 {
        self.p75_bps - self.p25_bps
    }

    /// Suggested one-side slippage proxy: `fraction` of the median range,
    /// clamped into `[min_bps, max_bps]`.
    ///
    /// Returns `None` unless `fraction` is in `(0, 1]` and the clamp
    /// bounds are finite with `0 <= min_bps <= max_bps`. The result is a
    /// heuristic sanity value, not a measured spread.
    #[must_use]
    pub fn suggested_slippage_bps(&self, fraction: f64, min_bps: f64, max_bps: f64) -> Option<f64> {
        if !fraction.is_finite() || fraction <= 0.0 || fraction > 1.0 {
            return None;
        }
        if !min_bps.is_finite() || !max_bps.is_finite() || min_bps < 0.0 || min_bps > max_bps {
            return None;
        }
        Some((self.median_bps * fraction).clamp(min_bps, max_bps))
    }

    /// [`Self::suggested_slippage_bps`] with the module defaults.
    #[must_use]
    pub fn default_slippage_proxy_bps(&self) -> f64 {
        // The defaults satisfy the validation above by construction.
        self.suggested_slippage_bps(
            DEFAULT_RANGE_FRACTION,
            DEFAULT_PROXY_MIN_BPS,
            DEFAULT_PROXY_MAX_BPS,
        )
        .unwrap_or(DEFAULT_PROXY_MIN_BPS)
    }
}

/// High-low range in bps of the bar midpoint: `(high - low) / mid * 10_000`
/// where `mid = (high + low) / 2`.
///
/// Returns `None` for non-finite or non-positive prices, or `high < low`.
/// A flat bar (`high == low`) yields `Some(0.0)`.
#[must_use]
pub fn range_bps(high: f64, low: f64) -> Option<f64> {
    if !high.is_finite() || !low.is_finite() || low <= 0.0 || high < low {
        return None;
    }
    let mid = (high + low) / 2.0;
    Some((high - low) / mid * BPS_PER_UNIT)
}

/// High-low range in bps of an explicit reference price (for example the
/// close): `(high - low) / reference * 10_000`.
///
/// Returns `None` under the same conditions as [`range_bps`], or when
/// `reference` is non-finite or non-positive.
#[must_use]
pub fn range_bps_vs_reference(high: f64, low: f64, reference: f64) -> Option<f64> {
    if !reference.is_finite() || reference <= 0.0 {
        return None;
    }
    range_bps(high, low)?;
    Some((high - low) / reference * BPS_PER_UNIT)
}

/// Collects the usable range-bps values from `(high, low)` bar pairs,
/// silently dropping bars that [`range_bps`] rejects.
#[must_use]
pub fn collect_range_bps(bars: &[(f64, f64)]) -> Vec<f64> {
    bars.iter()
        .filter_map(|&(high, low)| range_bps(high, low))
        .collect()
}

/// Computes [`SpreadProxyStats`] from `(high, low)` bar pairs.
///
/// Returns `None` when no bar is usable. Percentiles use linear
/// interpolation between closest ranks (the common "type 7" method).
#[must_use]
pub fn spread_proxy_stats(bars: &[(f64, f64)]) -> Option<SpreadProxyStats> {
    let values = collect_range_bps(bars);
    stats_from_range_bps(&values, bars.len() - values.len())
}

/// Computes [`SpreadProxyStats`] from pre-computed range-bps values.
///
/// Non-finite or negative values are dropped and added to `skipped`.
/// Returns `None` when no value is usable.
#[must_use]
pub fn stats_from_range_bps(values: &[f64], skipped: usize) -> Option<SpreadProxyStats> {
    let mut usable: Vec<f64> = values
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .collect();
    if usable.is_empty() {
        return None;
    }
    let skipped = skipped + (values.len() - usable.len());
    usable.sort_by(f64::total_cmp);

    let count = usable.len();
    let mean_bps = usable.iter().sum::<f64>() / count as f64;
    let variance = usable
        .iter()
        .map(|v| (v - mean_bps) * (v - mean_bps))
        .sum::<f64>()
        / count as f64;

    Some(SpreadProxyStats {
        count,
        skipped,
        mean_bps,
        median_bps: percentile_sorted(&usable, 50.0),
        p25_bps: percentile_sorted(&usable, 25.0),
        p75_bps: percentile_sorted(&usable, 75.0),
        p90_bps: percentile_sorted(&usable, 90.0),
        p95_bps: percentile_sorted(&usable, 95.0),
        min_bps: usable[0],
        max_bps: usable[count - 1],
        stddev_bps: variance.sqrt(),
    })
}

/// Fraction of usable values at or above `threshold_bps`, in `[0, 1]`.
///
/// Useful for asking how often the bar range alone exceeded the total
/// assumed cost per side. Returns `None` when no value is usable or the
/// threshold is non-finite or negative.
#[must_use]
pub fn fraction_at_or_above(values: &[f64], threshold_bps: f64) -> Option<f64> {
    if !threshold_bps.is_finite() || threshold_bps < 0.0 {
        return None;
    }
    let mut usable = 0_usize;
    let mut at_or_above = 0_usize;
    for &value in values {
        if value.is_finite() && value >= 0.0 {
            usable += 1;
            if value >= threshold_bps {
                at_or_above += 1;
            }
        }
    }
    if usable == 0 {
        return None;
    }
    Some(at_or_above as f64 / usable as f64)
}

/// Ratio of an assumed slippage allowance to a proxy value.
///
/// Above `1.0` the assumption is more conservative than the proxy; below
/// `1.0` it is more optimistic. Returns `None` unless both inputs are
/// finite, `assumed_bps >= 0`, and `proxy_bps > 0`.
#[must_use]
pub fn coverage_ratio(assumed_bps: f64, proxy_bps: f64) -> Option<f64> {
    let invalid =
        !assumed_bps.is_finite() || !proxy_bps.is_finite() || assumed_bps < 0.0 || proxy_bps <= 0.0;
    if invalid {
        return None;
    }
    Some(assumed_bps / proxy_bps)
}

/// Linear-interpolation percentile of an ascending-sorted, non-empty slice.
fn percentile_sorted(sorted: &[f64], percentile: f64) -> f64 {
    debug_assert!(!sorted.is_empty());
    if sorted.len() == 1 {
        return sorted[0];
    }
    let rank = percentile / 100.0 * (sorted.len() - 1) as f64;
    let lower = rank.floor() as usize;
    let upper = rank.ceil() as usize;
    if lower == upper {
        return sorted[lower];
    }
    let weight = rank - lower as f64;
    sorted[lower] * (1.0 - weight) + sorted[upper] * weight
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}"
        );
    }

    /// Bars with midpoint 100 and ranges of 100, 200, 400 and 600 bps.
    fn sample_bars() -> [(f64, f64); 4] {
        [(100.5, 99.5), (101.0, 99.0), (102.0, 98.0), (103.0, 97.0)]
    }

    #[test]
    fn range_bps_uses_midpoint() {
        assert_close(range_bps(101.0, 99.0).expect("valid bar"), 200.0);
        assert_close(range_bps(100.0, 100.0).expect("flat bar"), 0.0);
    }

    #[test]
    fn range_bps_rejects_invalid_bars() {
        assert_eq!(range_bps(99.0, 101.0), None);
        assert_eq!(range_bps(101.0, 0.0), None);
        assert_eq!(range_bps(f64::NAN, 99.0), None);
        assert_eq!(range_bps(101.0, f64::INFINITY), None);
    }

    #[test]
    fn range_bps_vs_reference_uses_given_price() {
        assert_close(
            range_bps_vs_reference(102.0, 98.0, 100.0).expect("valid"),
            400.0,
        );
        assert_eq!(range_bps_vs_reference(102.0, 98.0, 0.0), None);
        assert_eq!(range_bps_vs_reference(98.0, 102.0, 100.0), None);
    }

    #[test]
    fn stats_match_hand_computed_values() {
        let stats = spread_proxy_stats(&sample_bars()).expect("usable bars");
        assert_eq!(stats.count, 4);
        assert_eq!(stats.skipped, 0);
        assert_close(stats.mean_bps, 325.0);
        assert_close(stats.median_bps, 300.0);
        assert_close(stats.p25_bps, 175.0);
        assert_close(stats.p75_bps, 450.0);
        assert_close(stats.p90_bps, 540.0);
        assert_close(stats.min_bps, 100.0);
        assert_close(stats.max_bps, 600.0);
        assert_close(stats.iqr_bps(), 275.0);
        // Population variance of [100, 200, 400, 600] is 36_875.
        assert_close(stats.stddev_bps, 36_875.0_f64.sqrt());
    }

    #[test]
    fn stats_count_skipped_and_handle_empty() {
        let bars = [(101.0, 99.0), (99.0, 101.0), (f64::NAN, 1.0)];
        let stats = spread_proxy_stats(&bars).expect("one usable bar");
        assert_eq!(stats.count, 1);
        assert_eq!(stats.skipped, 2);
        assert_close(stats.median_bps, 200.0);
        assert_close(stats.stddev_bps, 0.0);

        assert_eq!(spread_proxy_stats(&[]), None);
        assert_eq!(stats_from_range_bps(&[-1.0, f64::NAN], 0), None);
    }

    #[test]
    fn fraction_at_or_above_threshold() {
        let values = collect_range_bps(&sample_bars());
        assert_close(fraction_at_or_above(&values, 200.0).expect("usable"), 0.75);
        assert_close(fraction_at_or_above(&values, 601.0).expect("usable"), 0.0);
        assert_eq!(fraction_at_or_above(&values, -1.0), None);
        assert_eq!(fraction_at_or_above(&[], 10.0), None);
    }

    #[test]
    fn suggested_proxy_scales_and_clamps() {
        let stats = spread_proxy_stats(&sample_bars()).expect("usable bars");
        // 5% of the 300 bps median range.
        assert_close(stats.default_slippage_proxy_bps(), 15.0);
        // Clamped at both ends.
        assert_close(
            stats.suggested_slippage_bps(0.5, 1.0, 20.0).expect("valid"),
            20.0,
        );
        assert_close(
            stats
                .suggested_slippage_bps(0.001, 1.0, 20.0)
                .expect("valid"),
            1.0,
        );
        // Invalid parameters are refused, not silently repaired.
        assert_eq!(stats.suggested_slippage_bps(0.0, 1.0, 20.0), None);
        assert_eq!(stats.suggested_slippage_bps(1.5, 1.0, 20.0), None);
        assert_eq!(stats.suggested_slippage_bps(0.05, 20.0, 1.0), None);
    }

    #[test]
    fn coverage_ratio_compares_assumption_to_proxy() {
        assert_close(coverage_ratio(5.0, 15.0).expect("valid"), 1.0 / 3.0);
        assert_close(coverage_ratio(15.0, 15.0).expect("valid"), 1.0);
        assert_eq!(coverage_ratio(5.0, 0.0), None);
        assert_eq!(coverage_ratio(-5.0, 15.0), None);
    }
}
