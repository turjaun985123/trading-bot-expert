//! Dataset hash records and mismatch reporting.
//!
//! A recorded dataset (e.g. the extended BTCUSDT 15m candle file used by
//! the Step 5 walk-forward comparison) should travel with a record of
//! exactly which bytes a run consumed: identity, interval, range,
//! row/byte counts, digest algorithm, and digest. [`DatasetHashRecord`]
//! is that model; [`compare_records`] / [`compare_digest`] produce a
//! [`MismatchReport`] naming every differing field, so a swapped or
//! truncated file is diagnosable from the log. Records serialise to one
//! pipe-separated line for a manifest beside the data.
//!
//! Honest limits: this module models and compares digests, it does not
//! compute them. A matching digest only proves the bytes are the recorded
//! bytes — nothing about price correctness or any strategy result.
//! Strength is the caller's algorithm; FNV-1a is a corruption check, not
//! a cryptographic guarantee.

use std::fmt;
use std::fmt::Write as _;

/// Digest algorithm named by a record; a bare hex string is ambiguous
/// and cross-algorithm comparison is meaningless.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlgorithm {
    Sha256,
    Sha512,
    // FNV-1a: corruption detection only, not cryptographic.
    Fnv1a64,
}

impl HashAlgorithm {
    /// Stable label used in serialised records and reports.
    pub fn label(self) -> &'static str {
        match self {
            HashAlgorithm::Sha256 => "sha256",
            HashAlgorithm::Sha512 => "sha512",
            HashAlgorithm::Fnv1a64 => "fnv1a64",
        }
    }

    /// Parse a [`HashAlgorithm::label`] value (case-insensitive).
    pub fn from_label(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "sha256" => Some(HashAlgorithm::Sha256),
            "sha512" => Some(HashAlgorithm::Sha512),
            "fnv1a64" => Some(HashAlgorithm::Fnv1a64),
            _ => None,
        }
    }

    /// Hex characters a digest of this algorithm must have.
    pub fn hex_len(self) -> usize {
        match self {
            HashAlgorithm::Sha256 => 64,
            HashAlgorithm::Sha512 => 128,
            HashAlgorithm::Fnv1a64 => 16,
        }
    }
}

impl fmt::Display for HashAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Why a [`DatasetHashRecord`] failed validation or parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashRecordError {
    BadTextField {
        field: &'static str,
    },
    BadInterval {
        interval_ms: i64,
    },
    BadRange {
        first_ms: i64,
        last_ms: i64,
    },
    EmptyDataset,
    BadDigest {
        algorithm: HashAlgorithm,
        digest_hex: String,
    },
    BadLine {
        reason: &'static str,
    },
}

impl fmt::Display for HashRecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HashRecordError::BadTextField { field } => {
                write!(f, "field {field} is empty or unserialisable")
            }
            HashRecordError::BadInterval { interval_ms } => {
                write!(f, "interval_ms {interval_ms} is not positive")
            }
            HashRecordError::BadRange { first_ms, last_ms } => {
                write!(f, "range {first_ms}..{last_ms} is inverted")
            }
            HashRecordError::EmptyDataset => write!(f, "hash record has zero rows"),
            HashRecordError::BadDigest {
                algorithm,
                digest_hex,
            } => write!(
                f,
                "digest {digest_hex:?} is not {} hex chars for {algorithm}",
                algorithm.hex_len()
            ),
            HashRecordError::BadLine { reason } => {
                write!(f, "cannot parse hash record line: {reason}")
            }
        }
    }
}

impl std::error::Error for HashRecordError {}

/// Normalise a digest: trim, drop optional `0x`/`0X`, lowercase.
/// `None` if empty or non-hex.
fn normalize_digest(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let body = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(body.to_ascii_lowercase())
}

fn check_text(field: &'static str, value: &str) -> Result<String, HashRecordError> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.contains('|') || trimmed.contains('\n') {
        return Err(HashRecordError::BadTextField { field });
    }
    Ok(trimmed.to_string())
}

/// One recorded dataset's identity plus the digest of its bytes.
/// Build with a struct literal, then call
/// [`DatasetHashRecord::validated`] before trusting or storing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetHashRecord {
    pub dataset: String,  // label, e.g. file name
    pub symbol: String,   // e.g. BTCUSDT
    pub interval_ms: i64, // bar spacing (900_000 for 15m)
    pub first_ms: i64,    // first bar open time, epoch ms
    pub last_ms: i64,     // last bar open time, epoch ms
    pub rows: u64,        // data rows, header excluded
    pub byte_len: u64,    // exact byte length of hashed file
    pub algorithm: HashAlgorithm,
    pub digest_hex: String,  // normalised lowercase hex digest
    pub source: String,      // provenance, e.g. archive name
    pub recorded_at_ms: i64, // when this record was written
}

impl DatasetHashRecord {
    /// Validate and normalise: text fields trimmed, digest lowercased
    /// and required to be hex of the algorithm's exact length.
    pub fn validated(mut self) -> Result<Self, HashRecordError> {
        if self.interval_ms <= 0 {
            return Err(HashRecordError::BadInterval {
                interval_ms: self.interval_ms,
            });
        }
        if self.first_ms > self.last_ms {
            return Err(HashRecordError::BadRange {
                first_ms: self.first_ms,
                last_ms: self.last_ms,
            });
        }
        if self.rows == 0 {
            return Err(HashRecordError::EmptyDataset);
        }
        self.digest_hex = normalize_digest(&self.digest_hex)
            .filter(|d| d.len() == self.algorithm.hex_len())
            .ok_or_else(|| HashRecordError::BadDigest {
                algorithm: self.algorithm,
                digest_hex: self.digest_hex.trim().to_string(),
            })?;
        self.dataset = check_text("dataset", &self.dataset)?;
        self.symbol = check_text("symbol", &self.symbol)?;
        self.source = check_text("source", &self.source)?;
        Ok(self)
    }

    /// First 16 hex characters of the digest, for compact log lines.
    pub fn digest_short(&self) -> &str {
        &self.digest_hex[..16.min(self.digest_hex.len())]
    }

    /// Whether `actual_hex` (any case, optional `0x`) is this digest.
    /// Malformed input never matches.
    pub fn matches_digest(&self, actual_hex: &str) -> bool {
        normalize_digest(actual_hex).is_some_and(|d| d == self.digest_hex)
    }

    /// Serialise to one pipe-separated line (no trailing newline).
    pub fn to_line(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.dataset,
            self.symbol,
            self.interval_ms,
            self.first_ms,
            self.last_ms,
            self.rows,
            self.byte_len,
            self.algorithm.label(),
            self.digest_hex,
            self.source,
            self.recorded_at_ms,
        )
    }

    /// Parse a line produced by [`DatasetHashRecord::to_line`].
    pub fn from_line(line: &str) -> Result<Self, HashRecordError> {
        let parts: Vec<&str> = line.trim().split('|').collect();
        if parts.len() != 11 {
            return Err(HashRecordError::BadLine {
                reason: "expected 11 pipe-separated fields",
            });
        }
        let bad = |reason| HashRecordError::BadLine { reason };
        let i64_at = |i: usize| parts[i].parse::<i64>().map_err(|_| bad("bad integer"));
        let u64_at = |i: usize| parts[i].parse::<u64>().map_err(|_| bad("bad count"));
        let algorithm =
            HashAlgorithm::from_label(parts[7]).ok_or_else(|| bad("unknown algorithm label"))?;
        DatasetHashRecord {
            dataset: parts[0].to_string(),
            symbol: parts[1].to_string(),
            interval_ms: i64_at(2)?,
            first_ms: i64_at(3)?,
            last_ms: i64_at(4)?,
            rows: u64_at(5)?,
            byte_len: u64_at(6)?,
            algorithm,
            digest_hex: parts[8].to_string(),
            source: parts[9].to_string(),
            recorded_at_ms: i64_at(10)?,
        }
        .validated()
    }
}

/// A single field that differed between expected and actual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldMismatch {
    pub field: &'static str, // e.g. "digest_hex" or "rows"
    pub expected: String,    // rendered for display
    pub actual: String,      // rendered for display
}

impl fmt::Display for FieldMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: expected {}, actual {}",
            self.field, self.expected, self.actual
        )
    }
}

/// Outcome of comparing an expected record against what was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MismatchReport {
    pub dataset: String,                // label from the expected record
    pub checked_fields: usize,          // how many fields were compared
    pub mismatches: Vec<FieldMismatch>, // empty means match
}

impl MismatchReport {
    /// Whether every checked field matched.
    pub fn is_match(&self) -> bool {
        self.mismatches.is_empty()
    }

    /// `MATCH` or `MISMATCH`, for log lines.
    pub fn verdict_label(&self) -> &'static str {
        if self.is_match() {
            "MATCH"
        } else {
            "MISMATCH"
        }
    }

    /// Whether the digest itself differed (strongest signal the bytes
    /// are not the recorded bytes).
    pub fn has_digest_mismatch(&self) -> bool {
        self.mismatches.iter().any(|m| m.field == "digest_hex")
    }

    /// One-line summary naming the differing fields.
    pub fn summary_line(&self) -> String {
        if self.is_match() {
            return format!(
                "{}: MATCH ({} fields checked)",
                self.dataset, self.checked_fields
            );
        }
        let fields: Vec<&str> = self.mismatches.iter().map(|m| m.field).collect();
        format!(
            "{}: MISMATCH ({} of {} fields: {})",
            self.dataset,
            self.mismatches.len(),
            self.checked_fields,
            fields.join(", ")
        )
    }

    /// Stable multi-line rendering: summary, then one indented line per
    /// mismatch with expected and actual values.
    pub fn render(&self) -> String {
        let mut out = self.summary_line();
        out.push('\n');
        for mismatch in &self.mismatches {
            let _ = writeln!(out, "  {mismatch}");
        }
        out
    }
}

fn push_if_diff<T: PartialEq + fmt::Display>(
    out: &mut Vec<FieldMismatch>,
    field: &'static str,
    expected: &T,
    actual: &T,
) {
    if expected != actual {
        out.push(FieldMismatch {
            field,
            expected: expected.to_string(),
            actual: actual.to_string(),
        });
    }
}

/// Compare two records field by field. Identity/content fields are
/// checked (dataset, symbol, interval, range, rows, byte length,
/// algorithm, digest); `source` and `recorded_at_ms` are provenance, not
/// identity — the same bytes re-recorded from a mirror still match.
pub fn compare_records(expected: &DatasetHashRecord, actual: &DatasetHashRecord) -> MismatchReport {
    let mut m = Vec::new();
    push_if_diff(&mut m, "dataset", &expected.dataset, &actual.dataset);
    push_if_diff(&mut m, "symbol", &expected.symbol, &actual.symbol);
    push_if_diff(
        &mut m,
        "interval_ms",
        &expected.interval_ms,
        &actual.interval_ms,
    );
    push_if_diff(&mut m, "first_ms", &expected.first_ms, &actual.first_ms);
    push_if_diff(&mut m, "last_ms", &expected.last_ms, &actual.last_ms);
    push_if_diff(&mut m, "rows", &expected.rows, &actual.rows);
    push_if_diff(&mut m, "byte_len", &expected.byte_len, &actual.byte_len);
    push_if_diff(&mut m, "algorithm", &expected.algorithm, &actual.algorithm);
    push_if_diff(
        &mut m,
        "digest_hex",
        &expected.digest_hex,
        &actual.digest_hex,
    );
    MismatchReport {
        dataset: expected.dataset.clone(),
        checked_fields: 9,
        mismatches: m,
    }
}

/// Quick check of a freshly hashed file against its record: digest and,
/// when known, byte length. Malformed `actual_hex` is reported as a
/// digest mismatch showing the raw input, never silently as a match.
pub fn compare_digest(
    expected: &DatasetHashRecord,
    actual_hex: &str,
    actual_byte_len: Option<u64>,
) -> MismatchReport {
    let mut mismatches = Vec::new();
    let mut checked_fields = 1;
    if !expected.matches_digest(actual_hex) {
        mismatches.push(FieldMismatch {
            field: "digest_hex",
            expected: expected.digest_hex.clone(),
            actual: actual_hex.trim().to_string(),
        });
    }
    if let Some(byte_len) = actual_byte_len {
        checked_fields += 1;
        push_if_diff(&mut mismatches, "byte_len", &expected.byte_len, &byte_len);
    }
    MismatchReport {
        dataset: expected.dataset.clone(),
        checked_fields,
        mismatches,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M15: i64 = 900_000;
    const FIRST_MS: i64 = 1_764_547_200_000; // 2025-12-01T00:00:00Z

    fn record() -> DatasetHashRecord {
        // 35,040 bars = 365 days of 15m bars.
        DatasetHashRecord {
            dataset: "btcusdt_15m_2025-12_2026-11.csv".to_string(),
            symbol: "BTCUSDT".to_string(),
            interval_ms: M15,
            first_ms: FIRST_MS,
            last_ms: FIRST_MS + 35_039 * M15,
            rows: 35_040,
            byte_len: 4_200_000,
            algorithm: HashAlgorithm::Sha256,
            digest_hex: "AB".repeat(32),
            source: "binance-public-archive".to_string(),
            recorded_at_ms: FIRST_MS,
        }
        .validated()
        .expect("valid record")
    }

    #[test]
    fn validation_normalises_digest_and_matches() {
        let rec = record();
        assert_eq!(rec.digest_hex, "ab".repeat(32));
        assert_eq!(rec.digest_short(), "abababababababab");
        assert!(rec.matches_digest(&format!(" 0x{} ", "AB".repeat(32))));
        assert!(!rec.matches_digest("not-hex"));
        assert!(!rec.matches_digest(&"cd".repeat(32)));
    }

    #[test]
    fn validation_rejects_bad_inputs() {
        let mut bad = record();
        bad.digest_hex = "abcd".to_string();
        assert!(matches!(
            bad.validated(),
            Err(HashRecordError::BadDigest { .. })
        ));
        let mut bad = record();
        bad.last_ms = bad.first_ms - M15;
        assert!(matches!(
            bad.validated(),
            Err(HashRecordError::BadRange { .. })
        ));
        let mut bad = record();
        bad.rows = 0;
        assert_eq!(bad.validated(), Err(HashRecordError::EmptyDataset));
        let mut bad = record();
        bad.dataset = "d|csv".to_string();
        assert!(matches!(
            bad.validated(),
            Err(HashRecordError::BadTextField { .. })
        ));
    }

    #[test]
    fn line_round_trips_and_rejects_garbage() {
        let rec = record();
        let line = rec.to_line();
        assert_eq!(DatasetHashRecord::from_line(&line), Ok(rec));
        let bad = DatasetHashRecord::from_line("only|three|fields");
        assert!(matches!(bad, Err(HashRecordError::BadLine { .. })));
        let bad = DatasetHashRecord::from_line(&line.replace("sha256", "md5"));
        assert!(matches!(bad, Err(HashRecordError::BadLine { .. })));
    }

    #[test]
    fn identical_records_match_despite_provenance() {
        let expected = record();
        let mut actual = expected.clone();
        actual.source = "local-mirror".to_string();
        actual.recorded_at_ms += 86_400_000;
        let report = compare_records(&expected, &actual);
        assert!(report.is_match());
        assert_eq!(report.verdict_label(), "MATCH");
        assert!(report.summary_line().contains("9 fields checked"));
    }

    #[test]
    fn mismatches_name_every_differing_field() {
        let expected = record();
        let mut actual = expected.clone();
        actual.rows -= 96;
        actual.byte_len -= 1_000;
        actual.digest_hex = "cd".repeat(32);
        let report = compare_records(&expected, &actual);
        assert!(!report.is_match() && report.has_digest_mismatch());
        let fields: Vec<&str> = report.mismatches.iter().map(|m| m.field).collect();
        assert_eq!(fields, ["rows", "byte_len", "digest_hex"]);
        let text = report.render();
        assert!(text.contains("MISMATCH (3 of 9 fields: rows, byte_len, digest_hex)"));
        assert!(text.contains("  rows: expected 35040, actual 34944"));
    }

    #[test]
    fn algorithm_change_is_a_mismatch() {
        let expected = record();
        let mut actual = expected.clone();
        actual.algorithm = HashAlgorithm::Fnv1a64;
        let report = compare_records(&expected, &actual);
        assert_eq!(report.mismatches.len(), 1);
        assert_eq!(report.mismatches[0].field, "algorithm");
        assert_eq!(report.mismatches[0].expected, "sha256");
        assert_eq!(report.mismatches[0].actual, "fnv1a64");
        assert!(!report.has_digest_mismatch());
    }

    #[test]
    fn compare_digest_reports_digest_and_length() {
        let rec = record();
        let ok = compare_digest(&rec, &"AB".repeat(32), Some(rec.byte_len));
        assert!(ok.is_match() && ok.checked_fields == 2);
        let bad = compare_digest(&rec, "garbage", Some(rec.byte_len + 1));
        assert_eq!(bad.mismatches.len(), 2);
        assert!(bad.has_digest_mismatch());
        assert_eq!(bad.mismatches[0].actual, "garbage");
        let digest_only = compare_digest(&rec, &rec.digest_hex, None);
        assert!(digest_only.is_match() && digest_only.checked_fields == 1);
    }
}
