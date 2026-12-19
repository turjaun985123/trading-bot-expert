//! Resampling of fixed-interval candles into larger OHLCV buckets.
//!
//! The primary use case is aggregating 15-minute candles into 1-hour
//! candles. Buckets are aligned to the Unix epoch: a 1-hour bucket always
//! starts at a whole hour (for example `00:00`, `01:00`, `02:00` UTC),
//! never at the timestamp of the first candle seen. This keeps resampled
//! series comparable across runs and across symbols regardless of where
//! the input slice happens to begin.
//!
//! Aggregation rules for one bucket:
//! - `open` is the open of the earliest source candle in the bucket.
//! - `close` is the close of the latest source candle in the bucket.
//! - `high` is the maximum high, `low` is the minimum low.
//! - `volume` is the sum of source volumes.
//! - `open_time_ms` is the aligned bucket start and `close_time_ms` is
//!   one millisecond before the next bucket starts.
//!
//! A bucket is reported as complete only when it contains exactly the
//! expected number of source candles at exactly the expected aligned
//! start times. Partial buckets (for example the still-forming current
//! hour, or an hour with a missing 15-minute candle) are kept by default
//! and flagged incomplete, so callers can decide whether to use them.
//!
//! This module is pure logic: no network, no file I/O, no external
//! crates. Malformed input (empty slices, non-finite prices, duplicate
//! or out-of-order timestamps, invalid configuration) never panics.

/// Duration of one 15-minute candle in milliseconds.
pub const FIFTEEN_MINUTES_MS: i64 = 900_000;

/// Duration of one 1-hour candle in milliseconds.
pub const ONE_HOUR_MS: i64 = 3_600_000;

/// Expected number of 15-minute candles inside one complete 1-hour bucket.
pub const FIFTEEN_MINUTE_CANDLES_PER_HOUR: usize = 4;

/// Upper bound on how many missing bucket starts are reported at once.
///
/// Guards against unbounded allocation when two buckets are separated by
/// an absurdly large gap.
pub const MAX_MISSING_BUCKETS: usize = 100_000;

/// A single OHLCV candle with millisecond epoch timestamps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Start time of the candle, milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Opening price.
    pub open: f64,
    /// Highest traded price during the candle.
    pub high: f64,
    /// Lowest traded price during the candle.
    pub low: f64,
    /// Closing price.
    pub close: f64,
    /// Traded volume during the candle.
    pub volume: f64,
    /// End time of the candle, milliseconds since the Unix epoch.
    pub close_time_ms: i64,
}

impl Candle {
    /// Creates a candle from its raw fields.
    pub fn new(
        open_time_ms: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
        close_time_ms: i64,
    ) -> Self {
        Self {
            open_time_ms,
            open,
            high,
            low,
            close,
            volume,
            close_time_ms,
        }
    }

    /// Returns `true` when the candle is usable for aggregation.
    ///
    /// A candle is valid when every price and the volume are finite,
    /// `high >= low`, and the volume is not negative.
    pub fn is_valid(&self) -> bool {
        self.open.is_finite()
            && self.high.is_finite()
            && self.low.is_finite()
            && self.close.is_finite()
            && self.volume.is_finite()
            && self.high >= self.low
            && self.volume >= 0.0
    }
}

/// Configuration for a resampling run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResampleConfig {
    /// Width of each output bucket in milliseconds (for example one hour).
    pub bucket_ms: i64,
    /// Width of each source candle in milliseconds (for example 15 minutes).
    pub source_interval_ms: i64,
    /// When `true`, incomplete buckets are dropped from the output.
    pub require_complete: bool,
}

impl Default for ResampleConfig {
    /// Defaults to aggregating 15-minute candles into 1-hour buckets,
    /// keeping incomplete buckets.
    fn default() -> Self {
        Self {
            bucket_ms: ONE_HOUR_MS,
            source_interval_ms: FIFTEEN_MINUTES_MS,
            require_complete: false,
        }
    }
}

impl ResampleConfig {
    /// Creates a configuration for the given bucket and source widths,
    /// keeping incomplete buckets.
    pub fn new(bucket_ms: i64, source_interval_ms: i64) -> Self {
        Self {
            bucket_ms,
            source_interval_ms,
            require_complete: false,
        }
    }

    /// Configuration for aggregating 15-minute candles into 1-hour buckets.
    pub fn fifteen_minutes_to_hourly() -> Self {
        Self::default()
    }

    /// Returns a copy of this configuration that drops incomplete buckets.
    pub fn complete_only(mut self) -> Self {
        self.require_complete = true;
        self
    }

    /// Returns `true` when both widths are positive and the bucket width
    /// is an exact multiple of the source interval.
    pub fn is_valid(&self) -> bool {
        self.expected_per_bucket().is_some()
    }

    /// Number of source candles expected inside one complete bucket.
    ///
    /// Returns `None` for non-positive widths or when the bucket width
    /// is not an exact multiple of the source interval.
    pub fn expected_per_bucket(&self) -> Option<usize> {
        if self.bucket_ms <= 0 || self.source_interval_ms <= 0 {
            return None;
        }
        if self.bucket_ms % self.source_interval_ms != 0 {
            return None;
        }
        usize::try_from(self.bucket_ms / self.source_interval_ms).ok()
    }
}

/// One aggregated output bucket plus its completeness metadata.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResampledCandle {
    /// The aggregated OHLCV candle, aligned to the bucket start.
    pub candle: Candle,
    /// How many source candles were aggregated into this bucket.
    pub source_count: usize,
    /// How many source candles a complete bucket should contain.
    pub expected_count: usize,
    /// `true` only when every expected source candle was present at its
    /// exact aligned start time.
    pub complete: bool,
}

impl ResampledCandle {
    /// Returns `true` when this bucket is missing at least one expected
    /// source candle (or holds candles at unexpected start times).
    pub fn is_partial(&self) -> bool {
        !self.complete
    }
}

/// Counters describing one resampling run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResampleReport {
    /// Candles handed to the resampler.
    pub input_count: usize,
    /// Buckets emitted in the output.
    pub output_count: usize,
    /// Emitted buckets that were complete.
    pub complete_count: usize,
    /// Emitted buckets that were partial.
    pub incomplete_count: usize,
    /// Input candles skipped because they failed validation, or because
    /// the configuration was invalid.
    pub skipped_invalid: usize,
    /// Input candles dropped because another candle already had the
    /// same open time (the first one wins).
    pub duplicate_count: usize,
}

/// Returns the epoch-aligned start of the bucket containing a timestamp.
///
/// Uses floor semantics, so negative timestamps also align correctly:
/// `-1` millisecond with a one-hour bucket belongs to the bucket starting
/// at `-3_600_000`. Returns `None` when `bucket_ms` is not positive or
/// the aligned start cannot be represented.
pub fn bucket_start_ms(timestamp_ms: i64, bucket_ms: i64) -> Option<i64> {
    if bucket_ms <= 0 {
        return None;
    }
    timestamp_ms.div_euclid(bucket_ms).checked_mul(bucket_ms)
}

/// Returns `true` when a timestamp sits exactly on a bucket boundary.
pub fn is_bucket_aligned(timestamp_ms: i64, bucket_ms: i64) -> bool {
    match bucket_start_ms(timestamp_ms, bucket_ms) {
        Some(start) => start == timestamp_ms,
        None => false,
    }
}

/// Aggregates one already-grouped slice of source candles into a bucket.
///
/// `group` must be non-empty and sorted by open time; the first candle
/// provides the open and the last provides the close. Returns `None`
/// for an empty group or a non-positive bucket width.
pub fn aggregate_bucket(group: &[Candle], bucket_start: i64, bucket_ms: i64) -> Option<Candle> {
    if bucket_ms <= 0 {
        return None;
    }
    let first = group.first()?;
    let last = group.last()?;
    let mut high = first.high;
    let mut low = first.low;
    let mut volume = 0.0_f64;
    for candle in group {
        if candle.high > high {
            high = candle.high;
        }
        if candle.low < low {
            low = candle.low;
        }
        let next_volume = volume + candle.volume;
        if next_volume.is_finite() {
            volume = next_volume;
        }
    }
    Some(Candle {
        open_time_ms: bucket_start,
        open: first.open,
        high,
        low,
        close: last.close,
        volume,
        close_time_ms: bucket_start.saturating_add(bucket_ms).saturating_sub(1),
    })
}

/// Returns `true` when a group holds exactly the expected source candles
/// at exactly their aligned start times inside the bucket.
pub fn is_complete_bucket(group: &[Candle], bucket_start: i64, config: ResampleConfig) -> bool {
    let expected = match config.expected_per_bucket() {
        Some(count) => count,
        None => return false,
    };
    if group.len() != expected {
        return false;
    }
    for (index, candle) in group.iter().enumerate() {
        let offset = i64::try_from(index)
            .ok()
            .and_then(|i| i.checked_mul(config.source_interval_ms));
        let expected_start = offset.and_then(|value| bucket_start.checked_add(value));
        if expected_start != Some(candle.open_time_ms) {
            return false;
        }
    }
    true
}

/// Resamples candles according to `config`, returning buckets and a report.
///
/// Input may be out of order; it is sorted by open time first. Invalid
/// candles are skipped and duplicate open times keep the first candle.
/// An invalid configuration yields an empty output with every input
/// counted as skipped.
pub fn resample_with_report(
    candles: &[Candle],
    config: ResampleConfig,
) -> (Vec<ResampledCandle>, ResampleReport) {
    let mut report = ResampleReport {
        input_count: candles.len(),
        ..ResampleReport::default()
    };
    let expected_count = match config.expected_per_bucket() {
        Some(count) => count,
        None => {
            report.skipped_invalid = candles.len();
            return (Vec::new(), report);
        }
    };

    let mut valid: Vec<Candle> = Vec::with_capacity(candles.len());
    for candle in candles {
        if candle.is_valid() {
            valid.push(*candle);
        } else {
            report.skipped_invalid = report.skipped_invalid.saturating_add(1);
        }
    }
    valid.sort_by_key(|candle| candle.open_time_ms);

    let mut deduped: Vec<Candle> = Vec::with_capacity(valid.len());
    for candle in valid {
        let is_duplicate = match deduped.last() {
            Some(previous) => previous.open_time_ms == candle.open_time_ms,
            None => false,
        };
        if is_duplicate {
            report.duplicate_count = report.duplicate_count.saturating_add(1);
        } else {
            deduped.push(candle);
        }
    }

    let mut output: Vec<ResampledCandle> = Vec::new();
    let mut index = 0_usize;
    while index < deduped.len() {
        let bucket_start = match bucket_start_ms(deduped[index].open_time_ms, config.bucket_ms) {
            Some(start) => start,
            None => {
                index = index.saturating_add(1);
                continue;
            }
        };
        let group_start = index;
        while index < deduped.len()
            && bucket_start_ms(deduped[index].open_time_ms, config.bucket_ms) == Some(bucket_start)
        {
            index = index.saturating_add(1);
        }
        let group = &deduped[group_start..index];
        let aggregated = match aggregate_bucket(group, bucket_start, config.bucket_ms) {
            Some(candle) => candle,
            None => continue,
        };
        let complete = is_complete_bucket(group, bucket_start, config);
        if config.require_complete && !complete {
            continue;
        }
        if complete {
            report.complete_count = report.complete_count.saturating_add(1);
        } else {
            report.incomplete_count = report.incomplete_count.saturating_add(1);
        }
        output.push(ResampledCandle {
            candle: aggregated,
            source_count: group.len(),
            expected_count,
            complete,
        });
    }
    report.output_count = output.len();
    (output, report)
}

/// Resamples candles according to `config`, discarding the report.
pub fn resample(candles: &[Candle], config: ResampleConfig) -> Vec<ResampledCandle> {
    resample_with_report(candles, config).0
}

/// Aggregates 15-minute candles into epoch-aligned 1-hour buckets.
///
/// Partial buckets are kept and flagged via [`ResampledCandle::complete`].
pub fn resample_fifteen_minutes_to_hourly(candles: &[Candle]) -> Vec<ResampledCandle> {
    resample(candles, ResampleConfig::fifteen_minutes_to_hourly())
}

/// Aggregates 15-minute candles into 1-hour buckets, dropping partials.
///
/// Useful when a strategy must only act on fully formed hourly candles.
pub fn resample_fifteen_minutes_to_hourly_complete_only(
    candles: &[Candle],
) -> Vec<ResampledCandle> {
    resample(
        candles,
        ResampleConfig::fifteen_minutes_to_hourly().complete_only(),
    )
}

/// Lists aligned bucket starts that are missing between the first and
/// last bucket in `buckets`.
///
/// Input need not be sorted. At most [`MAX_MISSING_BUCKETS`] starts are
/// returned. Returns an empty vector for fewer than two buckets or a
/// non-positive bucket width.
pub fn missing_bucket_starts(buckets: &[ResampledCandle], bucket_ms: i64) -> Vec<i64> {
    if bucket_ms <= 0 || buckets.len() < 2 {
        return Vec::new();
    }
    let mut starts: Vec<i64> = buckets
        .iter()
        .map(|bucket| bucket.candle.open_time_ms)
        .collect();
    starts.sort_unstable();
    starts.dedup();

    let mut missing: Vec<i64> = Vec::new();
    for pair in starts.windows(2) {
        let mut cursor = match pair[0].checked_add(bucket_ms) {
            Some(next) => next,
            None => break,
        };
        while cursor < pair[1] && missing.len() < MAX_MISSING_BUCKETS {
            missing.push(cursor);
            cursor = match cursor.checked_add(bucket_ms) {
                Some(next) => next,
                None => break,
            };
        }
        if missing.len() >= MAX_MISSING_BUCKETS {
            break;
        }
    }
    missing
}

/// Lists missing 1-hour bucket starts between the first and last bucket.
pub fn missing_hourly_bucket_starts(buckets: &[ResampledCandle]) -> Vec<i64> {
    missing_bucket_starts(buckets, ONE_HOUR_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candle(
        open_time_ms: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
    ) -> Candle {
        Candle::new(
            open_time_ms,
            open,
            high,
            low,
            close,
            volume,
            open_time_ms + FIFTEEN_MINUTES_MS - 1,
        )
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    fn full_hour(start: i64) -> Vec<Candle> {
        vec![
            candle(start, 100.0, 110.0, 95.0, 105.0, 10.0),
            candle(start + FIFTEEN_MINUTES_MS, 105.0, 120.0, 100.0, 115.0, 20.0),
            candle(
                start + 2 * FIFTEEN_MINUTES_MS,
                115.0,
                118.0,
                90.0,
                92.0,
                30.0,
            ),
            candle(start + 3 * FIFTEEN_MINUTES_MS, 92.0, 99.0, 91.0, 98.0, 40.0),
        ]
    }

    #[test]
    fn aggregates_four_15m_candles_into_one_complete_hour() {
        let output = resample_fifteen_minutes_to_hourly(&full_hour(0));
        assert_eq!(output.len(), 1);
        let bucket = output[0];
        assert!(bucket.complete);
        assert!(!bucket.is_partial());
        assert_eq!(bucket.source_count, FIFTEEN_MINUTE_CANDLES_PER_HOUR);
        assert_eq!(bucket.expected_count, 4);
        assert_eq!(bucket.candle.open_time_ms, 0);
        assert_eq!(bucket.candle.close_time_ms, ONE_HOUR_MS - 1);
        assert_close(bucket.candle.open, 100.0);
        assert_close(bucket.candle.high, 120.0);
        assert_close(bucket.candle.low, 90.0);
        assert_close(bucket.candle.close, 98.0);
        assert_close(bucket.candle.volume, 100.0);
    }

    #[test]
    fn buckets_align_to_epoch_hour_not_first_candle() {
        let mut candles = vec![candle(FIFTEEN_MINUTES_MS, 10.0, 12.0, 9.0, 11.0, 1.0)];
        candles.extend(full_hour(ONE_HOUR_MS));
        let output = resample_fifteen_minutes_to_hourly(&candles);
        assert_eq!(output.len(), 2);
        assert_eq!(output[0].candle.open_time_ms, 0);
        assert!(output[0].is_partial());
        assert_eq!(output[0].source_count, 1);
        assert_eq!(output[1].candle.open_time_ms, ONE_HOUR_MS);
        assert!(output[1].complete);
    }

    #[test]
    fn partial_bucket_flagged_and_dropped_in_complete_only_mode() {
        let mut candles = full_hour(0);
        candles.truncate(3);
        let kept = resample_fifteen_minutes_to_hourly(&candles);
        assert_eq!(kept.len(), 1);
        assert!(!kept[0].complete);
        assert_eq!(kept[0].source_count, 3);

        let dropped = resample_fifteen_minutes_to_hourly_complete_only(&candles);
        assert!(dropped.is_empty());
    }

    #[test]
    fn gap_inside_hour_makes_bucket_incomplete() {
        let mut candles = full_hour(0);
        candles.remove(1);
        candles.push(candle(ONE_HOUR_MS, 50.0, 55.0, 49.0, 54.0, 5.0));
        let (output, report) =
            resample_with_report(&candles, ResampleConfig::fifteen_minutes_to_hourly());
        assert_eq!(output.len(), 2);
        assert!(!output[0].complete);
        assert_eq!(report.input_count, 4);
        assert_eq!(report.output_count, 2);
        assert_eq!(report.complete_count, 0);
        assert_eq!(report.incomplete_count, 2);
    }

    #[test]
    fn empty_and_invalid_input_never_panics() {
        let empty = resample_fifteen_minutes_to_hourly(&[]);
        assert!(empty.is_empty());

        let bad = vec![
            candle(0, f64::NAN, 1.0, 0.5, 0.9, 1.0),
            candle(FIFTEEN_MINUTES_MS, 10.0, 9.0, 11.0, 10.0, 1.0),
            candle(2 * FIFTEEN_MINUTES_MS, 10.0, 12.0, 9.0, 11.0, -1.0),
            candle(3 * FIFTEEN_MINUTES_MS, 10.0, 12.0, 9.0, 11.0, 2.0),
        ];
        let (output, report) =
            resample_with_report(&bad, ResampleConfig::fifteen_minutes_to_hourly());
        assert_eq!(report.skipped_invalid, 3);
        assert_eq!(output.len(), 1);
        assert_eq!(output[0].source_count, 1);
        assert_close(output[0].candle.volume, 2.0);
    }

    #[test]
    fn out_of_order_and_duplicate_candles_are_normalised() {
        let mut candles = full_hour(0);
        candles.reverse();
        candles.push(candle(0, 999.0, 999.0, 999.0, 999.0, 999.0));
        let (output, report) =
            resample_with_report(&candles, ResampleConfig::fifteen_minutes_to_hourly());
        assert_eq!(output.len(), 1);
        assert!(output[0].complete);
        assert_eq!(report.duplicate_count, 1);
        assert_close(output[0].candle.open, 100.0);
        assert_close(output[0].candle.close, 98.0);
    }

    #[test]
    fn invalid_configuration_yields_empty_output() {
        let candles = full_hour(0);
        let bad_configs = [
            ResampleConfig::new(0, FIFTEEN_MINUTES_MS),
            ResampleConfig::new(ONE_HOUR_MS, 0),
            ResampleConfig::new(ONE_HOUR_MS, 7 * 60 * 1000),
            ResampleConfig::new(-ONE_HOUR_MS, FIFTEEN_MINUTES_MS),
        ];
        for config in bad_configs {
            assert!(!config.is_valid());
            let (output, report) = resample_with_report(&candles, config);
            assert!(output.is_empty());
            assert_eq!(report.skipped_invalid, candles.len());
        }
        assert!(ResampleConfig::default().is_valid());
        assert_eq!(
            ResampleConfig::default().expected_per_bucket(),
            Some(FIFTEEN_MINUTE_CANDLES_PER_HOUR)
        );
    }

    #[test]
    fn bucket_alignment_handles_negative_timestamps() {
        assert_eq!(bucket_start_ms(0, ONE_HOUR_MS), Some(0));
        assert_eq!(
            bucket_start_ms(ONE_HOUR_MS + 1, ONE_HOUR_MS),
            Some(ONE_HOUR_MS)
        );
        assert_eq!(bucket_start_ms(-1, ONE_HOUR_MS), Some(-ONE_HOUR_MS));
        assert_eq!(bucket_start_ms(123, 0), None);
        assert!(is_bucket_aligned(2 * ONE_HOUR_MS, ONE_HOUR_MS));
        assert!(!is_bucket_aligned(2 * ONE_HOUR_MS + 1, ONE_HOUR_MS));
        assert!(!is_bucket_aligned(0, 0));
    }

    #[test]
    fn missing_hourly_buckets_are_listed() {
        let mut candles = full_hour(0);
        candles.extend(full_hour(3 * ONE_HOUR_MS));
        let output = resample_fifteen_minutes_to_hourly(&candles);
        assert_eq!(output.len(), 2);
        assert_eq!(
            missing_hourly_bucket_starts(&output),
            vec![ONE_HOUR_MS, 2 * ONE_HOUR_MS]
        );
        assert!(missing_hourly_bucket_starts(&output[..1]).is_empty());
        assert!(missing_bucket_starts(&output, 0).is_empty());
    }
}
