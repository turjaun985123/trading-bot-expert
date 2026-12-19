//! Candle CSV line encoding and decoding for the candle store.
//!
//! Each stored candle is one CSV line with exactly six fields:
//!
//! ```text
//! open_time,open,high,low,close,volume
//! ```
//!
//! `open_time` is a non-negative integer count of milliseconds. The other
//! five fields are non-negative decimal strings, kept exactly as written so
//! trailing zeros and full exchange precision survive a round trip without
//! going through binary floating point. A valid decimal string is ASCII
//! digits with at most one decimal point, at least one digit before the
//! point, and at least one digit after it when a point is present. Signs,
//! exponents, spaces, and thousands separators are rejected.
//!
//! This module is pure logic: it performs no file or network I/O. Callers
//! own reading and writing the lines this module produces and parses. The
//! first strategy stored with it is BTCUSDT on the 15m timeframe, but the
//! line format itself is symbol- and timeframe-agnostic.

use std::cmp::Ordering;
use std::fmt;

/// Header line naming the six candle CSV fields, in order.
pub const CANDLE_CSV_HEADER: &str = "open_time,open,high,low,close,volume";

/// The six candle CSV field names, in order.
pub const CANDLE_CSV_FIELDS: [&str; 6] = ["open_time", "open", "high", "low", "close", "volume"];

/// Number of fields in one candle CSV line.
pub const CANDLE_CSV_FIELD_COUNT: usize = 6;

/// Maximum accepted length, in bytes, of one decimal string field.
pub const MAX_DECIMAL_BYTES: usize = 64;

/// Maximum accepted length, in bytes, of one candle CSV line.
pub const MAX_CANDLE_CSV_LINE_BYTES: usize = 512;

/// Why a candle CSV line or record could not be encoded or decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CandleCsvError {
    /// The line was empty or only whitespace.
    EmptyLine,
    /// A header line was given where a data line was expected.
    UnexpectedHeader,
    /// The line did not contain exactly the expected number of fields.
    WrongFieldCount {
        /// Number of fields a candle CSV line must have.
        expected: usize,
        /// Number of fields the line actually had.
        found: usize,
    },
    /// The `open_time` field was not an integer.
    InvalidOpenTime(String),
    /// The `open_time` field was a negative integer.
    NegativeOpenTime(i64),
    /// A price or volume field was not a valid decimal string.
    InvalidDecimal {
        /// Name of the offending field, such as `"close"`.
        field: &'static str,
        /// The rejected field text.
        value: String,
    },
    /// A decimal string field exceeded [`MAX_DECIMAL_BYTES`].
    DecimalTooLong {
        /// Name of the offending field, such as `"volume"`.
        field: &'static str,
        /// Maximum accepted length in bytes.
        max_bytes: usize,
        /// Length of the rejected field in bytes.
        found_bytes: usize,
    },
    /// A whole line exceeded [`MAX_CANDLE_CSV_LINE_BYTES`].
    LineTooLong {
        /// Maximum accepted length in bytes.
        max_bytes: usize,
        /// Length of the rejected line in bytes.
        found_bytes: usize,
    },
    /// One line of a multi-line CSV text failed to decode.
    MalformedLine {
        /// One-based number of the offending line within the text.
        line_number: usize,
        /// Description of why that line failed to decode.
        reason: String,
    },
}

impl fmt::Display for CandleCsvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyLine => write!(f, "empty candle CSV line"),
            Self::UnexpectedHeader => write!(f, "unexpected candle CSV header"),
            Self::WrongFieldCount { expected, found } => {
                write!(f, "expected {expected} fields, found {found}")
            }
            Self::InvalidOpenTime(value) => write!(f, "invalid open_time: {value:?}"),
            Self::NegativeOpenTime(value) => write!(f, "negative open_time: {value}"),
            Self::InvalidDecimal { field, value } => {
                write!(f, "invalid decimal for {field}: {value:?}")
            }
            Self::DecimalTooLong {
                field,
                max_bytes,
                found_bytes,
            } => {
                write!(
                    f,
                    "decimal for {field} is {found_bytes} bytes, max {max_bytes}"
                )
            }
            Self::LineTooLong {
                max_bytes,
                found_bytes,
            } => {
                write!(f, "candle CSV line is {found_bytes} bytes, max {max_bytes}")
            }
            Self::MalformedLine {
                line_number,
                reason,
            } => {
                write!(f, "line {line_number}: {reason}")
            }
        }
    }
}

impl std::error::Error for CandleCsvError {}

/// One candle as stored in a CSV file, with prices and volume kept as the
/// exact decimal strings they were written with.
///
/// Fields are public for easy inspection, but [`CandleCsvRecord::new`] and
/// [`CandleCsvRecord::decode_line`] are the validating constructors, and
/// [`CandleCsvRecord::encode_line`] re-validates before writing, so a
/// record built field-by-field cannot silently produce a malformed line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandleCsvRecord {
    /// Candle open time in milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Open price as a decimal string.
    pub open: String,
    /// High price as a decimal string.
    pub high: String,
    /// Low price as a decimal string.
    pub low: String,
    /// Close price as a decimal string.
    pub close: String,
    /// Traded volume as a decimal string.
    pub volume: String,
}

impl CandleCsvRecord {
    /// Builds a record from its six fields, validating each one.
    pub fn new(
        open_time_ms: i64,
        open: &str,
        high: &str,
        low: &str,
        close: &str,
        volume: &str,
    ) -> Result<Self, CandleCsvError> {
        let record = Self {
            open_time_ms,
            open: open.to_owned(),
            high: high.to_owned(),
            low: low.to_owned(),
            close: close.to_owned(),
            volume: volume.to_owned(),
        };
        record.validate()?;
        Ok(record)
    }

    /// Checks that the open time is non-negative and every price and the
    /// volume are valid decimal strings.
    pub fn validate(&self) -> Result<(), CandleCsvError> {
        if self.open_time_ms < 0 {
            return Err(CandleCsvError::NegativeOpenTime(self.open_time_ms));
        }
        validate_decimal_string("open", &self.open)?;
        validate_decimal_string("high", &self.high)?;
        validate_decimal_string("low", &self.low)?;
        validate_decimal_string("close", &self.close)?;
        validate_decimal_string("volume", &self.volume)?;
        Ok(())
    }

    /// Encodes the record as one CSV line without a trailing newline, in
    /// `open_time,open,high,low,close,volume` order.
    pub fn encode_line(&self) -> Result<String, CandleCsvError> {
        self.validate()?;
        let mut line = self.open_time_ms.to_string();
        for value in [&self.open, &self.high, &self.low, &self.close, &self.volume] {
            line.push(',');
            line.push_str(value);
        }
        Ok(line)
    }

    /// Decodes one CSV data line. Surrounding whitespace and a trailing
    /// carriage return or newline are tolerated, as is whitespace around
    /// individual fields. A header line is rejected; use
    /// [`decode_candle_csv`] for whole files that may carry one.
    pub fn decode_line(line: &str) -> Result<Self, CandleCsvError> {
        if line.len() > MAX_CANDLE_CSV_LINE_BYTES {
            return Err(CandleCsvError::LineTooLong {
                max_bytes: MAX_CANDLE_CSV_LINE_BYTES,
                found_bytes: line.len(),
            });
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Err(CandleCsvError::EmptyLine);
        }
        if is_candle_csv_header(trimmed) {
            return Err(CandleCsvError::UnexpectedHeader);
        }
        let fields: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        let found = fields.len();
        let [open_time, open, high, low, close, volume] = fields.as_slice() else {
            return Err(CandleCsvError::WrongFieldCount {
                expected: CANDLE_CSV_FIELD_COUNT,
                found,
            });
        };
        let open_time_ms = match open_time.parse::<i64>() {
            Ok(value) => value,
            Err(_) => {
                return Err(CandleCsvError::InvalidOpenTime((*open_time).to_owned()));
            }
        };
        Self::new(open_time_ms, open, high, low, close, volume)
    }

    /// True when the prices are mutually consistent: high is at least the
    /// open and close, low is at most the open and close, and high is at
    /// least low. Compared as decimal strings, so no precision is lost.
    /// Decoding does not require this; it is a separate integrity check.
    pub fn is_ohlc_consistent(&self) -> bool {
        decimal_at_least(&self.high, &self.open)
            && decimal_at_least(&self.high, &self.close)
            && decimal_at_least(&self.open, &self.low)
            && decimal_at_least(&self.close, &self.low)
            && decimal_at_least(&self.high, &self.low)
    }

    /// Open price as `f64`, or `None` if it is not a finite decimal.
    pub fn open_f64(&self) -> Option<f64> {
        decimal_string_to_f64(&self.open)
    }

    /// High price as `f64`, or `None` if it is not a finite decimal.
    pub fn high_f64(&self) -> Option<f64> {
        decimal_string_to_f64(&self.high)
    }

    /// Low price as `f64`, or `None` if it is not a finite decimal.
    pub fn low_f64(&self) -> Option<f64> {
        decimal_string_to_f64(&self.low)
    }

    /// Close price as `f64`, or `None` if it is not a finite decimal.
    pub fn close_f64(&self) -> Option<f64> {
        decimal_string_to_f64(&self.close)
    }

    /// Volume as `f64`, or `None` if it is not a finite decimal.
    pub fn volume_f64(&self) -> Option<f64> {
        decimal_string_to_f64(&self.volume)
    }
}

/// Encodes one record as a candle CSV line. See
/// [`CandleCsvRecord::encode_line`].
pub fn encode_candle_csv_line(record: &CandleCsvRecord) -> Result<String, CandleCsvError> {
    record.encode_line()
}

/// Decodes one candle CSV data line. See [`CandleCsvRecord::decode_line`].
pub fn decode_candle_csv_line(line: &str) -> Result<CandleCsvRecord, CandleCsvError> {
    CandleCsvRecord::decode_line(line)
}

/// Encodes records as CSV text, one line per record, each line terminated
/// by `\n`. With `include_header`, the header line comes first. Encoding
/// stops at the first invalid record.
pub fn encode_candle_csv(
    records: &[CandleCsvRecord],
    include_header: bool,
) -> Result<String, CandleCsvError> {
    let mut text = String::new();
    if include_header {
        text.push_str(CANDLE_CSV_HEADER);
        text.push('\n');
    }
    for record in records {
        text.push_str(&record.encode_line()?);
        text.push('\n');
    }
    Ok(text)
}

/// Decodes CSV text into records. Blank lines are skipped, and header
/// lines are skipped wherever they appear, so files with or without a
/// header both decode. The first malformed data line fails the whole
/// decode with its one-based line number.
pub fn decode_candle_csv(text: &str) -> Result<Vec<CandleCsvRecord>, CandleCsvError> {
    let mut records = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() || is_candle_csv_header(line) {
            continue;
        }
        match CandleCsvRecord::decode_line(line) {
            Ok(record) => records.push(record),
            Err(error) => {
                return Err(CandleCsvError::MalformedLine {
                    line_number: index.saturating_add(1),
                    reason: error.to_string(),
                });
            }
        }
    }
    Ok(records)
}

/// True when the line is the candle CSV header, ignoring surrounding
/// whitespace, whitespace around fields, and letter case.
pub fn is_candle_csv_header(line: &str) -> bool {
    let fields: Vec<&str> = line.trim().split(',').map(str::trim).collect();
    if fields.len() != CANDLE_CSV_FIELD_COUNT {
        return false;
    }
    fields
        .iter()
        .zip(CANDLE_CSV_FIELDS.iter())
        .all(|(field, expected)| field.eq_ignore_ascii_case(expected))
}

/// Validates one price or volume field as a decimal string: ASCII digits
/// with at most one decimal point, a digit before the point, and a digit
/// after it when present. `field` names the field in any error.
pub fn validate_decimal_string(field: &'static str, value: &str) -> Result<(), CandleCsvError> {
    if value.len() > MAX_DECIMAL_BYTES {
        return Err(CandleCsvError::DecimalTooLong {
            field,
            max_bytes: MAX_DECIMAL_BYTES,
            found_bytes: value.len(),
        });
    }
    let mut seen_dot = false;
    let mut digits_before_dot = 0_usize;
    let mut digits_after_dot = 0_usize;
    for ch in value.chars() {
        match ch {
            '0'..='9' => {
                if seen_dot {
                    digits_after_dot = digits_after_dot.saturating_add(1);
                } else {
                    digits_before_dot = digits_before_dot.saturating_add(1);
                }
            }
            '.' if !seen_dot => seen_dot = true,
            _ => {
                return Err(CandleCsvError::InvalidDecimal {
                    field,
                    value: value.to_owned(),
                });
            }
        }
    }
    if digits_before_dot == 0 || (seen_dot && digits_after_dot == 0) {
        return Err(CandleCsvError::InvalidDecimal {
            field,
            value: value.to_owned(),
        });
    }
    Ok(())
}

/// True when the text is a valid non-negative decimal string in the sense
/// of [`validate_decimal_string`].
pub fn is_valid_decimal_string(value: &str) -> bool {
    validate_decimal_string("value", value).is_ok()
}

/// Splits a decimal string into its integer and fractional parts. Text
/// without a decimal point yields an empty fractional part.
pub fn split_decimal(value: &str) -> (&str, &str) {
    value.split_once('.').unwrap_or((value, ""))
}

/// Compares two decimal strings by numeric value without converting to
/// floating point, so `"0.10"` equals `"0.1"` and large values keep full
/// precision. Returns `None` when either side is not a valid decimal.
pub fn compare_decimal_strings(left: &str, right: &str) -> Option<Ordering> {
    if !is_valid_decimal_string(left) || !is_valid_decimal_string(right) {
        return None;
    }
    let (left_int, left_frac) = split_decimal(left);
    let (right_int, right_frac) = split_decimal(right);
    let left_int = left_int.trim_start_matches('0');
    let right_int = right_int.trim_start_matches('0');
    if left_int.len() != right_int.len() {
        return Some(left_int.len().cmp(&right_int.len()));
    }
    if left_int != right_int {
        return Some(left_int.cmp(right_int));
    }
    let width = left_frac.len().max(right_frac.len());
    let left_padded = format!("{left_frac:0<width$}");
    let right_padded = format!("{right_frac:0<width$}");
    Some(left_padded.cmp(&right_padded))
}

/// True when `left` is numerically at least `right`, comparing decimal
/// strings exactly. False when either side is not a valid decimal.
pub fn decimal_at_least(left: &str, right: &str) -> bool {
    matches!(
        compare_decimal_strings(left, right),
        Some(Ordering::Greater | Ordering::Equal)
    )
}

/// Converts a decimal string to `f64`, returning `None` for invalid text
/// or a magnitude too large to represent finitely.
pub fn decimal_string_to_f64(value: &str) -> Option<f64> {
    if !is_valid_decimal_string(value) {
        return None;
    }
    match value.parse::<f64>() {
        Ok(parsed) if parsed.is_finite() => Some(parsed),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample_record() -> CandleCsvRecord {
        CandleCsvRecord::new(
            900_000,
            "100.00000000",
            "110.50000000",
            "95.25000000",
            "105.00000000",
            "12.34500000",
        )
        .expect("sample candle is valid")
    }

    #[test]
    fn round_trip_preserves_decimal_strings_exactly() {
        let record = sample_record();
        let line = encode_candle_csv_line(&record).expect("encode sample");
        assert_eq!(
            line,
            "900000,100.00000000,110.50000000,95.25000000,105.00000000,12.34500000"
        );
        let decoded = decode_candle_csv_line(&line).expect("decode sample");
        assert_eq!(decoded, record);
    }

    #[test]
    fn decode_tolerates_whitespace_and_crlf() {
        let line = " 900000 , 100.00 , 110.50 , 95.25 , 105.00 , 12.345 \r\n";
        let record = decode_candle_csv_line(line).expect("decode padded line");
        assert_eq!(record.open_time_ms, 900_000);
        assert_eq!(record.open, "100.00");
        assert_eq!(record.volume, "12.345");
    }

    #[test]
    fn whole_file_round_trip_with_header_and_blank_lines() {
        let first = sample_record();
        let second = CandleCsvRecord::new(1_800_000, "105", "106", "104", "105.5", "3")
            .expect("second candle is valid");
        let records = vec![first, second];
        let text = encode_candle_csv(&records, true).expect("encode file");
        assert!(text.starts_with(CANDLE_CSV_HEADER));
        let with_blanks = format!("\n{text}\n");
        let decoded = decode_candle_csv(&with_blanks).expect("decode file");
        assert_eq!(decoded, records);
    }

    #[test]
    fn header_detection_and_rejection_as_data() {
        assert!(is_candle_csv_header(CANDLE_CSV_HEADER));
        assert!(is_candle_csv_header(
            " Open_Time , OPEN ,high,low,close,volume "
        ));
        assert!(!is_candle_csv_header("open_time,open,high,low,close"));
        assert_eq!(CANDLE_CSV_FIELDS.join(","), CANDLE_CSV_HEADER);
        let result = decode_candle_csv_line(CANDLE_CSV_HEADER);
        assert_eq!(result, Err(CandleCsvError::UnexpectedHeader));
    }

    #[test]
    fn rejects_empty_short_and_long_lines() {
        assert_eq!(decode_candle_csv_line(""), Err(CandleCsvError::EmptyLine));
        assert_eq!(
            decode_candle_csv_line("   "),
            Err(CandleCsvError::EmptyLine)
        );
        let error = decode_candle_csv_line("900000,100.00,110.50").expect_err("short line");
        assert_eq!(
            error,
            CandleCsvError::WrongFieldCount {
                expected: 6,
                found: 3
            }
        );
        let long_line = "9".repeat(MAX_CANDLE_CSV_LINE_BYTES + 1);
        let result = decode_candle_csv_line(&long_line);
        assert!(matches!(result, Err(CandleCsvError::LineTooLong { .. })));
    }

    #[test]
    fn rejects_bad_open_time_and_bad_decimals() {
        for line in [
            "soon,100,110,95,105,12",
            "-900000,100,110,95,105,12",
            "900000,-100,110,95,105,12",
            "900000,1e2,110,95,105,12",
            "900000,.5,110,95,105,12",
            "900000,100.,110,95,105,12",
            "900000,100,110,95,105,",
            "900000,100,110,95,10.5.0,12",
        ] {
            assert!(decode_candle_csv_line(line).is_err(), "line: {line}");
        }
        let result = decode_candle_csv_line("900000,100,110,95,105,-1");
        assert!(matches!(result, Err(CandleCsvError::InvalidDecimal { .. })));
    }

    #[test]
    fn encode_revalidates_records_built_field_by_field() {
        let record = CandleCsvRecord {
            open_time_ms: 900_000,
            open: "not-a-price".to_owned(),
            high: "110".to_owned(),
            low: "95".to_owned(),
            close: "105".to_owned(),
            volume: "12".to_owned(),
        };
        let result = record.encode_line();
        assert!(matches!(result, Err(CandleCsvError::InvalidDecimal { .. })));
    }

    #[test]
    fn decimal_comparison_is_exact() {
        assert_eq!(
            compare_decimal_strings("10.0", "2.999"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_decimal_strings("0.10", "0.1"),
            Some(Ordering::Equal)
        );
        assert_eq!(
            compare_decimal_strings("0007.50", "7.5"),
            Some(Ordering::Equal)
        );
        assert_eq!(
            compare_decimal_strings("0.001", "0.01"),
            Some(Ordering::Less)
        );
        assert_eq!(compare_decimal_strings("0", "0.000"), Some(Ordering::Equal));
        assert_eq!(compare_decimal_strings("1e3", "1000"), None);
        assert!(decimal_at_least("105.00000001", "105"));
        assert!(!decimal_at_least("105", "105.00000001"));
    }

    #[test]
    fn ohlc_consistency_check() {
        assert!(sample_record().is_ohlc_consistent());
        let record = CandleCsvRecord::new(0, "100", "101", "99", "105", "1").expect("valid");
        assert!(!record.is_ohlc_consistent());
    }

    #[test]
    fn numeric_accessors_and_malformed_file_line_number() {
        let record = sample_record();
        let close = record.close_f64().expect("close parses");
        assert!((close - 105.0).abs() < 1e-9);
        let volume = record.volume_f64().expect("volume parses");
        assert!((volume - 12.345).abs() < 1e-9);
        assert_eq!(decimal_string_to_f64("1e2"), None);
        let text = "900000,100,110,95,105,12\n900001,bad,110,95,105,12\n";
        let error = decode_candle_csv(text).expect_err("second line is malformed");
        assert!(matches!(
            error,
            CandleCsvError::MalformedLine { line_number: 2, .. }
        ));
    }
}
