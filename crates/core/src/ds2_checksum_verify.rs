//! Parsing and comparison helpers for `sha256sum`-format checksum files.
//!
//! Monthly archives ship with GNU `sha256sum` files: `<64 hex>  name.zip`
//! (text mode) or `<64 hex> *name.zip` (binary). BSD form
//! `SHA256 (name.zip) = <64 hex>` and backslash-escaped names also parse.
//! Only hash strings are parsed/compared here; digesting file contents is
//! the caller's job, and a match says nothing about data correctness.

use std::fmt;

/// Number of hexadecimal characters in a SHA-256 digest.
pub const SHA256_HEX_LEN: usize = 64;

/// One parsed line of a checksum file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChecksumEntry {
    /// Lowercase hexadecimal SHA-256 digest (64 characters).
    pub hash: String,
    /// File name the digest belongs to, as written in the checksum file.
    pub file_name: String,
    /// `true` for binary mode (`*` separator), `false` for text mode.
    pub binary_mode: bool,
}

impl ChecksumEntry {
    /// Renders the entry in canonical `sha256sum` form.
    pub fn to_line(&self) -> String {
        let mode = if self.binary_mode { '*' } else { ' ' };
        format!("{} {}{}", self.hash, mode, self.file_name)
    }
}

/// Why a single checksum line could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChecksumParseError {
    /// The line was empty or only whitespace.
    EmptyLine,
    /// No separator between the hash and the file name.
    MissingSeparator,
    /// The hash field was not 64 characters long.
    InvalidHashLength {
        /// Length of the hash field that was found.
        found: usize,
    },
    /// The hash field contained a non-hexadecimal character.
    NonHexHash,
    /// The separator was present but no file name followed it.
    EmptyFileName,
}

impl fmt::Display for ChecksumParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyLine => write!(f, "empty checksum line"),
            Self::MissingSeparator => write!(f, "missing separator after hash"),
            Self::InvalidHashLength { found } => {
                write!(f, "hash has {found} characters, expected {SHA256_HEX_LEN}")
            }
            Self::NonHexHash => write!(f, "hash contains non-hexadecimal characters"),
            Self::EmptyFileName => write!(f, "missing file name after hash"),
        }
    }
}

impl std::error::Error for ChecksumParseError {}

/// A parse failure tied to a 1-based line number in a checksum file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChecksumFileError {
    /// 1-based line number where parsing failed.
    pub line_number: usize,
    /// The underlying parse error for that line.
    pub source: ChecksumParseError,
}

impl fmt::Display for ChecksumFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line_number, self.source)
    }
}

impl std::error::Error for ChecksumFileError {}

/// `true` if `value` is exactly 64 hex chars (no trimming; see
/// [`normalize_hash`]).
pub fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == SHA256_HEX_LEN && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Trims and lowercases a hash, returning it only if it is a valid digest.
pub fn normalize_hash(value: &str) -> Option<String> {
    let trimmed = value.trim();
    is_valid_sha256_hex(trimmed).then(|| trimmed.to_ascii_lowercase())
}

/// Compares two hashes ignoring case/whitespace; `false` if either is not
/// a valid digest. Digest comparison is constant-time in its contents.
pub fn hashes_equal(a: &str, b: &str) -> bool {
    match (normalize_hash(a), normalize_hash(b)) {
        (Some(left), Some(right)) => constant_time_eq(left.as_bytes(), right.as_bytes()),
        _ => false,
    }
}

/// Constant-time byte-slice equality; differing lengths are unequal.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter()
        .zip(b.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// Parses one `sha256sum` line: GNU text/binary, single-space, BSD, and
/// backslash-escaped name forms. The hash is normalized to lowercase.
pub fn parse_line(line: &str) -> Result<ChecksumEntry, ChecksumParseError> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.trim().is_empty() {
        return Err(ChecksumParseError::EmptyLine);
    }
    if let Some(entry) = parse_bsd_line(line) {
        return entry;
    }
    let (escaped, rest) = match line.strip_prefix('\\') {
        Some(stripped) => (true, stripped),
        None => (false, line),
    };
    let (hash_field, remainder) = rest
        .split_once(char::is_whitespace)
        .ok_or(ChecksumParseError::MissingSeparator)?;
    let hash = validate_hash(hash_field)?;
    // GNU: space, mode char (' ' or '*'), name. Some tools: space, name.
    let (binary_mode, raw_name) = if let Some(name) = remainder.strip_prefix('*') {
        (true, name)
    } else if let Some(name) = remainder.strip_prefix(' ') {
        (false, name)
    } else {
        (false, remainder)
    };
    let file_name = if escaped {
        unescape_file_name(raw_name)
    } else {
        raw_name.to_string()
    };
    if file_name.trim().is_empty() {
        return Err(ChecksumParseError::EmptyFileName);
    }
    Ok(ChecksumEntry {
        hash,
        file_name,
        binary_mode,
    })
}

/// Parses a whole checksum file, skipping blank lines and `#` comments.
/// Stops at the first malformed line; partial results are discarded.
pub fn parse_checksum_file(content: &str) -> Result<Vec<ChecksumEntry>, ChecksumFileError> {
    let mut entries = Vec::new();
    for (index, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let entry = parse_line(line).map_err(|source| ChecksumFileError {
            line_number: index + 1,
            source,
        })?;
        entries.push(entry);
    }
    Ok(entries)
}

/// Finds an entry by exact name, else by base name (so a path prefix on
/// either side still matches the recorded archive name).
pub fn find_entry<'a>(entries: &'a [ChecksumEntry], file_name: &str) -> Option<&'a ChecksumEntry> {
    entries
        .iter()
        .find(|entry| entry.file_name == file_name)
        .or_else(|| {
            let wanted = base_name(file_name);
            entries.iter().find(|e| base_name(&e.file_name) == wanted)
        })
}

/// Outcome of comparing one expected digest against an actual digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    /// The actual digest equals the expected digest.
    Match,
    /// The actual digest is valid hex but differs.
    Mismatch,
    /// The actual digest string is not valid SHA-256 hex.
    InvalidActual,
    /// No entry (or no actual digest) exists for the requested file.
    NotFound,
}

/// Verifies `actual_hash` against a single parsed entry.
pub fn verify_entry(entry: &ChecksumEntry, actual_hash: &str) -> Verification {
    match normalize_hash(actual_hash) {
        None => Verification::InvalidActual,
        Some(actual) if constant_time_eq(entry.hash.as_bytes(), actual.as_bytes()) => {
            Verification::Match
        }
        Some(_) => Verification::Mismatch,
    }
}

/// Verifies `actual_hash` for `file_name`, matching names as [`find_entry`].
pub fn verify_file(entries: &[ChecksumEntry], file_name: &str, actual_hash: &str) -> Verification {
    match find_entry(entries, file_name) {
        Some(entry) => verify_entry(entry, actual_hash),
        None => Verification::NotFound,
    }
}

/// Tallies from verifying every entry in a checksum file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VerificationReport {
    /// Entries whose actual digest matched.
    pub matched: usize,
    /// Entries whose actual digest was valid but different.
    pub mismatched: usize,
    /// Entries with no actual digest supplied.
    pub missing: usize,
    /// Entries whose supplied actual digest was not valid hex.
    pub invalid: usize,
}

impl VerificationReport {
    /// Total entries accounted for.
    pub fn total(&self) -> usize {
        self.matched + self.mismatched + self.missing + self.invalid
    }

    /// `true` only if at least one entry exists and every entry matched.
    pub fn all_matched(&self) -> bool {
        self.total() > 0 && self.matched == self.total()
    }
}

/// Verifies every entry against `(file_name, digest)` pairs, matched as in
/// [`find_entry`]. Actuals for unlisted files are ignored.
pub fn verify_all(entries: &[ChecksumEntry], actuals: &[(&str, &str)]) -> VerificationReport {
    let mut report = VerificationReport::default();
    for entry in entries {
        let actual = actuals
            .iter()
            .find(|(name, _)| *name == entry.file_name)
            .or_else(|| {
                let wanted = base_name(&entry.file_name);
                actuals.iter().find(|(name, _)| base_name(name) == wanted)
            })
            .map(|(_, hash)| *hash);
        match actual {
            None => report.missing += 1,
            Some(hash) => match verify_entry(entry, hash) {
                Verification::Match => report.matched += 1,
                Verification::Mismatch => report.mismatched += 1,
                Verification::InvalidActual => report.invalid += 1,
                Verification::NotFound => report.missing += 1,
            },
        }
    }
    report
}

/// Validates a hash field, returning it lowercased.
fn validate_hash(field: &str) -> Result<String, ChecksumParseError> {
    if field.len() != SHA256_HEX_LEN {
        return Err(ChecksumParseError::InvalidHashLength { found: field.len() });
    }
    if !field.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ChecksumParseError::NonHexHash);
    }
    Ok(field.to_ascii_lowercase())
}

/// Parses BSD form `SHA256 (name) = hash`; `None` if not that form at all.
fn parse_bsd_line(line: &str) -> Option<Result<ChecksumEntry, ChecksumParseError>> {
    let rest = line.strip_prefix("SHA256 (")?;
    let parsed = (|| {
        let (file_name, hash_field) = rest
            .split_once(") = ")
            .ok_or(ChecksumParseError::MissingSeparator)?;
        if file_name.trim().is_empty() {
            return Err(ChecksumParseError::EmptyFileName);
        }
        Ok(ChecksumEntry {
            hash: validate_hash(hash_field.trim())?,
            file_name: file_name.to_string(),
            binary_mode: false,
        })
    })();
    Some(parsed)
}

/// Reverses GNU backslash escaping; unknown escapes are left as-is.
fn unescape_file_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Final path component; both `/` and `\` count as separators.
fn base_name(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(index) => &path[index + 1..],
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const HASH_B: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn parses_text_binary_and_single_space_forms() {
        let text = parse_line(&format!("{HASH_A}  BTCUSDT-15m-2025-12.zip")).unwrap();
        assert_eq!(text.hash, HASH_A);
        assert_eq!(text.file_name, "BTCUSDT-15m-2025-12.zip");
        assert!(!text.binary_mode);
        let binary = parse_line(&format!("{} *data.zip", HASH_B.to_uppercase())).unwrap();
        assert_eq!(binary.hash, HASH_B);
        assert!(binary.binary_mode);
        let spaced = parse_line(&format!("{HASH_A} my monthly data.zip")).unwrap();
        assert_eq!(spaced.file_name, "my monthly data.zip");
    }

    #[test]
    fn parses_bsd_and_escaped_forms() {
        let bsd = parse_line(&format!("SHA256 (BTCUSDT-15m-2026-01.zip) = {HASH_B}")).unwrap();
        assert_eq!(bsd.hash, HASH_B);
        assert_eq!(bsd.file_name, "BTCUSDT-15m-2026-01.zip");
        let escaped = parse_line(&format!("\\{HASH_A}  weird\\nname.zip")).unwrap();
        assert_eq!(escaped.file_name, "weird\nname.zip");
    }

    #[test]
    fn rejects_malformed_lines() {
        assert_eq!(parse_line("   "), Err(ChecksumParseError::EmptyLine));
        assert_eq!(
            parse_line(HASH_A),
            Err(ChecksumParseError::MissingSeparator)
        );
        assert_eq!(
            parse_line("abcd  file.zip"),
            Err(ChecksumParseError::InvalidHashLength { found: 4 })
        );
        let non_hex = format!("{}g  file.zip", &HASH_A[..63]);
        assert_eq!(parse_line(&non_hex), Err(ChecksumParseError::NonHexHash));
        assert_eq!(
            parse_line(&format!("{HASH_A}  ")),
            Err(ChecksumParseError::EmptyFileName)
        );
    }

    #[test]
    fn parses_whole_file_and_reports_line_numbers() {
        let content = format!("# archives\n\n{HASH_A}  a.zip\r\n{HASH_B} *b.zip\n");
        let entries = parse_checksum_file(&content).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].file_name, "a.zip");
        assert!(entries[1].binary_mode);
        let bad = format!("{HASH_A}  a.zip\nnot-a-hash  b.zip\n");
        let err = parse_checksum_file(&bad).unwrap_err();
        assert_eq!(err.line_number, 2);
        assert_eq!(
            err.source,
            ChecksumParseError::InvalidHashLength { found: 10 }
        );
    }

    #[test]
    fn hash_validation_and_equality() {
        assert!(is_valid_sha256_hex(HASH_B));
        assert!(!is_valid_sha256_hex(&HASH_B[..63]));
        assert!(hashes_equal(HASH_B, &HASH_B.to_uppercase()));
        assert!(hashes_equal(&format!("  {HASH_B} "), HASH_B));
        assert!(!hashes_equal(HASH_A, HASH_B));
        assert!(!hashes_equal(HASH_A, "not a hash"));
        assert_eq!(normalize_hash("nope"), None);
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }

    #[test]
    fn entry_round_trips_through_to_line() {
        for binary_mode in [false, true] {
            let entry = ChecksumEntry {
                hash: HASH_B.to_string(),
                file_name: "BTCUSDT-15m-2026-02.zip".to_string(),
                binary_mode,
            };
            assert_eq!(parse_line(&entry.to_line()).unwrap(), entry);
        }
    }

    #[test]
    fn find_and_verify_by_base_name() {
        let entries = parse_checksum_file(&format!("{HASH_A}  BTCUSDT-15m-2025-12.zip\n")).unwrap();
        let found = find_entry(&entries, "data/2025/BTCUSDT-15m-2025-12.zip").unwrap();
        assert_eq!(found.hash, HASH_A);
        let name = "BTCUSDT-15m-2025-12.zip";
        assert_eq!(verify_file(&entries, name, HASH_A), Verification::Match);
        assert_eq!(verify_file(&entries, name, HASH_B), Verification::Mismatch);
        assert_eq!(
            verify_file(&entries, name, "xyz"),
            Verification::InvalidActual
        );
        assert_eq!(
            verify_file(&entries, "BTCUSDT-15m-2026-12.zip", HASH_A),
            Verification::NotFound
        );
    }

    #[test]
    fn verify_all_tallies_each_outcome() {
        let content =
            format!("{HASH_A}  a.zip\n{HASH_B}  b.zip\n{HASH_A}  c.zip\n{HASH_B}  d.zip\n");
        let entries = parse_checksum_file(&content).unwrap();
        let actuals = [("a.zip", HASH_A), ("b.zip", HASH_A), ("c.zip", "not-hex")];
        let report = verify_all(&entries, &actuals);
        assert_eq!(
            report,
            VerificationReport {
                matched: 1,
                mismatched: 1,
                missing: 1,
                invalid: 1,
            }
        );
        assert_eq!(report.total(), 4);
        assert!(!report.all_matched());
        assert!(!VerificationReport::default().all_matched());
        let one = parse_checksum_file(&format!("{HASH_A}  a.zip\n")).unwrap();
        assert!(verify_all(&one, &[("a.zip", HASH_A)]).all_matched());
    }
}
