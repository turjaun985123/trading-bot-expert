//! Manifest render/parse for a 12-month recorded dataset: twelve monthly
//! archive zips (e.g. Binance public archive `BTCUSDT` `15m`, 2025-12
//! through 2026-11) pinned by SHA-256 and candle count. Provenance only;
//! no performance, accuracy, or profit claim.

use std::fmt;

/// Version of the 12-month manifest text format.
pub const MANIFEST12_FORMAT_VERSION: u32 = 1;
/// Number of monthly zips a complete manifest must list.
pub const MONTHS_REQUIRED: usize = 12;
/// Candles per day at a 15-minute interval.
pub const CANDLES_PER_DAY_15M: u64 = 96;

/// One monthly archive zip pinned in the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthlyZipEntry {
    pub year: i32,
    pub month: u32,
    pub file_name: String,
    pub sha256_hex: String,
    pub candle_count: u64,
    pub byte_len: u64,
}

/// A complete 12-month manifest in consecutive calendar order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest12 {
    pub symbol: String,
    pub interval: String,
    pub source: String,
    pub entries: Vec<MonthlyZipEntry>,
}

/// Why a manifest could not be validated, rendered, or parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Manifest12Error {
    EmptyField(&'static str),
    InvalidField {
        field: &'static str,
        reason: &'static str,
    },
    WrongMonthCount(usize),
    NonConsecutiveMonth(usize),
    InvalidSha256(usize),
    CandleCountMismatch {
        year: i32,
        month: u32,
        expected: u64,
        actual: u64,
    },
    Parse {
        line: usize,
        reason: &'static str,
    },
    MissingKey(&'static str),
}

impl fmt::Display for Manifest12Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField(field) => write!(f, "manifest12 field `{field}` is empty"),
            Self::InvalidField { field, reason } => {
                write!(f, "manifest12 field `{field}` is invalid: {reason}")
            }
            Self::WrongMonthCount(n) => write!(f, "manifest12 months {n}, need {MONTHS_REQUIRED}"),
            Self::NonConsecutiveMonth(i) => write!(f, "manifest12 entry {i} is not next month"),
            Self::InvalidSha256(i) => write!(f, "manifest12 entry {i} bad sha256_hex"),
            Self::CandleCountMismatch {
                year,
                month,
                expected,
                actual,
            } => write!(
                f,
                "manifest12 {year:04}-{month:02} expects {expected} candles, got {actual}"
            ),
            Self::Parse { line, reason } => write!(f, "manifest12 line {line}: {reason}"),
            Self::MissingKey(key) => write!(f, "manifest12 missing key `{key}`"),
        }
    }
}

impl std::error::Error for Manifest12Error {}

fn invalid(field: &'static str, reason: &'static str) -> Manifest12Error {
    Manifest12Error::InvalidField { field, reason }
}

/// Days in a calendar month, honouring leap years; `None` if invalid.
pub fn days_in_month(year: i32, month: u32) -> Option<u32> {
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap =
                year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400);
            if leap {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    Some(days)
}

/// Expected 15m candle count for a full calendar month.
pub fn expected_candles_15m(year: i32, month: u32) -> Option<u64> {
    days_in_month(year, month).map(|d| u64::from(d) * CANDLES_PER_DAY_15M)
}

/// Twelve consecutive `(year, month)` pairs from the given month.
pub fn month_sequence(start_year: i32, start_month: u32) -> Option<Vec<(i32, u32)>> {
    if !(1..=12).contains(&start_month) {
        return None;
    }
    let mut out = Vec::with_capacity(MONTHS_REQUIRED);
    let (mut year, mut month) = (start_year, start_month);
    for _ in 0..MONTHS_REQUIRED {
        out.push((year, month));
        if month == 12 {
            year += 1;
            month = 1;
        } else {
            month += 1;
        }
    }
    Some(out)
}

/// True when `text` is exactly 64 hex characters (either case).
pub fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit())
}

fn check_text(field: &'static str, value: &str) -> Result<(), Manifest12Error> {
    if value.trim().is_empty() {
        return Err(Manifest12Error::EmptyField(field));
    }
    if value != value.trim() || value.chars().any(|c| c.is_control() || c == '|') {
        return Err(invalid(field, "whitespace, control, or '|' not allowed"));
    }
    Ok(())
}

impl Manifest12 {
    /// Validates twelve consecutive months, names, checksums, 15m counts.
    pub fn validate(&self) -> Result<(), Manifest12Error> {
        check_text("symbol", &self.symbol)?;
        if !self
            .symbol
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            return Err(invalid("symbol", "must be uppercase ASCII and digits"));
        }
        check_text("interval", &self.interval)?;
        check_text("source", &self.source)?;
        if self.entries.len() != MONTHS_REQUIRED {
            return Err(Manifest12Error::WrongMonthCount(self.entries.len()));
        }
        let first = &self.entries[0];
        let expected = month_sequence(first.year, first.month)
            .ok_or_else(|| invalid("month", "must be in 1..=12"))?;
        for (index, (entry, &(year, month))) in self.entries.iter().zip(&expected).enumerate() {
            if entry.year != year || entry.month != month {
                return Err(Manifest12Error::NonConsecutiveMonth(index));
            }
            check_text("file_name", &entry.file_name)?;
            if entry.file_name.contains('/') || entry.file_name.contains('\\') {
                return Err(invalid("file_name", "must be a bare file name"));
            }
            if !entry.file_name.ends_with(".zip") {
                return Err(invalid("file_name", "must end in .zip"));
            }
            if !is_sha256_hex(&entry.sha256_hex) {
                return Err(Manifest12Error::InvalidSha256(index));
            }
            if entry.candle_count == 0 {
                return Err(invalid("candle_count", "must be positive"));
            }
            if self.interval == "15m" {
                let want = expected_candles_15m(year, month)
                    .ok_or_else(|| invalid("month", "must be in 1..=12"))?;
                if entry.candle_count != want {
                    return Err(Manifest12Error::CandleCountMismatch {
                        year,
                        month,
                        expected: want,
                        actual: entry.candle_count,
                    });
                }
            }
        }
        Ok(())
    }

    /// Total candles across all twelve months.
    pub fn total_candles(&self) -> u64 {
        self.entries.iter().map(|e| e.candle_count).sum()
    }

    /// Entry for a calendar month, if present.
    pub fn entry_for(&self, year: i32, month: u32) -> Option<&MonthlyZipEntry> {
        self.entries
            .iter()
            .find(|e| e.year == year && e.month == month)
    }

    /// True when `actual_hex` matches that month's pinned checksum.
    pub fn checksum_matches(&self, year: i32, month: u32, actual_hex: &str) -> bool {
        is_sha256_hex(actual_hex)
            && self
                .entry_for(year, month)
                .is_some_and(|e| e.sha256_hex.eq_ignore_ascii_case(actual_hex))
    }
}

/// Renders validated deterministic text: header `key=value` lines, then
/// `zip=YYYY-MM|file|sha256|candles|bytes` per month, hashes lowercased.
pub fn render_manifest12(manifest: &Manifest12) -> Result<String, Manifest12Error> {
    manifest.validate()?;
    let mut out = String::from("# trading-bot-expert 12-month recorded dataset manifest\n");
    out.push_str(&format!("format_version={MANIFEST12_FORMAT_VERSION}\n"));
    out.push_str(&format!("symbol={}\n", manifest.symbol));
    out.push_str(&format!("interval={}\n", manifest.interval));
    out.push_str(&format!("source={}\n", manifest.source));
    out.push_str(&format!("month_count={}\n", manifest.entries.len()));
    out.push_str(&format!("total_candles={}\n", manifest.total_candles()));
    for e in &manifest.entries {
        out.push_str(&format!(
            "zip={:04}-{:02}|{}|{}|{}|{}\n",
            e.year,
            e.month,
            e.file_name,
            e.sha256_hex.to_ascii_lowercase(),
            e.candle_count,
            e.byte_len
        ));
    }
    Ok(out)
}

fn parse_zip(line: usize, value: &str) -> Result<MonthlyZipEntry, Manifest12Error> {
    let bad = |reason| Manifest12Error::Parse { line, reason };
    let parts: Vec<&str> = value.split('|').collect();
    if parts.len() != 5 {
        return Err(bad("zip line needs 5 '|'-separated fields"));
    }
    let (year_text, month_text) = parts[0]
        .split_once('-')
        .ok_or_else(|| bad("zip month must look like YYYY-MM"))?;
    let year: i32 = year_text.parse().map_err(|_| bad("bad zip year"))?;
    let month: u32 = month_text.parse().map_err(|_| bad("bad zip month"))?;
    let candle_count: u64 = parts[3].parse().map_err(|_| bad("bad candle_count"))?;
    let byte_len: u64 = parts[4].parse().map_err(|_| bad("bad byte_len"))?;
    Ok(MonthlyZipEntry {
        year,
        month,
        file_name: parts[1].to_string(),
        sha256_hex: parts[2].to_ascii_lowercase(),
        candle_count,
        byte_len,
    })
}

/// Parses [`render_manifest12`] text; comments/blanks ignored, unknown or
/// duplicate keys and disagreeing declared totals are errors.
pub fn parse_manifest12(text: &str) -> Result<Manifest12, Manifest12Error> {
    let mut symbol = None;
    let mut interval = None;
    let mut source = None;
    let mut month_count: Option<usize> = None;
    let mut total_candles: Option<u64> = None;
    let mut entries = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (key, value) = trimmed.split_once('=').ok_or(Manifest12Error::Parse {
            line,
            reason: "expected key=value",
        })?;
        let bad = |reason| Manifest12Error::Parse { line, reason };
        match key {
            "format_version" => {
                let version: u32 = value.parse().map_err(|_| bad("bad format_version"))?;
                if version != MANIFEST12_FORMAT_VERSION {
                    return Err(bad("unsupported format_version"));
                }
            }
            "symbol" | "interval" | "source" => {
                let slot = match key {
                    "symbol" => &mut symbol,
                    "interval" => &mut interval,
                    _ => &mut source,
                };
                if slot.replace(value.to_string()).is_some() {
                    return Err(bad("duplicate header key"));
                }
            }
            "month_count" => month_count = Some(value.parse().map_err(|_| bad("bad month_count"))?),
            "total_candles" => {
                total_candles = Some(value.parse().map_err(|_| bad("bad total_candles"))?);
            }
            "zip" => entries.push(parse_zip(line, value)?),
            _ => return Err(bad("unknown key")),
        }
    }
    let manifest = Manifest12 {
        symbol: symbol.ok_or(Manifest12Error::MissingKey("symbol"))?,
        interval: interval.ok_or(Manifest12Error::MissingKey("interval"))?,
        source: source.ok_or(Manifest12Error::MissingKey("source"))?,
        entries,
    };
    manifest.validate()?;
    if month_count.is_some_and(|n| n != manifest.entries.len()) {
        return Err(invalid("month_count", "disagrees with zip lines"));
    }
    if total_candles.is_some_and(|n| n != manifest.total_candles()) {
        return Err(invalid("total_candles", "disagrees with zip lines"));
    }
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest12 {
        // 2025-12..2026-11 at 15m: 35,040 candles in a non-leap span.
        let entries = month_sequence(2025, 12)
            .unwrap()
            .into_iter()
            .enumerate()
            .map(|(i, (year, month))| MonthlyZipEntry {
                year,
                month,
                file_name: format!("BTCUSDT-15m-{year:04}-{month:02}.zip"),
                sha256_hex: format!("{:02x}", i + 1).repeat(32),
                candle_count: expected_candles_15m(year, month).unwrap(),
                byte_len: 1_000 + i as u64,
            })
            .collect();
        Manifest12 {
            symbol: "BTCUSDT".to_string(),
            interval: "15m".to_string(),
            source: "data.binance.vision public archive".to_string(),
            entries,
        }
    }

    #[test]
    fn calendar_helpers_handle_leap_years_and_wrap() {
        assert_eq!(days_in_month(2026, 2), Some(28));
        assert_eq!(days_in_month(2024, 2), Some(29));
        assert_eq!(days_in_month(2000, 2), Some(29));
        assert_eq!(days_in_month(2100, 2), Some(28));
        assert_eq!(days_in_month(2026, 13), None);
        assert_eq!(expected_candles_15m(2026, 1), Some(31 * 96));
        let seq = month_sequence(2025, 12).unwrap();
        assert_eq!(seq.len(), 12);
        assert_eq!(seq[0], (2025, 12));
        assert_eq!(seq[1], (2026, 1));
        assert_eq!(seq[11], (2026, 11));
        assert_eq!(month_sequence(2026, 0), None);
    }

    #[test]
    fn sample_totals_35040_and_validates() {
        let manifest = sample();
        assert_eq!(manifest.total_candles(), 35_040);
        assert!(manifest.validate().is_ok());
        assert_eq!(manifest.entry_for(2026, 2).unwrap().candle_count, 28 * 96);
        assert!(manifest.entry_for(2026, 12).is_none());
    }

    #[test]
    fn render_parse_round_trips() {
        let manifest = sample();
        let text = render_manifest12(&manifest).unwrap();
        assert!(text.contains("month_count=12\n"));
        assert!(text.contains("total_candles=35040\n"));
        assert!(text.contains("zip=2025-12|BTCUSDT-15m-2025-12.zip|"));
        assert_eq!(parse_manifest12(&text).unwrap(), manifest);
        assert_eq!(render_manifest12(&manifest).unwrap(), text);
    }

    #[test]
    fn rejects_wrong_count_gap_and_bad_checksum() {
        let mut short = sample();
        short.entries.pop();
        assert_eq!(short.validate(), Err(Manifest12Error::WrongMonthCount(11)));
        let mut gap = sample();
        gap.entries[3].month = 5;
        assert_eq!(gap.validate(), Err(Manifest12Error::NonConsecutiveMonth(3)));
        let mut bad_hash = sample();
        bad_hash.entries[0].sha256_hex = "xyz".to_string();
        assert_eq!(bad_hash.validate(), Err(Manifest12Error::InvalidSha256(0)));
    }

    #[test]
    fn rejects_candle_mismatch_and_bad_names() {
        let mut wrong = sample();
        wrong.entries[2].candle_count += 96;
        assert!(matches!(
            wrong.validate(),
            Err(Manifest12Error::CandleCountMismatch {
                year: 2026,
                month: 2,
                ..
            })
        ));
        let mut path = sample();
        path.entries[0].file_name = "data/BTCUSDT-15m-2025-12.zip".to_string();
        assert!(path.validate().is_err());
        let mut lower = sample();
        lower.symbol = "btcusdt".to_string();
        assert!(lower.validate().is_err());
    }

    #[test]
    fn checksum_matches_is_case_insensitive_and_strict() {
        let manifest = sample();
        let pinned = manifest.entries[0].sha256_hex.clone();
        assert!(manifest.checksum_matches(2025, 12, &pinned.to_ascii_uppercase()));
        assert!(!manifest.checksum_matches(2025, 12, &"ff".repeat(32)));
        assert!(!manifest.checksum_matches(2025, 12, "not-a-hash"));
        assert!(!manifest.checksum_matches(2030, 1, &pinned));
    }

    #[test]
    fn parse_rejects_unknown_duplicate_and_tampered_totals() {
        let text = render_manifest12(&sample()).unwrap();
        assert!(parse_manifest12(&format!("{text}extra=1\n")).is_err());
        assert!(parse_manifest12(&format!("{text}symbol=ETHUSDT\n")).is_err());
        let tampered = text.replace("total_candles=35040", "total_candles=1");
        assert!(parse_manifest12(&tampered).is_err());
        let no_symbol = text.replace("symbol=BTCUSDT\n", "");
        assert_eq!(
            parse_manifest12(&no_symbol),
            Err(Manifest12Error::MissingKey("symbol"))
        );
        let bad_version = text.replace("format_version=1", "format_version=2");
        assert!(parse_manifest12(&bad_version).is_err());
    }

    #[test]
    fn parse_ignores_comments_and_blank_lines() {
        let text = render_manifest12(&sample()).unwrap();
        let decorated = format!("# note\n\n{text}\n# end\n");
        assert_eq!(parse_manifest12(&decorated).unwrap(), sample());
    }
}
