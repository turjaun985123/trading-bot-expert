//! Price-range summary for a recorded close-price series.
//!
//! This module is a small, standalone descriptive-statistics helper for the
//! recorded-data backtest work. Given a slice of closing prices in
//! chronological order it reports the minimum and maximum close, the
//! period return from the first to the last close, and the range width
//! expressed as a percentage.
//!
//! Definitions used here:
//!
//! * **Period return** is `(last - first) / first`, a fraction, so `0.10`
//!   means the last close is ten percent above the first. It is a plain
//!   buy-and-hold style figure over the window: no fees, slippage, or
//!   compounding of intermediate moves are included.
//! * **Range percent** is `(max - min) / min * 100`, the full span of the
//!   window relative to its lowest close, expressed in percent. It
//!   describes how far price travelled inside the window, not a tradable
//!   outcome; capturing the whole range would require buying exactly at
//!   the minimum and selling exactly at the maximum, which this module
//!   does not claim any strategy can do.
//!
//! All inputs must be finite and strictly positive. An empty slice, or a
//! slice containing a non-finite or non-positive value, yields `None`
//! rather than a silently wrong summary, because recorded candle data
//! with a zero or `NaN` close is corrupt and should fail loudly upstream.

/// Summary of the price range of a close-price series.
///
/// Constructed by [`price_range`]. The first and last closes are retained
/// alongside the extremes so the period return can be derived without
/// re-scanning the series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceRange {
    /// Lowest close in the series.
    pub min_close: f64,
    /// Highest close in the series.
    pub max_close: f64,
    /// First (oldest) close in the series.
    pub first_close: f64,
    /// Last (newest) close in the series.
    pub last_close: f64,
    /// Number of closes the summary was computed from.
    pub count: usize,
}

impl PriceRange {
    /// Absolute width of the range: `max_close - min_close`.
    ///
    /// Always non-negative for a summary built by [`price_range`].
    pub fn width(&self) -> f64 {
        self.max_close - self.min_close
    }

    /// Range width as a percentage of the minimum close.
    ///
    /// `(max_close - min_close) / min_close * 100`. A flat series returns
    /// `0.0`. This is a descriptive span measure only; see the module
    /// documentation for why it is not a capturable return.
    pub fn range_percent(&self) -> f64 {
        self.width() / self.min_close * 100.0
    }

    /// Period return as a fraction: `(last_close - first_close) / first_close`.
    ///
    /// Positive when the series ends above where it started, negative when
    /// it ends below. Fees and slippage are not deducted.
    pub fn period_return(&self) -> f64 {
        (self.last_close - self.first_close) / self.first_close
    }

    /// Period return expressed in percent, e.g. `-18.0` for a fall of
    /// eighteen percent from the first to the last close.
    pub fn period_return_percent(&self) -> f64 {
        self.period_return() * 100.0
    }

    /// Midpoint of the range: `(min_close + max_close) / 2`.
    pub fn midpoint(&self) -> f64 {
        (self.min_close + self.max_close) / 2.0
    }

    /// Where `price` sits inside the range, as a fraction.
    ///
    /// Returns `0.0` at the minimum close and `1.0` at the maximum close.
    /// Values outside the range are reported as-is (below `0.0` or above
    /// `1.0`) rather than clamped, so callers can see breakouts. Returns
    /// `None` for a flat range (zero width, where position is undefined)
    /// or for a non-finite `price`.
    pub fn position_of(&self, price: f64) -> Option<f64> {
        if !price.is_finite() || self.width() == 0.0 {
            return None;
        }
        Some((price - self.min_close) / self.width())
    }

    /// Whether the series ended at or above where it started.
    pub fn ended_up(&self) -> bool {
        self.last_close >= self.first_close
    }
}

/// Returns `true` when every close is finite and strictly positive.
///
/// An empty slice is considered invalid here, since no range can be
/// summarised from it.
pub fn closes_are_valid(closes: &[f64]) -> bool {
    !closes.is_empty() && closes.iter().all(|c| c.is_finite() && *c > 0.0)
}

/// Computes the [`PriceRange`] summary of a close-price series.
///
/// `closes` must be in chronological order; the period return depends on
/// the first and last elements. Returns `None` for an empty slice or when
/// any close is non-finite or non-positive.
pub fn price_range(closes: &[f64]) -> Option<PriceRange> {
    if !closes_are_valid(closes) {
        return None;
    }
    let first_close = *closes.first()?;
    let last_close = *closes.last()?;
    let mut min_close = first_close;
    let mut max_close = first_close;
    for &close in closes {
        if close < min_close {
            min_close = close;
        }
        if close > max_close {
            max_close = close;
        }
    }
    Some(PriceRange {
        min_close,
        max_close,
        first_close,
        last_close,
        count: closes.len(),
    })
}

/// Minimum close in the series, or `None` if the series is invalid.
pub fn min_close(closes: &[f64]) -> Option<f64> {
    price_range(closes).map(|range| range.min_close)
}

/// Maximum close in the series, or `None` if the series is invalid.
pub fn max_close(closes: &[f64]) -> Option<f64> {
    price_range(closes).map(|range| range.max_close)
}

/// Period return as a fraction, or `None` if the series is invalid.
///
/// See [`PriceRange::period_return`] for the definition and its limits.
pub fn period_return(closes: &[f64]) -> Option<f64> {
    price_range(closes).map(|range| range.period_return())
}

/// Range width as a percentage of the minimum close, or `None` if the
/// series is invalid.
///
/// See [`PriceRange::range_percent`] for the definition and its limits.
pub fn range_percent(closes: &[f64]) -> Option<f64> {
    price_range(closes).map(|range| range.range_percent())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}",
        );
    }

    #[test]
    fn summarises_min_max_first_last_and_count() {
        let range = price_range(&[100.0, 120.0, 90.0, 110.0]).expect("valid series");
        assert_close(range.min_close, 90.0);
        assert_close(range.max_close, 120.0);
        assert_close(range.first_close, 100.0);
        assert_close(range.last_close, 110.0);
        assert_eq!(range.count, 4);
    }

    #[test]
    fn period_return_is_fraction_from_first_to_last() {
        // Ends 10% above the start despite dipping in between.
        let up = price_range(&[100.0, 80.0, 110.0]).expect("valid series");
        assert_close(up.period_return(), 0.10);
        assert_close(up.period_return_percent(), 10.0);
        assert!(up.ended_up());

        // A falling window reports a negative return, honestly.
        let down = period_return(&[100.0, 90.0, 82.0]).expect("valid series");
        assert_close(down, -0.18);
        let down_range = price_range(&[100.0, 90.0, 82.0]).expect("valid series");
        assert!(!down_range.ended_up());
    }

    #[test]
    fn range_percent_is_span_relative_to_minimum() {
        // Span 90..120 is 30 wide, which is a third of the 90 minimum.
        let pct = range_percent(&[100.0, 120.0, 90.0, 110.0]).expect("valid series");
        assert_close(pct, 100.0 / 3.0);

        let range = price_range(&[50.0, 75.0]).expect("valid series");
        assert_close(range.width(), 25.0);
        assert_close(range.range_percent(), 50.0);
        assert_close(range.midpoint(), 62.5);
    }

    #[test]
    fn flat_series_has_zero_range_and_return() {
        let range = price_range(&[42.0, 42.0, 42.0]).expect("valid series");
        assert_close(range.width(), 0.0);
        assert_close(range.range_percent(), 0.0);
        assert_close(range.period_return(), 0.0);
        assert!(range.ended_up());
        // Position inside a zero-width range is undefined.
        assert_eq!(range.position_of(42.0), None);
    }

    #[test]
    fn single_close_is_its_own_range() {
        let range = price_range(&[123.5]).expect("valid series");
        assert_close(range.min_close, 123.5);
        assert_close(range.max_close, 123.5);
        assert_close(range.period_return(), 0.0);
        assert_eq!(range.count, 1);
    }

    #[test]
    fn invalid_series_are_rejected() {
        assert_eq!(price_range(&[]), None);
        assert_eq!(price_range(&[100.0, 0.0, 101.0]), None);
        assert_eq!(price_range(&[100.0, -5.0]), None);
        assert_eq!(price_range(&[100.0, f64::NAN]), None);
        assert_eq!(price_range(&[f64::INFINITY, 100.0]), None);
        assert!(!closes_are_valid(&[]));
        assert!(closes_are_valid(&[1.0, 2.0]));
        assert_eq!(min_close(&[]), None);
        assert_eq!(max_close(&[f64::NAN]), None);
        assert_eq!(period_return(&[0.0]), None);
        assert_eq!(range_percent(&[-1.0]), None);
    }

    #[test]
    fn free_functions_agree_with_struct() {
        let closes = [200.0, 150.0, 300.0, 240.0];
        assert_close(min_close(&closes).expect("valid"), 150.0);
        assert_close(max_close(&closes).expect("valid"), 300.0);
        assert_close(period_return(&closes).expect("valid"), 0.20);
        assert_close(range_percent(&closes).expect("valid"), 100.0);
    }

    #[test]
    fn position_of_reports_fraction_and_breakouts() {
        let range = price_range(&[100.0, 200.0]).expect("valid series");
        assert_close(range.position_of(100.0).expect("defined"), 0.0);
        assert_close(range.position_of(150.0).expect("defined"), 0.5);
        assert_close(range.position_of(200.0).expect("defined"), 1.0);
        // Outside the range is reported, not clamped.
        assert_close(range.position_of(250.0).expect("defined"), 1.5);
        assert_close(range.position_of(50.0).expect("defined"), -0.5);
        assert_eq!(range.position_of(f64::NAN), None);
    }
}
