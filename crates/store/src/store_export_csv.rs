//! CSV export row formatting for stored trading data.
//!
//! This module is deliberately standalone and uses only the standard
//! library. It formats headers, typed rows, and whole documents following
//! the common RFC 4180 quoting rules: fields containing the delimiter, a
//! quote, a carriage return, or a line feed are quoted, and embedded quotes
//! are doubled. It performs no file or network I/O, so callers decide where
//! the resulting text is written.
//!
//! Two export-safety details are handled here:
//!
//! * Text fields can optionally be guarded against spreadsheet formula
//!   injection (a leading `=`, `+`, `-`, or `@` is prefixed with an
//!   apostrophe). Typed numeric fields are never guarded, so negative
//!   numbers stay numeric.
//! * Monetary amounts can be carried as exact integer minor units
//!   (for example cents) instead of binary floating point.

use std::fmt;

/// Maximum number of fractional digits accepted for decimal fields.
pub const MAX_DECIMAL_PLACES: u8 = 18;

/// Fractional digits used when a plain `f64` is converted into a field.
pub const DEFAULT_DECIMAL_PLACES: u8 = 8;

/// Line terminator written after each CSV record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LineEnding {
    /// Unix-style `\n`.
    #[default]
    Lf,
    /// RFC 4180-style `\r\n`.
    CrLf,
}

impl LineEnding {
    /// Returns the exact terminator text.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }
}

/// How aggressively fields are quoted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum QuoteMode {
    /// Quote only fields that need it (delimiter, quote, CR, LF, or
    /// leading/trailing whitespace that a reader might trim).
    #[default]
    Minimal,
    /// Quote every field, including empty ones.
    Always,
    /// Never quote. Characters that would break the row structure
    /// (delimiter, quote, CR, LF) are replaced with spaces, which is
    /// lossy; prefer [`QuoteMode::Minimal`] unless a consumer demands it.
    /// The one exception is a row consisting of a single empty field,
    /// which is written as `""` so it is not confused with a blank line.
    Never,
}

/// Formatting options for CSV export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CsvConfig {
    /// Field separator, usually `,` (use `\t` for TSV-style output).
    pub delimiter: char,
    /// Quote character, usually `"`.
    pub quote: char,
    /// Record terminator.
    pub line_ending: LineEnding,
    /// Quoting strategy.
    pub quote_mode: QuoteMode,
    /// Prefix text fields that a spreadsheet could read as a formula
    /// with an apostrophe. On by default.
    pub guard_formula_injection: bool,
    /// Terminate the final record with a line ending as well.
    pub trailing_line_ending: bool,
}

impl Default for CsvConfig {
    fn default() -> Self {
        Self {
            delimiter: ',',
            quote: '"',
            line_ending: LineEnding::Lf,
            quote_mode: QuoteMode::Minimal,
            guard_formula_injection: true,
            trailing_line_ending: true,
        }
    }
}

impl CsvConfig {
    /// Creates the default configuration: comma delimiter, double-quote
    /// quoting, minimal quoting, LF line endings, formula guard on.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a copy with a different delimiter.
    #[must_use]
    pub fn with_delimiter(mut self, delimiter: char) -> Self {
        self.delimiter = delimiter;
        self
    }

    /// Returns a copy with a different quote character.
    #[must_use]
    pub fn with_quote(mut self, quote: char) -> Self {
        self.quote = quote;
        self
    }

    /// Returns a copy with a different line ending.
    #[must_use]
    pub fn with_line_ending(mut self, line_ending: LineEnding) -> Self {
        self.line_ending = line_ending;
        self
    }

    /// Returns a copy with a different quote mode.
    #[must_use]
    pub fn with_quote_mode(mut self, quote_mode: QuoteMode) -> Self {
        self.quote_mode = quote_mode;
        self
    }

    /// Returns a copy with the spreadsheet formula guard set as given.
    #[must_use]
    pub fn with_formula_guard(mut self, enabled: bool) -> Self {
        self.guard_formula_injection = enabled;
        self
    }

    /// Checks that the delimiter and quote characters are usable.
    ///
    /// Both must be ASCII, must not be alphanumeric, must not be CR or LF,
    /// and must differ from each other. A tab delimiter is allowed.
    pub fn validate(&self) -> Result<(), CsvError> {
        if !is_usable_separator(self.delimiter) {
            return Err(CsvError::InvalidDelimiter(self.delimiter));
        }
        if !is_usable_separator(self.quote) {
            return Err(CsvError::InvalidQuote(self.quote));
        }
        if self.delimiter == self.quote {
            return Err(CsvError::DelimiterEqualsQuote);
        }
        Ok(())
    }
}

/// Returns `true` for characters that can serve as delimiter or quote.
#[must_use]
pub fn is_usable_separator(ch: char) -> bool {
    ch.is_ascii() && !ch.is_ascii_alphanumeric() && ch != '\r' && ch != '\n'
}

/// Errors that CSV formatting can return instead of panicking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvError {
    /// The delimiter cannot be used (see [`CsvConfig::validate`]).
    InvalidDelimiter(char),
    /// The quote character cannot be used (see [`CsvConfig::validate`]).
    InvalidQuote(char),
    /// Delimiter and quote are the same character.
    DelimiterEqualsQuote,
    /// A decimal field held NaN or an infinity, which CSV cannot express.
    NonFiniteDecimal,
    /// More than [`MAX_DECIMAL_PLACES`] fractional digits were requested.
    DecimalPlacesTooLarge(u8),
    /// A row did not have the document's expected number of columns.
    ColumnCountMismatch {
        /// Columns established by the header or the first row.
        expected: usize,
        /// Columns present in the offending row.
        actual: usize,
    },
    /// A header with zero columns was supplied.
    EmptyHeader,
}

impl fmt::Display for CsvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDelimiter(ch) => write!(f, "invalid CSV delimiter: {ch:?}"),
            Self::InvalidQuote(ch) => write!(f, "invalid CSV quote character: {ch:?}"),
            Self::DelimiterEqualsQuote => write!(f, "CSV delimiter and quote must differ"),
            Self::NonFiniteDecimal => write!(f, "decimal field is not a finite number"),
            Self::DecimalPlacesTooLarge(places) => {
                write!(f, "decimal places {places} exceeds {MAX_DECIMAL_PLACES}")
            }
            Self::ColumnCountMismatch { expected, actual } => {
                write!(f, "expected {expected} columns, found {actual}")
            }
            Self::EmptyHeader => write!(f, "CSV header must have at least one column"),
        }
    }
}

impl std::error::Error for CsvError {}

/// One typed CSV field.
///
/// Text is escaped and (optionally) formula-guarded; numeric and boolean
/// fields render in a fixed machine-readable form and are never guarded.
#[derive(Debug, Clone, PartialEq)]
pub enum CsvField {
    /// Free text, escaped as needed.
    Text(String),
    /// Signed integer, rendered in decimal.
    Integer(i64),
    /// Unsigned integer, rendered in decimal.
    Unsigned(u64),
    /// Floating-point value rendered with a fixed number of decimals.
    Decimal {
        /// The value; must be finite.
        value: f64,
        /// Fractional digits, at most [`MAX_DECIMAL_PLACES`].
        places: u8,
    },
    /// Exact money-style amount in integer minor units: `amount` scaled
    /// by `10^-scale`, so `12345` with scale `2` renders as `123.45`.
    MinorUnits {
        /// Amount in minor units (for example cents).
        amount: i64,
        /// Fractional digits implied by the minor unit, at most
        /// [`MAX_DECIMAL_PLACES`].
        scale: u8,
    },
    /// Boolean, rendered as `true` or `false`.
    Bool(bool),
    /// Absent value, rendered as an empty field.
    Empty,
}

impl CsvField {
    /// Creates a text field from anything string-like.
    #[must_use]
    pub fn text(value: impl Into<String>) -> Self {
        Self::Text(value.into())
    }

    /// Creates a text field, or [`CsvField::Empty`] for `None`.
    #[must_use]
    pub fn optional_text(value: Option<&str>) -> Self {
        match value {
            Some(text) => Self::Text(text.to_owned()),
            None => Self::Empty,
        }
    }

    /// Creates an integer field, or [`CsvField::Empty`] for `None`.
    #[must_use]
    pub fn optional_integer(value: Option<i64>) -> Self {
        match value {
            Some(number) => Self::Integer(number),
            None => Self::Empty,
        }
    }

    /// Creates a decimal field with an explicit number of places.
    #[must_use]
    pub fn decimal(value: f64, places: u8) -> Self {
        Self::Decimal { value, places }
    }

    /// Creates an exact minor-units field (for example cents, scale 2).
    #[must_use]
    pub fn minor_units(amount: i64, scale: u8) -> Self {
        Self::MinorUnits { amount, scale }
    }

    /// Returns `true` for the empty (absent) field.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    /// Renders the field's raw text before CSV escaping.
    ///
    /// Text is returned unchanged; the formula guard and quoting are
    /// applied by [`format_row`], not here.
    pub fn render_raw(&self) -> Result<String, CsvError> {
        match self {
            Self::Text(text) => Ok(text.clone()),
            Self::Integer(number) => Ok(number.to_string()),
            Self::Unsigned(number) => Ok(number.to_string()),
            Self::Decimal { value, places } => format_decimal(*value, *places),
            Self::MinorUnits { amount, scale } => format_minor_units(*amount, *scale),
            Self::Bool(flag) => Ok(if *flag { "true" } else { "false" }.to_owned()),
            Self::Empty => Ok(String::new()),
        }
    }
}

impl From<&str> for CsvField {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for CsvField {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<i64> for CsvField {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}

impl From<u64> for CsvField {
    fn from(value: u64) -> Self {
        Self::Unsigned(value)
    }
}

impl From<bool> for CsvField {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<f64> for CsvField {
    /// Uses [`DEFAULT_DECIMAL_PLACES`] fractional digits.
    fn from(value: f64) -> Self {
        Self::Decimal {
            value,
            places: DEFAULT_DECIMAL_PLACES,
        }
    }
}

/// Formats a finite `f64` with exactly `places` fractional digits.
///
/// A result that rounds to zero never carries a minus sign, so `-0.001`
/// at two places renders as `0.00`, not `-0.00`.
pub fn format_decimal(value: f64, places: u8) -> Result<String, CsvError> {
    if places > MAX_DECIMAL_PLACES {
        return Err(CsvError::DecimalPlacesTooLarge(places));
    }
    if !value.is_finite() {
        return Err(CsvError::NonFiniteDecimal);
    }
    let rendered = format!("{value:.prec$}", prec = usize::from(places));
    Ok(strip_negative_zero(rendered))
}

/// Formats an exact minor-units amount, e.g. `-5` at scale `2` as `-0.05`.
///
/// Uses `i128` internally so `i64::MIN` is handled without overflow.
pub fn format_minor_units(amount: i64, scale: u8) -> Result<String, CsvError> {
    if scale > MAX_DECIMAL_PLACES {
        return Err(CsvError::DecimalPlacesTooLarge(scale));
    }
    if scale == 0 {
        return Ok(amount.to_string());
    }
    let divisor = 10_u128
        .checked_pow(u32::from(scale))
        .ok_or(CsvError::DecimalPlacesTooLarge(scale))?;
    let wide = i128::from(amount);
    let sign = if wide < 0 { "-" } else { "" };
    let magnitude = wide.unsigned_abs();
    let whole = magnitude / divisor;
    let fraction = magnitude % divisor;
    Ok(format!(
        "{sign}{whole}.{fraction:0width$}",
        width = usize::from(scale)
    ))
}

/// Removes the minus sign from a rendered negative zero such as `-0.00`.
#[must_use]
pub fn strip_negative_zero(rendered: String) -> String {
    match rendered.strip_prefix('-') {
        Some(rest) if rest.chars().all(|ch| ch == '0' || ch == '.') => rest.to_owned(),
        _ => rendered,
    }
}

/// Returns `true` when text could be read by a spreadsheet as a formula.
///
/// Leading spaces and tabs are skipped before checking, because some
/// spreadsheet programs ignore them when deciding a cell is a formula.
#[must_use]
pub fn looks_like_formula(text: &str) -> bool {
    let trimmed = text.trim_start_matches([' ', '\t']);
    matches!(trimmed.chars().next(), Some('=' | '+' | '-' | '@'))
}

/// Prefixes formula-looking text with an apostrophe; other text is
/// returned unchanged.
#[must_use]
pub fn guard_formula(text: &str) -> String {
    if looks_like_formula(text) {
        let mut guarded = String::with_capacity(text.len().saturating_add(1));
        guarded.push('\'');
        guarded.push_str(text);
        guarded
    } else {
        text.to_owned()
    }
}

/// Returns `true` when `text` must be quoted under minimal quoting.
#[must_use]
pub fn needs_quoting(text: &str, config: &CsvConfig) -> bool {
    if text.starts_with([' ', '\t']) || text.ends_with([' ', '\t']) {
        return true;
    }
    text.chars()
        .any(|ch| ch == config.delimiter || ch == config.quote || ch == '\r' || ch == '\n')
}

/// Escapes one already-rendered field according to the quote mode.
///
/// This does not validate the configuration and does not apply the
/// formula guard; use [`try_escape_field`] or [`format_row`] for those.
#[must_use]
pub fn escape_field(text: &str, config: &CsvConfig) -> String {
    match config.quote_mode {
        QuoteMode::Always => quote_field(text, config),
        QuoteMode::Minimal => {
            if needs_quoting(text, config) {
                quote_field(text, config)
            } else {
                text.to_owned()
            }
        }
        QuoteMode::Never => text
            .chars()
            .map(|ch| {
                if ch == config.delimiter || ch == config.quote || ch == '\r' || ch == '\n' {
                    ' '
                } else {
                    ch
                }
            })
            .collect(),
    }
}

/// Validates the configuration, then escapes one field.
pub fn try_escape_field(text: &str, config: &CsvConfig) -> Result<String, CsvError> {
    config.validate()?;
    Ok(escape_field(text, config))
}

/// Wraps `text` in the quote character, doubling embedded quotes.
#[must_use]
pub fn quote_field(text: &str, config: &CsvConfig) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(2));
    out.push(config.quote);
    for ch in text.chars() {
        if ch == config.quote {
            out.push(config.quote);
        }
        out.push(ch);
    }
    out.push(config.quote);
    out
}

/// Joins already-escaped fields with the delimiter.
///
/// A single empty field becomes `""` so the record is not a blank line.
/// An empty slice produces an empty string.
#[must_use]
pub fn join_escaped_fields(escaped: &[String], config: &CsvConfig) -> String {
    if escaped.len() == 1 && escaped[0].is_empty() {
        let mut out = String::with_capacity(2);
        out.push(config.quote);
        out.push(config.quote);
        return out;
    }
    let mut out = String::new();
    for (index, field) in escaped.iter().enumerate() {
        if index > 0 {
            out.push(config.delimiter);
        }
        out.push_str(field);
    }
    out
}

/// Formats one row of typed fields, without a trailing line ending.
///
/// Text fields get the formula guard when it is enabled; numeric and
/// boolean fields never do. An empty slice produces an empty string.
pub fn format_row(fields: &[CsvField], config: &CsvConfig) -> Result<String, CsvError> {
    config.validate()?;
    let mut escaped = Vec::with_capacity(fields.len());
    for field in fields {
        let raw = field.render_raw()?;
        let guarded = if config.guard_formula_injection && matches!(field, CsvField::Text(_)) {
            guard_formula(&raw)
        } else {
            raw
        };
        escaped.push(escape_field(&guarded, config));
    }
    Ok(join_escaped_fields(&escaped, config))
}

/// Formats one row of plain text fields, without a trailing line ending.
///
/// Every field is treated as text, so the formula guard applies to all
/// of them when enabled.
pub fn format_text_row(fields: &[&str], config: &CsvConfig) -> Result<String, CsvError> {
    config.validate()?;
    let mut escaped = Vec::with_capacity(fields.len());
    for field in fields {
        let guarded = if config.guard_formula_injection {
            guard_formula(field)
        } else {
            (*field).to_owned()
        };
        escaped.push(escape_field(&guarded, config));
    }
    Ok(join_escaped_fields(&escaped, config))
}

/// Formats a header row; identical rules to [`format_text_row`].
pub fn format_header(names: &[&str], config: &CsvConfig) -> Result<String, CsvError> {
    if names.is_empty() {
        return Err(CsvError::EmptyHeader);
    }
    format_text_row(names, config)
}

/// Estimates the byte length of a formatted row, or `None` on overflow.
///
/// The estimate is an upper bound suitable for pre-sizing a buffer; it
/// assumes every text field is quoted with all quotes doubled.
#[must_use]
pub fn estimate_row_len(fields: &[CsvField]) -> Option<usize> {
    let mut total: usize = 0;
    for field in fields {
        let raw_len = match field {
            CsvField::Text(text) => text.len(),
            // Longest renderings: i64/u64 up to 20 chars, bool 5,
            // decimal/minor-units bounded by digits plus places.
            CsvField::Integer(_) | CsvField::Unsigned(_) => 20,
            CsvField::Decimal { places, .. } | CsvField::MinorUnits { scale: places, .. } => {
                24usize.checked_add(usize::from(*places))?
            }
            CsvField::Bool(_) => 5,
            CsvField::Empty => 0,
        };
        // Guard prefix, surrounding quotes, doubled quotes, delimiter.
        let padded = raw_len.checked_mul(2)?.checked_add(4)?;
        total = total.checked_add(padded)?;
    }
    Some(total)
}

/// A whole CSV document: an optional header plus typed rows.
///
/// All rows must agree on column count with the header (or with the first
/// row when there is no header); mismatches are reported, never padded
/// or truncated silently.
#[derive(Debug, Clone, PartialEq)]
pub struct CsvDocument {
    /// Formatting options used for every record.
    pub config: CsvConfig,
    /// Header column names, if any.
    pub header: Option<Vec<String>>,
    /// Data rows in insertion order.
    pub rows: Vec<Vec<CsvField>>,
}

impl CsvDocument {
    /// Creates an empty document without a header.
    #[must_use]
    pub fn new(config: CsvConfig) -> Self {
        Self {
            config,
            header: None,
            rows: Vec::new(),
        }
    }

    /// Creates an empty document with a header, validating both the
    /// configuration and that the header has at least one column.
    pub fn try_with_header(config: CsvConfig, header: Vec<String>) -> Result<Self, CsvError> {
        config.validate()?;
        if header.is_empty() {
            return Err(CsvError::EmptyHeader);
        }
        Ok(Self {
            config,
            header: Some(header),
            rows: Vec::new(),
        })
    }

    /// Sets or replaces the header, checking it against existing rows.
    pub fn set_header(&mut self, header: Vec<String>) -> Result<(), CsvError> {
        if header.is_empty() {
            return Err(CsvError::EmptyHeader);
        }
        if let Some(first) = self.rows.first() {
            if first.len() != header.len() {
                return Err(CsvError::ColumnCountMismatch {
                    expected: first.len(),
                    actual: header.len(),
                });
            }
        }
        self.header = Some(header);
        Ok(())
    }

    /// Column count established by the header or first row, if any.
    #[must_use]
    pub fn column_count(&self) -> Option<usize> {
        if let Some(header) = &self.header {
            Some(header.len())
        } else {
            self.rows.first().map(Vec::len)
        }
    }

    /// Number of data rows (the header is not counted).
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Returns `true` when there is no header and no data rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.header.is_none() && self.rows.is_empty()
    }

    /// Appends a typed row, checking its width against the document.
    pub fn push_row(&mut self, row: Vec<CsvField>) -> Result<(), CsvError> {
        if let Some(expected) = self.column_count() {
            if row.len() != expected {
                return Err(CsvError::ColumnCountMismatch {
                    expected,
                    actual: row.len(),
                });
            }
        }
        self.rows.push(row);
        Ok(())
    }

    /// Appends a row of plain text fields.
    pub fn push_text_row(&mut self, fields: &[&str]) -> Result<(), CsvError> {
        let row = fields.iter().map(|field| CsvField::text(*field)).collect();
        self.push_row(row)
    }

    /// Renders the whole document.
    ///
    /// Records are separated by the configured line ending; the final
    /// record is terminated too unless `trailing_line_ending` is off.
    /// An empty document renders as an empty string. Row widths are
    /// re-checked here, so even rows inserted through the public fields
    /// cannot produce a ragged document silently.
    pub fn to_csv_string(&self) -> Result<String, CsvError> {
        self.config.validate()?;
        let expected = self.column_count();
        let mut records: Vec<String> = Vec::new();
        if let Some(header) = &self.header {
            if header.is_empty() {
                return Err(CsvError::EmptyHeader);
            }
            let names: Vec<&str> = header.iter().map(String::as_str).collect();
            records.push(format_header(&names, &self.config)?);
        }
        for row in &self.rows {
            if let Some(expected) = expected {
                if row.len() != expected {
                    return Err(CsvError::ColumnCountMismatch {
                        expected,
                        actual: row.len(),
                    });
                }
            }
            records.push(format_row(row, &self.config)?);
        }
        if records.is_empty() {
            return Ok(String::new());
        }
        let ending = self.config.line_ending.as_str();
        let mut out = records.join(ending);
        if self.config.trailing_line_ending {
            out.push_str(ending);
        }
        Ok(out)
    }
}

impl Default for CsvDocument {
    fn default() -> Self {
        Self::new(CsvConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_quoting_escapes_special_fields() {
        let config = CsvConfig::new();
        let row = format_text_row(
            &[
                "BTCUSDT",
                "buy, limit",
                "say \"hi\"",
                "line1\nline2",
                " plain",
            ],
            &config,
        )
        .expect("row formats");
        assert_eq!(
            row,
            "BTCUSDT,\"buy, limit\",\"say \"\"hi\"\"\",\"line1\nline2\",\" plain\""
        );
    }

    #[test]
    fn typed_fields_render_machine_readable_values() {
        let config = CsvConfig::new();
        let row = format_row(
            &[
                CsvField::text("ETHUSDT"),
                CsvField::Integer(-42),
                CsvField::Unsigned(7),
                CsvField::decimal(1234.5, 2),
                CsvField::minor_units(-5, 2),
                CsvField::Bool(true),
                CsvField::Empty,
                CsvField::optional_text(None),
                CsvField::optional_integer(Some(9)),
            ],
            &config,
        )
        .expect("row formats");
        assert_eq!(row, "ETHUSDT,-42,7,1234.50,-0.05,true,,,9");
    }

    #[test]
    fn formula_guard_covers_text_but_not_numbers() {
        let config = CsvConfig::new();
        let row = format_row(
            &[
                CsvField::text("=SUM(A1:A2)"),
                CsvField::text("  @cmd"),
                CsvField::Integer(-5),
                CsvField::decimal(-1.5, 1),
            ],
            &config,
        )
        .expect("row formats");
        assert_eq!(row, "'=SUM(A1:A2),'  @cmd,-5,-1.5");

        let unguarded = config.with_formula_guard(false);
        let row = format_text_row(&["=1+1"], &unguarded).expect("row formats");
        assert_eq!(row, "=1+1");
    }

    #[test]
    fn quote_modes_and_single_empty_field() {
        let always = CsvConfig::new().with_quote_mode(QuoteMode::Always);
        assert_eq!(
            format_text_row(&["a", ""], &always).expect("row formats"),
            "\"a\",\"\""
        );

        let never = CsvConfig::new().with_quote_mode(QuoteMode::Never);
        assert_eq!(
            format_text_row(&["a,b", "c\"d\ne"], &never).expect("row formats"),
            "a b,c d e"
        );

        let config = CsvConfig::new();
        assert_eq!(format_text_row(&[""], &config).expect("row"), "\"\"");
        assert_eq!(format_text_row(&[], &config).expect("row"), "");
        assert_eq!(format_row(&[], &config).expect("row"), "");
    }

    #[test]
    fn decimal_and_minor_units_edge_cases() {
        assert_eq!(format_decimal(-0.001, 2).expect("decimal"), "0.00");
        assert_eq!(format_decimal(2.0, 0).expect("decimal"), "2");
        assert_eq!(format_decimal(f64::NAN, 2), Err(CsvError::NonFiniteDecimal));
        assert_eq!(
            format_decimal(1.0, MAX_DECIMAL_PLACES + 1),
            Err(CsvError::DecimalPlacesTooLarge(MAX_DECIMAL_PLACES + 1))
        );
        assert_eq!(format_minor_units(12345, 2).expect("minor"), "123.45");
        assert_eq!(format_minor_units(7, 0).expect("minor"), "7");
        assert_eq!(
            format_minor_units(i64::MIN, 2).expect("minor"),
            "-92233720368547758.08"
        );
    }

    #[test]
    fn document_renders_header_rows_and_line_endings() {
        let config = CsvConfig::new().with_line_ending(LineEnding::CrLf);
        let mut doc =
            CsvDocument::try_with_header(config, vec!["symbol".to_owned(), "qty".to_owned()])
                .expect("document");
        doc.push_row(vec![CsvField::text("BTCUSDT"), CsvField::decimal(0.5, 4)])
            .expect("row fits");
        doc.push_text_row(&["ETHUSDT", "2"]).expect("row fits");
        assert_eq!(doc.row_count(), 2);
        assert_eq!(doc.column_count(), Some(2));
        assert_eq!(
            doc.to_csv_string().expect("renders"),
            "symbol,qty\r\nBTCUSDT,0.5000\r\nETHUSDT,2\r\n"
        );
    }

    #[test]
    fn document_rejects_ragged_rows_and_bad_config() {
        let mut doc =
            CsvDocument::try_with_header(CsvConfig::new(), vec!["a".to_owned(), "b".to_owned()])
                .expect("document");
        assert_eq!(
            doc.push_text_row(&["only"]),
            Err(CsvError::ColumnCountMismatch {
                expected: 2,
                actual: 1,
            })
        );
        assert_eq!(
            CsvDocument::try_with_header(CsvConfig::new(), Vec::new()),
            Err(CsvError::EmptyHeader)
        );

        let bad = CsvConfig::new().with_delimiter('"');
        assert_eq!(bad.validate(), Err(CsvError::DelimiterEqualsQuote));
        let bad = CsvConfig::new().with_delimiter('x');
        assert_eq!(bad.validate(), Err(CsvError::InvalidDelimiter('x')));
        assert!(CsvConfig::new().with_delimiter('\t').validate().is_ok());
    }

    #[test]
    fn empty_document_and_no_trailing_ending() {
        assert_eq!(CsvDocument::default().to_csv_string().expect("renders"), "");
        let mut config = CsvConfig::new();
        config.trailing_line_ending = false;
        let mut doc = CsvDocument::new(config);
        doc.push_text_row(&["a"]).expect("row fits");
        doc.push_text_row(&["b"]).expect("row fits");
        assert_eq!(doc.to_csv_string().expect("renders"), "a\nb");
        assert!(estimate_row_len(&[CsvField::text("abc")]).is_some());
    }
}
