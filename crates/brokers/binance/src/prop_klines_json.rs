//! Property-style shape invariants for Binance Spot kline JSON payloads.
//!
//! A klines response is a JSON array of rows, and each row is a JSON array
//! of exactly [`EXPECTED_FIELD_COUNT`] scalar fields in a fixed order:
//! integer open time, five decimal strings (open, high, low, close,
//! volume), integer close time, decimal-string quote volume, integer
//! trade count, and three decimal strings (taker-buy base volume,
//! taker-buy quote volume, and the trailing "ignore" field).
//!
//! This module checks only that *shape*: outer array, row arrays, row
//! field counts, and the JSON kind of every field. It deliberately does
//! not interpret prices, so a payload can pass here and still fail
//! semantic candle checks elsewhere. Conversely, any payload accepted by
//! [`validate_klines_shape`] is guaranteed to have uniform 12-field rows
//! whose kinds match [`expected_kinds`], which is the invariant the
//! property-style tests in this module hammer with generated payloads,
//! field-count mutations, kind mutations, truncations, and random
//! garbage.
//!
//! The scanner is a small hand-written, std-only JSON-shape reader. It
//! performs no network or file I/O, holds no credentials, and never
//! panics on empty, short, or malformed input: every failure is a
//! [`KlineShapeError`] carrying a byte position. Nested arrays or objects
//! inside a row are rejected rather than skipped, because a kline field
//! is always a scalar. [`make_synthetic_klines_json`] builds labelled
//! synthetic, testnet-shaped fixtures (BTCUSDT 15m by convention of the
//! caller) so tests never depend on a live network.

use std::fmt;

/// Number of fields in a canonical Binance kline row, including the
/// trailing unused "ignore" field.
pub const EXPECTED_FIELD_COUNT: usize = 12;

/// Maximum accepted payload size in bytes. Bounds scanner work so a
/// hostile or corrupt body cannot force unbounded allocation.
pub const MAX_INPUT_BYTES: usize = 4 * 1024 * 1024;

/// Maximum accepted number of kline rows in one payload.
pub const MAX_ROW_COUNT: usize = 10_000;

/// Maximum rows [`make_synthetic_klines_json`] will generate, so a
/// careless count cannot allocate an unbounded fixture string.
pub const MAX_SYNTHETIC_ROWS: usize = 1_000;

/// The JSON kind of one kline field, as observed by the shape scanner.
///
/// Decimal strings are distinguished from other strings because Binance
/// sends prices and volumes as strings precisely to preserve decimal
/// precision; a price arriving as a JSON number, or as a non-decimal
/// string, is a shape violation even though both are valid JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// A JSON integer number, such as a millisecond timestamp.
    Integer,
    /// A JSON number with a fraction or exponent part.
    Number,
    /// A JSON string whose content is a plain decimal, such as `"0.5"`.
    DecimalString,
    /// A JSON string whose content is not a plain decimal.
    TextString,
    /// A JSON `true` or `false` literal.
    Boolean,
    /// A JSON `null` literal.
    Null,
}

impl fmt::Display for FieldKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Integer => "integer",
            Self::Number => "number",
            Self::DecimalString => "decimal string",
            Self::TextString => "text string",
            Self::Boolean => "boolean",
            Self::Null => "null",
        };
        write!(f, "{name}")
    }
}

/// Why a payload failed the kline shape invariants.
///
/// Positions are byte offsets into the input. Row and field indices are
/// zero-based. Rejection is always total: no partial report is returned
/// alongside an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KlineShapeError {
    /// The input was empty or only whitespace.
    EmptyInput,
    /// The input exceeded [`MAX_INPUT_BYTES`] bytes.
    InputTooLarge {
        /// Size limit that was exceeded.
        limit: usize,
        /// Actual input size in bytes.
        actual: usize,
    },
    /// The payload contained more than [`MAX_ROW_COUNT`] rows.
    TooManyRows {
        /// Row limit that was exceeded.
        limit: usize,
    },
    /// The payload did not start with `[`.
    ExpectedOuterArray {
        /// Byte position of the offending character.
        pos: usize,
    },
    /// An element of the outer array was not itself an array.
    RowNotArray {
        /// Index of the offending row.
        row: usize,
        /// Byte position of the offending character.
        pos: usize,
    },
    /// A row field was a nested array or object, never a valid scalar.
    NestedValue {
        /// Index of the row containing the field.
        row: usize,
        /// Index of the offending field within the row.
        field: usize,
        /// Byte position of the opening bracket or brace.
        pos: usize,
    },
    /// A field value was not a recognisable JSON scalar.
    InvalidValue {
        /// Byte position where the value started.
        pos: usize,
    },
    /// A string field was unterminated or held a bad escape/control.
    InvalidString {
        /// Byte position where the string started.
        pos: usize,
    },
    /// A number field did not follow JSON number grammar.
    InvalidNumber {
        /// Byte position where the number started.
        pos: usize,
    },
    /// A comma was directly followed by a closing bracket.
    TrailingComma {
        /// Byte position of the closing bracket.
        pos: usize,
    },
    /// After a value, something other than `,` or `]` appeared.
    ExpectedCommaOrBracket {
        /// Byte position of the offending character.
        pos: usize,
    },
    /// The input ended in the middle of the payload structure.
    Unterminated {
        /// Byte position at which more input was expected.
        pos: usize,
    },
    /// Non-whitespace characters followed the closing outer bracket.
    TrailingCharacters {
        /// Byte position of the first trailing character.
        pos: usize,
    },
    /// A row did not have exactly [`EXPECTED_FIELD_COUNT`] fields.
    WrongFieldCount {
        /// Index of the offending row.
        row: usize,
        /// Field count a canonical row must have.
        expected: usize,
        /// Field count actually present.
        actual: usize,
    },
    /// A field's JSON kind did not match the canonical pattern.
    WrongFieldKind {
        /// Index of the offending row.
        row: usize,
        /// Index of the offending field within the row.
        field: usize,
        /// Kind a canonical row has at this index.
        expected: FieldKind,
        /// Kind actually present.
        actual: FieldKind,
    },
}

impl fmt::Display for KlineShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "kline payload is empty"),
            Self::InputTooLarge { limit, actual } => {
                write!(f, "kline payload is {actual} bytes, limit is {limit}")
            }
            Self::TooManyRows { limit } => {
                write!(f, "kline payload has more than {limit} rows")
            }
            Self::ExpectedOuterArray { pos } => {
                write!(f, "kline payload must start with '[' at byte {pos}")
            }
            Self::RowNotArray { row, pos } => {
                write!(f, "kline row {row} is not an array at byte {pos}")
            }
            Self::NestedValue { row, field, pos } => {
                write!(f, "kline row {row} field {field} is nested at byte {pos}")
            }
            Self::InvalidValue { pos } => {
                write!(f, "invalid JSON value at byte {pos}")
            }
            Self::InvalidString { pos } => {
                write!(f, "invalid JSON string at byte {pos}")
            }
            Self::InvalidNumber { pos } => {
                write!(f, "invalid JSON number at byte {pos}")
            }
            Self::TrailingComma { pos } => {
                write!(f, "trailing comma before ']' at byte {pos}")
            }
            Self::ExpectedCommaOrBracket { pos } => {
                write!(f, "expected ',' or ']' at byte {pos}")
            }
            Self::Unterminated { pos } => {
                write!(f, "kline payload ends unexpectedly at byte {pos}")
            }
            Self::TrailingCharacters { pos } => {
                write!(f, "trailing characters after payload at byte {pos}")
            }
            Self::WrongFieldCount {
                row,
                expected,
                actual,
            } => write!(
                f,
                "kline row {row} has {actual} fields, expected {expected}"
            ),
            Self::WrongFieldKind {
                row,
                field,
                expected,
                actual,
            } => write!(
                f,
                "kline row {row} field {field} is {actual}, expected {expected}"
            ),
        }
    }
}

impl std::error::Error for KlineShapeError {}

/// The observed shape of one kline row: its index and the kind of each
/// field in order. The field count is `kinds.len()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowShape {
    /// Zero-based index of this row within the payload.
    pub row_index: usize,
    /// JSON kind of each field, in row order.
    pub kinds: Vec<FieldKind>,
}

impl RowShape {
    /// Number of fields in this row.
    pub fn field_count(&self) -> usize {
        self.kinds.len()
    }

    /// Returns `true` when this row has the canonical field count.
    pub fn has_expected_field_count(&self) -> bool {
        self.field_count() == EXPECTED_FIELD_COUNT
    }

    /// Indices of fields whose kind differs from the canonical pattern.
    ///
    /// Fields beyond the canonical row have no expected kind and are not
    /// reported here; they are a field-count violation instead. A short
    /// row reports only the fields it actually has.
    pub fn kind_mismatch_indices(&self) -> Vec<usize> {
        self.kinds
            .iter()
            .enumerate()
            .filter(|(index, kind)| {
                expected_field_kind(*index).is_some_and(|expected| expected != **kind)
            })
            .map(|(index, _kind)| index)
            .collect()
    }

    /// Returns `true` when the count is canonical and every field kind
    /// matches the canonical pattern.
    pub fn matches_expected_pattern(&self) -> bool {
        self.has_expected_field_count() && self.kind_mismatch_indices().is_empty()
    }
}

/// The observed shape of a whole klines payload: one [`RowShape`] per row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShapeReport {
    /// Shape of each row, in payload order.
    pub rows: Vec<RowShape>,
}

impl ShapeReport {
    /// Returns an empty report, as produced by the payload `[]`.
    pub fn empty() -> Self {
        Self { rows: Vec::new() }
    }

    /// Returns `true` when the payload contained no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Number of rows in the payload.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Field count of every row, in payload order.
    pub fn field_counts(&self) -> Vec<usize> {
        self.rows.iter().map(RowShape::field_count).collect()
    }

    /// Total number of fields across all rows, saturating on overflow.
    pub fn total_fields(&self) -> usize {
        self.rows.iter().fold(0_usize, |total, row| {
            total.saturating_add(row.field_count())
        })
    }

    /// Smallest row field count, or `None` for an empty payload.
    pub fn min_field_count(&self) -> Option<usize> {
        self.rows.iter().map(RowShape::field_count).min()
    }

    /// Largest row field count, or `None` for an empty payload.
    pub fn max_field_count(&self) -> Option<usize> {
        self.rows.iter().map(RowShape::field_count).max()
    }

    /// Returns `true` when every row has the same field count. An empty
    /// payload is vacuously uniform.
    pub fn has_uniform_field_count(&self) -> bool {
        match self.rows.first() {
            None => true,
            Some(first) => self
                .rows
                .iter()
                .all(|row| row.field_count() == first.field_count()),
        }
    }

    /// Returns `true` when every row matches the canonical pattern.
    /// An empty payload is vacuously valid.
    pub fn all_rows_match_expected_pattern(&self) -> bool {
        self.rows.iter().all(RowShape::matches_expected_pattern)
    }

    /// Index of the first row that breaks the canonical pattern, if any.
    pub fn first_bad_row(&self) -> Option<usize> {
        self.rows
            .iter()
            .find(|row| !row.matches_expected_pattern())
            .map(|row| row.row_index)
    }
}

/// The canonical field-kind pattern of a Binance kline row, in order.
pub fn expected_kinds() -> [FieldKind; EXPECTED_FIELD_COUNT] {
    use FieldKind::{DecimalString, Integer};
    [
        Integer,       // 0: open time (ms)
        DecimalString, // 1: open price
        DecimalString, // 2: high price
        DecimalString, // 3: low price
        DecimalString, // 4: close price
        DecimalString, // 5: base asset volume
        Integer,       // 6: close time (ms)
        DecimalString, // 7: quote asset volume
        Integer,       // 8: number of trades
        DecimalString, // 9: taker buy base asset volume
        DecimalString, // 10: taker buy quote asset volume
        DecimalString, // 11: ignore
    ]
}

/// Expected kind of the field at `index`, or `None` past the canonical row.
pub fn expected_field_kind(index: usize) -> Option<FieldKind> {
    expected_kinds().get(index).copied()
}

/// Returns `true` for a plain decimal string such as `"0"`, `"12.5"`, or
/// `"-0.01634790"`.
///
/// Plain means: an optional leading `-`, at least one integer digit, and
/// an optional fraction with at least one digit. Exponents, a leading
/// `+`, a bare `.5`, a trailing dot, whitespace, and empty text are all
/// rejected, matching the decimal strings Binance actually sends.
pub fn is_decimal_string(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0_usize;
    if bytes.first() == Some(&b'-') {
        index = 1;
    }
    let integer_start = index;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index = index.saturating_add(1);
    }
    if index == integer_start {
        return false;
    }
    if bytes.get(index) == Some(&b'.') {
        index = index.saturating_add(1);
        let fraction_start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index = index.saturating_add(1);
        }
        if index == fraction_start {
            return false;
        }
    }
    index == bytes.len()
}

/// A byte cursor over the payload being scanned.
///
/// Exposed so callers and tests can drive the scalar readers directly;
/// most code should prefer [`scan_klines_shape`]. All readers advance
/// `pos` only over bytes they have validated and report positions
/// instead of panicking at end of input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapeCursor<'a> {
    /// The payload bytes being scanned.
    pub bytes: &'a [u8],
    /// Current byte offset into `bytes`.
    pub pos: usize,
}

impl<'a> ShapeCursor<'a> {
    /// Creates a cursor at the start of `input`.
    pub fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    /// Returns `true` when no bytes remain.
    pub fn is_exhausted(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    /// The next byte without consuming it, or `None` at end of input.
    pub fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    /// Advances past JSON whitespace (space, tab, newline, carriage return).
    pub fn skip_whitespace(&mut self) {
        while self
            .peek()
            .is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.pos = self.pos.saturating_add(1);
        }
    }

    /// Consumes `expected` if it is the next byte; reports whether it did.
    pub fn consume(&mut self, expected: u8) -> bool {
        if self.peek() == Some(expected) {
            self.pos = self.pos.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Reads one JSON string and classifies its content.
    ///
    /// The cursor must be on the opening quote. Escapes are validated
    /// (including `\uXXXX` hex digits) but not decoded; a string holding
    /// any escape is [`FieldKind::TextString`], since a Binance decimal
    /// never needs one.
    ///
    /// # Errors
    ///
    /// Returns [`KlineShapeError::InvalidString`] for an unterminated
    /// string, a bad escape, or a raw control character.
    pub fn read_string_kind(&mut self) -> Result<FieldKind, KlineShapeError> {
        let start = self.pos;
        if !self.consume(b'"') {
            return Err(KlineShapeError::InvalidString { pos: start });
        }
        let content_start = self.pos;
        let mut has_escape = false;
        loop {
            let Some(byte) = self.peek() else {
                return Err(KlineShapeError::InvalidString { pos: start });
            };
            match byte {
                b'"' => {
                    let content = &self.bytes[content_start..self.pos];
                    self.pos = self.pos.saturating_add(1);
                    if has_escape {
                        return Ok(FieldKind::TextString);
                    }
                    return Ok(match std::str::from_utf8(content) {
                        Ok(text) if is_decimal_string(text) => FieldKind::DecimalString,
                        _ => FieldKind::TextString,
                    });
                }
                b'\\' => {
                    has_escape = true;
                    self.pos = self.pos.saturating_add(1);
                    self.read_escape(start)?;
                }
                0x00..=0x1f => {
                    return Err(KlineShapeError::InvalidString { pos: start });
                }
                _ => {
                    self.pos = self.pos.saturating_add(1);
                }
            }
        }
    }

    /// Validates one escape sequence after its backslash was consumed.
    ///
    /// # Errors
    ///
    /// Returns [`KlineShapeError::InvalidString`] anchored at `start`,
    /// the opening quote of the containing string.
    pub fn read_escape(&mut self, start: usize) -> Result<(), KlineShapeError> {
        let Some(byte) = self.peek() else {
            return Err(KlineShapeError::InvalidString { pos: start });
        };
        self.pos = self.pos.saturating_add(1);
        match byte {
            b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => Ok(()),
            b'u' => {
                for _ in 0..4 {
                    let hex = self.peek().is_some_and(|digit| digit.is_ascii_hexdigit());
                    if !hex {
                        return Err(KlineShapeError::InvalidString { pos: start });
                    }
                    self.pos = self.pos.saturating_add(1);
                }
                Ok(())
            }
            _ => Err(KlineShapeError::InvalidString { pos: start }),
        }
    }

    /// Reads one JSON number and classifies it as integer or not.
    ///
    /// # Errors
    ///
    /// Returns [`KlineShapeError::InvalidNumber`] when the bytes do not
    /// follow JSON number grammar (for example `01`, `1.`, or `-`).
    pub fn read_number_kind(&mut self) -> Result<FieldKind, KlineShapeError> {
        let start = self.pos;
        self.consume(b'-');
        match self.peek() {
            Some(b'0') => {
                self.pos = self.pos.saturating_add(1);
                if self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    return Err(KlineShapeError::InvalidNumber { pos: start });
                }
            }
            Some(byte) if byte.is_ascii_digit() => {
                self.skip_digits();
            }
            _ => return Err(KlineShapeError::InvalidNumber { pos: start }),
        }
        let mut is_integer = true;
        if self.consume(b'.') {
            is_integer = false;
            if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                return Err(KlineShapeError::InvalidNumber { pos: start });
            }
            self.skip_digits();
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_integer = false;
            self.pos = self.pos.saturating_add(1);
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos = self.pos.saturating_add(1);
            }
            if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                return Err(KlineShapeError::InvalidNumber { pos: start });
            }
            self.skip_digits();
        }
        if is_integer {
            Ok(FieldKind::Integer)
        } else {
            Ok(FieldKind::Number)
        }
    }

    /// Advances past a run of ASCII digits (possibly empty).
    pub fn skip_digits(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.pos = self.pos.saturating_add(1);
        }
    }

    /// Reads an exact literal such as `true`, returning `kind` on success.
    ///
    /// # Errors
    ///
    /// Returns [`KlineShapeError::InvalidValue`] when the literal is not
    /// present in full at the cursor.
    pub fn read_literal(
        &mut self,
        literal: &str,
        kind: FieldKind,
    ) -> Result<FieldKind, KlineShapeError> {
        let start = self.pos;
        let rest = self.bytes.get(self.pos..).unwrap_or(&[]);
        if rest.starts_with(literal.as_bytes()) {
            self.pos = self.pos.saturating_add(literal.len());
            Ok(kind)
        } else {
            Err(KlineShapeError::InvalidValue { pos: start })
        }
    }

    /// Reads one scalar field value and returns its kind.
    ///
    /// `row` and `field` only label a [`KlineShapeError::NestedValue`]
    /// error; they do not affect scanning.
    ///
    /// # Errors
    ///
    /// Returns an error for nested arrays/objects and for bytes that do
    /// not start a valid JSON scalar.
    pub fn read_scalar_kind(
        &mut self,
        row: usize,
        field: usize,
    ) -> Result<FieldKind, KlineShapeError> {
        let start = self.pos;
        match self.peek() {
            None => Err(KlineShapeError::Unterminated { pos: start }),
            Some(b'"') => self.read_string_kind(),
            Some(b'[' | b'{') => Err(KlineShapeError::NestedValue {
                row,
                field,
                pos: start,
            }),
            Some(b't') => self.read_literal("true", FieldKind::Boolean),
            Some(b'f') => self.read_literal("false", FieldKind::Boolean),
            Some(b'n') => self.read_literal("null", FieldKind::Null),
            Some(byte) if byte == b'-' || byte.is_ascii_digit() => self.read_number_kind(),
            Some(_) => Err(KlineShapeError::InvalidValue { pos: start }),
        }
    }
}

/// Scans a klines payload and reports the shape of every row.
///
/// This checks JSON structure only: an outer array of row arrays of
/// scalars. Rows of any field count and any scalar kinds scan
/// successfully; use [`validate_klines_shape`] for the canonical
/// 12-field pattern. Whitespace between tokens is insignificant.
///
/// # Errors
///
/// Returns a [`KlineShapeError`] for empty, oversized, structurally
/// malformed, or trailing-garbage input. Never panics.
pub fn scan_klines_shape(input: &str) -> Result<ShapeReport, KlineShapeError> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(KlineShapeError::InputTooLarge {
            limit: MAX_INPUT_BYTES,
            actual: input.len(),
        });
    }
    let mut cursor = ShapeCursor::new(input);
    cursor.skip_whitespace();
    let Some(first) = cursor.peek() else {
        return Err(KlineShapeError::EmptyInput);
    };
    if first != b'[' {
        return Err(KlineShapeError::ExpectedOuterArray { pos: cursor.pos });
    }
    cursor.pos = cursor.pos.saturating_add(1);
    let mut rows: Vec<RowShape> = Vec::new();
    cursor.skip_whitespace();
    if cursor.consume(b']') {
        finish_payload(&mut cursor)?;
        return Ok(ShapeReport { rows });
    }
    loop {
        if rows.len() >= MAX_ROW_COUNT {
            return Err(KlineShapeError::TooManyRows {
                limit: MAX_ROW_COUNT,
            });
        }
        let row = scan_row(&mut cursor, rows.len())?;
        rows.push(row);
        cursor.skip_whitespace();
        if cursor.consume(b',') {
            cursor.skip_whitespace();
            if cursor.peek() == Some(b']') {
                return Err(KlineShapeError::TrailingComma { pos: cursor.pos });
            }
            continue;
        }
        if cursor.consume(b']') {
            break;
        }
        return Err(match cursor.peek() {
            None => KlineShapeError::Unterminated { pos: cursor.pos },
            Some(_) => KlineShapeError::ExpectedCommaOrBracket { pos: cursor.pos },
        });
    }
    finish_payload(&mut cursor)?;
    Ok(ShapeReport { rows })
}

/// Scans one row array starting at the cursor.
///
/// # Errors
///
/// Returns [`KlineShapeError::RowNotArray`] when the row does not start
/// with `[`, plus the scalar and separator errors of its fields.
pub fn scan_row(
    cursor: &mut ShapeCursor<'_>,
    row_index: usize,
) -> Result<RowShape, KlineShapeError> {
    cursor.skip_whitespace();
    match cursor.peek() {
        None => return Err(KlineShapeError::Unterminated { pos: cursor.pos }),
        Some(b'[') => cursor.pos = cursor.pos.saturating_add(1),
        Some(_) => {
            return Err(KlineShapeError::RowNotArray {
                row: row_index,
                pos: cursor.pos,
            });
        }
    }
    let mut kinds: Vec<FieldKind> = Vec::new();
    cursor.skip_whitespace();
    if cursor.consume(b']') {
        return Ok(RowShape { row_index, kinds });
    }
    loop {
        cursor.skip_whitespace();
        let kind = cursor.read_scalar_kind(row_index, kinds.len())?;
        kinds.push(kind);
        cursor.skip_whitespace();
        if cursor.consume(b',') {
            cursor.skip_whitespace();
            if cursor.peek() == Some(b']') {
                return Err(KlineShapeError::TrailingComma { pos: cursor.pos });
            }
            continue;
        }
        if cursor.consume(b']') {
            break;
        }
        return Err(match cursor.peek() {
            None => KlineShapeError::Unterminated { pos: cursor.pos },
            Some(_) => KlineShapeError::ExpectedCommaOrBracket { pos: cursor.pos },
        });
    }
    Ok(RowShape { row_index, kinds })
}

/// Checks that only whitespace remains after the outer closing bracket.
///
/// # Errors
///
/// Returns [`KlineShapeError::TrailingCharacters`] otherwise.
pub fn finish_payload(cursor: &mut ShapeCursor<'_>) -> Result<(), KlineShapeError> {
    cursor.skip_whitespace();
    if cursor.is_exhausted() {
        Ok(())
    } else {
        Err(KlineShapeError::TrailingCharacters { pos: cursor.pos })
    }
}

/// Field count of every row in `input`, in payload order.
///
/// # Errors
///
/// Propagates the structural errors of [`scan_klines_shape`].
pub fn row_field_counts(input: &str) -> Result<Vec<usize>, KlineShapeError> {
    scan_klines_shape(input).map(|report| report.field_counts())
}

/// Scans `input` and enforces the canonical kline shape invariants:
/// every row has exactly [`EXPECTED_FIELD_COUNT`] fields and every
/// field kind matches [`expected_kinds`]. An empty payload (`[]`) is
/// valid and yields an empty report.
///
/// # Errors
///
/// Returns the first structural error, or the first
/// [`KlineShapeError::WrongFieldCount`] / [`KlineShapeError::WrongFieldKind`]
/// in row order. Never panics.
pub fn validate_klines_shape(input: &str) -> Result<ShapeReport, KlineShapeError> {
    let report = scan_klines_shape(input)?;
    for row in &report.rows {
        if !row.has_expected_field_count() {
            return Err(KlineShapeError::WrongFieldCount {
                row: row.row_index,
                expected: EXPECTED_FIELD_COUNT,
                actual: row.field_count(),
            });
        }
        if let Some(field) = row.kind_mismatch_indices().first().copied() {
            let expected = expected_field_kind(field).unwrap_or(FieldKind::Null);
            let actual = row.kinds.get(field).copied().unwrap_or(FieldKind::Null);
            return Err(KlineShapeError::WrongFieldKind {
                row: row.row_index,
                field,
                expected,
                actual,
            });
        }
    }
    Ok(report)
}

/// Builds a synthetic, testnet-shaped klines payload for offline tests.
///
/// This is a fixture generator, not market data: prices walk a small
/// deterministic integer pattern around a fixed base, volumes are
/// fixed-pattern decimal strings, and each row spans `step_ms`
/// milliseconds starting at `start_open_ms` (pass `900_000` for the
/// BTCUSDT 15m convention). `row_count` is clamped to
/// [`MAX_SYNTHETIC_ROWS`]; timestamp arithmetic saturates instead of
/// overflowing. The output always satisfies [`validate_klines_shape`].
pub fn make_synthetic_klines_json(row_count: usize, start_open_ms: i64, step_ms: i64) -> String {
    let count = row_count.min(MAX_SYNTHETIC_ROWS);
    let step = step_ms.max(1);
    let mut json = String::from("[");
    for index in 0..count {
        if index > 0 {
            json.push(',');
        }
        let offset = i64::try_from(index).unwrap_or(i64::MAX);
        let open_time = start_open_ms.saturating_add(offset.saturating_mul(step));
        let close_time = open_time.saturating_add(step).saturating_sub(1);
        // Deterministic integer price walk, in whole quote units.
        let wave = i64::try_from(index % 17).unwrap_or(0);
        let open = 67_000_i64.saturating_add(wave.saturating_mul(13));
        let high = open.saturating_add(25);
        let low = open.saturating_sub(20);
        let close = open.saturating_add(5);
        let trades = 100_usize.saturating_add(index % 50);
        json.push_str(&format!(
            "[{open_time},\"{open}.00000000\",\"{high}.00000000\",\
             \"{low}.00000000\",\"{close}.00000000\",\"1.25000000\",\
             {close_time},\"83750.00000000\",{trades},\"0.62500000\",\
             \"41875.00000000\",\"0\"]"
        ));
    }
    json.push(']');
    json
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Canonical field texts of one valid row, for mutation tests.
    fn canonical_fields() -> Vec<&'static str> {
        vec![
            "1700000100000",
            "\"67000.00000000\"",
            "\"67025.00000000\"",
            "\"66980.00000000\"",
            "\"67005.00000000\"",
            "\"1.25000000\"",
            "1700000999999",
            "\"83750.00000000\"",
            "123",
            "\"0.62500000\"",
            "\"41875.00000000\"",
            "\"0\"",
        ]
    }

    fn payload_of_rows(rows: &[Vec<&str>]) -> String {
        let rendered: Vec<String> = rows
            .iter()
            .map(|row| format!("[{}]", row.join(",")))
            .collect();
        format!("[{}]", rendered.join(","))
    }

    #[test]
    fn synthetic_payloads_of_many_sizes_satisfy_every_invariant() {
        for count in [0_usize, 1, 2, 3, 9, 21, 100, 500] {
            let json = make_synthetic_klines_json(count, 1_700_000_100_000, 900_000);
            let report = validate_klines_shape(&json).expect("synthetic payload is valid");
            assert_eq!(report.row_count(), count);
            assert_eq!(report.is_empty(), count == 0);
            assert!(report.has_uniform_field_count());
            assert!(report.all_rows_match_expected_pattern());
            assert_eq!(report.first_bad_row(), None);
            assert_eq!(
                report.total_fields(),
                count.saturating_mul(EXPECTED_FIELD_COUNT)
            );
            assert_eq!(report.field_counts(), vec![EXPECTED_FIELD_COUNT; count]);
            if count == 0 {
                assert_eq!(report.min_field_count(), None);
                assert_eq!(report.max_field_count(), None);
            } else {
                assert_eq!(report.min_field_count(), Some(EXPECTED_FIELD_COUNT));
                assert_eq!(report.max_field_count(), Some(EXPECTED_FIELD_COUNT));
            }
            assert_eq!(
                row_field_counts(&json).expect("counts scan"),
                vec![EXPECTED_FIELD_COUNT; count]
            );
        }
    }

    #[test]
    fn synthetic_rows_carry_the_requested_15m_timestamps() {
        let json = make_synthetic_klines_json(2, 1_700_000_100_000, 900_000);
        assert!(json.contains("1700000100000"));
        // Close time is open + step - 1, next open is open + step.
        assert!(json.contains("1700000999999"));
        assert!(json.contains("1700001000000"));
        assert!(validate_klines_shape(&json).is_ok());
        // Oversized requests clamp instead of allocating without bound.
        let clamped = make_synthetic_klines_json(usize::MAX, 0, 900_000);
        let report = validate_klines_shape(&clamped).expect("clamped payload is valid");
        assert_eq!(report.row_count(), MAX_SYNTHETIC_ROWS);
    }

    #[test]
    fn whitespace_between_tokens_never_changes_the_shape() {
        let compact = make_synthetic_klines_json(5, 1_700_000_100_000, 900_000);
        // Synthetic strings contain no commas or brackets, so padding
        // every structural character only adds token whitespace.
        let spaced = compact
            .replace('[', " [ \n\t")
            .replace(']', "\r\n ] ")
            .replace(',', " , ");
        let compact_report = validate_klines_shape(&compact).expect("compact is valid");
        let spaced_report = validate_klines_shape(&spaced).expect("spaced is valid");
        assert_eq!(compact_report, spaced_report);
    }

    #[test]
    fn every_field_count_but_twelve_is_rejected() {
        let canonical = canonical_fields();
        for count in 0..=16_usize {
            let mut fields: Vec<&str> = canonical.iter().take(count).copied().collect();
            while fields.len() < count {
                fields.push("\"0\"");
            }
            let payload = payload_of_rows(&[fields]);
            let scanned = scan_klines_shape(&payload).expect("any count scans");
            assert_eq!(scanned.field_counts(), vec![count]);
            assert!(scanned.has_uniform_field_count());
            if count == EXPECTED_FIELD_COUNT {
                assert!(validate_klines_shape(&payload).is_ok());
                assert_eq!(scanned.first_bad_row(), None);
            } else {
                assert_eq!(
                    validate_klines_shape(&payload),
                    Err(KlineShapeError::WrongFieldCount {
                        row: 0,
                        expected: EXPECTED_FIELD_COUNT,
                        actual: count,
                    }),
                    "count {count} must be rejected"
                );
                assert_eq!(scanned.first_bad_row(), Some(0));
            }
        }
    }

    #[test]
    fn mutating_any_field_kind_is_rejected_at_that_field() {
        let canonical = canonical_fields();
        for (index, expected) in expected_kinds().iter().enumerate() {
            let mut fields = canonical.clone();
            // Swap each field for a scalar of a different kind: integers
            // become decimal strings, decimal strings become integers.
            fields[index] = match expected {
                FieldKind::Integer => "\"123\"",
                _ => "123",
            };
            let payload = payload_of_rows(&[fields]);
            let scanned = scan_klines_shape(&payload).expect("mutated row still scans");
            assert_eq!(scanned.rows[0].kind_mismatch_indices(), vec![index]);
            match validate_klines_shape(&payload) {
                Err(KlineShapeError::WrongFieldKind {
                    row,
                    field,
                    expected: want,
                    actual,
                }) => {
                    assert_eq!(row, 0);
                    assert_eq!(field, index);
                    assert_eq!(want, *expected);
                    assert_ne!(actual, want);
                }
                other => panic!("field {index} mutation must fail, got {other:?}"),
            }
        }
        // Prices as JSON numbers or non-decimal text are shape violations.
        for bad_price in ["67000.0", "\"soon\"", "null", "true", "\"\""] {
            let mut fields = canonical.clone();
            fields[4] = bad_price;
            let payload = payload_of_rows(&[fields]);
            assert!(
                matches!(
                    validate_klines_shape(&payload),
                    Err(KlineShapeError::WrongFieldKind { field: 4, .. })
                ),
                "close price {bad_price} must be rejected"
            );
        }
    }

    #[test]
    fn first_bad_row_is_reported_in_row_order() {
        let good = canonical_fields();
        let short: Vec<&str> = good.iter().take(11).copied().collect();
        let mut wrong_kind = good.clone();
        wrong_kind[0] = "\"1700000100000\"";
        let payload = payload_of_rows(&[good.clone(), good, wrong_kind, short]);
        let scanned = scan_klines_shape(&payload).expect("mixed payload scans");
        assert_eq!(scanned.field_counts(), vec![12, 12, 12, 11]);
        assert_eq!(scanned.min_field_count(), Some(11));
        assert_eq!(scanned.max_field_count(), Some(12));
        assert!(!scanned.has_uniform_field_count());
        assert_eq!(scanned.first_bad_row(), Some(2));
        assert!(matches!(
            validate_klines_shape(&payload),
            Err(KlineShapeError::WrongFieldKind {
                row: 2,
                field: 0,
                ..
            })
        ));
    }

    #[test]
    fn malformed_payloads_are_errors_never_panics() {
        let malformed = [
            "",
            "   \n\t ",
            "{}",
            "123",
            "\"klines\"",
            "[1,2,3]",
            "[[1,2],3]",
            "[[[1]]]",
            "[[{\"a\":1}]]",
            "[[1,2,]]",
            "[[1,2],]",
            "[[1 2]]",
            "[[01]]",
            "[[1.]]",
            "[[-]]",
            "[[tru]]",
            "[[nul]]",
            "[[\"unterminated]]",
            "[[\"bad\\xescape\"]]",
            "[[\"bad\\u12zz\"]]",
            "[] trailing",
            "[] []",
            "[",
            "[[",
            "[[1,2]",
            "]",
            ",",
        ];
        for input in malformed {
            assert!(scan_klines_shape(input).is_err(), "must reject {input:?}");
            assert!(validate_klines_shape(input).is_err());
            assert!(row_field_counts(input).is_err());
        }
        assert_eq!(scan_klines_shape(""), Err(KlineShapeError::EmptyInput));
        assert_eq!(scan_klines_shape(" [ ] "), Ok(ShapeReport::empty()));
        assert_eq!(ShapeReport::default(), ShapeReport::empty());
    }

    #[test]
    fn every_truncation_of_a_valid_payload_is_safe() {
        let json = make_synthetic_klines_json(3, 1_700_000_100_000, 900_000);
        for end in 0..json.len() {
            let prefix = &json[..end];
            // No proper prefix is a complete payload, and none may panic.
            assert!(
                validate_klines_shape(prefix).is_err(),
                "prefix of {end} bytes must not validate"
            );
        }
        assert!(validate_klines_shape(&json).is_ok());
    }

    #[test]
    fn random_garbage_never_panics_and_valid_means_invariants_hold() {
        let alphabet: &[u8] = b"[]\",0123456789.truefalsn- \n\t{}:eE+\\";
        let mut state: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize
        };
        for _ in 0..2_000 {
            let len = next() % 96;
            let mut input = String::with_capacity(len);
            for _ in 0..len {
                let byte = alphabet[next() % alphabet.len()];
                input.push(char::from(byte));
            }
            if let Ok(report) = validate_klines_shape(&input) {
                // The core property: acceptance implies the invariants.
                assert!(report.has_uniform_field_count());
                assert!(report.all_rows_match_expected_pattern());
                assert_eq!(report.first_bad_row(), None);
                for row in &report.rows {
                    assert_eq!(row.field_count(), EXPECTED_FIELD_COUNT);
                    assert_eq!(row.kinds, expected_kinds().to_vec());
                }
            }
            if let Ok(report) = scan_klines_shape(&input) {
                assert_eq!(
                    report.total_fields(),
                    report.field_counts().iter().sum::<usize>()
                );
                assert_eq!(report.row_count(), report.rows.len());
            }
        }
    }

    #[test]
    fn decimal_string_classification_is_strict() {
        for good in ["0", "12", "12.5", "-0.01634790", "67000.00000000"] {
            assert!(is_decimal_string(good), "{good:?} is a decimal string");
        }
        for bad in [
            "", "-", ".5", "5.", "+5", "1e5", " 5", "5 ", "5.5.5", "abc", "--5", "1,000",
        ] {
            assert!(!is_decimal_string(bad), "{bad:?} is not a decimal string");
        }
        assert_eq!(expected_field_kind(0), Some(FieldKind::Integer));
        assert_eq!(expected_field_kind(11), Some(FieldKind::DecimalString));
        assert_eq!(expected_field_kind(EXPECTED_FIELD_COUNT), None);
        assert_eq!(expected_kinds().len(), EXPECTED_FIELD_COUNT);
    }
}
