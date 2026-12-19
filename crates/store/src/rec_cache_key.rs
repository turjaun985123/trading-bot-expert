//! Cache keys for recorded-data backtest results.
//!
//! A cached walk-forward result is reusable only when the exact recorded
//! dataset bytes and every result-changing parameter match. This module
//! builds a deterministic canonical key from a dataset digest plus Step 4
//! parameters (BTCUSDT 15m, MA fast/slow, fee/slippage bps per side,
//! 30/7/7-day walk-forward), including closed-bar signal, next-open fill
//! and long-only conventions, plus a short digest for a cache file name.
//!
//! Honest limits: FNV-1a is a checksum, not cryptographic; it detects
//! accidental mismatch, not crafted collisions, so store/compare the
//! canonical string on a hit. A match says nothing about profitability.
//!
//! Honest limits: the digest is FNV-1a, a checksum, not a cryptographic
//! hash. It detects accidental mismatch; it does not resist crafted
//! collisions. The canonical string is therefore kept alongside the
//! digest and should be stored/compared when a cache hit matters. A key
//! match says nothing about profitability or correctness of the result.

use std::fmt;

/// Cache-key schema version; bump when the canonical format changes.
pub const CACHE_KEY_VERSION: u32 = 1;
/// Default fee per side for Step 4, in basis points.
pub const DEFAULT_FEE_BPS: u32 = 10;
/// Default slippage per side for Step 4, in basis points.
pub const DEFAULT_SLIPPAGE_BPS: u32 = 5;
/// Default walk-forward train window, in days.
pub const DEFAULT_TRAIN_DAYS: u32 = 30;
/// Default walk-forward test window, in days.
pub const DEFAULT_TEST_DAYS: u32 = 7;
/// Default walk-forward step, in days.
pub const DEFAULT_STEP_DAYS: u32 = 7;

const FNV1A64_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A64_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Why a cache key could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheKeyError {
    InvalidDatasetHash,
    InvalidSymbolOrInterval,
    InvalidMaPeriods,
    InvalidWindows,
    InvalidExtraParam,
}

impl CacheKeyError {
    /// Stable, human-readable description of the error.
    pub fn message(self) -> &'static str {
        match self {
            CacheKeyError::InvalidDatasetHash => "dataset hash must be 16 or 64 hex chars",
            CacheKeyError::InvalidSymbolOrInterval => "symbol/interval must be alphanumeric",
            CacheKeyError::InvalidMaPeriods => "fast period must be positive and below slow",
            CacheKeyError::InvalidWindows => "windows positive, step must not exceed test",
            CacheKeyError::InvalidExtraParam => "extra params need unique safe name/value",
        }
    }
}

impl fmt::Display for CacheKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for CacheKeyError {}

/// Parameters identifying a result: dataset hash/count, symbol/interval,
/// MA periods, fee/slippage bps, walk-forward days, sorted extra pairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheParams {
    pub dataset_hash: String,
    pub candle_count: usize,
    pub symbol: String,
    pub interval: String,
    pub fast: u32,
    pub slow: u32,
    pub fee_bps: u32,
    pub slippage_bps: u32,
    pub train_days: u32,
    pub test_days: u32,
    pub step_days: u32,
    pub extra: Vec<(String, String)>,
}

impl CacheParams {
    /// Step 4 defaults: BTCUSDT 15m, MA 9/21, 10+5 bps, 30/7/7 days.
    pub fn step4_default(dataset_hash: &str, candle_count: usize) -> Self {
        Self {
            dataset_hash: dataset_hash.to_string(),
            candle_count,
            symbol: "BTCUSDT".to_string(),
            interval: "15m".to_string(),
            fast: 9,
            slow: 21,
            fee_bps: DEFAULT_FEE_BPS,
            slippage_bps: DEFAULT_SLIPPAGE_BPS,
            train_days: DEFAULT_TRAIN_DAYS,
            test_days: DEFAULT_TEST_DAYS,
            step_days: DEFAULT_STEP_DAYS,
            extra: Vec::new(),
        }
    }

    /// Total cost per side in basis points (fee + slippage), saturating.
    pub fn total_cost_bps_per_side(&self) -> u32 {
        self.fee_bps.saturating_add(self.slippage_bps)
    }

    /// Validate and build the cache key.
    pub fn cache_key(&self) -> Result<CacheKey, CacheKeyError> {
        build_cache_key(self)
    }
}

/// A built cache key: canonical string plus its short digest.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    canonical: String,
    digest_hex: String,
}

impl CacheKey {
    /// Full canonical key string; store and compare this on a cache hit.
    pub fn canonical(&self) -> &str {
        &self.canonical
    }

    /// 16-hex-char FNV-1a digest of the canonical string.
    pub fn digest_hex(&self) -> &str {
        &self.digest_hex
    }

    /// Filesystem-safe cache file name derived from the digest.
    pub fn file_name(&self) -> String {
        format!("rec_backtest_v{CACHE_KEY_VERSION}_{}.json", self.digest_hex)
    }

    /// True when `other` has the identical canonical key, not just digest.
    pub fn matches(&self, other: &CacheKey) -> bool {
        self.canonical == other.canonical
    }
}

fn is_safe_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn normalized_hash(hash: &str) -> Result<String, CacheKeyError> {
    let valid_len = hash.len() == 16 || hash.len() == 64;
    if !valid_len || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CacheKeyError::InvalidDatasetHash);
    }
    Ok(hash.to_ascii_lowercase())
}

/// Build a cache key; fixed field order and rejected separators prevent
/// distinct parameter sets sharing a canonical string by boundary shifting.
pub fn build_cache_key(params: &CacheParams) -> Result<CacheKey, CacheKeyError> {
    let hash = normalized_hash(&params.dataset_hash)?;
    if !params.symbol.bytes().all(|b| b.is_ascii_alphanumeric())
        || params.symbol.is_empty()
        || !params.interval.bytes().all(|b| b.is_ascii_alphanumeric())
        || params.interval.is_empty()
    {
        return Err(CacheKeyError::InvalidSymbolOrInterval);
    }
    if params.fast == 0 || params.fast >= params.slow {
        return Err(CacheKeyError::InvalidMaPeriods);
    }
    if params.train_days == 0
        || params.test_days == 0
        || params.step_days == 0
        || params.step_days > params.test_days
    {
        return Err(CacheKeyError::InvalidWindows);
    }
    let mut extra = params.extra.clone();
    extra.sort();
    for pair in extra.windows(2) {
        if pair[0].0 == pair[1].0 {
            return Err(CacheKeyError::InvalidExtraParam);
        }
    }
    for (name, value) in &extra {
        if !is_safe_token(name) || !is_safe_token(value) {
            return Err(CacheKeyError::InvalidExtraParam);
        }
    }
    let mut canonical = format!(
        "v{CACHE_KEY_VERSION}|dataset={hash}|candles={}|symbol={}|interval={}\
         |fast={}|slow={}|fee_bps={}|slippage_bps={}|train_d={}|test_d={}\
         |step_d={}|signal=closed_bar|fill=next_open|long_only=1",
        params.candle_count,
        params.symbol.to_ascii_uppercase(),
        params.interval.to_ascii_lowercase(),
        params.fast,
        params.slow,
        params.fee_bps,
        params.slippage_bps,
        params.train_days,
        params.test_days,
        params.step_days,
    );
    for (name, value) in &extra {
        canonical.push_str(&format!("|{name}={value}"));
    }
    let digest_hex = format!("{:016x}", fnv1a64(canonical.as_bytes()));
    Ok(CacheKey {
        canonical,
        digest_hex,
    })
}

/// FNV-1a 64-bit checksum of `bytes` (not cryptographic; see module docs).
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut state = FNV1A64_OFFSET_BASIS;
    for &byte in bytes {
        state ^= u64::from(byte);
        state = state.wrapping_mul(FNV1A64_PRIME);
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef";

    fn params() -> CacheParams {
        CacheParams::step4_default(HASH, 8736)
    }

    #[test]
    fn default_key_is_deterministic_and_readable() {
        let a = params().cache_key().expect("valid params");
        let b = params().cache_key().expect("valid params");
        assert_eq!(a, b);
        assert!(a.matches(&b));
        assert!(a.canonical().contains("dataset=0123456789abcdef"));
        assert!(a.canonical().contains("fast=9|slow=21"));
        assert!(a.canonical().contains("fee_bps=10|slippage_bps=5"));
        assert!(a.canonical().contains("train_d=30|test_d=7|step_d=7"));
        assert_eq!(a.digest_hex().len(), 16);
        assert_eq!(params().total_cost_bps_per_side(), 15);
    }

    #[test]
    fn any_result_changing_param_changes_key() {
        let base = params().cache_key().expect("valid");
        let mutations: [fn(&mut CacheParams); 7] = [
            |p| p.dataset_hash = "fedcba9876543210".to_string(),
            |p| p.candle_count = 8735,
            |p| p.fast = 5,
            |p| p.slow = 50,
            |p| p.fee_bps = 0,
            |p| p.slippage_bps = 10,
            |p| p.train_days = 21,
        ];
        for mutate in mutations {
            let mut variant = params();
            mutate(&mut variant);
            let key = variant.cache_key().expect("valid variant");
            assert_ne!(key.canonical(), base.canonical());
            assert_ne!(key.digest_hex(), base.digest_hex());
        }
    }

    #[test]
    fn hash_case_and_symbol_case_are_normalized() {
        let mut p = params();
        p.dataset_hash = HASH.to_ascii_uppercase();
        p.symbol = "btcusdt".to_string();
        p.interval = "15M".to_string();
        assert_eq!(
            p.cache_key().expect("valid"),
            params().cache_key().expect("valid")
        );
    }

    #[test]
    fn extra_params_are_order_independent_but_significant() {
        let mut a = params();
        a.extra = vec![
            ("grid".to_string(), "v1".to_string()),
            ("seed".to_string(), "7".to_string()),
        ];
        let mut b = params();
        b.extra = vec![
            ("seed".to_string(), "7".to_string()),
            ("grid".to_string(), "v1".to_string()),
        ];
        assert_eq!(a.cache_key().expect("valid"), b.cache_key().expect("valid"));
        b.extra[0].1 = "8".to_string();
        assert_ne!(a.cache_key().expect("valid"), b.cache_key().expect("valid"));
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let mut p = params();
        p.dataset_hash = "xyz".to_string();
        assert_eq!(p.cache_key(), Err(CacheKeyError::InvalidDatasetHash));
        let mut p = params();
        p.dataset_hash = "0123456789abcdeg".to_string();
        assert_eq!(p.cache_key(), Err(CacheKeyError::InvalidDatasetHash));
        let mut p = params();
        p.fast = 21;
        assert_eq!(p.cache_key(), Err(CacheKeyError::InvalidMaPeriods));
        let mut p = params();
        p.step_days = 8;
        assert_eq!(p.cache_key(), Err(CacheKeyError::InvalidWindows));
        let mut p = params();
        p.symbol = "BTC|USDT".to_string();
        assert_eq!(p.cache_key(), Err(CacheKeyError::InvalidSymbolOrInterval));
    }

    #[test]
    fn unsafe_or_duplicate_extra_params_are_rejected() {
        let mut p = params();
        p.extra = vec![("a|b".to_string(), "1".to_string())];
        assert_eq!(p.cache_key(), Err(CacheKeyError::InvalidExtraParam));
        let mut p = params();
        p.extra = vec![
            ("grid".to_string(), "v1".to_string()),
            ("grid".to_string(), "v2".to_string()),
        ];
        assert_eq!(p.cache_key(), Err(CacheKeyError::InvalidExtraParam));
    }

    #[test]
    fn file_name_is_safe_and_digest_bound() {
        let key = params().cache_key().expect("valid");
        let name = key.file_name();
        assert!(name.starts_with("rec_backtest_v1_"));
        assert!(name.ends_with(".json"));
        assert!(name.contains(key.digest_hex()));
        assert!(!name.contains('/'));
        assert!(!name.contains('|'));
    }

    #[test]
    fn fnv1a64_known_vectors() {
        assert_eq!(fnv1a64(b""), FNV1A64_OFFSET_BASIS);
        // Published FNV-1a 64 test vector for "a".
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
