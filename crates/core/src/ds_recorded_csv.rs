//! Parsing and validation of recorded candle CSV data.
//!
//! The Step 4 recorded dataset (`data/btcusdt_15m_recorded.csv`,
//! from the public Binance archive at data.binance.vision) holds one
//! closed 15-minute candle per row:
//! `open_time_ms,open,high,low,close,volume`. This standalone,
//! std-only module turns CSV text into validated [`RecordedCandle`]
//! values or a line-numbered [`RecordedCsvError`]; it does no I/O
//! and no trading logic. Parsing is strict on purpose: silently
//! repairing recorded data would make backtest results dishonest,
//! so malformed rows, impossible OHLC values, and non-increasing
//! timestamps are hard errors, never skipped or clamped.

use std::fmt;

/// Exact header expected atop a recorded CSV file; optional when
/// parsing, but a header-like first line must match it (field
/// whitespace ignored).
pub const RECORDED_CSV_HEADER: &str = "open_time_ms,open,high,low,close,volume";

/// Number of comma-separated fields in every recorded CSV row.
pub const RECORDED_CSV_FIELD_COUNT: usize = 6;

/// Field names in column order, used in error messages.
const FIELD_NAMES: [&str; RECORDED_CSV_FIELD_COUNT] =
    ["open_time_ms", "open", "high", "low", "close", "volume"];

/// One validated recorded candle (a single closed bar), values kept
/// exactly as recorded: `open_time_ms` is bar open time in ms since
/// the Unix epoch (UTC); the rest are prices and base volume.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecordedCandle {
    pub open_time_ms: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

/// Everything that can go wrong parsing recorded CSV text. Line
/// numbers are 1-based, counting header and blank lines.
#[derive(Debug, Clone, PartialEq)]
pub enum RecordedCsvError {
    /// The input contained no data rows at all.
    EmptyInput,
    /// First line looked like a header but was not the expected one.
    BadHeader { line: usize, found: String },
    /// A data row did not have exactly [`RECORDED_CSV_FIELD_COUNT`] fields.
    WrongFieldCount { line: usize, found: usize },
    /// A field could not be parsed as its numeric type.
    InvalidNumber {
        line: usize,
        field: &'static str,
        value: String,
    },
    /// A price or volume field parsed but was NaN or infinite.
    NonFinite { line: usize, field: &'static str },
    /// A candle failed OHLC/volume sanity validation.
    InvalidCandle { line: usize, reason: &'static str },
    /// Timestamps must strictly increase; this row did not.
    NonMonotonicTime {
        line: usize,
        previous_ms: i64,
        current_ms: i64,
    },
}

impl fmt::Display for RecordedCsvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecordedCsvError::EmptyInput => write!(f, "recorded CSV contains no data rows"),
            RecordedCsvError::BadHeader { line, found } => write!(
                f,
                "line {line}: bad header {found:?}, expected {RECORDED_CSV_HEADER:?}"
            ),
            RecordedCsvError::WrongFieldCount { line, found } => write!(
                f,
                "line {line}: expected {RECORDED_CSV_FIELD_COUNT} fields, found {found}"
            ),
            RecordedCsvError::InvalidNumber { line, field, value } => {
                write!(f, "line {line}: field {field} is not a number: {value:?}")
            }
            RecordedCsvError::NonFinite { line, field } => {
                write!(f, "line {line}: field {field} is not finite")
            }
            RecordedCsvError::InvalidCandle { line, reason } => {
                write!(f, "line {line}: invalid candle: {reason}")
            }
            RecordedCsvError::NonMonotonicTime {
                line,
                previous_ms,
                current_ms,
            } => write!(
                f,
                "line {line}: open_time_ms {current_ms} does not increase \
                 after previous {previous_ms}"
            ),
        }
    }
}

impl std::error::Error for RecordedCsvError {}

/// Parses and validates a whole recorded CSV document.
///
/// A leading BOM is tolerated; blank lines are skipped; CRLF is
/// fine. The first non-blank line may be [`RECORDED_CSV_HEADER`]
/// (field whitespace ignored); a letter-leading first line that is
/// not that header is [`RecordedCsvError::BadHeader`], and
/// headerless data is accepted. Every row needs six fields, finite
/// positive prices, non-negative volume, `low <= open, close <=
/// high`, and strictly increasing `open_time_ms`. The first error
/// wins with no partial result, so callers never backtest on
/// silently truncated data.
pub fn parse_recorded_csv(text: &str) -> Result<Vec<RecordedCandle>, RecordedCsvError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut candles: Vec<RecordedCandle> = Vec::new();
    let mut seen_first_line = false;
    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if !seen_first_line {
            seen_first_line = true;
            if line.starts_with(|c: char| c.is_ascii_alphabetic()) {
                if normalize_header(line) == RECORDED_CSV_HEADER {
                    continue;
                }
                return Err(RecordedCsvError::BadHeader {
                    line: line_no,
                    found: line.to_string(),
                });
            }
        }
        let candle = parse_recorded_row(line_no, line)?;
        if let Some(previous) = candles.last() {
            if candle.open_time_ms <= previous.open_time_ms {
                return Err(RecordedCsvError::NonMonotonicTime {
                    line: line_no,
                    previous_ms: previous.open_time_ms,
                    current_ms: candle.open_time_ms,
                });
            }
        }
        candles.push(candle);
    }
    if candles.is_empty() {
        return Err(RecordedCsvError::EmptyInput);
    }
    Ok(candles)
}

/// Parses and validates one data row (no header, no newline).
/// `line_no` only labels errors: pass the row's 1-based position in
/// its source file, or `1` for a standalone row.
pub fn parse_recorded_row(line_no: usize, line: &str) -> Result<RecordedCandle, RecordedCsvError> {
    let fields: Vec<&str> = line.split(',').map(str::trim).collect();
    if fields.len() != RECORDED_CSV_FIELD_COUNT {
        return Err(RecordedCsvError::WrongFieldCount {
            line: line_no,
            found: fields.len(),
        });
    }
    let invalid_number = |index: usize| RecordedCsvError::InvalidNumber {
        line: line_no,
        field: FIELD_NAMES[index],
        value: fields[index].to_string(),
    };
    let open_time_ms = fields[0].parse::<i64>().map_err(|_| invalid_number(0))?;
    let mut numbers = [0.0_f64; 5];
    for (slot, index) in (1..RECORDED_CSV_FIELD_COUNT).enumerate() {
        let value = fields[index]
            .parse::<f64>()
            .map_err(|_| invalid_number(index))?;
        if !value.is_finite() {
            return Err(RecordedCsvError::NonFinite {
                line: line_no,
                field: FIELD_NAMES[index],
            });
        }
        numbers[slot] = value;
    }
    let candle = RecordedCandle {
        open_time_ms,
        open: numbers[0],
        high: numbers[1],
        low: numbers[2],
        close: numbers[3],
        volume: numbers[4],
    };
    validate_candle(line_no, &candle)?;
    Ok(candle)
}

/// Checks one candle for physical sanity: non-negative timestamp,
/// finite positive prices, finite non-negative volume, range
/// containing both open and close.
pub fn validate_candle(line_no: usize, candle: &RecordedCandle) -> Result<(), RecordedCsvError> {
    let invalid = |reason: &'static str| RecordedCsvError::InvalidCandle {
        line: line_no,
        reason,
    };
    if candle.open_time_ms < 0 {
        return Err(invalid("open_time_ms is negative"));
    }
    for (name, price) in [
        ("open", candle.open),
        ("high", candle.high),
        ("low", candle.low),
        ("close", candle.close),
    ] {
        if !price.is_finite() {
            return Err(RecordedCsvError::NonFinite {
                line: line_no,
                field: name,
            });
        }
        if price <= 0.0 {
            return Err(invalid("price is not positive"));
        }
    }
    if !candle.volume.is_finite() {
        return Err(RecordedCsvError::NonFinite {
            line: line_no,
            field: "volume",
        });
    }
    if candle.volume < 0.0 {
        return Err(invalid("volume is negative"));
    }
    if candle.high < candle.low {
        return Err(invalid("high is below low"));
    }
    if candle.high < candle.open.max(candle.close) {
        return Err(invalid("high is below open or close"));
    }
    if candle.low > candle.open.min(candle.close) {
        return Err(invalid("low is above open or close"));
    }
    Ok(())
}

/// Extracts the close-price series in candle order.
pub fn close_series(candles: &[RecordedCandle]) -> Vec<f64> {
    candles.iter().map(|candle| candle.close).collect()
}

/// Trims header field whitespace for comparison with the canonical.
fn normalize_header(line: &str) -> String {
    line.split(',')
        .map(str::trim)
        .collect::<Vec<&str>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "open_time_ms,open,high,low,close,volume\n\
        1756684800000,108000.0,108500.5,107900.25,108400.0,123.456\n\
        1756685700000,108400.0,108900.0,108100.0,108750.5,98.0\n\
        1756686600000,108750.5,108800.0,108000.0,108100.25,0.0\n";

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn parses_header_and_rows() {
        let candles = parse_recorded_csv(SAMPLE).expect("sample parses");
        assert_eq!(candles.len(), 3);
        assert_eq!(candles[0].open_time_ms, 1_756_684_800_000);
        assert_close(candles[0].high, 108_500.5);
        assert_close(candles[1].close, 108_750.5);
        assert_close(candles[2].volume, 0.0);
    }

    #[test]
    fn parses_headerless_crlf_and_blank_lines() {
        let text = "\r\n1000,10.0,11.0,9.5,10.5,1.25\r\n\r\n2000,10.5,11.5,10.0,11.0,2.5\r\n";
        let candles = parse_recorded_csv(text).expect("headerless parses");
        assert_eq!(candles.len(), 2);
        assert_close(candles[1].close, 11.0);
    }

    #[test]
    fn rejects_empty_header_only_and_wrong_header() {
        assert_eq!(parse_recorded_csv(""), Err(RecordedCsvError::EmptyInput));
        assert_eq!(
            parse_recorded_csv("open_time_ms,open,high,low,close,volume\n"),
            Err(RecordedCsvError::EmptyInput)
        );
        let bad = "time,open,high,low,close,volume\n1000,10,11,9,10,1\n";
        assert!(matches!(
            parse_recorded_csv(bad),
            Err(RecordedCsvError::BadHeader { line: 1, .. })
        ));
    }

    #[test]
    fn rejects_wrong_field_count_with_line_number() {
        let text = "open_time_ms,open,high,low,close,volume\n1000,10,11,9,10\n";
        assert_eq!(
            parse_recorded_csv(text),
            Err(RecordedCsvError::WrongFieldCount { line: 2, found: 5 })
        );
    }

    #[test]
    fn rejects_non_numeric_and_non_finite_fields() {
        assert!(matches!(
            parse_recorded_row(7, "1000,ten,11,9,10,1"),
            Err(RecordedCsvError::InvalidNumber {
                line: 7,
                field: "open",
                ..
            })
        ));
        assert_eq!(
            parse_recorded_row(1, "1000,10,inf,9,10,1"),
            Err(RecordedCsvError::NonFinite {
                line: 1,
                field: "high"
            })
        );
    }

    #[test]
    fn rejects_impossible_ohlc_and_negative_volume() {
        for row in [
            "1000,10,10.5,9,11,1",    // high below close
            "1000,10,11,10.5,10.8,1", // low above open
            "1000,10,11,9,10,-1",     // negative volume
            "1000,0,11,9,10,1",       // non-positive price
        ] {
            assert!(
                matches!(
                    parse_recorded_row(1, row),
                    Err(RecordedCsvError::InvalidCandle { .. })
                ),
                "row should be rejected: {row}"
            );
        }
    }

    #[test]
    fn rejects_non_increasing_timestamps() {
        let text = "2000,10,11,9,10,1\n2000,10,11,9,10,1\n";
        assert_eq!(
            parse_recorded_csv(text),
            Err(RecordedCsvError::NonMonotonicTime {
                line: 2,
                previous_ms: 2000,
                current_ms: 2000,
            })
        );
    }

    #[test]
    fn close_series_extracts_closes_in_order() {
        let candles = parse_recorded_csv(SAMPLE).expect("sample parses");
        let closes = close_series(&candles);
        assert_eq!(closes.len(), 3);
        assert_close(closes[0], 108_400.0);
        assert_close(closes[2], 108_100.25);
        assert!(close_series(&[]).is_empty());
    }

    #[test]
    fn error_display_mentions_line_and_reason() {
        let err = parse_recorded_row(3, "1000,10,11,9,10").expect_err("short row fails");
        let message = err.to_string();
        assert!(message.contains("line 3"), "message was: {message}");
        assert!(message.contains("6 fields"), "message was: {message}");
    }
}
