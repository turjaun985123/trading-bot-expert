//! Candle store file header format.
//!
//! Every candle store file starts with a small comment header that records
//! which series the file holds, where the candles came from, and a
//! free-text label describing when or how the file was created. The
//! canonical text form is six comment lines:
//!
//! ```text
//! # trading-bot-expert candle-store v1
//! # symbol: BTCUSDT
//! # interval: 15m
//! # source: binance-spot-testnet
//! # created: 2026-12-19
//! # checksum: 0123abcd
//! ```
//!
//! The owner gate for Step 3 is BTCUSDT on the 15m timeframe from Binance
//! Spot testnet only. Synthetic fixtures must say so in the `source`
//! field (`synthetic-fixture`) so fixture data is never mistaken for a
//! live or testnet fetch. This module is pure logic: it formats and
//! parses header text and performs no network or file I/O.
//!
//! Parsing is deliberately forgiving about presentation (comment prefix
//! `#` or `//`, `key: value` or `key=value`, quoted values, CRLF line
//! endings, unknown comment keys, and a few field aliases) and strict
//! about meaning (symbol and interval must be valid, the source must be
//! stated rather than assumed, conflicting duplicate fields are
//! rejected, and a present checksum must match). Parsing stops at the
//! first non-comment data line, so header-looking text inside the candle
//! body is never picked up.

use std::error::Error;
use std::fmt;
use std::str::FromStr;

/// Magic text on the first header line, before the version suffix.
pub const HEADER_MAGIC: &str = "trading-bot-expert candle-store";

/// The only header format version this module reads and writes.
pub const HEADER_VERSION: u32 = 1;

/// Number of lines in the canonical formatted header.
pub const HEADER_LINE_COUNT: usize = 6;

/// Default symbol for the Step 3 owner gate.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";

/// Default interval for the Step 3 owner gate.
pub const DEFAULT_INTERVAL: &str = "15m";

/// Label used when no creation label was recorded.
pub const DEFAULT_CREATED_LABEL: &str = "unspecified";

/// Minimum accepted symbol length, in characters, after normalization.
pub const MIN_SYMBOL_LEN: usize = 3;

/// Maximum accepted symbol length, in characters, after normalization.
pub const MAX_SYMBOL_LEN: usize = 20;

/// Maximum accepted creation-label length, in characters.
pub const MAX_CREATED_LABEL_LEN: usize = 128;

/// Maximum accepted source-label length, in characters.
pub const MAX_SOURCE_LABEL_LEN: usize = 64;

/// Where the candles in a store file came from.
///
/// The distinction between testnet data and a synthetic fixture is part
/// of the format on purpose: a fixture shaped like testnet data must be
/// labelled as a fixture, never as a testnet fetch.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum HeaderSource {
    /// Binance Spot testnet klines.
    BinanceSpotTestnet,
    /// Synthetic, testnet-shaped fixture data generated locally.
    SyntheticFixture,
    /// Candles imported from a CSV file supplied by the user.
    CsvImport,
    /// Candles entered or assembled by hand.
    #[default]
    ManualEntry,
    /// Any other source, stored as a normalized slug.
    Custom(String),
}

impl HeaderSource {
    /// Parses a source label, accepting a few aliases per known source.
    ///
    /// Unknown labels become [`HeaderSource::Custom`] with a normalized
    /// slug, and a `custom:` prefix forces the custom form even when the
    /// slug matches a known source name.
    pub fn parse_label(value: &str) -> Result<Self, HeaderError> {
        let trimmed = strip_surrounding_quotes(value.trim());
        let lowered = trimmed.to_ascii_lowercase();
        if let Some(rest) = lowered.strip_prefix("custom:") {
            let slug = normalize_source_label(rest)?;
            return Ok(Self::Custom(slug));
        }
        let slug = normalize_source_label(trimmed)?;
        let source = match slug.as_str() {
            "binance-spot-testnet" | "binance-testnet" | "testnet" => Self::BinanceSpotTestnet,
            "synthetic-fixture" | "synthetic" | "fixture" => Self::SyntheticFixture,
            "csv-import" | "csv" => Self::CsvImport,
            "manual-entry" | "manual" => Self::ManualEntry,
            _ => Self::Custom(slug),
        };
        Ok(source)
    }

    /// The canonical label written into the header for this source.
    pub fn label(&self) -> String {
        match self {
            Self::BinanceSpotTestnet => "binance-spot-testnet".to_owned(),
            Self::SyntheticFixture => "synthetic-fixture".to_owned(),
            Self::CsvImport => "csv-import".to_owned(),
            Self::ManualEntry => "manual-entry".to_owned(),
            Self::Custom(slug) => format!("custom:{slug}"),
        }
    }

    /// The bare source name, without the `custom:` prefix for custom
    /// sources.
    pub fn as_str(&self) -> &str {
        match self {
            Self::BinanceSpotTestnet => "binance-spot-testnet",
            Self::SyntheticFixture => "synthetic-fixture",
            Self::CsvImport => "csv-import",
            Self::ManualEntry => "manual-entry",
            Self::Custom(slug) => slug.as_str(),
        }
    }

    /// True only for Binance Spot testnet data.
    pub fn is_testnet(&self) -> bool {
        matches!(self, Self::BinanceSpotTestnet)
    }

    /// True only for synthetic fixture data.
    pub fn is_synthetic(&self) -> bool {
        matches!(self, Self::SyntheticFixture)
    }
}

impl fmt::Display for HeaderSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

impl FromStr for HeaderSource {
    type Err = HeaderError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_label(s)
    }
}

/// A parsed or constructed candle store file header.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StoreFileHeader {
    /// Header format version; always [`HEADER_VERSION`] when valid.
    pub version: u32,
    /// Normalized uppercase symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Normalized interval, for example `15m`.
    pub interval: String,
    /// Where the candles came from.
    pub source: HeaderSource,
    /// Free-text creation label, for example a date or fixture name.
    pub created_label: String,
}

impl StoreFileHeader {
    /// Builds a header, normalizing and validating every field.
    ///
    /// An empty creation label becomes [`DEFAULT_CREATED_LABEL`].
    pub fn new(
        symbol: &str,
        interval: &str,
        source: HeaderSource,
        created_label: &str,
    ) -> Result<Self, HeaderError> {
        Ok(Self {
            version: HEADER_VERSION,
            symbol: normalize_symbol(symbol)?,
            interval: normalize_interval(interval)?,
            source: canonicalize_source(source)?,
            created_label: validate_created_label(created_label)?,
        })
    }

    /// The Step 3 owner-gate header: BTCUSDT, 15m, Binance Spot testnet.
    pub fn btcusdt_15m_testnet(created_label: &str) -> Result<Self, HeaderError> {
        Self::new(
            DEFAULT_SYMBOL,
            DEFAULT_INTERVAL,
            HeaderSource::BinanceSpotTestnet,
            created_label,
        )
    }

    /// The synthetic-fixture counterpart of the owner-gate header.
    ///
    /// Fixture files use this so their source line states plainly that
    /// the candles are synthetic and testnet-shaped, not fetched.
    pub fn btcusdt_15m_synthetic(created_label: &str) -> Result<Self, HeaderError> {
        Self::new(
            DEFAULT_SYMBOL,
            DEFAULT_INTERVAL,
            HeaderSource::SyntheticFixture,
            created_label,
        )
    }

    /// Parses header text from the start of a store file.
    ///
    /// The input may be the whole file: parsing stops at the first
    /// non-comment data line. Symbol, interval, and source are required;
    /// a missing creation label defaults to [`DEFAULT_CREATED_LABEL`]
    /// and a missing magic line defaults to [`HEADER_VERSION`]. A
    /// checksum line, when present, must match the parsed fields.
    pub fn parse_header(input: &str) -> Result<Self, HeaderError> {
        if input.trim().is_empty() {
            return Err(HeaderError::EmptyInput);
        }
        let mut version: Option<u32> = None;
        let mut symbol: Option<String> = None;
        let mut interval: Option<String> = None;
        let mut source: Option<HeaderSource> = None;
        let mut created: Option<String> = None;
        let mut checksum: Option<u32> = None;
        for raw_line in input.lines() {
            let line = raw_line.trim().trim_start_matches('\u{feff}').trim();
            if line.is_empty() {
                continue;
            }
            let (is_comment, content) = strip_comment_prefix(line);
            if content.starts_with(HEADER_MAGIC) {
                let parsed = parse_magic_version(content)?;
                assign_header_field(&mut version, parsed, "version")?;
                continue;
            }
            let Some((key, value)) = split_header_line(content) else {
                if is_comment {
                    continue;
                }
                break;
            };
            let normalized_key = normalize_header_key(key);
            let value = strip_surrounding_quotes(value.trim());
            match normalized_key.as_str() {
                "symbol" => {
                    assign_header_field(&mut symbol, normalize_symbol(value)?, "symbol")?;
                }
                "interval" | "timeframe" => {
                    let parsed = normalize_interval(value)?;
                    assign_header_field(&mut interval, parsed, "interval")?;
                }
                "source" => {
                    let parsed = HeaderSource::parse_label(value)?;
                    assign_header_field(&mut source, parsed, "source")?;
                }
                "created" | "created_label" | "created_at" => {
                    let parsed = validate_created_label(value)?;
                    assign_header_field(&mut created, parsed, "created")?;
                }
                "version" => {
                    let parsed = parse_version_value(value)?;
                    assign_header_field(&mut version, parsed, "version")?;
                }
                "checksum" => {
                    let parsed = parse_checksum_value(value)?;
                    assign_header_field(&mut checksum, parsed, "checksum")?;
                }
                _ => {
                    if !is_comment {
                        break;
                    }
                }
            }
        }
        let symbol = symbol.ok_or(HeaderError::MissingField("symbol"))?;
        let interval = interval.ok_or(HeaderError::MissingField("interval"))?;
        let source = source.ok_or(HeaderError::MissingField("source"))?;
        let created_label = created.unwrap_or_else(|| DEFAULT_CREATED_LABEL.to_owned());
        let version = version.unwrap_or(HEADER_VERSION);
        if version != HEADER_VERSION {
            return Err(HeaderError::UnsupportedVersion(version));
        }
        let header = Self {
            version,
            symbol,
            interval,
            source,
            created_label,
        };
        header.validate()?;
        if let Some(expected) = checksum {
            let actual = header.checksum();
            if expected != actual {
                return Err(HeaderError::ChecksumMismatch { expected, actual });
            }
        }
        Ok(header)
    }

    /// Formats the canonical six-line header, ending with a newline so
    /// candle rows can be appended directly after it.
    pub fn format_header(&self) -> String {
        let version = self.version;
        let symbol = &self.symbol;
        let interval = &self.interval;
        let source = self.source.label();
        let created = &self.created_label;
        let checksum = self.checksum();
        let mut out = String::new();
        out.push_str(&format!("# {HEADER_MAGIC} v{version}\n"));
        out.push_str(&format!("# symbol: {symbol}\n"));
        out.push_str(&format!("# interval: {interval}\n"));
        out.push_str(&format!("# source: {source}\n"));
        out.push_str(&format!("# created: {created}\n"));
        out.push_str(&format!("# checksum: {checksum:08x}\n"));
        out
    }

    /// Checks that every field is already in normalized, valid form.
    ///
    /// Headers built with [`StoreFileHeader::new`] or parsed with
    /// [`StoreFileHeader::parse_header`] always pass; this guards
    /// headers assembled field by field.
    pub fn validate(&self) -> Result<(), HeaderError> {
        if self.version != HEADER_VERSION {
            return Err(HeaderError::UnsupportedVersion(self.version));
        }
        if normalize_symbol(&self.symbol)? != self.symbol {
            return Err(HeaderError::InvalidSymbol(self.symbol.clone()));
        }
        if normalize_interval(&self.interval)? != self.interval {
            return Err(HeaderError::InvalidInterval(self.interval.clone()));
        }
        if canonicalize_source(self.source.clone())? != self.source {
            return Err(HeaderError::InvalidSource(self.source.label()));
        }
        if validate_created_label(&self.created_label)? != self.created_label {
            let label = self.created_label.clone();
            return Err(HeaderError::InvalidCreatedLabel(label));
        }
        Ok(())
    }

    /// FNV-1a checksum over the canonical field values.
    ///
    /// This detects accidental header edits and truncation; it is not a
    /// cryptographic integrity check.
    pub fn checksum(&self) -> u32 {
        compute_header_checksum(
            &self.symbol,
            &self.interval,
            &self.source,
            &self.created_label,
            self.version,
        )
    }

    /// True when this header describes the given symbol and interval,
    /// after normalizing the arguments. Invalid arguments never match.
    pub fn matches(&self, symbol: &str, interval: &str) -> bool {
        match (normalize_symbol(symbol), normalize_interval(interval)) {
            (Ok(symbol), Ok(interval)) => symbol == self.symbol && interval == self.interval,
            _ => false,
        }
    }

    /// True only when the candles came from Binance Spot testnet.
    pub fn is_testnet(&self) -> bool {
        self.source.is_testnet()
    }

    /// True only when the candles are a synthetic fixture.
    pub fn is_synthetic(&self) -> bool {
        self.source.is_synthetic()
    }

    /// Number of lines [`StoreFileHeader::format_header`] produces.
    pub fn line_count(&self) -> usize {
        HEADER_LINE_COUNT
    }

    /// Byte length of the formatted header.
    pub fn byte_len(&self) -> usize {
        self.format_header().len()
    }
}

impl fmt::Display for StoreFileHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.format_header().trim_end())
    }
}

impl FromStr for StoreFileHeader {
    type Err = HeaderError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_header(s)
    }
}

/// Everything that can go wrong building or parsing a header.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HeaderError {
    /// The input was empty or only whitespace.
    EmptyInput,
    /// A required field was absent; carries the field name.
    MissingField(&'static str),
    /// The symbol was not 3 to 20 alphanumeric characters with a letter.
    InvalidSymbol(String),
    /// The interval was not a supported candle interval.
    InvalidInterval(String),
    /// The source label was empty, too long, or held bad characters.
    InvalidSource(String),
    /// The creation label was too long or held control characters.
    InvalidCreatedLabel(String),
    /// The magic line was present but its version suffix was unreadable.
    InvalidMagic(String),
    /// A version field held something other than a plain number.
    InvalidVersion(String),
    /// A checksum field was not hexadecimal.
    InvalidChecksum(String),
    /// The header version is not one this module can read.
    UnsupportedVersion(u32),
    /// The same field appeared twice with different values.
    DuplicateField(&'static str),
    /// The stored checksum does not match the parsed fields.
    ChecksumMismatch {
        /// Checksum read from the header text.
        expected: u32,
        /// Checksum computed from the parsed fields.
        actual: u32,
    },
}

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "header input is empty"),
            Self::MissingField(field) => write!(f, "missing header field: {field}"),
            Self::InvalidSymbol(value) => write!(f, "invalid symbol: {value}"),
            Self::InvalidInterval(value) => write!(f, "invalid interval: {value}"),
            Self::InvalidSource(value) => write!(f, "invalid source: {value}"),
            Self::InvalidCreatedLabel(value) => write!(f, "invalid created label: {value}"),
            Self::InvalidMagic(value) => write!(f, "invalid header magic: {value}"),
            Self::InvalidVersion(value) => write!(f, "invalid version: {value}"),
            Self::InvalidChecksum(value) => write!(f, "invalid checksum: {value}"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported header version: {version}")
            }
            Self::DuplicateField(field) => {
                write!(f, "conflicting duplicate header field: {field}")
            }
            Self::ChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "checksum mismatch: stored {expected:08x}, computed {actual:08x}"
                )
            }
        }
    }
}

impl Error for HeaderError {}

/// Parses header text; free-function form of
/// [`StoreFileHeader::parse_header`].
pub fn parse_store_file_header(input: &str) -> Result<StoreFileHeader, HeaderError> {
    StoreFileHeader::parse_header(input)
}

/// Formats a header; free-function form of
/// [`StoreFileHeader::format_header`].
pub fn format_store_file_header(header: &StoreFileHeader) -> String {
    header.format_header()
}

/// Normalizes a symbol to trimmed uppercase and validates its shape.
pub fn normalize_symbol(symbol: &str) -> Result<String, HeaderError> {
    let normalized = symbol.trim().to_ascii_uppercase();
    let length = normalized.chars().count();
    let has_letter = normalized.chars().any(|c| c.is_ascii_alphabetic());
    let all_alphanumeric = normalized.chars().all(|c| c.is_ascii_alphanumeric());
    let valid =
        (MIN_SYMBOL_LEN..=MAX_SYMBOL_LEN).contains(&length) && has_letter && all_alphanumeric;
    if valid {
        Ok(normalized)
    } else {
        Err(HeaderError::InvalidSymbol(symbol.trim().to_owned()))
    }
}

/// Normalizes an interval to its canonical short form.
///
/// Accepts the usual candle intervals (`1m` through `1M`, where `1M` is
/// one calendar month and case matters) plus long aliases such as
/// `15min`, `1hour`, and `1day`.
pub fn normalize_interval(interval: &str) -> Result<String, HeaderError> {
    let trimmed = interval.trim();
    if trimmed == "1M" || trimmed.eq_ignore_ascii_case("1month") {
        return Ok("1M".to_owned());
    }
    let lowered = trimmed.to_ascii_lowercase();
    let canonical = match lowered.as_str() {
        "1m" | "3m" | "5m" | "15m" | "30m" => lowered.as_str(),
        "1h" | "2h" | "4h" | "6h" | "8h" | "12h" => lowered.as_str(),
        "1d" | "3d" | "1w" => lowered.as_str(),
        "1min" | "1minute" => "1m",
        "3min" | "3minutes" => "3m",
        "5min" | "5minutes" => "5m",
        "15min" | "15minutes" => "15m",
        "30min" | "30minutes" => "30m",
        "1hour" => "1h",
        "2hours" => "2h",
        "4hours" => "4h",
        "6hours" => "6h",
        "8hours" => "8h",
        "12hours" => "12h",
        "1day" => "1d",
        "3days" => "3d",
        "1week" => "1w",
        _ => return Err(HeaderError::InvalidInterval(trimmed.to_owned())),
    };
    Ok(canonical.to_owned())
}

/// True when the interval is supported, aliases included.
pub fn is_supported_interval(interval: &str) -> bool {
    normalize_interval(interval).is_ok()
}

/// Nominal interval length in minutes, or `None` when unsupported.
///
/// One month counts as a nominal 30 days; calendar months vary, so this
/// is for ordering and rough spacing only.
pub fn interval_minutes(interval: &str) -> Option<u32> {
    let normalized = normalize_interval(interval).ok()?;
    let minutes = match normalized.as_str() {
        "1m" => 1,
        "3m" => 3,
        "5m" => 5,
        "15m" => 15,
        "30m" => 30,
        "1h" => 60,
        "2h" => 120,
        "4h" => 240,
        "6h" => 360,
        "8h" => 480,
        "12h" => 720,
        "1d" => 1_440,
        "3d" => 4_320,
        "1w" => 10_080,
        "1M" => 43_200,
        _ => return None,
    };
    Some(minutes)
}

/// Validates a creation label, trimming it and substituting
/// [`DEFAULT_CREATED_LABEL`] when it is empty.
pub fn validate_created_label(label: &str) -> Result<String, HeaderError> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_CREATED_LABEL.to_owned());
    }
    let too_long = trimmed.chars().count() > MAX_CREATED_LABEL_LEN;
    let has_control = trimmed.chars().any(|c| c.is_control());
    if too_long || has_control {
        Err(HeaderError::InvalidCreatedLabel(trimmed.to_owned()))
    } else {
        Ok(trimmed.to_owned())
    }
}

/// Normalizes a source label into a lowercase slug.
///
/// Spaces and underscores become hyphens. Letters, digits, hyphens,
/// dots, slashes, and colons are kept; anything else is rejected.
pub fn normalize_source_label(value: &str) -> Result<String, HeaderError> {
    let trimmed = value.trim();
    let mut slug = String::new();
    for c in trimmed.chars() {
        match c {
            ' ' | '_' => slug.push('-'),
            'a'..='z' | '0'..='9' | '-' | '.' | '/' | ':' => slug.push(c),
            'A'..='Z' => slug.push(c.to_ascii_lowercase()),
            _ => return Err(HeaderError::InvalidSource(trimmed.to_owned())),
        }
    }
    let slug = slug.trim_matches('-').to_owned();
    let length = slug.chars().count();
    if length == 0 || length > MAX_SOURCE_LABEL_LEN {
        Err(HeaderError::InvalidSource(trimmed.to_owned()))
    } else {
        Ok(slug)
    }
}

/// Returns the source in canonical form, validating custom slugs.
pub fn canonicalize_source(source: HeaderSource) -> Result<HeaderSource, HeaderError> {
    match source {
        HeaderSource::Custom(slug) => Ok(HeaderSource::Custom(normalize_source_label(&slug)?)),
        known => Ok(known),
    }
}

/// Computes the FNV-1a checksum over canonical header field values.
pub fn compute_header_checksum(
    symbol: &str,
    interval: &str,
    source: &HeaderSource,
    created_label: &str,
    version: u32,
) -> u32 {
    let source_label = source.label();
    let canonical = format!("{version}|{symbol}|{interval}|{source_label}|{created_label}");
    let mut hash: u32 = 0x811c_9dc5;
    for byte in canonical.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// Normalizes a header key: trimmed, lowercase, hyphens as underscores.
pub fn normalize_header_key(key: &str) -> String {
    key.trim().to_ascii_lowercase().replace('-', "_")
}

/// True for characters allowed in a header key.
pub fn is_header_key_char(c: char) -> bool {
    matches!(c, 'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' | ' ')
}

/// Strips one pair of matching single or double quotes, when present.
pub fn strip_surrounding_quotes(value: &str) -> &str {
    if let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        return inner;
    }
    if let Some(inner) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        return inner;
    }
    value
}

/// Splits a header line into comment flag and remaining content.
///
/// Both `#` and `//` comment prefixes are recognized.
pub fn strip_comment_prefix(line: &str) -> (bool, &str) {
    if let Some(rest) = line.strip_prefix('#') {
        (true, rest.trim())
    } else if let Some(rest) = line.strip_prefix("//") {
        (true, rest.trim())
    } else {
        (false, line)
    }
}

/// Splits `key: value` or `key=value` header content at the first
/// separator, returning `None` when there is no plausible key.
pub fn split_header_line(content: &str) -> Option<(&str, &str)> {
    let (index, _) = content
        .char_indices()
        .find(|&(_, c)| c == ':' || c == '=')?;
    let key = content[..index].trim();
    let value = &content[index + 1..];
    if key.is_empty() || !key.chars().all(is_header_key_char) {
        return None;
    }
    Some((key, value))
}

/// Stores a parsed field, rejecting a conflicting duplicate value while
/// accepting an identical repeat.
pub fn assign_header_field<T: PartialEq>(
    slot: &mut Option<T>,
    value: T,
    field: &'static str,
) -> Result<(), HeaderError> {
    if matches!(slot, Some(existing) if existing != &value) {
        return Err(HeaderError::DuplicateField(field));
    }
    if slot.is_none() {
        *slot = Some(value);
    }
    Ok(())
}

/// Parses the version suffix of a magic line, such as `v1`.
pub fn parse_magic_version(content: &str) -> Result<u32, HeaderError> {
    let Some(rest) = content.strip_prefix(HEADER_MAGIC) else {
        return Err(HeaderError::InvalidMagic(content.to_owned()));
    };
    let rest = rest.trim().trim_start_matches('-').trim();
    let rest = rest.strip_prefix("version").unwrap_or(rest).trim();
    let rest = strip_version_prefix(rest).trim();
    if rest.is_empty() {
        return Ok(HEADER_VERSION);
    }
    rest.parse::<u32>()
        .map_err(|_| HeaderError::InvalidMagic(content.to_owned()))
}

/// Parses a standalone version field value, such as `1` or `v1`.
pub fn parse_version_value(value: &str) -> Result<u32, HeaderError> {
    let trimmed = value.trim();
    let digits = strip_version_prefix(trimmed);
    digits
        .parse::<u32>()
        .map_err(|_| HeaderError::InvalidVersion(trimmed.to_owned()))
}

/// Parses a hexadecimal checksum field value, with optional `0x`.
pub fn parse_checksum_value(value: &str) -> Result<u32, HeaderError> {
    let trimmed = value.trim();
    let digits = strip_hex_prefix(trimmed);
    u32::from_str_radix(digits, 16).map_err(|_| HeaderError::InvalidChecksum(trimmed.to_owned()))
}

/// Strips an optional `v` or `V` version prefix.
pub fn strip_version_prefix(value: &str) -> &str {
    value
        .strip_prefix('v')
        .or_else(|| value.strip_prefix('V'))
        .unwrap_or(value)
}

/// Strips an optional `0x` or `0X` hexadecimal prefix.
pub fn strip_hex_prefix(value: &str) -> &str {
    value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_testnet_header() {
        let header = StoreFileHeader::btcusdt_15m_testnet("2026-12-19").unwrap();
        let text = header.format_header();
        assert!(text.starts_with("# trading-bot-expert candle-store v1\n"));
        assert!(text.contains("# symbol: BTCUSDT\n"));
        assert!(text.contains("# interval: 15m\n"));
        assert!(text.contains("# source: binance-spot-testnet\n"));
        assert!(text.contains("# created: 2026-12-19\n"));
        assert_eq!(text.lines().count(), HEADER_LINE_COUNT);
        assert_eq!(header.line_count(), HEADER_LINE_COUNT);
        assert_eq!(header.byte_len(), text.len());
        let parsed = StoreFileHeader::parse_header(&text).unwrap();
        assert_eq!(parsed, header);
        assert!(parsed.is_testnet());
        assert!(!parsed.is_synthetic());
        assert_eq!(parse_store_file_header(&text).unwrap(), header);
        assert_eq!(format_store_file_header(&header), text);
    }

    #[test]
    fn synthetic_fixture_is_labelled_as_synthetic() {
        let header = StoreFileHeader::btcusdt_15m_synthetic("fixture-a").unwrap();
        let text = header.format_header();
        assert!(text.contains("# source: synthetic-fixture\n"));
        let parsed = StoreFileHeader::parse_header(&text).unwrap();
        assert_eq!(parsed, header);
        assert!(parsed.is_synthetic());
        assert!(!parsed.is_testnet());
        assert_eq!(parsed.source.as_str(), "synthetic-fixture");
    }

    #[test]
    fn parse_accepts_presentation_variants_and_aliases() {
        let a = "# symbol=btcusdt";
        let b = "// timeframe: 15min";
        let c = "source: testnet";
        let d = "# created-label: \"2026-12-19\"";
        let input = format!("\u{feff}{a}\r\n{b}\r\n{c}\r\n{d}\r\n");
        let parsed = StoreFileHeader::parse_header(&input).unwrap();
        assert_eq!(parsed.symbol, "BTCUSDT");
        assert_eq!(parsed.interval, "15m");
        assert_eq!(parsed.source, HeaderSource::BinanceSpotTestnet);
        assert_eq!(parsed.created_label, "2026-12-19");
        assert_eq!(parsed.version, HEADER_VERSION);
    }

    #[test]
    fn parse_rejects_missing_and_invalid_fields() {
        let empty = StoreFileHeader::parse_header("  \n").unwrap_err();
        assert_eq!(empty, HeaderError::EmptyInput);
        let no_source = "# symbol: BTCUSDT\n# interval: 15m\n";
        assert_eq!(
            StoreFileHeader::parse_header(no_source).unwrap_err(),
            HeaderError::MissingField("source"),
        );
        let bad_symbol = "# symbol: BTC USDT!\n# interval: 15m\n# source: testnet\n";
        let error = StoreFileHeader::parse_header(bad_symbol).unwrap_err();
        assert!(matches!(error, HeaderError::InvalidSymbol(_)));
        let bad_interval = "# symbol: BTCUSDT\n# interval: 7m\n# source: testnet\n";
        let error = StoreFileHeader::parse_header(bad_interval).unwrap_err();
        assert!(matches!(error, HeaderError::InvalidInterval(_)));
        let built = StoreFileHeader::new("BTCUSDT", "15m", HeaderSource::CsvImport, "");
        assert_eq!(built.unwrap().created_label, DEFAULT_CREATED_LABEL);
        assert!(normalize_symbol("12345").is_err());
        assert!(normalize_symbol("BT").is_err());
    }

    #[test]
    fn checksum_mismatch_is_rejected() {
        let header = StoreFileHeader::btcusdt_15m_testnet("2026-12-19").unwrap();
        let checksum = header.checksum();
        let wrong = if checksum == 0 {
            "ffffffff"
        } else {
            "00000000"
        };
        let text = header.format_header();
        let tampered = text.replace(&format!("{checksum:08x}"), wrong);
        let error = StoreFileHeader::parse_header(&tampered).unwrap_err();
        assert!(matches!(error, HeaderError::ChecksumMismatch { .. }));
        let bad_hex = text.replace(&format!("{checksum:08x}"), "not-hex!");
        let error = StoreFileHeader::parse_header(&bad_hex).unwrap_err();
        assert!(matches!(error, HeaderError::InvalidChecksum(_)));
    }

    #[test]
    fn conflicting_duplicates_rejected_identical_accepted() {
        let header = StoreFileHeader::btcusdt_15m_testnet("2026-12-19").unwrap();
        let text = header.format_header();
        let repeated = format!("{text}# symbol: BTCUSDT\n");
        assert_eq!(StoreFileHeader::parse_header(&repeated).unwrap(), header);
        let conflicting = format!("# symbol: ETHUSDT\n{text}");
        let error = StoreFileHeader::parse_header(&conflicting).unwrap_err();
        assert_eq!(error, HeaderError::DuplicateField("symbol"));
    }

    #[test]
    fn custom_source_round_trips() {
        let source = HeaderSource::Custom("My Local Feed".to_owned());
        let header = StoreFileHeader::new("ETHUSDT", "1h", source, "").unwrap();
        assert_eq!(header.created_label, DEFAULT_CREATED_LABEL);
        assert_eq!(header.source.label(), "custom:my-local-feed");
        let parsed = StoreFileHeader::parse_header(&header.format_header()).unwrap();
        assert_eq!(parsed, header);
        let forced = HeaderSource::parse_label("custom:testnet").unwrap();
        assert_eq!(forced, HeaderSource::Custom("testnet".to_owned()));
        assert!(!forced.is_testnet());
        assert!(HeaderSource::parse_label("bad source!").is_err());
        assert_eq!(HeaderSource::default(), HeaderSource::ManualEntry);
    }

    #[test]
    fn matches_and_interval_helpers() {
        let header = StoreFileHeader::btcusdt_15m_testnet("2026-12-19").unwrap();
        assert!(header.matches("btcusdt", "15min"));
        assert!(!header.matches("ETHUSDT", "15m"));
        assert!(!header.matches("BTCUSDT", "1h"));
        assert!(!header.matches("bad symbol!", "15m"));
        assert_eq!(interval_minutes("15m"), Some(15));
        assert_eq!(interval_minutes("1M"), Some(43_200));
        assert_eq!(interval_minutes("7m"), None);
        assert!(is_supported_interval("1w"));
        assert!(!is_supported_interval("2w"));
        assert_eq!(normalize_interval("1month").unwrap(), "1M");
    }

    #[test]
    fn parsing_stops_at_data_and_survives_garbage() {
        let header = StoreFileHeader::btcusdt_15m_synthetic("fixture-b").unwrap();
        let text = header.format_header();
        let with_body = format!("{text}1700000000000,1,2,3\n# symbol: ETHUSDT\n");
        assert_eq!(StoreFileHeader::parse_header(&with_body).unwrap(), header);
        assert!(StoreFileHeader::parse_header("###\n\u{0}\u{1}\nsymbol:\n").is_err());
        assert!(StoreFileHeader::parse_header("not a header at all").is_err());
        assert!(StoreFileHeader::parse_header("#").is_err());
        let future = text.replace("candle-store v1", "candle-store v2");
        let error = StoreFileHeader::parse_header(&future).unwrap_err();
        assert_eq!(error, HeaderError::UnsupportedVersion(2));
    }

    #[test]
    fn validate_guards_hand_built_headers() {
        let mut header = StoreFileHeader::btcusdt_15m_testnet("2026-12-19").unwrap();
        assert!(header.validate().is_ok());
        header.symbol = "btcusdt".to_owned();
        assert!(header.validate().is_err());
        header.symbol = "BTCUSDT".to_owned();
        header.created_label = "  padded  ".to_owned();
        assert!(header.validate().is_err());
        let display = StoreFileHeader::btcusdt_15m_testnet("x").unwrap();
        assert!(display.to_string().contains("# symbol: BTCUSDT"));
        let from_str: StoreFileHeader = display.format_header().parse().unwrap();
        assert_eq!(from_str, display);
    }
}
