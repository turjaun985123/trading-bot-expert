//! Gap policy for candle series: mark missing bars, never fabricate.
//!
//! A backtest is only as honest as its input series. When a candle is
//! absent from the data, the correct response is to *mark* the hole
//! and report how complete the series is — never to invent a price
//! for it. Forward-filling, interpolating, or copying a neighbouring
//! close would silently fabricate market data and can manufacture
//! signals (for example a moving-average crossover) that never
//! happened. This module therefore has no fill or interpolation
//! function at all: a missing slot carries a timestamp and no price,
//! by construction of its type.
//!
//! Policy summary:
//! - Bars are expected on a fixed grid: `open_time_ms` must be an
//!   exact multiple of `interval_ms` (the default interval is
//!   900_000 ms, i.e. 15 minutes, matching the first strategy's
//!   timeframe). Off-grid bars fill no slot and are counted.
//! - The expected range runs from the earliest to the latest on-grid
//!   bar, inclusive. Every grid slot in that range without a usable
//!   bar is a missing bar, grouped into contiguous [`Gap`]s.
//! - A bar with a non-finite or non-positive close price is unusable:
//!   it fills no slot and is counted, distinctly from a missing bar.
//! - Duplicates fill one slot; the first usable price wins and later
//!   copies are counted, never silently substituted. Out-of-order
//!   input is counted but still analysed correctly.
//! - Completeness is `present / expected * 100` percent. An empty
//!   series reports 0 percent, not a vacuous 100, because there is
//!   nothing to backtest.
//! - A verdict compares completeness and the largest gap against a
//!   [`GapPolicyConfig`]. Callers that compute indicators should use
//!   [`contiguous_segments`] / [`has_contiguous_warmup`] so a window
//!   never silently spans a hole.
//!
//! This module is pure logic: no network, no file I/O, no API keys.
//! It makes no claim about future prices, accuracy, or profit.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Default bar interval in milliseconds: 15 minutes.
pub const DEFAULT_INTERVAL_MS: i64 = 900_000;

/// Default minimum completeness, in percent, for a usable series.
pub const DEFAULT_MIN_COMPLETENESS_PERCENT: f64 = 99.0;

/// Default largest tolerated run of consecutive missing bars.
///
/// Four missing 15-minute bars is one hour of absent data.
pub const DEFAULT_MAX_GAP_BARS_TOLERATED: usize = 4;

/// Default contiguous warmup bars required before a signal is read.
///
/// Matches the slow period (21) of the first MA-crossover strategy.
pub const DEFAULT_WARMUP_BARS: usize = 21;

/// Upper bound on slots materialised by the `mark_missing_*` functions.
///
/// Analysis functions handle larger ranges arithmetically; only the
/// per-slot marking output is capped, so a malformed range cannot
/// force an unbounded allocation.
pub const MAX_MARKED_BARS: usize = 5_000_000;

/// One observed candle, reduced to what gap analysis needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObservedBar {
    /// Bar open time in milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Bar close price. Must be finite and positive to be usable.
    pub close_price: f64,
}

impl ObservedBar {
    /// Creates an observed bar from an open time and a close price.
    pub fn new(open_time_ms: i64, close_price: f64) -> Self {
        Self {
            open_time_ms,
            close_price,
        }
    }

    /// Returns `true` when the close price is finite and positive.
    pub fn has_valid_price(&self) -> bool {
        self.close_price.is_finite() && self.close_price > 0.0
    }

    /// Returns `true` when the open time lies on the interval grid.
    pub fn is_on_grid(&self, interval_ms: i64) -> bool {
        is_on_grid(self.open_time_ms, interval_ms)
    }
}

/// A grid slot after marking: present with a price, or explicitly not.
///
/// The `Missing` and `InvalidPrice` variants carry no price field, so
/// there is no value a caller could mistake for a real close.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarkedBar {
    /// A usable bar was observed for this slot.
    Present {
        /// Slot open time in milliseconds since the Unix epoch.
        open_time_ms: i64,
        /// Observed close price, exactly as supplied.
        close_price: f64,
    },
    /// No bar was observed for this slot. No price exists.
    Missing {
        /// Slot open time in milliseconds since the Unix epoch.
        open_time_ms: i64,
    },
    /// A bar was observed but its close price was unusable.
    InvalidPrice {
        /// Slot open time in milliseconds since the Unix epoch.
        open_time_ms: i64,
    },
}

impl MarkedBar {
    /// Returns the slot open time, whatever its state.
    pub fn open_time_ms(&self) -> i64 {
        match *self {
            Self::Present { open_time_ms, .. }
            | Self::Missing { open_time_ms }
            | Self::InvalidPrice { open_time_ms } => open_time_ms,
        }
    }

    /// Returns `true` only for a usable observed bar.
    pub fn is_present(&self) -> bool {
        matches!(self, Self::Present { .. })
    }

    /// Returns `true` only when no bar was observed for the slot.
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing { .. })
    }

    /// Returns `true` when a bar was observed with an unusable price.
    pub fn is_invalid_price(&self) -> bool {
        matches!(self, Self::InvalidPrice { .. })
    }

    /// Returns the observed close, or `None` when there is none.
    ///
    /// `None` is the honest answer for a missing slot; this function
    /// never substitutes a neighbouring or invented price.
    pub fn close_price(&self) -> Option<f64> {
        if let Self::Present { close_price, .. } = *self {
            Some(close_price)
        } else {
            None
        }
    }
}

/// A grid slot marked from timestamps alone, without prices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkedTimestamp {
    /// A bar timestamp was observed for this slot.
    Present {
        /// Slot open time in milliseconds since the Unix epoch.
        open_time_ms: i64,
    },
    /// No bar timestamp was observed for this slot.
    Missing {
        /// Slot open time in milliseconds since the Unix epoch.
        open_time_ms: i64,
    },
}

impl MarkedTimestamp {
    /// Returns the slot open time, whatever its state.
    pub fn open_time_ms(&self) -> i64 {
        match *self {
            Self::Present { open_time_ms } | Self::Missing { open_time_ms } => open_time_ms,
        }
    }

    /// Returns `true` when a timestamp was observed for the slot.
    pub fn is_present(&self) -> bool {
        matches!(self, Self::Present { .. })
    }

    /// Returns `true` when no timestamp was observed for the slot.
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing { .. })
    }
}

/// A contiguous run of missing slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// Open time of the first missing slot.
    pub first_missing_ms: i64,
    /// Open time of the last missing slot.
    pub last_missing_ms: i64,
    /// Number of consecutive missing bars in the run.
    pub missing_count: usize,
}

impl Gap {
    /// Creates a gap from its first slot, last slot, and bar count.
    pub fn new(first_missing_ms: i64, last_missing_ms: i64, missing_count: usize) -> Self {
        Self {
            first_missing_ms,
            last_missing_ms,
            missing_count,
        }
    }

    /// Returns `true` when the gap is exactly one missing bar.
    pub fn is_single_bar(&self) -> bool {
        self.missing_count == 1
    }

    /// Returns the time span the missing bars would have covered.
    ///
    /// This is `missing_count * interval_ms`, saturating on overflow
    /// and returning 0 for a non-positive interval.
    pub fn duration_ms(&self, interval_ms: i64) -> i64 {
        if interval_ms <= 0 {
            return 0;
        }
        let count = i64::try_from(self.missing_count).unwrap_or(i64::MAX);
        count.saturating_mul(interval_ms)
    }

    /// Returns `true` when `open_time_ms` is a slot inside this gap.
    pub fn contains(&self, open_time_ms: i64, interval_ms: i64) -> bool {
        if interval_ms <= 0 {
            return false;
        }
        if open_time_ms < self.first_missing_ms || open_time_ms > self.last_missing_ms {
            return false;
        }
        let offset = i128::from(open_time_ms) - i128::from(self.first_missing_ms);
        offset.rem_euclid(i128::from(interval_ms)) == 0
    }
}

/// Thresholds a series must meet to be usable under the gap policy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GapPolicyConfig {
    /// Expected bar interval in milliseconds. Must be positive.
    pub interval_ms: i64,
    /// Minimum completeness percent, in `(0, 100]`.
    pub min_completeness_percent: f64,
    /// Largest tolerated run of consecutive missing bars.
    pub max_gap_bars_tolerated: usize,
    /// Contiguous present bars required at the end for warmup.
    pub require_contiguous_warmup_bars: usize,
}

impl Default for GapPolicyConfig {
    fn default() -> Self {
        Self {
            interval_ms: DEFAULT_INTERVAL_MS,
            min_completeness_percent: DEFAULT_MIN_COMPLETENESS_PERCENT,
            max_gap_bars_tolerated: DEFAULT_MAX_GAP_BARS_TOLERATED,
            require_contiguous_warmup_bars: DEFAULT_WARMUP_BARS,
        }
    }
}

impl GapPolicyConfig {
    /// Creates a config for `interval_ms` with default thresholds.
    pub fn new(interval_ms: i64) -> Self {
        Self {
            interval_ms,
            ..Self::default()
        }
    }

    /// Creates a config with every threshold given explicitly.
    pub fn with_limits(
        interval_ms: i64,
        min_completeness_percent: f64,
        max_gap_bars_tolerated: usize,
        require_contiguous_warmup_bars: usize,
    ) -> Self {
        Self {
            interval_ms,
            min_completeness_percent,
            max_gap_bars_tolerated,
            require_contiguous_warmup_bars,
        }
    }

    /// Creates a strict config: only a complete series is usable.
    pub fn strict(interval_ms: i64) -> Self {
        Self::with_limits(interval_ms, 100.0, 0, DEFAULT_WARMUP_BARS)
    }

    /// Creates a lenient config for exploratory analysis only.
    ///
    /// Results under a lenient policy must still disclose the gaps;
    /// leniency never licenses filling them.
    pub fn lenient(interval_ms: i64) -> Self {
        Self::with_limits(interval_ms, 95.0, 8, DEFAULT_WARMUP_BARS)
    }

    /// Checks the config, returning the first problem found.
    pub fn validate(&self) -> Result<(), GapError> {
        if self.interval_ms <= 0 {
            return Err(GapError::InvalidInterval {
                interval_ms: self.interval_ms,
            });
        }
        let threshold = self.min_completeness_percent;
        if !threshold.is_finite() || threshold <= 0.0 || threshold > 100.0 {
            return Err(GapError::InvalidCompletenessThreshold {
                min_completeness_percent: threshold,
            });
        }
        Ok(())
    }

    /// Returns `true` when [`GapPolicyConfig::validate`] succeeds.
    pub fn is_valid(&self) -> bool {
        self.validate().is_ok()
    }
}

/// Why a gap-policy operation could not be performed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GapError {
    /// The configured interval was zero or negative.
    InvalidInterval {
        /// The offending interval in milliseconds.
        interval_ms: i64,
    },
    /// The completeness threshold was outside `(0, 100]`.
    InvalidCompletenessThreshold {
        /// The offending threshold, in percent.
        min_completeness_percent: f64,
    },
    /// Marking would materialise more slots than the safety cap.
    RangeTooLarge {
        /// Number of slots the range would require.
        expected_bars: usize,
        /// The cap that was exceeded.
        max_marked_bars: usize,
    },
}

impl fmt::Display for GapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidInterval { interval_ms } => {
                write!(f, "invalid interval_ms {interval_ms}: must be positive")
            }
            Self::InvalidCompletenessThreshold {
                min_completeness_percent,
            } => write!(
                f,
                "invalid min completeness {min_completeness_percent}%: must be in (0, 100]"
            ),
            Self::RangeTooLarge {
                expected_bars,
                max_marked_bars,
            } => write!(
                f,
                "range needs {expected_bars} slots, over the marking cap {max_marked_bars}"
            ),
        }
    }
}

impl std::error::Error for GapError {}

/// Overall judgement of a series under a [`GapPolicyConfig`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapVerdict {
    /// Every expected slot has a usable bar.
    Complete,
    /// Gaps exist but stay within the configured thresholds.
    AcceptableWithGaps,
    /// Gaps exceed the configured thresholds; do not use the series.
    Rejected,
    /// No on-grid bars at all; there is nothing to judge or use.
    Empty,
}

impl GapVerdict {
    /// Returns `true` when the series may be used, gaps disclosed.
    pub fn allows_use(&self) -> bool {
        matches!(self, Self::Complete | Self::AcceptableWithGaps)
    }

    /// Returns a short stable label for logs and reports.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::AcceptableWithGaps => "acceptable-with-gaps",
            Self::Rejected => "rejected",
            Self::Empty => "empty",
        }
    }
}

/// One specific reason a series failed the gap policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapRejectionReason {
    /// The series contained no on-grid bars.
    EmptySeries,
    /// Completeness fell below the configured minimum.
    CompletenessBelowThreshold,
    /// A run of missing bars exceeded the tolerated length.
    GapTooLarge,
}

impl GapRejectionReason {
    /// Returns a short stable label for logs and reports.
    pub fn label(&self) -> &'static str {
        match self {
            Self::EmptySeries => "empty-series",
            Self::CompletenessBelowThreshold => "completeness-below-threshold",
            Self::GapTooLarge => "gap-too-large",
        }
    }
}

/// Data-quality counts gathered while collecting input bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GapInputStats {
    /// Occurrences whose open time had already been seen.
    pub duplicate_count: usize,
    /// Occurrences earlier than the previous occurrence.
    pub out_of_order_count: usize,
    /// Occurrences whose open time is not on the interval grid.
    pub off_grid_count: usize,
    /// Occurrences whose close price was non-finite or non-positive.
    pub invalid_price_count: usize,
}

/// Result of collecting timestamp-only input onto the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectedTimestamps {
    /// On-grid open times that were observed, deduplicated.
    pub present_times: BTreeSet<i64>,
    /// Earliest on-grid open time, if any.
    pub first_ms: Option<i64>,
    /// Latest on-grid open time, if any.
    pub last_ms: Option<i64>,
    /// Data-quality counts for the raw input.
    pub stats: GapInputStats,
}

/// Result of collecting priced bars onto the grid.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectedBars {
    /// Usable close price per on-grid slot; first usable price wins.
    pub valid_prices: BTreeMap<i64, f64>,
    /// On-grid slots seen only with an unusable close price.
    pub invalid_times: BTreeSet<i64>,
    /// Earliest on-grid open time, if any.
    pub first_ms: Option<i64>,
    /// Latest on-grid open time, if any.
    pub last_ms: Option<i64>,
    /// Data-quality counts for the raw input.
    pub stats: GapInputStats,
}

/// The outcome of analysing one series against the gap policy.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GapReport {
    /// Grid slots between the first and last on-grid bar, inclusive.
    pub expected_bars: usize,
    /// Slots with a usable observed bar.
    pub present_bars: usize,
    /// Slots without a usable observed bar. Never filled.
    pub missing_bars: usize,
    /// `present_bars / expected_bars * 100`; 0 for an empty series.
    pub completeness_percent: f64,
    /// Contiguous runs of missing slots, in time order.
    pub gaps: Vec<Gap>,
    /// Earliest on-grid open time, if any.
    pub first_ms: Option<i64>,
    /// Latest on-grid open time, if any.
    pub last_ms: Option<i64>,
    /// Data-quality counts for the raw input.
    pub stats: GapInputStats,
}

impl GapReport {
    /// Returns `true` when no on-grid bars were observed.
    pub fn is_empty(&self) -> bool {
        self.expected_bars == 0
    }

    /// Returns `true` when every expected slot has a usable bar.
    pub fn is_complete(&self) -> bool {
        self.expected_bars > 0 && self.missing_bars == 0
    }

    /// Returns `true` when at least one slot is missing.
    pub fn has_gaps(&self) -> bool {
        !self.gaps.is_empty()
    }

    /// Returns the number of distinct missing runs.
    pub fn gap_count(&self) -> usize {
        self.gaps.len()
    }

    /// Returns the longest run of consecutive missing bars.
    pub fn largest_gap_bars(&self) -> usize {
        self.gaps
            .iter()
            .map(|gap| gap.missing_count)
            .max()
            .unwrap_or(0)
    }

    /// Returns completeness as a fraction in `[0, 1]`.
    pub fn completeness_fraction(&self) -> f64 {
        (self.completeness_percent / 100.0).clamp(0.0, 1.0)
    }

    /// Returns the missing share in percent; 0 for an empty series.
    pub fn missing_percent(&self) -> f64 {
        if self.expected_bars == 0 {
            0.0
        } else {
            (100.0 - self.completeness_percent).clamp(0.0, 100.0)
        }
    }

    /// Lists every policy threshold this series fails.
    pub fn rejection_reasons(&self, config: &GapPolicyConfig) -> Vec<GapRejectionReason> {
        let mut reasons = Vec::new();
        if self.is_empty() {
            reasons.push(GapRejectionReason::EmptySeries);
            return reasons;
        }
        if self.completeness_percent < config.min_completeness_percent {
            reasons.push(GapRejectionReason::CompletenessBelowThreshold);
        }
        if self.largest_gap_bars() > config.max_gap_bars_tolerated {
            reasons.push(GapRejectionReason::GapTooLarge);
        }
        reasons
    }

    /// Judges the series against `config`.
    pub fn verdict(&self, config: &GapPolicyConfig) -> GapVerdict {
        if self.is_empty() {
            GapVerdict::Empty
        } else if self.is_complete() {
            GapVerdict::Complete
        } else if self.rejection_reasons(config).is_empty() {
            GapVerdict::AcceptableWithGaps
        } else {
            GapVerdict::Rejected
        }
    }

    /// Returns `true` when the verdict allows using the series.
    pub fn meets_policy(&self, config: &GapPolicyConfig) -> bool {
        self.verdict(config).allows_use()
    }

    /// Returns a one-line summary suitable for logs and reports.
    pub fn summary_line(&self) -> String {
        format!(
            "expected={} present={} missing={} completeness={:.2}% gaps={} \
             largest_gap={} duplicates={} out_of_order={} off_grid={} invalid_prices={}",
            self.expected_bars,
            self.present_bars,
            self.missing_bars,
            self.completeness_percent,
            self.gap_count(),
            self.largest_gap_bars(),
            self.stats.duplicate_count,
            self.stats.out_of_order_count,
            self.stats.off_grid_count,
            self.stats.invalid_price_count,
        )
    }
}

/// A run of consecutive present slots inside a marked series.
///
/// Indicator windows should be computed within one segment, never
/// across the gap that separates two segments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContiguousSegment {
    /// Index of the first slot in the marked slice.
    pub start_index: usize,
    /// Number of consecutive present bars in the segment.
    pub bar_count: usize,
    /// Open time of the first bar in the segment.
    pub first_open_time_ms: i64,
    /// Open time of the last bar in the segment.
    pub last_open_time_ms: i64,
}

impl ContiguousSegment {
    /// Creates a segment from its position, length, and time span.
    pub fn new(
        start_index: usize,
        bar_count: usize,
        first_open_time_ms: i64,
        last_open_time_ms: i64,
    ) -> Self {
        Self {
            start_index,
            bar_count,
            first_open_time_ms,
            last_open_time_ms,
        }
    }

    /// Returns the number of bars in the segment.
    pub fn len(&self) -> usize {
        self.bar_count
    }

    /// Returns `true` when the segment holds no bars.
    pub fn is_empty(&self) -> bool {
        self.bar_count == 0
    }

    /// Returns `true` when `index` lies inside the segment.
    pub fn contains_index(&self, index: usize) -> bool {
        index >= self.start_index && index < self.start_index.saturating_add(self.bar_count)
    }
}

/// Converts a count to `f64`, saturating absurd counts first.
pub fn count_to_f64(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

/// Converts an `i128` to `usize`, saturating outside the range.
pub fn saturating_usize_from_i128(value: i128) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// Returns `true` when `open_time_ms` is a multiple of `interval_ms`.
///
/// A non-positive interval has no grid, so nothing is on it. Negative
/// timestamps use Euclidean remainder, so grid alignment is uniform
/// on both sides of the epoch.
pub fn is_on_grid(open_time_ms: i64, interval_ms: i64) -> bool {
    interval_ms > 0 && open_time_ms.rem_euclid(interval_ms) == 0
}

/// Returns grid slots from `first_ms` to `last_ms`, inclusive.
///
/// Returns `None` for a non-positive interval or `last_ms < first_ms`.
/// The endpoints need not be on-grid; the count is the number of
/// whole intervals between them plus one.
pub fn expected_bar_count(first_ms: i64, last_ms: i64, interval_ms: i64) -> Option<usize> {
    if interval_ms <= 0 || last_ms < first_ms {
        return None;
    }
    let span = i128::from(last_ms) - i128::from(first_ms);
    let steps = span / i128::from(interval_ms);
    Some(saturating_usize_from_i128(steps + 1))
}

/// Returns completeness in percent, clamped to `[0, 100]`.
///
/// An expected count of zero yields 0 percent: an empty series is
/// not complete, it is absent. Present counts above the expected
/// count (which gap analysis never produces) clamp to 100.
pub fn completeness_percent(present_bars: usize, expected_bars: usize) -> f64 {
    if expected_bars == 0 {
        return 0.0;
    }
    let present = present_bars.min(expected_bars);
    (count_to_f64(present) * 100.0 / count_to_f64(expected_bars)).clamp(0.0, 100.0)
}

/// Collects raw timestamps onto the grid, counting quality problems.
///
/// Duplicates, out-of-order entries, and off-grid entries are counted
/// in the returned stats; only deduplicated on-grid times are kept.
pub fn collect_timestamps(timestamps: &[i64], interval_ms: i64) -> CollectedTimestamps {
    let mut seen = BTreeSet::new();
    let mut present_times = BTreeSet::new();
    let mut stats = GapInputStats::default();
    let mut previous: Option<i64> = None;
    for &open_time_ms in timestamps {
        if !seen.insert(open_time_ms) {
            stats.duplicate_count = stats.duplicate_count.saturating_add(1);
        }
        if previous.is_some_and(|prev| open_time_ms < prev) {
            stats.out_of_order_count = stats.out_of_order_count.saturating_add(1);
        }
        previous = Some(open_time_ms);
        if is_on_grid(open_time_ms, interval_ms) {
            present_times.insert(open_time_ms);
        } else {
            stats.off_grid_count = stats.off_grid_count.saturating_add(1);
        }
    }
    let first_ms = present_times.iter().next().copied();
    let last_ms = present_times.iter().next_back().copied();
    CollectedTimestamps {
        present_times,
        first_ms,
        last_ms,
        stats,
    }
}

/// Collects priced bars onto the grid, counting quality problems.
///
/// The first usable price for a slot wins. A slot seen only with an
/// unusable price is remembered as invalid, distinct from missing;
/// a later usable bar for the same slot makes it present.
pub fn collect_bars(bars: &[ObservedBar], interval_ms: i64) -> CollectedBars {
    let mut seen = BTreeSet::new();
    let mut on_grid_times = BTreeSet::new();
    let mut valid_prices = BTreeMap::new();
    let mut invalid_times = BTreeSet::new();
    let mut stats = GapInputStats::default();
    let mut previous: Option<i64> = None;
    for bar in bars {
        let open_time_ms = bar.open_time_ms;
        if !seen.insert(open_time_ms) {
            stats.duplicate_count = stats.duplicate_count.saturating_add(1);
        }
        if previous.is_some_and(|prev| open_time_ms < prev) {
            stats.out_of_order_count = stats.out_of_order_count.saturating_add(1);
        }
        previous = Some(open_time_ms);
        if !bar.has_valid_price() {
            stats.invalid_price_count = stats.invalid_price_count.saturating_add(1);
        }
        if is_on_grid(open_time_ms, interval_ms) {
            on_grid_times.insert(open_time_ms);
            if bar.has_valid_price() {
                valid_prices.entry(open_time_ms).or_insert(bar.close_price);
            } else {
                invalid_times.insert(open_time_ms);
            }
        } else {
            stats.off_grid_count = stats.off_grid_count.saturating_add(1);
        }
    }
    for open_time_ms in valid_prices.keys() {
        invalid_times.remove(open_time_ms);
    }
    let first_ms = on_grid_times.iter().next().copied();
    let last_ms = on_grid_times.iter().next_back().copied();
    CollectedBars {
        valid_prices,
        invalid_times,
        first_ms,
        last_ms,
        stats,
    }
}

/// Builds a report from present slots and the expected range.
///
/// Present times outside `[first_ms, last_ms]` or off the grid are
/// ignored, so a caller cannot inflate completeness with stray bars.
/// Gaps are derived arithmetically from neighbouring present slots,
/// including leading and trailing runs, without materialising slots.
pub fn build_gap_report(
    present_times: &BTreeSet<i64>,
    first_ms: Option<i64>,
    last_ms: Option<i64>,
    stats: GapInputStats,
    config: &GapPolicyConfig,
) -> GapReport {
    let interval_ms = config.interval_ms;
    let (first, last) = match (first_ms, last_ms) {
        (Some(first), Some(last)) if interval_ms > 0 && last >= first => (first, last),
        _ => {
            return GapReport {
                stats,
                first_ms,
                last_ms,
                ..GapReport::default()
            };
        }
    };
    let present: BTreeSet<i64> = present_times
        .iter()
        .copied()
        .filter(|&time| time >= first && time <= last && is_on_grid(time, interval_ms))
        .collect();
    let expected_bars = expected_bar_count(first, last, interval_ms).unwrap_or(0);
    let present_bars = present.len().min(expected_bars);
    let missing_bars = expected_bars.saturating_sub(present_bars);
    let mut gaps = Vec::new();
    let mut cursor = first;
    for &time in &present {
        if time > cursor {
            gaps.push(gap_between(cursor, time, interval_ms));
        }
        cursor = time.saturating_add(interval_ms);
        if cursor <= time {
            break;
        }
    }
    if cursor <= last && present.iter().next_back().is_some_and(|&t| t < last) {
        let count = expected_bar_count(cursor, last, interval_ms).unwrap_or(0);
        gaps.push(Gap::new(cursor, last, count));
    }
    if present.is_empty() {
        gaps.clear();
        gaps.push(Gap::new(first, last, expected_bars));
    }
    GapReport {
        expected_bars,
        present_bars,
        missing_bars,
        completeness_percent: completeness_percent(present_bars, expected_bars),
        gaps,
        first_ms: Some(first),
        last_ms: Some(last),
        stats,
    }
}

/// Builds the gap covering slots in `[start_ms, end_exclusive_ms)`.
///
/// Both bounds are expected on-grid; the count is derived from their
/// distance so the result stays correct for very large gaps.
pub fn gap_between(start_ms: i64, end_exclusive_ms: i64, interval_ms: i64) -> Gap {
    let count = if interval_ms > 0 && end_exclusive_ms > start_ms {
        let span = i128::from(end_exclusive_ms) - i128::from(start_ms);
        saturating_usize_from_i128(span / i128::from(interval_ms))
    } else {
        0
    };
    let last_missing_ms = if interval_ms > 0 {
        end_exclusive_ms.saturating_sub(interval_ms)
    } else {
        start_ms
    };
    Gap::new(start_ms, last_missing_ms, count)
}

/// Analyses timestamp-only input against the gap policy.
pub fn analyze_timestamps(
    timestamps: &[i64],
    config: &GapPolicyConfig,
) -> Result<GapReport, GapError> {
    config.validate()?;
    let collected = collect_timestamps(timestamps, config.interval_ms);
    Ok(build_gap_report(
        &collected.present_times,
        collected.first_ms,
        collected.last_ms,
        collected.stats,
        config,
    ))
}

/// Analyses priced bars against the gap policy.
///
/// Bars with unusable prices fill no slot, so they lower completeness
/// exactly like absent bars while remaining separately counted.
pub fn analyze_bars(bars: &[ObservedBar], config: &GapPolicyConfig) -> Result<GapReport, GapError> {
    config.validate()?;
    let collected = collect_bars(bars, config.interval_ms);
    let present_times: BTreeSet<i64> = collected.valid_prices.keys().copied().collect();
    Ok(build_gap_report(
        &present_times,
        collected.first_ms,
        collected.last_ms,
        collected.stats,
        config,
    ))
}

/// Marks every expected slot as present, missing, or invalid-priced.
///
/// The output has one entry per grid slot from the first to the last
/// on-grid bar, in time order. Missing entries carry no price: this
/// function marks holes, it never fills them. Returns an empty vector
/// when no on-grid bar exists, and [`GapError::RangeTooLarge`] when
/// the range exceeds [`MAX_MARKED_BARS`] slots.
pub fn mark_missing_bars(
    bars: &[ObservedBar],
    config: &GapPolicyConfig,
) -> Result<Vec<MarkedBar>, GapError> {
    config.validate()?;
    let collected = collect_bars(bars, config.interval_ms);
    let (first, last) = match (collected.first_ms, collected.last_ms) {
        (Some(first), Some(last)) => (first, last),
        _ => return Ok(Vec::new()),
    };
    let expected = expected_bar_count(first, last, config.interval_ms).unwrap_or(0);
    if expected > MAX_MARKED_BARS {
        return Err(GapError::RangeTooLarge {
            expected_bars: expected,
            max_marked_bars: MAX_MARKED_BARS,
        });
    }
    let mut marked = Vec::with_capacity(expected);
    let mut slot = first;
    loop {
        if let Some(&close_price) = collected.valid_prices.get(&slot) {
            marked.push(MarkedBar::Present {
                open_time_ms: slot,
                close_price,
            });
        } else if collected.invalid_times.contains(&slot) {
            marked.push(MarkedBar::InvalidPrice { open_time_ms: slot });
        } else {
            marked.push(MarkedBar::Missing { open_time_ms: slot });
        }
        if slot >= last {
            break;
        }
        let next = slot.saturating_add(config.interval_ms);
        if next <= slot {
            break;
        }
        slot = next;
    }
    Ok(marked)
}

/// Marks every expected slot from timestamps alone.
///
/// Like [`mark_missing_bars`], but present slots carry no price
/// because none was supplied; nothing is invented for them either.
pub fn mark_missing_timestamps(
    timestamps: &[i64],
    config: &GapPolicyConfig,
) -> Result<Vec<MarkedTimestamp>, GapError> {
    config.validate()?;
    let collected = collect_timestamps(timestamps, config.interval_ms);
    let (first, last) = match (collected.first_ms, collected.last_ms) {
        (Some(first), Some(last)) => (first, last),
        _ => return Ok(Vec::new()),
    };
    let expected = expected_bar_count(first, last, config.interval_ms).unwrap_or(0);
    if expected > MAX_MARKED_BARS {
        return Err(GapError::RangeTooLarge {
            expected_bars: expected,
            max_marked_bars: MAX_MARKED_BARS,
        });
    }
    let mut marked = Vec::with_capacity(expected);
    let mut slot = first;
    loop {
        if collected.present_times.contains(&slot) {
            marked.push(MarkedTimestamp::Present { open_time_ms: slot });
        } else {
            marked.push(MarkedTimestamp::Missing { open_time_ms: slot });
        }
        if slot >= last {
            break;
        }
        let next = slot.saturating_add(config.interval_ms);
        if next <= slot {
            break;
        }
        slot = next;
    }
    Ok(marked)
}

/// Extracts close prices of present slots only, in time order.
///
/// Missing and invalid slots contribute nothing — no placeholder, no
/// repeated neighbour — so the result is shorter than the marked
/// series whenever gaps exist. Use [`contiguous_segments`] when the
/// positions of the holes matter, as they do for indicator windows.
pub fn present_close_prices(marked: &[MarkedBar]) -> Vec<f64> {
    marked.iter().filter_map(MarkedBar::close_price).collect()
}

/// Splits a marked series into runs of consecutive present slots.
///
/// A missing or invalid slot ends the current segment. Segments are
/// in slice order; for output of [`mark_missing_bars`] slice order is
/// time order and adjacency means true time adjacency.
pub fn contiguous_segments(marked: &[MarkedBar]) -> Vec<ContiguousSegment> {
    let mut segments = Vec::new();
    let mut current: Option<ContiguousSegment> = None;
    for (index, bar) in marked.iter().enumerate() {
        if bar.is_present() {
            let open_time_ms = bar.open_time_ms();
            let extends = current.is_some_and(|segment| {
                open_time_ms > segment.last_open_time_ms
                    && segment.start_index.saturating_add(segment.bar_count) == index
            });
            if extends {
                if let Some(segment) = current.as_mut() {
                    segment.bar_count = segment.bar_count.saturating_add(1);
                    segment.last_open_time_ms = open_time_ms;
                }
            } else {
                if let Some(segment) = current.take() {
                    segments.push(segment);
                }
                current = Some(ContiguousSegment::new(index, 1, open_time_ms, open_time_ms));
            }
        } else if let Some(segment) = current.take() {
            segments.push(segment);
        }
    }
    if let Some(segment) = current {
        segments.push(segment);
    }
    segments
}

/// Returns the length of the longest run of present slots.
pub fn longest_contiguous_run(marked: &[MarkedBar]) -> usize {
    contiguous_segments(marked)
        .iter()
        .map(|segment| segment.bar_count)
        .max()
        .unwrap_or(0)
}

/// Returns present slots among the last `window` marked slots.
pub fn trailing_present_count(marked: &[MarkedBar], window: usize) -> usize {
    marked
        .iter()
        .rev()
        .take(window)
        .filter(|bar| bar.is_present())
        .count()
}

/// Returns completeness percent over the last `window` slots.
///
/// A zero window, or an empty series, yields 0 percent.
pub fn trailing_completeness_percent(marked: &[MarkedBar], window: usize) -> f64 {
    let considered = window.min(marked.len());
    completeness_percent(trailing_present_count(marked, window), considered)
}

/// Returns `true` when the last `needed` slots are all present.
///
/// This is the warmup gate for windowed indicators: a slow moving
/// average of period 21 needs 21 truly consecutive bars, not 21 bars
/// with a hole somewhere inside. Fails closed for `needed == 0`.
pub fn has_contiguous_warmup(marked: &[MarkedBar], needed: usize) -> bool {
    needed > 0 && trailing_present_count(marked, needed) == needed
}

/// Returns `true` when the marked series meets the config warmup.
///
/// Uses `require_contiguous_warmup_bars` from `config` as the number
/// of consecutive present bars required at the end of the series.
pub fn warmup_satisfied(marked: &[MarkedBar], config: &GapPolicyConfig) -> bool {
    has_contiguous_warmup(marked, config.require_contiguous_warmup_bars)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERVAL: i64 = DEFAULT_INTERVAL_MS;

    fn bar(slot: i64, close_price: f64) -> ObservedBar {
        ObservedBar::new(slot * INTERVAL, close_price)
    }

    fn config() -> GapPolicyConfig {
        GapPolicyConfig::default()
    }

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a present close price");
        assert!((value - expected).abs() < 1e-9);
    }

    #[test]
    fn complete_series_is_one_hundred_percent() {
        let bars = [bar(0, 100.0), bar(1, 101.0), bar(2, 102.0), bar(3, 103.0)];
        let report = analyze_bars(&bars, &config()).expect("valid config");
        assert_eq!(report.expected_bars, 4);
        assert_eq!(report.present_bars, 4);
        assert_eq!(report.missing_bars, 0);
        assert!((report.completeness_percent - 100.0).abs() < 1e-9);
        assert!(report.is_complete());
        assert!(!report.has_gaps());
        assert_eq!(report.verdict(&config()), GapVerdict::Complete);
        assert!(report.meets_policy(&config()));
    }

    #[test]
    fn missing_bar_is_marked_without_a_price() {
        let bars = [bar(0, 100.0), bar(1, 101.0), bar(3, 103.0)];
        let report = analyze_bars(&bars, &config()).expect("valid config");
        assert_eq!(report.expected_bars, 4);
        assert_eq!(report.present_bars, 3);
        assert_eq!(report.missing_bars, 1);
        assert!((report.completeness_percent - 75.0).abs() < 1e-9);
        assert_eq!(report.gap_count(), 1);
        assert_eq!(report.gaps[0], Gap::new(2 * INTERVAL, 2 * INTERVAL, 1));
        assert!(report.gaps[0].is_single_bar());
        assert!(report.gaps[0].contains(2 * INTERVAL, INTERVAL));
        assert!(!report.gaps[0].contains(3 * INTERVAL, INTERVAL));

        let marked = mark_missing_bars(&bars, &config()).expect("valid config");
        assert_eq!(marked.len(), 4);
        assert!(marked[2].is_missing());
        assert_eq!(marked[2].open_time_ms(), 2 * INTERVAL);
        assert!(marked[2].close_price().is_none());
        let closes = present_close_prices(&marked);
        assert_eq!(closes.len(), 3);
        assert!((closes[0] - 100.0).abs() < 1e-9);
        assert!((closes[1] - 101.0).abs() < 1e-9);
        assert!((closes[2] - 103.0).abs() < 1e-9);
    }

    #[test]
    fn empty_and_single_bar_series_are_handled() {
        let empty = analyze_bars(&[], &config()).expect("valid config");
        assert!(empty.is_empty());
        assert!((empty.completeness_percent - 0.0).abs() < 1e-9);
        assert_eq!(empty.verdict(&config()), GapVerdict::Empty);
        assert_eq!(
            empty.rejection_reasons(&config()),
            vec![GapRejectionReason::EmptySeries]
        );
        assert!(mark_missing_bars(&[], &config())
            .expect("valid config")
            .is_empty());

        let single = analyze_bars(&[bar(7, 42.0)], &config()).expect("valid config");
        assert_eq!(single.expected_bars, 1);
        assert!((single.completeness_percent - 100.0).abs() < 1e-9);
        assert!(single.is_complete());
    }

    #[test]
    fn duplicates_out_of_order_off_grid_and_invalid_are_counted() {
        let bars = [
            bar(2, 102.0),
            bar(0, 100.0),
            bar(0, 999.0),
            ObservedBar::new(INTERVAL + 1, 101.0),
            bar(1, f64::NAN),
            bar(3, 103.0),
        ];
        let report = analyze_bars(&bars, &config()).expect("valid config");
        assert_eq!(report.stats.duplicate_count, 1);
        assert_eq!(report.stats.out_of_order_count, 2);
        assert_eq!(report.stats.off_grid_count, 1);
        assert_eq!(report.stats.invalid_price_count, 1);
        assert_eq!(report.expected_bars, 4);
        assert_eq!(report.present_bars, 3);
        assert_eq!(report.missing_bars, 1);

        let marked = mark_missing_bars(&bars, &config()).expect("valid config");
        assert_close(marked[0].close_price(), 100.0);
        assert!(marked[1].is_invalid_price());
        assert!(marked[1].close_price().is_none());
    }

    #[test]
    fn later_valid_bar_repairs_an_invalid_slot() {
        let bars = [bar(0, -5.0), bar(0, 100.0), bar(1, 101.0)];
        let report = analyze_bars(&bars, &config()).expect("valid config");
        assert_eq!(report.stats.invalid_price_count, 1);
        assert_eq!(report.present_bars, 2);
        assert!(report.is_complete());
        let marked = mark_missing_bars(&bars, &config()).expect("valid config");
        assert_close(marked[0].close_price(), 100.0);
    }

    #[test]
    fn leading_and_trailing_gaps_come_from_invalid_endpoints() {
        let bars = [
            bar(0, 0.0),
            bar(1, 101.0),
            bar(2, 102.0),
            bar(4, f64::INFINITY),
        ];
        let report = analyze_bars(&bars, &config()).expect("valid config");
        assert_eq!(report.expected_bars, 5);
        assert_eq!(report.present_bars, 2);
        assert_eq!(report.missing_bars, 3);
        assert_eq!(report.gap_count(), 2);
        assert_eq!(report.gaps[0], Gap::new(0, 0, 1));
        assert_eq!(report.gaps[1], Gap::new(3 * INTERVAL, 4 * INTERVAL, 2));
        assert_eq!(report.largest_gap_bars(), 2);
        assert!((report.completeness_percent - 40.0).abs() < 1e-9);
        assert!((report.missing_percent() - 60.0).abs() < 1e-9);
    }

    #[test]
    fn verdict_respects_thresholds_and_strictness() {
        let mut bars = Vec::new();
        for slot in 0..100_i64 {
            if slot != 50 {
                bars.push(bar(slot, 100.0));
            }
        }
        let report = analyze_bars(&bars, &config()).expect("valid config");
        assert!((report.completeness_percent - 99.0).abs() < 1e-9);
        assert_eq!(report.verdict(&config()), GapVerdict::AcceptableWithGaps);
        let strict = GapPolicyConfig::strict(INTERVAL);
        assert_eq!(report.verdict(&strict), GapVerdict::Rejected);
        assert_eq!(
            report.rejection_reasons(&strict),
            vec![
                GapRejectionReason::CompletenessBelowThreshold,
                GapRejectionReason::GapTooLarge,
            ]
        );
        assert!(GapVerdict::AcceptableWithGaps.allows_use());
        assert!(!GapVerdict::Rejected.allows_use());
    }

    #[test]
    fn invalid_config_is_rejected_without_panicking() {
        let bad_interval = GapPolicyConfig::new(0);
        assert!(!bad_interval.is_valid());
        assert!(matches!(
            analyze_bars(&[bar(0, 1.0)], &bad_interval),
            Err(GapError::InvalidInterval { interval_ms: 0 })
        ));
        let bad_threshold = GapPolicyConfig::with_limits(INTERVAL, 101.0, 4, 21);
        assert!(matches!(
            analyze_timestamps(&[0], &bad_threshold),
            Err(GapError::InvalidCompletenessThreshold { .. })
        ));
        let nan_threshold = GapPolicyConfig::with_limits(INTERVAL, f64::NAN, 4, 21);
        assert!(!nan_threshold.is_valid());
    }

    #[test]
    fn segments_and_warmup_never_span_a_gap() {
        let bars = [
            bar(0, 1.0),
            bar(1, 2.0),
            bar(3, 4.0),
            bar(4, 5.0),
            bar(5, 6.0),
        ];
        let marked = mark_missing_bars(&bars, &config()).expect("valid config");
        let segments = contiguous_segments(&marked);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0], ContiguousSegment::new(0, 2, 0, INTERVAL));
        assert_eq!(
            segments[1],
            ContiguousSegment::new(3, 3, 3 * INTERVAL, 5 * INTERVAL)
        );
        assert_eq!(segments[1].len(), 3);
        assert!(!segments[1].is_empty());
        assert!(segments[1].contains_index(5));
        assert!(!segments[1].contains_index(2));
        assert_eq!(longest_contiguous_run(&marked), 3);
        assert!(has_contiguous_warmup(&marked, 3));
        assert!(!has_contiguous_warmup(&marked, 4));
        assert!(!has_contiguous_warmup(&marked, 0));
        let warmup_config = GapPolicyConfig::with_limits(INTERVAL, 99.0, 4, 3);
        assert!(warmup_satisfied(&marked, &warmup_config));
        assert_eq!(trailing_present_count(&marked, 4), 3);
        assert!((trailing_completeness_percent(&marked, 4) - 75.0).abs() < 1e-9);
        assert!((trailing_completeness_percent(&marked, 0) - 0.0).abs() < 1e-9);
    }

    #[test]
    fn timestamp_marking_and_grid_helpers() {
        let timestamps = [0, INTERVAL, 3 * INTERVAL];
        let marked = mark_missing_timestamps(&timestamps, &config()).expect("valid config");
        assert_eq!(marked.len(), 4);
        assert!(marked[0].is_present());
        assert!(marked[2].is_missing());
        assert_eq!(marked[2].open_time_ms(), 2 * INTERVAL);

        assert!(is_on_grid(-2 * INTERVAL, INTERVAL));
        assert!(!is_on_grid(INTERVAL + 1, INTERVAL));
        assert!(!is_on_grid(0, 0));
        assert_eq!(expected_bar_count(0, 3 * INTERVAL, INTERVAL), Some(4));
        assert_eq!(expected_bar_count(INTERVAL, 0, INTERVAL), None);
        assert_eq!(expected_bar_count(0, INTERVAL, -1), None);
        assert!((completeness_percent(5, 4) - 100.0).abs() < 1e-9);
        assert!((completeness_percent(0, 0) - 0.0).abs() < 1e-9);
    }

    #[test]
    fn huge_range_analyses_but_refuses_to_materialise() {
        let tiny = GapPolicyConfig::new(1);
        let bars = [ObservedBar::new(0, 1.0), ObservedBar::new(10_000_000, 2.0)];
        let report = analyze_bars(&bars, &tiny).expect("valid config");
        assert_eq!(report.expected_bars, 10_000_001);
        assert_eq!(report.missing_bars, 9_999_999);
        assert_eq!(report.largest_gap_bars(), 9_999_999);
        assert_eq!(report.gaps[0].duration_ms(1), 9_999_999);
        assert!(matches!(
            mark_missing_bars(&bars, &tiny),
            Err(GapError::RangeTooLarge { .. })
        ));
    }

    #[test]
    fn summary_line_discloses_the_gap() {
        let bars = [bar(0, 100.0), bar(2, 102.0)];
        let report = analyze_bars(&bars, &config()).expect("valid config");
        let line = report.summary_line();
        assert!(line.contains("expected=3"));
        assert!(line.contains("missing=1"));
        assert!(line.contains("completeness=66.67%"));
        assert_eq!(GapVerdict::Complete.label(), "complete");
        assert_eq!(GapRejectionReason::GapTooLarge.label(), "gap-too-large");
    }
}
