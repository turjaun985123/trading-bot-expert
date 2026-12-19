//! Archive CSV row conversion: microsecond timestamps to milliseconds.
//!
//! Raw data.binance.vision archive klines carry twelve columns
//! (`open_time,open,high,low,close,volume,close_time,...`) and, in
//! newer files, microsecond timestamps. The recorded Step 4 dataset
//! (`data/btcusdt_15m_recorded.csv`) uses six columns, ms open time.
//!
//! Rules: the open timestamp must land exactly on a millisecond (a
//! sub-ms remainder is an error, never silently dropped); the close
//! timestamp truncates, since archive close times sit one tick
//! before the next open (`...59.999999`); price/volume text is
//! preserved verbatim, while still validated as finite numbers with
//! sane OHLC ordering. Unit detection is a magnitude heuristic for
//! modern timestamps. Pure text logic: no I/O, no network.

use std::fmt;

/// Header line of the recorded dataset format.
pub const RECORDED_HEADER: &str = "open_time_ms,open,high,low,close,volume";
/// Column count of a raw archive kline row.
pub const ARCHIVE_FIELD_COUNT: usize = 12;
/// Column count of a recorded-format row (also accepted as input).
pub const RECORDED_FIELD_COUNT: usize = 6;
/// Milliseconds in one 15-minute candle interval.
pub const FIFTEEN_MIN_MS: i64 = 900_000;

/// Epoch timestamp unit: seconds, ms, us (current archive), or ns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimestampUnit {
    Seconds,
    Millis,
    Micros,
    Nanos,
}

/// A timestamp converted to ms, with sub-ms `remainder` in source `unit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MsConversion {
    pub ms: i64,
    pub remainder: i64,
    pub unit: TimestampUnit,
}

impl MsConversion {
    /// True when the source value was an exact whole millisecond.
    pub fn is_exact(self) -> bool {
        self.remainder == 0
    }
}

/// Why an archive row or timestamp could not be converted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveError {
    /// The row was empty, or the input had no data rows.
    Empty,
    /// Field count was neither archive (12) nor recorded (6); carries actual.
    WrongFieldCount(usize),
    /// Timestamp field (name, raw text) was not a positive integer.
    InvalidTimestamp(&'static str, String),
    /// Open timestamp had a sub-ms remainder (remainder, unit).
    NonExactTimestamp(i64, TimestampUnit),
    /// Numeric field (name, raw text) was not a finite number.
    InvalidNumber(&'static str, String),
    /// Prices, volume, or close/open ordering violated candle sanity.
    InvalidCandle(&'static str),
    /// Converting seconds to milliseconds overflowed `i64`.
    Overflow,
    /// Error at a 1-based input line: (line, underlying error).
    Line(usize, Box<ArchiveError>),
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArchiveError::Empty => write!(f, "archive input has no data rows"),
            ArchiveError::WrongFieldCount(actual) => write!(
                f,
                "row has {actual} fields, expected {ARCHIVE_FIELD_COUNT} or {RECORDED_FIELD_COUNT}"
            ),
            ArchiveError::InvalidTimestamp(field, value) => {
                write!(f, "{field} is not a positive integer timestamp: {value:?}")
            }
            ArchiveError::NonExactTimestamp(remainder, unit) => {
                write!(f, "open_time has sub-ms remainder {remainder} ({unit:?})")
            }
            ArchiveError::InvalidNumber(field, value) => {
                write!(f, "{field} is not a finite number: {value:?}")
            }
            ArchiveError::InvalidCandle(reason) => write!(f, "invalid candle: {reason}"),
            ArchiveError::Overflow => write!(f, "timestamp conversion overflowed i64"),
            ArchiveError::Line(line, source) => write!(f, "line {line}: {source}"),
        }
    }
}

impl std::error::Error for ArchiveError {}

/// Detect the unit of a modern epoch timestamp by magnitude
/// (s ~1.7e9, ms ~1.7e12, us ~1.7e15, ns ~1.7e18; ~2001-2100).
pub fn detect_timestamp_unit(value: i64) -> TimestampUnit {
    match value.unsigned_abs() {
        0..=99_999_999_999 => TimestampUnit::Seconds,
        100_000_000_000..=99_999_999_999_999 => TimestampUnit::Millis,
        100_000_000_000_000..=99_999_999_999_999_999 => TimestampUnit::Micros,
        _ => TimestampUnit::Nanos,
    }
}

/// Convert `value` from `unit` to ms, reporting any sub-ms remainder.
pub fn timestamp_to_ms(value: i64, unit: TimestampUnit) -> Result<MsConversion, ArchiveError> {
    let (ms, remainder) = match unit {
        TimestampUnit::Seconds => (value.checked_mul(1_000).ok_or(ArchiveError::Overflow)?, 0),
        TimestampUnit::Millis => (value, 0),
        TimestampUnit::Micros => (value / 1_000, value % 1_000),
        TimestampUnit::Nanos => (value / 1_000_000, value % 1_000_000),
    };
    Ok(MsConversion {
        ms,
        remainder,
        unit,
    })
}

/// Convert a microsecond timestamp to ms, requiring exactness.
pub fn micros_to_ms_exact(value: i64) -> Result<i64, ArchiveError> {
    let converted = timestamp_to_ms(value, TimestampUnit::Micros)?;
    if converted.is_exact() {
        Ok(converted.ms)
    } else {
        Err(ArchiveError::NonExactTimestamp(
            converted.remainder,
            TimestampUnit::Micros,
        ))
    }
}

/// Auto-detect the unit of `value` and convert it to milliseconds.
pub fn normalize_timestamp_ms(value: i64) -> Result<MsConversion, ArchiveError> {
    timestamp_to_ms(value, detect_timestamp_unit(value))
}

/// True when `open_time_ms` falls exactly on a 15-minute boundary.
pub fn is_15m_aligned(open_time_ms: i64) -> bool {
    open_time_ms.rem_euclid(FIFTEEN_MIN_MS) == 0
}

/// One archive candle in recorded form; price/volume keep their
/// original decimal text. Extras are present only for 12-column rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveCandle {
    pub open_time_ms: i64,
    pub open: String,
    pub high: String,
    pub low: String,
    pub close: String,
    pub volume: String,
    pub close_time_ms: Option<i64>,
    pub trades: Option<u64>,
}

impl ArchiveCandle {
    /// Render as one recorded-format CSV line (no trailing newline).
    pub fn to_recorded_line(&self) -> String {
        format!(
            "{},{},{},{},{},{}",
            self.open_time_ms, self.open, self.high, self.low, self.close, self.volume
        )
    }
}

fn parse_timestamp(field: &'static str, raw: &str) -> Result<MsConversion, ArchiveError> {
    let invalid = || ArchiveError::InvalidTimestamp(field, raw.trim().to_string());
    let value: i64 = raw.trim().parse().map_err(|_| invalid())?;
    if value <= 0 {
        return Err(invalid());
    }
    normalize_timestamp_ms(value)
}

fn parse_number(field: &'static str, raw: &str) -> Result<f64, ArchiveError> {
    let invalid = || ArchiveError::InvalidNumber(field, raw.trim().to_string());
    let parsed: f64 = raw.trim().parse().map_err(|_| invalid())?;
    parsed.is_finite().then_some(parsed).ok_or_else(invalid)
}

/// Parse one archive (12-column) or recorded (6-column) CSV row.
/// Open time (s/ms/us/ns) must be an exact ms; OHLC positive and
/// bracketing, volume non-negative.
pub fn parse_archive_row(line: &str) -> Result<ArchiveCandle, ArchiveError> {
    if line.trim().is_empty() {
        return Err(ArchiveError::Empty);
    }
    let fields: Vec<&str> = line.split(',').collect();
    if fields.len() != ARCHIVE_FIELD_COUNT && fields.len() != RECORDED_FIELD_COUNT {
        return Err(ArchiveError::WrongFieldCount(fields.len()));
    }
    let open_conv = parse_timestamp("open_time", fields[0])?;
    if !open_conv.is_exact() {
        return Err(ArchiveError::NonExactTimestamp(
            open_conv.remainder,
            open_conv.unit,
        ));
    }
    let open = parse_number("open", fields[1])?;
    let high = parse_number("high", fields[2])?;
    let low = parse_number("low", fields[3])?;
    let close = parse_number("close", fields[4])?;
    let volume = parse_number("volume", fields[5])?;
    if open <= 0.0 || high <= 0.0 || low <= 0.0 || close <= 0.0 {
        return Err(ArchiveError::InvalidCandle("prices must be positive"));
    }
    if high < open.max(close) || low > open.min(close) {
        return Err(ArchiveError::InvalidCandle(
            "high/low do not bracket open and close",
        ));
    }
    if volume < 0.0 {
        return Err(ArchiveError::InvalidCandle("volume must not be negative"));
    }
    let (close_time_ms, trades) = if fields.len() == ARCHIVE_FIELD_COUNT {
        let close_conv = parse_timestamp("close_time", fields[6])?;
        if close_conv.ms < open_conv.ms {
            return Err(ArchiveError::InvalidCandle("close_time precedes open_time"));
        }
        let trades: u64 = fields[8]
            .trim()
            .parse()
            .map_err(|_| ArchiveError::InvalidNumber("count", fields[8].trim().to_string()))?;
        (Some(close_conv.ms), Some(trades))
    } else {
        (None, None)
    };
    Ok(ArchiveCandle {
        open_time_ms: open_conv.ms,
        open: fields[1].trim().to_string(),
        high: fields[2].trim().to_string(),
        low: fields[3].trim().to_string(),
        close: fields[4].trim().to_string(),
        volume: fields[5].trim().to_string(),
        close_time_ms,
        trades,
    })
}

/// Convert one archive row directly to a recorded-format CSV line.
pub fn convert_archive_row(line: &str) -> Result<String, ArchiveError> {
    Ok(parse_archive_row(line)?.to_recorded_line())
}

/// Convert whole archive CSV text to recorded format (header plus
/// rows). Blank/header lines are skipped; the first bad row aborts
/// with its 1-based line number, never a silent partial dataset.
pub fn convert_archive_csv(text: &str) -> Result<String, ArchiveError> {
    let mut out = String::from(RECORDED_HEADER);
    out.push('\n');
    let mut rows = 0usize;
    for (index, line) in text.lines().enumerate() {
        let first = line.split(',').next().unwrap_or("").trim();
        if line.trim().is_empty()
            || first.eq_ignore_ascii_case("open_time")
            || first.eq_ignore_ascii_case("open_time_ms")
        {
            continue;
        }
        let converted = convert_archive_row(line)
            .map_err(|source| ArchiveError::Line(index + 1, Box::new(source)))?;
        out.push_str(&converted);
        out.push('\n');
        rows += 1;
    }
    if rows == 0 {
        return Err(ArchiveError::Empty);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // First recorded candle: 1788220800000 ms; archive form in us.
    const ARCHIVE_ROW: &str = "1788220800000000,78581.30,78796.51,78562.00,78754.74,\
        140.45653000,1788221699999999,11000000.00,12345,70.10000000,5500000.00,0";
    const RECORDED_ROW: &str = "1788220800000,78581.30,78796.51,78562.00,78754.74,140.45653000";

    #[test]
    fn detects_units_and_normalizes_each() {
        assert_eq!(detect_timestamp_unit(1_788_220_800), TimestampUnit::Seconds);
        assert_eq!(
            detect_timestamp_unit(1_788_220_800_000),
            TimestampUnit::Millis
        );
        assert_eq!(
            detect_timestamp_unit(1_788_220_800_000_000),
            TimestampUnit::Micros
        );
        assert_eq!(
            detect_timestamp_unit(1_788_220_800_000_000_000),
            TimestampUnit::Nanos
        );
        for value in [1_788_220_800, 1_788_220_800_000, 1_788_220_800_000_000] {
            assert_eq!(
                normalize_timestamp_ms(value).expect("norm").ms,
                1_788_220_800_000
            );
        }
        let nanos = normalize_timestamp_ms(1_788_220_800_000_000_000).expect("ns");
        assert_eq!(nanos.ms, 1_788_220_800_000);
        assert!(timestamp_to_ms(i64::MAX, TimestampUnit::Seconds).is_err());
        assert_eq!(
            micros_to_ms_exact(1_788_220_800_000_000),
            Ok(1_788_220_800_000)
        );
        assert!(is_15m_aligned(1_788_220_800_000) && !is_15m_aligned(1_788_220_800_001));
    }

    #[test]
    fn sub_millisecond_remainder_is_reported_not_dropped() {
        assert!(matches!(
            micros_to_ms_exact(1_788_220_800_000_500),
            Err(ArchiveError::NonExactTimestamp(500, TimestampUnit::Micros))
        ));
        let converted =
            timestamp_to_ms(1_788_220_800_000_500, TimestampUnit::Micros).expect("truncates");
        assert_eq!(
            (converted.ms, converted.remainder),
            (1_788_220_800_000, 500)
        );
    }

    #[test]
    fn archive_row_converts_to_recorded_line() {
        let candle = parse_archive_row(ARCHIVE_ROW).expect("valid archive row");
        assert_eq!(candle.open_time_ms, 1_788_220_800_000);
        // Close time 1788221699999999 us truncates to ...699999 ms.
        assert_eq!(candle.close_time_ms, Some(1_788_221_699_999));
        assert_eq!(candle.trades, Some(12_345));
        assert_eq!(candle.to_recorded_line(), RECORDED_ROW);
        // Already-recorded rows pass through unchanged, with no extras.
        assert_eq!(
            convert_archive_row(RECORDED_ROW).expect("recorded"),
            RECORDED_ROW
        );
        let plain = parse_archive_row(RECORDED_ROW).expect("parses");
        assert_eq!((plain.close_time_ms, plain.trades), (None, None));
    }

    #[test]
    fn rejects_bad_rows() {
        assert_eq!(parse_archive_row("  "), Err(ArchiveError::Empty));
        assert_eq!(
            parse_archive_row("1788220800000000,1,2"),
            Err(ArchiveError::WrongFieldCount(3))
        );
        assert!(matches!(
            parse_archive_row("1788220800000500,10,11,9,10,1"),
            Err(ArchiveError::NonExactTimestamp(..))
        ));
        assert!(parse_archive_row("1788220800000,10,10,9,11,1").is_err()); // high < close
        assert!(parse_archive_row("1788220800000,10,11,9,10,-1").is_err()); // volume
        assert!(parse_archive_row("1788220800000,NaN,11,9,10,1").is_err());
        assert!(parse_archive_row("not-a-time,10,11,9,10,1").is_err());
        assert!(parse_archive_row("0,10,11,9,10,1").is_err());
    }

    #[test]
    fn whole_csv_converts_with_header_and_line_errors() {
        let text = format!("open_time,open,high,low,close,volume\n{ARCHIVE_ROW}\n\n");
        let expected = format!("{RECORDED_HEADER}\n{RECORDED_ROW}\n");
        assert_eq!(convert_archive_csv(&text).expect("converts"), expected);
        assert_eq!(
            convert_archive_csv("open_time,open\n"),
            Err(ArchiveError::Empty)
        );
        let bad = format!("{ARCHIVE_ROW}\n1,2,3\n");
        assert!(matches!(
            convert_archive_csv(&bad),
            Err(ArchiveError::Line(2, _))
        ));
    }

    #[test]
    fn error_messages_name_the_problem() {
        assert!(ArchiveError::Empty.to_string().contains("no data rows"));
        assert!(ArchiveError::WrongFieldCount(3).to_string().contains('3'));
        let line_err = ArchiveError::Line(7, Box::new(ArchiveError::Overflow));
        assert!(line_err.to_string().starts_with("line 7:"));
    }
}
