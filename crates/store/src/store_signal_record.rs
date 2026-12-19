//! Signal record type for persisted trading signals.
//!
//! A [`SignalRecord`] is a market-agnostic, self-contained description of a
//! signal emitted by a strategy: which symbol it concerns, which direction
//! it points, how confident the strategy was, and optional context such as
//! a reference price, a human-readable reason, tags, and metadata.
//!
//! Records carry no credentials and perform no network activity. They are
//! plain data intended for storage, auditing, backtest comparison, and
//! paper/testnet workflows. A record is not an order and makes no claim
//! about future prices or profitability.
//!
//! Confidence is a unit-interval score in `0.0..=1.0` assigned by the
//! emitting strategy. It is a relative ranking aid, not a probability of
//! success unless a strategy separately calibrates it as one.

use std::error::Error;
use std::fmt;

/// Direction suggested by a signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignalDirection {
    /// Open or increase a long position.
    Long,
    /// Open or increase a short position.
    Short,
    /// Close exposure / stay flat.
    Flat,
    /// No directional view; informational only.
    Hold,
}

impl SignalDirection {
    /// Stable lowercase name, suitable for storage.
    pub fn as_str(&self) -> &'static str {
        match self {
            SignalDirection::Long => "long",
            SignalDirection::Short => "short",
            SignalDirection::Flat => "flat",
            SignalDirection::Hold => "hold",
        }
    }

    /// Parse a direction name, case-insensitively.
    ///
    /// Accepts `long`/`buy`, `short`/`sell`, `flat`/`exit`, and `hold`.
    /// Returns `None` for empty or unrecognised input.
    pub fn parse(input: &str) -> Option<SignalDirection> {
        match input.trim().to_ascii_lowercase().as_str() {
            "long" | "buy" => Some(SignalDirection::Long),
            "short" | "sell" => Some(SignalDirection::Short),
            "flat" | "exit" => Some(SignalDirection::Flat),
            "hold" => Some(SignalDirection::Hold),
            _ => None,
        }
    }

    /// Opposite directional view. `Flat` and `Hold` map to themselves.
    pub fn opposite(&self) -> SignalDirection {
        match self {
            SignalDirection::Long => SignalDirection::Short,
            SignalDirection::Short => SignalDirection::Long,
            SignalDirection::Flat => SignalDirection::Flat,
            SignalDirection::Hold => SignalDirection::Hold,
        }
    }

    /// Whether this direction asks for a position change.
    pub fn is_actionable(&self) -> bool {
        matches!(
            self,
            SignalDirection::Long | SignalDirection::Short | SignalDirection::Flat
        )
    }

    /// Signed unit value: `+1.0` long, `-1.0` short, `0.0` otherwise.
    pub fn sign(&self) -> f64 {
        match self {
            SignalDirection::Long => 1.0,
            SignalDirection::Short => -1.0,
            SignalDirection::Flat | SignalDirection::Hold => 0.0,
        }
    }
}

impl fmt::Display for SignalDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a signal record could not be constructed or decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignalRecordError {
    /// Symbol was empty after trimming.
    EmptySymbol,
    /// Strategy identifier was empty after trimming.
    EmptyStrategy,
    /// Confidence was non-finite or outside `0.0..=1.0`.
    InvalidConfidence,
    /// Reference price was present but non-finite or not positive.
    InvalidReferencePrice,
    /// Tag was empty after trimming.
    EmptyTag,
    /// Metadata key was empty after trimming.
    EmptyMetadataKey,
    /// Encoded line had the wrong number of fields or bad values.
    MalformedLine,
}

impl fmt::Display for SignalRecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            SignalRecordError::EmptySymbol => "signal symbol must not be empty",
            SignalRecordError::EmptyStrategy => "signal strategy must not be empty",
            SignalRecordError::InvalidConfidence => {
                "signal confidence must be finite and within 0.0..=1.0"
            }
            SignalRecordError::InvalidReferencePrice => {
                "signal reference price must be finite and positive"
            }
            SignalRecordError::EmptyTag => "signal tag must not be empty",
            SignalRecordError::EmptyMetadataKey => "signal metadata key must not be empty",
            SignalRecordError::MalformedLine => "encoded signal record line is malformed",
        };
        f.write_str(message)
    }
}

impl Error for SignalRecordError {}

/// One persisted signal emitted by a strategy.
///
/// Construct with [`SignalRecord::new`], then attach optional context with
/// the `with_*` / `add_*` builder methods. All fields are public so storage
/// layers can read them directly; call [`SignalRecord::validate`] after
/// mutating fields directly if the invariants matter.
#[derive(Debug, Clone, PartialEq)]
pub struct SignalRecord {
    /// Caller-assigned identifier, unique within its store.
    pub id: u64,
    /// Emission time as milliseconds since the Unix epoch.
    pub timestamp_ms: u64,
    /// Instrument symbol, normalised to trimmed upper case (e.g. `BTCUSDT`).
    pub symbol: String,
    /// Identifier of the emitting strategy, trimmed.
    pub strategy_id: String,
    /// Direction suggested by the signal.
    pub direction: SignalDirection,
    /// Strategy confidence in `0.0..=1.0`.
    pub confidence: f64,
    /// Price observed when the signal fired, if known.
    pub reference_price: Option<f64>,
    /// Optional timeframe label such as `1m`, `15m`, or `1h`.
    pub timeframe: Option<String>,
    /// Optional human-readable explanation from the strategy.
    pub reason: String,
    /// Normalised (trimmed, lower-case, de-duplicated) tags.
    pub tags: Vec<String>,
    /// Free-form key/value context, in insertion order.
    pub metadata: Vec<(String, String)>,
}

impl SignalRecord {
    /// Create a validated record.
    ///
    /// `symbol` is trimmed and upper-cased; `strategy_id` is trimmed.
    /// Confidence must be finite and within `0.0..=1.0`. A reference price,
    /// when present, must be finite and strictly positive.
    pub fn new(
        id: u64,
        timestamp_ms: u64,
        symbol: &str,
        strategy_id: &str,
        direction: SignalDirection,
        confidence: f64,
        reference_price: Option<f64>,
    ) -> Result<SignalRecord, SignalRecordError> {
        let record = SignalRecord {
            id,
            timestamp_ms,
            symbol: symbol.trim().to_ascii_uppercase(),
            strategy_id: strategy_id.trim().to_string(),
            direction,
            confidence,
            reference_price,
            timeframe: None,
            reason: String::new(),
            tags: Vec::new(),
            metadata: Vec::new(),
        };
        record.validate()?;
        Ok(record)
    }

    /// Check the record invariants, e.g. after direct field mutation.
    pub fn validate(&self) -> Result<(), SignalRecordError> {
        if self.symbol.trim().is_empty() {
            return Err(SignalRecordError::EmptySymbol);
        }
        if self.strategy_id.trim().is_empty() {
            return Err(SignalRecordError::EmptyStrategy);
        }
        if !self.confidence.is_finite() || !(0.0..=1.0).contains(&self.confidence) {
            return Err(SignalRecordError::InvalidConfidence);
        }
        if let Some(price) = self.reference_price {
            if !price.is_finite() || price <= 0.0 {
                return Err(SignalRecordError::InvalidReferencePrice);
            }
        }
        if self.tags.iter().any(|tag| tag.trim().is_empty()) {
            return Err(SignalRecordError::EmptyTag);
        }
        if self.metadata.iter().any(|(key, _)| key.trim().is_empty()) {
            return Err(SignalRecordError::EmptyMetadataKey);
        }
        Ok(())
    }

    /// Attach a timeframe label; empty labels are treated as absent.
    pub fn with_timeframe(mut self, timeframe: &str) -> SignalRecord {
        let trimmed = timeframe.trim();
        self.timeframe = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        self
    }

    /// Attach a human-readable reason, trimmed.
    pub fn with_reason(mut self, reason: &str) -> SignalRecord {
        self.reason = reason.trim().to_string();
        self
    }

    /// Add a tag, normalised to trimmed lower case.
    ///
    /// Duplicate tags are ignored. Empty tags are rejected.
    pub fn add_tag(mut self, tag: &str) -> Result<SignalRecord, SignalRecordError> {
        let normalised = tag.trim().to_ascii_lowercase();
        if normalised.is_empty() {
            return Err(SignalRecordError::EmptyTag);
        }
        if !self.tags.contains(&normalised) {
            self.tags.push(normalised);
        }
        Ok(self)
    }

    /// Add or replace a metadata entry. Keys are trimmed and must be
    /// non-empty; values are stored trimmed.
    pub fn add_metadata(
        mut self,
        key: &str,
        value: &str,
    ) -> Result<SignalRecord, SignalRecordError> {
        let key = key.trim();
        if key.is_empty() {
            return Err(SignalRecordError::EmptyMetadataKey);
        }
        if let Some(entry) = self.metadata.iter_mut().find(|(k, _)| k == key) {
            entry.1 = value.trim().to_string();
        } else {
            self.metadata
                .push((key.to_string(), value.trim().to_string()));
        }
        Ok(self)
    }

    /// Whether the record carries `tag` (case-insensitive).
    pub fn has_tag(&self, tag: &str) -> bool {
        let needle = tag.trim().to_ascii_lowercase();
        !needle.is_empty() && self.tags.contains(&needle)
    }

    /// Look up a metadata value by exact key.
    pub fn metadata_value(&self, key: &str) -> Option<&str> {
        self.metadata
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, value)| value.as_str())
    }

    /// Confidence with direction applied: positive long, negative short.
    pub fn signed_confidence(&self) -> f64 {
        self.direction.sign() * self.confidence
    }

    /// Whether the signal asks for action at or above `min_confidence`.
    ///
    /// A non-finite threshold never matches. Thresholds below `0.0` behave
    /// like `0.0`; thresholds above `1.0` match nothing.
    pub fn is_actionable(&self, min_confidence: f64) -> bool {
        self.direction.is_actionable()
            && min_confidence.is_finite()
            && self.confidence >= min_confidence.max(0.0)
    }

    /// Age in milliseconds relative to `now_ms`, saturating at zero for
    /// records timestamped in the future (clock skew).
    pub fn age_ms(&self, now_ms: u64) -> u64 {
        now_ms.saturating_sub(self.timestamp_ms)
    }

    /// Whether the record is older than `max_age_ms` at `now_ms`.
    pub fn is_stale(&self, now_ms: u64, max_age_ms: u64) -> bool {
        self.age_ms(now_ms) > max_age_ms
    }

    /// Whether the record concerns `symbol` (case-insensitive).
    pub fn matches_symbol(&self, symbol: &str) -> bool {
        self.symbol.eq_ignore_ascii_case(symbol.trim())
    }

    /// Whether the record came from `strategy_id` (exact, after trimming).
    pub fn matches_strategy(&self, strategy_id: &str) -> bool {
        self.strategy_id == strategy_id.trim()
    }

    /// One-line human-readable summary for logs and CLI output.
    pub fn summary(&self) -> String {
        let price = match self.reference_price {
            Some(value) => format!(" @ {value:.8}"),
            None => String::new(),
        };
        let timeframe = match &self.timeframe {
            Some(value) => format!(" [{value}]"),
            None => String::new(),
        };
        format!(
            "#{} {} {} conf={:.3}{}{} via {}",
            self.id,
            self.symbol,
            self.direction.as_str(),
            self.confidence,
            price,
            timeframe,
            self.strategy_id,
        )
    }

    /// Encode as a single pipe-delimited line for simple file storage.
    ///
    /// Field order: id, timestamp_ms, symbol, strategy_id, direction,
    /// confidence, reference_price (empty if absent), timeframe (empty if
    /// absent), reason, tags (comma-joined), metadata (`key=value` pairs,
    /// semicolon-joined). Backslash, pipe, comma, semicolon, equals, and
    /// newline characters inside values are backslash-escaped.
    pub fn to_line(&self) -> String {
        let price = match self.reference_price {
            Some(value) => value.to_string(),
            None => String::new(),
        };
        let timeframe = self.timeframe.as_deref().unwrap_or("");
        let tags = self
            .tags
            .iter()
            .map(|tag| escape_field(tag))
            .collect::<Vec<String>>()
            .join(",");
        let metadata = self
            .metadata
            .iter()
            .map(|(key, value)| format!("{}={}", escape_field(key), escape_field(value)))
            .collect::<Vec<String>>()
            .join(";");
        [
            self.id.to_string(),
            self.timestamp_ms.to_string(),
            escape_field(&self.symbol),
            escape_field(&self.strategy_id),
            self.direction.as_str().to_string(),
            self.confidence.to_string(),
            price,
            escape_field(timeframe),
            escape_field(&self.reason),
            tags,
            metadata,
        ]
        .join("|")
    }

    /// Decode a line produced by [`SignalRecord::to_line`].
    ///
    /// Returns [`SignalRecordError::MalformedLine`] for short, empty, or
    /// otherwise unparseable input instead of panicking.
    pub fn from_line(line: &str) -> Result<SignalRecord, SignalRecordError> {
        let fields = split_escaped(line.trim_end_matches(['\n', '\r']), '|');
        if fields.len() != 11 {
            return Err(SignalRecordError::MalformedLine);
        }
        let id: u64 = fields[0]
            .parse()
            .map_err(|_| SignalRecordError::MalformedLine)?;
        let timestamp_ms: u64 = fields[1]
            .parse()
            .map_err(|_| SignalRecordError::MalformedLine)?;
        let direction =
            SignalDirection::parse(&fields[4]).ok_or(SignalRecordError::MalformedLine)?;
        let confidence: f64 = fields[5]
            .parse()
            .map_err(|_| SignalRecordError::MalformedLine)?;
        let reference_price = if fields[6].is_empty() {
            None
        } else {
            Some(
                fields[6]
                    .parse::<f64>()
                    .map_err(|_| SignalRecordError::MalformedLine)?,
            )
        };
        let mut record = SignalRecord::new(
            id,
            timestamp_ms,
            &unescape_field(&fields[2]),
            &unescape_field(&fields[3]),
            direction,
            confidence,
            reference_price,
        )
        .map_err(|_| SignalRecordError::MalformedLine)?;
        record = record
            .with_timeframe(&unescape_field(&fields[7]))
            .with_reason(&unescape_field(&fields[8]));
        if !fields[9].is_empty() {
            for tag in split_escaped(&fields[9], ',') {
                record = record
                    .add_tag(&unescape_field(&tag))
                    .map_err(|_| SignalRecordError::MalformedLine)?;
            }
        }
        if !fields[10].is_empty() {
            for pair in split_escaped(&fields[10], ';') {
                let parts = split_escaped(&pair, '=');
                if parts.len() != 2 {
                    return Err(SignalRecordError::MalformedLine);
                }
                record = record
                    .add_metadata(&unescape_field(&parts[0]), &unescape_field(&parts[1]))
                    .map_err(|_| SignalRecordError::MalformedLine)?;
            }
        }
        Ok(record)
    }
}

/// Escape separator and control characters for [`SignalRecord::to_line`].
pub fn escape_field(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '|' => out.push_str("\\|"),
            ',' => out.push_str("\\,"),
            ';' => out.push_str("\\;"),
            '=' => out.push_str("\\="),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

/// Resolve separator escapes left over after nested splitting.
///
/// Only `\\|`, `\\,`, `\\;`, and `\\=` are resolved here; backslash
/// and newline escapes are already resolved by [`split_escaped`].
pub fn unescape_field(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some(other @ ('|' | ',' | ';' | '=')) => out.push(other),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Split on unescaped `separator`, resolving backslash escapes.
///
/// Only escapes for `separator` itself (plus `\\\\`, `\\n`, `\\r`) are
/// resolved; escapes for other separators are preserved so nested fields
/// (tags, metadata) can be split again afterwards. A trailing lone
/// backslash is kept literally. Empty input yields one empty field,
/// matching `str::split` behaviour.
pub fn split_escaped(input: &str, separator: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => current.push('\n'),
                Some('r') => current.push('\r'),
                Some('\\') => current.push('\\'),
                Some(other) if other == separator => current.push(other),
                Some(other) => {
                    current.push('\\');
                    current.push(other);
                }
                None => current.push('\\'),
            }
        } else if ch == separator {
            fields.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    fields.push(current);
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SignalRecord {
        SignalRecord::new(
            7,
            1_700_000_000_000,
            " btcusdt ",
            " momentum-v1 ",
            SignalDirection::Long,
            0.75,
            Some(42_000.5),
        )
        .expect("sample record is valid")
    }

    #[test]
    fn new_normalises_and_validates() {
        let record = sample();
        assert_eq!(record.symbol, "BTCUSDT");
        assert_eq!(record.strategy_id, "momentum-v1");
        assert!(record.matches_symbol("btcusdt"));
        assert!(record.matches_strategy("momentum-v1"));
        assert!((record.signed_confidence() - 0.75).abs() < 1e-9);

        assert_eq!(
            SignalRecord::new(1, 0, "  ", "s", SignalDirection::Long, 0.5, None),
            Err(SignalRecordError::EmptySymbol)
        );
        assert_eq!(
            SignalRecord::new(1, 0, "BTCUSDT", "", SignalDirection::Long, 0.5, None),
            Err(SignalRecordError::EmptyStrategy)
        );
        assert_eq!(
            SignalRecord::new(1, 0, "BTCUSDT", "s", SignalDirection::Long, 1.5, None),
            Err(SignalRecordError::InvalidConfidence)
        );
        assert_eq!(
            SignalRecord::new(1, 0, "BTCUSDT", "s", SignalDirection::Long, f64::NAN, None),
            Err(SignalRecordError::InvalidConfidence)
        );
        assert_eq!(
            SignalRecord::new(1, 0, "BTCUSDT", "s", SignalDirection::Long, 0.5, Some(0.0)),
            Err(SignalRecordError::InvalidReferencePrice)
        );
    }

    #[test]
    fn direction_parse_opposite_and_sign() {
        assert_eq!(SignalDirection::parse(" BUY "), Some(SignalDirection::Long));
        assert_eq!(SignalDirection::parse("sell"), Some(SignalDirection::Short));
        assert_eq!(SignalDirection::parse(""), None);
        assert_eq!(SignalDirection::parse("sideways"), None);
        assert_eq!(SignalDirection::Long.opposite(), SignalDirection::Short);
        assert_eq!(SignalDirection::Hold.opposite(), SignalDirection::Hold);
        assert!((SignalDirection::Short.sign() + 1.0).abs() < 1e-9);
        assert!(!SignalDirection::Hold.is_actionable());
        assert!(SignalDirection::Flat.is_actionable());
    }

    #[test]
    fn tags_metadata_and_actionability() {
        let record = sample()
            .with_timeframe(" 15m ")
            .with_reason(" breakout ")
            .add_tag(" Trend ")
            .expect("tag is valid")
            .add_tag("trend")
            .expect("duplicate tag is ignored")
            .add_metadata("rsi", " 61.2 ")
            .expect("metadata is valid")
            .add_metadata("rsi", "62.0")
            .expect("metadata update is valid");
        assert_eq!(record.tags, vec!["trend".to_string()]);
        assert!(record.has_tag("TREND"));
        assert!(!record.has_tag(""));
        assert_eq!(record.metadata_value("rsi"), Some("62.0"));
        assert_eq!(record.metadata_value("missing"), None);
        assert_eq!(record.timeframe.as_deref(), Some("15m"));
        assert!(record.is_actionable(0.75));
        assert!(!record.is_actionable(0.76));
        assert!(!record.is_actionable(f64::NAN));
        assert_eq!(record.add_tag(" "), Err(SignalRecordError::EmptyTag));
    }

    #[test]
    fn age_and_staleness_saturate() {
        let record = sample();
        assert_eq!(record.age_ms(1_700_000_005_000), 5_000);
        assert_eq!(record.age_ms(1_699_999_999_999), 0);
        assert!(record.is_stale(1_700_000_005_001, 5_000));
        assert!(!record.is_stale(1_700_000_005_000, 5_000));
    }

    #[test]
    fn line_round_trip_with_escapes() {
        let record = sample()
            .with_timeframe("1h")
            .with_reason("cross | over, fast; yes=no\nreally")
            .add_tag("a,b")
            .expect("tag is valid")
            .add_metadata("note", "x|y;z=w")
            .expect("metadata is valid");
        let line = record.to_line();
        assert!(!line.contains('\n'));
        let decoded = SignalRecord::from_line(&line).expect("line decodes");
        assert_eq!(decoded, record);
        assert!(record.summary().contains("BTCUSDT long"));
    }

    #[test]
    fn from_line_rejects_short_and_bad_input() {
        assert_eq!(
            SignalRecord::from_line(""),
            Err(SignalRecordError::MalformedLine)
        );
        assert_eq!(
            SignalRecord::from_line("1|2|BTCUSDT"),
            Err(SignalRecordError::MalformedLine)
        );
        assert_eq!(
            SignalRecord::from_line("x|0|BTCUSDT|s|long|0.5|||||"),
            Err(SignalRecordError::MalformedLine)
        );
        let minimal =
            SignalRecord::from_line("3|100|ethusdt|s1|hold|0|||||").expect("minimal line decodes");
        assert_eq!(minimal.symbol, "ETHUSDT");
        assert_eq!(minimal.reference_price, None);
        assert!(!minimal.is_actionable(0.0));
    }
}
