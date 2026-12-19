//! Strict import parsing for 12-field Binance archive kline rows.
//!
//! Newer `data.binance.vision` monthly files carry twelve columns
//! (`open_time,open,high,low,close,volume,close_time,quote_volume,
//! count,taker_buy_base_volume,taker_buy_quote_volume,ignore`) with
//! microsecond epoch timestamps. This module parses exactly that
//! shape for the recorded BTCUSDT 15m dataset: no 6-column rows,
//! no millisecond timestamps accepted as microseconds, no quoted
//! fields. Open times must be exact milliseconds, OHLC positive and
//! bracketing, volumes non-negative, taker-buy within totals (small
//! epsilon). Pure text logic: no I/O, no network, no orders.

use std::fmt;

/// Number of columns in a raw archive kline row.
pub const ARCHIVE5_FIELD_COUNT: usize = 12;
/// Microseconds in one 15-minute candle interval.
pub const INTERVAL_15M_US: i64 = 900_000_000;
/// Offset from open to close time of a 15m candle (one tick early).
pub const CLOSE_OFFSET_15M_US: i64 = INTERVAL_15M_US - 1;
/// Smallest accepted microsecond timestamp: 2001-01-01T00:00:00Z.
pub const MIN_PLAUSIBLE_US: i64 = 978_307_200_000_000;
/// Largest accepted microsecond timestamp: 2100-01-01T00:00:00Z.
pub const MAX_PLAUSIBLE_US: i64 = 4_102_444_800_000_000;
/// Column names of an archive row, in file order.
pub const ARCHIVE5_FIELD_NAMES: [&str; ARCHIVE5_FIELD_COUNT] = [
    "open_time",
    "open",
    "high",
    "low",
    "close",
    "volume",
    "close_time",
    "quote_volume",
    "count",
    "taker_buy_base_volume",
    "taker_buy_quote_volume",
    "ignore",
];

/// Why an archive row or file could not be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Archive5Error {
    Empty,
    WrongFieldCount(usize),
    InvalidTimestamp(&'static str, String),
    NonExactMillisecond(i64),
    InvalidNumber(&'static str, String),
    InvalidCandle(&'static str),
    InvalidStep(i64),
    Line(usize, Box<Archive5Error>),
}

impl fmt::Display for Archive5Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Archive5Error::Empty => write!(f, "archive input has no data rows"),
            Archive5Error::WrongFieldCount(actual) => write!(
                f,
                "row has {actual} fields, expected {ARCHIVE5_FIELD_COUNT}"
            ),
            Archive5Error::InvalidTimestamp(field, value) => write!(
                f,
                "{field} is not a plausible microsecond timestamp: {value:?}"
            ),
            Archive5Error::NonExactMillisecond(remainder) => {
                write!(f, "open_time has sub-ms remainder {remainder} us")
            }
            Archive5Error::InvalidNumber(field, value) => {
                write!(f, "{field} is not a finite number: {value:?}")
            }
            Archive5Error::InvalidCandle(reason) => write!(f, "invalid candle: {reason}"),
            Archive5Error::InvalidStep(step) => {
                write!(f, "expected step must be positive, got {step} us")
            }
            Archive5Error::Line(line, source) => write!(f, "line {line}: {source}"),
        }
    }
}

impl std::error::Error for Archive5Error {}

/// Convert a microsecond timestamp to milliseconds, requiring the
/// value to be an exact whole millisecond.
pub fn us_to_ms_exact(value_us: i64) -> Result<i64, Archive5Error> {
    let remainder = value_us.rem_euclid(1_000);
    if remainder == 0 {
        Ok(value_us / 1_000)
    } else {
        Err(Archive5Error::NonExactMillisecond(remainder))
    }
}

/// One fully parsed 12-field archive kline row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Archive5Row {
    pub open_time_us: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    pub close_time_us: i64,
    pub quote_volume: f64,
    pub trade_count: u64,
    pub taker_buy_base_volume: f64,
    pub taker_buy_quote_volume: f64,
    pub ignore: f64,
}

impl Archive5Row {
    /// Open time in milliseconds (exact; enforced at parse time).
    pub fn open_time_ms(&self) -> i64 {
        self.open_time_us / 1_000
    }

    /// Close time in milliseconds, truncating the sub-ms tick.
    pub fn close_time_ms(&self) -> i64 {
        self.close_time_us / 1_000
    }

    /// Candle duration in microseconds (`close_time - open_time`).
    pub fn duration_us(&self) -> i64 {
        self.close_time_us - self.open_time_us
    }

    /// True when the open time falls exactly on a 15m boundary.
    pub fn is_15m_aligned(&self) -> bool {
        self.open_time_us.rem_euclid(INTERVAL_15M_US) == 0
    }

    /// True when close is one tick before the next 15m open.
    pub fn has_15m_close_offset(&self) -> bool {
        self.duration_us() == CLOSE_OFFSET_15M_US
    }

    /// Recorded-format line: ms open time plus OHLCV, decimals
    /// re-rendered with trailing zeros trimmed.
    pub fn to_recorded_line(&self) -> String {
        format!(
            "{},{},{},{},{},{}",
            self.open_time_ms(),
            format_decimal(self.open),
            format_decimal(self.high),
            format_decimal(self.low),
            format_decimal(self.close),
            format_decimal(self.volume)
        )
    }
}

/// Render a finite decimal with up to 8 places, zeros trimmed.
pub fn format_decimal(value: f64) -> String {
    if value == 0.0 {
        return "0".to_string();
    }
    let rendered = format!("{value:.8}");
    let trimmed = rendered.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_string()
}

fn parse_timestamp_us(field: &'static str, raw: &str) -> Result<i64, Archive5Error> {
    let invalid = || Archive5Error::InvalidTimestamp(field, raw.trim().to_string());
    let value: i64 = raw.trim().parse().map_err(|_| invalid())?;
    if (MIN_PLAUSIBLE_US..=MAX_PLAUSIBLE_US).contains(&value) {
        Ok(value)
    } else {
        Err(invalid())
    }
}

fn parse_number(field: &'static str, raw: &str) -> Result<f64, Archive5Error> {
    let invalid = || Archive5Error::InvalidNumber(field, raw.trim().to_string());
    let parsed: f64 = raw.trim().parse().map_err(|_| invalid())?;
    parsed.is_finite().then_some(parsed).ok_or_else(invalid)
}

/// True when `part` exceeds `total` by more than rounding epsilon.
fn exceeds_total(part: f64, total: f64) -> bool {
    part > total + 1e-9 * total.abs().max(1.0)
}

/// Parse one 12-field archive CSV row with microsecond timestamps.
/// Rejects ms-magnitude timestamps, sub-ms open times, non-finite
/// numbers, unbracketed OHLC, and taker-buy above total volume.
pub fn parse_archive5_row(line: &str) -> Result<Archive5Row, Archive5Error> {
    if line.trim().is_empty() {
        return Err(Archive5Error::Empty);
    }
    let fields: Vec<&str> = line.split(',').collect();
    if fields.len() != ARCHIVE5_FIELD_COUNT {
        return Err(Archive5Error::WrongFieldCount(fields.len()));
    }
    let open_time_us = parse_timestamp_us("open_time", fields[0])?;
    us_to_ms_exact(open_time_us)?;
    let row = Archive5Row {
        open_time_us,
        open: parse_number("open", fields[1])?,
        high: parse_number("high", fields[2])?,
        low: parse_number("low", fields[3])?,
        close: parse_number("close", fields[4])?,
        volume: parse_number("volume", fields[5])?,
        close_time_us: parse_timestamp_us("close_time", fields[6])?,
        quote_volume: parse_number("quote_volume", fields[7])?,
        trade_count: fields[8]
            .trim()
            .parse()
            .map_err(|_| Archive5Error::InvalidNumber("count", fields[8].trim().to_string()))?,
        taker_buy_base_volume: parse_number("taker_buy_base_volume", fields[9])?,
        taker_buy_quote_volume: parse_number("taker_buy_quote_volume", fields[10])?,
        ignore: parse_number("ignore", fields[11])?,
    };
    validate_row(&row)?;
    Ok(row)
}

fn validate_row(row: &Archive5Row) -> Result<(), Archive5Error> {
    if row.open <= 0.0 || row.high <= 0.0 || row.low <= 0.0 || row.close <= 0.0 {
        return Err(Archive5Error::InvalidCandle("prices must be positive"));
    }
    if row.high < row.open.max(row.close) || row.low > row.open.min(row.close) {
        return Err(Archive5Error::InvalidCandle(
            "high/low do not bracket open and close",
        ));
    }
    let volumes = [
        row.volume,
        row.quote_volume,
        row.taker_buy_base_volume,
        row.taker_buy_quote_volume,
    ];
    if volumes.iter().any(|value| *value < 0.0) {
        return Err(Archive5Error::InvalidCandle(
            "volumes must not be negative",
        ));
    }
    if exceeds_total(row.taker_buy_base_volume, row.volume)
        || exceeds_total(row.taker_buy_quote_volume, row.quote_volume)
    {
        return Err(Archive5Error::InvalidCandle(
            "taker-buy volume exceeds total volume",
        ));
    }
    if row.close_time_us <= row.open_time_us {
        return Err(Archive5Error::InvalidCandle(
            "close_time must follow open_time",
        ));
    }
    Ok(())
}

/// True when `line` looks like an archive header row.
pub fn is_archive5_header(line: &str) -> bool {
    let first = line
        .trim_start_matches('\u{feff}')
        .split(',')
        .next()
        .unwrap_or("")
        .trim();
    first.eq_ignore_ascii_case("open_time")
}

/// Import whole archive CSV text. A leading BOM, header lines, and
/// blank lines are skipped; the first bad row aborts with its
/// 1-based line number, never a silent partial dataset.
pub fn import_archive5_csv(text: &str) -> Result<Vec<Archive5Row>, Archive5Error> {
    let mut rows = Vec::new();
    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim_start_matches('\u{feff}');
        if line.trim().is_empty() || is_archive5_header(line) {
            continue;
        }
        let row = parse_archive5_row(line)
            .map_err(|source| Archive5Error::Line(index + 1, Box::new(source)))?;
        rows.push(row);
    }
    if rows.is_empty() {
        return Err(Archive5Error::Empty);
    }
    Ok(rows)
}

/// Continuity audit of imported rows against an expected step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Archive5Sequence {
    pub row_count: usize,
    pub contiguous_pairs: usize,
    pub duplicate_pairs: usize,
    pub out_of_order_pairs: usize,
    pub missing_bars: u64,
}

/// Audit row continuity for a fixed interval (e.g.
/// [`INTERVAL_15M_US`]). Reports gaps/duplicates without repairing
/// them; a clean audit proves spacing, not price correctness.
pub fn audit_archive5_sequence(
    rows: &[Archive5Row],
    step_us: i64,
) -> Result<Archive5Sequence, Archive5Error> {
    if step_us <= 0 {
        return Err(Archive5Error::InvalidStep(step_us));
    }
    let mut sequence = Archive5Sequence {
        row_count: rows.len(),
        contiguous_pairs: 0,
        duplicate_pairs: 0,
        out_of_order_pairs: 0,
        missing_bars: 0,
    };
    for pair in rows.windows(2) {
        let diff = pair[1].open_time_us - pair[0].open_time_us;
        if diff == step_us {
            sequence.contiguous_pairs += 1;
        } else if diff == 0 {
            sequence.duplicate_pairs += 1;
        } else if diff < 0 {
            sequence.out_of_order_pairs += 1;
        } else if diff > step_us {
            let whole_steps = u64::try_from(diff / step_us).unwrap_or(0);
            sequence.missing_bars += whole_steps.saturating_sub(1);
        }
    }
    Ok(sequence)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-09-01T00:00:00Z in us, with a 15m close one tick early.
    const ROW: &str = "1788220800000000,78581.30,78796.51,78562.00,78754.74,\
        140.45653000,1788221699999999,11000000.00,12345,70.10000000,5500000.00,0";
    const NEXT_ROW: &str = "1788221700000000,78754.74,78800.00,78700.00,78790.00,\
        100.00000000,1788222599999999,7879000.00,9000,40.00000000,3150000.00,0";

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    #[test]
    fn parses_all_twelve_fields() {
        let row = parse_archive5_row(ROW).expect("valid row");
        assert_eq!(row.open_time_us, 1_788_220_800_000_000);
        assert_eq!(row.open_time_ms(), 1_788_220_800_000);
        assert_eq!(row.close_time_ms(), 1_788_221_699_999);
        assert!(close(row.open, 78_581.30) && close(row.close, 78_754.74));
        assert!(close(row.volume, 140.45653));
        assert!(close(row.quote_volume, 11_000_000.0));
        assert_eq!(row.trade_count, 12_345);
        assert!(close(row.taker_buy_base_volume, 70.1));
        assert!(close(row.ignore, 0.0));
        assert!(row.is_15m_aligned() && row.has_15m_close_offset());
        assert_eq!(row.duration_us(), CLOSE_OFFSET_15M_US);
        assert_eq!(ARCHIVE5_FIELD_NAMES[8], "count");
    }

    #[test]
    fn millisecond_timestamps_are_rejected_not_rescaled() {
        let ms_row = ROW.replacen("1788220800000000", "1788220800000", 1);
        assert!(matches!(
            parse_archive5_row(&ms_row),
            Err(Archive5Error::InvalidTimestamp("open_time", _))
        ));
        assert_eq!(us_to_ms_exact(1_788_220_800_000_000), Ok(1_788_220_800_000));
        assert_eq!(
            us_to_ms_exact(1_788_220_800_000_250),
            Err(Archive5Error::NonExactMillisecond(250))
        );
    }

    #[test]
    fn rejects_malformed_rows() {
        assert_eq!(parse_archive5_row("  "), Err(Archive5Error::Empty));
        assert_eq!(
            parse_archive5_row("1788220800000000,1,2,3,4,5"),
            Err(Archive5Error::WrongFieldCount(6))
        );
        // Sub-millisecond open time.
        let sub_ms = ROW.replacen("1788220800000000", "1788220800000500", 1);
        assert!(matches!(
            parse_archive5_row(&sub_ms),
            Err(Archive5Error::NonExactMillisecond(500))
        ));
        // High below close, negative volume, taker above total.
        assert!(parse_archive5_row(&ROW.replacen("78796.51", "78700.00", 1)).is_err());
        assert!(parse_archive5_row(&ROW.replacen("140.45653000", "-1", 1)).is_err());
        assert!(parse_archive5_row(&ROW.replacen("70.10000000", "999.0", 1)).is_err());
        // Non-finite price and fractional trade count.
        assert!(parse_archive5_row(&ROW.replacen("78581.30", "NaN", 1)).is_err());
        assert!(matches!(
            parse_archive5_row(&ROW.replacen(",12345,", ",12.5,", 1)),
            Err(Archive5Error::InvalidNumber("count", _))
        ));
        // Close time before open time.
        let early_close = ROW.replacen("1788221699999999", "1788220799999999", 1);
        assert!(parse_archive5_row(&early_close).is_err());
    }

    #[test]
    fn whole_csv_import_skips_header_blanks_and_bom() {
        let header = ARCHIVE5_FIELD_NAMES.join(",");
        let text = format!("\u{feff}{header}\n{ROW}\n\n{NEXT_ROW}\n");
        let rows = import_archive5_csv(&text).expect("imports");
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0].to_recorded_line(),
            "1788220800000,78581.3,78796.51,78562,78754.74,140.45653"
        );
        assert_eq!(format_decimal(1.50000000), "1.5");
        assert!(is_archive5_header(&header));
        assert!(!is_archive5_header(ROW));
        assert_eq!(import_archive5_csv(&header), Err(Archive5Error::Empty));
        let bad = format!("{ROW}\n1,2,3\n");
        assert!(matches!(
            import_archive5_csv(&bad),
            Err(Archive5Error::Line(2, _))
        ));
    }

    #[test]
    fn sequence_audit_counts_gaps_and_duplicates() {
        let first = parse_archive5_row(ROW).expect("first");
        let second = parse_archive5_row(NEXT_ROW).expect("second");
        let clean = audit_archive5_sequence(&[first, second], INTERVAL_15M_US).expect("audit");
        assert_eq!(clean.contiguous_pairs, 1);
        assert_eq!(clean.missing_bars, 0);
        // Skip one candle, then repeat: one missing bar, one duplicate.
        let mut third = second;
        third.open_time_us += INTERVAL_15M_US;
        let gapped =
            audit_archive5_sequence(&[first, third, third], INTERVAL_15M_US).expect("audit");
        assert_eq!(gapped.missing_bars, 1);
        assert_eq!(gapped.duplicate_pairs, 1);
        let backwards =
            audit_archive5_sequence(&[second, first], INTERVAL_15M_US).expect("audit");
        assert_eq!(backwards.out_of_order_pairs, 1);
        assert_eq!(
            audit_archive5_sequence(&[first], 0),
            Err(Archive5Error::InvalidStep(0))
        );
        let empty = audit_archive5_sequence(&[], INTERVAL_15M_US).expect("audit");
        assert_eq!(empty.row_count, 0);
    }

    #[test]
    fn error_messages_name_the_problem() {
        assert!(Archive5Error::Empty.to_string().contains("no data rows"));
        assert!(Archive5Error::WrongFieldCount(6).to_string().contains('6'));
        let line_err = Archive5Error::Line(3, Box::new(Archive5Error::Empty));
        assert!(line_err.to_string().starts_with("line 3:"));
        assert_eq!(format_decimal(0.0), "0");
    }
}
