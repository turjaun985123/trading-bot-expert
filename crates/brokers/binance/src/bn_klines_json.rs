//! Hand-rolled JSON parser for Binance klines payloads.
//!
//! A Binance klines response is a JSON array of arrays. Each inner array
//! mixes JSON numbers (timestamps, trade count) with JSON strings (decimal
//! prices and volumes), for example:
//! `[[1700000000000,"100.0","101.0","99.0","100.5","12.5",1700000899999]]`.
//!
//! This module parses that shape into rows of string fields: string values
//! are decoded (including escapes), while numbers and the literals
//! `true`/`false`/`null` are preserved as their exact source text. Keeping
//! every field as text lets callers decide how to interpret decimals without
//! this parser ever rounding them through a float.
//!
//! The parser is pure logic: no network, no file I/O, no external crates.
//! Malformed, empty, or truncated input yields a [`KlinesJsonError`] with a
//! character position; it never panics.

use std::fmt;

/// Column index of the kline open time (milliseconds since epoch).
pub const COL_OPEN_TIME: usize = 0;
/// Column index of the open price.
pub const COL_OPEN: usize = 1;
/// Column index of the high price.
pub const COL_HIGH: usize = 2;
/// Column index of the low price.
pub const COL_LOW: usize = 3;
/// Column index of the close price.
pub const COL_CLOSE: usize = 4;
/// Column index of the base-asset volume.
pub const COL_VOLUME: usize = 5;
/// Column index of the kline close time (milliseconds since epoch).
pub const COL_CLOSE_TIME: usize = 6;
/// Column index of the quote-asset volume.
pub const COL_QUOTE_VOLUME: usize = 7;
/// Column index of the number of trades.
pub const COL_TRADE_COUNT: usize = 8;
/// Column index of the taker-buy base-asset volume.
pub const COL_TAKER_BUY_VOLUME: usize = 9;
/// Column index of the taker-buy quote-asset volume.
pub const COL_TAKER_BUY_QUOTE_VOLUME: usize = 10;
/// Number of fields in a standard Binance kline row.
pub const STANDARD_FIELD_COUNT: usize = 12;

/// Errors returned by the klines JSON parser.
///
/// Positions are zero-based character offsets into the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KlinesJsonError {
    /// The input was empty or contained only whitespace.
    EmptyInput,
    /// The input ended before a complete value was parsed.
    UnexpectedEnd {
        /// Position at which more input was expected.
        pos: usize,
    },
    /// A character appeared where it cannot start or continue a value.
    UnexpectedChar {
        /// Position of the offending character.
        pos: usize,
        /// The offending character.
        found: char,
    },
    /// A string contained an escape sequence JSON does not define.
    InvalidEscape {
        /// Position of the character after the backslash.
        pos: usize,
        /// The invalid escape character.
        found: char,
    },
    /// A `\u` escape was malformed or formed a lone surrogate.
    InvalidUnicodeEscape {
        /// Position of the `u` in the escape.
        pos: usize,
    },
    /// A number did not follow the JSON number grammar.
    InvalidNumber {
        /// Position where the number started.
        pos: usize,
    },
    /// A string was not closed before the input ended.
    UnterminatedString {
        /// Position of the opening quote.
        pos: usize,
    },
    /// A string contained a raw control character, which JSON forbids.
    ControlCharInString {
        /// Position of the control character.
        pos: usize,
    },
    /// Non-whitespace data followed the closing bracket of the payload.
    TrailingData {
        /// Position of the first trailing character.
        pos: usize,
    },
}

impl fmt::Display for KlinesJsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "klines JSON input is empty"),
            Self::UnexpectedEnd { pos } => {
                write!(f, "unexpected end of klines JSON at position {pos}")
            }
            Self::UnexpectedChar { pos, found } => {
                write!(f, "unexpected character {found:?} at position {pos}")
            }
            Self::InvalidEscape { pos, found } => {
                write!(f, "invalid escape \\{found} at position {pos}")
            }
            Self::InvalidUnicodeEscape { pos } => {
                write!(f, "invalid unicode escape at position {pos}")
            }
            Self::InvalidNumber { pos } => {
                write!(f, "invalid JSON number at position {pos}")
            }
            Self::UnterminatedString { pos } => {
                write!(f, "unterminated string starting at position {pos}")
            }
            Self::ControlCharInString { pos } => {
                write!(f, "control character in string at position {pos}")
            }
            Self::TrailingData { pos } => {
                write!(f, "trailing data after klines array at position {pos}")
            }
        }
    }
}

impl std::error::Error for KlinesJsonError {}

/// One kline row: every field preserved as a string.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KlineStringRow {
    /// The row's fields in payload order.
    pub fields: Vec<String>,
}

impl KlineStringRow {
    /// Creates a row from already-parsed fields.
    pub fn from_fields(fields: Vec<String>) -> Self {
        Self { fields }
    }

    /// Number of fields in this row.
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    /// Whether this row has no fields.
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Returns the field at `index`, or `None` when out of range.
    pub fn field(&self, index: usize) -> Option<&str> {
        self.fields.get(index).map(String::as_str)
    }

    /// Open-time field text, if present.
    pub fn open_time(&self) -> Option<&str> {
        self.field(COL_OPEN_TIME)
    }

    /// Open-price field text, if present.
    pub fn open(&self) -> Option<&str> {
        self.field(COL_OPEN)
    }

    /// High-price field text, if present.
    pub fn high(&self) -> Option<&str> {
        self.field(COL_HIGH)
    }

    /// Low-price field text, if present.
    pub fn low(&self) -> Option<&str> {
        self.field(COL_LOW)
    }

    /// Close-price field text, if present.
    pub fn close(&self) -> Option<&str> {
        self.field(COL_CLOSE)
    }

    /// Base-asset volume field text, if present.
    pub fn volume(&self) -> Option<&str> {
        self.field(COL_VOLUME)
    }

    /// Close-time field text, if present.
    pub fn close_time(&self) -> Option<&str> {
        self.field(COL_CLOSE_TIME)
    }

    /// Whether this row has the standard Binance field count.
    pub fn has_standard_width(&self) -> bool {
        self.fields.len() == STANDARD_FIELD_COUNT
    }
}

/// A fully parsed klines payload: zero or more string rows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedKlines {
    /// The parsed rows in payload order.
    pub rows: Vec<KlineStringRow>,
}

impl ParsedKlines {
    /// Creates a payload from already-parsed rows.
    pub fn from_rows(rows: Vec<KlineStringRow>) -> Self {
        Self { rows }
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Returns the row at `index`, or `None` when out of range.
    pub fn row(&self, index: usize) -> Option<&KlineStringRow> {
        self.rows.get(index)
    }

    /// Total number of fields across all rows, saturating on overflow.
    pub fn total_fields(&self) -> usize {
        self.rows
            .iter()
            .fold(0usize, |acc, row| acc.saturating_add(row.len()))
    }

    /// Whether every row has the same number of fields.
    ///
    /// An empty payload is trivially rectangular.
    pub fn is_rectangular(&self) -> bool {
        match self.rows.first() {
            None => true,
            Some(first) => self.rows.iter().all(|row| row.len() == first.len()),
        }
    }

    /// Whether every row has the standard Binance field count.
    pub fn all_standard_width(&self) -> bool {
        self.rows.iter().all(KlineStringRow::has_standard_width)
    }

    /// Converts into plain nested vectors of field strings.
    pub fn into_field_rows(self) -> Vec<Vec<String>> {
        self.rows.into_iter().map(|row| row.fields).collect()
    }
}

/// Character cursor driving the parse. Exposed so callers can inspect or
/// resume a parse, though [`parse_klines_json`] covers normal use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KlinesJsonParser {
    /// Input characters; positions in errors index into this vector.
    pub chars: Vec<char>,
    /// Current read position.
    pub pos: usize,
}

impl KlinesJsonParser {
    /// Creates a parser over `input`, positioned at the start.
    pub fn from_input(input: &str) -> Self {
        Self {
            chars: input.chars().collect(),
            pos: 0,
        }
    }

    /// The character at the cursor, or `None` at end of input.
    pub fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    /// Advances the cursor by one character, saturating at the end.
    pub fn advance(&mut self) {
        self.pos = self.pos.saturating_add(1).min(self.chars.len());
    }

    /// Skips JSON whitespace (space, tab, line feed, carriage return).
    pub fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\n' | '\r')) {
            self.advance();
        }
    }

    /// Consumes `expected` (after skipping whitespace) or returns an error.
    pub fn expect(&mut self, expected: char) -> Result<(), KlinesJsonError> {
        self.skip_whitespace();
        match self.peek() {
            None => Err(KlinesJsonError::UnexpectedEnd { pos: self.pos }),
            Some(found) if found == expected => {
                self.advance();
                Ok(())
            }
            Some(found) => Err(KlinesJsonError::UnexpectedChar {
                pos: self.pos,
                found,
            }),
        }
    }

    /// Parses the whole payload: an array of row arrays of scalar fields.
    pub fn parse_payload(&mut self) -> Result<ParsedKlines, KlinesJsonError> {
        self.skip_whitespace();
        if self.peek().is_none() {
            return Err(KlinesJsonError::EmptyInput);
        }
        self.expect('[')?;
        let mut rows = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.advance();
        } else {
            loop {
                rows.push(self.parse_row()?);
                self.skip_whitespace();
                match self.peek() {
                    Some(',') => self.advance(),
                    Some(']') => {
                        self.advance();
                        break;
                    }
                    None => return Err(KlinesJsonError::UnexpectedEnd { pos: self.pos }),
                    Some(found) => {
                        return Err(KlinesJsonError::UnexpectedChar {
                            pos: self.pos,
                            found,
                        });
                    }
                }
            }
        }
        self.skip_whitespace();
        if self.peek().is_some() {
            return Err(KlinesJsonError::TrailingData { pos: self.pos });
        }
        Ok(ParsedKlines::from_rows(rows))
    }

    /// Parses one inner row array of scalar fields.
    pub fn parse_row(&mut self) -> Result<KlineStringRow, KlinesJsonError> {
        self.expect('[')?;
        let mut fields = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.advance();
            return Ok(KlineStringRow::from_fields(fields));
        }
        loop {
            fields.push(self.parse_field()?);
            self.skip_whitespace();
            match self.peek() {
                Some(',') => self.advance(),
                Some(']') => {
                    self.advance();
                    break;
                }
                None => return Err(KlinesJsonError::UnexpectedEnd { pos: self.pos }),
                Some(found) => {
                    return Err(KlinesJsonError::UnexpectedChar {
                        pos: self.pos,
                        found,
                    });
                }
            }
        }
        Ok(KlineStringRow::from_fields(fields))
    }

    /// Parses one scalar field: string, number, `true`, `false`, or `null`.
    ///
    /// Nested arrays and objects are rejected; klines fields are scalars.
    pub fn parse_field(&mut self) -> Result<String, KlinesJsonError> {
        self.skip_whitespace();
        match self.peek() {
            None => Err(KlinesJsonError::UnexpectedEnd { pos: self.pos }),
            Some('"') => self.parse_string(),
            Some('-' | '0'..='9') => self.parse_number(),
            Some('t') => self.parse_literal("true"),
            Some('f') => self.parse_literal("false"),
            Some('n') => self.parse_literal("null"),
            Some(found) => Err(KlinesJsonError::UnexpectedChar {
                pos: self.pos,
                found,
            }),
        }
    }

    /// Parses a JSON string, decoding all escapes including `\uXXXX`
    /// surrogate pairs.
    pub fn parse_string(&mut self) -> Result<String, KlinesJsonError> {
        let start = self.pos;
        self.expect('"')?;
        let mut out = String::new();
        loop {
            let Some(ch) = self.peek() else {
                return Err(KlinesJsonError::UnterminatedString { pos: start });
            };
            match ch {
                '"' => {
                    self.advance();
                    return Ok(out);
                }
                '\\' => {
                    self.advance();
                    out.push(self.parse_escape(start)?);
                }
                c if (c as u32) < 0x20 => {
                    return Err(KlinesJsonError::ControlCharInString { pos: self.pos });
                }
                c => {
                    out.push(c);
                    self.advance();
                }
            }
        }
    }

    /// Parses the character after a backslash inside a string.
    pub fn parse_escape(&mut self, string_start: usize) -> Result<char, KlinesJsonError> {
        let Some(ch) = self.peek() else {
            return Err(KlinesJsonError::UnterminatedString { pos: string_start });
        };
        let decoded = match ch {
            '"' => '"',
            '\\' => '\\',
            '/' => '/',
            'b' => '\u{0008}',
            'f' => '\u{000C}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' => return self.parse_unicode_escape(),
            found => {
                return Err(KlinesJsonError::InvalidEscape {
                    pos: self.pos,
                    found,
                });
            }
        };
        self.advance();
        Ok(decoded)
    }

    /// Parses a `\uXXXX` escape (cursor on the `u`), joining surrogate pairs.
    pub fn parse_unicode_escape(&mut self) -> Result<char, KlinesJsonError> {
        let u_pos = self.pos;
        self.advance();
        let first = self.parse_hex4(u_pos)?;
        if (0xD800..0xDC00).contains(&first) {
            // High surrogate: a "\uXXXX" low surrogate must follow.
            if self.peek() == Some('\\') && self.chars.get(self.pos.saturating_add(1)) == Some(&'u')
            {
                self.advance();
                self.advance();
                let second = self.parse_hex4(u_pos)?;
                if (0xDC00..0xE000).contains(&second) {
                    let combined = 0x1_0000 + ((first - 0xD800) << 10) + (second - 0xDC00);
                    return char::from_u32(combined)
                        .ok_or(KlinesJsonError::InvalidUnicodeEscape { pos: u_pos });
                }
            }
            return Err(KlinesJsonError::InvalidUnicodeEscape { pos: u_pos });
        }
        if (0xDC00..0xE000).contains(&first) {
            return Err(KlinesJsonError::InvalidUnicodeEscape { pos: u_pos });
        }
        char::from_u32(first).ok_or(KlinesJsonError::InvalidUnicodeEscape { pos: u_pos })
    }

    /// Reads exactly four hexadecimal digits as a code unit.
    pub fn parse_hex4(&mut self, u_pos: usize) -> Result<u32, KlinesJsonError> {
        let mut value: u32 = 0;
        for _ in 0..4 {
            let digit = self
                .peek()
                .and_then(|ch| ch.to_digit(16))
                .ok_or(KlinesJsonError::InvalidUnicodeEscape { pos: u_pos })?;
            value = value.saturating_mul(16).saturating_add(digit);
            self.advance();
        }
        Ok(value)
    }

    /// Parses a JSON number and returns its exact source text.
    pub fn parse_number(&mut self) -> Result<String, KlinesJsonError> {
        let start = self.pos;
        let invalid = KlinesJsonError::InvalidNumber { pos: start };
        if self.peek() == Some('-') {
            self.advance();
        }
        match self.peek() {
            Some('0') => self.advance(),
            Some('1'..='9') => {
                while matches!(self.peek(), Some('0'..='9')) {
                    self.advance();
                }
            }
            _ => return Err(invalid),
        }
        if self.peek() == Some('.') {
            self.advance();
            if !matches!(self.peek(), Some('0'..='9')) {
                return Err(invalid);
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.advance();
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.advance();
            if matches!(self.peek(), Some('+' | '-')) {
                self.advance();
            }
            if !matches!(self.peek(), Some('0'..='9')) {
                return Err(invalid);
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.advance();
            }
        }
        // A digit or '.' directly after a complete number (e.g. "01", "1.2.3")
        // means the token itself was malformed, not two adjacent values.
        if matches!(self.peek(), Some('0'..='9' | '.')) {
            return Err(invalid);
        }
        Ok(self.chars[start..self.pos].iter().collect())
    }

    /// Parses an exact literal (`true`, `false`, or `null`) as its text.
    pub fn parse_literal(&mut self, literal: &str) -> Result<String, KlinesJsonError> {
        for expected in literal.chars() {
            match self.peek() {
                Some(found) if found == expected => self.advance(),
                None => return Err(KlinesJsonError::UnexpectedEnd { pos: self.pos }),
                Some(found) => {
                    return Err(KlinesJsonError::UnexpectedChar {
                        pos: self.pos,
                        found,
                    });
                }
            }
        }
        Ok(literal.to_string())
    }
}

/// Parses a Binance klines payload into rows of string fields.
pub fn parse_klines_json(input: &str) -> Result<ParsedKlines, KlinesJsonError> {
    KlinesJsonParser::from_input(input).parse_payload()
}

/// Parses a Binance klines payload into plain nested field vectors.
pub fn parse_klines_rows(input: &str) -> Result<Vec<Vec<String>>, KlinesJsonError> {
    parse_klines_json(input).map(ParsedKlines::into_field_rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_two_rows() {
        let input = concat!(
            "[[1700000000000,\"67000.10\",\"67100.00\",\"66900.00\",\"67050.50\",",
            "\"12.500\",1700000899999,\"838131.25\",321,\"6.250\",\"419065.62\",\"0\"],",
            "[1700000900000,\"67050.50\",\"67200.00\",\"67000.00\",\"67180.00\",",
            "\"9.000\",1700001799999,\"604620.00\",210,\"4.500\",\"302310.00\",\"0\"]]"
        );
        let parsed = parse_klines_json(input).expect("valid payload");
        assert_eq!(parsed.len(), 2);
        assert!(parsed.all_standard_width());
        assert!(parsed.is_rectangular());
        assert_eq!(parsed.total_fields(), 24);
        let first = parsed.row(0).expect("first row");
        assert_eq!(first.open_time(), Some("1700000000000"));
        assert_eq!(first.open(), Some("67000.10"));
        assert_eq!(first.close(), Some("67050.50"));
        assert_eq!(first.volume(), Some("12.500"));
        assert_eq!(first.field(COL_TRADE_COUNT), Some("321"));
        assert_eq!(parsed.row(2), None);
    }

    #[test]
    fn tolerates_whitespace_everywhere() {
        let input = " \r\n\t[ [ 1 , \"2.5\" ] ,\n[ 3 , \"4.5\" ] ]  \n";
        let rows = parse_klines_rows(input).expect("whitespace payload");
        assert_eq!(
            rows,
            vec![
                vec!["1".to_string(), "2.5".to_string()],
                vec!["3".to_string(), "4.5".to_string()],
            ]
        );
    }

    #[test]
    fn decodes_string_escapes_and_unicode() {
        let input = r#"[["a\"b\\c\/d\ne\tf\u0041\uD83D\uDE00"]]"#;
        let parsed = parse_klines_json(input).expect("escapes");
        let field = parsed.row(0).and_then(|row| row.field(0));
        assert_eq!(field, Some("a\"b\\c/d\ne\tfA\u{1F600}"));
    }

    #[test]
    fn preserves_number_text_and_literals() {
        let input = "[[-0,1e3,-2.50E-2,true,false,null]]";
        let rows = parse_klines_rows(input).expect("numbers and literals");
        assert_eq!(
            rows[0],
            vec!["-0", "1e3", "-2.50E-2", "true", "false", "null"]
        );
    }

    #[test]
    fn empty_array_and_empty_row_are_ok() {
        let parsed = parse_klines_json("[]").expect("empty payload");
        assert!(parsed.is_empty());
        assert!(parsed.is_rectangular());
        let parsed = parse_klines_json("[[]]").expect("empty row");
        assert_eq!(parsed.len(), 1);
        assert!(parsed.row(0).is_some_and(KlineStringRow::is_empty));
    }

    #[test]
    fn rejects_empty_and_trailing_input() {
        assert_eq!(parse_klines_json(""), Err(KlinesJsonError::EmptyInput));
        assert_eq!(parse_klines_json("  \n "), Err(KlinesJsonError::EmptyInput));
        assert!(matches!(
            parse_klines_json("[] []"),
            Err(KlinesJsonError::TrailingData { .. })
        ));
        assert!(matches!(
            parse_klines_json("{}"),
            Err(KlinesJsonError::UnexpectedChar { found: '{', .. })
        ));
    }

    #[test]
    fn rejects_malformed_rows_without_panicking() {
        for input in [
            "[",
            "[[1,2]",
            "[[1,2],]",
            "[[1 2]]",
            "[[\"unterminated]]",
            "[[01]]",
            "[[1.]]",
            "[[1e]]",
            "[[-]]",
            "[[tru]]",
            "[[[1]]]",
            "[[{\"a\":1}]]",
        ] {
            assert!(parse_klines_json(input).is_err(), "input: {input}");
        }
    }

    #[test]
    fn rejects_bad_escapes_and_control_chars() {
        assert!(matches!(
            parse_klines_json(r#"[["\x"]]"#),
            Err(KlinesJsonError::InvalidEscape { found: 'x', .. })
        ));
        assert!(matches!(
            parse_klines_json(r#"[["\u12G4"]]"#),
            Err(KlinesJsonError::InvalidUnicodeEscape { .. })
        ));
        assert!(matches!(
            parse_klines_json(r#"[["\uD83D"]]"#),
            Err(KlinesJsonError::InvalidUnicodeEscape { .. })
        ));
        assert!(matches!(
            parse_klines_json("[[\"a\u{0001}b\"]]"),
            Err(KlinesJsonError::ControlCharInString { .. })
        ));
    }

    #[test]
    fn error_display_mentions_position() {
        let err = parse_klines_json("[[01]]").expect_err("leading zero");
        let text = err.to_string();
        assert!(text.contains("position"), "display: {text}");
    }
}
