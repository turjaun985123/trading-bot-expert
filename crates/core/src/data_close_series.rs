//! Extracting close-price series from candle-like rows.
//!
//! Downstream consumers (for example a moving-average crossover over
//! 15-minute candles) need two views of the same closes:
//!
//! - `f64` closes, for indicator arithmetic, and
//! - integer cents (`i64`), for exact comparisons, storage, and
//!   display without binary floating-point drift.
//!
//! This module converts several candle-like input shapes into those
//! views: typed [`CloseCandle`] rows, OHLC tuples, bare close values,
//! and string rows shaped like exchange kline arrays (where the close
//! is a decimal string in a fixed column).
//!
//! Conventions used throughout:
//! - A valid close is finite and strictly positive, and its value in
//!   cents must fit in an `i64`.
//! - Lenient extractors skip invalid rows and report them in
//!   [`CloseSeries::skipped`] with a reason; strict `try_*` extractors
//!   fail on the first invalid row instead. Neither panics on empty,
//!   short, or malformed input.
//! - Cents are rounded half away from zero, so `1.005` parsed from a
//!   decimal string yields `101` cents. Sub-cent closes (below
//!   `0.005`) round to `0` cents; the `f64` view keeps full precision.
//! - Order is preserved exactly as given; sorting or de-duplicating
//!   candles is the caller's job.
//!
//! This is pure data shaping. It makes no claim about future prices
//! and carries no accuracy or profit guarantee.

/// Column index of the close price in an exchange kline row.
///
/// Kline rows are ordered `[open_time, open, high, low, close, ...]`,
/// so the close sits at index `4`.
pub const KLINE_CLOSE_COLUMN: usize = 4;

/// Number of cents in one whole unit of quoted currency.
pub const CENTS_PER_UNIT: i64 = 100;

/// Exclusive upper bound for a cents value that fits in an `i64`.
///
/// This is `2^63`; a rounded cents value at or above it cannot be
/// represented, so conversion reports overflow instead of saturating.
pub const MAX_CENTS_EXCLUSIVE: f64 = 9_223_372_036_854_775_808.0;

/// Why a single close value or row was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvalidReason {
    /// The field was present but empty or only whitespace.
    EmptyField,
    /// The row had no field at the requested close column.
    MissingColumn,
    /// The field could not be parsed as a decimal number.
    ParseFailed,
    /// The value was `NaN` or infinite.
    NonFinite,
    /// The value was zero or negative; a close must be positive.
    NonPositive,
    /// The value in cents does not fit in an `i64`.
    Overflow,
}

impl std::fmt::Display for InvalidReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::EmptyField => "close field is empty",
            Self::MissingColumn => "row has no close column",
            Self::ParseFailed => "close field is not a decimal number",
            Self::NonFinite => "close is not finite",
            Self::NonPositive => "close is not positive",
            Self::Overflow => "close in cents overflows i64",
        };
        f.write_str(text)
    }
}

/// Error returned by the strict `try_*` extractors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CloseError {
    /// There were no rows at all to extract from.
    Empty,
    /// The row at `index` had an invalid close.
    InvalidClose {
        /// Zero-based position of the offending row in the input.
        index: usize,
        /// Why that row's close was rejected.
        reason: InvalidReason,
    },
}

impl std::fmt::Display for CloseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("no candle rows to extract closes from"),
            Self::InvalidClose { index, reason } => {
                write!(f, "invalid close at row {index}: {reason}")
            }
        }
    }
}

impl std::error::Error for CloseError {}

/// One candle reduced to the fields close extraction needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloseCandle {
    /// Candle open time in milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Close price in quoted-currency units (for example USDT).
    pub close: f64,
}

impl CloseCandle {
    /// Creates a candle row from an open time and a close price.
    pub fn new(open_time_ms: i64, close: f64) -> Self {
        Self {
            open_time_ms,
            close,
        }
    }

    /// Returns `true` when the close is finite, positive, and its
    /// cents value fits in an `i64`.
    pub fn is_valid(&self) -> bool {
        is_valid_close(self.close)
    }

    /// The close in integer cents, or `None` when the close is
    /// invalid (see [`CloseCandle::is_valid`]).
    pub fn close_cents(&self) -> Option<i64> {
        if self.is_valid() {
            close_to_cents(self.close)
        } else {
            None
        }
    }
}

impl From<(i64, f64)> for CloseCandle {
    fn from(pair: (i64, f64)) -> Self {
        Self::new(pair.0, pair.1)
    }
}

/// A single extracted close, tied back to its source row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClosePoint {
    /// Zero-based position of the source row in the input.
    pub index: usize,
    /// Open time of the source candle, in milliseconds.
    pub open_time_ms: i64,
    /// Close price as `f64`.
    pub close: f64,
    /// Close price in integer cents.
    pub close_cents: i64,
}

/// A row the lenient extractors skipped, with the reason why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SkippedRow {
    /// Zero-based position of the skipped row in the input.
    pub index: usize,
    /// Why the row's close was rejected.
    pub reason: InvalidReason,
}

/// The result of a lenient extraction: both close views plus a
/// record of every skipped row.
///
/// `closes` and `close_cents` always have the same length and stay
/// element-aligned: `close_cents[i]` is `closes[i]` in cents.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CloseSeries {
    /// Valid closes as `f64`, in input order.
    pub closes: Vec<f64>,
    /// The same closes in integer cents, in input order.
    pub close_cents: Vec<i64>,
    /// Rows that were skipped, in input order.
    pub skipped: Vec<SkippedRow>,
}

impl CloseSeries {
    /// Creates an empty series.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a series from bare close values, skipping invalid ones.
    pub fn from_values(values: &[f64]) -> Self {
        extract_series_from_values(values)
    }

    /// Number of valid closes in the series.
    pub fn len(&self) -> usize {
        self.closes.len()
    }

    /// Returns `true` when the series holds no valid closes.
    pub fn is_empty(&self) -> bool {
        self.closes.is_empty()
    }

    /// Number of rows that were skipped during extraction.
    pub fn skipped_len(&self) -> usize {
        self.skipped.len()
    }

    /// Returns `true` when at least one row was skipped.
    pub fn has_skipped(&self) -> bool {
        !self.skipped.is_empty()
    }

    /// Returns `true` when every input row produced a close and at
    /// least one close exists.
    pub fn is_complete(&self) -> bool {
        !self.closes.is_empty() && self.skipped.is_empty()
    }

    /// Fraction of input rows that produced a valid close, in
    /// `0.0..=1.0`, or `None` when there were no input rows.
    pub fn valid_ratio(&self) -> Option<f64> {
        let total = self.closes.len().saturating_add(self.skipped.len());
        if total == 0 {
            None
        } else {
            Some(self.closes.len() as f64 / total as f64)
        }
    }

    /// The first valid close, if any.
    pub fn first_close(&self) -> Option<f64> {
        self.closes.first().copied()
    }

    /// The most recent valid close, if any.
    pub fn last_close(&self) -> Option<f64> {
        self.closes.last().copied()
    }

    /// The first valid close in cents, if any.
    pub fn first_close_cents(&self) -> Option<i64> {
        self.close_cents.first().copied()
    }

    /// The most recent valid close in cents, if any.
    pub fn last_close_cents(&self) -> Option<i64> {
        self.close_cents.last().copied()
    }
}

/// Classifies a close value: `None` when it is valid, otherwise the
/// reason it would be rejected.
pub fn classify_close(close: f64) -> Option<InvalidReason> {
    if !close.is_finite() {
        Some(InvalidReason::NonFinite)
    } else if close <= 0.0 {
        Some(InvalidReason::NonPositive)
    } else if close_to_cents(close).is_none() {
        Some(InvalidReason::Overflow)
    } else {
        None
    }
}

/// Returns `true` when `close` is finite, strictly positive, and
/// representable in integer cents.
pub fn is_valid_close(close: f64) -> bool {
    classify_close(close).is_none()
}

/// Converts a close price to integer cents, rounding half away from
/// zero.
///
/// Returns `None` for negative or non-finite input and when the
/// result would overflow an `i64`. Zero converts to `Some(0)` here
/// even though zero is not a valid close; use [`is_valid_close`] to
/// gate candle data. Sub-cent values round to `0`.
pub fn close_to_cents(close: f64) -> Option<i64> {
    if !close.is_finite() || close < 0.0 {
        return None;
    }
    let rounded = (close * CENTS_PER_UNIT as f64).round();
    if rounded >= MAX_CENTS_EXCLUSIVE {
        None
    } else {
        Some(rounded as i64)
    }
}

/// Converts integer cents back to a close price in whole units.
pub fn cents_to_close(cents: i64) -> f64 {
    cents as f64 / CENTS_PER_UNIT as f64
}

/// Parses a decimal close string into an `f64`.
///
/// Surrounding whitespace is ignored. Exponent notation is accepted
/// (it is valid `f64` syntax), but `NaN`, infinities, zero, and
/// negative values are rejected with the matching reason.
pub fn parse_close_str(text: &str) -> Result<f64, InvalidReason> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(InvalidReason::EmptyField);
    }
    let value: f64 = trimmed.parse().map_err(|_| InvalidReason::ParseFailed)?;
    match classify_close(value) {
        Some(reason) => Err(reason),
        None => Ok(value),
    }
}

/// Parses a plain decimal close string directly into integer cents,
/// without going through binary floating point.
///
/// This keeps half-cent cases exact: `"1.005"` yields `101`, where
/// the `f64` nearest to `1.005` is slightly below the halfway point
/// and would round down. Only plain decimal notation is accepted
/// (digits with an optional fractional part, optional leading `+`);
/// exponent notation is rejected as [`InvalidReason::ParseFailed`].
/// Extra fractional digits beyond the third only matter through the
/// third digit, which decides half-up rounding.
pub fn parse_close_cents_str(text: &str) -> Result<i64, InvalidReason> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(InvalidReason::EmptyField);
    }
    if trimmed.starts_with('-') {
        return Err(InvalidReason::NonPositive);
    }
    let body = trimmed.strip_prefix('+').unwrap_or(trimmed);
    let (whole, fraction) = match body.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (body, ""),
    };
    if whole.is_empty() || !whole.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(InvalidReason::ParseFailed);
    }
    if body.contains('.')
        && (fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(InvalidReason::ParseFailed);
    }
    let any_nonzero =
        whole.bytes().any(|byte| byte != b'0') || fraction.bytes().any(|byte| byte != b'0');
    if !any_nonzero {
        return Err(InvalidReason::NonPositive);
    }
    let mut units: i64 = 0;
    for byte in whole.bytes() {
        let digit = i64::from(byte - b'0');
        units = units
            .checked_mul(10)
            .and_then(|value| value.checked_add(digit))
            .ok_or(InvalidReason::Overflow)?;
    }
    let fraction_bytes = fraction.as_bytes();
    let first = fraction_digit(fraction_bytes, 0);
    let second = fraction_digit(fraction_bytes, 1);
    let third = fraction_digit(fraction_bytes, 2);
    let mut cents = units
        .checked_mul(CENTS_PER_UNIT)
        .and_then(|value| value.checked_add(first * 10 + second))
        .ok_or(InvalidReason::Overflow)?;
    if third >= 5 {
        cents = cents.checked_add(1).ok_or(InvalidReason::Overflow)?;
    }
    Ok(cents)
}

/// Returns the fractional digit at `position`, or `0` past the end.
///
/// `fraction` must already be validated as ASCII digits.
pub fn fraction_digit(fraction: &[u8], position: usize) -> i64 {
    fraction
        .get(position)
        .map_or(0, |byte| i64::from(byte.saturating_sub(b'0')))
}

/// Parses a close string into both views at once.
///
/// The cents view prefers the exact decimal parser and falls back to
/// converting the `f64` value when the text uses exponent notation.
pub fn close_and_cents_from_str(text: &str) -> Result<(f64, i64), InvalidReason> {
    let close = parse_close_str(text)?;
    let cents = match parse_close_cents_str(text) {
        Ok(cents) => cents,
        Err(_) => close_to_cents(close).ok_or(InvalidReason::Overflow)?,
    };
    Ok((close, cents))
}

/// Extracts valid closes as `f64` from typed candle rows, skipping
/// invalid rows and preserving input order.
pub fn extract_closes(rows: &[CloseCandle]) -> Vec<f64> {
    rows.iter()
        .filter(|row| row.is_valid())
        .map(|row| row.close)
        .collect()
}

/// Extracts valid closes as integer cents from typed candle rows,
/// skipping invalid rows and preserving input order.
pub fn extract_close_cents(rows: &[CloseCandle]) -> Vec<i64> {
    rows.iter().filter_map(|row| row.close_cents()).collect()
}

/// Extracts both close views from typed candle rows, recording every
/// skipped row with its reason.
pub fn extract_close_series(rows: &[CloseCandle]) -> CloseSeries {
    let mut series = CloseSeries::new();
    for (index, row) in rows.iter().enumerate() {
        match classify_close(row.close) {
            Some(reason) => series.skipped.push(SkippedRow { index, reason }),
            None => {
                series.closes.push(row.close);
                if let Some(cents) = close_to_cents(row.close) {
                    series.close_cents.push(cents);
                }
            }
        }
    }
    series
}

/// Extracts valid closes together with their source row index and
/// open time, skipping invalid rows.
pub fn extract_close_points(rows: &[CloseCandle]) -> Vec<ClosePoint> {
    let mut points = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if let Some(cents) = row.close_cents() {
            points.push(ClosePoint {
                index,
                open_time_ms: row.open_time_ms,
                close: row.close,
                close_cents: cents,
            });
        }
    }
    points
}

/// Strictly extracts closes as `f64`: fails on empty input or on the
/// first invalid row instead of skipping it.
pub fn try_extract_closes(rows: &[CloseCandle]) -> Result<Vec<f64>, CloseError> {
    if rows.is_empty() {
        return Err(CloseError::Empty);
    }
    let mut closes = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        match classify_close(row.close) {
            Some(reason) => return Err(CloseError::InvalidClose { index, reason }),
            None => closes.push(row.close),
        }
    }
    Ok(closes)
}

/// Strictly extracts closes as integer cents: fails on empty input
/// or on the first invalid row instead of skipping it.
pub fn try_extract_close_cents(rows: &[CloseCandle]) -> Result<Vec<i64>, CloseError> {
    if rows.is_empty() {
        return Err(CloseError::Empty);
    }
    let mut cents = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        match row.close_cents() {
            Some(value) => cents.push(value),
            None => {
                let reason = classify_close(row.close).unwrap_or(InvalidReason::Overflow);
                return Err(CloseError::InvalidClose { index, reason });
            }
        }
    }
    Ok(cents)
}

/// Extracts valid closes as `f64` from bare close values.
pub fn extract_closes_from_values(values: &[f64]) -> Vec<f64> {
    values
        .iter()
        .copied()
        .filter(|value| is_valid_close(*value))
        .collect()
}

/// Extracts valid closes as integer cents from bare close values.
pub fn extract_close_cents_from_values(values: &[f64]) -> Vec<i64> {
    values
        .iter()
        .filter(|value| is_valid_close(**value))
        .filter_map(|value| close_to_cents(*value))
        .collect()
}

/// Extracts both close views from bare close values, recording every
/// skipped value with its reason.
pub fn extract_series_from_values(values: &[f64]) -> CloseSeries {
    let mut series = CloseSeries::new();
    for (index, value) in values.iter().enumerate() {
        match classify_close(*value) {
            Some(reason) => series.skipped.push(SkippedRow { index, reason }),
            None => {
                series.closes.push(*value);
                if let Some(cents) = close_to_cents(*value) {
                    series.close_cents.push(cents);
                }
            }
        }
    }
    series
}

/// Extracts valid closes as `f64` from `(open, high, low, close)`
/// tuples, skipping rows whose close is invalid.
pub fn extract_closes_from_ohlc(rows: &[(f64, f64, f64, f64)]) -> Vec<f64> {
    rows.iter()
        .filter(|row| is_valid_close(row.3))
        .map(|row| row.3)
        .collect()
}

/// Extracts valid closes as integer cents from
/// `(open, high, low, close)` tuples.
pub fn extract_close_cents_from_ohlc(rows: &[(f64, f64, f64, f64)]) -> Vec<i64> {
    rows.iter()
        .filter(|row| is_valid_close(row.3))
        .filter_map(|row| close_to_cents(row.3))
        .collect()
}

/// Extracts both close views from `(open, high, low, close)` tuples,
/// recording every skipped row with its reason.
pub fn extract_series_from_ohlc(rows: &[(f64, f64, f64, f64)]) -> CloseSeries {
    let mut series = CloseSeries::new();
    for (index, row) in rows.iter().enumerate() {
        match classify_close(row.3) {
            Some(reason) => series.skipped.push(SkippedRow { index, reason }),
            None => {
                series.closes.push(row.3);
                if let Some(cents) = close_to_cents(row.3) {
                    series.close_cents.push(cents);
                }
            }
        }
    }
    series
}

/// Extracts both close views from string rows, reading the close
/// from `close_column` in each row.
///
/// Rows that are too short, or whose close field is empty,
/// unparsable, or invalid, are recorded in
/// [`CloseSeries::skipped`] instead of aborting the extraction.
pub fn extract_series_from_str_rows(rows: &[&[&str]], close_column: usize) -> CloseSeries {
    let mut series = CloseSeries::new();
    for (index, row) in rows.iter().enumerate() {
        match row.get(close_column) {
            None => series.skipped.push(SkippedRow {
                index,
                reason: InvalidReason::MissingColumn,
            }),
            Some(field) => match close_and_cents_from_str(field) {
                Ok((close, cents)) => {
                    series.closes.push(close);
                    series.close_cents.push(cents);
                }
                Err(reason) => series.skipped.push(SkippedRow { index, reason }),
            },
        }
    }
    series
}

/// Extracts both close views from kline-shaped string rows, reading
/// the close from [`KLINE_CLOSE_COLUMN`].
pub fn extract_series_from_kline_str_rows(rows: &[&[&str]]) -> CloseSeries {
    extract_series_from_str_rows(rows, KLINE_CLOSE_COLUMN)
}

/// Extracts valid closes as `f64` from string rows.
pub fn extract_closes_from_str_rows(rows: &[&[&str]], close_column: usize) -> Vec<f64> {
    extract_series_from_str_rows(rows, close_column).closes
}

/// Extracts valid closes as integer cents from string rows.
pub fn extract_close_cents_from_str_rows(rows: &[&[&str]], close_column: usize) -> Vec<i64> {
    extract_series_from_str_rows(rows, close_column).close_cents
}

/// Extracts both close views from owned string rows (for example
/// rows built by splitting CSV lines), reading the close from
/// `close_column` in each row.
pub fn extract_series_from_owned_str_rows(
    rows: &[Vec<String>],
    close_column: usize,
) -> CloseSeries {
    let mut series = CloseSeries::new();
    for (index, row) in rows.iter().enumerate() {
        match row.get(close_column) {
            None => series.skipped.push(SkippedRow {
                index,
                reason: InvalidReason::MissingColumn,
            }),
            Some(field) => match close_and_cents_from_str(field) {
                Ok((close, cents)) => {
                    series.closes.push(close);
                    series.close_cents.push(cents);
                }
                Err(reason) => series.skipped.push(SkippedRow { index, reason }),
            },
        }
    }
    series
}

/// Strictly extracts closes as `f64` from string rows: fails on
/// empty input or on the first row with a missing or invalid close.
pub fn try_extract_closes_from_str_rows(
    rows: &[&[&str]],
    close_column: usize,
) -> Result<Vec<f64>, CloseError> {
    if rows.is_empty() {
        return Err(CloseError::Empty);
    }
    let mut closes = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let field = match row.get(close_column) {
            Some(field) => field,
            None => {
                return Err(CloseError::InvalidClose {
                    index,
                    reason: InvalidReason::MissingColumn,
                });
            }
        };
        match parse_close_str(field) {
            Ok(close) => closes.push(close),
            Err(reason) => return Err(CloseError::InvalidClose { index, reason }),
        }
    }
    Ok(closes)
}

/// Counts rows whose close is valid.
pub fn count_valid_closes(rows: &[CloseCandle]) -> usize {
    rows.iter().filter(|row| row.is_valid()).count()
}

/// Counts rows whose close is invalid.
pub fn count_invalid_closes(rows: &[CloseCandle]) -> usize {
    rows.len().saturating_sub(count_valid_closes(rows))
}

/// Returns `true` when at least `needed` rows have valid closes,
/// for example enough history to warm up a slow moving average.
/// A `needed` of zero is trivially satisfied.
pub fn has_enough_closes(rows: &[CloseCandle], needed: usize) -> bool {
    count_valid_closes(rows) >= needed
}

/// The first valid close in the rows, if any.
pub fn first_valid_close(rows: &[CloseCandle]) -> Option<f64> {
    rows.iter().find(|row| row.is_valid()).map(|row| row.close)
}

/// The most recent valid close in the rows, if any.
pub fn last_valid_close(rows: &[CloseCandle]) -> Option<f64> {
    rows.iter()
        .rev()
        .find(|row| row.is_valid())
        .map(|row| row.close)
}

/// The smallest valid close in the rows, if any.
pub fn min_close(rows: &[CloseCandle]) -> Option<f64> {
    rows.iter()
        .filter(|row| row.is_valid())
        .map(|row| row.close)
        .reduce(f64::min)
}

/// The largest valid close in the rows, if any.
pub fn max_close(rows: &[CloseCandle]) -> Option<f64> {
    rows.iter()
        .filter(|row| row.is_valid())
        .map(|row| row.close)
        .reduce(f64::max)
}

/// The last `count` valid closes as `f64`, oldest first.
///
/// Returns fewer than `count` values when not enough valid rows
/// exist, and an empty vector when `count` is zero.
pub fn closes_last_n(rows: &[CloseCandle], count: usize) -> Vec<f64> {
    if count == 0 {
        return Vec::new();
    }
    let closes = extract_closes(rows);
    let start = closes.len().saturating_sub(count);
    closes[start..].to_vec()
}

/// The last `count` valid closes in integer cents, oldest first.
pub fn close_cents_last_n(rows: &[CloseCandle], count: usize) -> Vec<i64> {
    if count == 0 {
        return Vec::new();
    }
    let cents = extract_close_cents(rows);
    let start = cents.len().saturating_sub(count);
    cents[start..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    fn sample_rows() -> Vec<CloseCandle> {
        vec![
            CloseCandle::new(0, 65_000.25),
            CloseCandle::new(900_000, 65_120.50),
            CloseCandle::new(1_800_000, 64_980.75),
        ]
    }

    #[test]
    fn extracts_closes_and_cents_in_order() {
        let rows = sample_rows();
        let closes = extract_closes(&rows);
        assert_eq!(closes.len(), 3);
        assert_close(closes[0], 65_000.25);
        assert_close(closes[1], 65_120.50);
        assert_close(closes[2], 64_980.75);
        assert_eq!(
            extract_close_cents(&rows),
            vec![6_500_025, 6_512_050, 6_498_075]
        );
    }

    #[test]
    fn lenient_extraction_skips_invalid_rows_with_reasons() {
        let rows = vec![
            CloseCandle::new(0, 100.0),
            CloseCandle::new(1, f64::NAN),
            CloseCandle::new(2, -5.0),
            CloseCandle::new(3, 0.0),
            CloseCandle::new(4, f64::INFINITY),
            CloseCandle::new(5, 1.0e30),
            CloseCandle::new(6, 101.5),
        ];
        let series = extract_close_series(&rows);
        assert_eq!(series.len(), 2);
        assert_eq!(series.close_cents, vec![10_000, 10_150]);
        assert_eq!(series.skipped_len(), 5);
        assert!(series.has_skipped());
        assert!(!series.is_complete());
        assert_eq!(series.skipped[0].index, 1);
        assert_eq!(series.skipped[0].reason, InvalidReason::NonFinite);
        assert_eq!(series.skipped[1].reason, InvalidReason::NonPositive);
        assert_eq!(series.skipped[2].reason, InvalidReason::NonPositive);
        assert_eq!(series.skipped[3].reason, InvalidReason::NonFinite);
        assert_eq!(series.skipped[4].reason, InvalidReason::Overflow);
        match series.valid_ratio() {
            Some(ratio) => assert_close(ratio, 2.0 / 7.0),
            None => panic!("ratio must exist for non-empty input"),
        }
    }

    #[test]
    fn strict_extraction_fails_on_first_invalid_row() {
        let rows = vec![
            CloseCandle::new(0, 100.0),
            CloseCandle::new(1, -1.0),
            CloseCandle::new(2, f64::NAN),
        ];
        assert_eq!(
            try_extract_closes(&rows),
            Err(CloseError::InvalidClose {
                index: 1,
                reason: InvalidReason::NonPositive,
            })
        );
        assert_eq!(
            try_extract_close_cents(&rows),
            Err(CloseError::InvalidClose {
                index: 1,
                reason: InvalidReason::NonPositive,
            })
        );
        assert_eq!(try_extract_closes(&[]), Err(CloseError::Empty));
        assert_eq!(try_extract_close_cents(&[]), Err(CloseError::Empty));
        let good = sample_rows();
        match try_extract_close_cents(&good) {
            Ok(cents) => assert_eq!(cents, vec![6_500_025, 6_512_050, 6_498_075]),
            Err(error) => panic!("strict extraction failed: {error}"),
        }
    }

    #[test]
    fn cents_conversion_rounds_half_away_from_zero() {
        assert_eq!(close_to_cents(0.0), Some(0));
        assert_eq!(close_to_cents(0.004), Some(0));
        assert_eq!(close_to_cents(0.005), Some(1));
        assert_eq!(close_to_cents(10.125), Some(1_013));
        assert_eq!(close_to_cents(65_000.25), Some(6_500_025));
        assert_eq!(close_to_cents(-1.0), None);
        assert_eq!(close_to_cents(f64::NAN), None);
        assert_eq!(close_to_cents(f64::INFINITY), None);
        assert_eq!(close_to_cents(1.0e30), None);
        assert_close(cents_to_close(6_500_025), 65_000.25);
        assert_close(cents_to_close(0), 0.0);
    }

    #[test]
    fn exact_decimal_cents_parser_handles_half_cents() {
        assert_eq!(parse_close_cents_str("1.005"), Ok(101));
        assert_eq!(parse_close_cents_str("1.004"), Ok(100));
        assert_eq!(parse_close_cents_str("65000.125"), Ok(6_500_013));
        assert_eq!(parse_close_cents_str("65000.1"), Ok(6_500_010));
        assert_eq!(parse_close_cents_str("65000"), Ok(6_500_000));
        assert_eq!(parse_close_cents_str("  42.5  "), Ok(4_250));
        assert_eq!(parse_close_cents_str("+42.5"), Ok(4_250));
        assert_eq!(parse_close_cents_str("0.001"), Ok(0));
        assert_eq!(
            parse_close_cents_str("0.00"),
            Err(InvalidReason::NonPositive)
        );
        assert_eq!(
            parse_close_cents_str("-1.00"),
            Err(InvalidReason::NonPositive)
        );
        assert_eq!(parse_close_cents_str(""), Err(InvalidReason::EmptyField));
        assert_eq!(
            parse_close_cents_str("1e5"),
            Err(InvalidReason::ParseFailed)
        );
        assert_eq!(
            parse_close_cents_str("12.34.56"),
            Err(InvalidReason::ParseFailed)
        );
        assert_eq!(
            parse_close_cents_str("99999999999999999999.00"),
            Err(InvalidReason::Overflow)
        );
    }

    #[test]
    fn parse_close_str_rejects_malformed_and_non_positive() {
        match parse_close_str(" 65000.25 ") {
            Ok(value) => assert_close(value, 65_000.25),
            Err(reason) => panic!("parse failed: {reason}"),
        }
        assert_eq!(parse_close_str(""), Err(InvalidReason::EmptyField));
        assert_eq!(parse_close_str("   "), Err(InvalidReason::EmptyField));
        assert_eq!(parse_close_str("abc"), Err(InvalidReason::ParseFailed));
        assert_eq!(parse_close_str("NaN"), Err(InvalidReason::NonFinite));
        assert_eq!(parse_close_str("inf"), Err(InvalidReason::NonFinite));
        assert_eq!(parse_close_str("0"), Err(InvalidReason::NonPositive));
        assert_eq!(parse_close_str("-3.5"), Err(InvalidReason::NonPositive));
        match close_and_cents_from_str("1.005") {
            Ok((close, cents)) => {
                assert_close(close, 1.005);
                assert_eq!(cents, 101);
            }
            Err(reason) => panic!("combined parse failed: {reason}"),
        }
        match close_and_cents_from_str("6.5e4") {
            Ok((close, cents)) => {
                assert_close(close, 65_000.0);
                assert_eq!(cents, 6_500_000);
            }
            Err(reason) => panic!("exponent parse failed: {reason}"),
        }
    }

    #[test]
    fn kline_string_rows_extract_close_column() {
        let rows: Vec<&[&str]> = vec![
            &["0", "64900.00", "65100.00", "64800.00", "65000.25", "12.5"],
            &[
                "900000", "65000.25", "65200.00", "64950.00", "65120.50", "9.1",
            ],
            &["1800000", "65120.50"],
            &["2700000", "65120.50", "65200.00", "64950.00", "", "1.0"],
            &["3600000", "65120.50", "65200.00", "64950.00", "oops", "1.0"],
        ];
        let series = extract_series_from_kline_str_rows(&rows);
        assert_eq!(series.len(), 2);
        assert_eq!(series.close_cents, vec![6_500_025, 6_512_050]);
        assert_eq!(series.skipped_len(), 3);
        assert_eq!(series.skipped[0].reason, InvalidReason::MissingColumn);
        assert_eq!(series.skipped[1].reason, InvalidReason::EmptyField);
        assert_eq!(series.skipped[2].reason, InvalidReason::ParseFailed);
        assert_eq!(
            extract_close_cents_from_str_rows(&rows, KLINE_CLOSE_COLUMN),
            vec![6_500_025, 6_512_050]
        );
        let closes = extract_closes_from_str_rows(&rows, KLINE_CLOSE_COLUMN);
        assert_eq!(closes.len(), 2);
        assert_close(closes[1], 65_120.50);
        assert_eq!(
            try_extract_closes_from_str_rows(&rows, KLINE_CLOSE_COLUMN),
            Err(CloseError::InvalidClose {
                index: 2,
                reason: InvalidReason::MissingColumn,
            })
        );
        assert_eq!(
            try_extract_closes_from_str_rows(&[], KLINE_CLOSE_COLUMN),
            Err(CloseError::Empty)
        );
    }

    #[test]
    fn owned_string_rows_extract_closes() {
        let rows: Vec<Vec<String>> = vec![
            vec!["0".to_string(), "100.25".to_string()],
            vec!["1".to_string()],
            vec!["2".to_string(), "101.75".to_string()],
        ];
        let series = extract_series_from_owned_str_rows(&rows, 1);
        assert_eq!(series.close_cents, vec![10_025, 10_175]);
        assert_eq!(series.skipped_len(), 1);
        assert_eq!(series.skipped[0].index, 1);
    }

    #[test]
    fn ohlc_tuples_and_bare_values_extract_closes() {
        let ohlc = vec![
            (99.0, 101.0, 98.0, 100.5),
            (100.5, 102.0, 100.0, f64::NAN),
            (101.0, 103.0, 100.5, 102.25),
        ];
        let closes = extract_closes_from_ohlc(&ohlc);
        assert_eq!(closes.len(), 2);
        assert_close(closes[0], 100.5);
        assert_close(closes[1], 102.25);
        assert_eq!(extract_close_cents_from_ohlc(&ohlc), vec![10_050, 10_225]);
        let series = extract_series_from_ohlc(&ohlc);
        assert_eq!(series.skipped_len(), 1);
        assert_eq!(series.skipped[0].index, 1);

        let values = [100.5, -1.0, 102.25];
        let from_values = CloseSeries::from_values(&values);
        assert_eq!(from_values.close_cents, vec![10_050, 10_225]);
        assert_eq!(extract_closes_from_values(&values).len(), 2);
        assert_eq!(
            extract_close_cents_from_values(&values),
            vec![10_050, 10_225]
        );
    }

    #[test]
    fn points_and_aggregates_track_source_rows() {
        let rows = vec![
            CloseCandle::new(0, f64::NAN),
            CloseCandle::new(900_000, 100.0),
            CloseCandle::new(1_800_000, 90.5),
            CloseCandle::new(2_700_000, 110.25),
        ];
        let points = extract_close_points(&rows);
        assert_eq!(points.len(), 3);
        assert_eq!(points[0].index, 1);
        assert_eq!(points[0].open_time_ms, 900_000);
        assert_eq!(points[0].close_cents, 10_000);
        assert_eq!(count_valid_closes(&rows), 3);
        assert_eq!(count_invalid_closes(&rows), 1);
        assert!(has_enough_closes(&rows, 3));
        assert!(!has_enough_closes(&rows, 21));
        assert!(has_enough_closes(&rows, 0));
        match first_valid_close(&rows) {
            Some(value) => assert_close(value, 100.0),
            None => panic!("first valid close missing"),
        }
        match last_valid_close(&rows) {
            Some(value) => assert_close(value, 110.25),
            None => panic!("last valid close missing"),
        }
        match min_close(&rows) {
            Some(value) => assert_close(value, 90.5),
            None => panic!("min close missing"),
        }
        match max_close(&rows) {
            Some(value) => assert_close(value, 110.25),
            None => panic!("max close missing"),
        }
        let last_two = closes_last_n(&rows, 2);
        assert_eq!(last_two.len(), 2);
        assert_close(last_two[0], 90.5);
        assert_close(last_two[1], 110.25);
        assert_eq!(close_cents_last_n(&rows, 2), vec![9_050, 11_025]);
        assert_eq!(closes_last_n(&rows, 0).len(), 0);
        assert_eq!(closes_last_n(&rows, 99).len(), 3);
    }

    #[test]
    fn empty_input_is_handled_everywhere() {
        let rows: Vec<CloseCandle> = Vec::new();
        let series = extract_close_series(&rows);
        assert!(series.is_empty());
        assert!(!series.is_complete());
        assert_eq!(series.valid_ratio(), None);
        assert_eq!(series.first_close(), None);
        assert_eq!(series.last_close(), None);
        assert_eq!(series.first_close_cents(), None);
        assert_eq!(series.last_close_cents(), None);
        assert!(extract_closes(&rows).is_empty());
        assert!(extract_close_cents(&rows).is_empty());
        assert!(extract_close_points(&rows).is_empty());
        assert_eq!(first_valid_close(&rows), None);
        assert_eq!(last_valid_close(&rows), None);
        assert_eq!(min_close(&rows), None);
        assert_eq!(max_close(&rows), None);
        assert!(extract_series_from_kline_str_rows(&[]).is_empty());
        assert!(extract_series_from_ohlc(&[]).is_empty());
        assert!(CloseSeries::new().is_empty());
    }

    #[test]
    fn complete_series_reports_first_and_last() {
        let rows = sample_rows();
        let series = extract_close_series(&rows);
        assert!(series.is_complete());
        match series.valid_ratio() {
            Some(ratio) => assert_close(ratio, 1.0),
            None => panic!("ratio must exist for non-empty input"),
        }
        match series.first_close() {
            Some(value) => assert_close(value, 65_000.25),
            None => panic!("first close missing"),
        }
        match series.last_close() {
            Some(value) => assert_close(value, 64_980.75),
            None => panic!("last close missing"),
        }
        assert_eq!(series.first_close_cents(), Some(6_500_025));
        assert_eq!(series.last_close_cents(), Some(6_498_075));
        let from_tuple = CloseCandle::from((42_i64, 100.0_f64));
        assert_eq!(from_tuple.open_time_ms, 42);
        assert!(from_tuple.is_valid());
        assert_eq!(from_tuple.close_cents(), Some(10_000));
    }
}
