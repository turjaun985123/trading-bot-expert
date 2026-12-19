//! Close-price series statistics.
//!
//! Pure, empty-safe summaries over a slice of closing prices, as produced
//! for example by a 15-minute candle series: count, first/last, minimum,
//! maximum, mean, median, variance, range, and first-to-last change in
//! both absolute and percent terms.
//!
//! Design rules:
//!
//! * Empty input never panics; every statistic that needs data is an
//!   `Option`, and counts are zero.
//! * Non-finite values (`NaN`, infinities) are skipped and reported in
//!   [`SeriesStats::skipped_non_finite`] instead of poisoning the result.
//! * A change percent is `None` when the starting value is zero or
//!   non-finite, because the ratio is then undefined.
//! * Mean and variance use Welford's online algorithm, so a long series
//!   of large prices does not overflow a running sum.
//!
//! This module is descriptive only: it makes no forecast and no claim
//! about future prices.

/// Direction of a series from its first to its last valid close.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SeriesDirection {
    /// Last close is above the first by more than the flat threshold.
    Up,
    /// Last close is below the first by more than the flat threshold.
    Down,
    /// First and last closes are equal within the flat threshold.
    Flat,
    /// Fewer than two valid closes, so no direction can be stated.
    Unknown,
}

impl SeriesDirection {
    /// Short lowercase label, e.g. for CLI or GUI display.
    pub fn label(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Flat => "flat",
            Self::Unknown => "unknown",
        }
    }

    /// Whether the direction is [`SeriesDirection::Up`].
    pub fn is_up(self) -> bool {
        matches!(self, Self::Up)
    }

    /// Whether the direction is [`SeriesDirection::Down`].
    pub fn is_down(self) -> bool {
        matches!(self, Self::Down)
    }
}

/// Summary statistics for one close-price series.
///
/// All price fields are `None` when the series contains no finite value.
/// `change_abs` and `change_percent` additionally need the relevant
/// endpoints; with a single valid close the absolute change is `0.0`
/// and the percent change is `0.0` unless that close is zero.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SeriesStats {
    /// Number of finite values that contributed to the statistics.
    pub count: usize,
    /// Number of non-finite values that were skipped.
    pub skipped_non_finite: usize,
    /// First finite close, in input order.
    pub first: Option<f64>,
    /// Last finite close, in input order.
    pub last: Option<f64>,
    /// Smallest finite close.
    pub min: Option<f64>,
    /// Largest finite close.
    pub max: Option<f64>,
    /// Index in the original slice of the first occurrence of `min`.
    pub min_index: Option<usize>,
    /// Index in the original slice of the first occurrence of `max`.
    pub max_index: Option<usize>,
    /// Arithmetic mean of the finite closes.
    pub mean: Option<f64>,
    /// Median of the finite closes (mean of the two middle values when
    /// the count is even).
    pub median: Option<f64>,
    /// Population variance of the finite closes.
    pub variance: Option<f64>,
    /// Population standard deviation of the finite closes.
    pub std_dev: Option<f64>,
    /// `max - min`, when both exist.
    pub range: Option<f64>,
    /// `last - first`, when both exist.
    pub change_abs: Option<f64>,
    /// `(last - first) / first * 100`, when defined.
    pub change_percent: Option<f64>,
    /// Steps between successive finite closes that rose.
    pub up_steps: usize,
    /// Steps between successive finite closes that fell.
    pub down_steps: usize,
    /// Steps between successive finite closes that were unchanged.
    pub flat_steps: usize,
}

impl SeriesStats {
    /// Statistics for an empty series: zero counts, every value `None`.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Compute statistics for `closes`; see [`compute_series_stats`].
    pub fn from_closes(closes: &[f64]) -> Self {
        compute_series_stats(closes)
    }

    /// Whether no finite close contributed to these statistics.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Whether at least one finite close contributed.
    pub fn has_data(&self) -> bool {
        self.count > 0
    }

    /// Total number of input values seen, finite and skipped alike.
    pub fn total_seen(&self) -> usize {
        self.count.saturating_add(self.skipped_non_finite)
    }

    /// Range as a percent of the mean, when both are defined and the
    /// mean is non-zero. A rough scale-free spread measure.
    pub fn range_percent_of_mean(&self) -> Option<f64> {
        match (self.range, self.mean) {
            (Some(range), Some(mean)) if mean != 0.0 && mean.is_finite() => {
                Some(range / mean.abs() * 100.0)
            }
            _ => None,
        }
    }

    /// Direction from first to last close, treating an absolute change
    /// of at most `flat_epsilon` as flat. A negative or non-finite
    /// epsilon is treated as zero.
    pub fn direction(&self, flat_epsilon: f64) -> SeriesDirection {
        let epsilon = if flat_epsilon.is_finite() && flat_epsilon > 0.0 {
            flat_epsilon
        } else {
            0.0
        };
        match self.change_abs {
            Some(change) if self.count >= 2 && change > epsilon => SeriesDirection::Up,
            Some(change) if self.count >= 2 && change < -epsilon => SeriesDirection::Down,
            Some(_) if self.count >= 2 => SeriesDirection::Flat,
            _ => SeriesDirection::Unknown,
        }
    }

    /// One-line human-readable summary, safe for an empty series.
    pub fn summary_line(&self) -> String {
        match (
            self.count,
            self.min,
            self.max,
            self.mean,
            self.change_percent,
        ) {
            (0, _, _, _, _) => "closes: none".to_string(),
            (count, Some(min), Some(max), Some(mean), Some(change)) => {
                format!(
                    "closes: n={count} min={min:.2} max={max:.2} \
                     mean={mean:.2} change={change:+.2}%"
                )
            }
            (count, Some(min), Some(max), Some(mean), None) => {
                format!("closes: n={count} min={min:.2} max={max:.2} mean={mean:.2}")
            }
            (count, _, _, _, _) => format!("closes: n={count}"),
        }
    }
}

/// Compute [`SeriesStats`] for a slice of closing prices.
///
/// Non-finite entries are skipped (and counted), never treated as data.
/// Runs in linear time apart from the sort used for the median.
pub fn compute_series_stats(closes: &[f64]) -> SeriesStats {
    let mut stats = SeriesStats::empty();
    let mut mean = 0.0_f64;
    let mut m2 = 0.0_f64;
    let mut previous: Option<f64> = None;
    let mut finite: Vec<f64> = Vec::with_capacity(closes.len());

    for (index, &close) in closes.iter().enumerate() {
        if !close.is_finite() {
            stats.skipped_non_finite = stats.skipped_non_finite.saturating_add(1);
            continue;
        }
        finite.push(close);
        stats.count = stats.count.saturating_add(1);
        if stats.first.is_none() {
            stats.first = Some(close);
        }
        stats.last = Some(close);
        if stats.min.is_none_or(|min| close < min) {
            stats.min = Some(close);
            stats.min_index = Some(index);
        }
        if stats.max.is_none_or(|max| close > max) {
            stats.max = Some(close);
            stats.max_index = Some(index);
        }
        if let Some(prev) = previous {
            if close > prev {
                stats.up_steps = stats.up_steps.saturating_add(1);
            } else if close < prev {
                stats.down_steps = stats.down_steps.saturating_add(1);
            } else {
                stats.flat_steps = stats.flat_steps.saturating_add(1);
            }
        }
        previous = Some(close);

        // Welford update: stable mean and sum of squared deviations.
        let n = stats.count as f64;
        let delta = close - mean;
        mean += delta / n;
        let delta_after = close - mean;
        m2 += delta * delta_after;
    }

    if stats.count == 0 {
        return stats;
    }

    let variance = (m2 / stats.count as f64).max(0.0);
    stats.mean = Some(mean);
    stats.variance = Some(variance);
    stats.std_dev = Some(variance.sqrt());
    stats.median = median_of(&finite);
    stats.range = match (stats.min, stats.max) {
        (Some(min), Some(max)) => Some(max - min),
        _ => None,
    };
    stats.change_abs = match (stats.first, stats.last) {
        (Some(first), Some(last)) => Some(last - first),
        _ => None,
    };
    stats.change_percent = match (stats.first, stats.last) {
        (Some(first), Some(last)) => change_percent(first, last),
        _ => None,
    };
    stats
}

/// Statistics over only the last `window` entries of `closes`.
///
/// A `window` of zero, or larger than the series, is handled safely:
/// zero yields empty statistics, oversized uses the whole series.
pub fn stats_of_last(closes: &[f64], window: usize) -> SeriesStats {
    if window == 0 {
        return SeriesStats::empty();
    }
    let start = closes.len().saturating_sub(window);
    compute_series_stats(&closes[start..])
}

/// Smallest finite close, or `None` for an empty/all-non-finite series.
pub fn min_close(closes: &[f64]) -> Option<f64> {
    closes
        .iter()
        .copied()
        .filter(|close| close.is_finite())
        .reduce(f64::min)
}

/// Largest finite close, or `None` for an empty/all-non-finite series.
pub fn max_close(closes: &[f64]) -> Option<f64> {
    closes
        .iter()
        .copied()
        .filter(|close| close.is_finite())
        .reduce(f64::max)
}

/// Arithmetic mean of the finite closes, or `None` when there are none.
///
/// Uses the incremental form so large prices cannot overflow a sum.
pub fn mean_close(closes: &[f64]) -> Option<f64> {
    let mut count = 0_usize;
    let mut mean = 0.0_f64;
    for &close in closes {
        if close.is_finite() {
            count = count.saturating_add(1);
            mean += (close - mean) / count as f64;
        }
    }
    if count == 0 {
        None
    } else {
        Some(mean)
    }
}

/// Median of the finite closes, or `None` when there are none.
pub fn median_close(closes: &[f64]) -> Option<f64> {
    let finite: Vec<f64> = closes
        .iter()
        .copied()
        .filter(|close| close.is_finite())
        .collect();
    median_of(&finite)
}

/// Median of an already-finite slice; `None` when empty.
fn median_of(finite: &[f64]) -> Option<f64> {
    if finite.is_empty() {
        return None;
    }
    let mut sorted = finite.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted.get(mid).copied()
    } else {
        match (sorted.get(mid - 1), sorted.get(mid)) {
            (Some(&lower), Some(&upper)) => Some(lower + (upper - lower) / 2.0),
            _ => None,
        }
    }
}

/// Percent change from `first` to `last`: `(last - first) / first * 100`.
///
/// Returns `None` when either value is non-finite or `first` is zero.
pub fn change_percent(first: f64, last: f64) -> Option<f64> {
    if !first.is_finite() || !last.is_finite() || first == 0.0 {
        return None;
    }
    let percent = (last - first) / first * 100.0;
    if percent.is_finite() {
        Some(percent)
    } else {
        None
    }
}

/// Percent change from the first to the last finite close in `closes`.
///
/// Returns `None` for an empty/all-non-finite series or a zero first
/// close. A single non-zero close yields `Some(0.0)`.
pub fn series_change_percent(closes: &[f64]) -> Option<f64> {
    let first = closes.iter().copied().find(|close| close.is_finite())?;
    let last = closes
        .iter()
        .rev()
        .copied()
        .find(|close| close.is_finite())?;
    change_percent(first, last)
}

/// Percentile of the finite closes using linear interpolation between
/// closest ranks. `percentile` is clamped to `0.0..=100.0`; a
/// non-finite percentile yields `None`, as does an empty series.
pub fn percentile_close(closes: &[f64], percentile: f64) -> Option<f64> {
    if !percentile.is_finite() {
        return None;
    }
    let mut finite: Vec<f64> = closes
        .iter()
        .copied()
        .filter(|close| close.is_finite())
        .collect();
    if finite.is_empty() {
        return None;
    }
    finite.sort_by(|a, b| a.total_cmp(b));
    if finite.len() == 1 {
        return finite.first().copied();
    }
    let clamped = percentile.clamp(0.0, 100.0);
    let rank = clamped / 100.0 * (finite.len() - 1) as f64;
    let lower = rank.floor() as usize;
    let upper = rank.ceil() as usize;
    match (finite.get(lower), finite.get(upper)) {
        (Some(&low), Some(&high)) => Some(low + (high - low) * (rank - lower as f64)),
        _ => None,
    }
}

/// An owned series of finite closing prices.
///
/// Non-finite values are refused at insertion, so everything stored is
/// usable data; use [`compute_series_stats`] directly on a raw slice if
/// you need the skipped-value count instead.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloseSeries {
    /// Stored finite closes, oldest first.
    pub closes: Vec<f64>,
}

impl CloseSeries {
    /// An empty series.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build from a slice, keeping only finite values, in order.
    pub fn from_slice(closes: &[f64]) -> Self {
        let mut series = Self::new();
        series.extend(closes);
        series
    }

    /// Append one close. Returns `false` (and stores nothing) when the
    /// value is non-finite.
    pub fn push(&mut self, close: f64) -> bool {
        if close.is_finite() {
            self.closes.push(close);
            true
        } else {
            false
        }
    }

    /// Append every finite value in `closes`; returns how many were kept.
    pub fn extend(&mut self, closes: &[f64]) -> usize {
        let mut kept = 0_usize;
        for &close in closes {
            if self.push(close) {
                kept = kept.saturating_add(1);
            }
        }
        kept
    }

    /// Number of stored closes.
    pub fn len(&self) -> usize {
        self.closes.len()
    }

    /// Whether no closes are stored.
    pub fn is_empty(&self) -> bool {
        self.closes.is_empty()
    }

    /// Remove all stored closes.
    pub fn clear(&mut self) {
        self.closes.clear();
    }

    /// The stored closes, oldest first.
    pub fn as_slice(&self) -> &[f64] {
        &self.closes
    }

    /// First stored close, if any.
    pub fn first(&self) -> Option<f64> {
        self.closes.first().copied()
    }

    /// Last stored close, if any.
    pub fn last(&self) -> Option<f64> {
        self.closes.last().copied()
    }

    /// Full statistics for the stored closes.
    pub fn stats(&self) -> SeriesStats {
        compute_series_stats(&self.closes)
    }

    /// Statistics over only the last `window` stored closes.
    pub fn stats_of_last(&self, window: usize) -> SeriesStats {
        stats_of_last(&self.closes, window)
    }

    /// First-to-last percent change, when defined.
    pub fn change_percent(&self) -> Option<f64> {
        series_change_percent(&self.closes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    #[test]
    fn empty_series_is_all_none() {
        let stats = compute_series_stats(&[]);
        assert!(stats.is_empty());
        assert!(!stats.has_data());
        assert_eq!(stats.count, 0);
        assert_eq!(stats.total_seen(), 0);
        assert_eq!(stats.min, None);
        assert_eq!(stats.max, None);
        assert_eq!(stats.mean, None);
        assert_eq!(stats.change_percent, None);
        assert_eq!(stats.direction(0.0), SeriesDirection::Unknown);
        assert_eq!(stats.summary_line(), "closes: none");
        assert_eq!(min_close(&[]), None);
        assert_eq!(max_close(&[]), None);
        assert_eq!(mean_close(&[]), None);
        assert_eq!(series_change_percent(&[]), None);
    }

    #[test]
    fn basic_min_max_mean_and_change() {
        let closes = [100.0, 110.0, 90.0, 120.0];
        let stats = compute_series_stats(&closes);
        assert_eq!(stats.count, 4);
        assert_eq!(stats.skipped_non_finite, 0);
        approx(stats.first, 100.0);
        approx(stats.last, 120.0);
        approx(stats.min, 90.0);
        approx(stats.max, 120.0);
        assert_eq!(stats.min_index, Some(2));
        assert_eq!(stats.max_index, Some(3));
        approx(stats.mean, 105.0);
        approx(stats.median, 105.0);
        approx(stats.range, 30.0);
        approx(stats.change_abs, 20.0);
        approx(stats.change_percent, 20.0);
        assert_eq!(stats.direction(0.0), SeriesDirection::Up);
        assert_eq!(stats.up_steps, 2);
        assert_eq!(stats.down_steps, 1);
        assert_eq!(stats.flat_steps, 0);
    }

    #[test]
    fn single_close_has_zero_change() {
        let stats = compute_series_stats(&[42.5]);
        assert_eq!(stats.count, 1);
        approx(stats.min, 42.5);
        approx(stats.max, 42.5);
        approx(stats.mean, 42.5);
        approx(stats.median, 42.5);
        approx(stats.variance, 0.0);
        approx(stats.std_dev, 0.0);
        approx(stats.change_abs, 0.0);
        approx(stats.change_percent, 0.0);
        assert_eq!(stats.direction(0.0), SeriesDirection::Unknown);
    }

    #[test]
    fn non_finite_values_are_skipped_and_counted() {
        let closes = [f64::NAN, 10.0, f64::INFINITY, 20.0, f64::NEG_INFINITY];
        let stats = compute_series_stats(&closes);
        assert_eq!(stats.count, 2);
        assert_eq!(stats.skipped_non_finite, 3);
        assert_eq!(stats.total_seen(), 5);
        approx(stats.first, 10.0);
        approx(stats.last, 20.0);
        assert_eq!(stats.min_index, Some(1));
        assert_eq!(stats.max_index, Some(3));
        approx(stats.mean, 15.0);
        approx(stats.change_percent, 100.0);
        assert_eq!(stats.up_steps, 1);
    }

    #[test]
    fn all_non_finite_behaves_like_empty() {
        let stats = compute_series_stats(&[f64::NAN, f64::INFINITY]);
        assert!(stats.is_empty());
        assert_eq!(stats.skipped_non_finite, 2);
        assert_eq!(stats.mean, None);
        assert_eq!(mean_close(&[f64::NAN]), None);
        assert_eq!(median_close(&[f64::INFINITY]), None);
    }

    #[test]
    fn change_percent_edge_cases() {
        approx(change_percent(200.0, 150.0), -25.0);
        approx(change_percent(50.0, 50.0), 0.0);
        assert_eq!(change_percent(0.0, 10.0), None);
        assert_eq!(change_percent(f64::NAN, 10.0), None);
        assert_eq!(change_percent(10.0, f64::INFINITY), None);
        approx(series_change_percent(&[80.0, 60.0]), -25.0);
        approx(series_change_percent(&[80.0]), 0.0);
    }

    #[test]
    fn variance_and_std_dev_are_population_based() {
        // Classic example: mean 5, population variance 4, std dev 2.
        let closes = [2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0];
        let stats = compute_series_stats(&closes);
        approx(stats.mean, 5.0);
        approx(stats.variance, 4.0);
        approx(stats.std_dev, 2.0);
        approx(stats.median, 4.5);
    }

    #[test]
    fn direction_respects_flat_epsilon() {
        let closes = [100.0, 100.05];
        let stats = compute_series_stats(&closes);
        assert_eq!(stats.direction(0.0), SeriesDirection::Up);
        assert_eq!(stats.direction(0.1), SeriesDirection::Flat);
        assert_eq!(stats.direction(-1.0), SeriesDirection::Up);
        let down = compute_series_stats(&[100.0, 90.0]);
        assert_eq!(down.direction(0.0), SeriesDirection::Down);
        assert!(down.direction(0.0).is_down());
        assert_eq!(SeriesDirection::Up.label(), "up");
    }

    #[test]
    fn stats_of_last_window_is_safe() {
        let closes = [1.0, 2.0, 3.0, 4.0];
        assert!(stats_of_last(&closes, 0).is_empty());
        let last_two = stats_of_last(&closes, 2);
        assert_eq!(last_two.count, 2);
        approx(last_two.mean, 3.5);
        let oversized = stats_of_last(&closes, 1_000);
        assert_eq!(oversized.count, 4);
        approx(oversized.min, 1.0);
    }

    #[test]
    fn percentile_interpolates_and_clamps() {
        let closes = [10.0, 20.0, 30.0, 40.0];
        approx(percentile_close(&closes, 0.0), 10.0);
        approx(percentile_close(&closes, 50.0), 25.0);
        approx(percentile_close(&closes, 100.0), 40.0);
        approx(percentile_close(&closes, 500.0), 40.0);
        approx(percentile_close(&closes, -5.0), 10.0);
        assert_eq!(percentile_close(&closes, f64::NAN), None);
        assert_eq!(percentile_close(&[], 50.0), None);
        approx(percentile_close(&[7.0], 90.0), 7.0);
    }

    #[test]
    fn close_series_refuses_non_finite() {
        let mut series = CloseSeries::new();
        assert!(series.is_empty());
        assert!(series.push(100.0));
        assert!(!series.push(f64::NAN));
        assert!(!series.push(f64::INFINITY));
        assert_eq!(series.extend(&[110.0, f64::NAN, 99.0]), 2);
        assert_eq!(series.len(), 3);
        approx(series.first(), 100.0);
        approx(series.last(), 99.0);
        approx(series.change_percent(), -1.0);
        approx(series.stats().max, 110.0);
        approx(series.stats_of_last(2).mean, 104.5);
        series.clear();
        assert!(series.is_empty());
        assert_eq!(series.as_slice(), &[] as &[f64]);
        let built = CloseSeries::from_slice(&[1.0, f64::NAN, 3.0]);
        assert_eq!(built.len(), 2);
        assert_eq!(CloseSeries::default().len(), 0);
    }

    #[test]
    fn helpers_agree_with_full_stats() {
        let closes = [5.0, 15.0, 10.0];
        approx(min_close(&closes), 5.0);
        approx(max_close(&closes), 15.0);
        approx(mean_close(&closes), 10.0);
        approx(median_close(&closes), 10.0);
        let stats = SeriesStats::from_closes(&closes);
        approx(stats.range_percent_of_mean(), 100.0);
        assert!(stats.summary_line().contains("n=3"));
        assert_eq!(SeriesStats::default(), SeriesStats::empty());
    }
}
