//! Timeframe argument parser for the Trading Bot Expert CLI.
//!
//! Parses compact timeframe strings such as `1m`, `15m`, `1h`, `4h`, `1d`,
//! `1w`, and `1M` (one month, capital `M`), as well as long forms such as
//! `15min`, `2 hours`, and `3days`. Parsing is market-agnostic and uses only
//! the standard library; no network access or credentials are involved.
//!
//! Note the case sensitivity inherited from common exchange conventions:
//! lowercase `m` means minutes while uppercase `M` means months.

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

/// Maximum accepted amount component of a timeframe.
///
/// This bound keeps duration arithmetic far from overflow while remaining
/// far larger than any timeframe a CLI user would plausibly request.
pub const MAX_AMOUNT: u64 = 1_000_000;

/// Approximate number of seconds in a month (30 days), used only for
/// duration estimates and ordering, never for calendar arithmetic.
pub const SECONDS_PER_MONTH: u64 = 30 * 24 * 60 * 60;

/// Unit component of a [`Timeframe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimeUnit {
    /// Seconds, written `s`.
    Second,
    /// Minutes, written `m` (lowercase).
    Minute,
    /// Hours, written `h`.
    Hour,
    /// Days, written `d`.
    Day,
    /// Weeks, written `w`.
    Week,
    /// Months, written `M` (uppercase).
    Month,
}

impl TimeUnit {
    /// Returns the canonical one-letter suffix for this unit.
    pub fn suffix(self) -> &'static str {
        match self {
            TimeUnit::Second => "s",
            TimeUnit::Minute => "m",
            TimeUnit::Hour => "h",
            TimeUnit::Day => "d",
            TimeUnit::Week => "w",
            TimeUnit::Month => "M",
        }
    }

    /// Returns the long English name of this unit, in singular form.
    pub fn name(self) -> &'static str {
        match self {
            TimeUnit::Second => "second",
            TimeUnit::Minute => "minute",
            TimeUnit::Hour => "hour",
            TimeUnit::Day => "day",
            TimeUnit::Week => "week",
            TimeUnit::Month => "month",
        }
    }

    /// Returns the number of seconds in one unit of this kind.
    ///
    /// Months use the 30-day approximation in [`SECONDS_PER_MONTH`].
    pub fn seconds(self) -> u64 {
        match self {
            TimeUnit::Second => 1,
            TimeUnit::Minute => 60,
            TimeUnit::Hour => 60 * 60,
            TimeUnit::Day => 24 * 60 * 60,
            TimeUnit::Week => 7 * 24 * 60 * 60,
            TimeUnit::Month => SECONDS_PER_MONTH,
        }
    }

    /// Parses a unit suffix such as `m`, `min`, `hours`, or `M`.
    ///
    /// The single letter `M` is case-sensitive and means months; every
    /// other form is matched case-insensitively.
    pub fn parse(input: &str) -> Result<Self, ParseError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(ParseError::UnknownUnit(input.to_string()));
        }
        if trimmed == "M" {
            return Ok(TimeUnit::Month);
        }
        let lower = trimmed.to_ascii_lowercase();
        match lower.as_str() {
            "s" | "sec" | "secs" | "second" | "seconds" => Ok(TimeUnit::Second),
            "m" | "min" | "mins" | "minute" | "minutes" => Ok(TimeUnit::Minute),
            "h" | "hr" | "hrs" | "hour" | "hours" => Ok(TimeUnit::Hour),
            "d" | "day" | "days" => Ok(TimeUnit::Day),
            "w" | "week" | "weeks" => Ok(TimeUnit::Week),
            "mo" | "month" | "months" => Ok(TimeUnit::Month),
            _ => Err(ParseError::UnknownUnit(input.to_string())),
        }
    }
}

impl fmt::Display for TimeUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.suffix())
    }
}

/// A parsed timeframe: a positive amount of a [`TimeUnit`], e.g. `15m`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Timeframe {
    /// Positive amount of `unit`, at most [`MAX_AMOUNT`].
    pub amount: u64,
    /// Unit the amount counts.
    pub unit: TimeUnit,
}

impl Timeframe {
    /// Creates a timeframe, rejecting zero and overly large amounts.
    pub fn new(amount: u64, unit: TimeUnit) -> Result<Self, ParseError> {
        if amount == 0 {
            return Err(ParseError::ZeroAmount);
        }
        if amount > MAX_AMOUNT {
            return Err(ParseError::AmountTooLarge(amount));
        }
        Ok(Timeframe { amount, unit })
    }

    /// Parses a timeframe string such as `15m`, `1h`, `2 days`, or `1M`.
    ///
    /// Leading and trailing whitespace is ignored, and whitespace may
    /// separate the amount from the unit. Fractional, negative, and
    /// unit-less inputs are rejected.
    pub fn parse(input: &str) -> Result<Self, ParseError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(ParseError::Empty);
        }
        let digit_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digit_len == 0 {
            return Err(ParseError::InvalidFormat(input.to_string()));
        }
        let (amount_str, unit_str) = trimmed.split_at(digit_len);
        let unit_part = unit_str.trim();
        if unit_part.is_empty() {
            return Err(ParseError::InvalidFormat(input.to_string()));
        }
        if !unit_part.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err(ParseError::InvalidFormat(input.to_string()));
        }
        let amount: u64 = amount_str
            .parse()
            .map_err(|_| ParseError::AmountTooLarge(u64::MAX))?;
        let unit = TimeUnit::parse(unit_part)?;
        Timeframe::new(amount, unit)
    }

    /// Parses a comma-separated list of timeframes, e.g. `1m,15m,1h`.
    ///
    /// Empty entries (including a wholly empty input) are rejected.
    pub fn parse_list(input: &str) -> Result<Vec<Self>, ParseError> {
        if input.trim().is_empty() {
            return Err(ParseError::Empty);
        }
        let mut frames = Vec::new();
        for entry in input.split(',') {
            if entry.trim().is_empty() {
                return Err(ParseError::InvalidFormat(input.to_string()));
            }
            frames.push(Timeframe::parse(entry)?);
        }
        Ok(frames)
    }

    /// Returns the canonical compact form, e.g. `15m` or `1M`.
    pub fn to_canonical_string(self) -> String {
        format!("{}{}", self.amount, self.unit.suffix())
    }

    /// Returns the duration in seconds, using a 30-day month.
    ///
    /// Returns `None` if the multiplication would overflow `u64`, which
    /// cannot happen for values accepted by [`Timeframe::new`] but is
    /// checked anyway because the fields are public.
    pub fn seconds(self) -> Option<u64> {
        self.amount.checked_mul(self.unit.seconds())
    }

    /// Returns the duration in milliseconds, or `None` on overflow.
    pub fn millis(self) -> Option<u64> {
        self.seconds()?.checked_mul(1_000)
    }

    /// Orders two timeframes by approximate duration in seconds.
    ///
    /// Distinct spellings of the same duration (e.g. `60m` and `1h`)
    /// compare equal here even though they are not `==`.
    pub fn cmp_by_duration(self, other: Self) -> Ordering {
        match (self.seconds(), other.seconds()) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }

    /// Returns `true` if this is a standard Binance Spot kline interval.
    ///
    /// This is a pure lookup against the documented interval set; it makes
    /// no network call and implies nothing about any live market.
    pub fn is_binance_spot_interval(self) -> bool {
        BINANCE_SPOT_INTERVALS.contains(&self)
    }

    /// Returns the default timeframe used when the user supplies none: `1h`.
    pub fn default_timeframe() -> Self {
        Timeframe {
            amount: 1,
            unit: TimeUnit::Hour,
        }
    }
}

impl fmt::Display for Timeframe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.amount, self.unit.suffix())
    }
}

impl FromStr for Timeframe {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Timeframe::parse(s)
    }
}

/// Standard Binance Spot kline intervals, in ascending duration order.
pub const BINANCE_SPOT_INTERVALS: &[Timeframe] = &[
    Timeframe {
        amount: 1,
        unit: TimeUnit::Second,
    },
    Timeframe {
        amount: 1,
        unit: TimeUnit::Minute,
    },
    Timeframe {
        amount: 3,
        unit: TimeUnit::Minute,
    },
    Timeframe {
        amount: 5,
        unit: TimeUnit::Minute,
    },
    Timeframe {
        amount: 15,
        unit: TimeUnit::Minute,
    },
    Timeframe {
        amount: 30,
        unit: TimeUnit::Minute,
    },
    Timeframe {
        amount: 1,
        unit: TimeUnit::Hour,
    },
    Timeframe {
        amount: 2,
        unit: TimeUnit::Hour,
    },
    Timeframe {
        amount: 4,
        unit: TimeUnit::Hour,
    },
    Timeframe {
        amount: 6,
        unit: TimeUnit::Hour,
    },
    Timeframe {
        amount: 8,
        unit: TimeUnit::Hour,
    },
    Timeframe {
        amount: 12,
        unit: TimeUnit::Hour,
    },
    Timeframe {
        amount: 1,
        unit: TimeUnit::Day,
    },
    Timeframe {
        amount: 3,
        unit: TimeUnit::Day,
    },
    Timeframe {
        amount: 1,
        unit: TimeUnit::Week,
    },
    Timeframe {
        amount: 1,
        unit: TimeUnit::Month,
    },
];

/// Error returned when a timeframe string cannot be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// The input was empty or only whitespace.
    Empty,
    /// The input did not have the shape `<amount><unit>`.
    InvalidFormat(String),
    /// The amount was zero; a timeframe must be positive.
    ZeroAmount,
    /// The amount exceeded [`MAX_AMOUNT`] (or overflowed `u64` parsing).
    AmountTooLarge(u64),
    /// The unit suffix was not recognized.
    UnknownUnit(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Empty => write!(f, "timeframe is empty"),
            ParseError::InvalidFormat(input) => {
                write!(f, "invalid timeframe {input:?}: expected e.g. 15m, 1h, 1d")
            }
            ParseError::ZeroAmount => write!(f, "timeframe amount must be positive"),
            ParseError::AmountTooLarge(amount) => {
                write!(f, "timeframe amount {amount} exceeds maximum {MAX_AMOUNT}")
            }
            ParseError::UnknownUnit(unit) => {
                write!(
                    f,
                    "unknown timeframe unit {unit:?}: use s, m, h, d, w, or M"
                )
            }
        }
    }
}

impl std::error::Error for ParseError {}

/// Parses a timeframe argument, falling back to [`Timeframe::default_timeframe`]
/// when `input` is `None`.
pub fn parse_or_default(input: Option<&str>) -> Result<Timeframe, ParseError> {
    match input {
        Some(text) => Timeframe::parse(text),
        None => Ok(Timeframe::default_timeframe()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_compact_forms() {
        assert_eq!(
            Timeframe::parse("15m"),
            Ok(Timeframe {
                amount: 15,
                unit: TimeUnit::Minute,
            })
        );
        assert_eq!(
            Timeframe::parse("1h"),
            Ok(Timeframe {
                amount: 1,
                unit: TimeUnit::Hour,
            })
        );
        assert_eq!(
            Timeframe::parse(" 4h ").unwrap().to_canonical_string(),
            "4h"
        );
        assert_eq!(Timeframe::parse("0015m").unwrap().amount, 15);
    }

    #[test]
    fn month_and_minute_are_distinct() {
        assert_eq!(Timeframe::parse("1m").unwrap().unit, TimeUnit::Minute);
        assert_eq!(Timeframe::parse("1M").unwrap().unit, TimeUnit::Month);
        assert_eq!(Timeframe::parse("1M").unwrap().seconds(), Some(2_592_000));
        assert_eq!(Timeframe::parse("2months").unwrap().unit, TimeUnit::Month);
    }

    #[test]
    fn parses_long_forms_and_whitespace() {
        assert_eq!(
            Timeframe::parse("30 min").unwrap(),
            Timeframe::parse("30m").unwrap()
        );
        assert_eq!(
            Timeframe::parse("2 Hours").unwrap(),
            Timeframe::parse("2h").unwrap()
        );
        assert_eq!(
            Timeframe::parse("3days").unwrap().seconds(),
            Some(3 * 24 * 60 * 60)
        );
        assert_eq!("1w".parse::<Timeframe>().unwrap().unit, TimeUnit::Week);
    }

    #[test]
    fn rejects_bad_inputs_without_panicking() {
        assert_eq!(Timeframe::parse(""), Err(ParseError::Empty));
        assert_eq!(Timeframe::parse("   "), Err(ParseError::Empty));
        assert_eq!(Timeframe::parse("0m"), Err(ParseError::ZeroAmount));
        assert!(matches!(
            Timeframe::parse("15"),
            Err(ParseError::InvalidFormat(_))
        ));
        assert!(matches!(
            Timeframe::parse("m15"),
            Err(ParseError::InvalidFormat(_))
        ));
        assert!(matches!(
            Timeframe::parse("-1h"),
            Err(ParseError::InvalidFormat(_))
        ));
        assert!(matches!(
            Timeframe::parse("1.5h"),
            Err(ParseError::InvalidFormat(_))
        ));
        assert!(matches!(
            Timeframe::parse("1x"),
            Err(ParseError::UnknownUnit(_))
        ));
        assert!(matches!(
            Timeframe::parse("99999999999999999999999h"),
            Err(ParseError::AmountTooLarge(_))
        ));
        assert!(matches!(
            Timeframe::parse("1000001m"),
            Err(ParseError::AmountTooLarge(1_000_001))
        ));
    }

    #[test]
    fn durations_lists_and_binance_intervals() {
        assert_eq!(Timeframe::parse("15m").unwrap().millis(), Some(900_000));
        assert_eq!(
            Timeframe::parse("60m")
                .unwrap()
                .cmp_by_duration(Timeframe::parse("1h").unwrap()),
            Ordering::Equal
        );
        assert!(Timeframe::parse("15m").unwrap().is_binance_spot_interval());
        assert!(Timeframe::parse("1M").unwrap().is_binance_spot_interval());
        assert!(!Timeframe::parse("7m").unwrap().is_binance_spot_interval());
        assert_eq!(BINANCE_SPOT_INTERVALS.len(), 16);

        let list = Timeframe::parse_list("1m, 15m,1h").unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[2], Timeframe::default_timeframe());
        assert!(Timeframe::parse_list("1m,,1h").is_err());
        assert_eq!(parse_or_default(None).unwrap().to_canonical_string(), "1h");
        assert_eq!(
            parse_or_default(Some("1d")).unwrap().to_canonical_string(),
            "1d"
        );
    }
}
