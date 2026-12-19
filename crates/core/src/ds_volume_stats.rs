//! Volume statistics and zero-volume candle detection.
//!
//! Pure, empty-safe summaries over per-candle traded volume, as recorded
//! for example in the BTCUSDT 15-minute series: count, total, mean,
//! median, minimum, maximum, and the location of zero-volume candles.
//!
//!
//!   [`VolumeStats::skipped_invalid`], never treated as data and never
//!   and may saturate to infinity for absurd inputs, in which case it
//!
//! This module is descriptive only: it summarises recorded volume and
//! flags empty candles for data-quality checks. It makes no forecast
//! and no claim about future prices or profitability.

/// Summary statistics for one series of per-candle volumes.
///
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VolumeStats {
    pub count: usize,
    pub skipped_invalid: usize,
    pub total: Option<f64>,
    pub mean: Option<f64>,
    pub median: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub max_index: Option<usize>,
    pub zero_count: usize,
    pub longest_zero_run: usize,
}

impl VolumeStats {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn from_volumes(volumes: &[f64]) -> Self {
        compute_volume_stats(volumes)
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn has_data(&self) -> bool {
        self.count > 0
    }

    pub fn total_seen(&self) -> usize {
        self.count.saturating_add(self.skipped_invalid)
    }

    pub fn has_zero_volume(&self) -> bool {
        self.zero_count > 0
    }

    /// Fraction of valid candles with zero volume, in `0.0..=1.0`, or
    /// `None` when there are no valid candles.
    pub fn zero_fraction(&self) -> Option<f64> {
        if self.count == 0 {
            None
        } else {
            Some(self.zero_count as f64 / self.count as f64)
        }
    }

    /// `max / mean`, a scale-free spike measure, when both are defined
    /// and the mean is positive. `None` for an all-zero series, where
    /// the ratio is undefined.
    pub fn max_to_mean_ratio(&self) -> Option<f64> {
        match (self.max, self.mean) {
            (Some(max), Some(mean)) if mean > 0.0 && mean.is_finite() => {
                let ratio = max / mean;
                if ratio.is_finite() {
                    Some(ratio)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    pub fn summary_line(&self) -> String {
        match (self.count, self.mean, self.median, self.max) {
            (0, _, _, _) => "volume: none".to_string(),
            (count, Some(mean), Some(median), Some(max)) => format!(
                "volume: n={count} mean={mean:.4} median={median:.4} \
                 max={max:.4} zero={}",
                self.zero_count
            ),
            (count, _, _, _) => format!("volume: n={count} zero={}", self.zero_count),
        }
    }
}

pub fn is_valid_volume(volume: f64) -> bool {
    volume.is_finite() && volume >= 0.0
}

/// Whether `volume` is a valid candle with exactly zero traded volume.
///
/// Negative and non-finite entries are invalid data, not zero volume,
/// so they return `false` here and are counted as skipped instead.
pub fn is_zero_volume(volume: f64) -> bool {
    is_valid_volume(volume) && volume == 0.0
}

/// Compute [`VolumeStats`] for a slice of per-candle volumes.
///
/// Invalid entries are skipped (and counted), never treated as data.
/// Runs in linear time apart from the sort used for the median.
pub fn compute_volume_stats(volumes: &[f64]) -> VolumeStats {
    let mut stats = VolumeStats::empty();
    let mut mean = 0.0_f64;
    let mut total = 0.0_f64;
    let mut current_zero_run = 0_usize;
    let mut valid: Vec<f64> = Vec::with_capacity(volumes.len());

    for (index, &volume) in volumes.iter().enumerate() {
        if !is_valid_volume(volume) {
            stats.skipped_invalid = stats.skipped_invalid.saturating_add(1);
            current_zero_run = 0;
            continue;
        }
        valid.push(volume);
        stats.count = stats.count.saturating_add(1);
        total += volume;
        mean += (volume - mean) / stats.count as f64;
        if stats.min.is_none_or(|min| volume < min) {
            stats.min = Some(volume);
        }
        if stats.max.is_none_or(|max| volume > max) {
            stats.max = Some(volume);
            stats.max_index = Some(index);
        }
        if volume == 0.0 {
            stats.zero_count = stats.zero_count.saturating_add(1);
            current_zero_run = current_zero_run.saturating_add(1);
            stats.longest_zero_run = stats.longest_zero_run.max(current_zero_run);
        } else {
            current_zero_run = 0;
        }
    }

    if stats.count == 0 {
        return stats;
    }
    stats.total = if total.is_finite() { Some(total) } else { None };
    stats.mean = Some(mean);
    stats.median = median_of(&valid);
    stats
}

pub fn mean_volume(volumes: &[f64]) -> Option<f64> {
    let mut count = 0_usize;
    let mut mean = 0.0_f64;
    for &volume in volumes {
        if is_valid_volume(volume) {
            count = count.saturating_add(1);
            mean += (volume - mean) / count as f64;
        }
    }
    if count == 0 {
        None
    } else {
        Some(mean)
    }
}

pub fn median_volume(volumes: &[f64]) -> Option<f64> {
    let valid: Vec<f64> = volumes
        .iter()
        .copied()
        .filter(|&volume| is_valid_volume(volume))
        .collect();
    median_of(&valid)
}

pub fn max_volume(volumes: &[f64]) -> Option<f64> {
    volumes
        .iter()
        .copied()
        .filter(|&volume| is_valid_volume(volume))
        .reduce(f64::max)
}

/// Indices of the zero-volume candles, in input order.
///
/// Invalid entries are not included; use
/// [`VolumeStats::skipped_invalid`] to see how many were passed over.
pub fn zero_volume_indices(volumes: &[f64]) -> Vec<usize> {
    volumes
        .iter()
        .enumerate()
        .filter(|(_, &volume)| is_zero_volume(volume))
        .map(|(index, _)| index)
        .collect()
}

pub fn zero_volume_count(volumes: &[f64]) -> usize {
    volumes
        .iter()
        .filter(|&&volume| is_zero_volume(volume))
        .count()
}

fn median_of(valid: &[f64]) -> Option<f64> {
    if valid.is_empty() {
        return None;
    }
    let mut sorted = valid.to_vec();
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
        let stats = compute_volume_stats(&[]);
        assert!(stats.is_empty());
        assert!(!stats.has_data());
        assert_eq!(stats.count, 0);
        assert_eq!(stats.total_seen(), 0);
        assert_eq!(stats.total, None);
        assert_eq!(stats.mean, None);
        assert_eq!(stats.median, None);
        assert_eq!(stats.max, None);
        assert_eq!(stats.zero_fraction(), None);
        assert!(!stats.has_zero_volume());
        assert_eq!(stats.summary_line(), "volume: none");
        assert_eq!(mean_volume(&[]), None);
        assert_eq!(median_volume(&[]), None);
        assert_eq!(max_volume(&[]), None);
        assert!(zero_volume_indices(&[]).is_empty());
    }

    #[test]
    fn mean_median_max_and_total() {
        let volumes = [10.0, 20.0, 30.0, 100.0];
        let stats = compute_volume_stats(&volumes);
        assert_eq!(stats.count, 4);
        assert_eq!(stats.skipped_invalid, 0);
        approx(stats.total, 160.0);
        approx(stats.mean, 40.0);
        approx(stats.median, 25.0);
        approx(stats.min, 10.0);
        approx(stats.max, 100.0);
        assert_eq!(stats.max_index, Some(3));
        approx(stats.max_to_mean_ratio(), 2.5);
        approx(mean_volume(&volumes), 40.0);
        approx(median_volume(&volumes), 25.0);
        approx(max_volume(&volumes), 100.0);
    }

    #[test]
    fn median_odd_count_and_unsorted_input() {
        let volumes = [9.0, 1.0, 5.0];
        let stats = VolumeStats::from_volumes(&volumes);
        approx(stats.median, 5.0);
        approx(stats.mean, 5.0);
        assert_eq!(stats.max_index, Some(0));
        assert!(stats.summary_line().contains("n=3"));
    }

    #[test]
    fn zero_volume_candles_are_detected() {
        let volumes = [5.0, 0.0, 0.0, 3.0, 0.0];
        let stats = compute_volume_stats(&volumes);
        assert_eq!(stats.zero_count, 3);
        assert!(stats.has_zero_volume());
        assert_eq!(stats.longest_zero_run, 2);
        approx(stats.zero_fraction(), 0.6);
        approx(stats.min, 0.0);
        assert_eq!(zero_volume_indices(&volumes), vec![1, 2, 4]);
        assert_eq!(zero_volume_count(&volumes), 3);
        assert!(is_zero_volume(0.0));
        assert!(is_zero_volume(-0.0));
        assert!(!is_zero_volume(0.000_1));
    }

    #[test]
    fn all_zero_series_has_undefined_ratio() {
        let stats = compute_volume_stats(&[0.0, 0.0, 0.0]);
        assert_eq!(stats.count, 3);
        assert_eq!(stats.zero_count, 3);
        assert_eq!(stats.longest_zero_run, 3);
        approx(stats.total, 0.0);
        approx(stats.mean, 0.0);
        approx(stats.median, 0.0);
        approx(stats.max, 0.0);
        approx(stats.zero_fraction(), 1.0);
        assert_eq!(stats.max_to_mean_ratio(), None);
    }

    #[test]
    fn invalid_entries_are_skipped_not_zero() {
        let volumes = [f64::NAN, 10.0, -5.0, f64::INFINITY, 0.0, 20.0];
        let stats = compute_volume_stats(&volumes);
        assert_eq!(stats.count, 3);
        assert_eq!(stats.skipped_invalid, 3);
        assert_eq!(stats.total_seen(), 6);
        assert_eq!(stats.zero_count, 1);
        assert_eq!(zero_volume_indices(&volumes), vec![4]);
        approx(stats.mean, 10.0);
        approx(stats.median, 10.0);
        approx(stats.max, 20.0);
        assert_eq!(stats.max_index, Some(5));
        assert!(!is_valid_volume(-1.0));
        assert!(!is_zero_volume(f64::NAN));
        assert!(!is_zero_volume(-0.5));
    }

    #[test]
    fn invalid_entry_breaks_zero_run() {
        let volumes = [0.0, 0.0, f64::NAN, 0.0, 0.0, 0.0];
        let stats = compute_volume_stats(&volumes);
        assert_eq!(stats.zero_count, 5);
        assert_eq!(stats.longest_zero_run, 3);
    }

    #[test]
    fn single_candle_and_default() {
        let stats = compute_volume_stats(&[42.5]);
        assert_eq!(stats.count, 1);
        approx(stats.total, 42.5);
        approx(stats.mean, 42.5);
        approx(stats.median, 42.5);
        approx(stats.max, 42.5);
        assert_eq!(stats.max_index, Some(0));
        approx(stats.zero_fraction(), 0.0);
        assert_eq!(VolumeStats::default(), VolumeStats::empty());
    }
}
