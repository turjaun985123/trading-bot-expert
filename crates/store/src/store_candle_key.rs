//! Candle storage key encoding.
//!
//! A candle is identified by its symbol, interval, and open time. This
//! module encodes that identity into keys suitable for an ordered key-value
//! store (for example a B-tree, LSM tree, or sorted file):
//!
//! * The text form is human-readable and sorts lexicographically by symbol,
//!   then interval duration, then open time, because numeric fields are
//!   zero-padded to a fixed width.
//! * The binary form pads the symbol to a fixed width and stores numbers
//!   big-endian, so byte-wise ordering matches the same logical ordering.
//! * Prefix helpers produce the start key and exclusive end key for
//!   scanning one symbol, one series, or one time range within a series.
//!
//! The module is market-agnostic and performs no I/O. Symbols are
//! normalized to uppercase ASCII; open times are milliseconds since the
//! Unix epoch and must be non-negative so that fixed-width encodings sort
//! in chronological order.

use std::error::Error;
use std::fmt;

/// Maximum accepted symbol length, in bytes, after normalization.
pub const MAX_SYMBOL_LEN: usize = 32;

/// Fixed width of the zero-padded interval-seconds field in text keys.
pub const INTERVAL_FIELD_WIDTH: usize = 10;

/// Fixed width of the zero-padded open-time field in text keys.
pub const OPEN_TIME_FIELD_WIDTH: usize = 19;

/// Version byte prefixed to every binary key.
pub const BINARY_KEY_VERSION: u8 = 1;

/// Total length of a binary key: version + padded symbol + interval + time.
pub const BINARY_KEY_LEN: usize = 1 + MAX_SYMBOL_LEN + 4 + 8;

/// Text prefix shared by every candle key.
pub const TEXT_KEY_PREFIX: &str = "candle";

/// Field separator used in text keys. It is rejected inside symbols.
pub const TEXT_KEY_SEPARATOR: char = '|';

/// A supported candle interval.
///
/// Declaration order is chronological by nominal duration, so the derived
/// [`Ord`] orders intervals from shortest to longest. The one-month
/// interval uses a nominal 30-day duration for key ordering and alignment
/// checks only; calendar months are not all the same length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CandleInterval {
    /// One minute.
    OneMinute,
    /// Three minutes.
    ThreeMinutes,
    /// Five minutes.
    FiveMinutes,
    /// Fifteen minutes.
    FifteenMinutes,
    /// Thirty minutes.
    ThirtyMinutes,
    /// One hour.
    OneHour,
    /// Two hours.
    TwoHours,
    /// Four hours.
    FourHours,
    /// Six hours.
    SixHours,
    /// Eight hours.
    EightHours,
    /// Twelve hours.
    TwelveHours,
    /// One day.
    OneDay,
    /// Three days.
    ThreeDays,
    /// One week.
    OneWeek,
    /// One calendar month (nominal 30 days for ordering purposes).
    OneMonth,
}

impl CandleInterval {
    /// Every supported interval, shortest first.
    pub const ALL: [CandleInterval; 15] = [
        CandleInterval::OneMinute,
        CandleInterval::ThreeMinutes,
        CandleInterval::FiveMinutes,
        CandleInterval::FifteenMinutes,
        CandleInterval::ThirtyMinutes,
        CandleInterval::OneHour,
        CandleInterval::TwoHours,
        CandleInterval::FourHours,
        CandleInterval::SixHours,
        CandleInterval::EightHours,
        CandleInterval::TwelveHours,
        CandleInterval::OneDay,
        CandleInterval::ThreeDays,
        CandleInterval::OneWeek,
        CandleInterval::OneMonth,
    ];

    /// Nominal duration of the interval in seconds.
    pub fn seconds(self) -> u32 {
        match self {
            CandleInterval::OneMinute => 60,
            CandleInterval::ThreeMinutes => 180,
            CandleInterval::FiveMinutes => 300,
            CandleInterval::FifteenMinutes => 900,
            CandleInterval::ThirtyMinutes => 1_800,
            CandleInterval::OneHour => 3_600,
            CandleInterval::TwoHours => 7_200,
            CandleInterval::FourHours => 14_400,
            CandleInterval::SixHours => 21_600,
            CandleInterval::EightHours => 28_800,
            CandleInterval::TwelveHours => 43_200,
            CandleInterval::OneDay => 86_400,
            CandleInterval::ThreeDays => 259_200,
            CandleInterval::OneWeek => 604_800,
            CandleInterval::OneMonth => 2_592_000,
        }
    }

    /// Nominal duration of the interval in milliseconds.
    pub fn millis(self) -> i64 {
        i64::from(self.seconds()) * 1_000
    }

    /// Short code for the interval, such as `"15m"`, `"4h"`, or `"1d"`.
    ///
    /// Note the case distinction between `"1m"` (one minute) and `"1M"`
    /// (one month).
    pub fn code(self) -> &'static str {
        match self {
            CandleInterval::OneMinute => "1m",
            CandleInterval::ThreeMinutes => "3m",
            CandleInterval::FiveMinutes => "5m",
            CandleInterval::FifteenMinutes => "15m",
            CandleInterval::ThirtyMinutes => "30m",
            CandleInterval::OneHour => "1h",
            CandleInterval::TwoHours => "2h",
            CandleInterval::FourHours => "4h",
            CandleInterval::SixHours => "6h",
            CandleInterval::EightHours => "8h",
            CandleInterval::TwelveHours => "12h",
            CandleInterval::OneDay => "1d",
            CandleInterval::ThreeDays => "3d",
            CandleInterval::OneWeek => "1w",
            CandleInterval::OneMonth => "1M",
        }
    }

    /// Parses a short interval code such as `"15m"` or `"1M"`.
    ///
    /// Surrounding whitespace is ignored. The code itself is
    /// case-sensitive because `"1m"` and `"1M"` differ.
    pub fn from_code(code: &str) -> Result<CandleInterval, CandleKeyError> {
        let trimmed = code.trim();
        for interval in CandleInterval::ALL {
            if interval.code() == trimmed {
                return Ok(interval);
            }
        }
        Err(CandleKeyError::UnknownIntervalCode {
            code: trimmed.to_string(),
        })
    }

    /// Looks up an interval by its nominal duration in seconds.
    pub fn from_seconds(seconds: u32) -> Result<CandleInterval, CandleKeyError> {
        for interval in CandleInterval::ALL {
            if interval.seconds() == seconds {
                return Ok(interval);
            }
        }
        Err(CandleKeyError::UnknownIntervalSeconds { seconds })
    }
}

impl fmt::Display for CandleInterval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// Errors returned when building, encoding, or decoding a candle key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CandleKeyError {
    /// The symbol was empty after trimming whitespace.
    EmptySymbol,
    /// The symbol exceeded [`MAX_SYMBOL_LEN`] bytes after normalization.
    SymbolTooLong {
        /// Length of the normalized symbol, in bytes.
        len: usize,
    },
    /// The symbol contained a character outside `A-Z`, `0-9`, `-`, `_`.
    InvalidSymbolCharacter {
        /// The offending character.
        character: char,
    },
    /// The open time was negative; keys only encode times at or after the
    /// Unix epoch so that ordering stays chronological.
    NegativeOpenTime {
        /// The rejected open time, in milliseconds.
        open_time_ms: i64,
    },
    /// An interval code did not match any supported interval.
    UnknownIntervalCode {
        /// The rejected code.
        code: String,
    },
    /// An interval duration did not match any supported interval.
    UnknownIntervalSeconds {
        /// The rejected duration, in seconds.
        seconds: u32,
    },
    /// A text key did not have the expected shape.
    MalformedTextKey {
        /// Why the key was rejected.
        reason: &'static str,
    },
    /// A binary key did not have the expected shape.
    MalformedBinaryKey {
        /// Why the key was rejected.
        reason: &'static str,
    },
    /// Arithmetic overflowed while computing a derived key or time.
    Overflow,
}

impl fmt::Display for CandleKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CandleKeyError::EmptySymbol => write!(f, "symbol is empty"),
            CandleKeyError::SymbolTooLong { len } => {
                write!(f, "symbol is {len} bytes, maximum is {MAX_SYMBOL_LEN}")
            }
            CandleKeyError::InvalidSymbolCharacter { character } => {
                write!(f, "symbol contains invalid character {character:?}")
            }
            CandleKeyError::NegativeOpenTime { open_time_ms } => {
                write!(f, "open time {open_time_ms} ms is before the Unix epoch")
            }
            CandleKeyError::UnknownIntervalCode { code } => {
                write!(f, "unknown interval code {code:?}")
            }
            CandleKeyError::UnknownIntervalSeconds { seconds } => {
                write!(f, "unknown interval duration {seconds} seconds")
            }
            CandleKeyError::MalformedTextKey { reason } => {
                write!(f, "malformed candle text key: {reason}")
            }
            CandleKeyError::MalformedBinaryKey { reason } => {
                write!(f, "malformed candle binary key: {reason}")
            }
            CandleKeyError::Overflow => write!(f, "candle key arithmetic overflowed"),
        }
    }
}

impl Error for CandleKeyError {}

/// Normalizes and validates a symbol for use in a candle key.
///
/// Surrounding whitespace is trimmed and ASCII letters are uppercased, so
/// `" btcusdt "` and `"BTCUSDT"` produce the same key. Only `A-Z`, `0-9`,
/// `-`, and `_` are accepted after normalization, which keeps the text key
/// separator and other delimiters out of the symbol field.
pub fn normalize_symbol(symbol: &str) -> Result<String, CandleKeyError> {
    let trimmed = symbol.trim();
    if trimmed.is_empty() {
        return Err(CandleKeyError::EmptySymbol);
    }
    let normalized: String = trimmed.chars().map(|c| c.to_ascii_uppercase()).collect();
    if normalized.len() > MAX_SYMBOL_LEN {
        return Err(CandleKeyError::SymbolTooLong {
            len: normalized.len(),
        });
    }
    for character in normalized.chars() {
        let allowed = character.is_ascii_uppercase()
            || character.is_ascii_digit()
            || character == '-'
            || character == '_';
        if !allowed {
            return Err(CandleKeyError::InvalidSymbolCharacter { character });
        }
    }
    Ok(normalized)
}

/// The storage identity of one candle: symbol, interval, and open time.
///
/// Field order matches key ordering, so the derived [`Ord`] agrees with
/// the lexicographic order of both encoded forms.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CandleKey {
    /// Normalized symbol, as produced by [`normalize_symbol`].
    pub symbol: String,
    /// Candle interval.
    pub interval: CandleInterval,
    /// Candle open time in milliseconds since the Unix epoch.
    pub open_time_ms: i64,
}

impl CandleKey {
    /// Builds a validated key, normalizing the symbol.
    ///
    /// `open_time_ms` is the candle open time in milliseconds since the
    /// Unix epoch and must be non-negative.
    pub fn new(
        symbol: &str,
        interval: CandleInterval,
        open_time_ms: i64,
    ) -> Result<CandleKey, CandleKeyError> {
        if open_time_ms < 0 {
            return Err(CandleKeyError::NegativeOpenTime { open_time_ms });
        }
        Ok(CandleKey {
            symbol: normalize_symbol(symbol)?,
            interval,
            open_time_ms,
        })
    }

    /// The normalized symbol.
    pub fn symbol(&self) -> &str {
        &self.symbol
    }

    /// The candle interval.
    pub fn interval(&self) -> CandleInterval {
        self.interval
    }

    /// The candle open time in milliseconds since the Unix epoch.
    pub fn open_time_ms(&self) -> i64 {
        self.open_time_ms
    }

    /// Whether the open time falls exactly on an interval boundary,
    /// measured from the Unix epoch using the nominal interval duration.
    pub fn is_aligned(&self) -> bool {
        self.open_time_ms % self.interval.millis() == 0
    }

    /// Open time of the following candle in the same series.
    pub fn next_open_time_ms(&self) -> Result<i64, CandleKeyError> {
        self.open_time_ms
            .checked_add(self.interval.millis())
            .ok_or(CandleKeyError::Overflow)
    }

    /// The following candle's key in the same series.
    pub fn next(&self) -> Result<CandleKey, CandleKeyError> {
        Ok(CandleKey {
            symbol: self.symbol.clone(),
            interval: self.interval,
            open_time_ms: self.next_open_time_ms()?,
        })
    }

    /// The previous candle's key in the same series.
    ///
    /// Fails with [`CandleKeyError::NegativeOpenTime`] if the previous
    /// candle would open before the Unix epoch.
    pub fn previous(&self) -> Result<CandleKey, CandleKeyError> {
        let open_time_ms = self
            .open_time_ms
            .checked_sub(self.interval.millis())
            .ok_or(CandleKeyError::Overflow)?;
        if open_time_ms < 0 {
            return Err(CandleKeyError::NegativeOpenTime { open_time_ms });
        }
        Ok(CandleKey {
            symbol: self.symbol.clone(),
            interval: self.interval,
            open_time_ms,
        })
    }

    /// Encodes the key as sortable text.
    ///
    /// The shape is `candle|<SYMBOL>|<interval seconds>|<open time ms>`
    /// with both numbers zero-padded to a fixed width, so plain string
    /// ordering groups by symbol, then interval, then time.
    pub fn encode_text(&self) -> String {
        format!(
            "{TEXT_KEY_PREFIX}{TEXT_KEY_SEPARATOR}{}{TEXT_KEY_SEPARATOR}\
             {:0width_i$}{TEXT_KEY_SEPARATOR}{:0width_t$}",
            self.symbol,
            self.interval.seconds(),
            self.open_time_ms,
            width_i = INTERVAL_FIELD_WIDTH,
            width_t = OPEN_TIME_FIELD_WIDTH,
        )
    }

    /// Decodes a text key produced by [`CandleKey::encode_text`].
    pub fn decode_text(text: &str) -> Result<CandleKey, CandleKeyError> {
        let mut fields = text.split(TEXT_KEY_SEPARATOR);
        let prefix = fields.next().unwrap_or("");
        if prefix != TEXT_KEY_PREFIX {
            return Err(CandleKeyError::MalformedTextKey {
                reason: "missing candle prefix",
            });
        }
        let symbol = fields.next().ok_or(CandleKeyError::MalformedTextKey {
            reason: "missing symbol field",
        })?;
        let seconds_field = fields.next().ok_or(CandleKeyError::MalformedTextKey {
            reason: "missing interval field",
        })?;
        let time_field = fields.next().ok_or(CandleKeyError::MalformedTextKey {
            reason: "missing open time field",
        })?;
        if fields.next().is_some() {
            return Err(CandleKeyError::MalformedTextKey {
                reason: "too many fields",
            });
        }
        if seconds_field.len() != INTERVAL_FIELD_WIDTH
            || !seconds_field.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(CandleKeyError::MalformedTextKey {
                reason: "interval field is not fixed-width digits",
            });
        }
        if time_field.len() != OPEN_TIME_FIELD_WIDTH
            || !time_field.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(CandleKeyError::MalformedTextKey {
                reason: "open time field is not fixed-width digits",
            });
        }
        let seconds: u32 = seconds_field
            .parse()
            .map_err(|_| CandleKeyError::MalformedTextKey {
                reason: "interval field does not fit in u32",
            })?;
        let open_time_ms: i64 =
            time_field
                .parse()
                .map_err(|_| CandleKeyError::MalformedTextKey {
                    reason: "open time field does not fit in i64",
                })?;
        let interval = CandleInterval::from_seconds(seconds)?;
        let key = CandleKey::new(symbol, interval, open_time_ms)?;
        if key.symbol != symbol {
            return Err(CandleKeyError::MalformedTextKey {
                reason: "symbol is not in normalized form",
            });
        }
        Ok(key)
    }

    /// Encodes the key as fixed-length sortable bytes.
    ///
    /// Layout: one version byte, the symbol padded with zero bytes to
    /// [`MAX_SYMBOL_LEN`], interval seconds as big-endian `u32`, then the
    /// open time as big-endian `i64`. Because the open time is validated
    /// non-negative, byte ordering matches chronological ordering.
    pub fn encode_binary(&self) -> [u8; BINARY_KEY_LEN] {
        let mut bytes = [0u8; BINARY_KEY_LEN];
        bytes[0] = BINARY_KEY_VERSION;
        let symbol_bytes = self.symbol.as_bytes();
        bytes[1..1 + symbol_bytes.len()].copy_from_slice(symbol_bytes);
        let interval_start = 1 + MAX_SYMBOL_LEN;
        bytes[interval_start..interval_start + 4]
            .copy_from_slice(&self.interval.seconds().to_be_bytes());
        bytes[interval_start + 4..].copy_from_slice(&self.open_time_ms.to_be_bytes());
        bytes
    }

    /// Decodes a binary key produced by [`CandleKey::encode_binary`].
    pub fn decode_binary(bytes: &[u8]) -> Result<CandleKey, CandleKeyError> {
        if bytes.len() != BINARY_KEY_LEN {
            return Err(CandleKeyError::MalformedBinaryKey {
                reason: "key has the wrong length",
            });
        }
        if bytes[0] != BINARY_KEY_VERSION {
            return Err(CandleKeyError::MalformedBinaryKey {
                reason: "unknown key version",
            });
        }
        let symbol_field = &bytes[1..1 + MAX_SYMBOL_LEN];
        let symbol_len = symbol_field
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(MAX_SYMBOL_LEN);
        if symbol_field[symbol_len..].iter().any(|&b| b != 0) {
            return Err(CandleKeyError::MalformedBinaryKey {
                reason: "symbol padding is not zero-filled",
            });
        }
        let symbol = std::str::from_utf8(&symbol_field[..symbol_len]).map_err(|_| {
            CandleKeyError::MalformedBinaryKey {
                reason: "symbol is not valid UTF-8",
            }
        })?;
        let interval_start = 1 + MAX_SYMBOL_LEN;
        let mut seconds_bytes = [0u8; 4];
        seconds_bytes.copy_from_slice(&bytes[interval_start..interval_start + 4]);
        let interval = CandleInterval::from_seconds(u32::from_be_bytes(seconds_bytes))?;
        let mut time_bytes = [0u8; 8];
        time_bytes.copy_from_slice(&bytes[interval_start + 4..]);
        let open_time_ms = i64::from_be_bytes(time_bytes);
        let key = CandleKey::new(symbol, interval, open_time_ms)?;
        if key.symbol != symbol {
            return Err(CandleKeyError::MalformedBinaryKey {
                reason: "symbol is not in normalized form",
            });
        }
        Ok(key)
    }
}

impl fmt::Display for CandleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.encode_text())
    }
}

/// Text prefix covering every candle for one symbol, across intervals.
///
/// Every key for the symbol starts with this prefix. The symbol is
/// normalized first, so callers may pass any casing.
pub fn symbol_text_prefix(symbol: &str) -> Result<String, CandleKeyError> {
    let normalized = normalize_symbol(symbol)?;
    Ok(format!(
        "{TEXT_KEY_PREFIX}{TEXT_KEY_SEPARATOR}{normalized}{TEXT_KEY_SEPARATOR}"
    ))
}

/// Text prefix covering one series: one symbol at one interval.
///
/// Every key in the series starts with this prefix, and sorting those keys
/// yields chronological order.
pub fn series_text_prefix(
    symbol: &str,
    interval: CandleInterval,
) -> Result<String, CandleKeyError> {
    let normalized = normalize_symbol(symbol)?;
    Ok(format!(
        "{TEXT_KEY_PREFIX}{TEXT_KEY_SEPARATOR}{normalized}{TEXT_KEY_SEPARATOR}\
         {:0width$}{TEXT_KEY_SEPARATOR}",
        interval.seconds(),
        width = INTERVAL_FIELD_WIDTH,
    ))
}

/// Start (inclusive) and end (exclusive) text keys for scanning one series
/// over the open-time range `[from_ms, to_ms)`.
///
/// The end key is the encoded key at `to_ms`, so a half-open range scan
/// over `[start, end)` returns exactly the candles opening in the range.
/// An empty or reversed range is rejected as malformed input rather than
/// silently scanning nothing.
pub fn series_text_range(
    symbol: &str,
    interval: CandleInterval,
    from_ms: i64,
    to_ms: i64,
) -> Result<(String, String), CandleKeyError> {
    if from_ms >= to_ms {
        return Err(CandleKeyError::MalformedTextKey {
            reason: "range start must be before range end",
        });
    }
    let start = CandleKey::new(symbol, interval, from_ms)?.encode_text();
    let end = CandleKey::new(symbol, interval, to_ms)?.encode_text();
    Ok((start, end))
}

/// Exclusive upper bound for a text prefix scan.
///
/// Returns the smallest string that sorts after every string starting with
/// `prefix`, by incrementing the last byte that is not `0xFF` and
/// truncating after it. Returns `None` when the prefix is empty or all
/// `0xFF` bytes, meaning the scan runs to the end of the key space.
pub fn text_prefix_upper_bound(prefix: &str) -> Option<String> {
    let mut bytes = prefix.as_bytes().to_vec();
    while matches!(bytes.last(), Some(0xFF)) {
        bytes.pop();
    }
    let last = bytes.last_mut()?;
    *last += 1;
    String::from_utf8(bytes).ok()
}

/// Exclusive upper bound for a binary prefix scan.
///
/// Same contract as [`text_prefix_upper_bound`], for byte keys.
pub fn binary_prefix_upper_bound(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = prefix.to_vec();
    while matches!(bytes.last(), Some(0xFF)) {
        bytes.pop();
    }
    let last = bytes.last_mut()?;
    *last += 1;
    Some(bytes)
}

/// Binary prefix covering one series: version, padded symbol, and interval.
///
/// Every binary key in the series starts with these bytes.
pub fn series_binary_prefix(
    symbol: &str,
    interval: CandleInterval,
) -> Result<Vec<u8>, CandleKeyError> {
    let normalized = normalize_symbol(symbol)?;
    let mut prefix = vec![0u8; 1 + MAX_SYMBOL_LEN + 4];
    prefix[0] = BINARY_KEY_VERSION;
    let symbol_bytes = normalized.as_bytes();
    prefix[1..1 + symbol_bytes.len()].copy_from_slice(symbol_bytes);
    let interval_start = 1 + MAX_SYMBOL_LEN;
    prefix[interval_start..].copy_from_slice(&interval.seconds().to_be_bytes());
    Ok(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(symbol: &str, interval: CandleInterval, open_time_ms: i64) -> CandleKey {
        CandleKey::new(symbol, interval, open_time_ms).expect("valid key")
    }

    #[test]
    fn text_round_trip_and_normalization() {
        let original = key(
            " btcusdt ",
            CandleInterval::FifteenMinutes,
            1_700_000_100_000,
        );
        assert_eq!(original.symbol(), "BTCUSDT");
        let encoded = original.encode_text();
        assert_eq!(encoded, "candle|BTCUSDT|0000000900|0000001700000100000");
        let decoded = CandleKey::decode_text(&encoded).expect("decode");
        assert_eq!(decoded, original);
        assert_eq!(original.to_string(), encoded);
    }

    #[test]
    fn binary_round_trip_and_length() {
        let original = key("ETH-USDT", CandleInterval::OneMonth, 0);
        let encoded = original.encode_binary();
        assert_eq!(encoded.len(), BINARY_KEY_LEN);
        assert_eq!(encoded[0], BINARY_KEY_VERSION);
        let decoded = CandleKey::decode_binary(&encoded).expect("decode");
        assert_eq!(decoded, original);
    }

    #[test]
    fn encoded_order_matches_logical_order() {
        let mut keys = vec![
            key("BTCUSDT", CandleInterval::OneHour, 3_600_000),
            key("BTCUSDT", CandleInterval::OneMinute, 60_000),
            key("AAVEUSDT", CandleInterval::OneDay, 86_400_000),
            key("BTCUSDT", CandleInterval::OneHour, 0),
            key("BTCUSDT", CandleInterval::OneMinute, 0),
        ];
        let mut by_text: Vec<String> = keys.iter().map(CandleKey::encode_text).collect();
        let mut by_binary: Vec<[u8; BINARY_KEY_LEN]> =
            keys.iter().map(CandleKey::encode_binary).collect();
        keys.sort();
        by_text.sort();
        by_binary.sort();
        let sorted_text: Vec<String> = keys.iter().map(CandleKey::encode_text).collect();
        let sorted_binary: Vec<[u8; BINARY_KEY_LEN]> =
            keys.iter().map(CandleKey::encode_binary).collect();
        assert_eq!(by_text, sorted_text);
        assert_eq!(by_binary, sorted_binary);
    }

    #[test]
    fn rejects_invalid_inputs_without_panicking() {
        assert_eq!(
            CandleKey::new("", CandleInterval::OneMinute, 0),
            Err(CandleKeyError::EmptySymbol)
        );
        assert_eq!(
            CandleKey::new("BTC|USDT", CandleInterval::OneMinute, 0),
            Err(CandleKeyError::InvalidSymbolCharacter { character: '|' })
        );
        assert_eq!(
            CandleKey::new("BTCUSDT", CandleInterval::OneMinute, -1),
            Err(CandleKeyError::NegativeOpenTime { open_time_ms: -1 })
        );
        let long_symbol = "A".repeat(MAX_SYMBOL_LEN + 1);
        assert_eq!(
            CandleKey::new(&long_symbol, CandleInterval::OneMinute, 0),
            Err(CandleKeyError::SymbolTooLong {
                len: MAX_SYMBOL_LEN + 1
            })
        );
        assert!(CandleKey::decode_text("").is_err());
        assert!(CandleKey::decode_text("candle|BTCUSDT|900|0").is_err());
        assert!(CandleKey::decode_binary(&[]).is_err());
        assert!(CandleKey::decode_binary(&[0u8; BINARY_KEY_LEN]).is_err());
    }

    #[test]
    fn interval_codes_and_seconds_round_trip() {
        for interval in CandleInterval::ALL {
            assert_eq!(
                CandleInterval::from_code(interval.code()).expect("code"),
                interval
            );
            assert_eq!(
                CandleInterval::from_seconds(interval.seconds()).expect("seconds"),
                interval
            );
        }
        assert_eq!(
            CandleInterval::from_code("1m").expect("minute"),
            CandleInterval::OneMinute
        );
        assert_eq!(
            CandleInterval::from_code("1M").expect("month"),
            CandleInterval::OneMonth
        );
        assert!(CandleInterval::from_code("7m").is_err());
        assert!(CandleInterval::from_seconds(42).is_err());
    }

    #[test]
    fn series_prefix_range_and_neighbours() {
        let first = key("BTCUSDT", CandleInterval::OneHour, 3_600_000);
        assert!(first.is_aligned());
        let second = first.next().expect("next");
        assert_eq!(second.open_time_ms(), 7_200_000);
        assert_eq!(second.previous().expect("previous"), first);

        let prefix = series_text_prefix("btcusdt", CandleInterval::OneHour).expect("prefix");
        assert!(first.encode_text().starts_with(&prefix));
        assert!(second.encode_text().starts_with(&prefix));
        let bound = text_prefix_upper_bound(&prefix).expect("bound");
        assert!(first.encode_text() < bound);
        assert!(second.encode_text() < bound);

        let (start, end) =
            series_text_range("BTCUSDT", CandleInterval::OneHour, 3_600_000, 7_200_000)
                .expect("range");
        assert_eq!(start, first.encode_text());
        assert_eq!(end, second.encode_text());
        assert!(series_text_range("BTCUSDT", CandleInterval::OneHour, 10, 10).is_err());

        let binary_prefix =
            series_binary_prefix("BTCUSDT", CandleInterval::OneHour).expect("binary prefix");
        assert!(first.encode_binary().starts_with(&binary_prefix));
        let binary_bound = binary_prefix_upper_bound(&binary_prefix).expect("binary bound");
        assert!(first.encode_binary().as_slice() < binary_bound.as_slice());
    }

    #[test]
    fn prefix_upper_bound_edge_cases() {
        assert_eq!(text_prefix_upper_bound(""), None);
        assert_eq!(
            text_prefix_upper_bound("candle|BTC|").as_deref(),
            Some("candle|BTC}")
        );
        assert_eq!(binary_prefix_upper_bound(&[]), None);
        assert_eq!(binary_prefix_upper_bound(&[0xFF, 0xFF]), None);
        assert_eq!(
            binary_prefix_upper_bound(&[1, 0xFF]).as_deref(),
            Some([2].as_slice())
        );
    }
}
