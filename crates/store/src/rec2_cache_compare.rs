//! Cache key for Step 5 strategy-comparison results.
//!
//! A cached comparison is only reusable when every input that could
//! change the numbers is identical. This module folds the three input
//! groups that define a comparison into one canonical string and a
//! short hash:
//!
//! 1. **Dataset identity** — SHA-256 hex digest of the recorded candle
//!    file, plus symbol, interval, and candle count as a cross-check
//!    against a mislabelled digest.
//! 2. **Parameter grid** — strategy family and every swept parameter
//!    with its candidate values (MA fast/slow, RSI period/entry/exit,
//!    regime-filter choice, ...).
//! 3. **Cost model** — fee and slippage in bps per side, so a result
//!    computed at 10 + 5 bps is never served for a 0 bps sensitivity
//!    run, or vice versa.
//!
//! Canonicalisation is order-insensitive: parameter names are sorted,
//! values are sorted and de-duplicated, and symbol/family/interval are
//! case-normalised. Grids differing only in written order share an
//! entry; any real difference in dataset, grid, or costs changes the
//! key.
//!
//! The hash is two FNV-1a 64-bit passes rendered as 32 hex characters.
//! It is a cache index, not a security primitive: dataset identity
//! rests on the SHA-256 digest inside the canonical string, and
//! callers should compare [`ComparisonCacheKey::canonical`] in full on
//! a hit. This module only names cache entries; it stores nothing,
//! runs no backtest, and says nothing about whether a result was good.

use std::collections::BTreeMap;
use std::fmt;

/// Maximum accepted fee or slippage, in basis points per side.
///
/// 1,000 bps is 10% per side, far above the Step 5 sensitivity levels
/// (0/5/10/15/20 bps). The bound catches unit mistakes (percent passed
/// where bps were expected) before they poison a cache entry.
pub const MAX_COST_BPS: u32 = 1_000;

/// Identity of the recorded dataset a comparison ran on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetId {
    /// SHA-256 of the candle file, as 64 hex characters.
    pub sha256_hex: String,
    /// Trading pair, e.g. `"BTCUSDT"` (case-normalised in the key).
    pub symbol: String,
    /// Bar interval, e.g. `"15m"` (case-normalised in the key).
    pub interval: String,
    /// Candle count (35,040 for the full 2025-12-01..2026-11-30 15m year).
    pub candle_count: u64,
}

/// One swept parameter of a strategy grid, e.g. `fast = [5, 9, 12, 21]`.
///
/// Values are integers; naturally fractional thresholds are scaled by
/// the caller (an ATR/close gate of 0.004 becomes `4` under a name like
/// `atr_gate_x1000`), keeping the canonical form free of float
/// formatting differences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridParam {
    /// Parameter name, e.g. `"fast"`, `"rsi_period"`, `"regime"`.
    pub name: String,
    /// Candidate values. Order and duplicates do not affect the key.
    pub values: Vec<i64>,
}

/// The parameter grid of one compared strategy family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridSpec {
    /// Strategy family, e.g. `"ma_crossover"`, `"rsi_reversion"`,
    /// `"rsi_regime"`, or `"buy_and_hold"`.
    pub family: String,
    /// Swept parameters; empty for a parameter-free family.
    pub params: Vec<GridParam>,
}

/// Trading-cost assumptions, per side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostModel {
    /// Exchange fee in basis points per side (Step 5 default: 10).
    pub fee_bps: u32,
    /// Slippage in basis points per side (Step 5 default: 5).
    pub slippage_bps: u32,
}

impl CostModel {
    /// The Step 5 default cost model: 10 bps fee + 5 bps slippage.
    pub fn step5_default() -> Self {
        Self {
            fee_bps: 10,
            slippage_bps: 5,
        }
    }

    /// Total cost per side in basis points (fee + slippage).
    pub fn total_bps_per_side(&self) -> u32 {
        self.fee_bps + self.slippage_bps
    }
}

/// Why a cache key could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheKeyError {
    /// Dataset digest was not exactly 64 hex characters.
    InvalidDatasetHash,
    /// Symbol, interval, family, or a parameter name was empty or
    /// contained a separator used by the canonical form.
    EmptyOrInvalidName(&'static str),
    /// Candle count was zero; an empty dataset has no comparison.
    EmptyDataset,
    /// A parameter had no candidate values.
    EmptyParamValues(String),
    /// The same parameter name appeared twice with different values.
    ConflictingParam(String),
    /// Fee or slippage exceeded [`MAX_COST_BPS`].
    CostOutOfRange {
        /// Which cost was out of range: `"fee_bps"` or `"slippage_bps"`.
        field: &'static str,
        /// The rejected value.
        value: u32,
    },
}

impl fmt::Display for CacheKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDatasetHash => write!(f, "dataset hash must be 64 hex characters"),
            Self::EmptyOrInvalidName(field) => {
                write!(f, "{field} must be non-empty and separator-free")
            }
            Self::EmptyDataset => write!(f, "candle count must be positive"),
            Self::EmptyParamValues(name) => write!(f, "parameter {name} has no values"),
            Self::ConflictingParam(name) => {
                write!(f, "parameter {name} given twice with different values")
            }
            Self::CostOutOfRange { field, value } => {
                write!(f, "{field}={value} exceeds {MAX_COST_BPS} bps")
            }
        }
    }
}

impl std::error::Error for CacheKeyError {}

/// A built cache key: the full canonical string plus its short hash.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ComparisonCacheKey {
    canonical: String,
    hash_hex: String,
}

impl ComparisonCacheKey {
    /// Builds a key from dataset identity, grid, and costs.
    ///
    /// # Errors
    ///
    /// Returns [`CacheKeyError`] if the digest is not 64 hex
    /// characters, any name is empty or contains a canonical-form
    /// separator (`|`, `=`, `,`, `;`), the candle count is zero, a
    /// parameter has no values or is repeated with different values,
    /// or a cost exceeds [`MAX_COST_BPS`].
    pub fn build(
        dataset: &DatasetId,
        grid: &GridSpec,
        costs: &CostModel,
    ) -> Result<Self, CacheKeyError> {
        let canonical = canonical_string(dataset, grid, costs)?;
        let hash_hex = hash128_hex(canonical.as_bytes());
        Ok(Self {
            canonical,
            hash_hex,
        })
    }

    /// Full canonical description of the comparison inputs. Store this
    /// beside any cached result and compare it in full on a hit; the
    /// hash alone is only an index.
    pub fn canonical(&self) -> &str {
        &self.canonical
    }

    /// 32-hex-character hash of the canonical string.
    pub fn hash_hex(&self) -> &str {
        &self.hash_hex
    }

    /// File name for the cached result, e.g. `cmp-<32 hex>.json`.
    pub fn file_name(&self) -> String {
        format!("cmp-{}.json", self.hash_hex)
    }

    /// True when `other` describes exactly the same comparison inputs.
    /// Compares canonical strings, not just hashes, so a hash
    /// collision can never alias two different comparisons.
    pub fn matches(&self, other: &Self) -> bool {
        self.canonical == other.canonical
    }
}

impl fmt::Display for ComparisonCacheKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cmp-{}", self.hash_hex)
    }
}

/// Validates a name field and returns its normalised form: trimmed,
/// then upper-cased for symbols, lower-cased for everything else.
fn normalise_name(raw: &str, field: &'static str, upper: bool) -> Result<String, CacheKeyError> {
    let trimmed = raw.trim();
    let invalid = trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| matches!(c, '|' | '=' | ',' | ';') || c.is_whitespace());
    if invalid {
        return Err(CacheKeyError::EmptyOrInvalidName(field));
    }
    Ok(if upper {
        trimmed.to_ascii_uppercase()
    } else {
        trimmed.to_ascii_lowercase()
    })
}

/// Renders dataset + grid + costs as one canonical string, e.g.
/// `cmpv1|data=<sha256>|sym=BTCUSDT|int=15m|n=35040|fam=ma_crossover|`
/// `fast=5,9,12,21;slow=21,30,50,100|fee=10|slip=5`. The `cmpv1`
/// prefix versions the format so a future change cannot collide with
/// entries written by this version.
fn canonical_string(
    dataset: &DatasetId,
    grid: &GridSpec,
    costs: &CostModel,
) -> Result<String, CacheKeyError> {
    let digest = dataset.sha256_hex.trim().to_ascii_lowercase();
    if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(CacheKeyError::InvalidDatasetHash);
    }
    if dataset.candle_count == 0 {
        return Err(CacheKeyError::EmptyDataset);
    }
    let symbol = normalise_name(&dataset.symbol, "symbol", true)?;
    let interval = normalise_name(&dataset.interval, "interval", false)?;
    let family = normalise_name(&grid.family, "family", false)?;
    for (field, value) in [
        ("fee_bps", costs.fee_bps),
        ("slippage_bps", costs.slippage_bps),
    ] {
        if value > MAX_COST_BPS {
            return Err(CacheKeyError::CostOutOfRange { field, value });
        }
    }

    // BTreeMap gives name-sorted parameters; values are sorted and
    // de-duplicated per parameter.
    let mut params: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for param in &grid.params {
        let name = normalise_name(&param.name, "param name", false)?;
        if param.values.is_empty() {
            return Err(CacheKeyError::EmptyParamValues(name));
        }
        let mut values = param.values.clone();
        values.sort_unstable();
        values.dedup();
        match params.get(&name) {
            Some(existing) if *existing != values => {
                return Err(CacheKeyError::ConflictingParam(name));
            }
            Some(_) => {}
            None => {
                params.insert(name, values);
            }
        }
    }
    let grid_part = params
        .iter()
        .map(|(name, values)| {
            let joined = values
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(",");
            format!("{name}={joined}")
        })
        .collect::<Vec<_>>()
        .join(";");

    Ok(format!(
        "cmpv1|data={digest}|sym={symbol}|int={interval}|n={}|fam={family}|{grid_part}|fee={}|slip={}",
        dataset.candle_count, costs.fee_bps, costs.slippage_bps
    ))
}

/// Two FNV-1a 64-bit passes (different offset bases) as 32 hex chars.
fn hash128_hex(bytes: &[u8]) -> String {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut a: u64 = 0xcbf2_9ce4_8422_2325;
    let mut b: u64 = 0x8422_2325_cbf2_9ce4;
    for &byte in bytes {
        a = (a ^ u64::from(byte)).wrapping_mul(PRIME);
        b = (b ^ u64::from(byte).rotate_left(1)).wrapping_mul(PRIME);
    }
    format!("{a:016x}{b:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dataset() -> DatasetId {
        DatasetId {
            sha256_hex: "a".repeat(64),
            symbol: "BTCUSDT".to_string(),
            interval: "15m".to_string(),
            candle_count: 35_040,
        }
    }

    fn param(name: &str, values: &[i64]) -> GridParam {
        GridParam {
            name: name.to_string(),
            values: values.to_vec(),
        }
    }

    fn ma_grid() -> GridSpec {
        GridSpec {
            family: "ma_crossover".to_string(),
            params: vec![
                param("fast", &[5, 9, 12, 21]),
                param("slow", &[21, 30, 50, 100]),
            ],
        }
    }

    fn build(ds: &DatasetId, grid: &GridSpec, costs: &CostModel) -> ComparisonCacheKey {
        ComparisonCacheKey::build(ds, grid, costs).expect("valid inputs")
    }

    fn key() -> ComparisonCacheKey {
        build(&dataset(), &ma_grid(), &CostModel::step5_default())
    }

    #[test]
    fn deterministic_and_well_formed() {
        let first = key();
        assert_eq!(first, key());
        assert!(first.matches(&key()));
        assert_eq!(first.hash_hex().len(), 32);
        assert!(first.hash_hex().chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(first.file_name(), format!("cmp-{}.json", first.hash_hex()));
        assert!(first.canonical().starts_with("cmpv1|data="));
        assert!(first.canonical().contains("n=35040"));
        assert!(first
            .canonical()
            .contains("fast=5,9,12,21;slow=21,30,50,100"));
        assert!(first.canonical().ends_with("fee=10|slip=5"));
    }

    #[test]
    fn order_case_and_duplicates_do_not_change_key() {
        let mut shuffled = ma_grid();
        shuffled.family = " MA_Crossover ".to_string();
        shuffled.params = vec![
            param("slow", &[100, 21, 50, 30, 21]),
            param("FAST", &[21, 5, 12, 9, 9]),
            param("fast", &[5, 9, 12, 21]),
        ];
        let mut ds = dataset();
        ds.symbol = "btcusdt".to_string();
        ds.sha256_hex = "A".repeat(64);
        assert_eq!(key(), build(&ds, &shuffled, &CostModel::step5_default()));
    }

    #[test]
    fn dataset_change_changes_key() {
        let costs = CostModel::step5_default();
        let mut ds = dataset();
        ds.sha256_hex = "b".repeat(64);
        let other = build(&ds, &ma_grid(), &costs);
        assert_ne!(key().hash_hex(), other.hash_hex());
        assert!(!key().matches(&other));
        // Same digest, different candle count: still a different
        // comparison (guards against a mislabelled digest).
        let mut shorter = dataset();
        shorter.candle_count = 8_736;
        assert_ne!(
            key().hash_hex(),
            build(&shorter, &ma_grid(), &costs).hash_hex()
        );
    }

    #[test]
    fn grid_change_changes_key() {
        let costs = CostModel::step5_default();
        let mut grid = ma_grid();
        grid.params[0].values.push(3);
        assert_ne!(
            key().hash_hex(),
            build(&dataset(), &grid, &costs).hash_hex()
        );
        // Different family, identical parameters: still differs.
        let mut renamed = ma_grid();
        renamed.family = "rsi_reversion".to_string();
        assert_ne!(
            key().hash_hex(),
            build(&dataset(), &renamed, &costs).hash_hex()
        );
    }

    #[test]
    fn cost_change_changes_key() {
        // Sensitivity levels must never share a cache entry.
        for total in [0_u32, 5, 15, 20] {
            let costs = CostModel {
                fee_bps: total,
                slippage_bps: 0,
            };
            let other = build(&dataset(), &ma_grid(), &costs);
            assert_ne!(key().hash_hex(), other.hash_hex(), "total={total}");
        }
        // Same total, different fee/slippage split: still different,
        // because the two are reported separately.
        let split = CostModel {
            fee_bps: 5,
            slippage_bps: 10,
        };
        assert_eq!(split.total_bps_per_side(), 15);
        assert_ne!(
            key().hash_hex(),
            build(&dataset(), &ma_grid(), &split).hash_hex()
        );
    }

    #[test]
    fn empty_grid_family_is_allowed() {
        let hold = GridSpec {
            family: "buy_and_hold".to_string(),
            params: Vec::new(),
        };
        let built = build(&dataset(), &hold, &CostModel::step5_default());
        assert!(built.canonical().contains("fam=buy_and_hold||fee=10"));
        assert_ne!(built.hash_hex(), key().hash_hex());
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let costs = CostModel::step5_default();
        let mut ds = dataset();
        ds.sha256_hex = "abc".to_string();
        assert_eq!(
            ComparisonCacheKey::build(&ds, &ma_grid(), &costs),
            Err(CacheKeyError::InvalidDatasetHash)
        );
        let mut ds = dataset();
        ds.candle_count = 0;
        assert_eq!(
            ComparisonCacheKey::build(&ds, &ma_grid(), &costs),
            Err(CacheKeyError::EmptyDataset)
        );
        let mut grid = ma_grid();
        grid.params[0].values.clear();
        assert!(matches!(
            ComparisonCacheKey::build(&dataset(), &grid, &costs),
            Err(CacheKeyError::EmptyParamValues(_))
        ));
        let mut grid = ma_grid();
        grid.params.push(param("fast", &[7]));
        assert!(matches!(
            ComparisonCacheKey::build(&dataset(), &grid, &costs),
            Err(CacheKeyError::ConflictingParam(_))
        ));
        let pricey = CostModel {
            fee_bps: MAX_COST_BPS + 1,
            slippage_bps: 5,
        };
        assert!(matches!(
            ComparisonCacheKey::build(&dataset(), &ma_grid(), &pricey),
            Err(CacheKeyError::CostOutOfRange { .. })
        ));
        let mut grid = ma_grid();
        grid.family = "ma|crossover".to_string();
        assert!(matches!(
            ComparisonCacheKey::build(&dataset(), &grid, &costs),
            Err(CacheKeyError::EmptyOrInvalidName(_))
        ));
    }
}
