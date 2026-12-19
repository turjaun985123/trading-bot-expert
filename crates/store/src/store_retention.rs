//! Retention policy: deciding which stored records to prune.
//!
//! This module is deliberately storage-agnostic. It never deletes anything;
//! it only inspects lightweight record metadata (id, kind, creation time,
//! size, pinned flag) and produces a deterministic [`RetentionPlan`] listing
//! the records a caller may prune, each with a reason. The caller owns the
//! actual deletion and may dry-run, log, or archive before applying a plan.
//!
//! Rules are per [`RecordKind`]: a maximum age, a maximum count, and a
//! maximum total size, plus a `min_keep` floor that always protects the
//! newest records of a kind. An optional global byte cap is applied last,
//! pruning the oldest unprotected records first. Pinned records are never
//! pruned unless the policy explicitly opts in via `prune_pinned`.
//!
//! All arithmetic is checked or saturating, timestamps in the future are
//! treated as age zero (never expired), and empty inputs yield an empty plan
//! rather than panicking. Time is supplied by the caller as Unix seconds so
//! the policy is pure and trivially testable.

/// Seconds in one day, for building age limits from day counts.
pub const SECONDS_PER_DAY: u64 = 86_400;

/// The category of a stored record, used to select its retention rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RecordKind {
    /// Raw market tick / trade prints; usually high volume, short lived.
    Tick,
    /// OHLCV candles.
    Candle,
    /// Orders placed (paper/testnet in this project).
    Order,
    /// Order fills / executions.
    Fill,
    /// Periodic position or balance snapshots.
    PositionSnapshot,
    /// Strategy signals that were evaluated.
    Signal,
    /// Backtest run summaries.
    BacktestRun,
    /// Application log lines persisted to the store.
    Log,
    /// Audit trail entries; typically retained the longest.
    Audit,
}

impl RecordKind {
    /// Every record kind, in declaration order.
    pub fn all() -> [RecordKind; 9] {
        [
            RecordKind::Tick,
            RecordKind::Candle,
            RecordKind::Order,
            RecordKind::Fill,
            RecordKind::PositionSnapshot,
            RecordKind::Signal,
            RecordKind::BacktestRun,
            RecordKind::Log,
            RecordKind::Audit,
        ]
    }

    /// Stable lowercase name, suitable for config files and logs.
    pub fn as_str(self) -> &'static str {
        match self {
            RecordKind::Tick => "tick",
            RecordKind::Candle => "candle",
            RecordKind::Order => "order",
            RecordKind::Fill => "fill",
            RecordKind::PositionSnapshot => "position_snapshot",
            RecordKind::Signal => "signal",
            RecordKind::BacktestRun => "backtest_run",
            RecordKind::Log => "log",
            RecordKind::Audit => "audit",
        }
    }

    /// Parse a kind from its [`RecordKind::as_str`] name.
    pub fn from_name(name: &str) -> Option<RecordKind> {
        for kind in RecordKind::all() {
            if kind.as_str() == name {
                return Some(kind);
            }
        }
        None
    }
}

/// Retention limits for a single [`RecordKind`].
///
/// A `None` limit means "unbounded" for that dimension. `min_keep` is a
/// floor: the newest `min_keep` records of the kind are always protected,
/// even if they are expired or over a size cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionRule {
    /// The kind this rule applies to.
    pub kind: RecordKind,
    /// Prune records older than this many seconds, if set.
    pub max_age_secs: Option<u64>,
    /// Keep at most this many records of the kind (newest first), if set.
    pub max_count: Option<usize>,
    /// Prune oldest records once the kind exceeds this many bytes, if set.
    pub max_total_bytes: Option<u64>,
    /// Always keep at least this many newest records of the kind.
    pub min_keep: usize,
}

impl RetentionRule {
    /// A rule with no limits at all (keeps everything).
    pub fn unlimited(kind: RecordKind) -> RetentionRule {
        RetentionRule {
            kind,
            max_age_secs: None,
            max_count: None,
            max_total_bytes: None,
            min_keep: 0,
        }
    }

    /// A rule that only limits age, expressed in whole days.
    ///
    /// Returns `None` if `days * SECONDS_PER_DAY` would overflow.
    pub fn max_age_days(kind: RecordKind, days: u64) -> Option<RetentionRule> {
        let secs = days.checked_mul(SECONDS_PER_DAY)?;
        let mut rule = RetentionRule::unlimited(kind);
        rule.max_age_secs = Some(secs);
        Some(rule)
    }

    /// Builder: set the maximum age in seconds.
    pub fn with_max_age_secs(mut self, secs: u64) -> RetentionRule {
        self.max_age_secs = Some(secs);
        self
    }

    /// Builder: set the maximum record count.
    pub fn with_max_count(mut self, count: usize) -> RetentionRule {
        self.max_count = Some(count);
        self
    }

    /// Builder: set the maximum total bytes for the kind.
    pub fn with_max_total_bytes(mut self, bytes: u64) -> RetentionRule {
        self.max_total_bytes = Some(bytes);
        self
    }

    /// Builder: set the always-keep floor.
    pub fn with_min_keep(mut self, min_keep: usize) -> RetentionRule {
        self.min_keep = min_keep;
        self
    }

    /// True when the rule imposes no limit and protects nothing extra.
    pub fn is_unlimited(self) -> bool {
        self.max_age_secs.is_none() && self.max_count.is_none() && self.max_total_bytes.is_none()
    }
}

/// Lightweight metadata about one stored record, as seen by the policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordMeta {
    /// Caller-defined unique identifier (e.g. a database row id).
    pub id: u64,
    /// Category of the record.
    pub kind: RecordKind,
    /// Creation time as Unix seconds.
    pub created_at_secs: i64,
    /// Approximate stored size in bytes (0 is allowed).
    pub size_bytes: u64,
    /// Pinned records are exempt from pruning unless the policy opts in.
    pub pinned: bool,
}

impl RecordMeta {
    /// Create metadata for an unpinned record.
    pub fn new(id: u64, kind: RecordKind, created_at_secs: i64, size_bytes: u64) -> RecordMeta {
        RecordMeta {
            id,
            kind,
            created_at_secs,
            size_bytes,
            pinned: false,
        }
    }

    /// Builder: mark the record pinned (or unpin it).
    pub fn with_pinned(mut self, pinned: bool) -> RecordMeta {
        self.pinned = pinned;
        self
    }

    /// Age at `now_secs`, clamped to zero for future-dated records.
    pub fn age_secs(self, now_secs: i64) -> i64 {
        now_secs.saturating_sub(self.created_at_secs).max(0)
    }
}

/// Why a record was selected for pruning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PruneReason {
    /// Older than the rule's `max_age_secs`.
    Expired,
    /// Beyond the rule's `max_count` (newest records are kept).
    CountExceeded,
    /// The kind's total size exceeded `max_total_bytes`.
    SizeExceeded,
    /// The store-wide `global_max_bytes` cap forced this prune.
    GlobalSizeExceeded,
}

impl PruneReason {
    /// Stable lowercase name for logs and reports.
    pub fn as_str(self) -> &'static str {
        match self {
            PruneReason::Expired => "expired",
            PruneReason::CountExceeded => "count_exceeded",
            PruneReason::SizeExceeded => "size_exceeded",
            PruneReason::GlobalSizeExceeded => "global_size_exceeded",
        }
    }
}

/// One record selected for pruning, with its reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PruneDecision {
    /// Id of the record to prune.
    pub record_id: u64,
    /// Kind of the record.
    pub kind: RecordKind,
    /// Why it was selected.
    pub reason: PruneReason,
    /// Age of the record at planning time, in seconds (never negative).
    pub age_secs: i64,
    /// Size that pruning this record would reclaim, in bytes.
    pub size_bytes: u64,
}

/// The result of applying a policy: what to prune and what remains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionPlan {
    /// Records to prune, oldest first (ties broken by id), for determinism.
    pub decisions: Vec<PruneDecision>,
    /// Number of records kept.
    pub kept_count: usize,
    /// Total bytes of kept records (saturating sum).
    pub kept_bytes: u64,
    /// Total bytes pruning would reclaim (saturating sum).
    pub pruned_bytes: u64,
}

impl RetentionPlan {
    /// An empty plan (nothing to prune, nothing seen).
    pub fn empty() -> RetentionPlan {
        RetentionPlan {
            decisions: Vec::new(),
            kept_count: 0,
            kept_bytes: 0,
            pruned_bytes: 0,
        }
    }

    /// True when nothing is selected for pruning.
    pub fn is_empty(&self) -> bool {
        self.decisions.is_empty()
    }

    /// Ids of records to prune, in plan order.
    pub fn prune_ids(&self) -> Vec<u64> {
        self.decisions.iter().map(|d| d.record_id).collect()
    }

    /// How many records were selected for the given reason.
    pub fn count_for_reason(&self, reason: PruneReason) -> usize {
        let mut count = 0usize;
        for decision in &self.decisions {
            if decision.reason == reason {
                count = count.saturating_add(1);
            }
        }
        count
    }
}

/// A problem found by [`RetentionPolicy::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionError {
    /// Two rules target the same kind; only the first would be used.
    DuplicateRule(RecordKind),
    /// `min_keep` exceeds `max_count`, so the count cap can never be met.
    MinKeepExceedsMaxCount(RecordKind),
    /// A zero `max_count` with a non-zero `min_keep` is contradictory.
    ZeroMaxCountWithMinKeep(RecordKind),
}

impl RetentionError {
    /// Human-readable description of the problem.
    pub fn message(self) -> String {
        match self {
            RetentionError::DuplicateRule(kind) => {
                format!("duplicate retention rule for kind '{}'", kind.as_str())
            }
            RetentionError::MinKeepExceedsMaxCount(kind) => {
                format!("min_keep exceeds max_count for kind '{}'", kind.as_str())
            }
            RetentionError::ZeroMaxCountWithMinKeep(kind) => {
                format!(
                    "max_count is zero but min_keep is set for kind '{}'",
                    kind.as_str()
                )
            }
        }
    }
}

/// A complete retention policy: per-kind rules plus a global size cap.
///
/// Kinds without a rule are kept forever (subject only to the global cap).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionPolicy {
    /// Per-kind rules; at most one rule per kind (see `validate`).
    pub rules: Vec<RetentionRule>,
    /// Optional store-wide byte cap, applied after per-kind rules.
    pub global_max_bytes: Option<u64>,
    /// When false (the default), pinned records are never pruned.
    pub prune_pinned: bool,
}

impl Default for RetentionPolicy {
    fn default() -> RetentionPolicy {
        RetentionPolicy::default_policy()
    }
}

impl RetentionPolicy {
    /// A policy with no rules and no global cap: keep everything.
    pub fn keep_everything() -> RetentionPolicy {
        RetentionPolicy {
            rules: Vec::new(),
            global_max_bytes: None,
            prune_pinned: false,
        }
    }

    /// Sensible defaults for a paper/testnet trading bot store.
    ///
    /// Ticks and logs churn fast; orders, fills, and audit entries are the
    /// records worth keeping for review, so they get long horizons and a
    /// `min_keep` floor. These are starting points, not guarantees.
    pub fn default_policy() -> RetentionPolicy {
        let day = SECONDS_PER_DAY;
        RetentionPolicy {
            rules: vec![
                RetentionRule::unlimited(RecordKind::Tick)
                    .with_max_age_secs(7 * day)
                    .with_max_count(1_000_000),
                RetentionRule::unlimited(RecordKind::Candle)
                    .with_max_age_secs(365 * day)
                    .with_min_keep(1_000),
                RetentionRule::unlimited(RecordKind::Order)
                    .with_max_age_secs(730 * day)
                    .with_min_keep(100),
                RetentionRule::unlimited(RecordKind::Fill)
                    .with_max_age_secs(730 * day)
                    .with_min_keep(100),
                RetentionRule::unlimited(RecordKind::PositionSnapshot)
                    .with_max_age_secs(90 * day)
                    .with_min_keep(100),
                RetentionRule::unlimited(RecordKind::Signal)
                    .with_max_age_secs(180 * day)
                    .with_min_keep(100),
                RetentionRule::unlimited(RecordKind::BacktestRun)
                    .with_max_count(200)
                    .with_min_keep(10),
                RetentionRule::unlimited(RecordKind::Log)
                    .with_max_age_secs(30 * day)
                    .with_max_count(100_000),
                RetentionRule::unlimited(RecordKind::Audit)
                    .with_max_age_secs(1_825 * day)
                    .with_min_keep(100),
            ],
            global_max_bytes: None,
            prune_pinned: false,
        }
    }

    /// The rule for `kind`, if one is configured.
    pub fn rule_for(&self, kind: RecordKind) -> Option<RetentionRule> {
        self.rules.iter().copied().find(|rule| rule.kind == kind)
    }

    /// Insert a rule, replacing any existing rule for the same kind.
    pub fn upsert_rule(&mut self, rule: RetentionRule) {
        if let Some(existing) = self.rules.iter_mut().find(|r| r.kind == rule.kind) {
            *existing = rule;
        } else {
            self.rules.push(rule);
        }
    }

    /// Remove the rule for `kind`; returns true if one was present.
    pub fn remove_rule(&mut self, kind: RecordKind) -> bool {
        let before = self.rules.len();
        self.rules.retain(|rule| rule.kind != kind);
        self.rules.len() != before
    }

    /// Check the policy for contradictions. Empty result means valid.
    pub fn validate(&self) -> Vec<RetentionError> {
        let mut errors = Vec::new();
        for (index, rule) in self.rules.iter().enumerate() {
            if self.rules[..index].iter().any(|r| r.kind == rule.kind) {
                errors.push(RetentionError::DuplicateRule(rule.kind));
            }
            if let Some(max_count) = rule.max_count {
                if max_count == 0 && rule.min_keep > 0 {
                    errors.push(RetentionError::ZeroMaxCountWithMinKeep(rule.kind));
                } else if rule.min_keep > max_count {
                    errors.push(RetentionError::MinKeepExceedsMaxCount(rule.kind));
                }
            }
        }
        errors
    }

    /// Plan which of `records` to prune as of `now_secs` (Unix seconds).
    ///
    /// Per-kind rules run first (age, then count, then per-kind size),
    /// always protecting pinned records (unless `prune_pinned`) and the
    /// newest `min_keep` records of each kind. The global byte cap runs
    /// last over whatever remains, oldest unprotected records first; if
    /// only protected records remain, the cap may stay exceeded rather
    /// than violating a protection.
    pub fn plan_prune(&self, records: &[RecordMeta], now_secs: i64) -> RetentionPlan {
        if records.is_empty() {
            return RetentionPlan::empty();
        }

        // Rank within kind: 0 = newest. Ties broken by larger id first.
        let mut order: Vec<usize> = (0..records.len()).collect();
        order.sort_by(|&a, &b| {
            let (ra, rb) = (records[a], records[b]);
            ra.kind
                .cmp(&rb.kind)
                .then(rb.created_at_secs.cmp(&ra.created_at_secs))
                .then(rb.id.cmp(&ra.id))
        });

        let mut rank = vec![0usize; records.len()];
        let mut current_kind: Option<RecordKind> = None;
        let mut next_rank = 0usize;
        for &index in &order {
            if current_kind != Some(records[index].kind) {
                current_kind = Some(records[index].kind);
                next_rank = 0;
            }
            rank[index] = next_rank;
            next_rank = next_rank.saturating_add(1);
        }

        let protected = |index: usize| -> bool {
            let record = records[index];
            if record.pinned && !self.prune_pinned {
                return true;
            }
            match self.rule_for(record.kind) {
                Some(rule) => rank[index] < rule.min_keep,
                None => false,
            }
        };

        let mut reason: Vec<Option<PruneReason>> = vec![None; records.len()];

        // Per-kind pass, newest first so size accounting keeps the newest.
        let mut kind_bytes: Vec<(RecordKind, u64)> = Vec::new();
        for &index in &order {
            let record = records[index];
            if protected(index) {
                add_kind_bytes(&mut kind_bytes, record.kind, record.size_bytes);
                continue;
            }
            let rule = match self.rule_for(record.kind) {
                Some(rule) => rule,
                None => {
                    add_kind_bytes(&mut kind_bytes, record.kind, record.size_bytes);
                    continue;
                }
            };
            let age = record.age_secs(now_secs);
            let expired = match rule.max_age_secs {
                Some(max_age) => age > 0 && (age as u64) > max_age,
                None => false,
            };
            if expired {
                reason[index] = Some(PruneReason::Expired);
                continue;
            }
            if let Some(max_count) = rule.max_count {
                if rank[index] >= max_count {
                    reason[index] = Some(PruneReason::CountExceeded);
                    continue;
                }
            }
            if let Some(max_bytes) = rule.max_total_bytes {
                let used = kind_bytes_for(&kind_bytes, record.kind);
                if used.saturating_add(record.size_bytes) > max_bytes {
                    reason[index] = Some(PruneReason::SizeExceeded);
                    continue;
                }
            }
            add_kind_bytes(&mut kind_bytes, record.kind, record.size_bytes);
        }

        // Global cap pass over survivors, oldest unprotected first.
        if let Some(global_max) = self.global_max_bytes {
            let mut kept_bytes: u64 = 0;
            for (index, record) in records.iter().enumerate() {
                if reason[index].is_none() {
                    kept_bytes = kept_bytes.saturating_add(record.size_bytes);
                }
            }
            if kept_bytes > global_max {
                let mut oldest_first: Vec<usize> = Vec::new();
                for (index, _) in records.iter().enumerate() {
                    if reason[index].is_none() && !protected(index) {
                        oldest_first.push(index);
                    }
                }
                oldest_first.sort_by(|&a, &b| {
                    let (ra, rb) = (records[a], records[b]);
                    ra.created_at_secs
                        .cmp(&rb.created_at_secs)
                        .then(ra.id.cmp(&rb.id))
                });
                for index in oldest_first {
                    if kept_bytes <= global_max {
                        break;
                    }
                    reason[index] = Some(PruneReason::GlobalSizeExceeded);
                    kept_bytes = kept_bytes.saturating_sub(records[index].size_bytes);
                }
            }
        }

        // Assemble the plan, decisions oldest first for determinism.
        let mut decision_indexes: Vec<usize> = Vec::new();
        for (index, _) in records.iter().enumerate() {
            if reason[index].is_some() {
                decision_indexes.push(index);
            }
        }
        decision_indexes.sort_by(|&a, &b| {
            let (ra, rb) = (records[a], records[b]);
            ra.created_at_secs
                .cmp(&rb.created_at_secs)
                .then(ra.id.cmp(&rb.id))
        });

        let mut plan = RetentionPlan::empty();
        for index in decision_indexes {
            let record = records[index];
            if let Some(why) = reason[index] {
                plan.pruned_bytes = plan.pruned_bytes.saturating_add(record.size_bytes);
                plan.decisions.push(PruneDecision {
                    record_id: record.id,
                    kind: record.kind,
                    reason: why,
                    age_secs: record.age_secs(now_secs),
                    size_bytes: record.size_bytes,
                });
            }
        }
        for (index, record) in records.iter().enumerate() {
            if reason[index].is_none() {
                plan.kept_count = plan.kept_count.saturating_add(1);
                plan.kept_bytes = plan.kept_bytes.saturating_add(record.size_bytes);
            }
        }
        plan
    }
}

/// Add `bytes` to the running total for `kind` (saturating).
pub fn add_kind_bytes(totals: &mut Vec<(RecordKind, u64)>, kind: RecordKind, bytes: u64) {
    if let Some(entry) = totals.iter_mut().find(|(k, _)| *k == kind) {
        entry.1 = entry.1.saturating_add(bytes);
    } else {
        totals.push((kind, bytes));
    }
}

/// Current running total for `kind`, or 0 if none recorded yet.
pub fn kind_bytes_for(totals: &[(RecordKind, u64)], kind: RecordKind) -> u64 {
    for (entry_kind, bytes) in totals {
        if *entry_kind == kind {
            return *bytes;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: u64, kind: RecordKind, created_at_secs: i64) -> RecordMeta {
        RecordMeta::new(id, kind, created_at_secs, 10)
    }

    #[test]
    fn expired_records_prune_but_min_keep_and_pinned_survive() {
        let now = 100 * SECONDS_PER_DAY as i64;
        let mut policy = RetentionPolicy::keep_everything();
        policy.upsert_rule(
            RetentionRule::unlimited(RecordKind::Log)
                .with_max_age_secs(30 * SECONDS_PER_DAY)
                .with_min_keep(1),
        );
        let records = vec![
            record(1, RecordKind::Log, now - 90 * SECONDS_PER_DAY as i64),
            record(2, RecordKind::Log, now - 60 * SECONDS_PER_DAY as i64).with_pinned(true),
            record(3, RecordKind::Log, now - 40 * SECONDS_PER_DAY as i64),
            record(4, RecordKind::Log, now - SECONDS_PER_DAY as i64),
        ];
        let plan = policy.plan_prune(&records, now);
        // Id 3 is newest expired but min_keep only protects id 4 (newest);
        // id 2 is pinned, so ids 1 and 3 prune, oldest first.
        assert_eq!(plan.prune_ids(), vec![1, 3]);
        assert_eq!(plan.count_for_reason(PruneReason::Expired), 2);
        assert_eq!(plan.kept_count, 2);
        assert_eq!(plan.pruned_bytes, 20);
        assert_eq!(plan.kept_bytes, 20);
    }

    #[test]
    fn count_and_size_caps_keep_newest() {
        let mut policy = RetentionPolicy::keep_everything();
        let backtest_rule = RetentionRule::unlimited(RecordKind::BacktestRun).with_max_count(2);
        policy.upsert_rule(backtest_rule);
        let tick_rule = RetentionRule::unlimited(RecordKind::Tick).with_max_total_bytes(25);
        policy.upsert_rule(tick_rule);
        let records = vec![
            record(1, RecordKind::BacktestRun, 100),
            record(2, RecordKind::BacktestRun, 200),
            record(3, RecordKind::BacktestRun, 300),
            record(4, RecordKind::Tick, 100),
            record(5, RecordKind::Tick, 200),
            record(6, RecordKind::Tick, 300),
        ];
        let plan = policy.plan_prune(&records, 1_000);
        // Backtest: keep 3,2 prune 1. Ticks: 10+10 fits 25, third prunes id 4.
        assert_eq!(plan.prune_ids(), vec![1, 4]);
        assert_eq!(plan.count_for_reason(PruneReason::CountExceeded), 1);
        assert_eq!(plan.count_for_reason(PruneReason::SizeExceeded), 1);
        assert_eq!(plan.kept_count, 4);
    }

    #[test]
    fn global_cap_prunes_oldest_unprotected_first() {
        let mut policy = RetentionPolicy::keep_everything();
        policy.global_max_bytes = Some(25);
        let records = vec![
            record(1, RecordKind::Candle, 100),
            record(2, RecordKind::Candle, 200).with_pinned(true),
            record(3, RecordKind::Candle, 300),
            record(4, RecordKind::Candle, 400),
        ];
        let plan = policy.plan_prune(&records, 1_000);
        // 40 bytes total, cap 25: prune oldest unprotected (1), still 30,
        // skip pinned 2, prune 3 -> 20 bytes kept.
        assert_eq!(plan.prune_ids(), vec![1, 3]);
        assert_eq!(plan.count_for_reason(PruneReason::GlobalSizeExceeded), 2);
        assert_eq!(plan.kept_bytes, 20);
    }

    #[test]
    fn empty_future_and_unruled_inputs_are_safe() {
        let policy = RetentionPolicy::default_policy();
        assert!(policy.plan_prune(&[], 1_000).is_empty());

        // Future-dated records never expire; kinds without rules are kept.
        let mut bare = RetentionPolicy::keep_everything();
        let log_rule = RetentionRule::unlimited(RecordKind::Log).with_max_age_secs(0);
        bare.upsert_rule(log_rule);
        let records = vec![
            record(1, RecordKind::Log, 5_000),
            record(2, RecordKind::Audit, 0),
        ];
        let plan = bare.plan_prune(&records, 1_000);
        assert!(plan.is_empty());
        assert_eq!(plan.kept_count, 2);
        assert_eq!(records[0].age_secs(1_000), 0);
    }

    #[test]
    fn validation_and_rule_management() {
        let mut policy = RetentionPolicy::keep_everything();
        assert!(policy.validate().is_empty());
        let bad_rule = RetentionRule::unlimited(RecordKind::Tick)
            .with_max_count(1)
            .with_min_keep(5);
        policy.rules.push(bad_rule);
        policy
            .rules
            .push(RetentionRule::unlimited(RecordKind::Tick));
        let errors = policy.validate();
        assert_eq!(errors.len(), 2);
        assert!(errors[0].message().contains("tick"));

        // upsert replaces instead of duplicating; remove reports presence.
        policy.upsert_rule(RetentionRule::unlimited(RecordKind::Tick));
        assert!(policy.remove_rule(RecordKind::Tick));
        assert!(!policy.remove_rule(RecordKind::Tick));
        assert!(policy.rule_for(RecordKind::Tick).is_none());
    }

    #[test]
    fn kind_names_round_trip_and_age_days_overflow() {
        for kind in RecordKind::all() {
            assert_eq!(RecordKind::from_name(kind.as_str()), Some(kind));
        }
        assert_eq!(RecordKind::from_name("nope"), None);
        let rule = RetentionRule::max_age_days(RecordKind::Log, 30);
        assert_eq!(
            rule.map(|r| r.max_age_secs),
            Some(Some(30 * SECONDS_PER_DAY))
        );
        assert!(RetentionRule::max_age_days(RecordKind::Log, u64::MAX).is_none());
        assert!(RetentionRule::unlimited(RecordKind::Log).is_unlimited());
    }
}
