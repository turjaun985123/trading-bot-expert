//! Binance Spot kline interval strings: validation and mapping.
//!
//! Binance encodes a kline (candlestick) interval as a short, case-sensitive
//! string such as `"1m"` (one minute), `"1h"` (one hour), or `"1M"` (one
//! calendar month). Case matters: `"1m"` and `"1M"` are different intervals,
//! and strings Binance does not list (for example `"7m"`, `"2d"`, or `"1y"`)
//! are rejected by the API even though they look plausible.
//!
//! This module is a standalone, std-only mapping between those wire strings
//! and a typed [`BnInterval`]. It performs no network calls, holds no API
//! keys, and contains no endpoint URLs; it only validates and converts
//! values a caller already has. The accepted set follows the Binance Spot
//! kline interval list, which is the same on testnet and production, so
//! testnet-only callers can rely on it without touching live trading.
//!
//! Fixed-length intervals expose an exact duration. The calendar month
//! (`"1M"`) has no fixed length, so its duration accessors return `None`
//! rather than inventing a 30-day approximation that would silently corrupt
//! candle-boundary arithmetic.

use std::fmt;
use std::str::FromStr;

/// A Binance Spot kline interval.
///
/// Variants are declared in ascending nominal length order, with the
/// calendar month last because its real length varies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BnInterval {
    /// `"1s"` — one second.
    OneSecond,
    /// `"1m"` — one minute.
    OneMinute,
    /// `"3m"` — three minutes.
    ThreeMinutes,
    /// `"5m"` — five minutes.
    FiveMinutes,
    /// `"15m"` — fifteen minutes.
    FifteenMinutes,
    /// `"30m"` — thirty minutes.
    ThirtyMinutes,
    /// `"1h"` — one hour.
    OneHour,
    /// `"2h"` — two hours.
    TwoHours,
    /// `"4h"` — four hours.
    FourHours,
    /// `"6h"` — six hours.
    SixHours,
    /// `"8h"` — eight hours.
    EightHours,
    /// `"12h"` — twelve hours.
    TwelveHours,
    /// `"1d"` — one day.
    OneDay,
    /// `"3d"` — three days.
    ThreeDays,
    /// `"1w"` — one week.
    OneWeek,
    /// `"1M"` — one calendar month (variable length).
    OneMonth,
}

/// Why an interval string was rejected.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BnIntervalError {
    /// The input was empty or only whitespace.
    Empty,
    /// The input is not one of the interval strings Binance accepts.
    /// Carries the offending input verbatim for diagnostics.
    Invalid(String),
}

impl fmt::Display for BnIntervalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BnIntervalError::Empty => write!(f, "kline interval string is empty"),
            BnIntervalError::Invalid(input) => {
                write!(f, "invalid Binance kline interval: {input:?}")
            }
        }
    }
}

impl std::error::Error for BnIntervalError {}

impl BnInterval {
    /// Every interval Binance Spot accepts, in ascending nominal order.
    pub const ALL: [BnInterval; 16] = [
        BnInterval::OneSecond,
        BnInterval::OneMinute,
        BnInterval::ThreeMinutes,
        BnInterval::FiveMinutes,
        BnInterval::FifteenMinutes,
        BnInterval::ThirtyMinutes,
        BnInterval::OneHour,
        BnInterval::TwoHours,
        BnInterval::FourHours,
        BnInterval::SixHours,
        BnInterval::EightHours,
        BnInterval::TwelveHours,
        BnInterval::OneDay,
        BnInterval::ThreeDays,
        BnInterval::OneWeek,
        BnInterval::OneMonth,
    ];

    /// The exact wire string Binance expects, e.g. `"15m"` or `"1M"`.
    pub fn as_str(self) -> &'static str {
        match self {
            BnInterval::OneSecond => "1s",
            BnInterval::OneMinute => "1m",
            BnInterval::ThreeMinutes => "3m",
            BnInterval::FiveMinutes => "5m",
            BnInterval::FifteenMinutes => "15m",
            BnInterval::ThirtyMinutes => "30m",
            BnInterval::OneHour => "1h",
            BnInterval::TwoHours => "2h",
            BnInterval::FourHours => "4h",
            BnInterval::SixHours => "6h",
            BnInterval::EightHours => "8h",
            BnInterval::TwelveHours => "12h",
            BnInterval::OneDay => "1d",
            BnInterval::ThreeDays => "3d",
            BnInterval::OneWeek => "1w",
            BnInterval::OneMonth => "1M",
        }
    }

    /// Parse a wire string into a typed interval.
    ///
    /// Matching is exact and case-sensitive after trimming surrounding
    /// whitespace, so `" 1h "` is accepted but `"1H"`, `"60m"`, and `"1min"`
    /// are not. Empty or whitespace-only input yields
    /// [`BnIntervalError::Empty`] instead of panicking.
    pub fn parse(input: &str) -> Result<BnInterval, BnIntervalError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(BnIntervalError::Empty);
        }
        BnInterval::ALL
            .iter()
            .copied()
            .find(|interval| interval.as_str() == trimmed)
            .ok_or_else(|| BnIntervalError::Invalid(input.to_string()))
    }

    /// Whether `input` is an interval string Binance accepts.
    pub fn is_valid_str(input: &str) -> bool {
        BnInterval::parse(input).is_ok()
    }

    /// Exact length in seconds, or `None` for the calendar month.
    pub fn duration_seconds(self) -> Option<u64> {
        let seconds = match self {
            BnInterval::OneSecond => 1,
            BnInterval::OneMinute => 60,
            BnInterval::ThreeMinutes => 3 * 60,
            BnInterval::FiveMinutes => 5 * 60,
            BnInterval::FifteenMinutes => 15 * 60,
            BnInterval::ThirtyMinutes => 30 * 60,
            BnInterval::OneHour => 60 * 60,
            BnInterval::TwoHours => 2 * 60 * 60,
            BnInterval::FourHours => 4 * 60 * 60,
            BnInterval::SixHours => 6 * 60 * 60,
            BnInterval::EightHours => 8 * 60 * 60,
            BnInterval::TwelveHours => 12 * 60 * 60,
            BnInterval::OneDay => 24 * 60 * 60,
            BnInterval::ThreeDays => 3 * 24 * 60 * 60,
            BnInterval::OneWeek => 7 * 24 * 60 * 60,
            BnInterval::OneMonth => return None,
        };
        Some(seconds)
    }

    /// Exact length in milliseconds, or `None` for the calendar month.
    ///
    /// Uses checked arithmetic even though every current value is far from
    /// overflow, so a future longer interval cannot wrap silently.
    pub fn duration_millis(self) -> Option<u64> {
        self.duration_seconds()?.checked_mul(1_000)
    }

    /// Whether this interval follows the calendar instead of a fixed length.
    ///
    /// Only [`BnInterval::OneMonth`] is calendar-based; callers doing
    /// candle-boundary math must handle it with date arithmetic, not by
    /// adding a fixed number of milliseconds.
    pub fn is_calendar_based(self) -> bool {
        matches!(self, BnInterval::OneMonth)
    }

    /// The next longer interval Binance offers, or `None` at the top.
    ///
    /// Useful for stepping a chart or backtest up one granularity without
    /// hard-coding the ladder at call sites.
    pub fn next_longer(self) -> Option<BnInterval> {
        let index = BnInterval::ALL.iter().position(|item| *item == self)?;
        BnInterval::ALL.get(index.checked_add(1)?).copied()
    }

    /// The next shorter interval Binance offers, or `None` at the bottom.
    pub fn next_shorter(self) -> Option<BnInterval> {
        let index = BnInterval::ALL.iter().position(|item| *item == self)?;
        BnInterval::ALL.get(index.checked_sub(1)?).copied()
    }

    /// The interval whose fixed length is exactly `seconds`, if one exists.
    ///
    /// Returns `None` for lengths Binance does not offer (such as 7 minutes)
    /// and never returns the calendar month, which has no fixed length.
    pub fn from_duration_seconds(seconds: u64) -> Option<BnInterval> {
        BnInterval::ALL
            .iter()
            .copied()
            .find(|interval| interval.duration_seconds() == Some(seconds))
    }

    /// Start time (epoch milliseconds) of the candle containing `epoch_ms`,
    /// for fixed-length intervals.
    ///
    /// Binance aligns fixed intervals to UTC epoch boundaries, so this is a
    /// floor to a multiple of the interval length. Returns `None` for the
    /// calendar month and for negative timestamps, rather than guessing.
    pub fn candle_start_millis(self, epoch_ms: i64) -> Option<i64> {
        if epoch_ms < 0 {
            return None;
        }
        let width = i64::try_from(self.duration_millis()?).ok()?;
        if width <= 0 {
            return None;
        }
        epoch_ms.checked_sub(epoch_ms % width)
    }
}

impl fmt::Display for BnInterval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for BnInterval {
    type Err = BnIntervalError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        BnInterval::parse(input)
    }
}

/// Validate an interval string, returning the typed interval on success.
///
/// Free-function form of [`BnInterval::parse`] for call sites that prefer it.
pub fn validate_interval(input: &str) -> Result<BnInterval, BnIntervalError> {
    BnInterval::parse(input)
}

/// All interval wire strings Binance Spot accepts, in ascending order.
pub fn all_interval_strings() -> Vec<&'static str> {
    BnInterval::ALL
        .iter()
        .map(|interval| interval.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_interval_string() {
        let expected = [
            "1s", "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "6h", "8h", "12h", "1d", "3d",
            "1w", "1M",
        ];
        assert_eq!(all_interval_strings(), expected);
        for text in expected {
            let parsed = BnInterval::parse(text).expect("listed interval must parse");
            assert_eq!(parsed.as_str(), text);
            assert_eq!(parsed.to_string(), text);
            assert_eq!(text.parse::<BnInterval>(), Ok(parsed));
            assert!(BnInterval::is_valid_str(text));
        }
    }

    #[test]
    fn rejects_unknown_empty_and_wrong_case() {
        assert_eq!(BnInterval::parse(""), Err(BnIntervalError::Empty));
        assert_eq!(BnInterval::parse("   "), Err(BnIntervalError::Empty));
        for bad in ["7m", "2d", "1y", "1H", "1S", "60m", "1min", "m", "1", "-1h"] {
            assert!(!BnInterval::is_valid_str(bad), "{bad} must be rejected");
            assert!(matches!(
                BnInterval::parse(bad),
                Err(BnIntervalError::Invalid(_))
            ));
        }
        // Surrounding whitespace is tolerated; case still distinguishes
        // one minute from one month.
        assert_eq!(BnInterval::parse(" 1h "), Ok(BnInterval::OneHour));
        assert_eq!(BnInterval::parse("1m"), Ok(BnInterval::OneMinute));
        assert_eq!(BnInterval::parse("1M"), Ok(BnInterval::OneMonth));
    }

    #[test]
    fn durations_are_exact_and_month_is_calendar_based() {
        assert_eq!(BnInterval::OneSecond.duration_seconds(), Some(1));
        assert_eq!(BnInterval::FifteenMinutes.duration_seconds(), Some(900));
        assert_eq!(BnInterval::OneDay.duration_millis(), Some(86_400_000));
        assert_eq!(BnInterval::OneWeek.duration_seconds(), Some(604_800));
        assert_eq!(BnInterval::OneMonth.duration_seconds(), None);
        assert_eq!(BnInterval::OneMonth.duration_millis(), None);
        assert!(BnInterval::OneMonth.is_calendar_based());
        assert!(!BnInterval::OneWeek.is_calendar_based());
        assert_eq!(
            BnInterval::from_duration_seconds(3_600),
            Some(BnInterval::OneHour)
        );
        assert_eq!(BnInterval::from_duration_seconds(420), None);
        assert_eq!(BnInterval::from_duration_seconds(0), None);
    }

    #[test]
    fn ladder_and_candle_alignment_behave_at_edges() {
        assert_eq!(BnInterval::OneSecond.next_shorter(), None);
        assert_eq!(BnInterval::OneMonth.next_longer(), None);
        assert_eq!(
            BnInterval::FifteenMinutes.next_longer(),
            Some(BnInterval::ThirtyMinutes)
        );
        assert_eq!(
            BnInterval::OneHour.next_shorter(),
            Some(BnInterval::ThirtyMinutes)
        );
        // 01:23:45.678 UTC floored to the containing 15-minute candle.
        let stamp = 3_600_000 + 23 * 60_000 + 45_678;
        assert_eq!(
            BnInterval::FifteenMinutes.candle_start_millis(stamp),
            Some(3_600_000 + 15 * 60_000)
        );
        assert_eq!(BnInterval::OneHour.candle_start_millis(0), Some(0));
        assert_eq!(BnInterval::OneHour.candle_start_millis(-1), None);
        assert_eq!(BnInterval::OneMonth.candle_start_millis(stamp), None);
        assert_eq!(validate_interval("4h"), Ok(BnInterval::FourHours));
    }
}
