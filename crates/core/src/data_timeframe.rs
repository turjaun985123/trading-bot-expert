//! Candle timeframe definitions and timestamp alignment.
//!
//! A [`Timeframe`] is the fixed length of one bar/candle. This module is
//! deliberately market-agnostic: it knows nothing about any exchange, only
//! about durations and where bar boundaries fall in Unix time (seconds,
//! UTC). The supported set mirrors the intervals commonly offered for
//! spot crypto candles (1 minute through 1 week) without depending on any
//! venue-specific types.
//!
//! Alignment rules:
//! - Sub-daily and daily timeframes align to the Unix epoch, which for
//!   `1d` means midnight UTC and for intraday bars means boundaries such
//!   as `:00`, `:15`, `:30`, `:45` for `15m`.
//! - `3d` aligns to the Unix epoch (1970-01-01), so its boundaries drift
//!   against calendar weeks and months, matching epoch-based venues.
//! - `1w` aligns to Monday 00:00 UTC rather than the epoch (a Thursday),
//!   which is the convention most charting tools use for weekly bars.
//!
//! Calendar months are intentionally not represented: a month has no
//! fixed length in seconds, so it cannot share this arithmetic honestly.
//! All arithmetic that can overflow is checked and returns `Option`.

use std::fmt;
use std::str::FromStr;

/// Seconds in one minute.
pub const SECONDS_PER_MINUTE: u64 = 60;
/// Seconds in one hour.
pub const SECONDS_PER_HOUR: u64 = 3_600;
/// Seconds in one day.
pub const SECONDS_PER_DAY: u64 = 86_400;
/// Seconds in one week.
pub const SECONDS_PER_WEEK: u64 = 604_800;

/// Offset of the first Monday after the Unix epoch (1970-01-05 00:00 UTC),
/// used as the alignment anchor for weekly bars.
pub const MONDAY_EPOCH_OFFSET_SECS: i64 = 4 * 86_400;

/// A fixed-length candle timeframe.
///
/// Variants are declared in ascending order of duration, so the derived
/// `Ord` compares timeframes by length: `Timeframe::M1 < Timeframe::H1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Timeframe {
    /// 1 minute.
    M1,
    /// 3 minutes.
    M3,
    /// 5 minutes.
    M5,
    /// 15 minutes.
    M15,
    /// 30 minutes.
    M30,
    /// 1 hour.
    H1,
    /// 2 hours.
    H2,
    /// 4 hours.
    H4,
    /// 6 hours.
    H6,
    /// 8 hours.
    H8,
    /// 12 hours.
    H12,
    /// 1 day.
    D1,
    /// 3 days.
    D3,
    /// 1 week (Monday-aligned, UTC).
    W1,
}

impl Default for Timeframe {
    /// The default timeframe is 15 minutes, a common intraday choice.
    fn default() -> Self {
        Timeframe::M15
    }
}

impl Timeframe {
    /// Every supported timeframe, in ascending order of duration.
    pub const ALL: [Timeframe; 14] = [
        Timeframe::M1,
        Timeframe::M3,
        Timeframe::M5,
        Timeframe::M15,
        Timeframe::M30,
        Timeframe::H1,
        Timeframe::H2,
        Timeframe::H4,
        Timeframe::H6,
        Timeframe::H8,
        Timeframe::H12,
        Timeframe::D1,
        Timeframe::D3,
        Timeframe::W1,
    ];

    /// Every supported timeframe, in ascending order of duration.
    pub fn all() -> &'static [Timeframe] {
        &Self::ALL
    }

    /// Length of one bar in seconds.
    pub fn seconds(self) -> u64 {
        match self {
            Timeframe::M1 => SECONDS_PER_MINUTE,
            Timeframe::M3 => 3 * SECONDS_PER_MINUTE,
            Timeframe::M5 => 5 * SECONDS_PER_MINUTE,
            Timeframe::M15 => 15 * SECONDS_PER_MINUTE,
            Timeframe::M30 => 30 * SECONDS_PER_MINUTE,
            Timeframe::H1 => SECONDS_PER_HOUR,
            Timeframe::H2 => 2 * SECONDS_PER_HOUR,
            Timeframe::H4 => 4 * SECONDS_PER_HOUR,
            Timeframe::H6 => 6 * SECONDS_PER_HOUR,
            Timeframe::H8 => 8 * SECONDS_PER_HOUR,
            Timeframe::H12 => 12 * SECONDS_PER_HOUR,
            Timeframe::D1 => SECONDS_PER_DAY,
            Timeframe::D3 => 3 * SECONDS_PER_DAY,
            Timeframe::W1 => SECONDS_PER_WEEK,
        }
    }

    /// Length of one bar in milliseconds.
    pub fn millis(self) -> u64 {
        // The longest timeframe is one week, so this cannot overflow.
        self.seconds() * 1_000
    }

    /// Length of one bar as a signed number of seconds.
    pub fn seconds_i64(self) -> i64 {
        // Every timeframe is far shorter than `i64::MAX` seconds.
        self.seconds() as i64
    }

    /// Length of one bar in whole minutes.
    pub fn minutes(self) -> u64 {
        self.seconds() / SECONDS_PER_MINUTE
    }

    /// Length of one bar as a [`std::time::Duration`].
    pub fn duration(self) -> std::time::Duration {
        std::time::Duration::from_secs(self.seconds())
    }

    /// Short canonical label such as `"15m"`, `"4h"`, `"1d"` or `"1w"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Timeframe::M1 => "1m",
            Timeframe::M3 => "3m",
            Timeframe::M5 => "5m",
            Timeframe::M15 => "15m",
            Timeframe::M30 => "30m",
            Timeframe::H1 => "1h",
            Timeframe::H2 => "2h",
            Timeframe::H4 => "4h",
            Timeframe::H6 => "6h",
            Timeframe::H8 => "8h",
            Timeframe::H12 => "12h",
            Timeframe::D1 => "1d",
            Timeframe::D3 => "3d",
            Timeframe::W1 => "1w",
        }
    }

    /// Human-readable label such as `"15 minutes"` or `"1 week"`.
    pub fn label(self) -> &'static str {
        match self {
            Timeframe::M1 => "1 minute",
            Timeframe::M3 => "3 minutes",
            Timeframe::M5 => "5 minutes",
            Timeframe::M15 => "15 minutes",
            Timeframe::M30 => "30 minutes",
            Timeframe::H1 => "1 hour",
            Timeframe::H2 => "2 hours",
            Timeframe::H4 => "4 hours",
            Timeframe::H6 => "6 hours",
            Timeframe::H8 => "8 hours",
            Timeframe::H12 => "12 hours",
            Timeframe::D1 => "1 day",
            Timeframe::D3 => "3 days",
            Timeframe::W1 => "1 week",
        }
    }

    /// Parses a timeframe from its canonical label or a common alias.
    ///
    /// Accepted forms include `"15m"`, `"15min"`, `"4h"`, `"4hr"`,
    /// `"1d"`, `"1day"`, `"1w"` and `"1week"`. Surrounding whitespace is
    /// ignored and matching is case-insensitive, except that `"1M"` is
    /// rejected rather than guessed at: on some venues it means one
    /// month, which this type does not represent. Returns `None` for
    /// empty, malformed or unsupported input; never panics.
    pub fn parse(text: &str) -> Option<Timeframe> {
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed == "1M" {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();
        let normalized = match lower.as_str() {
            "1min" => "1m",
            "3min" => "3m",
            "5min" => "5m",
            "15min" => "15m",
            "30min" => "30m",
            "1hr" | "1hour" => "1h",
            "2hr" | "2hours" => "2h",
            "4hr" | "4hours" => "4h",
            "6hr" | "6hours" => "6h",
            "8hr" | "8hours" => "8h",
            "12hr" | "12hours" => "12h",
            "1day" => "1d",
            "3days" => "3d",
            "1week" => "1w",
            other => other,
        };
        Self::ALL
            .iter()
            .copied()
            .find(|tf| tf.as_str() == normalized)
    }

    /// The timeframe whose length is exactly `seconds`, if one exists.
    pub fn from_seconds(seconds: u64) -> Option<Timeframe> {
        Self::ALL.iter().copied().find(|tf| tf.seconds() == seconds)
    }

    /// The timeframe whose length is exactly `minutes`, if one exists.
    pub fn from_minutes(minutes: u64) -> Option<Timeframe> {
        minutes
            .checked_mul(SECONDS_PER_MINUTE)
            .and_then(Self::from_seconds)
    }

    /// True for timeframes shorter than one day.
    pub fn is_intraday(self) -> bool {
        self.seconds() < SECONDS_PER_DAY
    }

    /// True for the daily and longer timeframes (`1d`, `3d`, `1w`).
    pub fn is_daily_or_longer(self) -> bool {
        self.seconds() >= SECONDS_PER_DAY
    }

    /// How many bars of this timeframe fit in one day, when it divides a
    /// day exactly. Returns `None` for `3d` and `1w`.
    pub fn bars_per_day(self) -> Option<u64> {
        let secs = self.seconds();
        if SECONDS_PER_DAY.is_multiple_of(secs) {
            Some(SECONDS_PER_DAY / secs)
        } else {
            None
        }
    }

    /// How many bars of this timeframe fit in one week, when it divides a
    /// week exactly. Returns `None` for `3d`, whose epoch-aligned
    /// boundaries do not tile a Monday-aligned week.
    pub fn bars_per_week(self) -> Option<u64> {
        if self == Timeframe::D3 {
            return None;
        }
        let secs = self.seconds();
        if SECONDS_PER_WEEK.is_multiple_of(secs) {
            Some(SECONDS_PER_WEEK / secs)
        } else {
            None
        }
    }

    /// True when bars of `self` tile bars of `other` exactly, i.e. this
    /// timeframe can be resampled up into `other` without partial bars.
    ///
    /// Duration divisibility is necessary but, for `3d` into `1w`, not
    /// sufficient because their alignment anchors differ; that pair is
    /// reported as not tiling.
    pub fn tiles_into(self, other: Timeframe) -> bool {
        if self.seconds() > other.seconds() {
            return false;
        }
        if self == Timeframe::D3 && other == Timeframe::W1 {
            return false;
        }
        other.seconds().is_multiple_of(self.seconds())
    }

    /// Number of `self` bars inside one `other` bar, when they tile.
    pub fn bars_per(self, other: Timeframe) -> Option<u64> {
        if self.tiles_into(other) {
            Some(other.seconds() / self.seconds())
        } else {
            None
        }
    }

    /// The next longer timeframe, or `None` for `1w`.
    pub fn next_longer(self) -> Option<Timeframe> {
        let index = Self::ALL.iter().position(|tf| *tf == self)?;
        Self::ALL.get(index + 1).copied()
    }

    /// The next shorter timeframe, or `None` for `1m`.
    pub fn next_shorter(self) -> Option<Timeframe> {
        let index = Self::ALL.iter().position(|tf| *tf == self)?;
        index.checked_sub(1).and_then(|i| Self::ALL.get(i).copied())
    }

    /// Alignment anchor in Unix seconds: boundaries are
    /// `anchor + k * seconds` for integer `k`. Zero (the epoch) for
    /// everything except `1w`, which anchors on Monday 00:00 UTC.
    pub fn alignment_offset_secs(self) -> i64 {
        match self {
            Timeframe::W1 => MONDAY_EPOCH_OFFSET_SECS,
            _ => 0,
        }
    }

    /// Start of the bar containing `timestamp_secs`, or `None` if that
    /// start would fall outside the `i64` range (only possible within
    /// one bar of `i64::MIN`).
    pub fn align_down_checked(self, timestamp_secs: i64) -> Option<i64> {
        let offset = self.alignment_offset_secs();
        let shifted = timestamp_secs.checked_sub(offset)?;
        let bucket = shifted.div_euclid(self.seconds_i64());
        bucket
            .checked_mul(self.seconds_i64())
            .and_then(|s| s.checked_add(offset))
    }

    /// Start of the bar containing `timestamp_secs`.
    ///
    /// Saturates to `i64::MIN` in the one case where the true start is
    /// unrepresentable; use [`Timeframe::align_down_checked`] to detect
    /// that instead. Handles negative (pre-1970) timestamps correctly.
    pub fn align_down(self, timestamp_secs: i64) -> i64 {
        self.align_down_checked(timestamp_secs).unwrap_or(i64::MIN)
    }

    /// Smallest bar boundary at or after `timestamp_secs`, or `None` on
    /// overflow near `i64::MAX`.
    pub fn align_up_checked(self, timestamp_secs: i64) -> Option<i64> {
        let down = self.align_down_checked(timestamp_secs)?;
        if down == timestamp_secs {
            Some(timestamp_secs)
        } else {
            down.checked_add(self.seconds_i64())
        }
    }

    /// Smallest bar boundary at or after `timestamp_secs`, saturating to
    /// `i64::MAX` on overflow.
    pub fn align_up(self, timestamp_secs: i64) -> i64 {
        self.align_up_checked(timestamp_secs).unwrap_or(i64::MAX)
    }

    /// True when `timestamp_secs` falls exactly on a bar boundary.
    pub fn is_aligned(self, timestamp_secs: i64) -> bool {
        match timestamp_secs.checked_sub(self.alignment_offset_secs()) {
            Some(shifted) => shifted.rem_euclid(self.seconds_i64()) == 0,
            None => false,
        }
    }

    /// First bar boundary strictly after `timestamp_secs`, or `None` on
    /// overflow near `i64::MAX`.
    pub fn next_boundary_checked(self, timestamp_secs: i64) -> Option<i64> {
        self.align_down_checked(timestamp_secs)?
            .checked_add(self.seconds_i64())
    }

    /// First bar boundary strictly after `timestamp_secs`, saturating to
    /// `i64::MAX` on overflow.
    pub fn next_boundary(self, timestamp_secs: i64) -> i64 {
        self.next_boundary_checked(timestamp_secs)
            .unwrap_or(i64::MAX)
    }

    /// Last bar boundary strictly before `timestamp_secs`, or `None` on
    /// underflow near `i64::MIN`.
    pub fn prev_boundary_checked(self, timestamp_secs: i64) -> Option<i64> {
        let down = self.align_down_checked(timestamp_secs)?;
        if down == timestamp_secs {
            down.checked_sub(self.seconds_i64())
        } else {
            Some(down)
        }
    }

    /// Last bar boundary strictly before `timestamp_secs`, saturating to
    /// `i64::MIN` on underflow.
    pub fn prev_boundary(self, timestamp_secs: i64) -> i64 {
        self.prev_boundary_checked(timestamp_secs)
            .unwrap_or(i64::MIN)
    }

    /// Index of the bar containing `timestamp_secs`, counting from the
    /// alignment anchor. Consecutive bars differ by exactly one, and
    /// [`Timeframe::bucket_start`] inverts this for in-range indices.
    pub fn bucket_index(self, timestamp_secs: i64) -> i64 {
        let shifted = timestamp_secs.saturating_sub(self.alignment_offset_secs());
        shifted.div_euclid(self.seconds_i64())
    }

    /// Start timestamp of the bar with the given index, or `None` if it
    /// falls outside the `i64` range.
    pub fn bucket_start(self, index: i64) -> Option<i64> {
        let offset = self.alignment_offset_secs();
        index
            .checked_mul(self.seconds_i64())
            .and_then(|s| s.checked_add(offset))
    }

    /// End (exclusive) of the bar starting at `bar_start_secs`, or `None`
    /// on overflow. The bar covers `[start, end)`.
    pub fn bar_end_checked(self, bar_start_secs: i64) -> Option<i64> {
        bar_start_secs.checked_add(self.seconds_i64())
    }

    /// True when `timestamp_secs` lies in the bar starting at
    /// `bar_start_secs`, i.e. `bar_start <= timestamp < bar_start + len`.
    pub fn bar_contains(self, bar_start_secs: i64, timestamp_secs: i64) -> bool {
        match timestamp_secs.checked_sub(bar_start_secs) {
            Some(delta) => delta >= 0 && delta < self.seconds_i64(),
            None => false,
        }
    }

    /// `timestamp_secs` shifted by `bars` bars (negative moves back), or
    /// `None` on overflow. The result keeps the same offset within its
    /// bar as the input.
    pub fn add_bars(self, timestamp_secs: i64, bars: i64) -> Option<i64> {
        bars.checked_mul(self.seconds_i64())
            .and_then(|d| timestamp_secs.checked_add(d))
    }

    /// Number of whole bars between the bars containing `start_secs` and
    /// `end_secs`: `bucket_index(end) - bucket_index(start)`. Zero when
    /// both fall in the same bar, negative when `end` precedes `start`.
    /// Saturates rather than overflowing on extreme inputs.
    pub fn bars_between(self, start_secs: i64, end_secs: i64) -> i64 {
        self.bucket_index(end_secs)
            .saturating_sub(self.bucket_index(start_secs))
    }

    /// Seconds from `timestamp_secs` to the end of its bar, in
    /// `1..=seconds`. A timestamp exactly on a boundary has a full bar
    /// remaining.
    pub fn secs_until_bar_end(self, timestamp_secs: i64) -> u64 {
        let shifted = timestamp_secs.saturating_sub(self.alignment_offset_secs());
        let within = shifted.rem_euclid(self.seconds_i64());
        (self.seconds_i64() - within) as u64
    }

    /// Seconds from the start of its bar to `timestamp_secs`, in
    /// `0..seconds`.
    pub fn secs_into_bar(self, timestamp_secs: i64) -> u64 {
        let shifted = timestamp_secs.saturating_sub(self.alignment_offset_secs());
        shifted.rem_euclid(self.seconds_i64()) as u64
    }

    /// Aligns a millisecond timestamp down to its bar start, in
    /// milliseconds. Negative inputs floor correctly. Saturates at the
    /// extremes instead of overflowing.
    pub fn align_down_millis(self, timestamp_millis: i64) -> i64 {
        let offset_millis = self.alignment_offset_secs().saturating_mul(1_000);
        let bar_millis = self.millis() as i64;
        let shifted = timestamp_millis.saturating_sub(offset_millis);
        shifted
            .div_euclid(bar_millis)
            .saturating_mul(bar_millis)
            .saturating_add(offset_millis)
    }
}

impl fmt::Display for Timeframe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error returned when a string is not a recognised timeframe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeframeParseError {
    /// The offending input, kept for diagnostics.
    pub input: String,
}

impl fmt::Display for TimeframeParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown timeframe: {:?}", self.input)
    }
}

impl std::error::Error for TimeframeParseError {}

impl FromStr for Timeframe {
    type Err = TimeframeParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Timeframe::parse(text).ok_or_else(|| TimeframeParseError {
            input: text.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_ascending_and_consistent() {
        let mut previous = 0;
        for tf in Timeframe::all() {
            assert!(tf.seconds() > previous, "{tf} out of order");
            previous = tf.seconds();
            assert_eq!(tf.millis(), tf.seconds() * 1_000);
            assert_eq!(tf.minutes() * 60, tf.seconds());
            assert_eq!(tf.duration().as_secs(), tf.seconds());
            assert_eq!(Timeframe::from_seconds(tf.seconds()), Some(*tf));
            assert_eq!(Timeframe::from_minutes(tf.minutes()), Some(*tf));
        }
        assert_eq!(Timeframe::M15.seconds(), 900);
        assert_eq!(Timeframe::H4.seconds(), 14_400);
        assert_eq!(Timeframe::W1.seconds(), 604_800);
        assert_eq!(Timeframe::from_seconds(0), None);
        assert_eq!(Timeframe::from_seconds(61), None);
        assert_eq!(Timeframe::from_minutes(u64::MAX), None);
    }

    #[test]
    fn labels_round_trip_through_parse() {
        for tf in Timeframe::all() {
            assert_eq!(Timeframe::parse(tf.as_str()), Some(*tf));
            assert_eq!(tf.to_string(), tf.as_str());
            let parsed: Timeframe = tf.as_str().parse().expect("canonical label parses");
            assert_eq!(parsed, *tf);
        }
        assert_eq!(Timeframe::parse(" 15min "), Some(Timeframe::M15));
        assert_eq!(Timeframe::parse("4H"), Some(Timeframe::H4));
        assert_eq!(Timeframe::parse("1week"), Some(Timeframe::W1));
        assert_eq!(Timeframe::parse(""), None);
        assert_eq!(Timeframe::parse("   "), None);
        assert_eq!(Timeframe::parse("7m"), None);
        assert_eq!(Timeframe::parse("1M"), None);
        assert_eq!(Timeframe::parse("abc"), None);
        assert!("nope".parse::<Timeframe>().is_err());
    }

    #[test]
    fn intraday_alignment_floors_to_boundary() {
        // 2024-01-01T10:37:42Z is 1_704_105_462; its 15m bar starts at
        // 10:30:00Z, which is 1_704_105_000.
        let ts = 1_704_105_462;
        assert_eq!(Timeframe::M15.align_down(ts), 1_704_105_000);
        assert_eq!(Timeframe::M15.align_up(ts), 1_704_105_900);
        assert_eq!(Timeframe::M15.next_boundary(ts), 1_704_105_900);
        assert_eq!(Timeframe::M15.prev_boundary(ts), 1_704_105_000);
        assert!(Timeframe::M15.is_aligned(1_704_105_000));
        assert!(!Timeframe::M15.is_aligned(ts));
        assert_eq!(Timeframe::M15.secs_into_bar(ts), 462);
        assert_eq!(Timeframe::M15.secs_until_bar_end(ts), 438);
        // On a boundary, align_up is the identity but next/prev step a bar.
        let boundary = 1_704_105_000;
        assert_eq!(Timeframe::M15.align_up(boundary), boundary);
        assert_eq!(Timeframe::M15.next_boundary(boundary), boundary + 900);
        assert_eq!(Timeframe::M15.prev_boundary(boundary), boundary - 900);
        assert_eq!(Timeframe::M15.secs_into_bar(boundary), 0);
        assert_eq!(Timeframe::M15.secs_until_bar_end(boundary), 900);
    }

    #[test]
    fn daily_and_weekly_alignment_use_utc_midnight_and_monday() {
        // 2024-01-03T12:00:00Z (a Wednesday) is 1_704_283_200.
        let wednesday_noon = 1_704_283_200;
        // Daily bar starts 2024-01-03T00:00:00Z.
        assert_eq!(Timeframe::D1.align_down(wednesday_noon), 1_704_240_000);
        // Weekly bar starts Monday 2024-01-01T00:00:00Z.
        assert_eq!(Timeframe::W1.align_down(wednesday_noon), 1_704_067_200);
        assert!(Timeframe::W1.is_aligned(1_704_067_200));
        assert!(!Timeframe::W1.is_aligned(0));
        // The epoch itself (Thursday) belongs to the week starting
        // Monday 1969-12-29, three days before the epoch.
        assert_eq!(Timeframe::W1.align_down(0), -3 * 86_400);
        assert_eq!(Timeframe::W1.alignment_offset_secs(), 345_600);
        assert_eq!(Timeframe::D1.alignment_offset_secs(), 0);
    }

    #[test]
    fn negative_timestamps_floor_instead_of_truncating() {
        assert_eq!(Timeframe::H1.align_down(-1), -3_600);
        assert_eq!(Timeframe::H1.align_up(-1), 0);
        assert_eq!(Timeframe::H1.bucket_index(-1), -1);
        assert_eq!(Timeframe::H1.bucket_index(0), 0);
        assert_eq!(Timeframe::H1.secs_into_bar(-1), 3_599);
        assert_eq!(Timeframe::M1.align_down_millis(-1), -60_000);
        let aligned_millis = Timeframe::M15.align_down_millis(1_704_105_462_789);
        assert_eq!(aligned_millis, 1_704_105_000_000);
    }

    #[test]
    fn bucket_index_and_start_are_inverses() {
        for tf in Timeframe::all() {
            for ts in [0_i64, 1, 86_399, 1_704_105_462, -1, -604_800] {
                let index = tf.bucket_index(ts);
                let start = tf.bucket_start(index).expect("in-range bucket");
                assert_eq!(start, tf.align_down(ts), "{tf} at {ts}");
                assert!(tf.bar_contains(start, ts), "{tf} at {ts}");
                assert_eq!(tf.bar_end_checked(start), Some(start + tf.seconds_i64()));
            }
        }
        assert_eq!(Timeframe::H1.bucket_start(i64::MAX), None);
        assert_eq!(Timeframe::H1.bucket_start(i64::MIN), None);
    }

    #[test]
    fn bar_arithmetic_and_tiling() {
        let start = 1_704_105_000;
        assert_eq!(Timeframe::M15.add_bars(start, 4), Some(1_704_108_600));
        assert_eq!(Timeframe::M15.add_bars(start, -1), Some(1_704_104_100));
        assert_eq!(Timeframe::W1.add_bars(i64::MAX, 1), None);
        assert_eq!(Timeframe::M15.bars_between(0, 3_600), 4);
        assert_eq!(Timeframe::M15.bars_between(3_600, 0), -4);
        assert_eq!(Timeframe::M15.bars_between(100, 800), 0);

        assert_eq!(Timeframe::M15.bars_per_day(), Some(96));
        assert_eq!(Timeframe::H4.bars_per_day(), Some(6));
        assert_eq!(Timeframe::D3.bars_per_day(), None);
        assert_eq!(Timeframe::W1.bars_per_day(), None);
        assert_eq!(Timeframe::D1.bars_per_week(), Some(7));
        assert_eq!(Timeframe::D3.bars_per_week(), None);

        assert!(Timeframe::M15.tiles_into(Timeframe::H1));
        assert_eq!(Timeframe::M15.bars_per(Timeframe::H1), Some(4));
        assert!(!Timeframe::H1.tiles_into(Timeframe::M15));
        assert!(!Timeframe::M3.tiles_into(Timeframe::M5));
        assert_eq!(Timeframe::M3.bars_per(Timeframe::M5), None);
        assert!(!Timeframe::D3.tiles_into(Timeframe::W1));
        assert!(Timeframe::D1.tiles_into(Timeframe::W1));
    }

    #[test]
    fn ordering_neighbours_and_classification() {
        assert!(Timeframe::M1 < Timeframe::M15);
        assert!(Timeframe::D1 < Timeframe::W1);
        assert_eq!(Timeframe::default(), Timeframe::M15);
        assert_eq!(Timeframe::M15.next_longer(), Some(Timeframe::M30));
        assert_eq!(Timeframe::W1.next_longer(), None);
        assert_eq!(Timeframe::M15.next_shorter(), Some(Timeframe::M5));
        assert_eq!(Timeframe::M1.next_shorter(), None);
        assert!(Timeframe::H12.is_intraday());
        assert!(!Timeframe::D1.is_intraday());
        assert!(Timeframe::D1.is_daily_or_longer());
        assert_eq!(Timeframe::H1.label(), "1 hour");
        assert_eq!(Timeframe::M15.label(), "15 minutes");
    }

    #[test]
    fn extreme_timestamps_do_not_panic() {
        for tf in Timeframe::all() {
            let _ = tf.align_down(i64::MIN);
            let _ = tf.align_up(i64::MAX);
            let _ = tf.next_boundary(i64::MAX);
            let _ = tf.prev_boundary(i64::MIN);
            let _ = tf.bucket_index(i64::MIN);
            let _ = tf.bars_between(i64::MIN, i64::MAX);
            let _ = tf.align_down_millis(i64::MIN);
            let _ = tf.align_down_millis(i64::MAX);
            assert!(tf.secs_into_bar(i64::MIN) < tf.seconds());
            assert!(tf.secs_until_bar_end(i64::MAX) >= 1);
        }
        assert_eq!(Timeframe::H1.align_up(i64::MAX), i64::MAX);
        assert_eq!(Timeframe::H1.next_boundary(i64::MAX), i64::MAX);
        assert!(!Timeframe::H1.bar_contains(i64::MIN, i64::MAX));
        assert!(Timeframe::H1.bar_contains(0, 0));
        assert!(!Timeframe::H1.bar_contains(0, 3_600));
    }
}
