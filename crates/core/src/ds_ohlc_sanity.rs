//! OHLC consistency (sanity) checks for recorded candle data.
//!
//! A well-formed OHLC bar must satisfy, for finite positive prices:
//!
//! - `high >= max(open, close)`
//! - `low <= min(open, close)`
//! - `high >= low`
//!
//! Recorded exchange archives occasionally contain corrupt rows (truncated
//! fields, swapped columns, placeholder zeros). Feeding such bars into a
//! backtest silently distorts fills and metrics, so this module counts every
//! violation instead of repairing or dropping data: the caller decides
//! whether a series is clean enough to use. Nothing here makes any claim
//! about strategy performance; it only measures data consistency.
//!
//! This module is standalone and std-only: it defines its own [`OhlcBar`]
//! rather than importing candle types from other crate modules, so callers
//! map their candle representation into it at the boundary.

/// One OHLC bar reduced to the four prices the sanity rules inspect.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OhlcBar {
    /// Opening price of the bar.
    pub open: f64,
    /// Highest traded price of the bar.
    pub high: f64,
    /// Lowest traded price of the bar.
    pub low: f64,
    /// Closing price of the bar.
    pub close: f64,
}

impl OhlcBar {
    /// Creates a bar from its four prices, in open/high/low/close order.
    pub fn new(open: f64, high: f64, low: f64, close: f64) -> Self {
        Self {
            open,
            high,
            low,
            close,
        }
    }
}

/// A single way a bar can break the OHLC consistency rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViolationKind {
    /// At least one price is NaN or infinite. Counted once per bar, and
    /// ordering checks are skipped for that bar because comparisons
    /// against non-finite values are meaningless.
    NonFinite,
    /// At least one price is zero or negative. Counted once per bar;
    /// ordering checks still run, since they remain well-defined.
    NonPositive,
    /// `high < open`.
    HighBelowOpen,
    /// `high < close`.
    HighBelowClose,
    /// `low > open`.
    LowAboveOpen,
    /// `low > close`.
    LowAboveClose,
    /// `high < low`. Always accompanied by at least one of the four
    /// ordering violations above, but counted separately because it is
    /// the clearest sign of swapped or corrupt columns.
    HighBelowLow,
}

/// One violation, tied to the position of the offending bar in its series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Violation {
    /// Zero-based index of the offending bar in the checked slice.
    pub index: usize,
    /// Which rule the bar broke.
    pub kind: ViolationKind,
}

/// Aggregate violation counts for a checked series.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SanityReport {
    /// Number of bars checked.
    pub total_bars: usize,
    /// Number of bars with at least one violation.
    pub bars_with_violations: usize,
    /// Total violations across all bars (a bar can contribute several).
    pub total_violations: usize,
    /// Bars with a non-finite price.
    pub non_finite: usize,
    /// Bars with a zero or negative price.
    pub non_positive: usize,
    /// Bars where `high < open`.
    pub high_below_open: usize,
    /// Bars where `high < close`.
    pub high_below_close: usize,
    /// Bars where `low > open`.
    pub low_above_open: usize,
    /// Bars where `low > close`.
    pub low_above_close: usize,
    /// Bars where `high < low`.
    pub high_below_low: usize,
    /// Index of the first bar with any violation, if there is one.
    pub first_violation_index: Option<usize>,
}

impl SanityReport {
    /// Returns `true` when no bar broke any rule.
    pub fn is_clean(&self) -> bool {
        self.total_violations == 0
    }

    /// Fraction of bars with at least one violation, in `0.0..=1.0`.
    /// Returns `0.0` for an empty series.
    pub fn violation_rate(&self) -> f64 {
        if self.total_bars == 0 {
            0.0
        } else {
            self.bars_with_violations as f64 / self.total_bars as f64
        }
    }

    fn record(&mut self, index: usize, kinds: &[ViolationKind]) {
        if kinds.is_empty() {
            return;
        }
        self.bars_with_violations += 1;
        self.total_violations += kinds.len();
        if self.first_violation_index.is_none() {
            self.first_violation_index = Some(index);
        }
        for kind in kinds {
            match kind {
                ViolationKind::NonFinite => self.non_finite += 1,
                ViolationKind::NonPositive => self.non_positive += 1,
                ViolationKind::HighBelowOpen => self.high_below_open += 1,
                ViolationKind::HighBelowClose => self.high_below_close += 1,
                ViolationKind::LowAboveOpen => self.low_above_open += 1,
                ViolationKind::LowAboveClose => self.low_above_close += 1,
                ViolationKind::HighBelowLow => self.high_below_low += 1,
            }
        }
    }
}

/// Checks one bar with exact comparisons and returns every rule it breaks,
/// in a stable order. An empty vector means the bar is consistent.
pub fn check_bar(bar: &OhlcBar) -> Vec<ViolationKind> {
    check_bar_with_tolerance(bar, 0.0)
}

/// Checks one bar, allowing ordering violations up to `tolerance` in
/// absolute price terms (useful when prices round-tripped through a
/// decimal format). A negative or non-finite tolerance is treated as
/// `0.0`. Non-finite and non-positive prices are never excused.
pub fn check_bar_with_tolerance(bar: &OhlcBar, tolerance: f64) -> Vec<ViolationKind> {
    let prices = [bar.open, bar.high, bar.low, bar.close];
    if prices.iter().any(|price| !price.is_finite()) {
        return vec![ViolationKind::NonFinite];
    }
    let tol = if tolerance.is_finite() && tolerance > 0.0 {
        tolerance
    } else {
        0.0
    };
    let mut kinds = Vec::new();
    if prices.iter().any(|price| *price <= 0.0) {
        kinds.push(ViolationKind::NonPositive);
    }
    if bar.high < bar.open - tol {
        kinds.push(ViolationKind::HighBelowOpen);
    }
    if bar.high < bar.close - tol {
        kinds.push(ViolationKind::HighBelowClose);
    }
    if bar.low > bar.open + tol {
        kinds.push(ViolationKind::LowAboveOpen);
    }
    if bar.low > bar.close + tol {
        kinds.push(ViolationKind::LowAboveClose);
    }
    if bar.high < bar.low - tol {
        kinds.push(ViolationKind::HighBelowLow);
    }
    kinds
}

/// Checks a whole series with exact comparisons and aggregates the counts.
pub fn check_series(bars: &[OhlcBar]) -> SanityReport {
    check_series_with_tolerance(bars, 0.0)
}

/// Checks a whole series with an absolute-price `tolerance` (see
/// [`check_bar_with_tolerance`]) and aggregates the counts.
pub fn check_series_with_tolerance(bars: &[OhlcBar], tolerance: f64) -> SanityReport {
    let mut report = SanityReport {
        total_bars: bars.len(),
        ..SanityReport::default()
    };
    for (index, bar) in bars.iter().enumerate() {
        let kinds = check_bar_with_tolerance(bar, tolerance);
        report.record(index, &kinds);
    }
    report
}

/// Returns every violation in the series with its bar index, in series
/// order, for callers that want to log or quarantine the offending rows.
pub fn collect_violations(bars: &[OhlcBar]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for (index, bar) in bars.iter().enumerate() {
        for kind in check_bar(bar) {
            violations.push(Violation { index, kind });
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean_bar() -> OhlcBar {
        OhlcBar::new(100.0, 110.0, 95.0, 105.0)
    }

    #[test]
    fn clean_series_reports_no_violations() {
        let bars = [clean_bar(), OhlcBar::new(105.0, 105.0, 105.0, 105.0)];
        let report = check_series(&bars);
        assert!(report.is_clean());
        assert_eq!(report.total_bars, 2);
        assert_eq!(report.bars_with_violations, 0);
        assert_eq!(report.first_violation_index, None);
        assert!(report.violation_rate().abs() < f64::EPSILON);
        assert!(collect_violations(&bars).is_empty());
    }

    #[test]
    fn high_below_close_is_counted() {
        let bar = OhlcBar::new(100.0, 102.0, 95.0, 105.0);
        assert_eq!(check_bar(&bar), vec![ViolationKind::HighBelowClose]);
        let report = check_series(&[clean_bar(), bar]);
        assert_eq!(report.high_below_close, 1);
        assert_eq!(report.total_violations, 1);
        assert_eq!(report.bars_with_violations, 1);
        assert_eq!(report.first_violation_index, Some(1));
    }

    #[test]
    fn low_above_open_and_close_counts_both() {
        let bar = OhlcBar::new(100.0, 110.0, 104.0, 102.0);
        assert_eq!(
            check_bar(&bar),
            vec![ViolationKind::LowAboveOpen, ViolationKind::LowAboveClose],
        );
    }

    #[test]
    fn inverted_high_low_counts_all_ordering_violations() {
        // high < low with open/close between them breaks every ordering rule.
        let bar = OhlcBar::new(100.0, 90.0, 110.0, 100.0);
        let report = check_series(&[bar]);
        assert_eq!(report.high_below_open, 1);
        assert_eq!(report.high_below_close, 1);
        assert_eq!(report.low_above_open, 1);
        assert_eq!(report.low_above_close, 1);
        assert_eq!(report.high_below_low, 1);
        assert_eq!(report.total_violations, 5);
        assert_eq!(report.bars_with_violations, 1);
    }

    #[test]
    fn non_finite_bar_counts_once_and_skips_ordering() {
        let bar = OhlcBar::new(f64::NAN, 1.0, 2.0, f64::INFINITY);
        assert_eq!(check_bar(&bar), vec![ViolationKind::NonFinite]);
        let report = check_series(&[bar]);
        assert_eq!(report.non_finite, 1);
        assert_eq!(report.high_below_low, 0);
        assert_eq!(report.total_violations, 1);
    }

    #[test]
    fn non_positive_prices_are_flagged_but_ordering_still_checked() {
        let zero = OhlcBar::new(0.0, 0.0, 0.0, 0.0);
        assert_eq!(check_bar(&zero), vec![ViolationKind::NonPositive]);
        let negative = OhlcBar::new(-5.0, -10.0, -20.0, -1.0);
        assert_eq!(
            check_bar(&negative),
            vec![
                ViolationKind::NonPositive,
                ViolationKind::HighBelowOpen,
                ViolationKind::HighBelowClose,
            ],
        );
    }

    #[test]
    fn empty_series_is_clean_with_zero_rate() {
        let report = check_series(&[]);
        assert!(report.is_clean());
        assert_eq!(report.total_bars, 0);
        assert!(report.violation_rate().abs() < f64::EPSILON);
    }

    #[test]
    fn tolerance_excuses_small_ordering_errors_only() {
        let bar = OhlcBar::new(100.0, 99.999, 95.0, 99.0);
        assert_eq!(check_bar(&bar), vec![ViolationKind::HighBelowOpen]);
        assert!(check_bar_with_tolerance(&bar, 0.01).is_empty());
        // A bogus tolerance falls back to exact comparison.
        assert_eq!(
            check_bar_with_tolerance(&bar, f64::NAN),
            vec![ViolationKind::HighBelowOpen],
        );
        // Tolerance never excuses a non-positive price.
        let zero = OhlcBar::new(0.0, 1.0, 0.0, 1.0);
        assert_eq!(
            check_bar_with_tolerance(&zero, 10.0),
            vec![ViolationKind::NonPositive],
        );
    }

    #[test]
    fn collect_violations_carries_bar_indices_in_order() {
        let bars = [
            clean_bar(),
            OhlcBar::new(100.0, 99.0, 95.0, 98.0),
            clean_bar(),
            OhlcBar::new(100.0, 110.0, 101.0, 105.0),
        ];
        assert_eq!(
            collect_violations(&bars),
            vec![
                Violation {
                    index: 1,
                    kind: ViolationKind::HighBelowOpen,
                },
                Violation {
                    index: 3,
                    kind: ViolationKind::LowAboveOpen,
                },
            ],
        );
        let report = check_series(&bars);
        assert!((report.violation_rate() - 0.5).abs() < f64::EPSILON);
    }
}
