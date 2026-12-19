//! Provenance manifest for monthly recorded-data archive files.
//!
//! Step 5 extends the recorded BTCUSDT 15m set to twelve monthly
//! archives from the Binance public archive. One entry per calendar
//! month holds the zip file name and the SHA-256 digest recorded for
//! it. No file I/O and no hashing — callers supply digests they
//! measured, and [`ArchiveManifest::verify_digest`] only compares
//! text. A matching digest says the bytes are the recorded ones; it
//! says nothing about data quality or strategy performance. Text
//! form is one `YYYY-MM <zip-name> <sha256>` line per entry under a
//! comment header; render and parse round-trip. Zip names must be
//! bare file names ending in `-YYYY-MM.zip` for their entry's month
//! (e.g. `BTCUSDT-15m-2025-12.zip`).

use std::fmt;

/// Header comment written as the first line of a rendered manifest.
pub const ARCHIVE_MANIFEST_HEADER: &str = "# trading-bot-expert recorded-data archive manifest v1";

/// Candles in one day of 15-minute bars (24 * 4).
pub const CANDLES_PER_DAY_15M: u64 = 96;

/// Errors from constructing or parsing an [`ArchiveManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveManifestError {
    /// Month text was not `YYYY-MM` with month in 1..=12.
    InvalidMonth(String),
    /// Zip name was not a bare `...-YYYY-MM.zip` name for its month.
    InvalidZipName(String),
    /// Digest was not exactly 64 hexadecimal characters.
    InvalidSha256,
    /// Manifest held no entries; provenance must record something.
    EmptyManifest,
    /// Two entries claimed the same calendar month.
    DuplicateMonth(ArchiveMonth),
    /// A line was neither blank, a comment, nor three fields.
    MalformedLine(String),
    /// No entry exists for the requested month.
    UnknownMonth(ArchiveMonth),
    /// Supplied digest differed from the recorded digest.
    DigestMismatch {
        month: ArchiveMonth,
        recorded: String,
        supplied: String,
    },
}

impl fmt::Display for ArchiveManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMonth(text) => write!(f, "invalid month (want YYYY-MM): {text:?}"),
            Self::InvalidZipName(name) => {
                write!(f, "invalid archive zip name for its month: {name:?}")
            }
            Self::InvalidSha256 => write!(f, "sha256 must be 64 hexadecimal characters"),
            Self::EmptyManifest => write!(f, "archive manifest must hold at least one entry"),
            Self::DuplicateMonth(month) => write!(f, "duplicate archive month: {month}"),
            Self::MalformedLine(line) => write!(f, "malformed manifest line: {line:?}"),
            Self::UnknownMonth(month) => write!(f, "no archive entry for month: {month}"),
            Self::DigestMismatch {
                month,
                recorded,
                supplied,
            } => write!(
                f,
                "sha256 mismatch for {month}: recorded {recorded}, supplied {supplied}"
            ),
        }
    }
}

impl std::error::Error for ArchiveManifestError {}

/// A calendar month, rendered `YYYY-MM`. Ordering is chronological.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArchiveMonth {
    year: u32,
    month: u32,
}

impl ArchiveMonth {
    /// Build a month; year must be in 1970..=9999, month in 1..=12.
    pub fn new(year: u32, month: u32) -> Result<Self, ArchiveManifestError> {
        if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) {
            let text = format!("{year:04}-{month:02}");
            return Err(ArchiveManifestError::InvalidMonth(text));
        }
        Ok(Self { year, month })
    }

    /// Parse strict `YYYY-MM` text (zero-padded, no extra characters).
    pub fn parse(text: &str) -> Result<Self, ArchiveManifestError> {
        let bytes = text.as_bytes();
        let shape_ok = bytes.len() == 7
            && bytes[4] == b'-'
            && bytes
                .iter()
                .enumerate()
                .all(|(i, b)| i == 4 || b.is_ascii_digit());
        if !shape_ok {
            return Err(ArchiveManifestError::InvalidMonth(text.to_string()));
        }
        let invalid = || ArchiveManifestError::InvalidMonth(text.to_string());
        let year: u32 = text[..4].parse().map_err(|_| invalid())?;
        let month: u32 = text[5..].parse().map_err(|_| invalid())?;
        Self::new(year, month)
    }

    /// The following calendar month, rolling over the year.
    pub fn next(&self) -> Self {
        if self.month == 12 {
            Self {
                year: self.year + 1,
                month: 1,
            }
        } else {
            Self {
                year: self.year,
                month: self.month + 1,
            }
        }
    }

    /// Days in this month under the Gregorian calendar.
    pub fn days_in_month(&self) -> u32 {
        match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if is_leap_year(self.year) => 29,
            _ => 28,
        }
    }

    /// Candles a complete month of 15m bars holds (days * 96).
    pub fn expected_candles_15m(&self) -> u64 {
        u64::from(self.days_in_month()) * CANDLES_PER_DAY_15M
    }

    fn ordinal(&self) -> u32 {
        self.year * 12 + (self.month - 1)
    }
}

impl fmt::Display for ArchiveMonth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}", self.year, self.month)
    }
}

fn is_leap_year(year: u32) -> bool {
    year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0)
}

/// Validate a SHA-256 digest as 64 hex characters, returning it
/// normalised to lowercase. Surrounding whitespace is trimmed.
pub fn normalise_sha256_hex(digest: &str) -> Result<String, ArchiveManifestError> {
    let digest = digest.trim();
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ArchiveManifestError::InvalidSha256);
    }
    Ok(digest.to_ascii_lowercase())
}

/// One monthly archive: its month, zip file name, and recorded digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    month: ArchiveMonth,
    zip_name: String,
    sha256: String,
}

impl ArchiveEntry {
    /// Build an entry, validating the zip name against `month` and
    /// normalising the digest to lowercase.
    pub fn new(
        month: ArchiveMonth,
        zip_name: &str,
        sha256: &str,
    ) -> Result<Self, ArchiveManifestError> {
        Ok(Self {
            month,
            zip_name: validate_zip_name(month, zip_name)?,
            sha256: normalise_sha256_hex(sha256)?,
        })
    }

    /// Calendar month this archive covers.
    pub fn month(&self) -> ArchiveMonth {
        self.month
    }

    /// Bare zip file name, e.g. `BTCUSDT-15m-2025-12.zip`.
    pub fn zip_name(&self) -> &str {
        &self.zip_name
    }

    /// Lowercase hex SHA-256 digest recorded for the zip.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

fn validate_zip_name(month: ArchiveMonth, zip_name: &str) -> Result<String, ArchiveManifestError> {
    let name = zip_name.trim();
    let suffix = format!("-{month}.zip");
    let prefix_ok = match name.strip_suffix(&suffix) {
        Some(prefix) => {
            !prefix.is_empty()
                && !prefix.ends_with('-')
                && prefix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        }
        None => false,
    };
    if !prefix_ok {
        return Err(ArchiveManifestError::InvalidZipName(name.to_string()));
    }
    Ok(name.to_string())
}

/// Monthly archive entries, sorted by month with no duplicate months.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveManifest {
    entries: Vec<ArchiveEntry>,
}

impl ArchiveManifest {
    /// Build from entries in any order; they are sorted by month.
    /// An empty set or a repeated month is rejected.
    pub fn new(mut entries: Vec<ArchiveEntry>) -> Result<Self, ArchiveManifestError> {
        if entries.is_empty() {
            return Err(ArchiveManifestError::EmptyManifest);
        }
        entries.sort_by_key(|entry| entry.month);
        for pair in entries.windows(2) {
            if pair[0].month == pair[1].month {
                return Err(ArchiveManifestError::DuplicateMonth(pair[0].month));
            }
        }
        Ok(Self { entries })
    }

    /// Entries in chronological month order.
    pub fn entries(&self) -> &[ArchiveEntry] {
        &self.entries
    }

    /// Entry for `month`, if recorded.
    pub fn entry(&self, month: ArchiveMonth) -> Option<&ArchiveEntry> {
        self.entries.iter().find(|entry| entry.month == month)
    }

    /// True when every month from first to last is present once.
    pub fn is_contiguous(&self) -> bool {
        let first = self.entries[0].month.ordinal();
        let last = self.entries[self.entries.len() - 1].month.ordinal();
        (last - first + 1) as usize == self.entries.len()
    }

    /// Total 15m candles the recorded months would hold if complete:
    /// an expectation for measured row counts, not a measurement.
    pub fn expected_candles_15m(&self) -> u64 {
        self.entries
            .iter()
            .map(|entry| entry.month.expected_candles_15m())
            .sum()
    }

    /// Compare a freshly measured digest for `month`
    /// (case-insensitive) against the recorded one. No file I/O.
    pub fn verify_digest(
        &self,
        month: ArchiveMonth,
        sha256: &str,
    ) -> Result<(), ArchiveManifestError> {
        let entry = self
            .entry(month)
            .ok_or(ArchiveManifestError::UnknownMonth(month))?;
        let supplied = normalise_sha256_hex(sha256)?;
        if supplied != entry.sha256 {
            return Err(ArchiveManifestError::DigestMismatch {
                month,
                recorded: entry.sha256.clone(),
                supplied,
            });
        }
        Ok(())
    }

    /// Render as stable text: header, then one line per entry.
    pub fn render(&self) -> String {
        let mut text = String::from(ARCHIVE_MANIFEST_HEADER);
        text.push('\n');
        for entry in &self.entries {
            text.push_str(&format!(
                "{} {} {}\n",
                entry.month, entry.zip_name, entry.sha256
            ));
        }
        text
    }

    /// Parse text in the form produced by [`ArchiveManifest::render`].
    /// Blank lines and `#` comments are ignored; every other line
    /// must hold exactly `YYYY-MM <zip-name> <sha256>`.
    pub fn parse(text: &str) -> Result<Self, ArchiveManifestError> {
        let mut entries = Vec::new();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() != 3 {
                return Err(ArchiveManifestError::MalformedLine(line.to_string()));
            }
            let month = ArchiveMonth::parse(fields[0])?;
            entries.push(ArchiveEntry::new(month, fields[1], fields[2])?);
        }
        Self::new(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const DIGEST_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    fn entry(year: u32, month: u32, digest: &str) -> ArchiveEntry {
        let archive_month = ArchiveMonth::new(year, month).expect("valid month");
        let zip_name = format!("BTCUSDT-15m-{archive_month}.zip");
        ArchiveEntry::new(archive_month, &zip_name, digest).expect("valid entry")
    }

    fn sample() -> ArchiveManifest {
        // Deliberately unordered: construction must sort by month.
        let entries = vec![
            entry(2026, 2, DIGEST_B),
            entry(2025, 12, DIGEST_A),
            entry(2026, 1, DIGEST_A),
        ];
        ArchiveManifest::new(entries).expect("valid manifest")
    }

    #[test]
    fn render_then_parse_round_trips_sorted() {
        let manifest = sample();
        let text = manifest.render();
        assert!(text.starts_with(ARCHIVE_MANIFEST_HEADER));
        let months: Vec<&str> = text.lines().skip(1).map(|line| &line[..7]).collect();
        assert_eq!(months, ["2025-12", "2026-01", "2026-02"]);
        assert_eq!(ArchiveManifest::parse(&text), Ok(manifest));
    }

    #[test]
    fn month_parse_and_next_rolls_over_year() {
        let dec = ArchiveMonth::parse("2025-12").expect("valid month");
        assert_eq!(dec.to_string(), "2025-12");
        assert_eq!(dec.next().to_string(), "2026-01");
        assert_eq!(dec.next().next().to_string(), "2026-02");
        for bad in [
            "2025-13", "2025-00", "2025-1", "25-12", "2025/12", "abcd-ef",
        ] {
            let parsed = ArchiveMonth::parse(bad);
            assert!(
                matches!(parsed, Err(ArchiveManifestError::InvalidMonth(_))),
                "{bad} must be rejected"
            );
        }
    }

    #[test]
    fn expected_candles_follow_month_lengths() {
        // Dec 2025: 31 days; Feb 2026: 28 days (2026 not a leap year).
        assert_eq!(
            entry(2025, 12, DIGEST_A).month().expected_candles_15m(),
            2_976
        );
        assert_eq!(
            entry(2026, 2, DIGEST_A).month().expected_candles_15m(),
            2_688
        );
        assert_eq!(ArchiveMonth::new(2024, 2).unwrap().days_in_month(), 29);
        assert_eq!(sample().expected_candles_15m(), 2_976 + 2_976 + 2_688);
    }

    #[test]
    fn sha256_and_zip_name_validation() {
        let upper = DIGEST_A.to_ascii_uppercase();
        assert_eq!(normalise_sha256_hex(&upper).unwrap(), DIGEST_A);
        for bad_digest in ["abc".to_string(), "g".repeat(64), format!("{DIGEST_A}0")] {
            assert_eq!(
                normalise_sha256_hex(&bad_digest),
                Err(ArchiveManifestError::InvalidSha256)
            );
        }
        let dec = ArchiveMonth::new(2025, 12).unwrap();
        for bad_name in [
            "BTCUSDT-15m-2026-01.zip",
            "data/BTCUSDT-15m-2025-12.zip",
            "BTCUSDT-15m-2025-12.csv",
            "-2025-12.zip",
            "BTCUSDT 15m-2025-12.zip",
        ] {
            let built = ArchiveEntry::new(dec, bad_name, DIGEST_A);
            assert!(
                matches!(built, Err(ArchiveManifestError::InvalidZipName(_))),
                "{bad_name} must be rejected"
            );
        }
    }

    #[test]
    fn empty_duplicate_and_malformed_are_rejected() {
        assert_eq!(
            ArchiveManifest::new(Vec::new()),
            Err(ArchiveManifestError::EmptyManifest)
        );
        let entries = vec![entry(2025, 12, DIGEST_A), entry(2025, 12, DIGEST_B)];
        let dec = ArchiveMonth::new(2025, 12).unwrap();
        assert_eq!(
            ArchiveManifest::new(entries),
            Err(ArchiveManifestError::DuplicateMonth(dec))
        );
        assert!(matches!(
            ArchiveManifest::parse("2025-12 only-two-fields"),
            Err(ArchiveManifestError::MalformedLine(_))
        ));
        assert_eq!(
            ArchiveManifest::parse("# only a comment\n"),
            Err(ArchiveManifestError::EmptyManifest)
        );
    }

    #[test]
    fn contiguity_and_comment_tolerant_parse() {
        let manifest = sample();
        assert!(manifest.is_contiguous());
        assert_eq!(manifest.entries().len(), 3);
        assert_eq!(manifest.entries()[0].zip_name(), "BTCUSDT-15m-2025-12.zip");
        assert_eq!(manifest.entries()[0].sha256(), DIGEST_A);
        let gapped =
            ArchiveManifest::new(vec![entry(2025, 12, DIGEST_A), entry(2026, 3, DIGEST_B)])
                .expect("valid manifest");
        assert!(!gapped.is_contiguous());
        let text = format!("# note\n\n2025-12 BTCUSDT-15m-2025-12.zip {DIGEST_A}\n");
        let parsed = ArchiveManifest::parse(&text).expect("comments are ignored");
        assert_eq!(parsed.entries().len(), 1);
    }

    #[test]
    fn verify_digest_reports_mismatch_and_unknown_month() {
        let manifest = sample();
        let dec = ArchiveMonth::new(2025, 12).unwrap();
        assert!(manifest
            .verify_digest(dec, &DIGEST_A.to_ascii_uppercase())
            .is_ok());
        assert!(matches!(
            manifest.verify_digest(dec, DIGEST_B),
            Err(ArchiveManifestError::DigestMismatch { month, .. }) if month == dec
        ));
        let march = ArchiveMonth::new(2026, 3).unwrap();
        assert_eq!(
            manifest.verify_digest(march, DIGEST_A),
            Err(ArchiveManifestError::UnknownMonth(march))
        );
        assert_eq!(
            manifest.verify_digest(dec, "short"),
            Err(ArchiveManifestError::InvalidSha256)
        );
    }
}
