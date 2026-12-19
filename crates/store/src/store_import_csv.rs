//! CSV row parsing for importing tabular data into the store.
//!
//! This module is a small, dependency-free CSV reader and writer. It handles
//! the parts of RFC 4180 that matter for data import: quoted fields,
//! delimiters and line breaks inside quotes, doubled quotes as an escaped
//! quote, CRLF and LF line endings, optional header rows, and typed access
//! to individual cells. Empty and short inputs are handled without
//! panicking; malformed input is reported as a [`CsvError`].
//!
//! The parser is market-agnostic: it knows nothing about symbols, prices,
//! or any exchange. Callers map columns to domain fields themselves.

use std::fmt;

/// Errors that can occur while parsing or reading CSV data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CsvError {
    /// The configuration is unusable, e.g. delimiter equals the quote char.
    InvalidConfig {
        /// Human-readable explanation of the problem.
        reason: &'static str,
    },
    /// A quoted field was never closed before the input ended.
    UnterminatedQuote {
        /// One-based line number where the input ended.
        line: usize,
    },
    /// A row has a different number of fields than the first row.
    RaggedRow {
        /// Zero-based index of the offending row.
        row: usize,
        /// Field count established by the first row.
        expected: usize,
        /// Field count found on the offending row.
        actual: usize,
    },
    /// A single-line parse produced more than one row.
    MultipleRows {
        /// Number of rows found.
        count: usize,
    },
    /// A requested column index is outside the row.
    ColumnOutOfRange {
        /// Requested zero-based column index.
        index: usize,
        /// Number of fields in the row.
        len: usize,
    },
    /// A requested column name is not present in the header.
    ColumnNotFound {
        /// The column name that was looked up.
        name: String,
    },
    /// A cell could not be parsed as the requested type.
    InvalidValue {
        /// Zero-based column index of the cell.
        column: usize,
        /// The raw cell text that failed to parse.
        value: String,
        /// Name of the type that was expected, e.g. `"i64"`.
        expected: &'static str,
    },
}

impl fmt::Display for CsvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig { reason } => write!(f, "invalid CSV config: {reason}"),
            Self::UnterminatedQuote { line } => {
                write!(f, "unterminated quoted field at line {line}")
            }
            Self::RaggedRow {
                row,
                expected,
                actual,
            } => write!(f, "row {row} has {actual} fields, expected {expected}"),
            Self::MultipleRows { count } => {
                write!(f, "expected a single CSV row, found {count}")
            }
            Self::ColumnOutOfRange { index, len } => {
                write!(f, "column {index} out of range for row of {len} fields")
            }
            Self::ColumnNotFound { name } => write!(f, "column not found: {name}"),
            Self::InvalidValue {
                column,
                value,
                expected,
            } => write!(
                f,
                "column {column}: value {value:?} is not a valid {expected}"
            ),
        }
    }
}

impl std::error::Error for CsvError {}

/// Configuration for parsing and formatting CSV data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvConfig {
    /// Field separator, typically `','`.
    pub delimiter: char,
    /// Quote character wrapping fields that contain special characters.
    pub quote: char,
    /// Trim surrounding whitespace from unquoted fields when parsing.
    pub trim_fields: bool,
    /// Treat the first row as a header row in [`CsvDocument`].
    pub has_header: bool,
    /// Allow rows whose field count differs from the first row.
    pub allow_ragged: bool,
    /// Skip completely blank lines instead of yielding one-field rows.
    pub skip_blank_lines: bool,
}

impl Default for CsvConfig {
    fn default() -> Self {
        Self {
            delimiter: ',',
            quote: '"',
            trim_fields: false,
            has_header: false,
            allow_ragged: false,
            skip_blank_lines: true,
        }
    }
}

impl CsvConfig {
    /// Create a configuration with the given delimiter and defaults.
    pub fn new(delimiter: char) -> Self {
        Self {
            delimiter,
            ..Self::default()
        }
    }

    /// Tab-separated values configuration.
    pub fn tsv() -> Self {
        Self::new('\t')
    }

    /// Semicolon-separated configuration, common in European locales.
    pub fn semicolon() -> Self {
        Self::new(';')
    }

    /// Return a copy with `trim_fields` set to `value`.
    pub fn with_trim_fields(mut self, value: bool) -> Self {
        self.trim_fields = value;
        self
    }

    /// Return a copy with `has_header` set to `value`.
    pub fn with_has_header(mut self, value: bool) -> Self {
        self.has_header = value;
        self
    }

    /// Return a copy with `allow_ragged` set to `value`.
    pub fn with_allow_ragged(mut self, value: bool) -> Self {
        self.allow_ragged = value;
        self
    }

    /// Check that the delimiter and quote characters are usable.
    pub fn validate(&self) -> Result<(), CsvError> {
        if self.delimiter == self.quote {
            return Err(CsvError::InvalidConfig {
                reason: "delimiter and quote must differ",
            });
        }
        if self.delimiter == '\n' || self.delimiter == '\r' {
            return Err(CsvError::InvalidConfig {
                reason: "delimiter must not be a line break",
            });
        }
        if self.quote == '\n' || self.quote == '\r' {
            return Err(CsvError::InvalidConfig {
                reason: "quote must not be a line break",
            });
        }
        Ok(())
    }
}

/// One parsed CSV row: an ordered list of field strings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CsvRow {
    /// The fields of this row, in column order.
    pub fields: Vec<String>,
}

impl CsvRow {
    /// Create a row from owned field strings.
    pub fn new(fields: Vec<String>) -> Self {
        Self { fields }
    }

    /// Create a row by copying string slices.
    pub fn from_strs(fields: &[&str]) -> Self {
        Self {
            fields: fields.iter().map(|field| (*field).to_string()).collect(),
        }
    }

    /// Number of fields in the row.
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    /// Whether the row has no fields at all.
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Borrow the field at `index`, if present.
    pub fn get(&self, index: usize) -> Option<&str> {
        self.fields.get(index).map(String::as_str)
    }

    /// Borrow the field at `index` with surrounding whitespace removed.
    pub fn get_trimmed(&self, index: usize) -> Option<&str> {
        self.get(index).map(str::trim)
    }

    /// Borrow the field at `index`, or report it as out of range.
    pub fn require(&self, index: usize) -> Result<&str, CsvError> {
        self.get(index).ok_or(CsvError::ColumnOutOfRange {
            index,
            len: self.fields.len(),
        })
    }

    /// Borrow all fields as a slice.
    pub fn fields(&self) -> &[String] {
        &self.fields
    }

    /// Consume the row and return its fields.
    pub fn into_fields(self) -> Vec<String> {
        self.fields
    }

    /// Iterate over the fields in column order.
    pub fn iter(&self) -> std::slice::Iter<'_, String> {
        self.fields.iter()
    }

    /// Parse the field at `index` as an `i64`, ignoring surrounding spaces.
    pub fn parse_i64_at(&self, index: usize) -> Result<i64, CsvError> {
        let raw = self.require(index)?;
        raw.trim()
            .parse::<i64>()
            .map_err(|_| CsvError::InvalidValue {
                column: index,
                value: raw.to_string(),
                expected: "i64",
            })
    }

    /// Parse the field at `index` as a `u64`, ignoring surrounding spaces.
    pub fn parse_u64_at(&self, index: usize) -> Result<u64, CsvError> {
        let raw = self.require(index)?;
        raw.trim()
            .parse::<u64>()
            .map_err(|_| CsvError::InvalidValue {
                column: index,
                value: raw.to_string(),
                expected: "u64",
            })
    }

    /// Parse the field at `index` as a finite `f64`.
    ///
    /// Non-finite spellings such as `NaN` and `inf` are rejected so that
    /// imported numeric data cannot silently poison later calculations.
    pub fn parse_f64_at(&self, index: usize) -> Result<f64, CsvError> {
        let raw = self.require(index)?;
        let parsed = raw
            .trim()
            .parse::<f64>()
            .map_err(|_| CsvError::InvalidValue {
                column: index,
                value: raw.to_string(),
                expected: "f64",
            })?;
        if parsed.is_finite() {
            Ok(parsed)
        } else {
            Err(CsvError::InvalidValue {
                column: index,
                value: raw.to_string(),
                expected: "finite f64",
            })
        }
    }

    /// Parse the field at `index` as a boolean.
    ///
    /// Accepts `true`/`false`, `1`/`0`, and `yes`/`no`, case-insensitively.
    pub fn parse_bool_at(&self, index: usize) -> Result<bool, CsvError> {
        let raw = self.require(index)?;
        match raw.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Ok(true),
            "false" | "0" | "no" => Ok(false),
            _ => Err(CsvError::InvalidValue {
                column: index,
                value: raw.to_string(),
                expected: "bool",
            }),
        }
    }
}

impl<'a> IntoIterator for &'a CsvRow {
    type Item = &'a String;
    type IntoIter = std::slice::Iter<'a, String>;

    fn into_iter(self) -> Self::IntoIter {
        self.fields.iter()
    }
}

/// A parsed CSV document with an optional header row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CsvDocument {
    /// The header row, present when the config asked for one and the
    /// input contained at least one row.
    pub header: Option<CsvRow>,
    /// The data rows, excluding the header.
    pub rows: Vec<CsvRow>,
}

impl CsvDocument {
    /// Parse `text` into a document using `config`.
    pub fn parse(text: &str, config: &CsvConfig) -> Result<Self, CsvError> {
        let mut rows = parse_csv_with_config(text, config)?;
        let header = if config.has_header && !rows.is_empty() {
            Some(rows.remove(0))
        } else {
            None
        };
        Ok(Self { header, rows })
    }

    /// Number of data rows, excluding any header.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Number of columns, taken from the header or the first data row.
    pub fn column_count(&self) -> usize {
        if let Some(header) = &self.header {
            header.len()
        } else if let Some(first) = self.rows.first() {
            first.len()
        } else {
            0
        }
    }

    /// Total number of data cells across all rows, saturating on overflow.
    pub fn total_cells(&self) -> usize {
        self.rows
            .iter()
            .fold(0usize, |acc, row| acc.saturating_add(row.len()))
    }

    /// Find the index of a header column by exact name.
    pub fn column_index(&self, name: &str) -> Option<usize> {
        let header = self.header.as_ref()?;
        header.iter().position(|field| field.trim() == name)
    }

    /// Find the index of a header column, ignoring ASCII case.
    pub fn column_index_ignore_case(&self, name: &str) -> Option<usize> {
        let header = self.header.as_ref()?;
        header
            .iter()
            .position(|field| field.trim().eq_ignore_ascii_case(name))
    }

    /// Borrow the cell at `row_index` under the named header column.
    pub fn cell(&self, row_index: usize, column: &str) -> Result<&str, CsvError> {
        let index = self
            .column_index(column)
            .ok_or_else(|| CsvError::ColumnNotFound {
                name: column.to_string(),
            })?;
        let row = self.rows.get(row_index).ok_or(CsvError::ColumnOutOfRange {
            index: row_index,
            len: self.rows.len(),
        })?;
        row.require(index)
    }
}

/// Whether `line` is empty or contains only whitespace.
pub fn is_blank_line(line: &str) -> bool {
    line.trim().is_empty()
}

/// Parse CSV text with the default comma configuration.
///
/// Empty input yields zero rows rather than an error.
pub fn parse_csv(text: &str) -> Result<Vec<CsvRow>, CsvError> {
    parse_csv_with_config(text, &CsvConfig::default())
}

/// Parse CSV text using `config`.
///
/// Quoted fields may contain the delimiter, line breaks, and doubled
/// quote characters. A trailing line break does not create an extra row.
/// Unless `allow_ragged` is set, every row must have the same field count
/// as the first row.
pub fn parse_csv_with_config(text: &str, config: &CsvConfig) -> Result<Vec<CsvRow>, CsvError> {
    config.validate()?;

    let mut rows: Vec<CsvRow> = Vec::new();
    // Fields of the row being built, each tagged with whether it was quoted
    // so trimming only applies to unquoted fields.
    let mut row: Vec<(String, bool)> = Vec::new();
    let mut field = String::new();
    let mut field_quoted = false;
    let mut in_quotes = false;
    let mut row_started = false;
    let mut line: usize = 1;
    let mut chars = text.chars().peekable();

    macro_rules! finish_row {
        () => {{
            if row_started || !row.is_empty() || !field.is_empty() || field_quoted {
                row.push((std::mem::take(&mut field), field_quoted));
                let fields = std::mem::take(&mut row)
                    .into_iter()
                    .map(|(value, quoted)| {
                        if config.trim_fields && !quoted {
                            value.trim().to_string()
                        } else {
                            value
                        }
                    })
                    .collect();
                rows.push(CsvRow::new(fields));
            } else if !config.skip_blank_lines {
                rows.push(CsvRow::from_strs(&[""]));
            }
            field_quoted = false;
            row_started = false;
        }};
    }

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == config.quote {
                if chars.peek() == Some(&config.quote) {
                    chars.next();
                    field.push(config.quote);
                } else {
                    in_quotes = false;
                }
            } else {
                if ch == '\n' {
                    line = line.saturating_add(1);
                }
                field.push(ch);
            }
            continue;
        }

        if ch == config.quote
            && !field_quoted
            && (field.is_empty() || (config.trim_fields && field.trim().is_empty()))
        {
            field.clear();
            in_quotes = true;
            field_quoted = true;
            row_started = true;
        } else if ch == config.delimiter {
            row.push((std::mem::take(&mut field), field_quoted));
            field_quoted = false;
            row_started = true;
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            finish_row!();
            line = line.saturating_add(1);
        } else if ch == '\n' {
            finish_row!();
            line = line.saturating_add(1);
        } else if config.trim_fields && field_quoted && ch.is_whitespace() {
            // Padding after a closing quote is trimmed away.
            row_started = true;
        } else {
            field.push(ch);
            row_started = true;
        }
    }

    if in_quotes {
        return Err(CsvError::UnterminatedQuote { line });
    }
    // Flush a final row that has no trailing line break.
    finish_row!();
    let _ = (field_quoted, row_started);

    if !config.allow_ragged {
        if let Some(first) = rows.first() {
            let expected = first.len();
            for (index, candidate) in rows.iter().enumerate().skip(1) {
                if candidate.len() != expected {
                    return Err(CsvError::RaggedRow {
                        row: index,
                        expected,
                        actual: candidate.len(),
                    });
                }
            }
        }
    }

    Ok(rows)
}

/// Parse a single CSV line into one row.
///
/// A blank line yields a row with zero fields. Input containing more
/// than one row is an error; use [`parse_csv`] for multi-row text.
pub fn parse_csv_line(line: &str) -> Result<CsvRow, CsvError> {
    parse_csv_line_with_config(line, &CsvConfig::default())
}

/// Parse a single CSV line into one row using `config`.
pub fn parse_csv_line_with_config(line: &str, config: &CsvConfig) -> Result<CsvRow, CsvError> {
    let mut rows = parse_csv_with_config(line, config)?;
    match rows.len() {
        0 => Ok(CsvRow::default()),
        1 => Ok(rows.remove(0)),
        count => Err(CsvError::MultipleRows { count }),
    }
}

/// Escape one field for CSV output, quoting it only when necessary.
pub fn escape_csv_field(field: &str, config: &CsvConfig) -> String {
    let needs_quotes = field.contains(config.delimiter)
        || field.contains(config.quote)
        || field.contains('\n')
        || field.contains('\r');
    if !needs_quotes {
        return field.to_string();
    }
    let mut escaped = String::with_capacity(field.len().saturating_add(2));
    escaped.push(config.quote);
    for ch in field.chars() {
        if ch == config.quote {
            escaped.push(config.quote);
        }
        escaped.push(ch);
    }
    escaped.push(config.quote);
    escaped
}

/// Format one row as a CSV line without a trailing line break.
pub fn format_csv_row(row: &CsvRow, config: &CsvConfig) -> String {
    let mut out = String::new();
    for (index, field) in row.iter().enumerate() {
        if index > 0 {
            out.push(config.delimiter);
        }
        out.push_str(&escape_csv_field(field, config));
    }
    out
}

/// Format rows as CSV text, one line per row, each ending with `\n`.
pub fn format_csv(rows: &[CsvRow], config: &CsvConfig) -> String {
    let mut out = String::new();
    for row in rows {
        out.push_str(&format_csv_row(row, config));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_rows_and_trailing_delimiter() {
        let rows = parse_csv("a,b,c\n1,2,\n").expect("valid csv");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].fields(), ["a", "b", "c"]);
        assert_eq!(rows[1].get(2), Some(""));
        assert_eq!(rows[1].len(), 3);
    }

    #[test]
    fn parses_quoted_fields_with_delimiters_and_escaped_quotes() {
        let rows = parse_csv("\"hello, world\",\"say \"\"hi\"\"\"\n").expect("valid csv");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get(0), Some("hello, world"));
        assert_eq!(rows[0].get(1), Some("say \"hi\""));
    }

    #[test]
    fn handles_crlf_blank_lines_and_multiline_quotes() {
        let text = "a,b\r\n\r\n\"line one\nline two\",x\r\n";
        let rows = parse_csv(text).expect("valid csv");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].get(0), Some("line one\nline two"));
        assert_eq!(rows[1].get(1), Some("x"));
    }

    #[test]
    fn empty_input_yields_no_rows() {
        assert!(parse_csv("").expect("empty ok").is_empty());
        assert!(parse_csv("\n\n").expect("blank ok").is_empty());
        assert!(parse_csv_line("").expect("blank line ok").is_empty());
        assert!(is_blank_line("  \t "));
        assert!(!is_blank_line(" a "));
    }

    #[test]
    fn rejects_unterminated_quote_and_ragged_rows() {
        let err = parse_csv("a,\"unterminated").expect_err("must fail");
        assert!(matches!(err, CsvError::UnterminatedQuote { .. }));

        let err = parse_csv("a,b,c\n1,2\n").expect_err("ragged must fail");
        assert_eq!(
            err,
            CsvError::RaggedRow {
                row: 1,
                expected: 3,
                actual: 2,
            }
        );

        let config = CsvConfig::default().with_allow_ragged(true);
        let rows = parse_csv_with_config("a,b,c\n1,2\n", &config).expect("ragged ok");
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn document_header_lookup_and_typed_cells() {
        let config = CsvConfig::default().with_has_header(true);
        let doc = CsvDocument::parse("symbol,price,qty,active\nABC,10.5,3,yes\n", &config)
            .expect("valid document");
        assert_eq!(doc.row_count(), 1);
        assert_eq!(doc.column_count(), 4);
        assert_eq!(doc.total_cells(), 4);
        assert_eq!(doc.column_index("price"), Some(1));
        assert_eq!(doc.column_index_ignore_case("PRICE"), Some(1));
        assert_eq!(doc.cell(0, "symbol"), Ok("ABC"));
        assert!(matches!(
            doc.cell(0, "missing"),
            Err(CsvError::ColumnNotFound { .. })
        ));

        let row = &doc.rows[0];
        let price = row.parse_f64_at(1).expect("price parses");
        assert!((price - 10.5).abs() < f64::EPSILON);
        assert_eq!(row.parse_u64_at(2), Ok(3));
        assert_eq!(row.parse_bool_at(3), Ok(true));
        assert!(row.parse_i64_at(0).is_err());
        assert!(row.parse_f64_at(99).is_err());
    }

    #[test]
    fn rejects_non_finite_numbers_and_bad_config() {
        let row = CsvRow::from_strs(&["NaN", "inf", "-7"]);
        assert!(row.parse_f64_at(0).is_err());
        assert!(row.parse_f64_at(1).is_err());
        assert_eq!(row.parse_i64_at(2), Ok(-7));

        let bad = CsvConfig::new('"');
        assert!(matches!(
            parse_csv_with_config("a,b", &bad),
            Err(CsvError::InvalidConfig { .. })
        ));
    }

    #[test]
    fn trim_fields_and_alternate_delimiters() {
        let config = CsvConfig::semicolon().with_trim_fields(true);
        let rows = parse_csv_with_config(" a ; \" b \" ;c", &config).expect("valid csv");
        assert_eq!(rows[0].fields(), ["a", " b ", "c"]);

        let row = parse_csv_line_with_config("x\ty\tz", &CsvConfig::tsv()).expect("valid tsv");
        assert_eq!(row.fields(), ["x", "y", "z"]);
        assert!(parse_csv_line("a\nb").is_err());
    }

    #[test]
    fn formatting_round_trips_through_parser() {
        let config = CsvConfig::default();
        let rows = vec![
            CsvRow::from_strs(&["plain", "with,comma", "with\"quote"]),
            CsvRow::from_strs(&["multi\nline", "", "end"]),
        ];
        let text = format_csv(&rows, &config);
        let parsed = parse_csv(&text).expect("round trip parses");
        assert_eq!(parsed, rows);
        assert_eq!(escape_csv_field("plain", &config), "plain".to_string());
    }
}
