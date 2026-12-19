//! Standalone SHA-256 (FIPS 180-4) for recorded-dataset checksums.
//!
//! The recorded BTCUSDT candle file is labelled with a SHA-256 digest so a
//! backtest report can name exactly which bytes it measured. This module
//! provides that digest with no external crates and no imports from other
//! crate modules: a one-shot [`sha256`] / [`sha256_hex`] pair plus an
//! incremental [`Sha256`] hasher for streaming a file in chunks.
//!
//! A matching digest proves only that two byte streams are identical; it
//! says nothing about whether the data is correct, complete, or profitable
//! to trade on. Correctness here is pinned by known-answer tests against
//! the published FIPS/NIST test vectors.

/// Length in bytes of a SHA-256 digest.
pub const DIGEST_LEN: usize = 32;

/// Length in characters of a lowercase hex-encoded SHA-256 digest.
pub const HEX_LEN: usize = 64;

/// Round constants: fractional parts of the cube roots of the first 64 primes.
const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Initial hash values: fractional parts of the square roots of the first
/// eight primes.
const INITIAL_STATE: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// Incremental SHA-256 hasher.
///
/// Feed bytes with [`Sha256::update`] in any chunking; the digest depends
/// only on the concatenated bytes, never on how they were split. This lets
/// a caller checksum a recorded-data file without loading it whole.
#[derive(Clone, Debug)]
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_len: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    /// Creates a hasher in the initial state, as if no bytes were fed yet.
    pub fn new() -> Self {
        Self {
            state: INITIAL_STATE,
            buffer: [0; 64],
            buffer_len: 0,
            total_len: 0,
        }
    }

    /// Resets the hasher so it can be reused for a new byte stream.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Number of message bytes fed so far, excluding padding.
    pub fn bytes_hashed(&self) -> u64 {
        self.total_len
    }

    /// Feeds `data` into the hasher. Empty slices are a no-op.
    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buffer_len > 0 {
            let take = (64 - self.buffer_len).min(data.len());
            self.buffer[self.buffer_len..self.buffer_len + take].copy_from_slice(&data[..take]);
            self.buffer_len += take;
            data = &data[take..];
            if self.buffer_len == 64 {
                let block = self.buffer;
                compress(&mut self.state, &block);
                self.buffer_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            compress(&mut self.state, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffer_len = data.len();
        }
    }

    /// Consumes the hasher and returns the 32-byte digest.
    pub fn finalize(mut self) -> [u8; DIGEST_LEN] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.push_padding_byte(0x80);
        while self.buffer_len != 56 {
            self.push_padding_byte(0);
        }
        for byte in bit_len.to_be_bytes() {
            self.push_padding_byte(byte);
        }
        debug_assert_eq!(self.buffer_len, 0);
        let mut digest = [0u8; DIGEST_LEN];
        for (index, word) in self.state.iter().enumerate() {
            digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        digest
    }

    /// Consumes the hasher and returns the digest as 64 lowercase hex chars.
    pub fn finalize_hex(self) -> String {
        digest_to_hex(&self.finalize())
    }

    /// Appends one padding byte, compressing a full block when one fills.
    /// Padding bytes are not counted in `total_len`.
    fn push_padding_byte(&mut self, byte: u8) {
        self.buffer[self.buffer_len] = byte;
        self.buffer_len += 1;
        if self.buffer_len == 64 {
            let block = self.buffer;
            compress(&mut self.state, &block);
            self.buffer_len = 0;
        }
    }
}

/// One SHA-256 compression over a 64-byte block, updating `state` in place.
fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (index, word) in w.iter_mut().take(16).enumerate() {
        let offset = index * 4;
        *word = u32::from_be_bytes([
            block[offset],
            block[offset + 1],
            block[offset + 2],
            block[offset + 3],
        ]);
    }
    for index in 16..64 {
        let s0 =
            w[index - 15].rotate_right(7) ^ w[index - 15].rotate_right(18) ^ (w[index - 15] >> 3);
        let s1 =
            w[index - 2].rotate_right(17) ^ w[index - 2].rotate_right(19) ^ (w[index - 2] >> 10);
        w[index] = w[index - 16]
            .wrapping_add(s0)
            .wrapping_add(w[index - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for index in 0..64 {
        let big_s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choice = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(big_s1)
            .wrapping_add(choice)
            .wrapping_add(K[index])
            .wrapping_add(w[index]);
        let big_s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = big_s0.wrapping_add(majority);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    for (word, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *word = word.wrapping_add(value);
    }
}

/// Computes the SHA-256 digest of `data` in one shot.
pub fn sha256(data: &[u8]) -> [u8; DIGEST_LEN] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize()
}

/// Computes the SHA-256 of `data` as 64 lowercase hex characters.
///
/// This is the form recorded alongside the dataset, e.g. in a checksum
/// sidecar or a backtest report header.
pub fn sha256_hex(data: &[u8]) -> String {
    digest_to_hex(&sha256(data))
}

/// Computes the SHA-256 of a string's UTF-8 bytes as lowercase hex.
pub fn sha256_hex_str(text: &str) -> String {
    sha256_hex(text.as_bytes())
}

/// Encodes a digest as 64 lowercase hex characters.
pub fn digest_to_hex(digest: &[u8; DIGEST_LEN]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(HEX_LEN);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Returns `true` when `data` hashes to `expected_hex`.
///
/// Comparison is case-insensitive on the expected value and rejects any
/// expected string that is not exactly 64 hex characters, so a truncated
/// or malformed checksum never silently passes.
pub fn verify_hex(data: &[u8], expected_hex: &str) -> bool {
    if expected_hex.len() != HEX_LEN || !expected_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    sha256_hex(data).eq_ignore_ascii_case(expected_hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_known_answer() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn abc_known_answer() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(sha256_hex_str("abc"), sha256_hex(b"abc"));
    }

    #[test]
    fn nist_two_block_known_answer() {
        // 56-byte NIST vector: padding spills into a second block.
        let message = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(message.len(), 56);
        assert_eq!(
            sha256_hex(message),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn quick_brown_fox_known_answer() {
        assert_eq!(
            sha256_hex_str("The quick brown fox jumps over the lazy dog"),
            "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
        );
    }

    #[test]
    fn million_a_known_answer() {
        let data = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_hex(&data),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn incremental_matches_one_shot_at_block_boundaries() {
        // Deterministic pseudo-random-ish bytes spanning several blocks.
        let data: Vec<u8> = (0..500u32)
            .map(|i| (i.wrapping_mul(37) >> 3) as u8)
            .collect();
        let expected = sha256(&data);
        for split in [0, 1, 55, 56, 57, 63, 64, 65, 119, 120, 128, 499, 500] {
            let mut hasher = Sha256::new();
            hasher.update(&data[..split]);
            hasher.update(&data[split..]);
            assert_eq!(hasher.bytes_hashed(), 500);
            assert_eq!(hasher.finalize(), expected, "split at {split}");
        }
        // Byte-at-a-time feeding agrees too.
        let mut hasher = Sha256::new();
        for byte in &data {
            hasher.update(&[*byte]);
        }
        assert_eq!(hasher.finalize_hex(), digest_to_hex(&expected));
    }

    #[test]
    fn hex_encoding_shape_and_digest_bytes() {
        let digest = sha256(b"abc");
        assert_eq!(digest.len(), DIGEST_LEN);
        assert_eq!(&digest[..4], &[0xba, 0x78, 0x16, 0xbf]);
        let hex = digest_to_hex(&digest);
        assert_eq!(hex.len(), HEX_LEN);
        assert!(hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    }

    #[test]
    fn verify_hex_accepts_match_and_rejects_mismatch() {
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify_hex(b"abc", expected));
        assert!(verify_hex(b"abc", &expected.to_ascii_uppercase()));
        assert!(!verify_hex(b"abd", expected));
        assert!(!verify_hex(b"abc", &expected[..63]));
        assert!(!verify_hex(b"abc", ""));
        let mut corrupted = expected.to_string();
        corrupted.replace_range(0..1, "z");
        assert!(!verify_hex(b"abc", &corrupted));
    }

    #[test]
    fn distinct_inputs_distinct_digests_and_reset_reuse() {
        assert_ne!(sha256(b"btcusdt_15m"), sha256(b"btcusdt_15n"));
        let mut hasher = Sha256::new();
        hasher.update(b"discarded");
        hasher.reset();
        assert_eq!(hasher.bytes_hashed(), 0);
        hasher.update(b"abc");
        assert_eq!(hasher.finalize(), sha256(b"abc"));
        assert_eq!(Sha256::default().finalize(), sha256(b""));
    }
}
