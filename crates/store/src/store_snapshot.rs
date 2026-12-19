//! Account snapshot records and snapshot diffing.
//!
//! A snapshot captures the balances of one account at one instant. Amounts
//! are stored as scaled integers (`i128` minor units, see [`SCALE`]) rather
//! than floats, so records compare and diff exactly with no rounding drift.
//! This module is market-agnostic and standalone: it performs no network
//! calls, holds no credentials, and knows nothing about any exchange. A
//! snapshot may originate from a testnet account, a paper account, or a
//! backtest, distinguished only by its free-form `source` label.

use std::collections::BTreeMap;
use std::fmt;

/// Minor units per whole unit: amounts are scaled by 10^8, matching the
/// eight-decimal precision common for crypto asset balances.
pub const SCALE: i128 = 100_000_000;

/// Maximum number of distinct asset balances accepted in one snapshot.
pub const MAX_BALANCES: usize = 1_024;

/// Maximum length, in bytes, of an asset symbol such as `BTC` or `USDT`.
pub const MAX_ASSET_LEN: usize = 32;

/// Maximum length, in bytes, of an account identifier or source label.
pub const MAX_LABEL_LEN: usize = 64;

/// Errors returned when building, parsing, or diffing snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotError {
    /// The account identifier was empty.
    EmptyAccountId,
    /// An account identifier or source label exceeded [`MAX_LABEL_LEN`].
    LabelTooLong,
    /// An account identifier or source label held a disallowed character.
    InvalidLabel,
    /// An asset symbol was empty.
    EmptyAsset,
    /// An asset symbol exceeded [`MAX_ASSET_LEN`].
    AssetTooLong,
    /// An asset symbol held a character other than ASCII alphanumerics.
    InvalidAsset,
    /// A free or locked amount was negative for the named asset.
    NegativeAmount {
        /// The asset whose amount was negative.
        asset: String,
    },
    /// More than [`MAX_BALANCES`] distinct assets were supplied.
    TooManyBalances,
    /// A checked arithmetic operation overflowed `i128`/`i64`.
    Overflow,
    /// Two snapshots from different accounts were diffed against each other.
    AccountMismatch {
        /// Account of the earlier snapshot.
        from_account: String,
        /// Account of the later snapshot.
        to_account: String,
    },
    /// No snapshot with this id exists in the store.
    SnapshotNotFound(u64),
    /// A snapshot with this id already exists in the store.
    DuplicateSnapshotId(u64),
    /// A text record or scaled amount could not be parsed.
    InvalidRecord(&'static str),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyAccountId => write!(f, "account id is empty"),
            Self::LabelTooLong => write!(f, "label exceeds {MAX_LABEL_LEN} bytes"),
            Self::InvalidLabel => write!(f, "label contains a disallowed character"),
            Self::EmptyAsset => write!(f, "asset symbol is empty"),
            Self::AssetTooLong => write!(f, "asset symbol exceeds {MAX_ASSET_LEN} bytes"),
            Self::InvalidAsset => write!(f, "asset symbol is not ASCII alphanumeric"),
            Self::NegativeAmount { asset } => write!(f, "negative amount for asset {asset}"),
            Self::TooManyBalances => write!(f, "more than {MAX_BALANCES} distinct assets"),
            Self::Overflow => write!(f, "arithmetic overflow"),
            Self::AccountMismatch {
                from_account,
                to_account,
            } => write!(f, "account mismatch: {from_account} versus {to_account}"),
            Self::SnapshotNotFound(id) => write!(f, "snapshot {id} not found"),
            Self::DuplicateSnapshotId(id) => write!(f, "snapshot {id} already exists"),
            Self::InvalidRecord(reason) => write!(f, "invalid record: {reason}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Normalizes an asset symbol: trims whitespace and uppercases it.
///
/// # Errors
/// Returns [`SnapshotError::EmptyAsset`], [`SnapshotError::AssetTooLong`], or
/// [`SnapshotError::InvalidAsset`] for symbols that are empty, too long, or
/// contain characters other than ASCII alphanumerics.
pub fn normalize_asset(asset: &str) -> Result<String, SnapshotError> {
    let trimmed = asset.trim();
    if trimmed.is_empty() {
        return Err(SnapshotError::EmptyAsset);
    }
    if trimmed.len() > MAX_ASSET_LEN {
        return Err(SnapshotError::AssetTooLong);
    }
    if !trimmed.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(SnapshotError::InvalidAsset);
    }
    Ok(trimmed.to_ascii_uppercase())
}

/// Validates an account identifier or source label.
///
/// Labels may contain ASCII alphanumerics plus `.`, `_`, and `-`, which keeps
/// them safe to embed in the single-line record format without escaping.
///
/// # Errors
/// Returns [`SnapshotError::EmptyAccountId`] for an empty label,
/// [`SnapshotError::LabelTooLong`] when it exceeds [`MAX_LABEL_LEN`], and
/// [`SnapshotError::InvalidLabel`] for a disallowed character.
pub fn validate_label(label: &str) -> Result<String, SnapshotError> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(SnapshotError::EmptyAccountId);
    }
    if trimmed.len() > MAX_LABEL_LEN {
        return Err(SnapshotError::LabelTooLong);
    }
    let allowed = trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !allowed {
        return Err(SnapshotError::InvalidLabel);
    }
    Ok(trimmed.to_string())
}

/// Formats a scaled amount with exactly eight decimal places.
///
/// For example, `150_000_000` becomes `"1.50000000"` and `-1` becomes
/// `"-0.00000001"`.
pub fn format_scaled(amount: i128) -> String {
    let sign = if amount < 0 { "-" } else { "" };
    let magnitude = amount.checked_abs().unwrap_or(i128::MAX);
    let whole = magnitude / SCALE;
    let fraction = magnitude % SCALE;
    format!("{sign}{whole}.{fraction:08}")
}

/// Parses a decimal string into a scaled amount.
///
/// Accepts an optional sign, an integer part, and up to eight fractional
/// digits, for example `"1.5"`, `"-0.00000001"`, or `"42"`.
///
/// # Errors
/// Returns [`SnapshotError::InvalidRecord`] for malformed input and
/// [`SnapshotError::Overflow`] when the value does not fit in `i128`.
pub fn parse_scaled(text: &str) -> Result<i128, SnapshotError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(SnapshotError::InvalidRecord("empty amount"));
    }
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if digits.is_empty() {
        return Err(SnapshotError::InvalidRecord("sign without digits"));
    }
    let (whole_text, fraction_text) = match digits.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (digits, ""),
    };
    if whole_text.is_empty() && fraction_text.is_empty() {
        return Err(SnapshotError::InvalidRecord("no digits"));
    }
    if fraction_text.len() > 8 {
        return Err(SnapshotError::InvalidRecord("more than 8 decimals"));
    }
    if !whole_text.bytes().all(|b| b.is_ascii_digit())
        || !fraction_text.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(SnapshotError::InvalidRecord("non-digit in amount"));
    }
    let whole: i128 = if whole_text.is_empty() {
        0
    } else {
        whole_text.parse().map_err(|_| SnapshotError::Overflow)?
    };
    let mut fraction: i128 = if fraction_text.is_empty() {
        0
    } else {
        fraction_text
            .parse()
            .map_err(|_| SnapshotError::InvalidRecord("bad fraction"))?
    };
    for _ in fraction_text.len()..8 {
        fraction = fraction.checked_mul(10).ok_or(SnapshotError::Overflow)?;
    }
    let magnitude = whole
        .checked_mul(SCALE)
        .and_then(|scaled| scaled.checked_add(fraction))
        .ok_or(SnapshotError::Overflow)?;
    if negative {
        magnitude.checked_neg().ok_or(SnapshotError::Overflow)
    } else {
        Ok(magnitude)
    }
}

/// One asset balance inside a snapshot, in scaled minor units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetBalance {
    /// Normalized (uppercase) asset symbol, for example `BTC`.
    pub asset: String,
    /// Amount available for trading, scaled by [`SCALE`], never negative.
    pub free: i128,
    /// Amount locked in open orders, scaled by [`SCALE`], never negative.
    pub locked: i128,
}

impl AssetBalance {
    /// Creates a balance, normalizing the asset symbol.
    ///
    /// # Errors
    /// Returns an error for an invalid symbol, a negative amount, or a
    /// free-plus-locked total that overflows `i128`.
    pub fn new(asset: &str, free: i128, locked: i128) -> Result<Self, SnapshotError> {
        let balance = Self {
            asset: normalize_asset(asset)?,
            free,
            locked,
        };
        balance.validate()?;
        Ok(balance)
    }

    /// Checks this balance's invariants. Useful after direct field mutation,
    /// since the fields are public.
    ///
    /// # Errors
    /// Returns an error for an invalid symbol, a negative amount, or an
    /// overflowing total.
    pub fn validate(&self) -> Result<(), SnapshotError> {
        normalize_asset(&self.asset)?;
        if self.free < 0 || self.locked < 0 {
            return Err(SnapshotError::NegativeAmount {
                asset: self.asset.clone(),
            });
        }
        self.total()?;
        Ok(())
    }

    /// Returns `free + locked` with checked arithmetic.
    ///
    /// # Errors
    /// Returns [`SnapshotError::Overflow`] if the sum exceeds `i128`.
    pub fn total(&self) -> Result<i128, SnapshotError> {
        self.free
            .checked_add(self.locked)
            .ok_or(SnapshotError::Overflow)
    }

    /// Returns true when both free and locked amounts are zero.
    pub fn is_zero(&self) -> bool {
        self.free == 0 && self.locked == 0
    }
}

/// A point-in-time record of one account's balances.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSnapshot {
    /// Caller-assigned unique identifier for this snapshot.
    pub id: u64,
    /// Account this snapshot belongs to, for example `paper-1`.
    pub account_id: String,
    /// When the snapshot was taken, in milliseconds since the Unix epoch.
    pub taken_at_ms: i64,
    /// Origin label, for example `binance-testnet` or `paper`.
    pub source: String,
    /// Balances sorted by asset symbol, one entry per distinct asset.
    pub balances: Vec<AssetBalance>,
}

impl AccountSnapshot {
    /// Creates a normalized snapshot.
    ///
    /// Duplicate asset entries are merged by summing their free and locked
    /// amounts, balances are sorted by symbol, and an empty `source`
    /// becomes `"unknown"`.
    ///
    /// # Errors
    /// Returns an error for an invalid account id, source, or balance, for
    /// too many distinct assets, or for arithmetic overflow while merging.
    pub fn new(
        id: u64,
        account_id: &str,
        taken_at_ms: i64,
        source: &str,
        balances: Vec<AssetBalance>,
    ) -> Result<Self, SnapshotError> {
        let raw = Self {
            id,
            account_id: account_id.to_string(),
            taken_at_ms,
            source: source.to_string(),
            balances,
        };
        raw.normalized()
    }

    /// Returns a normalized copy: validated labels, merged duplicate assets,
    /// and balances sorted by symbol.
    ///
    /// # Errors
    /// Returns an error for invalid labels or balances, too many distinct
    /// assets, or arithmetic overflow while merging.
    pub fn normalized(&self) -> Result<Self, SnapshotError> {
        let account_id = validate_label(&self.account_id)?;
        let source = if self.source.trim().is_empty() {
            "unknown".to_string()
        } else {
            validate_label(&self.source)?
        };
        let merged = balance_map(self)?;
        if merged.len() > MAX_BALANCES {
            return Err(SnapshotError::TooManyBalances);
        }
        let balances = merged
            .into_iter()
            .map(|(asset, (free, locked))| AssetBalance {
                asset,
                free,
                locked,
            })
            .collect();
        Ok(Self {
            id: self.id,
            account_id,
            taken_at_ms: self.taken_at_ms,
            source,
            balances,
        })
    }

    /// Checks this snapshot's invariants without normalizing it.
    ///
    /// # Errors
    /// Returns an error for invalid labels or balances, or for more than
    /// [`MAX_BALANCES`] balance entries.
    pub fn validate(&self) -> Result<(), SnapshotError> {
        validate_label(&self.account_id)?;
        if !self.source.trim().is_empty() {
            validate_label(&self.source)?;
        }
        if self.balances.len() > MAX_BALANCES {
            return Err(SnapshotError::TooManyBalances);
        }
        for balance in &self.balances {
            balance.validate()?;
        }
        Ok(())
    }

    /// Looks up one asset balance. The symbol is matched case-insensitively.
    pub fn balance(&self, asset: &str) -> Option<&AssetBalance> {
        let wanted = normalize_asset(asset).ok()?;
        self.balances
            .iter()
            .find(|entry| normalize_asset(&entry.asset).is_ok_and(|symbol| symbol == wanted))
    }

    /// Returns the total (free plus locked) amount for one asset, if held.
    pub fn total_for(&self, asset: &str) -> Option<i128> {
        self.balance(asset).and_then(|entry| entry.total().ok())
    }

    /// Returns the number of distinct assets in this snapshot.
    pub fn asset_count(&self) -> usize {
        self.balances.len()
    }

    /// Returns how many assets hold a non-zero total.
    pub fn non_zero_count(&self) -> usize {
        self.balances
            .iter()
            .filter(|entry| !entry.is_zero())
            .count()
    }

    /// Returns true when the snapshot holds no balance entries.
    pub fn is_empty(&self) -> bool {
        self.balances.is_empty()
    }

    /// Diffs this snapshot against a later one from the same account.
    ///
    /// # Errors
    /// See [`diff_snapshots`].
    pub fn diff_to(
        &self,
        later: &Self,
        include_unchanged: bool,
    ) -> Result<SnapshotDiff, SnapshotError> {
        diff_snapshots(self, later, include_unchanged)
    }

    /// Encodes this snapshot as one pipe-delimited text line:
    /// `v1|<id>|<taken_at_ms>|<account>|<source>|<asset>:<free>:<locked>;...`
    ///
    /// The snapshot is normalized first, so the line is canonical.
    ///
    /// # Errors
    /// Returns an error if the snapshot cannot be normalized.
    pub fn encode_line(&self) -> Result<String, SnapshotError> {
        let snapshot = self.normalized()?;
        let entries: Vec<String> = snapshot
            .balances
            .iter()
            .map(|entry| format!("{}:{}:{}", entry.asset, entry.free, entry.locked))
            .collect();
        Ok(format!(
            "v1|{}|{}|{}|{}|{}",
            snapshot.id,
            snapshot.taken_at_ms,
            snapshot.account_id,
            snapshot.source,
            entries.join(";")
        ))
    }

    /// Decodes a line produced by [`AccountSnapshot::encode_line`].
    ///
    /// # Errors
    /// Returns [`SnapshotError::InvalidRecord`] for malformed lines, or the
    /// normalization error for semantically invalid contents.
    pub fn decode_line(line: &str) -> Result<Self, SnapshotError> {
        let parts: Vec<&str> = line.trim().split('|').collect();
        if parts.len() != 6 {
            return Err(SnapshotError::InvalidRecord("expected 6 fields"));
        }
        if parts[0] != "v1" {
            return Err(SnapshotError::InvalidRecord("unknown version"));
        }
        let id: u64 = parts[1]
            .parse()
            .map_err(|_| SnapshotError::InvalidRecord("bad id"))?;
        let taken_at_ms: i64 = parts[2]
            .parse()
            .map_err(|_| SnapshotError::InvalidRecord("bad timestamp"))?;
        let mut balances = Vec::new();
        if !parts[5].is_empty() {
            for entry in parts[5].split(';') {
                let fields: Vec<&str> = entry.split(':').collect();
                if fields.len() != 3 {
                    return Err(SnapshotError::InvalidRecord("bad balance entry"));
                }
                let free: i128 = fields[1]
                    .parse()
                    .map_err(|_| SnapshotError::InvalidRecord("bad free amount"))?;
                let locked: i128 = fields[2]
                    .parse()
                    .map_err(|_| SnapshotError::InvalidRecord("bad locked amount"))?;
                balances.push(AssetBalance::new(fields[0], free, locked)?);
            }
        }
        Self::new(id, parts[3], taken_at_ms, parts[4], balances)
    }
}

/// Merges a snapshot's balances into a map keyed by normalized symbol.
///
/// Duplicate assets are summed with checked arithmetic. This is the shared
/// core of normalization and diffing, so both tolerate unsorted or
/// duplicated input produced by direct field mutation.
///
/// # Errors
/// Returns an error for an invalid balance or arithmetic overflow.
pub fn balance_map(
    snapshot: &AccountSnapshot,
) -> Result<BTreeMap<String, (i128, i128)>, SnapshotError> {
    let mut map: BTreeMap<String, (i128, i128)> = BTreeMap::new();
    for balance in &snapshot.balances {
        balance.validate()?;
        let asset = normalize_asset(&balance.asset)?;
        let entry = map.entry(asset).or_insert((0, 0));
        entry.0 = entry
            .0
            .checked_add(balance.free)
            .ok_or(SnapshotError::Overflow)?;
        entry.1 = entry
            .1
            .checked_add(balance.locked)
            .ok_or(SnapshotError::Overflow)?;
        entry
            .0
            .checked_add(entry.1)
            .ok_or(SnapshotError::Overflow)?;
    }
    Ok(map)
}

/// How one asset changed between two snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// The asset appears only in the later snapshot.
    Added,
    /// The asset appears only in the earlier snapshot.
    Removed,
    /// The asset is in both snapshots with different amounts.
    Changed,
    /// The asset is in both snapshots with identical amounts.
    Unchanged,
}

/// The change in one asset between two snapshots. All amounts are scaled
/// minor units; deltas are `after - before` and may be negative.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalanceChange {
    /// Normalized asset symbol.
    pub asset: String,
    /// Classification of this change.
    pub kind: ChangeKind,
    /// Free amount in the earlier snapshot (zero when added).
    pub before_free: i128,
    /// Free amount in the later snapshot (zero when removed).
    pub after_free: i128,
    /// `after_free - before_free`.
    pub delta_free: i128,
    /// Locked amount in the earlier snapshot (zero when added).
    pub before_locked: i128,
    /// Locked amount in the later snapshot (zero when removed).
    pub after_locked: i128,
    /// `after_locked - before_locked`.
    pub delta_locked: i128,
    /// Total amount in the earlier snapshot (zero when added).
    pub before_total: i128,
    /// Total amount in the later snapshot (zero when removed).
    pub after_total: i128,
    /// `after_total - before_total`.
    pub delta_total: i128,
}

impl BalanceChange {
    /// Returns true when the absolute total delta exceeds `threshold`
    /// (in scaled minor units). A negative threshold is treated as zero.
    pub fn is_material(&self, threshold: i128) -> bool {
        let magnitude = self.delta_total.checked_abs().unwrap_or(i128::MAX);
        magnitude > threshold.max(0)
    }
}

/// The full difference between two snapshots of the same account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotDiff {
    /// Id of the earlier snapshot.
    pub from_id: u64,
    /// Id of the later snapshot.
    pub to_id: u64,
    /// Account both snapshots belong to.
    pub account_id: String,
    /// Timestamp of the earlier snapshot, in milliseconds.
    pub from_ms: i64,
    /// Timestamp of the later snapshot, in milliseconds.
    pub to_ms: i64,
    /// `to_ms - from_ms`; negative if the later snapshot is older.
    pub elapsed_ms: i64,
    /// Per-asset changes sorted by symbol.
    pub changes: Vec<BalanceChange>,
}

impl SnapshotDiff {
    /// Returns true when no asset was added, removed, or changed.
    pub fn has_changes(&self) -> bool {
        self.changes
            .iter()
            .any(|change| change.kind != ChangeKind::Unchanged)
    }

    /// Returns true when [`SnapshotDiff::has_changes`] is false.
    pub fn is_empty(&self) -> bool {
        !self.has_changes()
    }

    /// Returns the changes of one kind, in symbol order.
    pub fn changes_of_kind(&self, kind: ChangeKind) -> Vec<&BalanceChange> {
        self.changes
            .iter()
            .filter(|change| change.kind == kind)
            .collect()
    }

    /// Returns how many assets were added.
    pub fn added_count(&self) -> usize {
        self.changes_of_kind(ChangeKind::Added).len()
    }

    /// Returns how many assets were removed.
    pub fn removed_count(&self) -> usize {
        self.changes_of_kind(ChangeKind::Removed).len()
    }

    /// Returns how many assets changed amount.
    pub fn changed_count(&self) -> usize {
        self.changes_of_kind(ChangeKind::Changed).len()
    }

    /// Looks up the change for one asset, matched case-insensitively.
    /// Returns `None` when the asset is absent or was unchanged and
    /// unchanged entries were excluded from the diff.
    pub fn change_for(&self, asset: &str) -> Option<&BalanceChange> {
        let wanted = normalize_asset(asset).ok()?;
        self.changes.iter().find(|change| change.asset == wanted)
    }

    /// Returns the change with the largest absolute total delta, if any
    /// asset actually changed. Ties resolve to the first symbol in order.
    pub fn largest_abs_delta(&self) -> Option<&BalanceChange> {
        self.changes
            .iter()
            .filter(|change| change.kind != ChangeKind::Unchanged)
            .max_by_key(|change| change.delta_total.checked_abs().unwrap_or(i128::MAX))
    }

    /// Returns material changes whose absolute total delta exceeds
    /// `threshold` scaled minor units.
    pub fn material_changes(&self, threshold: i128) -> Vec<&BalanceChange> {
        self.changes
            .iter()
            .filter(|change| change.is_material(threshold))
            .collect()
    }
}

/// Diffs two snapshots of the same account.
///
/// Assets present in only one snapshot are reported as added or removed
/// with a zero baseline. Unchanged assets are included only when
/// `include_unchanged` is true.
///
/// # Errors
/// Returns [`SnapshotError::AccountMismatch`] for snapshots of different
/// accounts, an error for invalid balances, or
/// [`SnapshotError::Overflow`] for arithmetic overflow.
pub fn diff_snapshots(
    earlier: &AccountSnapshot,
    later: &AccountSnapshot,
    include_unchanged: bool,
) -> Result<SnapshotDiff, SnapshotError> {
    let from_account = validate_label(&earlier.account_id)?;
    let to_account = validate_label(&later.account_id)?;
    if from_account != to_account {
        return Err(SnapshotError::AccountMismatch {
            from_account,
            to_account,
        });
    }
    let before = balance_map(earlier)?;
    let after = balance_map(later)?;
    let mut assets: Vec<&String> = before.keys().chain(after.keys()).collect();
    assets.sort();
    assets.dedup();

    let mut changes = Vec::new();
    for asset in assets {
        let (before_free, before_locked) = before.get(asset).copied().unwrap_or((0, 0));
        let (after_free, after_locked) = after.get(asset).copied().unwrap_or((0, 0));
        let kind = match (before.contains_key(asset), after.contains_key(asset)) {
            (false, true) => ChangeKind::Added,
            (true, false) => ChangeKind::Removed,
            _ if before_free == after_free && before_locked == after_locked => {
                ChangeKind::Unchanged
            }
            _ => ChangeKind::Changed,
        };
        if kind == ChangeKind::Unchanged && !include_unchanged {
            continue;
        }
        let before_total = before_free
            .checked_add(before_locked)
            .ok_or(SnapshotError::Overflow)?;
        let after_total = after_free
            .checked_add(after_locked)
            .ok_or(SnapshotError::Overflow)?;
        changes.push(BalanceChange {
            asset: asset.clone(),
            kind,
            before_free,
            after_free,
            delta_free: after_free
                .checked_sub(before_free)
                .ok_or(SnapshotError::Overflow)?,
            before_locked,
            after_locked,
            delta_locked: after_locked
                .checked_sub(before_locked)
                .ok_or(SnapshotError::Overflow)?,
            before_total,
            after_total,
            delta_total: after_total
                .checked_sub(before_total)
                .ok_or(SnapshotError::Overflow)?,
        });
    }

    Ok(SnapshotDiff {
        from_id: earlier.id,
        to_id: later.id,
        account_id: from_account,
        from_ms: earlier.taken_at_ms,
        to_ms: later.taken_at_ms,
        elapsed_ms: later
            .taken_at_ms
            .checked_sub(earlier.taken_at_ms)
            .ok_or(SnapshotError::Overflow)?,
        changes,
    })
}

/// An in-memory collection of snapshots, keyed by unique snapshot id.
///
/// This is the foundation-layer store: durable persistence can later replay
/// [`AccountSnapshot::encode_line`] records into the same shape.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotStore {
    /// Stored snapshots in insertion order.
    pub snapshots: Vec<AccountSnapshot>,
}

impl SnapshotStore {
    /// Creates an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a snapshot after normalizing it.
    ///
    /// # Errors
    /// Returns [`SnapshotError::DuplicateSnapshotId`] when the id is taken,
    /// or the normalization error for invalid contents.
    pub fn push(&mut self, snapshot: AccountSnapshot) -> Result<(), SnapshotError> {
        let snapshot = snapshot.normalized()?;
        if self.get(snapshot.id).is_some() {
            return Err(SnapshotError::DuplicateSnapshotId(snapshot.id));
        }
        self.snapshots.push(snapshot);
        Ok(())
    }

    /// Returns the snapshot with this id, if present.
    pub fn get(&self, id: u64) -> Option<&AccountSnapshot> {
        self.snapshots.iter().find(|snapshot| snapshot.id == id)
    }

    /// Returns the most recent snapshot for an account, breaking timestamp
    /// ties by the larger id. Returns `None` for an unknown account.
    pub fn latest(&self, account_id: &str) -> Option<&AccountSnapshot> {
        let wanted = validate_label(account_id).ok()?;
        self.snapshots
            .iter()
            .filter(|snapshot| snapshot.account_id == wanted)
            .max_by_key(|snapshot| (snapshot.taken_at_ms, snapshot.id))
    }

    /// Returns all snapshots for an account in insertion order.
    pub fn snapshots_for(&self, account_id: &str) -> Vec<&AccountSnapshot> {
        match validate_label(account_id) {
            Ok(wanted) => self
                .snapshots
                .iter()
                .filter(|snapshot| snapshot.account_id == wanted)
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Diffs two stored snapshots by id.
    ///
    /// # Errors
    /// Returns [`SnapshotError::SnapshotNotFound`] for an unknown id, or
    /// the error from [`diff_snapshots`].
    pub fn diff_between(
        &self,
        from_id: u64,
        to_id: u64,
        include_unchanged: bool,
    ) -> Result<SnapshotDiff, SnapshotError> {
        let earlier = self
            .get(from_id)
            .ok_or(SnapshotError::SnapshotNotFound(from_id))?;
        let later = self
            .get(to_id)
            .ok_or(SnapshotError::SnapshotNotFound(to_id))?;
        diff_snapshots(earlier, later, include_unchanged)
    }

    /// Diffs the two most recent snapshots of an account.
    ///
    /// Returns `Ok(None)` when the account has fewer than two snapshots.
    ///
    /// # Errors
    /// Returns the error from [`diff_snapshots`] when both exist.
    pub fn diff_latest_two(
        &self,
        account_id: &str,
        include_unchanged: bool,
    ) -> Result<Option<SnapshotDiff>, SnapshotError> {
        let mut mine = self.snapshots_for(account_id);
        mine.sort_by_key(|snapshot| (snapshot.taken_at_ms, snapshot.id));
        if mine.len() < 2 {
            return Ok(None);
        }
        let earlier = mine[mine.len() - 2];
        let later = mine[mine.len() - 1];
        diff_snapshots(earlier, later, include_unchanged).map(Some)
    }

    /// Drops the oldest-inserted snapshots so at most `keep` remain.
    /// Returns how many were dropped.
    pub fn retain_last(&mut self, keep: usize) -> usize {
        if self.snapshots.len() <= keep {
            return 0;
        }
        let drop_count = self.snapshots.len() - keep;
        self.snapshots.drain(..drop_count);
        drop_count
    }

    /// Returns how many snapshots are stored.
    pub fn len(&self) -> usize {
        self.snapshots.len()
    }

    /// Returns true when no snapshots are stored.
    pub fn is_empty(&self) -> bool {
        self.snapshots.is_empty()
    }

    /// Removes every stored snapshot.
    pub fn clear(&mut self) {
        self.snapshots.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn balance(asset: &str, free: i128, locked: i128) -> AssetBalance {
        AssetBalance::new(asset, free, locked).expect("valid test balance")
    }

    fn snapshot(id: u64, taken_at_ms: i64, balances: Vec<AssetBalance>) -> AccountSnapshot {
        AccountSnapshot::new(id, "paper-1", taken_at_ms, "paper", balances)
            .expect("valid test snapshot")
    }

    #[test]
    fn new_merges_duplicates_and_sorts() {
        let snap = snapshot(
            1,
            1_000,
            vec![
                balance("usdt", 500, 0),
                balance("BTC", 100, 50),
                balance("USDT", 250, 25),
            ],
        );
        assert_eq!(snap.asset_count(), 2);
        assert_eq!(snap.balances[0].asset, "BTC");
        assert_eq!(snap.balances[1].asset, "USDT");
        assert_eq!(snap.total_for("usdt"), Some(775));
        assert_eq!(snap.total_for("ETH"), None);
        assert_eq!(snap.non_zero_count(), 2);
    }

    #[test]
    fn diff_reports_added_removed_and_changed() {
        let earlier = snapshot(
            1,
            1_000,
            vec![
                balance("BTC", 100, 0),
                balance("ETH", 200, 0),
                balance("USDT", 1_000, 100),
            ],
        );
        let later = snapshot(
            2,
            61_000,
            vec![
                balance("BTC", 100, 0),
                balance("SOL", 300, 0),
                balance("USDT", 900, 100),
            ],
        );
        let diff = earlier.diff_to(&later, false).expect("diff succeeds");
        assert_eq!(diff.elapsed_ms, 60_000);
        assert!(diff.has_changes());
        assert_eq!(diff.added_count(), 1);
        assert_eq!(diff.removed_count(), 1);
        assert_eq!(diff.changed_count(), 1);
        assert!(diff.change_for("BTC").is_none());

        let usdt = diff.change_for("usdt").expect("usdt change");
        assert_eq!(usdt.kind, ChangeKind::Changed);
        assert_eq!(usdt.delta_free, -100);
        assert_eq!(usdt.delta_total, -100);
        assert!(usdt.is_material(99));
        assert!(!usdt.is_material(100));

        let eth = diff.change_for("ETH").expect("eth change");
        assert_eq!(eth.kind, ChangeKind::Removed);
        assert_eq!(eth.delta_total, -200);
        let largest = diff.largest_abs_delta().expect("largest change");
        assert_eq!(largest.asset, "SOL");
        assert_eq!(diff.material_changes(150).len(), 2);
    }

    #[test]
    fn diff_of_identical_snapshots_is_empty() {
        let first = snapshot(1, 0, vec![balance("BTC", 5, 5)]);
        let second = snapshot(2, 10, vec![balance("BTC", 5, 5)]);
        let diff = diff_snapshots(&first, &second, false).expect("diff succeeds");
        assert!(diff.is_empty());
        assert!(diff.changes.is_empty());
        assert!(diff.largest_abs_delta().is_none());

        let with_unchanged = diff_snapshots(&first, &second, true).expect("diff succeeds");
        assert_eq!(with_unchanged.changes.len(), 1);
        assert_eq!(with_unchanged.changes[0].kind, ChangeKind::Unchanged);

        let empty_a = snapshot(3, 0, Vec::new());
        let empty_b = snapshot(4, 0, Vec::new());
        assert!(empty_a.is_empty());
        assert!(diff_snapshots(&empty_a, &empty_b, true)
            .expect("empty diff")
            .is_empty());
    }

    #[test]
    fn diff_rejects_different_accounts() {
        let mine = snapshot(1, 0, vec![balance("BTC", 1, 0)]);
        let other =
            AccountSnapshot::new(2, "paper-2", 0, "paper", Vec::new()).expect("valid snapshot");
        let result = diff_snapshots(&mine, &other, false);
        assert!(matches!(result, Err(SnapshotError::AccountMismatch { .. })));
    }

    #[test]
    fn encode_decode_round_trip() {
        let snap = snapshot(
            7,
            -5,
            vec![balance("BTC", 150_000_000, 1), balance("USDT", 0, 0)],
        );
        let line = snap.encode_line().expect("encode succeeds");
        assert_eq!(line, "v1|7|-5|paper-1|paper|BTC:150000000:1;USDT:0:0");
        let decoded = AccountSnapshot::decode_line(&line).expect("decode succeeds");
        assert_eq!(decoded, snap);

        let empty = snapshot(8, 0, Vec::new());
        let empty_line = empty.encode_line().expect("encode empty");
        assert_eq!(
            AccountSnapshot::decode_line(&empty_line).expect("decode empty"),
            empty
        );
        assert!(AccountSnapshot::decode_line("").is_err());
        assert!(AccountSnapshot::decode_line("v2|1|0|a|b|").is_err());
        assert!(AccountSnapshot::decode_line("v1|x|0|a|b|").is_err());
        assert!(AccountSnapshot::decode_line("v1|1|0|a|b|BTC:1").is_err());
        assert!(AccountSnapshot::decode_line("v1|1|0|a|b|BTC:-1:0").is_err());
    }

    #[test]
    fn scaled_amounts_parse_and_format() {
        assert_eq!(parse_scaled("1.5"), Ok(150_000_000));
        assert_eq!(parse_scaled("-0.00000001"), Ok(-1));
        assert_eq!(parse_scaled("42"), Ok(4_200_000_000));
        assert_eq!(parse_scaled(".25"), Ok(25_000_000));
        assert_eq!(parse_scaled("+3"), Ok(300_000_000));
        assert!(parse_scaled("").is_err());
        assert!(parse_scaled("-").is_err());
        assert!(parse_scaled(".").is_err());
        assert!(parse_scaled("1.000000001").is_err());
        assert!(parse_scaled("1.2.3").is_err());
        assert!(parse_scaled("abc").is_err());

        assert_eq!(format_scaled(150_000_000), "1.50000000");
        assert_eq!(format_scaled(-1), "-0.00000001");
        assert_eq!(format_scaled(0), "0.00000000");
        let value = parse_scaled("123.45678901").expect("parse succeeds");
        assert_eq!(format_scaled(value), "123.45678901");
    }

    #[test]
    fn invalid_inputs_are_rejected_without_panicking() {
        assert_eq!(normalize_asset("  "), Err(SnapshotError::EmptyAsset));
        assert_eq!(normalize_asset("BT C"), Err(SnapshotError::InvalidAsset));
        assert_eq!(normalize_asset("btc"), Ok("BTC".to_string()));
        assert!(AssetBalance::new("BTC", -1, 0).is_err());
        assert!(AssetBalance::new("BTC", i128::MAX, 1).is_err());
        assert!(AccountSnapshot::new(1, "", 0, "paper", Vec::new()).is_err());
        assert!(AccountSnapshot::new(1, "bad|id", 0, "paper", Vec::new()).is_err());

        let defaulted = AccountSnapshot::new(1, "paper-1", 0, "", Vec::new()).expect("valid");
        assert_eq!(defaulted.source, "unknown");

        let overflow = snapshot(1, 0, vec![balance("BTC", i128::MAX, 0)]);
        let mut mutated = overflow.clone();
        mutated.balances.push(balance("BTC", 1, 0));
        assert_eq!(mutated.normalized(), Err(SnapshotError::Overflow));
        assert_eq!(
            diff_snapshots(&overflow, &mutated, false),
            Err(SnapshotError::Overflow)
        );
    }

    #[test]
    fn store_tracks_latest_and_diffs() {
        let mut store = SnapshotStore::new();
        assert!(store.is_empty());
        assert!(store.latest("paper-1").is_none());
        assert_eq!(
            store
                .diff_latest_two("paper-1", false)
                .expect("no diff yet"),
            None
        );

        store
            .push(snapshot(1, 100, vec![balance("BTC", 100, 0)]))
            .expect("push first");
        store
            .push(snapshot(2, 300, vec![balance("BTC", 130, 0)]))
            .expect("push second");
        store
            .push(snapshot(3, 200, vec![balance("BTC", 120, 0)]))
            .expect("push third");
        assert_eq!(store.len(), 3);
        assert_eq!(store.latest("paper-1").map(|snap| snap.id), Some(2));
        assert_eq!(store.snapshots_for("paper-1").len(), 3);
        assert!(store.snapshots_for("nobody").is_empty());

        let duplicate = store.push(snapshot(2, 400, Vec::new()));
        assert_eq!(duplicate, Err(SnapshotError::DuplicateSnapshotId(2)));
        assert_eq!(
            store.diff_between(1, 99, false),
            Err(SnapshotError::SnapshotNotFound(99))
        );

        let diff = store
            .diff_latest_two("paper-1", false)
            .expect("diff succeeds")
            .expect("two snapshots exist");
        assert_eq!(diff.from_id, 3);
        assert_eq!(diff.to_id, 2);
        assert_eq!(
            diff.change_for("BTC").map(|change| change.delta_total),
            Some(10)
        );

        assert_eq!(store.retain_last(2), 1);
        assert_eq!(store.len(), 2);
        assert!(store.get(1).is_none());
        assert_eq!(store.retain_last(5), 0);
        store.clear();
        assert!(store.is_empty());
    }
}
