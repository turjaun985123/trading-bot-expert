//! FNV-1a checksums over file lines and integrity verification reports.
//!
//! This module is pure logic: it performs no file or network I/O. Callers
//! read a stored file (for example a candle or signal log) themselves and
//! pass its lines in; the module computes per-line and whole-file
//! checksums, builds a manifest that can be stored alongside the data, and
//! later verifies re-read lines against that manifest.
//!
//! FNV-1a is a fast, non-cryptographic hash. It is suitable for detecting
//! accidental corruption, truncation, and line reordering in local store
//! files. It is not suitable for authentication or tamper resistance.
//!
//! Whole-file checksums feed each line's bytes followed by a single
//! `\n` separator byte, so line boundaries are significant: the line sets
//! `["ab", "c"]` and `["a", "bc"]` produce different whole-file checksums
//! even though their concatenated bytes are identical.

/// FNV-1a 64-bit offset basis: the checksum of empty input.
pub const FNV1A_64_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a 64-bit prime multiplier.
pub const FNV1A_64_PRIME: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a 32-bit offset basis: the checksum of empty input.
pub const FNV1A_32_OFFSET_BASIS: u32 = 0x811c_9dc5;

/// FNV-1a 32-bit prime multiplier.
pub const FNV1A_32_PRIME: u32 = 0x0100_0193;

/// Separator byte fed into the whole-file checksum after every line.
pub const LINE_SEPARATOR: u8 = b'\n';

/// Computes the FNV-1a 64-bit checksum of `bytes` in one shot.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hasher = Fnv1a64Hasher::new();
    hasher.update(bytes);
    hasher.finish()
}

/// Computes the FNV-1a 32-bit checksum of `bytes` in one shot.
pub fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut state = FNV1A_32_OFFSET_BASIS;
    for &byte in bytes {
        state ^= u32::from(byte);
        state = state.wrapping_mul(FNV1A_32_PRIME);
    }
    state
}

/// Incremental FNV-1a 64-bit hasher.
///
/// Feeding bytes in several [`update`](Fnv1a64Hasher::update) calls yields
/// exactly the same checksum as feeding them in a single call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fnv1a64Hasher {
    /// Current hash state.
    pub state: u64,
    /// Total number of bytes fed so far (saturating).
    pub bytes_seen: u64,
}

impl Fnv1a64Hasher {
    /// Creates a hasher in its initial (empty input) state.
    pub fn new() -> Self {
        Self {
            state: FNV1A_64_OFFSET_BASIS,
            bytes_seen: 0,
        }
    }

    /// Creates a hasher resuming from a previously recorded state.
    pub fn from_state(state: u64, bytes_seen: u64) -> Self {
        Self { state, bytes_seen }
    }

    /// Feeds `bytes` into the hasher.
    pub fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.state ^= u64::from(byte);
            self.state = self.state.wrapping_mul(FNV1A_64_PRIME);
        }
        let added = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.bytes_seen = self.bytes_seen.saturating_add(added);
    }

    /// Feeds the UTF-8 bytes of `text` into the hasher.
    pub fn update_str(&mut self, text: &str) {
        self.update(text.as_bytes());
    }

    /// Feeds one file line plus the line separator byte.
    ///
    /// This is the unit used by whole-file checksums, so boundaries
    /// between lines affect the result.
    pub fn update_line(&mut self, line: &str) {
        self.update(line.as_bytes());
        self.update(&[LINE_SEPARATOR]);
    }

    /// Returns the checksum of everything fed so far.
    pub fn finish(&self) -> u64 {
        self.state
    }

    /// Returns how many bytes have been fed so far (saturating).
    pub fn bytes_seen(&self) -> u64 {
        self.bytes_seen
    }

    /// Returns `true` when no bytes have been fed yet.
    pub fn is_empty(&self) -> bool {
        self.bytes_seen == 0
    }

    /// Resets the hasher to its initial (empty input) state.
    pub fn reset(&mut self) {
        self.state = FNV1A_64_OFFSET_BASIS;
        self.bytes_seen = 0;
    }
}

impl Default for Fnv1a64Hasher {
    fn default() -> Self {
        Self::new()
    }
}

/// Checksum record for a single line of a stored file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineChecksum {
    /// Zero-based index of the line within the file.
    pub line_index: usize,
    /// FNV-1a 64-bit checksum of the line's bytes (no separator).
    pub checksum: u64,
    /// Length of the line in bytes (no separator).
    pub byte_len: usize,
}

impl LineChecksum {
    /// Computes the checksum record for `line` at `line_index`.
    pub fn compute(line_index: usize, line: &str) -> Self {
        Self {
            line_index,
            checksum: fnv1a_64(line.as_bytes()),
            byte_len: line.len(),
        }
    }

    /// Returns `true` when the recorded line was empty.
    pub fn is_empty_line(&self) -> bool {
        self.byte_len == 0
    }
}

/// Integrity manifest for a stored file: per-line and whole-file data.
///
/// Store this alongside the file (or its hex checksum) and later pass the
/// re-read lines to [`verify_lines`] or [`verify_text`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityManifest {
    /// Number of lines in the file.
    pub line_count: usize,
    /// Total bytes of all lines plus one separator byte per line.
    pub total_bytes: u64,
    /// Whole-file checksum (each line followed by a separator byte).
    pub whole_checksum: u64,
    /// Per-line checksum records, in file order.
    pub line_checksums: Vec<LineChecksum>,
}

impl IntegrityManifest {
    /// Builds a manifest from already-split `lines`.
    pub fn from_lines(lines: &[&str]) -> Self {
        let mut hasher = Fnv1a64Hasher::new();
        let mut line_checksums = Vec::with_capacity(lines.len());
        for (index, line) in lines.iter().enumerate() {
            hasher.update_line(line);
            line_checksums.push(LineChecksum::compute(index, line));
        }
        Self {
            line_count: lines.len(),
            total_bytes: hasher.bytes_seen(),
            whole_checksum: hasher.finish(),
            line_checksums,
        }
    }

    /// Builds a manifest from raw file `text`, split with [`str::lines`].
    ///
    /// A trailing newline does not create an extra empty line, and a
    /// trailing `\r` (CRLF files) is stripped from each line.
    pub fn from_text(text: &str) -> Self {
        let lines: Vec<&str> = text.lines().collect();
        Self::from_lines(&lines)
    }

    /// Builds the manifest of an empty file (zero lines).
    pub fn empty() -> Self {
        Self::from_lines(&[])
    }

    /// Returns `true` when the manifest describes a file with no lines.
    pub fn is_empty(&self) -> bool {
        self.line_count == 0
    }

    /// Returns the whole-file checksum as 16 lowercase hex digits.
    pub fn checksum_hex(&self) -> String {
        checksum_to_hex(self.whole_checksum)
    }

    /// Returns the recorded checksum for `line_index`, if present.
    pub fn line_checksum(&self, line_index: usize) -> Option<u64> {
        self.line_checksums
            .get(line_index)
            .map(|record| record.checksum)
    }
}

/// Computes per-line checksum records for `lines`, in file order.
pub fn checksum_lines(lines: &[&str]) -> Vec<LineChecksum> {
    lines
        .iter()
        .enumerate()
        .map(|(index, line)| LineChecksum::compute(index, line))
        .collect()
}

/// Computes the whole-file checksum for `lines` (separator after each).
pub fn checksum_whole_file(lines: &[&str]) -> u64 {
    let mut hasher = Fnv1a64Hasher::new();
    for line in lines {
        hasher.update_line(line);
    }
    hasher.finish()
}

/// Computes the whole-file checksum for raw file `text`.
pub fn checksum_text(text: &str) -> u64 {
    let lines: Vec<&str> = text.lines().collect();
    checksum_whole_file(&lines)
}

/// Overall outcome of an integrity verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrityStatus {
    /// Every line and the whole-file checksum match the manifest.
    Ok,
    /// Line count matches but at least one line's content differs.
    ContentMismatch,
    /// The re-read file has fewer lines than the manifest records.
    MissingLines,
    /// The re-read file has more lines than the manifest records.
    ExtraLines,
    /// Line count differs and some shared lines also differ.
    CountAndContentMismatch,
}

impl IntegrityStatus {
    /// Returns `true` only for [`IntegrityStatus::Ok`].
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok)
    }

    /// Returns a short human-readable label for the status.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::ContentMismatch => "content mismatch",
            Self::MissingLines => "missing lines",
            Self::ExtraLines => "extra lines",
            Self::CountAndContentMismatch => "line count and content mismatch",
        }
    }
}

/// One line whose re-read content does not match the manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineMismatch {
    /// Zero-based index of the differing line.
    pub line_index: usize,
    /// Checksum recorded in the manifest.
    pub expected_checksum: u64,
    /// Checksum computed from the re-read line.
    pub actual_checksum: u64,
    /// Byte length recorded in the manifest.
    pub expected_byte_len: usize,
    /// Byte length of the re-read line.
    pub actual_byte_len: usize,
}

/// Result of verifying re-read lines against an [`IntegrityManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityReport {
    /// Overall verification outcome.
    pub status: IntegrityStatus,
    /// Line count recorded in the manifest.
    pub expected_line_count: usize,
    /// Line count found in the re-read data.
    pub actual_line_count: usize,
    /// Whole-file checksum recorded in the manifest.
    pub expected_checksum: u64,
    /// Whole-file checksum computed from the re-read data.
    pub actual_checksum: u64,
    /// Lines present in both whose content differs, in file order.
    pub mismatched_lines: Vec<LineMismatch>,
    /// Lines recorded in the manifest but absent from the re-read data.
    pub missing_lines: usize,
    /// Lines present in the re-read data beyond the manifest.
    pub extra_lines: usize,
    /// Lines compared pairwise (the smaller of the two line counts).
    pub checked_lines: usize,
}

impl IntegrityReport {
    /// Returns `true` when verification passed completely.
    pub fn is_ok(&self) -> bool {
        self.status.is_ok()
    }

    /// Returns how many compared lines differ in content.
    pub fn mismatch_count(&self) -> usize {
        self.mismatched_lines.len()
    }

    /// Returns the first mismatching line index, if any.
    pub fn first_mismatch_index(&self) -> Option<usize> {
        self.mismatched_lines.first().map(|m| m.line_index)
    }

    /// Returns a one-line human-readable summary of the report.
    pub fn summary(&self) -> String {
        let status = self.status.label();
        let expected = checksum_to_hex(self.expected_checksum);
        let actual = checksum_to_hex(self.actual_checksum);
        format!(
            "integrity {status}: lines {}/{} checked {}, mismatched {}, \
             missing {}, extra {}, checksum {actual} vs expected {expected}",
            self.actual_line_count,
            self.expected_line_count,
            self.checked_lines,
            self.mismatch_count(),
            self.missing_lines,
            self.extra_lines,
        )
    }
}

/// Verifies re-read `actual_lines` against `expected` manifest data.
///
/// Never panics on empty, short, or over-long input; every discrepancy is
/// reported in the returned [`IntegrityReport`].
pub fn verify_lines(expected: &IntegrityManifest, actual_lines: &[&str]) -> IntegrityReport {
    let checked_lines = expected.line_count.min(actual_lines.len());
    let mut mismatched_lines = Vec::new();
    for (index, line) in actual_lines.iter().enumerate().take(checked_lines) {
        if let Some(record) = expected.line_checksums.get(index) {
            let actual = LineChecksum::compute(index, line);
            if actual.checksum != record.checksum || actual.byte_len != record.byte_len {
                mismatched_lines.push(LineMismatch {
                    line_index: index,
                    expected_checksum: record.checksum,
                    actual_checksum: actual.checksum,
                    expected_byte_len: record.byte_len,
                    actual_byte_len: actual.byte_len,
                });
            }
        }
    }
    let missing_lines = expected.line_count.saturating_sub(actual_lines.len());
    let extra_lines = actual_lines.len().saturating_sub(expected.line_count);
    let count_differs = missing_lines > 0 || extra_lines > 0;
    let content_differs = !mismatched_lines.is_empty();
    let status = match (count_differs, content_differs) {
        (false, false) => IntegrityStatus::Ok,
        (false, true) => IntegrityStatus::ContentMismatch,
        (true, true) => IntegrityStatus::CountAndContentMismatch,
        (true, false) => {
            if missing_lines > 0 {
                IntegrityStatus::MissingLines
            } else {
                IntegrityStatus::ExtraLines
            }
        }
    };
    IntegrityReport {
        status,
        expected_line_count: expected.line_count,
        actual_line_count: actual_lines.len(),
        expected_checksum: expected.whole_checksum,
        actual_checksum: checksum_whole_file(actual_lines),
        mismatched_lines,
        missing_lines,
        extra_lines,
        checked_lines,
    }
}

/// Verifies raw re-read file `text` against `expected` manifest data.
pub fn verify_text(expected: &IntegrityManifest, text: &str) -> IntegrityReport {
    let lines: Vec<&str> = text.lines().collect();
    verify_lines(expected, &lines)
}

/// Returns `true` when `lines` produce exactly `expected_checksum`.
pub fn verify_checksum(expected_checksum: u64, lines: &[&str]) -> bool {
    checksum_whole_file(lines) == expected_checksum
}

/// Formats a checksum as exactly 16 lowercase hex digits.
pub fn checksum_to_hex(checksum: u64) -> String {
    format!("{checksum:016x}")
}

/// Parses a hex checksum, accepting an optional `0x` prefix and
/// surrounding whitespace. Returns `None` on malformed input.
pub fn parse_checksum_hex(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    let digits = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if digits.is_empty() || digits.len() > 16 {
        return None;
    }
    u64::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a_known_vectors() {
        assert_eq!(fnv1a_64(b""), FNV1A_64_OFFSET_BASIS);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
        assert_eq!(fnv1a_32(b""), FNV1A_32_OFFSET_BASIS);
        assert_eq!(fnv1a_32(b"a"), 0xe40c_292c);
        assert_eq!(fnv1a_32(b"foobar"), 0xbf9c_f968);
    }

    #[test]
    fn incremental_hasher_matches_one_shot() {
        let mut hasher = Fnv1a64Hasher::new();
        assert!(hasher.is_empty());
        hasher.update_str("foo");
        hasher.update(b"bar");
        assert_eq!(hasher.finish(), fnv1a_64(b"foobar"));
        assert_eq!(hasher.bytes_seen(), 6);
        hasher.reset();
        assert!(hasher.is_empty());
        assert_eq!(hasher.finish(), FNV1A_64_OFFSET_BASIS);
        assert_eq!(Fnv1a64Hasher::default(), Fnv1a64Hasher::new());
    }

    #[test]
    fn manifest_and_clean_verification() {
        let lines = ["BTCUSDT,15m,open", "BTCUSDT,15m,close", ""];
        let manifest = IntegrityManifest::from_lines(&lines);
        assert_eq!(manifest.line_count, 3);
        assert!(!manifest.is_empty());
        assert_eq!(manifest.total_bytes, 17 + 18 + 1);
        assert_eq!(manifest.line_checksum(2), Some(fnv1a_64(b"")));
        assert_eq!(manifest.line_checksum(3), None);
        let report = verify_lines(&manifest, &lines);
        assert!(report.is_ok());
        assert_eq!(report.status, IntegrityStatus::Ok);
        assert_eq!(report.mismatch_count(), 0);
        assert_eq!(report.checked_lines, 3);
        assert!(verify_checksum(manifest.whole_checksum, &lines));
        assert!(report.summary().contains("integrity ok"));
    }

    #[test]
    fn line_boundaries_affect_whole_checksum() {
        let first = checksum_whole_file(&["ab", "c"]);
        let second = checksum_whole_file(&["a", "bc"]);
        assert_ne!(first, second);
        assert_ne!(first, fnv1a_64(b"abc"));
        assert_eq!(checksum_text("ab\nc\n"), first);
        assert_eq!(checksum_text("ab\r\nc"), first);
    }

    #[test]
    fn content_mismatch_is_reported_per_line() {
        let manifest = IntegrityManifest::from_text("alpha\nbeta\ngamma\n");
        let report = verify_text(&manifest, "alpha\nBETA\ngamma\n");
        assert!(!report.is_ok());
        assert_eq!(report.status, IntegrityStatus::ContentMismatch);
        assert_eq!(report.mismatch_count(), 1);
        assert_eq!(report.first_mismatch_index(), Some(1));
        assert_eq!(report.missing_lines, 0);
        assert_eq!(report.extra_lines, 0);
        assert_ne!(report.actual_checksum, report.expected_checksum);
    }

    #[test]
    fn missing_and_extra_lines_are_reported() {
        let manifest = IntegrityManifest::from_lines(&["one", "two", "three"]);
        let short = verify_lines(&manifest, &["one", "two"]);
        assert_eq!(short.status, IntegrityStatus::MissingLines);
        assert_eq!(short.missing_lines, 1);
        assert_eq!(short.checked_lines, 2);
        let long = verify_lines(&manifest, &["one", "two", "three", "four"]);
        assert_eq!(long.status, IntegrityStatus::ExtraLines);
        assert_eq!(long.extra_lines, 1);
        let both = verify_lines(&manifest, &["one", "TWO"]);
        assert_eq!(both.status, IntegrityStatus::CountAndContentMismatch);
        assert_eq!(both.missing_lines, 1);
        assert_eq!(both.mismatch_count(), 1);
    }

    #[test]
    fn empty_input_never_panics() {
        let empty = IntegrityManifest::empty();
        assert!(empty.is_empty());
        assert_eq!(empty.whole_checksum, FNV1A_64_OFFSET_BASIS);
        assert!(verify_text(&empty, "").is_ok());
        let report = verify_lines(&empty, &["unexpected"]);
        assert_eq!(report.status, IntegrityStatus::ExtraLines);
        assert_eq!(checksum_lines(&[]).len(), 0);
        assert_eq!(checksum_text(""), FNV1A_64_OFFSET_BASIS);
    }

    #[test]
    fn hex_round_trip_and_malformed_input() {
        let checksum = fnv1a_64(b"foobar");
        let hex = checksum_to_hex(checksum);
        assert_eq!(hex.len(), 16);
        assert_eq!(parse_checksum_hex(&hex), Some(checksum));
        assert_eq!(parse_checksum_hex(&format!(" 0x{hex} ")), Some(checksum));
        assert_eq!(parse_checksum_hex("0"), Some(0));
        assert_eq!(parse_checksum_hex(""), None);
        assert_eq!(parse_checksum_hex("0x"), None);
        assert_eq!(parse_checksum_hex("not-hex!"), None);
        assert_eq!(parse_checksum_hex("123456789abcdef01"), None);
        let manifest = IntegrityManifest::from_lines(&["x"]);
        assert_eq!(
            parse_checksum_hex(&manifest.checksum_hex()),
            Some(manifest.whole_checksum)
        );
    }
}
