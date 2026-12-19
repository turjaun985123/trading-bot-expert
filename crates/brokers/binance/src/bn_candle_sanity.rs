//! Candle OHLC sanity validation for 15-minute BTCUSDT testnet klines.
//!
//! Pure logic only: no network, no file I/O, no credentials. The checks
//! here are the last line of defence before a candle reaches the store,
//! the backtest replay, or the MA-crossover strategy: prices must be
//! finite and positive, volume must be finite and non-negative, the
//! high/low must bracket the open/close, and open times must align to
//! the 15-minute grid (`900_000` ms since the Unix epoch).
//!
//! Validation never panics. Malformed input is reported as a list of
//! [`SanityIssue`] values inside a [`SanityReport`], so callers can log,
//! count, or reject bad rows without unwinding.

use std::fmt;

/// Milliseconds in one 15-minute candle.
pub const INTERVAL_15M_MS: i64 = 900_000;

/// Default absolute tolerance for float comparisons of prices.
pub const DEFAULT_PRICE_EPSILON: f64 = 1e-9;

/// One OHLCV candle, as decoded from a Binance kline row.
///
/// Times are milliseconds since the Unix epoch (UTC), matching the
/// exchange wire format. `close_time_ms` is optional because some
/// internal producers only carry the open time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Candle open time, milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Opening price.
    pub open: f64,
    /// Highest traded price inside the interval.
    pub high: f64,
    /// Lowest traded price inside the interval.
    pub low: f64,
    /// Closing price.
    pub close: f64,
    /// Traded base-asset volume; must be finite and non-negative.
    pub volume: f64,
    /// Candle close time when known (exchange sends `open + 899_999`).
    pub close_time_ms: Option<i64>,
}

impl Candle {
    /// Builds a candle without a close time.
    pub fn new(open_time_ms: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Self {
        Self {
            open_time_ms,
            open,
            high,
            low,
            close,
            volume,
            close_time_ms: None,
        }
    }

    /// Returns a copy with the close time set.
    pub fn with_close_time_ms(mut self, close_time_ms: i64) -> Self {
        self.close_time_ms = Some(close_time_ms);
        self
    }

    /// High minus low, or `None` when either bound is not finite.
    pub fn range(&self) -> Option<f64> {
        if self.high.is_finite() && self.low.is_finite() {
            Some(self.high - self.low)
        } else {
            None
        }
    }

    /// Absolute close-minus-open body size, or `None` when not finite.
    pub fn body(&self) -> Option<f64> {
        if self.open.is_finite() && self.close.is_finite() {
            Some((self.close - self.open).abs())
        } else {
            None
        }
    }

    /// True when close is above open by more than `epsilon`.
    pub fn is_bullish(&self, epsilon: f64) -> bool {
        self.open.is_finite() && self.close.is_finite() && self.close > self.open + epsilon.abs()
    }

    /// True when close is below open by more than `epsilon`.
    pub fn is_bearish(&self, epsilon: f64) -> bool {
        self.open.is_finite() && self.close.is_finite() && self.close + epsilon.abs() < self.open
    }

    /// Expected close time for a 15-minute candle (`open + 899_999`),
    /// or `None` on overflow.
    pub fn expected_close_time_ms(&self) -> Option<i64> {
        expected_close_time_ms(self.open_time_ms, INTERVAL_15M_MS)
    }
}

/// Which price field an issue refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PriceField {
    /// The open price.
    Open,
    /// The high price.
    High,
    /// The low price.
    Low,
    /// The close price.
    Close,
}

impl PriceField {
    /// Stable lowercase name, suitable for logs.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::High => "high",
            Self::Low => "low",
            Self::Close => "close",
        }
    }
}

impl fmt::Display for PriceField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One concrete sanity problem found in a candle or a candle series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SanityIssue {
    /// A price field is NaN or infinite.
    NonFinitePrice {
        /// The offending field.
        field: PriceField,
    },
    /// A price field is zero or negative.
    NonPositivePrice {
        /// The offending field.
        field: PriceField,
        /// The offending value.
        value: f64,
    },
    /// Volume is NaN or infinite.
    NonFiniteVolume,
    /// Volume is negative (or zero when zero volume is disallowed).
    NegativeVolume {
        /// The offending value.
        value: f64,
    },
    /// High is below low.
    HighBelowLow {
        /// The high value.
        high: f64,
        /// The low value.
        low: f64,
    },
    /// High does not cover the higher of open/close.
    HighBelowBody {
        /// The high value.
        high: f64,
        /// `max(open, close)`.
        body_top: f64,
    },
    /// Low does not cover the lower of open/close.
    LowAboveBody {
        /// The low value.
        low: f64,
        /// `min(open, close)`.
        body_bottom: f64,
    },
    /// Open time is negative.
    NegativeOpenTime {
        /// The offending open time.
        open_time_ms: i64,
    },
    /// Open time is not on the interval grid.
    MisalignedOpenTime {
        /// The offending open time.
        open_time_ms: i64,
        /// Milliseconds past the previous grid boundary.
        offset_ms: i64,
        /// The interval the grid is built from.
        interval_ms: i64,
    },
    /// Close time precedes the open time.
    CloseBeforeOpen {
        /// The open time.
        open_time_ms: i64,
        /// The close time.
        close_time_ms: i64,
    },
    /// Close time reaches into (or past) the next interval.
    CloseBeyondInterval {
        /// The open time.
        open_time_ms: i64,
        /// The close time.
        close_time_ms: i64,
        /// The interval length.
        interval_ms: i64,
    },
    /// A candle in a series is not strictly after its predecessor.
    OutOfOrder {
        /// Index of the offending candle in the series.
        index: usize,
        /// Previous candle open time.
        previous_open_time_ms: i64,
        /// Offending candle open time.
        open_time_ms: i64,
    },
    /// A candle in a series repeats its predecessor's open time.
    DuplicateOpenTime {
        /// Index of the duplicate candle in the series.
        index: usize,
        /// The duplicated open time.
        open_time_ms: i64,
    },
    /// One or more whole intervals are missing between two candles.
    Gap {
        /// Index of the candle after the gap.
        index: usize,
        /// Previous candle open time.
        previous_open_time_ms: i64,
        /// Open time of the candle after the gap.
        open_time_ms: i64,
        /// Number of missing intervals between them.
        missing_intervals: i64,
    },
    /// The configured interval itself is not positive.
    InvalidInterval {
        /// The offending interval.
        interval_ms: i64,
    },
}

impl SanityIssue {
    /// Short stable tag for metrics and log filtering.
    pub fn tag(&self) -> &'static str {
        match self {
            Self::NonFinitePrice { .. } => "non_finite_price",
            Self::NonPositivePrice { .. } => "non_positive_price",
            Self::NonFiniteVolume => "non_finite_volume",
            Self::NegativeVolume { .. } => "negative_volume",
            Self::HighBelowLow { .. } => "high_below_low",
            Self::HighBelowBody { .. } => "high_below_body",
            Self::LowAboveBody { .. } => "low_above_body",
            Self::NegativeOpenTime { .. } => "negative_open_time",
            Self::MisalignedOpenTime { .. } => "misaligned_open_time",
            Self::CloseBeforeOpen { .. } => "close_before_open",
            Self::CloseBeyondInterval { .. } => "close_beyond_interval",
            Self::OutOfOrder { .. } => "out_of_order",
            Self::DuplicateOpenTime { .. } => "duplicate_open_time",
            Self::Gap { .. } => "gap",
            Self::InvalidInterval { .. } => "invalid_interval",
        }
    }
}

impl fmt::Display for SanityIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinitePrice { field } => write!(f, "{field} price is not finite"),
            Self::NonPositivePrice { field, value } => {
                write!(f, "{field} price {value} is not positive")
            }
            Self::NonFiniteVolume => write!(f, "volume is not finite"),
            Self::NegativeVolume { value } => write!(f, "volume {value} is negative"),
            Self::HighBelowLow { high, low } => write!(f, "high {high} is below low {low}"),
            Self::HighBelowBody { high, body_top } => {
                write!(f, "high {high} is below body top {body_top}")
            }
            Self::LowAboveBody { low, body_bottom } => {
                write!(f, "low {low} is above body bottom {body_bottom}")
            }
            Self::NegativeOpenTime { open_time_ms } => {
                write!(f, "open time {open_time_ms} is negative")
            }
            Self::MisalignedOpenTime {
                open_time_ms,
                offset_ms,
                interval_ms,
            } => write!(
                f,
                "open time {open_time_ms} is {offset_ms} ms off the {interval_ms} ms grid"
            ),
            Self::CloseBeforeOpen {
                open_time_ms,
                close_time_ms,
            } => write!(f, "close time {close_time_ms} precedes open {open_time_ms}"),
            Self::CloseBeyondInterval {
                open_time_ms,
                close_time_ms,
                interval_ms,
            } => write!(
                f,
                "close time {close_time_ms} leaves the {interval_ms} ms interval at {open_time_ms}"
            ),
            Self::OutOfOrder {
                index,
                previous_open_time_ms,
                open_time_ms,
            } => write!(
                f,
                "candle {index} at {open_time_ms} is not after {previous_open_time_ms}"
            ),
            Self::DuplicateOpenTime {
                index,
                open_time_ms,
            } => write!(f, "candle {index} duplicates open time {open_time_ms}"),
            Self::Gap {
                index,
                previous_open_time_ms,
                open_time_ms,
                missing_intervals,
            } => write!(
                f,
                "gap of {missing_intervals} interval(s) before candle {index}: \
                 {previous_open_time_ms} -> {open_time_ms}"
            ),
            Self::InvalidInterval { interval_ms } => {
                write!(f, "interval {interval_ms} ms is not positive")
            }
        }
    }
}

/// The outcome of validating one candle or a whole series.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SanityReport {
    /// Every issue found, in check order. Empty means valid.
    pub issues: Vec<SanityIssue>,
}

impl SanityReport {
    /// An empty (valid) report.
    pub fn new() -> Self {
        Self { issues: Vec::new() }
    }

    /// True when no issue was found.
    pub fn is_valid(&self) -> bool {
        self.issues.is_empty()
    }

    /// Number of issues found.
    pub fn len(&self) -> usize {
        self.issues.len()
    }

    /// True when the report holds no issue.
    pub fn is_empty(&self) -> bool {
        self.issues.is_empty()
    }

    /// Records one issue.
    pub fn push(&mut self, issue: SanityIssue) {
        self.issues.push(issue);
    }

    /// Folds another report's issues into this one.
    pub fn merge(&mut self, other: SanityReport) {
        self.issues.extend(other.issues);
    }

    /// True when any issue carries the given [`SanityIssue::tag`].
    pub fn has_tag(&self, tag: &str) -> bool {
        self.issues.iter().any(|issue| issue.tag() == tag)
    }

    /// Counts issues carrying the given [`SanityIssue::tag`].
    pub fn count_tag(&self, tag: &str) -> usize {
        self.issues
            .iter()
            .filter(|issue| issue.tag() == tag)
            .count()
    }
}

/// Knobs for candle validation. Defaults target the 15m BTCUSDT feed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SanityConfig {
    /// Interval length in milliseconds; must be positive.
    pub interval_ms: i64,
    /// Require open times to sit exactly on the interval grid.
    pub require_alignment: bool,
    /// Accept exactly-zero volume (quiet testnet intervals do occur).
    pub allow_zero_volume: bool,
    /// Absolute tolerance when comparing prices against each other.
    pub price_epsilon: f64,
    /// In series checks, report missing intervals as gaps.
    pub report_gaps: bool,
}

impl Default for SanityConfig {
    fn default() -> Self {
        Self {
            interval_ms: INTERVAL_15M_MS,
            require_alignment: true,
            allow_zero_volume: true,
            price_epsilon: DEFAULT_PRICE_EPSILON,
            report_gaps: true,
        }
    }
}

impl SanityConfig {
    /// The default 15-minute configuration.
    pub fn fifteen_minutes() -> Self {
        Self::default()
    }

    /// Returns a copy with alignment checking switched on or off.
    pub fn with_alignment(mut self, require_alignment: bool) -> Self {
        self.require_alignment = require_alignment;
        self
    }

    /// Returns a copy with gap reporting switched on or off.
    pub fn with_gap_reporting(mut self, report_gaps: bool) -> Self {
        self.report_gaps = report_gaps;
        self
    }

    /// Effective non-negative epsilon (NaN collapses to the default).
    pub fn epsilon(&self) -> f64 {
        if self.price_epsilon.is_finite() {
            self.price_epsilon.abs()
        } else {
            DEFAULT_PRICE_EPSILON
        }
    }
}

/// True when `open_time_ms` sits exactly on the `interval_ms` grid.
///
/// A non-positive interval never aligns. Negative times use Euclidean
/// remainder, so the answer stays consistent either side of the epoch.
pub fn is_aligned(open_time_ms: i64, interval_ms: i64) -> bool {
    interval_ms > 0 && open_time_ms.rem_euclid(interval_ms) == 0
}

/// True when `open_time_ms` sits exactly on the 15-minute grid.
pub fn is_aligned_15m(open_time_ms: i64) -> bool {
    is_aligned(open_time_ms, INTERVAL_15M_MS)
}

/// Milliseconds past the previous grid boundary, or `None` when the
/// interval is not positive.
pub fn alignment_offset_ms(open_time_ms: i64, interval_ms: i64) -> Option<i64> {
    if interval_ms > 0 {
        Some(open_time_ms.rem_euclid(interval_ms))
    } else {
        None
    }
}

/// Greatest grid-aligned time at or before `open_time_ms`, or `None`
/// when the interval is not positive or the result underflows.
pub fn align_down(open_time_ms: i64, interval_ms: i64) -> Option<i64> {
    let offset = alignment_offset_ms(open_time_ms, interval_ms)?;
    open_time_ms.checked_sub(offset)
}

/// Greatest 15-minute boundary at or before `open_time_ms`.
pub fn align_down_15m(open_time_ms: i64) -> Option<i64> {
    align_down(open_time_ms, INTERVAL_15M_MS)
}

/// Smallest grid-aligned time at or after `open_time_ms`, or `None`
/// when the interval is not positive or the result overflows.
pub fn align_up(open_time_ms: i64, interval_ms: i64) -> Option<i64> {
    let offset = alignment_offset_ms(open_time_ms, interval_ms)?;
    if offset == 0 {
        Some(open_time_ms)
    } else {
        open_time_ms.checked_add(interval_ms - offset)
    }
}

/// Open time of the interval after the one starting at `open_time_ms`.
pub fn next_open_time_ms(open_time_ms: i64, interval_ms: i64) -> Option<i64> {
    if interval_ms > 0 {
        open_time_ms.checked_add(interval_ms)
    } else {
        None
    }
}

/// Exchange-style close time: `open + interval - 1`, checked.
pub fn expected_close_time_ms(open_time_ms: i64, interval_ms: i64) -> Option<i64> {
    if interval_ms > 0 {
        open_time_ms.checked_add(interval_ms - 1)
    } else {
        None
    }
}

/// Whole intervals strictly between two open times.
///
/// Returns `Some(0)` for adjacent candles, `Some(n)` when `n` candles
/// are missing, and `None` when the interval is invalid, the times are
/// not increasing, or the spacing is not a whole number of intervals.
pub fn missing_intervals_between(
    previous_open_time_ms: i64,
    open_time_ms: i64,
    interval_ms: i64,
) -> Option<i64> {
    if interval_ms <= 0 {
        return None;
    }
    let delta = open_time_ms.checked_sub(previous_open_time_ms)?;
    if delta <= 0 || delta % interval_ms != 0 {
        return None;
    }
    Some(delta / interval_ms - 1)
}

fn check_price(report: &mut SanityReport, field: PriceField, value: f64) {
    if !value.is_finite() {
        report.push(SanityIssue::NonFinitePrice { field });
    } else if value <= 0.0 {
        report.push(SanityIssue::NonPositivePrice { field, value });
    }
}

/// Validates one candle against `config`, collecting every issue.
///
/// Checks, in order: interval sanity, finite/positive prices, finite
/// non-negative volume, high/low bracketing the body, non-negative and
/// (when required) grid-aligned open time, and a close time that stays
/// inside the interval when one is present.
pub fn validate_candle(candle: &Candle, config: &SanityConfig) -> SanityReport {
    let mut report = SanityReport::new();
    if config.interval_ms <= 0 {
        report.push(SanityIssue::InvalidInterval {
            interval_ms: config.interval_ms,
        });
    }

    check_price(&mut report, PriceField::Open, candle.open);
    check_price(&mut report, PriceField::High, candle.high);
    check_price(&mut report, PriceField::Low, candle.low);
    check_price(&mut report, PriceField::Close, candle.close);

    if !candle.volume.is_finite() {
        report.push(SanityIssue::NonFiniteVolume);
    } else if candle.volume < 0.0 || (!config.allow_zero_volume && candle.volume <= 0.0) {
        report.push(SanityIssue::NegativeVolume {
            value: candle.volume,
        });
    }

    let eps = config.epsilon();
    let prices_finite = candle.open.is_finite()
        && candle.high.is_finite()
        && candle.low.is_finite()
        && candle.close.is_finite();
    if prices_finite {
        if candle.high + eps < candle.low {
            report.push(SanityIssue::HighBelowLow {
                high: candle.high,
                low: candle.low,
            });
        }
        let body_top = candle.open.max(candle.close);
        if candle.high + eps < body_top {
            report.push(SanityIssue::HighBelowBody {
                high: candle.high,
                body_top,
            });
        }
        let body_bottom = candle.open.min(candle.close);
        if candle.low > body_bottom + eps {
            report.push(SanityIssue::LowAboveBody {
                low: candle.low,
                body_bottom,
            });
        }
    }

    if candle.open_time_ms < 0 {
        report.push(SanityIssue::NegativeOpenTime {
            open_time_ms: candle.open_time_ms,
        });
    }
    let offset = if config.require_alignment {
        alignment_offset_ms(candle.open_time_ms, config.interval_ms)
    } else {
        None
    };
    if let Some(offset_ms) = offset.filter(|value| *value != 0) {
        report.push(SanityIssue::MisalignedOpenTime {
            open_time_ms: candle.open_time_ms,
            offset_ms,
            interval_ms: config.interval_ms,
        });
    }

    if let Some(close_time_ms) = candle.close_time_ms {
        if close_time_ms < candle.open_time_ms {
            report.push(SanityIssue::CloseBeforeOpen {
                open_time_ms: candle.open_time_ms,
                close_time_ms,
            });
        } else if config.interval_ms > 0 {
            let beyond = match candle.open_time_ms.checked_add(config.interval_ms) {
                Some(next_open) => close_time_ms >= next_open,
                None => false,
            };
            if beyond {
                report.push(SanityIssue::CloseBeyondInterval {
                    open_time_ms: candle.open_time_ms,
                    close_time_ms,
                    interval_ms: config.interval_ms,
                });
            }
        }
    }

    report
}

/// Validates one candle with the default 15-minute configuration.
pub fn validate_candle_15m(candle: &Candle) -> SanityReport {
    validate_candle(candle, &SanityConfig::fifteen_minutes())
}

/// True when the candle passes every default 15-minute check.
pub fn is_sane_15m(candle: &Candle) -> bool {
    validate_candle_15m(candle).is_valid()
}

/// Validates a whole series: every candle individually, plus ordering,
/// duplicates, and (when enabled) missing-interval gaps.
///
/// An empty or single-candle series can only fail its per-candle
/// checks; ordering checks need at least two candles.
pub fn validate_series(candles: &[Candle], config: &SanityConfig) -> SanityReport {
    let mut report = SanityReport::new();
    for candle in candles {
        report.merge(validate_candle(candle, config));
    }

    for index in 1..candles.len() {
        let previous = candles[index - 1].open_time_ms;
        let current = candles[index].open_time_ms;
        if current == previous {
            report.push(SanityIssue::DuplicateOpenTime {
                index,
                open_time_ms: current,
            });
        } else if current < previous {
            report.push(SanityIssue::OutOfOrder {
                index,
                previous_open_time_ms: previous,
                open_time_ms: current,
            });
        } else if config.report_gaps {
            let missing = missing_intervals_between(previous, current, config.interval_ms)
                .filter(|value| *value > 0);
            if let Some(missing_intervals) = missing {
                report.push(SanityIssue::Gap {
                    index,
                    previous_open_time_ms: previous,
                    open_time_ms: current,
                    missing_intervals,
                });
            }
        }
    }

    report
}

/// Validates a series with the default 15-minute configuration.
pub fn validate_series_15m(candles: &[Candle]) -> SanityReport {
    validate_series(candles, &SanityConfig::fifteen_minutes())
}

/// Counts of valid and invalid candles in a slice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeriesSummary {
    /// Total candles examined.
    pub total: usize,
    /// Candles passing every per-candle check.
    pub valid: usize,
    /// Candles failing at least one per-candle check.
    pub invalid: usize,
    /// Total issues across all candles.
    pub issue_count: usize,
}

impl SeriesSummary {
    /// True when every examined candle was valid.
    pub fn all_valid(&self) -> bool {
        self.invalid == 0
    }
}

/// Summarises per-candle validity over a slice (ordering not checked).
pub fn summarize_series(candles: &[Candle], config: &SanityConfig) -> SeriesSummary {
    let mut summary = SeriesSummary {
        total: candles.len(),
        ..SeriesSummary::default()
    };
    for candle in candles {
        let report = validate_candle(candle, config);
        summary.issue_count = summary.issue_count.saturating_add(report.len());
        if report.is_valid() {
            summary.valid = summary.valid.saturating_add(1);
        } else {
            summary.invalid = summary.invalid.saturating_add(1);
        }
    }
    summary
}

/// Keeps only the candles that pass every per-candle check.
pub fn retain_sane(candles: &[Candle], config: &SanityConfig) -> Vec<Candle> {
    candles
        .iter()
        .copied()
        .filter(|candle| validate_candle(candle, config).is_valid())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good(open_time_ms: i64) -> Candle {
        Candle::new(open_time_ms, 100.0, 110.0, 95.0, 105.0, 12.5)
            .with_close_time_ms(open_time_ms + INTERVAL_15M_MS - 1)
    }

    #[test]
    fn aligned_good_candle_is_valid() {
        let candle = good(1_700_000_100_000);
        assert!(is_aligned_15m(candle.open_time_ms));
        let report = validate_candle_15m(&candle);
        assert!(report.is_valid(), "issues: {:?}", report.issues);
        assert!(is_sane_15m(&candle));
        assert_eq!(candle.expected_close_time_ms(), candle.close_time_ms);
    }

    #[test]
    fn misaligned_open_time_is_reported_with_offset() {
        let candle = good(INTERVAL_15M_MS + 60_000);
        let report = validate_candle_15m(&candle);
        assert!(!report.is_valid());
        assert_eq!(report.count_tag("misaligned_open_time"), 1);
        assert_eq!(
            alignment_offset_ms(candle.open_time_ms, INTERVAL_15M_MS),
            Some(60_000)
        );
        assert_eq!(align_down_15m(candle.open_time_ms), Some(INTERVAL_15M_MS));
        assert_eq!(
            align_up(candle.open_time_ms, INTERVAL_15M_MS),
            Some(2 * INTERVAL_15M_MS)
        );
        let relaxed = SanityConfig::fifteen_minutes().with_alignment(false);
        assert!(validate_candle(&candle, &relaxed).is_valid());
    }

    #[test]
    fn non_positive_and_non_finite_prices_are_reported() {
        let candle = Candle::new(0, 0.0, f64::NAN, -1.0, f64::INFINITY, 1.0);
        let report = validate_candle_15m(&candle);
        assert_eq!(report.count_tag("non_positive_price"), 2);
        assert_eq!(report.count_tag("non_finite_price"), 2);
        assert!(!report.has_tag("high_below_low"));
    }

    #[test]
    fn volume_must_be_finite_and_non_negative() {
        let negative = Candle::new(0, 100.0, 110.0, 95.0, 105.0, -0.5);
        assert!(validate_candle_15m(&negative).has_tag("negative_volume"));

        let nan_volume = Candle::new(0, 100.0, 110.0, 95.0, 105.0, f64::NAN);
        assert!(validate_candle_15m(&nan_volume).has_tag("non_finite_volume"));

        let zero = Candle::new(0, 100.0, 110.0, 95.0, 105.0, 0.0);
        assert!(validate_candle_15m(&zero).is_valid());
        let strict = SanityConfig {
            allow_zero_volume: false,
            ..SanityConfig::fifteen_minutes()
        };
        assert!(validate_candle(&zero, &strict).has_tag("negative_volume"));
    }

    #[test]
    fn high_and_low_must_bracket_the_body() {
        let candle = Candle::new(0, 100.0, 104.0, 99.0, 105.0, 1.0);
        let report = validate_candle_15m(&candle);
        assert!(report.has_tag("high_below_body"));
        assert!(!report.has_tag("low_above_body"));

        let inverted = Candle::new(0, 100.0, 90.0, 110.0, 105.0, 1.0);
        let report = validate_candle_15m(&inverted);
        assert!(report.has_tag("high_below_low"));
        assert!(report.has_tag("high_below_body"));
        assert!(report.has_tag("low_above_body"));

        let flat = Candle::new(0, 100.0, 100.0, 100.0, 100.0, 0.0);
        assert!(validate_candle_15m(&flat).is_valid());
    }

    #[test]
    fn close_time_must_stay_inside_the_interval() {
        let early = good(0).with_close_time_ms(-1);
        assert!(validate_candle_15m(&early).has_tag("close_before_open"));

        let late = good(0).with_close_time_ms(INTERVAL_15M_MS);
        assert!(validate_candle_15m(&late).has_tag("close_beyond_interval"));

        let last_ms = good(0).with_close_time_ms(INTERVAL_15M_MS - 1);
        assert!(validate_candle_15m(&last_ms).is_valid());
    }

    #[test]
    fn series_detects_duplicates_disorder_and_gaps() {
        let series = vec![
            good(0),
            good(INTERVAL_15M_MS),
            good(INTERVAL_15M_MS),
            good(0),
            good(5 * INTERVAL_15M_MS),
        ];
        let report = validate_series_15m(&series);
        assert_eq!(report.count_tag("duplicate_open_time"), 1);
        assert_eq!(report.count_tag("out_of_order"), 1);
        assert_eq!(report.count_tag("gap"), 1);
        assert_eq!(
            missing_intervals_between(0, 3 * INTERVAL_15M_MS, INTERVAL_15M_MS),
            Some(2)
        );
        assert_eq!(
            missing_intervals_between(0, INTERVAL_15M_MS, INTERVAL_15M_MS),
            Some(0)
        );
        assert_eq!(missing_intervals_between(0, 1, INTERVAL_15M_MS), None);
    }

    #[test]
    fn empty_and_single_series_do_not_panic() {
        assert!(validate_series_15m(&[]).is_valid());
        assert!(validate_series_15m(&[good(0)]).is_valid());
        let summary = summarize_series(&[], &SanityConfig::fifteen_minutes());
        assert_eq!(summary.total, 0);
        assert!(summary.all_valid());
    }

    #[test]
    fn summary_and_retain_split_valid_from_invalid() {
        let bad = Candle::new(INTERVAL_15M_MS, -5.0, 110.0, 95.0, 105.0, 1.0);
        let series = vec![good(0), bad, good(2 * INTERVAL_15M_MS)];
        let config = SanityConfig::fifteen_minutes();
        let summary = summarize_series(&series, &config);
        assert_eq!(summary.total, 3);
        assert_eq!(summary.valid, 2);
        assert_eq!(summary.invalid, 1);
        assert!(summary.issue_count >= 1);
        assert_eq!(retain_sane(&series, &config).len(), 2);
    }

    #[test]
    fn alignment_helpers_handle_edges_without_panicking() {
        assert!(is_aligned_15m(0));
        assert!(is_aligned_15m(-INTERVAL_15M_MS));
        assert!(!is_aligned(0, 0));
        assert_eq!(align_down(123, -5), None);
        assert_eq!(next_open_time_ms(i64::MAX, INTERVAL_15M_MS), None);
        assert_eq!(expected_close_time_ms(0, 0), None);
        let candle = good(0);
        assert!((candle.range().unwrap_or_default() - 15.0).abs() < 1e-9);
        assert!((candle.body().unwrap_or_default() - 5.0).abs() < 1e-9);
        assert!(candle.is_bullish(DEFAULT_PRICE_EPSILON));
        assert!(!candle.is_bearish(DEFAULT_PRICE_EPSILON));
    }

    #[test]
    fn invalid_interval_is_reported_not_panicked_on() {
        let config = SanityConfig {
            interval_ms: 0,
            ..SanityConfig::fifteen_minutes()
        };
        let report = validate_candle(&good(0), &config);
        assert!(report.has_tag("invalid_interval"));
        assert_eq!(report.len(), 1);
    }
}
