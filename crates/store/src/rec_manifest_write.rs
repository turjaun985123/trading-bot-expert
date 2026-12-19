//! Manifest text writer for a recorded candle dataset: a small,
//! deterministic `key=value` file next to a recorded CSV stating symbol,
//! interval, source, candle count, first/last open times, gap count, and
//! the CSV's SHA-256. Validated before writing; parsing is separate.
//! Provenance only -- no performance, accuracy, or profit claim.

use std::fmt;
use std::fs;
use std::path::Path;

/// Version of the manifest text format written by this module.
pub const MANIFEST_FORMAT_VERSION: u32 = 1;

/// Provenance and shape of one recorded candle dataset.
///
/// `symbol` is uppercase alphanumeric (e.g. `BTCUSDT`), `interval` looks
/// like `15m`, `file_name` is a bare `.csv` name, times are open times in
/// epoch milliseconds, `gap_count` counts missing interval slots between
/// first and last candle, and `sha256_hex` hashes the CSV bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedManifest {
    pub symbol: String,
    pub interval: String,
    pub source: String,
    pub file_name: String,
    pub candle_count: u64,
    pub first_open_time_ms: i64,
    pub last_open_time_ms: i64,
    pub gap_count: u64,
    pub sha256_hex: String,
    pub retrieved_at_ms: Option<i64>,
    pub note: Option<String>,
}

/// Why a manifest could not be rendered or written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestWriteError {
    EmptyField(&'static str),
    InvalidField {
        field: &'static str,
        reason: &'static str,
    },
    ZeroCandleCount,
    InconsistentTimeRange,
    InvalidSha256,
    Io(String),
}

impl fmt::Display for ManifestWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField(field) => write!(f, "manifest field `{field}` is empty"),
            Self::InvalidField { field, reason } => {
                write!(f, "manifest field `{field}` is invalid: {reason}")
            }
            Self::ZeroCandleCount => write!(f, "manifest candle_count must be positive"),
            Self::InconsistentTimeRange => write!(
                f,
                "manifest times, candle_count, gap_count, and interval disagree"
            ),
            Self::InvalidSha256 => {
                write!(f, "manifest sha256_hex must be exactly 64 hex characters")
            }
            Self::Io(message) => write!(f, "manifest write failed: {message}"),
        }
    }
}

impl std::error::Error for ManifestWriteError {}

/// Parses an interval such as `15m`, `1h`, `1d`, or `1w` into milliseconds.
///
/// Returns `None` for a zero amount, a missing/unknown unit, or overflow.
pub fn interval_ms(interval: &str) -> Option<i64> {
    if !interval.is_ascii() {
        return None;
    }
    let (digits, unit) = interval.split_at(interval.len().checked_sub(1)?);
    let amount: i64 = digits.parse().ok()?;
    if amount <= 0 {
        return None;
    }
    let unit_ms = match unit {
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        "w" => 604_800_000,
        _ => return None,
    };
    amount.checked_mul(unit_ms)
}

fn invalid(field: &'static str, reason: &'static str) -> ManifestWriteError {
    ManifestWriteError::InvalidField { field, reason }
}

fn check_text(field: &'static str, value: &str) -> Result<(), ManifestWriteError> {
    if value.trim().is_empty() {
        return Err(ManifestWriteError::EmptyField(field));
    }
    if value != value.trim() {
        return Err(invalid(field, "leading or trailing whitespace"));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(invalid(field, "control characters are not representable"));
    }
    Ok(())
}

impl RecordedManifest {
    /// Checks representability and exact time/count/gap/interval agreement:
    /// `last - first == (candle_count - 1 + gap_count) * interval`.
    pub fn validate(&self) -> Result<(), ManifestWriteError> {
        check_text("symbol", &self.symbol)?;
        if !self
            .symbol
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            return Err(invalid(
                "symbol",
                "must be uppercase ASCII letters and digits",
            ));
        }
        check_text("interval", &self.interval)?;
        let step_ms = interval_ms(&self.interval)
            .ok_or_else(|| invalid("interval", "must look like 15m, 1h, 1d, or 1w"))?;
        check_text("source", &self.source)?;
        check_text("file_name", &self.file_name)?;
        if self.file_name.contains('/') || self.file_name.contains('\\') {
            return Err(invalid(
                "file_name",
                "must be a bare file name without directories",
            ));
        }
        if !self.file_name.ends_with(".csv") {
            return Err(invalid("file_name", "must end in .csv"));
        }
        if self.candle_count == 0 {
            return Err(ManifestWriteError::ZeroCandleCount);
        }
        if self.sha256_hex.len() != 64 || !self.sha256_hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(ManifestWriteError::InvalidSha256);
        }
        if let Some(note) = &self.note {
            check_text("note", note)?;
        }
        if self.first_open_time_ms <= 0 || self.last_open_time_ms < self.first_open_time_ms {
            return Err(ManifestWriteError::InconsistentTimeRange);
        }
        if matches!(self.retrieved_at_ms, Some(r) if r <= 0) {
            return Err(invalid("retrieved_at_ms", "must be positive when present"));
        }
        let slot_count = (self.candle_count - 1)
            .checked_add(self.gap_count)
            .ok_or(ManifestWriteError::InconsistentTimeRange)?;
        let slots =
            i64::try_from(slot_count).map_err(|_| ManifestWriteError::InconsistentTimeRange)?;
        let expected_span = slots
            .checked_mul(step_ms)
            .ok_or(ManifestWriteError::InconsistentTimeRange)?;
        if self.last_open_time_ms - self.first_open_time_ms != expected_span {
            return Err(ManifestWriteError::InconsistentTimeRange);
        }
        Ok(())
    }
}

/// Renders a validated manifest as deterministic `key=value` text.
///
/// Keys always appear in the same order, the hash is lowercased, optional
/// fields are omitted when absent, and the text ends with a newline.
pub fn render_manifest(manifest: &RecordedManifest) -> Result<String, ManifestWriteError> {
    manifest.validate()?;
    let mut out = String::new();
    out.push_str("# trading-bot-expert recorded dataset manifest\n");
    out.push_str(&format!("format_version={MANIFEST_FORMAT_VERSION}\n"));
    out.push_str(&format!("symbol={}\n", manifest.symbol));
    out.push_str(&format!("interval={}\n", manifest.interval));
    out.push_str(&format!("source={}\n", manifest.source));
    out.push_str(&format!("file_name={}\n", manifest.file_name));
    out.push_str(&format!("candle_count={}\n", manifest.candle_count));
    out.push_str(&format!(
        "first_open_time_ms={}\n",
        manifest.first_open_time_ms
    ));
    out.push_str(&format!(
        "last_open_time_ms={}\n",
        manifest.last_open_time_ms
    ));
    out.push_str(&format!("gap_count={}\n", manifest.gap_count));
    out.push_str(&format!(
        "sha256_hex={}\n",
        manifest.sha256_hex.to_ascii_lowercase()
    ));
    if let Some(retrieved) = manifest.retrieved_at_ms {
        out.push_str(&format!("retrieved_at_ms={retrieved}\n"));
    }
    if let Some(note) = &manifest.note {
        out.push_str(&format!("note={note}\n"));
    }
    Ok(out)
}

/// Validates, renders, and writes a manifest to `path`.
///
/// Parent directories are created when missing. Returns the number of
/// bytes written. An invalid manifest writes nothing.
pub fn write_manifest(
    path: &Path,
    manifest: &RecordedManifest,
) -> Result<usize, ManifestWriteError> {
    let text = render_manifest(manifest)?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| ManifestWriteError::Io(e.to_string()))?;
    }
    fs::write(path, &text).map_err(|e| ManifestWriteError::Io(e.to_string()))?;
    Ok(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> RecordedManifest {
        // 8,736 candles at 15m with no gaps spans 8,735 intervals.
        let first = 1_788_220_800_000_i64;
        RecordedManifest {
            symbol: "BTCUSDT".to_string(),
            interval: "15m".to_string(),
            source: "data.binance.vision public archive".to_string(),
            file_name: "btcusdt_15m_recorded.csv".to_string(),
            candle_count: 8_736,
            first_open_time_ms: first,
            last_open_time_ms: first + 8_735 * 900_000,
            gap_count: 0,
            sha256_hex: "AB".repeat(32),
            retrieved_at_ms: Some(1_796_000_000_000),
            note: Some("recorded data; measured results only".to_string()),
        }
    }

    #[test]
    fn renders_deterministic_text_with_lowercased_hash() {
        let text = render_manifest(&sample()).unwrap();
        assert!(text.starts_with("# trading-bot-expert recorded dataset manifest\n"));
        assert!(text.contains("format_version=1\n"));
        assert!(text.contains("symbol=BTCUSDT\n"));
        assert!(text.contains("candle_count=8736\n"));
        assert!(text.contains(&format!("sha256_hex={}\n", "ab".repeat(32))));
        assert!(text.ends_with('\n'));
        assert_eq!(text, render_manifest(&sample()).unwrap());
    }

    #[test]
    fn omits_absent_optional_fields() {
        let mut manifest = sample();
        manifest.retrieved_at_ms = None;
        manifest.note = None;
        let text = render_manifest(&manifest).unwrap();
        assert!(!text.contains("retrieved_at_ms="));
        assert!(!text.contains("note="));
    }

    #[test]
    fn rejects_empty_and_malformed_fields() {
        let mut manifest = sample();
        manifest.symbol = "btcusdt".to_string();
        assert!(matches!(
            manifest.validate(),
            Err(ManifestWriteError::InvalidField {
                field: "symbol",
                ..
            })
        ));
        let mut manifest = sample();
        manifest.source = "  ".to_string();
        assert_eq!(
            manifest.validate(),
            Err(ManifestWriteError::EmptyField("source"))
        );
        let mut manifest = sample();
        manifest.file_name = "data/btcusdt_15m_recorded.csv".to_string();
        assert!(manifest.validate().is_err());
        let mut manifest = sample();
        manifest.note = Some("two\nlines".to_string());
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn rejects_bad_hash_and_zero_count() {
        let mut manifest = sample();
        manifest.sha256_hex = "abc123".to_string();
        assert_eq!(manifest.validate(), Err(ManifestWriteError::InvalidSha256));
        let mut manifest = sample();
        manifest.candle_count = 0;
        assert_eq!(
            manifest.validate(),
            Err(ManifestWriteError::ZeroCandleCount)
        );
    }

    #[test]
    fn time_range_must_match_count_gaps_and_interval() {
        let mut manifest = sample();
        manifest.last_open_time_ms += 900_000;
        assert_eq!(
            manifest.validate(),
            Err(ManifestWriteError::InconsistentTimeRange)
        );
        // Declaring that extra slot as a gap makes it consistent again.
        manifest.gap_count = 1;
        assert!(manifest.validate().is_ok());
    }

    #[test]
    fn interval_parsing_covers_units_and_rejects_junk() {
        assert_eq!(interval_ms("15m"), Some(900_000));
        assert_eq!(interval_ms("1h"), Some(3_600_000));
        assert_eq!(interval_ms("1d"), Some(86_400_000));
        assert_eq!(interval_ms("1w"), Some(604_800_000));
        assert_eq!(interval_ms("0m"), None);
        assert_eq!(interval_ms("15x"), None);
        assert_eq!(interval_ms("m"), None);
        assert_eq!(interval_ms(""), None);
    }

    #[test]
    fn write_manifest_creates_parents_and_round_trips() {
        let dir =
            std::env::temp_dir().join(format!("rec_manifest_write_test_{}", std::process::id()));
        let path = dir.join("nested").join("btcusdt_15m_recorded.manifest");
        let written = write_manifest(&path, &sample()).unwrap();
        let on_disk = fs::read_to_string(&path).unwrap();
        assert_eq!(written, on_disk.len());
        assert_eq!(on_disk, render_manifest(&sample()).unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_manifest_writes_nothing() {
        let path = std::env::temp_dir().join(format!(
            "rec_manifest_write_invalid_{}.manifest",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        let mut manifest = sample();
        manifest.sha256_hex = "not-a-hash".to_string();
        assert!(write_manifest(&path, &manifest).is_err());
        assert!(!path.exists());
    }
}
