//! Source manifest for a recorded market-data file.
//!
//! Records source, covered period, row count, and SHA-256 digest of a
//! recorded dataset file. Provenance only: no claim about data quality
//! or strategy performance, and no file I/O — callers supply the row
//! count and digest they measured. Text form is a stable `key=value`
//! listing under a comment header; render and parse round-trip.

use std::fmt;

/// Header comment written as the first line of a rendered manifest.
pub const MANIFEST_HEADER: &str = "# trading-bot-expert recorded-data source manifest v1";

/// Errors from constructing or parsing a [`SourceManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// Source was empty or contained a newline or `=`.
    InvalidSource,
    /// Period end was not after period start.
    InvalidPeriod { start_ms: i64, end_ms: i64 },
    /// Row count was zero; a recorded dataset must hold data.
    InvalidRows,
    /// Digest was not exactly 64 hexadecimal characters.
    InvalidSha256,
    /// A required `key=value` field was absent when parsing.
    MissingField(&'static str),
    /// A field appeared more than once when parsing.
    DuplicateField(String),
    /// A field name was not recognised when parsing.
    UnknownField(String),
    /// A line was neither blank, a comment, nor `key=value`.
    MalformedLine(String),
    /// A numeric field could not be parsed.
    InvalidNumber { field: &'static str, value: String },
    /// Supplied measurements did not match the recorded manifest.
    Mismatch {
        field: &'static str,
        recorded: String,
        supplied: String,
    },
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSource => write!(f, "source must be non-empty, no newline or '='"),
            Self::InvalidPeriod { start_ms, end_ms } => {
                write!(f, "period end ({end_ms}) must be after start ({start_ms})")
            }
            Self::InvalidRows => write!(f, "row count must be greater than zero"),
            Self::InvalidSha256 => write!(f, "sha256 must be 64 hexadecimal characters"),
            Self::MissingField(field) => write!(f, "missing required field: {field}"),
            Self::DuplicateField(field) => write!(f, "duplicate field: {field}"),
            Self::UnknownField(field) => write!(f, "unknown field: {field}"),
            Self::MalformedLine(line) => write!(f, "malformed manifest line: {line:?}"),
            Self::InvalidNumber { field, value } => {
                write!(f, "field {field} is not a valid number: {value:?}")
            }
            Self::Mismatch {
                field,
                recorded,
                supplied,
            } => write!(
                f,
                "manifest mismatch on {field}: recorded {recorded}, supplied {supplied}"
            ),
        }
    }
}

impl std::error::Error for ManifestError {}

/// Provenance record for one recorded dataset file. Timestamps are
/// milliseconds since the Unix epoch (UTC); the end must be after the start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceManifest {
    source: String,
    period_start_ms: i64,
    period_end_ms: i64,
    rows: u64,
    sha256: String,
}

impl SourceManifest {
    /// Build a manifest, validating every field. The digest is
    /// normalised to lowercase; the source is trimmed and must contain
    /// no newline or `=` so the rendered form stays parseable.
    pub fn new(
        source: &str,
        period_start_ms: i64,
        period_end_ms: i64,
        rows: u64,
        sha256: &str,
    ) -> Result<Self, ManifestError> {
        let source = source.trim();
        if source.is_empty() || source.contains(['\n', '\r', '=']) {
            return Err(ManifestError::InvalidSource);
        }
        if period_end_ms <= period_start_ms {
            return Err(ManifestError::InvalidPeriod {
                start_ms: period_start_ms,
                end_ms: period_end_ms,
            });
        }
        if rows == 0 {
            return Err(ManifestError::InvalidRows);
        }
        Ok(Self {
            source: source.to_string(),
            period_start_ms,
            period_end_ms,
            rows,
            sha256: normalise_sha256(sha256)?,
        })
    }

    /// Where the data came from, e.g. a public archive URL or description.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Start of the covered period, ms since the Unix epoch.
    pub fn period_start_ms(&self) -> i64 {
        self.period_start_ms
    }

    /// End of the covered period, ms since the Unix epoch.
    pub fn period_end_ms(&self) -> i64 {
        self.period_end_ms
    }

    /// Number of data rows (candles) recorded for the file.
    pub fn rows(&self) -> u64 {
        self.rows
    }

    /// Lowercase hex SHA-256 digest recorded for the file.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// Length of the covered period in milliseconds.
    pub fn period_len_ms(&self) -> i64 {
        self.period_end_ms - self.period_start_ms
    }

    /// Compare freshly measured `rows` and `sha256` (case-insensitive)
    /// against this manifest. No file I/O is performed.
    pub fn verify_against(&self, rows: u64, sha256: &str) -> Result<(), ManifestError> {
        if rows != self.rows {
            return Err(ManifestError::Mismatch {
                field: "rows",
                recorded: self.rows.to_string(),
                supplied: rows.to_string(),
            });
        }
        let supplied = normalise_sha256(sha256)?;
        if supplied != self.sha256 {
            return Err(ManifestError::Mismatch {
                field: "sha256",
                recorded: self.sha256.clone(),
                supplied,
            });
        }
        Ok(())
    }

    /// Render as stable `key=value` text with a header line.
    pub fn render(&self) -> String {
        format!(
            "{MANIFEST_HEADER}\nsource={}\nperiod_start_ms={}\nperiod_end_ms={}\nrows={}\nsha256={}\n",
            self.source, self.period_start_ms, self.period_end_ms, self.rows, self.sha256
        )
    }

    /// Parse text in the form produced by [`SourceManifest::render`].
    /// Blank lines and `#` comments are ignored; every field must appear
    /// exactly once and unknown fields are rejected.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let mut source: Option<String> = None;
        let mut period_start_ms: Option<i64> = None;
        let mut period_end_ms: Option<i64> = None;
        let mut rows: Option<u64> = None;
        let mut sha256: Option<String> = None;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(ManifestError::MalformedLine(line.to_string()));
            };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "source" => set_once(&mut source, key, value.to_string())?,
                "period_start_ms" => set_once(
                    &mut period_start_ms,
                    key,
                    parse_i64("period_start_ms", value)?,
                )?,
                "period_end_ms" => {
                    set_once(&mut period_end_ms, key, parse_i64("period_end_ms", value)?)?
                }
                "rows" => set_once(&mut rows, key, parse_u64("rows", value)?)?,
                "sha256" => set_once(&mut sha256, key, value.to_string())?,
                other => return Err(ManifestError::UnknownField(other.to_string())),
            }
        }
        Self::new(
            source
                .as_deref()
                .ok_or(ManifestError::MissingField("source"))?,
            period_start_ms.ok_or(ManifestError::MissingField("period_start_ms"))?,
            period_end_ms.ok_or(ManifestError::MissingField("period_end_ms"))?,
            rows.ok_or(ManifestError::MissingField("rows"))?,
            sha256
                .as_deref()
                .ok_or(ManifestError::MissingField("sha256"))?,
        )
    }
}

fn normalise_sha256(digest: &str) -> Result<String, ManifestError> {
    let digest = digest.trim();
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ManifestError::InvalidSha256);
    }
    Ok(digest.to_ascii_lowercase())
}

fn set_once<T>(slot: &mut Option<T>, key: &str, value: T) -> Result<(), ManifestError> {
    if slot.is_some() {
        return Err(ManifestError::DuplicateField(key.to_string()));
    }
    *slot = Some(value);
    Ok(())
}

fn parse_i64(field: &'static str, value: &str) -> Result<i64, ManifestError> {
    value.parse().map_err(|_| ManifestError::InvalidNumber {
        field,
        value: value.to_string(),
    })
}

fn parse_u64(field: &'static str, value: &str) -> Result<u64, ManifestError> {
    value.parse().map_err(|_| ManifestError::InvalidNumber {
        field,
        value: value.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn sample() -> SourceManifest {
        SourceManifest::new(
            "data.binance.vision public archive, BTCUSDT 15m",
            1_788_220_800_000,
            1_796_083_200_000,
            8_736,
            DIGEST,
        )
        .expect("sample manifest is valid")
    }

    #[test]
    fn render_then_parse_round_trips() {
        let manifest = sample();
        assert_eq!(SourceManifest::parse(&manifest.render()), Ok(manifest));
    }

    #[test]
    fn render_is_stable_and_complete() {
        let text = sample().render();
        assert!(text.starts_with(MANIFEST_HEADER));
        assert!(text.contains("rows=8736\n"));
        assert!(text.contains(&format!("sha256={DIGEST}\n")));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn digest_is_normalised_to_lowercase() {
        let upper = DIGEST.to_ascii_uppercase();
        let manifest =
            SourceManifest::new("archive", 0, 900_000, 1, &upper).expect("uppercase hex is valid");
        assert_eq!(manifest.sha256(), DIGEST);
        assert!(manifest.verify_against(1, &upper).is_ok());
    }

    #[test]
    fn invalid_fields_are_rejected() {
        let blank = SourceManifest::new("  ", 0, 1, 1, DIGEST);
        assert_eq!(blank, Err(ManifestError::InvalidSource));
        assert_eq!(
            SourceManifest::new("a=b", 0, 1, 1, DIGEST),
            Err(ManifestError::InvalidSource)
        );
        assert!(matches!(
            SourceManifest::new("archive", 10, 10, 1, DIGEST),
            Err(ManifestError::InvalidPeriod { .. })
        ));
        let no_rows = SourceManifest::new("archive", 0, 1, 0, DIGEST);
        assert_eq!(no_rows, Err(ManifestError::InvalidRows));
        let short = SourceManifest::new("archive", 0, 1, 1, "abc");
        assert_eq!(short, Err(ManifestError::InvalidSha256));
        let non_hex = "g".repeat(64);
        assert_eq!(
            SourceManifest::new("archive", 0, 1, 1, &non_hex),
            Err(ManifestError::InvalidSha256)
        );
    }

    #[test]
    fn parse_ignores_comments_and_blank_lines() {
        let text = format!(
            "# note\n\nsource=archive\nperiod_start_ms=0\nperiod_end_ms=900000\nrows=1\nsha256={DIGEST}\n"
        );
        let manifest = SourceManifest::parse(&text).expect("comments are ignored");
        assert_eq!(manifest.rows(), 1);
        assert_eq!(manifest.period_len_ms(), 900_000);
    }

    #[test]
    fn parse_rejects_missing_duplicate_unknown_and_malformed() {
        let missing = "source=archive\nperiod_start_ms=0\nperiod_end_ms=1\nrows=1\n";
        assert_eq!(
            SourceManifest::parse(missing),
            Err(ManifestError::MissingField("sha256"))
        );
        let duplicate = format!("{}rows=9\n", sample().render());
        assert_eq!(
            SourceManifest::parse(&duplicate),
            Err(ManifestError::DuplicateField("rows".to_string()))
        );
        let unknown = format!("{}symbol=BTCUSDT\n", sample().render());
        assert_eq!(
            SourceManifest::parse(&unknown),
            Err(ManifestError::UnknownField("symbol".to_string()))
        );
        let malformed = SourceManifest::parse("not a field");
        assert!(matches!(malformed, Err(ManifestError::MalformedLine(_))));
        let bad_number = sample().render().replace("rows=8736", "rows=many");
        assert!(matches!(
            SourceManifest::parse(&bad_number),
            Err(ManifestError::InvalidNumber { field: "rows", .. })
        ));
    }

    #[test]
    fn verify_against_reports_the_differing_field() {
        let manifest = sample();
        assert!(manifest.verify_against(8_736, DIGEST).is_ok());
        assert!(matches!(
            manifest.verify_against(8_735, DIGEST),
            Err(ManifestError::Mismatch { field: "rows", .. })
        ));
        let other = "f".repeat(64);
        assert!(matches!(
            manifest.verify_against(8_736, &other),
            Err(ManifestError::Mismatch {
                field: "sha256",
                ..
            })
        ));
        assert_eq!(
            manifest.verify_against(8_736, "short"),
            Err(ManifestError::InvalidSha256)
        );
    }
}
