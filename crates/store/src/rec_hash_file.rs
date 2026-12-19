//! Content digests for recorded-data files.
//!
//! A run should record exactly which recorded-data bytes it consumed and
//! later check the file has not changed. Zero external dependencies:
//! [`Fnv1a64`] (incremental FNV-1a), [`digest256_hex`] (a 256-bit,
//! SHA-*shaped* 64-hex-char digest from four FNV-1a lanes), and hex /
//! comparison helpers.
//!
//! Honest limits: FNV is **not cryptographic**. These digests detect
//! accidental corruption, truncation, or a swapped file; they do not
//! resist crafted collisions and say nothing about whether the data
//! itself is correct. Trust source and byte count alongside the digest.

use std::fmt;
use std::fs;
use std::path::Path;

/// FNV-1a 64-bit offset basis; also the digest of empty input.
pub const FNV1A64_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime.
pub const FNV1A64_PRIME: u64 = 0x0000_0100_0000_01b3;
/// Number of hex characters in a [`digest256_hex`] value.
pub const DIGEST256_HEX_LEN: usize = 64;
/// Number of hex characters in an FNV-1a 64-bit digest.
pub const FNV1A64_HEX_LEN: usize = 16;

/// A small digest interface: feed bytes in any chunking, then finalise.
///
/// Chunk boundaries must not affect the result; implementations here
/// guarantee that, and the tests pin it down.
pub trait Digest {
    /// Absorb more bytes into the running state.
    fn update(&mut self, bytes: &[u8]);
    /// Current digest value, without consuming the hasher.
    fn finalize(&self) -> u64;
    /// Current digest as zero-padded lowercase hex.
    fn finalize_hex(&self) -> String {
        format!("{:016x}", self.finalize())
    }
}

/// Incremental FNV-1a 64-bit hasher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fnv1a64 {
    state: u64,
}

impl Fnv1a64 {
    /// A hasher seeded with the standard offset basis.
    pub fn new() -> Self {
        Self {
            state: FNV1A64_OFFSET_BASIS,
        }
    }

    /// A hasher seeded with a caller-chosen basis (multi-lane digest);
    /// a non-standard seed produces a non-standard digest.
    pub fn with_seed(seed: u64) -> Self {
        Self { state: seed }
    }
}

impl Default for Fnv1a64 {
    fn default() -> Self {
        Self::new()
    }
}

impl Digest for Fnv1a64 {
    fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.state ^= u64::from(byte);
            self.state = self.state.wrapping_mul(FNV1A64_PRIME);
        }
    }

    fn finalize(&self) -> u64 {
        self.state
    }
}

/// One-shot FNV-1a 64-bit digest of `bytes`.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hasher = Fnv1a64::new();
    hasher.update(bytes);
    hasher.finalize()
}

/// One-shot FNV-1a 64-bit digest of `bytes` as 16 lowercase hex chars.
pub fn fnv1a64_hex(bytes: &[u8]) -> String {
    format!("{:016x}", fnv1a64(bytes))
}

/// Lane seeds for the 256-bit digest: offset basis mixed with a distinct
/// constant per lane so lanes diverge even on short inputs.
const LANE_SEEDS: [u64; 4] = [
    FNV1A64_OFFSET_BASIS,
    FNV1A64_OFFSET_BASIS ^ 0x9e37_79b9_7f4a_7c15,
    FNV1A64_OFFSET_BASIS ^ 0xc2b2_ae3d_27d4_eb4f,
    FNV1A64_OFFSET_BASIS ^ 0x1656_67b1_9e37_79f9,
];

/// 256-bit digest of `bytes` as 64 lowercase hex characters.
///
/// Four FNV-1a lanes with distinct seeds; lanes 1..=3 also absorb the
/// lane index and total length. A checksum shaped like SHA-256, not
/// SHA-256 — see the module-level limits.
pub fn digest256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(DIGEST256_HEX_LEN);
    for (lane, &seed) in LANE_SEEDS.iter().enumerate() {
        let mut hasher = Fnv1a64::with_seed(seed);
        if lane > 0 {
            hasher.update(&[lane as u8]);
            hasher.update(&(bytes.len() as u64).to_le_bytes());
        }
        hasher.update(bytes);
        out.push_str(&hasher.finalize_hex());
    }
    out
}

/// Lowercase hex encoding of arbitrary bytes (two chars per byte).
pub fn bytes_to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

/// Why a hex string could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexError {
    /// Odd number of hex characters.
    OddLength,
    /// A character that is not a hex digit, at this byte index.
    InvalidDigit { index: usize },
}

impl fmt::Display for HexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OddLength => write!(f, "hex string has odd length"),
            Self::InvalidDigit { index } => {
                write!(f, "invalid hex digit at byte index {index}")
            }
        }
    }
}

impl std::error::Error for HexError {}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Decode a hex string (either case) back into bytes.
pub fn hex_to_bytes(text: &str) -> Result<Vec<u8>, HexError> {
    let raw = text.as_bytes();
    if raw.len() % 2 != 0 {
        return Err(HexError::OddLength);
    }
    let mut out = Vec::with_capacity(raw.len() / 2);
    for (pair, chunk) in raw.chunks_exact(2).enumerate() {
        let high = hex_value(chunk[0]).ok_or(HexError::InvalidDigit { index: pair * 2 })?;
        let low = hex_value(chunk[1]).ok_or(HexError::InvalidDigit {
            index: pair * 2 + 1,
        })?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

/// Normalise a digest string for comparison: trim whitespace, drop an
/// optional `0x`/`0X` prefix, and lowercase. Returns `None` if the result
/// is empty or contains a non-hex character.
pub fn normalize_hex(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let body = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if body.is_empty() || !body.bytes().all(|b| hex_value(b).is_some()) {
        return None;
    }
    Some(body.to_ascii_lowercase())
}

/// Compare two digest strings, ignoring case, surrounding whitespace, and
/// an optional `0x` prefix. Invalid or empty inputs never compare equal,
/// including to each other.
pub fn hex_digests_equal(left: &str, right: &str) -> bool {
    match (normalize_hex(left), normalize_hex(right)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Outcome of checking bytes against an expected digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DigestCheck {
    /// The bytes hash to the expected digest.
    Match,
    /// The bytes hash to `actual`, not the expected digest.
    Mismatch { actual: String },
    /// The expected digest was not valid hex of the right length.
    InvalidExpected,
}

/// Check `bytes` against an expected [`digest256_hex`] value.
pub fn verify_digest256(bytes: &[u8], expected_hex: &str) -> DigestCheck {
    match normalize_hex(expected_hex) {
        Some(expected) if expected.len() == DIGEST256_HEX_LEN => {
            let actual = digest256_hex(bytes);
            if actual == expected {
                DigestCheck::Match
            } else {
                DigestCheck::Mismatch { actual }
            }
        }
        _ => DigestCheck::InvalidExpected,
    }
}

/// Check `bytes` against an expected [`fnv1a64_hex`] value.
pub fn verify_fnv1a64(bytes: &[u8], expected_hex: &str) -> DigestCheck {
    match normalize_hex(expected_hex) {
        Some(expected) if expected.len() == FNV1A64_HEX_LEN => {
            let actual = fnv1a64_hex(bytes);
            if actual == expected {
                DigestCheck::Match
            } else {
                DigestCheck::Mismatch { actual }
            }
        }
        _ => DigestCheck::InvalidExpected,
    }
}

/// Read a file and return its [`digest256_hex`] plus byte count, so a
/// truncated or extended recorded file is obvious before comparing.
pub fn hash_file(path: &Path) -> std::io::Result<(String, u64)> {
    let bytes = fs::read(path)?;
    Ok((digest256_hex(&bytes), bytes.len() as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a64_matches_published_vectors() {
        // Reference vectors from the FNV specification.
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
        assert_eq!(fnv1a64_hex(b"foobar"), "85944171f73967e8");
    }

    #[test]
    fn incremental_updates_match_one_shot() {
        let data = b"timestamp,open,high,low,close,volume\n1700000000,1,2,0,1,10\n";
        let mut hasher = Fnv1a64::new();
        for chunk in data.chunks(7) {
            hasher.update(chunk);
        }
        assert_eq!(hasher.finalize(), fnv1a64(data));
        assert_eq!(hasher.finalize_hex(), fnv1a64_hex(data));
        // Finalising does not consume: more bytes can still be absorbed.
        hasher.update(b"extra");
        assert_ne!(hasher.finalize(), fnv1a64(data));
    }

    #[test]
    fn digest256_is_64_hex_chars_and_deterministic() {
        let data = b"recorded btcusdt 15m candles";
        let first = digest256_hex(data);
        assert_eq!(first.len(), DIGEST256_HEX_LEN);
        assert!(first.bytes().all(|b| hex_value(b).is_some()));
        assert_eq!(first, digest256_hex(data));
        // Lane 0 is plain FNV-1a, so the digest starts with that value.
        assert!(first.starts_with(&fnv1a64_hex(data)));
    }

    #[test]
    fn digest256_changes_with_any_byte() {
        let base = digest256_hex(b"close=100.0");
        assert_ne!(base, digest256_hex(b"close=100.1"));
        assert_ne!(base, digest256_hex(b"close=100.0\n"));
        assert_ne!(base, digest256_hex(b""));
        assert_ne!(digest256_hex(b"ab"), digest256_hex(b"ba"));
    }

    #[test]
    fn hex_round_trips_and_rejects_garbage() {
        let bytes = [0x00_u8, 0x0f, 0x10, 0xab, 0xff];
        assert_eq!(bytes_to_hex(&bytes), "000f10abff");
        assert_eq!(hex_to_bytes("000F10ABFF"), Ok(bytes.to_vec()));
        assert_eq!(hex_to_bytes(""), Ok(Vec::new()));
        assert_eq!(hex_to_bytes("abc"), Err(HexError::OddLength));
        assert_eq!(hex_to_bytes("0g"), Err(HexError::InvalidDigit { index: 1 }));
    }

    #[test]
    fn digest_comparison_ignores_case_and_prefix() {
        let digest = digest256_hex(b"candles");
        let decorated = format!("  0x{}  ", digest.to_ascii_uppercase());
        assert!(hex_digests_equal(&digest, &decorated));
        assert!(!hex_digests_equal(&digest, &digest256_hex(b"other")));
        // Invalid inputs never match, even identical ones.
        assert!(!hex_digests_equal("not-hex", "not-hex"));
        assert!(!hex_digests_equal("", ""));
        assert_eq!(normalize_hex("0XAB"), Some("ab".to_string()));
        assert_eq!(normalize_hex("  "), None);
    }

    #[test]
    fn verify_reports_match_mismatch_and_invalid() {
        let data = b"8736 recorded candles";
        let expected = digest256_hex(data);
        assert_eq!(verify_digest256(data, &expected), DigestCheck::Match);
        assert_eq!(
            verify_digest256(b"tampered", &expected),
            DigestCheck::Mismatch {
                actual: digest256_hex(b"tampered"),
            }
        );
        assert_eq!(
            verify_digest256(data, "abcd"),
            DigestCheck::InvalidExpected
        );
        assert_eq!(verify_fnv1a64(data, &fnv1a64_hex(data)), DigestCheck::Match);
        assert_eq!(
            verify_fnv1a64(data, &expected),
            DigestCheck::InvalidExpected
        );
    }
}
