//! Validation of the structural shape of a synthetic, testnet-shaped kline
//! JSON fixture.
//!
//! The expected shape mirrors the public Binance Spot kline array format as
//! used on the testnet: a top-level JSON array of rows, where each row is an
//! array of exactly twelve fields:
//!
//! | Index | Field                    | JSON type        |
//! |-------|--------------------------|------------------|
//! | 0     | open time (ms)           | integer number   |
//! | 1     | open price               | decimal string   |
//! | 2     | high price               | decimal string   |
//! | 3     | low price                | decimal string   |
//! | 4     | close price              | decimal string   |
//! | 5     | base asset volume        | decimal string   |
//! | 6     | close time (ms)          | integer number   |
//! | 7     | quote asset volume       | decimal string   |
//! | 8     | number of trades         | integer number   |
//! | 9     | taker buy base volume    | decimal string   |
//! | 10    | taker buy quote volume   | decimal string   |
//! | 11    | ignore                   | decimal string   |
//!
//! This module is pure logic: it performs no network or file I/O, holds no
//! credentials, and never panics on empty, short, or malformed input. Every
//! problem found is reported as a [`FixtureIssue`] inside a
//! [`FixtureShapeReport`] instead of aborting validation, so a caller can see
//! all shape problems in one pass. The fixture this validates is synthetic
//! and testnet-shaped; nothing here talks to any live service.

/// Number of fields in one well-formed kline row.
pub const EXPECTED_FIELD_COUNT: usize = 12;

/// Default minimum number of rows a fixture must contain.
pub const DEFAULT_MIN_ROWS: usize = 1;

/// Default maximum number of rows a fixture may contain (the kline endpoint
/// page limit), used to catch accidentally unbounded fixtures.
pub const DEFAULT_MAX_ROWS: usize = 1_000;

/// Milliseconds in the 15-minute timeframe used by the first strategy.
pub const FIFTEEN_MINUTES_MS: i64 = 15 * 60 * 1_000;

/// Maximum JSON nesting depth accepted by the internal parser. Real fixtures
/// nest exactly two levels deep; the cap only guards against pathological
/// input exhausting the stack.
pub const MAX_JSON_DEPTH: usize = 64;

/// The JSON-level type a kline field is expected to have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    /// A JSON number with no fractional or exponent part (e.g. timestamps).
    IntegerNumber,
    /// A JSON string whose contents parse as a finite decimal number.
    DecimalString,
}

/// Returns the expected [`FieldType`] for a field index, or `None` when the
/// index is outside the twelve-field kline row.
pub fn expected_field_type(index: usize) -> Option<FieldType> {
    match index {
        0 | 6 | 8 => Some(FieldType::IntegerNumber),
        1..=5 | 7 | 9..=11 => Some(FieldType::DecimalString),
        _ => None,
    }
}

/// Returns the human-readable name of a kline field index, or `"unknown"`
/// when the index is outside the twelve-field kline row.
pub fn field_name(index: usize) -> &'static str {
    match index {
        0 => "open_time",
        1 => "open",
        2 => "high",
        3 => "low",
        4 => "close",
        5 => "volume",
        6 => "close_time",
        7 => "quote_volume",
        8 => "trades",
        9 => "taker_buy_base_volume",
        10 => "taker_buy_quote_volume",
        11 => "ignore",
        _ => "unknown",
    }
}

/// Tunable limits for [`validate_fixture_shape`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeConfig {
    /// Minimum acceptable row count (inclusive).
    pub min_rows: usize,
    /// Maximum acceptable row count (inclusive).
    pub max_rows: usize,
    /// Expected number of fields per row.
    pub expected_field_count: usize,
    /// Expected spacing between consecutive open times in milliseconds.
    /// Set to `0` or negative to skip the spacing and close-time checks.
    pub expected_interval_ms: i64,
}

impl Default for ShapeConfig {
    fn default() -> Self {
        Self {
            min_rows: DEFAULT_MIN_ROWS,
            max_rows: DEFAULT_MAX_ROWS,
            expected_field_count: EXPECTED_FIELD_COUNT,
            expected_interval_ms: FIFTEEN_MINUTES_MS,
        }
    }
}

/// Category of a single shape problem found in a fixture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueKind {
    /// The input was empty or only whitespace.
    EmptyInput,
    /// The input was not syntactically valid JSON.
    ParseError,
    /// The top-level JSON value was not an array.
    TopLevelNotArray,
    /// The row count was below the configured minimum.
    TooFewRows,
    /// The row count was above the configured maximum.
    TooManyRows,
    /// A row was not a JSON array.
    RowNotArray,
    /// A row did not have the expected number of fields.
    WrongFieldCount,
    /// A field had the wrong JSON type for its position.
    WrongFieldType,
    /// A decimal-string field did not parse as a finite decimal.
    InvalidDecimal,
    /// An integer field did not fit in an `i64` or was not integral.
    InvalidInteger,
    /// A price or volume field was negative (or a price was zero).
    NegativeValue,
    /// High/low did not bracket open/close within the row.
    PriceRangeInconsistent,
    /// Open times were not strictly increasing by the expected interval.
    IntervalMismatch,
    /// Close time was not `open_time + interval - 1`.
    CloseTimeMismatch,
}

/// One shape problem, located by row and/or field index when known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureIssue {
    /// Zero-based row index, when the problem belongs to a specific row.
    pub row: Option<usize>,
    /// Zero-based field index within the row, when applicable.
    pub field: Option<usize>,
    /// Category of the problem.
    pub kind: IssueKind,
    /// Human-readable explanation, safe to show in test output or logs.
    pub message: String,
}

impl FixtureIssue {
    /// Creates an issue not tied to any row or field.
    pub fn global(kind: IssueKind, message: String) -> Self {
        Self {
            row: None,
            field: None,
            kind,
            message,
        }
    }

    /// Creates an issue tied to a whole row.
    pub fn at_row(row: usize, kind: IssueKind, message: String) -> Self {
        Self {
            row: Some(row),
            field: None,
            kind,
            message,
        }
    }

    /// Creates an issue tied to one field of one row.
    pub fn at_field(row: usize, field: usize, kind: IssueKind, message: String) -> Self {
        Self {
            row: Some(row),
            field: Some(field),
            kind,
            message,
        }
    }
}

/// Outcome of validating one fixture: observed shape plus every issue found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FixtureShapeReport {
    /// Number of top-level rows observed (0 when unparseable or not an array).
    pub row_count: usize,
    /// Field count of each row that was an array, in row order. Rows that
    /// were not arrays contribute no entry.
    pub field_counts: Vec<usize>,
    /// Open time of the first row with a valid integer open time, if any.
    pub first_open_time_ms: Option<i64>,
    /// Open time of the last row with a valid integer open time, if any.
    pub last_open_time_ms: Option<i64>,
    /// All shape problems found, in the order they were detected.
    pub issues: Vec<FixtureIssue>,
}

impl FixtureShapeReport {
    /// Returns `true` when no issues were found.
    pub fn is_valid(&self) -> bool {
        self.issues.is_empty()
    }

    /// Number of issues found.
    pub fn issue_count(&self) -> usize {
        self.issues.len()
    }

    /// Returns `true` when at least one issue of the given kind was found.
    pub fn has_issue(&self, kind: IssueKind) -> bool {
        self.issues.iter().any(|issue| issue.kind == kind)
    }

    /// Returns `true` when every observed row had exactly `expected` fields.
    pub fn all_rows_have_field_count(&self, expected: usize) -> bool {
        !self.field_counts.is_empty()
            && self.field_counts.iter().all(|count| *count == expected)
    }
}

/// Minimal JSON value model, sufficient for shape validation. Numbers keep
/// their raw token so integer-versus-decimal form can be checked exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonValue {
    /// JSON `null`.
    Null,
    /// JSON `true` / `false`.
    Bool(bool),
    /// JSON number, stored as its raw source token.
    Number(String),
    /// JSON string, stored decoded.
    String(String),
    /// JSON array.
    Array(Vec<JsonValue>),
    /// JSON object as ordered key/value pairs.
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    /// Short type name used in issue messages: `"null"`, `"bool"`,
    /// `"number"`, `"string"`, `"array"`, or `"object"`.
    pub fn type_name(&self) -> &'static str {
        match self {
            JsonValue::Null => "null",
            JsonValue::Bool(_) => "bool",
            JsonValue::Number(_) => "number",
            JsonValue::String(_) => "string",
            JsonValue::Array(_) => "array",
            JsonValue::Object(_) => "object",
        }
    }

    /// Returns the row slice when this value is an array, else `None`.
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Returns the decoded contents when this value is a string, else `None`.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(text) => Some(text),
            _ => None,
        }
    }
}

/// Recursive-descent JSON parser over raw bytes. All failures are returned
/// as `Err(String)` with a byte offset; it never panics on malformed input.
#[derive(Debug, Clone)]
pub struct JsonParser<'a> {
    /// Source bytes being parsed.
    pub bytes: &'a [u8],
    /// Current byte offset into `bytes`.
    pub pos: usize,
}

impl<'a> JsonParser<'a> {
    /// Creates a parser positioned at the start of `input`.
    pub fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    /// Parses a complete JSON document, rejecting trailing non-whitespace.
    pub fn parse_document(&mut self) -> Result<JsonValue, String> {
        let value = self.parse_value(0)?;
        self.skip_whitespace();
        if self.pos != self.bytes.len() {
            return Err(format!("trailing characters at byte {}", self.pos));
        }
        Ok(value)
    }

    /// Skips JSON whitespace (space, tab, newline, carriage return).
    pub fn skip_whitespace(&mut self) {
        while let Some(byte) = self.peek() {
            if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos = self.pos.saturating_add(1);
            } else {
                break;
            }
        }
    }

    /// Returns the byte at the current offset, if any.
    pub fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    /// Parses one JSON value at the given nesting depth.
    pub fn parse_value(&mut self, depth: usize) -> Result<JsonValue, String> {
        if depth > MAX_JSON_DEPTH {
            return Err(format!("nesting deeper than {MAX_JSON_DEPTH} levels"));
        }
        self.skip_whitespace();
        match self.peek() {
            None => Err("unexpected end of input".to_string()),
            Some(b'[') => self.parse_array(depth),
            Some(b'{') => self.parse_object(depth),
            Some(b'"') => Ok(JsonValue::String(self.parse_string()?)),
            Some(b't') => self.parse_literal("true", JsonValue::Bool(true)),
            Some(b'f') => self.parse_literal("false", JsonValue::Bool(false)),
            Some(b'n') => self.parse_literal("null", JsonValue::Null),
            Some(byte) if byte == b'-' || byte.is_ascii_digit() => self.parse_number(),
            Some(byte) => Err(format!("unexpected byte 0x{byte:02x} at byte {}", self.pos)),
        }
    }

    /// Parses a fixed literal such as `true`, `false`, or `null`.
    pub fn parse_literal(&mut self, literal: &str, value: JsonValue) -> Result<JsonValue, String> {
        let end = self.pos.saturating_add(literal.len());
        let slice = self.bytes.get(self.pos..end);
        if slice == Some(literal.as_bytes()) {
            self.pos = end;
            Ok(value)
        } else {
            Err(format!("invalid literal at byte {}", self.pos))
        }
    }

    /// Parses a JSON array; the current byte must be `[`.
    pub fn parse_array(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.pos = self.pos.saturating_add(1);
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.pos = self.pos.saturating_add(1);
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value(depth.saturating_add(1))?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.pos = self.pos.saturating_add(1);
                }
                Some(b']') => {
                    self.pos = self.pos.saturating_add(1);
                    return Ok(JsonValue::Array(items));
                }
                _ => {
                    return Err(format!("expected ',' or ']' at byte {}", self.pos));
                }
            }
        }
    }

    /// Parses a JSON object; the current byte must be `{`.
    pub fn parse_object(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.pos = self.pos.saturating_add(1);
        let mut pairs = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.pos = self.pos.saturating_add(1);
            return Ok(JsonValue::Object(pairs));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(format!("expected object key string at byte {}", self.pos));
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at byte {}", self.pos));
            }
            self.pos = self.pos.saturating_add(1);
            let value = self.parse_value(depth.saturating_add(1))?;
            pairs.push((key, value));
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.pos = self.pos.saturating_add(1);
                }
                Some(b'}') => {
                    self.pos = self.pos.saturating_add(1);
                    return Ok(JsonValue::Object(pairs));
                }
                _ => {
                    return Err(format!("expected ',' or '}}' at byte {}", self.pos));
                }
            }
        }
    }

    /// Parses a JSON string; the current byte must be `"`. Handles the
    /// standard escapes including `\uXXXX` (surrogate pairs are decoded
    /// best-effort; fixture strings are plain ASCII decimals).
    pub fn parse_string(&mut self) -> Result<String, String> {
        self.pos = self.pos.saturating_add(1);
        let mut out: Vec<u8> = Vec::new();
        loop {
            let byte = match self.peek() {
                Some(byte) => byte,
                None => return Err("unterminated string".to_string()),
            };
            self.pos = self.pos.saturating_add(1);
            match byte {
                b'"' => return Ok(String::from_utf8_lossy(&out).into_owned()),
                b'\\' => self.parse_escape(&mut out)?,
                0x00..=0x1f => {
                    return Err(format!(
                        "control character in string at byte {}",
                        self.pos.saturating_sub(1)
                    ));
                }
                _ => out.push(byte),
            }
        }
    }

    /// Parses one escape sequence after a backslash, appending to `out`.
    pub fn parse_escape(&mut self, out: &mut Vec<u8>) -> Result<(), String> {
        let byte = match self.peek() {
            Some(byte) => byte,
            None => return Err("unterminated escape sequence".to_string()),
        };
        self.pos = self.pos.saturating_add(1);
        match byte {
            b'"' => out.push(b'"'),
            b'\\' => out.push(b'\\'),
            b'/' => out.push(b'/'),
            b'b' => out.push(0x08),
            b'f' => out.push(0x0c),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'u' => {
                let code = self.parse_hex4()?;
                let ch = char::from_u32(code).unwrap_or('\u{fffd}');
                let mut buf = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            }
            _ => {
                return Err(format!(
                    "invalid escape at byte {}",
                    self.pos.saturating_sub(1)
                ));
            }
        }
        Ok(())
    }

    /// Parses exactly four hexadecimal digits of a `\uXXXX` escape.
    pub fn parse_hex4(&mut self) -> Result<u32, String> {
        let mut value: u32 = 0;
        for _ in 0..4 {
            let byte = match self.peek() {
                Some(byte) => byte,
                None => return Err("unterminated \\u escape".to_string()),
            };
            let digit = match (byte as char).to_digit(16) {
                Some(digit) => digit,
                None => {
                    return Err(format!("invalid hex digit at byte {}", self.pos));
                }
            };
            value = value.saturating_mul(16).saturating_add(digit);
            self.pos = self.pos.saturating_add(1);
        }
        Ok(value)
    }

    /// Parses a JSON number token, keeping its raw text for later checks.
    pub fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos = self.pos.saturating_add(1);
        }
        let mut saw_digit = false;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_digit() || matches!(byte, b'.' | b'e' | b'E' | b'+' | b'-') {
                if byte.is_ascii_digit() {
                    saw_digit = true;
                }
                self.pos = self.pos.saturating_add(1);
            } else {
                break;
            }
        }
        if !saw_digit {
            return Err(format!("invalid number at byte {start}"));
        }
        let token = String::from_utf8_lossy(&self.bytes[start..self.pos]).into_owned();
        if token.parse::<f64>().is_err() {
            return Err(format!("invalid number '{token}' at byte {start}"));
        }
        Ok(JsonValue::Number(token))
    }
}

/// Parses `input` as JSON, returning the value or a parse error message.
pub fn parse_json(input: &str) -> Result<JsonValue, String> {
    JsonParser::new(input).parse_document()
}

/// Returns `true` when `token` is a plain integer token: an optional minus
/// sign followed by one or more ASCII digits, with no fraction or exponent.
pub fn is_integer_token(token: &str) -> bool {
    let digits = token.strip_prefix('-').unwrap_or(token);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Parses a decimal-string field into a finite `f64`. Rejects empty text,
/// surrounding whitespace, `NaN`/`inf` spellings, and non-decimal characters
/// that `f64::from_str` would otherwise accept.
pub fn parse_decimal(text: &str) -> Option<f64> {
    if text.is_empty() || text.trim() != text {
        return None;
    }
    let mut saw_digit = false;
    for byte in text.bytes() {
        match byte {
            b'0'..=b'9' => saw_digit = true,
            b'.' | b'-' | b'+' | b'e' | b'E' => {}
            _ => return None,
        }
    }
    if !saw_digit {
        return None;
    }
    match text.parse::<f64>() {
        Ok(value) if value.is_finite() => Some(value),
        _ => None,
    }
}

/// Validates one field against its expected type, appending any issue to
/// `report`. Returns the numeric value when one could be extracted: the
/// integer as `f64` for integer fields, the parsed decimal otherwise.
pub fn validate_field(
    report: &mut FixtureShapeReport,
    row: usize,
    index: usize,
    value: &JsonValue,
) -> Option<f64> {
    let expected = expected_field_type(index)?;
    match expected {
        FieldType::IntegerNumber => validate_integer_field(report, row, index, value),
        FieldType::DecimalString => validate_decimal_field(report, row, index, value),
    }
}

/// Validates an integer-number field (open time, close time, trade count).
pub fn validate_integer_field(
    report: &mut FixtureShapeReport,
    row: usize,
    index: usize,
    value: &JsonValue,
) -> Option<f64> {
    let token = match value {
        JsonValue::Number(token) => token,
        other => {
            report.issues.push(FixtureIssue::at_field(
                row,
                index,
                IssueKind::WrongFieldType,
                format!(
                    "field {} ({}) must be an integer number, found {}",
                    index,
                    field_name(index),
                    other.type_name()
                ),
            ));
            return None;
        }
    };
    if !is_integer_token(token) {
        report.issues.push(FixtureIssue::at_field(
            row,
            index,
            IssueKind::InvalidInteger,
            format!(
                "field {} ({}) must be an integer, found '{token}'",
                index,
                field_name(index)
            ),
        ));
        return None;
    }
    match token.parse::<i64>() {
        Ok(parsed) => {
            if parsed < 0 {
                report.issues.push(FixtureIssue::at_field(
                    row,
                    index,
                    IssueKind::NegativeValue,
                    format!(
                        "field {} ({}) must not be negative, found {parsed}",
                        index,
                        field_name(index)
                    ),
                ));
            }
            Some(parsed as f64)
        }
        Err(_) => {
            report.issues.push(FixtureIssue::at_field(
                row,
                index,
                IssueKind::InvalidInteger,
                format!(
                    "field {} ({}) does not fit in i64: '{token}'",
                    index,
                    field_name(index)
                ),
            ));
            None
        }
    }
}

/// Validates a decimal-string field (prices, volumes, ignore).
pub fn validate_decimal_field(
    report: &mut FixtureShapeReport,
    row: usize,
    index: usize,
    value: &JsonValue,
) -> Option<f64> {
    let text = match value.as_str() {
        Some(text) => text,
        None => {
            report.issues.push(FixtureIssue::at_field(
                row,
                index,
                IssueKind::WrongFieldType,
                format!(
                    "field {} ({}) must be a decimal string, found {}",
                    index,
                    field_name(index),
                    value.type_name()
                ),
            ));
            return None;
        }
    };
    let parsed = match parse_decimal(text) {
        Some(parsed) => parsed,
        None => {
            report.issues.push(FixtureIssue::at_field(
                row,
                index,
                IssueKind::InvalidDecimal,
                format!(
                    "field {} ({}) is not a finite decimal: '{text}'",
                    index,
                    field_name(index)
                ),
            ));
            return None;
        }
    };
    let is_price = (1..=4).contains(&index);
    if parsed < 0.0 || (is_price && parsed <= 0.0) {
        report.issues.push(FixtureIssue::at_field(
            row,
            index,
            IssueKind::NegativeValue,
            format!(
                "field {} ({}) must be {}, found '{text}'",
                index,
                field_name(index),
                if is_price { "positive" } else { "non-negative" }
            ),
        ));
    }
    Some(parsed)
}

/// Checks that high/low bracket open/close when all four prices parsed.
/// A small epsilon absorbs decimal-string rounding at the last digit.
pub fn validate_price_range(
    report: &mut FixtureShapeReport,
    row: usize,
    open: Option<f64>,
    high: Option<f64>,
    low: Option<f64>,
    close: Option<f64>,
) {
    let (open, high, low, close) = match (open, high, low, close) {
        (Some(open), Some(high), Some(low), Some(close)) => (open, high, low, close),
        _ => return,
    };
    let epsilon = 1e-9;
    let bracketed = high + epsilon >= open.max(close) && low - epsilon <= open.min(close);
    if !bracketed || high + epsilon < low {
        report.issues.push(FixtureIssue::at_row(
            row,
            IssueKind::PriceRangeInconsistent,
            format!(
                "row {row}: high {high} / low {low} do not bracket \
                 open {open} / close {close}"
            ),
        ));
    }
}

/// Extracts an `i64` from a field value when it is an integer number token.
pub fn integer_field_value(value: Option<&JsonValue>) -> Option<i64> {
    match value {
        Some(JsonValue::Number(token)) if is_integer_token(token) => token.parse::<i64>().ok(),
        _ => None,
    }
}

/// Validates the shape of a testnet-shaped kline fixture under `config`.
///
/// Checks, in order: non-empty input, JSON syntax, top-level array, row
/// count bounds, per-row array shape and field count, per-field JSON types
/// and numeric sanity, price-range consistency, and (when
/// `config.expected_interval_ms > 0`) open-time spacing plus close-time
/// alignment. All problems are collected; the function never panics.
pub fn validate_fixture_shape(input: &str, config: &ShapeConfig) -> FixtureShapeReport {
    let mut report = FixtureShapeReport::default();
    if input.trim().is_empty() {
        report.issues.push(FixtureIssue::global(
            IssueKind::EmptyInput,
            "fixture input is empty".to_string(),
        ));
        return report;
    }
    let parsed = match parse_json(input) {
        Ok(value) => value,
        Err(message) => {
            report.issues.push(FixtureIssue::global(
                IssueKind::ParseError,
                format!("fixture is not valid JSON: {message}"),
            ));
            return report;
        }
    };
    let rows = match parsed.as_array() {
        Some(rows) => rows,
        None => {
            report.issues.push(FixtureIssue::global(
                IssueKind::TopLevelNotArray,
                format!(
                    "top level must be an array of kline rows, found {}",
                    parsed.type_name()
                ),
            ));
            return report;
        }
    };
    report.row_count = rows.len();
    if rows.len() < config.min_rows {
        report.issues.push(FixtureIssue::global(
            IssueKind::TooFewRows,
            format!(
                "fixture has {} rows, minimum is {}",
                rows.len(),
                config.min_rows
            ),
        ));
    }
    if rows.len() > config.max_rows {
        report.issues.push(FixtureIssue::global(
            IssueKind::TooManyRows,
            format!(
                "fixture has {} rows, maximum is {}",
                rows.len(),
                config.max_rows
            ),
        ));
    }
    let mut previous_open: Option<i64> = None;
    for (row_index, row_value) in rows.iter().enumerate() {
        let fields = match row_value.as_array() {
            Some(fields) => fields,
            None => {
                report.issues.push(FixtureIssue::at_row(
                    row_index,
                    IssueKind::RowNotArray,
                    format!(
                        "row {row_index} must be an array, found {}",
                        row_value.type_name()
                    ),
                ));
                continue;
            }
        };
        report.field_counts.push(fields.len());
        if fields.len() != config.expected_field_count {
            report.issues.push(FixtureIssue::at_row(
                row_index,
                IssueKind::WrongFieldCount,
                format!(
                    "row {row_index} has {} fields, expected {}",
                    fields.len(),
                    config.expected_field_count
                ),
            ));
        }
        let mut numeric: Vec<Option<f64>> = Vec::with_capacity(fields.len());
        for (index, field) in fields.iter().enumerate() {
            numeric.push(validate_field(&mut report, row_index, index, field));
        }
        let get = |index: usize| numeric.get(index).copied().flatten();
        validate_price_range(&mut report, row_index, get(1), get(2), get(3), get(4));
        let open_time = integer_field_value(fields.first());
        let close_time = integer_field_value(fields.get(6));
        if let Some(open_time) = open_time {
            if report.first_open_time_ms.is_none() {
                report.first_open_time_ms = Some(open_time);
            }
            report.last_open_time_ms = Some(open_time);
            if config.expected_interval_ms > 0 {
                if let Some(previous) = previous_open {
                    let gap = open_time.checked_sub(previous);
                    if gap != Some(config.expected_interval_ms) {
                        report.issues.push(FixtureIssue::at_row(
                            row_index,
                            IssueKind::IntervalMismatch,
                            format!(
                                "row {row_index} open_time {open_time} is not \
                                 {} ms after previous open_time {previous}",
                                config.expected_interval_ms
                            ),
                        ));
                    }
                }
                if let Some(close_time) = close_time {
                    let expected_close = open_time
                        .checked_add(config.expected_interval_ms)
                        .and_then(|end| end.checked_sub(1));
                    if Some(close_time) != expected_close {
                        report.issues.push(FixtureIssue::at_field(
                            row_index,
                            6,
                            IssueKind::CloseTimeMismatch,
                            format!(
                                "row {row_index} close_time {close_time} does \
                                 not equal open_time + interval - 1"
                            ),
                        ));
                    }
                }
            }
            previous_open = Some(open_time);
        }
    }
    report
}

/// Validates a fixture under the default [`ShapeConfig`] (1..=1000 rows,
/// twelve fields per row, 15-minute spacing).
pub fn validate_fixture_shape_default(input: &str) -> FixtureShapeReport {
    validate_fixture_shape(input, &ShapeConfig::default())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn valid_row(open_time: i64) -> String {
        format!(
            "[{open_time},\"67000.10\",\"67100.00\",\"66950.00\",\"67080.50\",\
             \"12.345\",{},\"826000.00\",321,\"6.100\",\"409000.00\",\"0\"]",
            open_time + FIFTEEN_MINUTES_MS - 1
        )
    }

    pub fn valid_fixture() -> String {
        let first = 1_700_000_100_000_i64;
        format!(
            "[{},{}]",
            valid_row(first),
            valid_row(first + FIFTEEN_MINUTES_MS)
        )
    }

    #[test]
    pub fn valid_fixture_passes_all_checks() {
        let report = validate_fixture_shape_default(&valid_fixture());
        assert!(report.is_valid(), "issues: {:?}", report.issues);
        assert_eq!(report.row_count, 2);
        assert_eq!(report.field_counts, vec![12, 12]);
        assert!(report.all_rows_have_field_count(EXPECTED_FIELD_COUNT));
        assert_eq!(report.first_open_time_ms, Some(1_700_000_100_000));
        assert_eq!(
            report.last_open_time_ms,
            Some(1_700_000_100_000 + FIFTEEN_MINUTES_MS)
        );
    }

    #[test]
    pub fn empty_and_malformed_inputs_are_reported_not_panicked() {
        let empty = validate_fixture_shape_default("   ");
        assert!(empty.has_issue(IssueKind::EmptyInput));
        assert_eq!(empty.row_count, 0);

        let broken = validate_fixture_shape_default("[[1700000100000,\"1\"");
        assert!(broken.has_issue(IssueKind::ParseError));

        let trailing = validate_fixture_shape_default("[] extra");
        assert!(trailing.has_issue(IssueKind::ParseError));
    }

    #[test]
    pub fn top_level_and_row_shape_problems_are_flagged() {
        let object = validate_fixture_shape_default("{\"klines\":[]}");
        assert!(object.has_issue(IssueKind::TopLevelNotArray));

        let scalar_row = validate_fixture_shape_default("[42]");
        assert!(scalar_row.has_issue(IssueKind::RowNotArray));
        assert_eq!(scalar_row.row_count, 1);
        assert!(scalar_row.field_counts.is_empty());
    }

    #[test]
    pub fn row_count_bounds_are_enforced() {
        let config = ShapeConfig {
            min_rows: 3,
            max_rows: 4,
            ..ShapeConfig::default()
        };
        let too_few = validate_fixture_shape(&valid_fixture(), &config);
        assert!(too_few.has_issue(IssueKind::TooFewRows));

        let strict_max = ShapeConfig {
            max_rows: 1,
            ..ShapeConfig::default()
        };
        let too_many = validate_fixture_shape(&valid_fixture(), &strict_max);
        assert!(too_many.has_issue(IssueKind::TooManyRows));
    }

    #[test]
    pub fn wrong_field_count_and_types_are_flagged_per_field() {
        let short = "[[1700000100000,\"1\",\"2\",\"0.5\",\"1.5\",\"10\",\
                      1700001899999,\"15\",7,\"5\",\"7.5\"]]";
        let report = validate_fixture_shape_default(short);
        assert!(report.has_issue(IssueKind::WrongFieldCount));
        assert_eq!(report.field_counts, vec![11]);

        let mistyped = "[[\"1700000100000\",67000.10,\"67100\",\"66950\",\
                         \"67080\",\"12\",1700001899999,\"826000\",\"321\",\
                         \"6\",\"409000\",\"0\"]]";
        let report = validate_fixture_shape_default(mistyped);
        assert!(report.has_issue(IssueKind::WrongFieldType));
        let wrong: Vec<Option<usize>> = report
            .issues
            .iter()
            .filter(|issue| issue.kind == IssueKind::WrongFieldType)
            .map(|issue| issue.field)
            .collect();
        assert_eq!(wrong, vec![Some(0), Some(1), Some(8)]);
    }

    #[test]
    pub fn invalid_decimals_and_negative_values_are_flagged() {
        let bad_decimal = "[[1700000100000,\"NaN\",\"2\",\"0.5\",\"1.5\",\"10\",\
                            1700001899999,\"15\",7,\"5\",\"7.5\",\"0\"]]";
        let report = validate_fixture_shape_default(bad_decimal);
        assert!(report.has_issue(IssueKind::InvalidDecimal));

        let negative = "[[1700000100000,\"-1\",\"2\",\"0.5\",\"1.5\",\"-10\",\
                         1700001899999,\"15\",-7,\"5\",\"7.5\",\"0\"]]";
        let report = validate_fixture_shape_default(negative);
        assert!(report.has_issue(IssueKind::NegativeValue));
        assert!(report.issue_count() >= 3);
    }

    #[test]
    pub fn interval_and_close_time_mismatches_are_flagged() {
        let first = 1_700_000_100_000_i64;
        let fixture = format!("[{},{}]", valid_row(first), valid_row(first + 60_000));
        let report = validate_fixture_shape_default(&fixture);
        assert!(report.has_issue(IssueKind::IntervalMismatch));

        let bad_close = "[[1700000100000,\"1\",\"2\",\"0.5\",\"1.5\",\"10\",\
                          1700000100000,\"15\",7,\"5\",\"7.5\",\"0\"]]";
        let report = validate_fixture_shape_default(bad_close);
        assert!(report.has_issue(IssueKind::CloseTimeMismatch));

        let relaxed = ShapeConfig {
            expected_interval_ms: 0,
            ..ShapeConfig::default()
        };
        let report = validate_fixture_shape(bad_close, &relaxed);
        assert!(report.is_valid(), "issues: {:?}", report.issues);
    }

    #[test]
    pub fn price_range_and_field_metadata_helpers_behave() {
        let inverted = "[[1700000100000,\"10\",\"9\",\"11\",\"10\",\"1\",\
                         1700001899999,\"10\",1,\"0.5\",\"5\",\"0\"]]";
        let report = validate_fixture_shape_default(inverted);
        assert!(report.has_issue(IssueKind::PriceRangeInconsistent));

        assert_eq!(expected_field_type(0), Some(FieldType::IntegerNumber));
        assert_eq!(expected_field_type(4), Some(FieldType::DecimalString));
        assert_eq!(expected_field_type(12), None);
        assert_eq!(field_name(6), "close_time");
        assert_eq!(field_name(99), "unknown");
        assert!(is_integer_token("-42"));
        assert!(!is_integer_token("4.2"));
        assert!(parse_decimal("0.00000001").is_some());
        assert!(parse_decimal("inf").is_none());
        assert!(parse_decimal("").is_none());
    }
}
