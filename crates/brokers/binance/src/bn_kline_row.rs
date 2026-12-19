//! Parsing of a single Binance Spot kline (candlestick) row.
//!
//! The Binance klines endpoint returns each candle as a JSON array whose
//! elements mix integers and decimal strings, for example:
//!
//! ```text
//! [1499040000000, "0.01634790", "0.80000000", "0.01575800",
//!  "0.01577100", "148976.11427815", 1499644799999, "2434.19055334",
//!  308, "1756.87402397", "28.46694368", "0"]
//! ```
//!
//! Upstream JSON handling is deliberately out of scope for this module:
//! callers first stringify every array element, then hand the resulting
//! row of strings to [`BnKlineRow::parse_row`] (or the free function
//! [`parse_bn_kline_row`]). This keeps the module dependency-free and
//! usable for testnet market data (`testnet.binance.vision`) without any
//! API key, signing, or network access.
//!
//! Field order (indices are also exported as `BN_KLINE_*_INDEX`):
//!
//! | Index | Field                        | Type    |
//! |-------|------------------------------|---------|
//! | 0     | open time (ms since epoch)   | integer |
//! | 1     | open price                   | decimal |
//! | 2     | high price                   | decimal |
//! | 3     | low price                    | decimal |
//! | 4     | close price                  | decimal |
//! | 5     | base asset volume            | decimal |
//! | 6     | close time (ms since epoch)  | integer |
//! | 7     | quote asset volume           | decimal |
//! | 8     | number of trades             | integer |
//! | 9     | taker buy base asset volume  | decimal |
//! | 10    | taker buy quote asset volume | decimal |
//! | 11    | ignore (unused by Binance)   | any     |
//!
//! Rows with at least [`BN_KLINE_MIN_FIELD_COUNT`] fields are accepted;
//! the trailing "ignore" field and any extra fields beyond it are
//! skipped for forward compatibility. Short or malformed rows produce a
//! [`BnKlineRowError`] instead of panicking.

use std::fmt;

/// Number of fields in a canonical Binance kline row, including the
/// trailing unused "ignore" field.
pub const BN_KLINE_FIELD_COUNT: usize = 12;

/// Minimum number of fields required to parse a kline row. This is the
/// canonical count minus the optional trailing "ignore" field.
pub const BN_KLINE_MIN_FIELD_COUNT: usize = 11;

/// Index of the open-time field (milliseconds since the Unix epoch).
pub const BN_KLINE_OPEN_TIME_INDEX: usize = 0;
/// Index of the open-price field.
pub const BN_KLINE_OPEN_INDEX: usize = 1;
/// Index of the high-price field.
pub const BN_KLINE_HIGH_INDEX: usize = 2;
/// Index of the low-price field.
pub const BN_KLINE_LOW_INDEX: usize = 3;
/// Index of the close-price field.
pub const BN_KLINE_CLOSE_INDEX: usize = 4;
/// Index of the base-asset-volume field.
pub const BN_KLINE_VOLUME_INDEX: usize = 5;
/// Index of the close-time field (milliseconds since the Unix epoch).
pub const BN_KLINE_CLOSE_TIME_INDEX: usize = 6;
/// Index of the quote-asset-volume field.
pub const BN_KLINE_QUOTE_VOLUME_INDEX: usize = 7;
/// Index of the number-of-trades field.
pub const BN_KLINE_TRADES_INDEX: usize = 8;
/// Index of the taker-buy base-asset-volume field.
pub const BN_KLINE_TAKER_BUY_BASE_INDEX: usize = 9;
/// Index of the taker-buy quote-asset-volume field.
pub const BN_KLINE_TAKER_BUY_QUOTE_INDEX: usize = 10;
/// Index of the trailing field Binance documents as "ignore".
pub const BN_KLINE_IGNORE_INDEX: usize = 11;

/// Returns the human-readable name of the kline field at `index`, or
/// `None` when `index` is outside the canonical row.
pub fn bn_kline_field_name(index: usize) -> Option<&'static str> {
    match index {
        BN_KLINE_OPEN_TIME_INDEX => Some("open_time"),
        BN_KLINE_OPEN_INDEX => Some("open"),
        BN_KLINE_HIGH_INDEX => Some("high"),
        BN_KLINE_LOW_INDEX => Some("low"),
        BN_KLINE_CLOSE_INDEX => Some("close"),
        BN_KLINE_VOLUME_INDEX => Some("volume"),
        BN_KLINE_CLOSE_TIME_INDEX => Some("close_time"),
        BN_KLINE_QUOTE_VOLUME_INDEX => Some("quote_asset_volume"),
        BN_KLINE_TRADES_INDEX => Some("number_of_trades"),
        BN_KLINE_TAKER_BUY_BASE_INDEX => Some("taker_buy_base_asset_volume"),
        BN_KLINE_TAKER_BUY_QUOTE_INDEX => Some("taker_buy_quote_asset_volume"),
        BN_KLINE_IGNORE_INDEX => Some("ignore"),
        _ => None,
    }
}

/// Error returned when a string row cannot be parsed into a
/// [`BnKlineRow`], or when a constructed row violates an invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BnKlineRowError {
    /// The row had fewer than [`BN_KLINE_MIN_FIELD_COUNT`] fields.
    TooFewFields {
        /// Minimum number of fields required.
        expected: usize,
        /// Number of fields actually supplied.
        actual: usize,
    },
    /// A required field was empty (or only whitespace/quotes).
    EmptyField {
        /// Index of the offending field within the row.
        index: usize,
        /// Name of the offending field.
        field: &'static str,
    },
    /// An integer field (timestamp or trade count) did not parse.
    InvalidInteger {
        /// Index of the offending field within the row.
        index: usize,
        /// Name of the offending field.
        field: &'static str,
        /// The raw value that failed to parse.
        value: String,
    },
    /// A decimal field (price or volume) did not parse.
    InvalidDecimal {
        /// Index of the offending field within the row.
        index: usize,
        /// Name of the offending field.
        field: &'static str,
        /// The raw value that failed to parse.
        value: String,
    },
    /// A decimal field parsed to NaN or an infinity.
    NonFinite {
        /// Index of the offending field within the row.
        index: usize,
        /// Name of the offending field.
        field: &'static str,
        /// The raw value that was not finite.
        value: String,
    },
    /// A price, volume, timestamp, or trade count was negative.
    NegativeValue {
        /// Index of the offending field within the row.
        index: usize,
        /// Name of the offending field.
        field: &'static str,
        /// The raw value that was negative.
        value: String,
    },
    /// Fields parsed individually but contradict each other, such as a
    /// high price below the low price.
    Inconsistent {
        /// Static description of the violated invariant.
        reason: &'static str,
    },
}

impl fmt::Display for BnKlineRowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BnKlineRowError::TooFewFields { expected, actual } => write!(
                f,
                "kline row has {actual} fields, expected at least {expected}"
            ),
            BnKlineRowError::EmptyField { index, field } => {
                write!(f, "kline field {index} ({field}) is empty")
            }
            BnKlineRowError::InvalidInteger {
                index,
                field,
                value,
            } => write!(
                f,
                "kline field {index} ({field}) is not an integer: {value:?}"
            ),
            BnKlineRowError::InvalidDecimal {
                index,
                field,
                value,
            } => write!(
                f,
                "kline field {index} ({field}) is not a decimal: {value:?}"
            ),
            BnKlineRowError::NonFinite {
                index,
                field,
                value,
            } => write!(f, "kline field {index} ({field}) is not finite: {value:?}"),
            BnKlineRowError::NegativeValue {
                index,
                field,
                value,
            } => write!(
                f,
                "kline field {index} ({field}) must not be negative: {value:?}"
            ),
            BnKlineRowError::Inconsistent { reason } => {
                write!(f, "inconsistent kline row: {reason}")
            }
        }
    }
}

impl std::error::Error for BnKlineRowError {}

/// Trims surrounding whitespace and one pair of surrounding double
/// quotes from a raw field, so both `0.01634790` and `"0.01634790"`
/// (as produced by naive JSON stringification) parse identically.
pub fn normalize_bn_kline_field(raw: &str) -> &str {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"' {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    }
}

/// Parses one non-negative integer field, reporting `index`/`field` in
/// any error. Used for the two timestamps.
pub fn parse_bn_kline_i64(
    index: usize,
    field: &'static str,
    raw: &str,
) -> Result<i64, BnKlineRowError> {
    let value = normalize_bn_kline_field(raw);
    if value.is_empty() {
        return Err(BnKlineRowError::EmptyField { index, field });
    }
    let parsed: i64 = value.parse().map_err(|_| BnKlineRowError::InvalidInteger {
        index,
        field,
        value: value.to_owned(),
    })?;
    if parsed < 0 {
        return Err(BnKlineRowError::NegativeValue {
            index,
            field,
            value: value.to_owned(),
        });
    }
    Ok(parsed)
}

/// Parses one unsigned integer field, reporting `index`/`field` in any
/// error. Used for the trade count.
pub fn parse_bn_kline_u64(
    index: usize,
    field: &'static str,
    raw: &str,
) -> Result<u64, BnKlineRowError> {
    let value = normalize_bn_kline_field(raw);
    if value.is_empty() {
        return Err(BnKlineRowError::EmptyField { index, field });
    }
    if value.starts_with('-') {
        return Err(BnKlineRowError::NegativeValue {
            index,
            field,
            value: value.to_owned(),
        });
    }
    value.parse().map_err(|_| BnKlineRowError::InvalidInteger {
        index,
        field,
        value: value.to_owned(),
    })
}

/// Parses one non-negative, finite decimal field, reporting
/// `index`/`field` in any error. Used for prices and volumes. Binance
/// sends these as decimal strings precisely to avoid float rounding in
/// transit; they are converted to `f64` here for analysis, so callers
/// needing exact decimal arithmetic should keep the original strings.
pub fn parse_bn_kline_f64(
    index: usize,
    field: &'static str,
    raw: &str,
) -> Result<f64, BnKlineRowError> {
    let value = normalize_bn_kline_field(raw);
    if value.is_empty() {
        return Err(BnKlineRowError::EmptyField { index, field });
    }
    let parsed: f64 = value.parse().map_err(|_| BnKlineRowError::InvalidDecimal {
        index,
        field,
        value: value.to_owned(),
    })?;
    if !parsed.is_finite() {
        return Err(BnKlineRowError::NonFinite {
            index,
            field,
            value: value.to_owned(),
        });
    }
    if parsed < 0.0 {
        return Err(BnKlineRowError::NegativeValue {
            index,
            field,
            value: value.to_owned(),
        });
    }
    Ok(parsed)
}

/// A typed Binance kline (candlestick) parsed from a row of strings.
///
/// Prices and volumes are `f64` for analysis; timestamps are
/// milliseconds since the Unix epoch exactly as Binance reports them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BnKlineRow {
    /// Candle open time, milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Open price in quote-asset terms.
    pub open: f64,
    /// Highest traded price during the candle.
    pub high: f64,
    /// Lowest traded price during the candle.
    pub low: f64,
    /// Close price in quote-asset terms.
    pub close: f64,
    /// Total base-asset volume traded during the candle.
    pub volume: f64,
    /// Candle close time, milliseconds since the Unix epoch.
    pub close_time_ms: i64,
    /// Total quote-asset volume traded during the candle.
    pub quote_asset_volume: f64,
    /// Number of trades during the candle.
    pub number_of_trades: u64,
    /// Base-asset volume from taker-buy trades.
    pub taker_buy_base_asset_volume: f64,
    /// Quote-asset volume from taker-buy trades.
    pub taker_buy_quote_asset_volume: f64,
}

impl BnKlineRow {
    /// Parses a row of string slices in Binance field order.
    ///
    /// At least [`BN_KLINE_MIN_FIELD_COUNT`] fields are required; the
    /// trailing "ignore" field and any extras are skipped. Surrounding
    /// whitespace and one pair of surrounding double quotes per field
    /// are tolerated. Never panics on short or malformed input.
    pub fn parse_row(fields: &[&str]) -> Result<Self, BnKlineRowError> {
        Self::parse_fields(fields)
    }

    /// Parses a row of owned strings in Binance field order, as
    /// produced by stringifying each element of the JSON array.
    pub fn parse_row_strings(fields: &[String]) -> Result<Self, BnKlineRowError> {
        Self::parse_fields(fields)
    }

    /// Parses any slice of string-like fields in Binance field order.
    pub fn parse_fields<S: AsRef<str>>(fields: &[S]) -> Result<Self, BnKlineRowError> {
        if fields.len() < BN_KLINE_MIN_FIELD_COUNT {
            return Err(BnKlineRowError::TooFewFields {
                expected: BN_KLINE_MIN_FIELD_COUNT,
                actual: fields.len(),
            });
        }
        let row = BnKlineRow {
            open_time_ms: parse_bn_kline_i64(
                BN_KLINE_OPEN_TIME_INDEX,
                "open_time",
                fields[BN_KLINE_OPEN_TIME_INDEX].as_ref(),
            )?,
            open: parse_bn_kline_f64(
                BN_KLINE_OPEN_INDEX,
                "open",
                fields[BN_KLINE_OPEN_INDEX].as_ref(),
            )?,
            high: parse_bn_kline_f64(
                BN_KLINE_HIGH_INDEX,
                "high",
                fields[BN_KLINE_HIGH_INDEX].as_ref(),
            )?,
            low: parse_bn_kline_f64(
                BN_KLINE_LOW_INDEX,
                "low",
                fields[BN_KLINE_LOW_INDEX].as_ref(),
            )?,
            close: parse_bn_kline_f64(
                BN_KLINE_CLOSE_INDEX,
                "close",
                fields[BN_KLINE_CLOSE_INDEX].as_ref(),
            )?,
            volume: parse_bn_kline_f64(
                BN_KLINE_VOLUME_INDEX,
                "volume",
                fields[BN_KLINE_VOLUME_INDEX].as_ref(),
            )?,
            close_time_ms: parse_bn_kline_i64(
                BN_KLINE_CLOSE_TIME_INDEX,
                "close_time",
                fields[BN_KLINE_CLOSE_TIME_INDEX].as_ref(),
            )?,
            quote_asset_volume: parse_bn_kline_f64(
                BN_KLINE_QUOTE_VOLUME_INDEX,
                "quote_asset_volume",
                fields[BN_KLINE_QUOTE_VOLUME_INDEX].as_ref(),
            )?,
            number_of_trades: parse_bn_kline_u64(
                BN_KLINE_TRADES_INDEX,
                "number_of_trades",
                fields[BN_KLINE_TRADES_INDEX].as_ref(),
            )?,
            taker_buy_base_asset_volume: parse_bn_kline_f64(
                BN_KLINE_TAKER_BUY_BASE_INDEX,
                "taker_buy_base_asset_volume",
                fields[BN_KLINE_TAKER_BUY_BASE_INDEX].as_ref(),
            )?,
            taker_buy_quote_asset_volume: parse_bn_kline_f64(
                BN_KLINE_TAKER_BUY_QUOTE_INDEX,
                "taker_buy_quote_asset_volume",
                fields[BN_KLINE_TAKER_BUY_QUOTE_INDEX].as_ref(),
            )?,
        };
        row.validate()?;
        Ok(row)
    }

    /// Checks the invariants a parsed row must satisfy: finite,
    /// non-negative prices and volumes; `low <= open, close <= high`;
    /// close time not before open time; and taker-buy volume not
    /// exceeding total volume (within a small relative tolerance for
    /// decimal-to-`f64` rounding). Useful for rows built by hand.
    pub fn validate(&self) -> Result<(), BnKlineRowError> {
        let decimals = [
            (BN_KLINE_OPEN_INDEX, "open", self.open),
            (BN_KLINE_HIGH_INDEX, "high", self.high),
            (BN_KLINE_LOW_INDEX, "low", self.low),
            (BN_KLINE_CLOSE_INDEX, "close", self.close),
            (BN_KLINE_VOLUME_INDEX, "volume", self.volume),
            (
                BN_KLINE_QUOTE_VOLUME_INDEX,
                "quote_asset_volume",
                self.quote_asset_volume,
            ),
            (
                BN_KLINE_TAKER_BUY_BASE_INDEX,
                "taker_buy_base_asset_volume",
                self.taker_buy_base_asset_volume,
            ),
            (
                BN_KLINE_TAKER_BUY_QUOTE_INDEX,
                "taker_buy_quote_asset_volume",
                self.taker_buy_quote_asset_volume,
            ),
        ];
        for (index, field, value) in decimals {
            if !value.is_finite() {
                return Err(BnKlineRowError::NonFinite {
                    index,
                    field,
                    value: value.to_string(),
                });
            }
            if value < 0.0 {
                return Err(BnKlineRowError::NegativeValue {
                    index,
                    field,
                    value: value.to_string(),
                });
            }
        }
        if self.open_time_ms < 0 {
            return Err(BnKlineRowError::NegativeValue {
                index: BN_KLINE_OPEN_TIME_INDEX,
                field: "open_time",
                value: self.open_time_ms.to_string(),
            });
        }
        if self.close_time_ms < self.open_time_ms {
            return Err(BnKlineRowError::Inconsistent {
                reason: "close_time is before open_time",
            });
        }
        if self.high < self.low {
            return Err(BnKlineRowError::Inconsistent {
                reason: "high is below low",
            });
        }
        if self.open > self.high || self.close > self.high {
            return Err(BnKlineRowError::Inconsistent {
                reason: "open or close is above high",
            });
        }
        if self.open < self.low || self.close < self.low {
            return Err(BnKlineRowError::Inconsistent {
                reason: "open or close is below low",
            });
        }
        if self.taker_buy_base_asset_volume > self.volume + tolerance(self.volume) {
            return Err(BnKlineRowError::Inconsistent {
                reason: "taker buy base volume exceeds total volume",
            });
        }
        if self.taker_buy_quote_asset_volume
            > self.quote_asset_volume + tolerance(self.quote_asset_volume)
        {
            return Err(BnKlineRowError::Inconsistent {
                reason: "taker buy quote volume exceeds quote asset volume",
            });
        }
        Ok(())
    }

    /// Candle duration in milliseconds (`close_time - open_time`),
    /// using checked arithmetic; `None` on overflow.
    pub fn duration_ms(&self) -> Option<i64> {
        self.close_time_ms.checked_sub(self.open_time_ms)
    }

    /// True when the candle closed above its open.
    pub fn is_bullish(&self) -> bool {
        self.close > self.open
    }

    /// True when the candle closed below its open.
    pub fn is_bearish(&self) -> bool {
        self.close < self.open
    }

    /// True when open and close differ by at most `epsilon` in
    /// absolute terms. A negative or non-finite `epsilon` is treated
    /// as zero, so only an exactly flat candle qualifies.
    pub fn is_flat(&self, epsilon: f64) -> bool {
        let bound = if epsilon.is_finite() && epsilon > 0.0 {
            epsilon
        } else {
            0.0
        };
        (self.close - self.open).abs() <= bound
    }

    /// Full price range of the candle, `high - low`.
    pub fn range(&self) -> f64 {
        self.high - self.low
    }

    /// Absolute body size of the candle, `|close - open|`.
    pub fn body(&self) -> f64 {
        (self.close - self.open).abs()
    }

    /// Signed price change over the candle, `close - open`.
    pub fn change(&self) -> f64 {
        self.close - self.open
    }

    /// Percentage change from open to close, or `None` when the open
    /// price is zero (division would be undefined).
    pub fn change_percent(&self) -> Option<f64> {
        if self.open > 0.0 {
            Some((self.close - self.open) / self.open * 100.0)
        } else {
            None
        }
    }

    /// Midpoint of the candle range, `(high + low) / 2`.
    pub fn mid_price(&self) -> f64 {
        (self.high + self.low) / 2.0
    }

    /// Typical price, `(high + low + close) / 3`.
    pub fn typical_price(&self) -> f64 {
        (self.high + self.low + self.close) / 3.0
    }

    /// Volume-weighted average price implied by the row,
    /// `quote_asset_volume / volume`, or `None` when no base volume
    /// traded.
    pub fn vwap(&self) -> Option<f64> {
        if self.volume > 0.0 {
            Some(self.quote_asset_volume / self.volume)
        } else {
            None
        }
    }
}

/// Small relative tolerance used when comparing a part against its
/// total after decimal-to-`f64` conversion.
pub fn tolerance(total: f64) -> f64 {
    total.abs().max(1.0) * 1e-9
}

/// Parses one Binance kline row of string slices into typed values.
/// Equivalent to [`BnKlineRow::parse_row`].
pub fn parse_bn_kline_row(fields: &[&str]) -> Result<BnKlineRow, BnKlineRowError> {
    BnKlineRow::parse_row(fields)
}

/// Parses many rows, preserving one result per input row so a single
/// malformed candle does not discard the rest of the batch. An empty
/// input yields an empty output.
pub fn parse_bn_kline_rows(rows: &[Vec<String>]) -> Vec<Result<BnKlineRow, BnKlineRowError>> {
    rows.iter()
        .map(|row| BnKlineRow::parse_row_strings(row))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_binance_example() {
        let fields = [
            "1499040000000",
            "0.01634790",
            "0.80000000",
            "0.01575800",
            "0.01577100",
            "148976.11427815",
            "1499644799999",
            "2434.19055334",
            "308",
            "1756.87402397",
            "28.46694368",
            "0",
        ];
        let row = BnKlineRow::parse_row(&fields).expect("canonical row parses");
        assert_eq!(row.open_time_ms, 1_499_040_000_000);
        assert_eq!(row.close_time_ms, 1_499_644_799_999);
        assert_eq!(row.number_of_trades, 308);
        assert!((row.open - 0.01634790).abs() < 1e-12);
        assert!((row.high - 0.8).abs() < 1e-12);
        assert!((row.low - 0.015758).abs() < 1e-12);
        assert!((row.close - 0.015771).abs() < 1e-12);
        assert!((row.volume - 148_976.11427815).abs() < 1e-6);
        assert!((row.quote_asset_volume - 2434.19055334).abs() < 1e-8);
        assert!((row.taker_buy_base_asset_volume - 1756.87402397).abs() < 1e-8);
        assert!(row.is_bearish());
        assert!(!row.is_bullish());
        assert_eq!(row.duration_ms(), Some(604_799_999));
    }

    #[test]
    fn parses_owned_strings_quotes_and_missing_ignore_field() {
        let fields: Vec<String> = [
            " 1700000000000 ",
            "\"100.0\"",
            "\"110.5\"",
            "\"99.5\"",
            "\"105.25\"",
            "\"12.5\"",
            "1700000059999",
            "\"1312.5\"",
            "42",
            "\"7.5\"",
            "\"787.5\"",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(fields.len(), BN_KLINE_MIN_FIELD_COUNT);
        let row = BnKlineRow::parse_row_strings(&fields).expect("row parses");
        assert!(row.is_bullish());
        assert!((row.close - 105.25).abs() < 1e-12);
        assert_eq!(row.number_of_trades, 42);
        assert_eq!(row.duration_ms(), Some(59_999));
        assert_eq!(bn_kline_field_name(BN_KLINE_CLOSE_INDEX), Some("close"));
        assert_eq!(bn_kline_field_name(BN_KLINE_FIELD_COUNT), None);
    }

    #[test]
    fn rejects_short_and_empty_rows_without_panicking() {
        assert_eq!(
            BnKlineRow::parse_row(&[]),
            Err(BnKlineRowError::TooFewFields {
                expected: BN_KLINE_MIN_FIELD_COUNT,
                actual: 0,
            })
        );
        assert_eq!(
            parse_bn_kline_row(&["1700000000000", "100.0"]),
            Err(BnKlineRowError::TooFewFields {
                expected: BN_KLINE_MIN_FIELD_COUNT,
                actual: 2,
            })
        );
        let mut fields = ["0"; BN_KLINE_FIELD_COUNT];
        fields[BN_KLINE_OPEN_INDEX] = "  ";
        assert_eq!(
            BnKlineRow::parse_row(&fields),
            Err(BnKlineRowError::EmptyField {
                index: BN_KLINE_OPEN_INDEX,
                field: "open",
            })
        );
        assert!(parse_bn_kline_rows(&[]).is_empty());
    }

    #[test]
    fn rejects_invalid_negative_and_non_finite_values() {
        let base = [
            "1700000000000",
            "100.0",
            "110.0",
            "90.0",
            "105.0",
            "10.0",
            "1700000059999",
            "1050.0",
            "5",
            "4.0",
            "420.0",
            "0",
        ];
        let mut bad_decimal = base;
        bad_decimal[BN_KLINE_CLOSE_INDEX] = "not-a-price";
        assert!(matches!(
            BnKlineRow::parse_row(&bad_decimal),
            Err(BnKlineRowError::InvalidDecimal { field: "close", .. })
        ));

        let mut negative = base;
        negative[BN_KLINE_VOLUME_INDEX] = "-1.0";
        assert!(matches!(
            BnKlineRow::parse_row(&negative),
            Err(BnKlineRowError::NegativeValue {
                field: "volume",
                ..
            })
        ));

        let mut nan = base;
        nan[BN_KLINE_HIGH_INDEX] = "NaN";
        assert!(matches!(
            BnKlineRow::parse_row(&nan),
            Err(BnKlineRowError::NonFinite { field: "high", .. })
        ));

        let mut bad_trades = base;
        bad_trades[BN_KLINE_TRADES_INDEX] = "-3";
        assert!(matches!(
            BnKlineRow::parse_row(&bad_trades),
            Err(BnKlineRowError::NegativeValue {
                field: "number_of_trades",
                ..
            })
        ));

        let mut bad_time = base;
        bad_time[BN_KLINE_OPEN_TIME_INDEX] = "yesterday";
        assert!(matches!(
            BnKlineRow::parse_row(&bad_time),
            Err(BnKlineRowError::InvalidInteger {
                field: "open_time",
                ..
            })
        ));
    }

    #[test]
    fn rejects_inconsistent_rows() {
        let mut high_below_low = [
            "1700000000000",
            "100.0",
            "90.0",
            "110.0",
            "100.0",
            "10.0",
            "1700000059999",
            "1000.0",
            "5",
            "4.0",
            "400.0",
            "0",
        ];
        assert!(matches!(
            BnKlineRow::parse_row(&high_below_low),
            Err(BnKlineRowError::Inconsistent { .. })
        ));

        high_below_low[BN_KLINE_HIGH_INDEX] = "110.0";
        high_below_low[BN_KLINE_LOW_INDEX] = "90.0";
        high_below_low[BN_KLINE_CLOSE_TIME_INDEX] = "1699999999999";
        assert!(matches!(
            BnKlineRow::parse_row(&high_below_low),
            Err(BnKlineRowError::Inconsistent { .. })
        ));

        let mut taker_exceeds_total = high_below_low;
        taker_exceeds_total[BN_KLINE_CLOSE_TIME_INDEX] = "1700000059999";
        taker_exceeds_total[BN_KLINE_TAKER_BUY_BASE_INDEX] = "11.0";
        assert!(matches!(
            BnKlineRow::parse_row(&taker_exceeds_total),
            Err(BnKlineRowError::Inconsistent { .. })
        ));
    }

    #[test]
    fn derived_metrics_use_epsilon_comparisons() {
        let fields = [
            "1700000000000",
            "100.0",
            "110.0",
            "90.0",
            "105.0",
            "10.0",
            "1700000059999",
            "1020.0",
            "5",
            "4.0",
            "408.0",
            "0",
        ];
        let row = parse_bn_kline_row(&fields).expect("row parses");
        assert!((row.range() - 20.0).abs() < 1e-12);
        assert!((row.body() - 5.0).abs() < 1e-12);
        assert!((row.change() - 5.0).abs() < 1e-12);
        assert!((row.mid_price() - 100.0).abs() < 1e-12);
        assert!((row.typical_price() - 305.0 / 3.0).abs() < 1e-12);
        match row.change_percent() {
            Some(pct) => assert!((pct - 5.0).abs() < 1e-12),
            None => panic!("change_percent should be present for nonzero open"),
        }
        match row.vwap() {
            Some(vwap) => assert!((vwap - 102.0).abs() < 1e-12),
            None => panic!("vwap should be present for nonzero volume"),
        }
        assert!(!row.is_flat(1e-9));
        assert!(row.is_flat(10.0));
    }

    #[test]
    fn zero_volume_and_zero_open_yield_none_metrics() {
        let fields = [
            "1700000000000",
            "0",
            "0",
            "0",
            "0",
            "0",
            "1700000059999",
            "0",
            "0",
            "0",
            "0",
            "0",
        ];
        let row = BnKlineRow::parse_row(&fields).expect("flat zero row parses");
        assert!(row.is_flat(0.0));
        assert_eq!(row.vwap(), None);
        assert_eq!(row.change_percent(), None);
        assert_eq!(row.number_of_trades, 0);
    }

    #[test]
    fn batch_parsing_keeps_per_row_results() {
        let good: Vec<String> = [
            "1700000000000",
            "100.0",
            "110.0",
            "90.0",
            "105.0",
            "10.0",
            "1700000059999",
            "1050.0",
            "5",
            "4.0",
            "420.0",
            "0",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let bad: Vec<String> = vec!["only".to_string(), "two".to_string()];
        let results = parse_bn_kline_rows(&[good, bad]);
        assert_eq!(results.len(), 2);
        assert!(results[0].is_ok());
        assert!(matches!(
            results[1],
            Err(BnKlineRowError::TooFewFields { actual: 2, .. })
        ));
    }
}
