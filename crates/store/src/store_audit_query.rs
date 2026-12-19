//! Audit log filtering by kind and time.
//!
//! This module is a self-contained, market-agnostic query layer over
//! in-memory audit entries. It performs no I/O, holds no credentials, and
//! makes no network calls: callers load entries from whatever store they
//! own and then filter, sort, paginate, and summarise them here.
//!
//! Time is represented as milliseconds since the Unix epoch (`i64`), so
//! pre-epoch or synthetic test timestamps are representable. A time window
//! is half-open: `from_ms` is inclusive and `to_ms` is exclusive, i.e.
//! `[from_ms, to_ms)`. An empty kind list in a filter means "every kind".

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::str::FromStr;

/// The category of an audit entry.
///
/// The set is deliberately small and market-agnostic: it describes what
/// happened inside the application, not any venue-specific event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AuditKind {
    /// A trading session started.
    SessionStarted,
    /// A trading session ended.
    SessionEnded,
    /// A strategy produced a signal.
    StrategySignal,
    /// An order was placed.
    OrderPlaced,
    /// An order was cancelled.
    OrderCancelled,
    /// An order was filled, fully or partially.
    OrderFilled,
    /// The risk engine rejected an intended action.
    RiskRejected,
    /// Configuration was changed.
    ConfigChanged,
    /// An error was recorded.
    Error,
    /// Anything that does not fit the categories above.
    Other,
}

impl AuditKind {
    /// Every kind, in declaration order.
    pub fn all() -> [AuditKind; 10] {
        [
            AuditKind::SessionStarted,
            AuditKind::SessionEnded,
            AuditKind::StrategySignal,
            AuditKind::OrderPlaced,
            AuditKind::OrderCancelled,
            AuditKind::OrderFilled,
            AuditKind::RiskRejected,
            AuditKind::ConfigChanged,
            AuditKind::Error,
            AuditKind::Other,
        ]
    }

    /// The canonical snake-case name of this kind.
    pub fn as_str(&self) -> &'static str {
        match self {
            AuditKind::SessionStarted => "session_started",
            AuditKind::SessionEnded => "session_ended",
            AuditKind::StrategySignal => "strategy_signal",
            AuditKind::OrderPlaced => "order_placed",
            AuditKind::OrderCancelled => "order_cancelled",
            AuditKind::OrderFilled => "order_filled",
            AuditKind::RiskRejected => "risk_rejected",
            AuditKind::ConfigChanged => "config_changed",
            AuditKind::Error => "error",
            AuditKind::Other => "other",
        }
    }

    /// Whether this kind usually deserves an operator's attention.
    pub fn is_attention_worthy(&self) -> bool {
        matches!(self, AuditKind::RiskRejected | AuditKind::Error)
    }

    /// Whether this kind describes order lifecycle activity.
    pub fn is_order_event(&self) -> bool {
        matches!(
            self,
            AuditKind::OrderPlaced | AuditKind::OrderCancelled | AuditKind::OrderFilled
        )
    }
}

impl fmt::Display for AuditKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AuditKind {
    type Err = AuditQueryError;

    /// Parse a kind name case-insensitively. Spaces and hyphens are treated
    /// as underscores, so `"Order Placed"` and `"order-placed"` both parse.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let normalized: String = value
            .trim()
            .chars()
            .map(|c| {
                if c == '-' || c == ' ' {
                    '_'
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        AuditKind::all()
            .into_iter()
            .find(|kind| kind.as_str() == normalized)
            .ok_or_else(|| AuditQueryError::UnknownKind {
                value: value.trim().to_string(),
            })
    }
}

/// One immutable audit log entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    /// Caller-assigned identifier, expected to be unique within a log.
    pub id: u64,
    /// Milliseconds since the Unix epoch when the event occurred.
    pub timestamp_ms: i64,
    /// Category of the event.
    pub kind: AuditKind,
    /// Who or what caused the event, e.g. `"strategy:momentum"`.
    pub actor: String,
    /// Human-readable detail.
    pub message: String,
    /// Market symbol the event relates to, if any.
    pub symbol: Option<String>,
}

impl AuditEntry {
    /// Create an entry with no associated symbol.
    pub fn new(
        id: u64,
        timestamp_ms: i64,
        kind: AuditKind,
        actor: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        AuditEntry {
            id,
            timestamp_ms,
            kind,
            actor: actor.into(),
            message: message.into(),
            symbol: None,
        }
    }

    /// Attach a symbol, returning the updated entry.
    pub fn with_symbol(mut self, symbol: impl Into<String>) -> Self {
        let symbol = symbol.into();
        let trimmed = symbol.trim();
        self.symbol = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        self
    }

    /// Whether the entry falls in the half-open window `[from_ms, to_ms)`.
    /// Either bound may be omitted for an open-ended window.
    pub fn in_window(&self, from_ms: Option<i64>, to_ms: Option<i64>) -> bool {
        let after_from = from_ms.is_none_or(|from| self.timestamp_ms >= from);
        let before_to = to_ms.is_none_or(|to| self.timestamp_ms < to);
        after_from && before_to
    }
}

/// Sort direction for query results, by `(timestamp_ms, id)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SortOrder {
    /// Oldest first.
    #[default]
    Ascending,
    /// Newest first.
    Descending,
}

/// Errors a query can produce. Filtering itself never panics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditQueryError {
    /// `from_ms` was greater than `to_ms`.
    InvalidTimeRange {
        /// Inclusive lower bound that was supplied.
        from_ms: i64,
        /// Exclusive upper bound that was supplied.
        to_ms: i64,
    },
    /// A kind name could not be parsed.
    UnknownKind {
        /// The unrecognised input, trimmed.
        value: String,
    },
}

impl fmt::Display for AuditQueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuditQueryError::InvalidTimeRange { from_ms, to_ms } => {
                write!(f, "invalid time range: from_ms {from_ms} > to_ms {to_ms}")
            }
            AuditQueryError::UnknownKind { value } => {
                write!(f, "unknown audit kind: {value:?}")
            }
        }
    }
}

impl Error for AuditQueryError {}

/// A composable filter over audit entries.
///
/// All set conditions must hold for an entry to match (logical AND).
/// Within `kinds`, matching any one listed kind is enough (logical OR);
/// an empty `kinds` list matches every kind.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AuditFilter {
    /// Kinds to include; empty means all kinds.
    pub kinds: Vec<AuditKind>,
    /// Inclusive lower time bound in epoch milliseconds, if set.
    pub from_ms: Option<i64>,
    /// Exclusive upper time bound in epoch milliseconds, if set.
    pub to_ms: Option<i64>,
    /// Case-insensitive substring the actor must contain, if set.
    pub actor_contains: Option<String>,
    /// Case-insensitive substring the message must contain, if set.
    pub text_contains: Option<String>,
    /// Symbol the entry must carry, compared case-insensitively, if set.
    pub symbol: Option<String>,
    /// Maximum number of entries to return after sorting, if set.
    pub limit: Option<usize>,
    /// Number of sorted entries to skip before returning any.
    pub offset: usize,
    /// Result ordering.
    pub order: SortOrder,
}

impl AuditFilter {
    /// A filter that matches everything, oldest first.
    pub fn new() -> Self {
        AuditFilter::default()
    }

    /// Restrict to a single kind, replacing any kinds set so far.
    pub fn with_kind(mut self, kind: AuditKind) -> Self {
        self.kinds = vec![kind];
        self
    }

    /// Restrict to the given kinds, replacing any kinds set so far.
    /// Duplicate kinds are removed, preserving first-seen order.
    pub fn with_kinds(mut self, kinds: impl IntoIterator<Item = AuditKind>) -> Self {
        let mut unique: Vec<AuditKind> = Vec::new();
        for kind in kinds {
            if !unique.contains(&kind) {
                unique.push(kind);
            }
        }
        self.kinds = unique;
        self
    }

    /// Add one kind to the accepted set if it is not already present.
    pub fn add_kind(mut self, kind: AuditKind) -> Self {
        if !self.kinds.contains(&kind) {
            self.kinds.push(kind);
        }
        self
    }

    /// Set the inclusive lower time bound.
    pub fn from_ms(mut self, from_ms: i64) -> Self {
        self.from_ms = Some(from_ms);
        self
    }

    /// Set the exclusive upper time bound.
    pub fn to_ms(mut self, to_ms: i64) -> Self {
        self.to_ms = Some(to_ms);
        self
    }

    /// Set both bounds of the half-open window `[from_ms, to_ms)`.
    pub fn between_ms(mut self, from_ms: i64, to_ms: i64) -> Self {
        self.from_ms = Some(from_ms);
        self.to_ms = Some(to_ms);
        self
    }

    /// Require the actor to contain `needle`, case-insensitively.
    /// A blank needle clears the condition.
    pub fn with_actor_contains(mut self, needle: impl Into<String>) -> Self {
        self.actor_contains = non_blank(needle.into());
        self
    }

    /// Require the message to contain `needle`, case-insensitively.
    /// A blank needle clears the condition.
    pub fn with_text_contains(mut self, needle: impl Into<String>) -> Self {
        self.text_contains = non_blank(needle.into());
        self
    }

    /// Require an exact symbol match, case-insensitively.
    /// A blank symbol clears the condition.
    pub fn with_symbol(mut self, symbol: impl Into<String>) -> Self {
        self.symbol = non_blank(symbol.into());
        self
    }

    /// Cap the number of returned entries. `Some(0)` returns none.
    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Skip this many sorted entries before returning any.
    pub fn with_offset(mut self, offset: usize) -> Self {
        self.offset = offset;
        self
    }

    /// Set the result ordering.
    pub fn with_order(mut self, order: SortOrder) -> Self {
        self.order = order;
        self
    }

    /// Check the filter for internal consistency.
    ///
    /// The only invalid state is a time window whose inclusive lower
    /// bound is after its exclusive upper bound. An empty window
    /// (`from_ms == to_ms`) is valid and simply matches nothing.
    pub fn validate(&self) -> Result<(), AuditQueryError> {
        if let (Some(from_ms), Some(to_ms)) = (self.from_ms, self.to_ms) {
            if from_ms > to_ms {
                return Err(AuditQueryError::InvalidTimeRange { from_ms, to_ms });
            }
        }
        Ok(())
    }

    /// Whether no condition restricts the result set at all.
    /// Pagination and ordering do not count as restrictions.
    pub fn is_unbounded(&self) -> bool {
        self.kinds.is_empty()
            && self.from_ms.is_none()
            && self.to_ms.is_none()
            && self.actor_contains.is_none()
            && self.text_contains.is_none()
            && self.symbol.is_none()
    }

    /// Whether a single entry satisfies every condition in this filter.
    /// Pagination (`limit`/`offset`) is not considered here.
    pub fn matches(&self, entry: &AuditEntry) -> bool {
        if !self.kinds.is_empty() && !self.kinds.contains(&entry.kind) {
            return false;
        }
        if !entry.in_window(self.from_ms, self.to_ms) {
            return false;
        }
        if let Some(needle) = &self.actor_contains {
            if !contains_case_insensitive(&entry.actor, needle) {
                return false;
            }
        }
        if let Some(needle) = &self.text_contains {
            if !contains_case_insensitive(&entry.message, needle) {
                return false;
            }
        }
        if let Some(symbol) = &self.symbol {
            match &entry.symbol {
                Some(entry_symbol) => {
                    if !entry_symbol.eq_ignore_ascii_case(symbol.trim()) {
                        return false;
                    }
                }
                None => return false,
            }
        }
        true
    }
}

/// Trim a string, returning `None` when nothing but whitespace remains.
pub fn non_blank(value: String) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Case-insensitive substring test. An empty needle matches everything.
pub fn contains_case_insensitive(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

/// Sort entries in place by `(timestamp_ms, id)` in the given direction.
pub fn sort_entries(entries: &mut [&AuditEntry], order: SortOrder) {
    entries.sort_by(|a, b| {
        let key = (a.timestamp_ms, a.id).cmp(&(b.timestamp_ms, b.id));
        match order {
            SortOrder::Ascending => key,
            SortOrder::Descending => key.reverse(),
        }
    });
}

/// Filter, sort, and paginate `entries`, borrowing the matches.
///
/// Returns an error only when the filter itself is invalid; empty input
/// and filters that match nothing both yield an empty vector.
pub fn filter_entries<'a>(
    entries: &'a [AuditEntry],
    filter: &AuditFilter,
) -> Result<Vec<&'a AuditEntry>, AuditQueryError> {
    filter.validate()?;
    let mut matched: Vec<&AuditEntry> =
        entries.iter().filter(|entry| filter.matches(entry)).collect();
    sort_entries(&mut matched, filter.order);
    let start = filter.offset.min(matched.len());
    let end = match filter.limit {
        Some(limit) => start
            .checked_add(limit)
            .unwrap_or(usize::MAX)
            .min(matched.len()),
        None => matched.len(),
    };
    Ok(matched[start..end].to_vec())
}

/// Like [`filter_entries`], but returns owned clones of the matches.
pub fn query_entries(
    entries: &[AuditEntry],
    filter: &AuditFilter,
) -> Result<Vec<AuditEntry>, AuditQueryError> {
    Ok(filter_entries(entries, filter)?
        .into_iter()
        .cloned()
        .collect())
}

/// Count entries matching the filter, ignoring pagination.
pub fn count_matching(
    entries: &[AuditEntry],
    filter: &AuditFilter,
) -> Result<usize, AuditQueryError> {
    filter.validate()?;
    Ok(entries.iter().filter(|entry| filter.matches(entry)).count())
}

/// Entries of one kind inside the half-open window `[from_ms, to_ms)`,
/// oldest first. Either bound may be omitted.
pub fn entries_of_kind_in_window<'a>(
    entries: &'a [AuditEntry],
    kind: AuditKind,
    from_ms: Option<i64>,
    to_ms: Option<i64>,
) -> Result<Vec<&'a AuditEntry>, AuditQueryError> {
    let mut filter = AuditFilter::new().with_kind(kind);
    filter.from_ms = from_ms;
    filter.to_ms = to_ms;
    filter_entries(entries, &filter)
}

/// Count entries per kind. Kinds with no entries are omitted, and the
/// result is ordered by kind.
pub fn count_by_kind(entries: &[AuditEntry]) -> Vec<(AuditKind, usize)> {
    let mut counts: BTreeMap<AuditKind, usize> = BTreeMap::new();
    for entry in entries {
        *counts.entry(entry.kind).or_insert(0) += 1;
    }
    counts.into_iter().collect()
}

/// The earliest and latest timestamps present, or `None` when empty.
pub fn time_bounds(entries: &[AuditEntry]) -> Option<(i64, i64)> {
    let mut iter = entries.iter();
    let first = iter.next()?;
    let mut earliest = first.timestamp_ms;
    let mut latest = first.timestamp_ms;
    for entry in iter {
        earliest = earliest.min(entry.timestamp_ms);
        latest = latest.max(entry.timestamp_ms);
    }
    Some((earliest, latest))
}

/// The newest entry, breaking timestamp ties by the larger id.
pub fn latest_entry(entries: &[AuditEntry]) -> Option<&AuditEntry> {
    entries
        .iter()
        .max_by_key(|entry| (entry.timestamp_ms, entry.id))
}

/// The oldest entry, breaking timestamp ties by the smaller id.
pub fn earliest_entry(entries: &[AuditEntry]) -> Option<&AuditEntry> {
    entries
        .iter()
        .min_by_key(|entry| (entry.timestamp_ms, entry.id))
}

/// Aggregate view of a query against a set of entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditQuerySummary {
    /// Total entries examined.
    pub total: usize,
    /// Entries matching the filter, before pagination.
    pub matched: usize,
    /// Earliest timestamp among matched entries, if any matched.
    pub earliest_matched_ms: Option<i64>,
    /// Latest timestamp among matched entries, if any matched.
    pub latest_matched_ms: Option<i64>,
    /// Per-kind counts among matched entries, ordered by kind.
    pub counts_by_kind: Vec<(AuditKind, usize)>,
}

/// Summarise how `filter` applies to `entries`, ignoring pagination.
pub fn summarize(
    entries: &[AuditEntry],
    filter: &AuditFilter,
) -> Result<AuditQuerySummary, AuditQueryError> {
    filter.validate()?;
    let matched: Vec<&AuditEntry> =
        entries.iter().filter(|entry| filter.matches(entry)).collect();
    let bounds = matched
        .iter()
        .map(|entry| entry.timestamp_ms)
        .fold(None::<(i64, i64)>, |acc, ts| match acc {
            None => Some((ts, ts)),
            Some((lo, hi)) => Some((lo.min(ts), hi.max(ts))),
        });
    let mut counts: BTreeMap<AuditKind, usize> = BTreeMap::new();
    for entry in &matched {
        *counts.entry(entry.kind).or_insert(0) += 1;
    }
    Ok(AuditQuerySummary {
        total: entries.len(),
        matched: matched.len(),
        earliest_matched_ms: bounds.map(|(lo, _)| lo),
        latest_matched_ms: bounds.map(|(_, hi)| hi),
        counts_by_kind: counts.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<AuditEntry> {
        vec![
            AuditEntry::new(1, 1_000, AuditKind::SessionStarted, "system", "started"),
            AuditEntry::new(
                2,
                2_000,
                AuditKind::StrategySignal,
                "strategy:momentum",
                "buy signal",
            )
            .with_symbol("BTCUSDT"),
            AuditEntry::new(
                3,
                3_000,
                AuditKind::OrderPlaced,
                "executor",
                "placed limit order",
            )
            .with_symbol("BTCUSDT"),
            AuditEntry::new(
                4,
                4_000,
                AuditKind::RiskRejected,
                "risk",
                "position too large",
            )
            .with_symbol("ETHUSDT"),
            AuditEntry::new(5, 5_000, AuditKind::OrderFilled, "executor", "filled")
                .with_symbol("BTCUSDT"),
            AuditEntry::new(6, 5_000, AuditKind::Error, "executor", "venue timeout"),
        ]
    }

    fn ids(entries: &[&AuditEntry]) -> Vec<u64> {
        entries.iter().map(|entry| entry.id).collect()
    }

    #[test]
    fn filters_by_kind_and_half_open_time_window() {
        let entries = sample();
        let filter = AuditFilter::new()
            .with_kinds([AuditKind::OrderPlaced, AuditKind::OrderFilled])
            .between_ms(3_000, 5_000);
        let result = filter_entries(&entries, &filter).expect("valid filter");
        // 3_000 is inclusive, 5_000 is exclusive, so only id 3 matches.
        assert_eq!(ids(&result), vec![3]);

        let open_ended = AuditFilter::new().from_ms(5_000);
        let result = filter_entries(&entries, &open_ended).expect("valid filter");
        assert_eq!(ids(&result), vec![5, 6]);
    }

    #[test]
    fn empty_kinds_matches_all_and_sorting_and_pagination_apply() {
        let entries = sample();
        let filter = AuditFilter::new()
            .with_order(SortOrder::Descending)
            .with_offset(1)
            .with_limit(2);
        assert!(filter.is_unbounded());
        let result = filter_entries(&entries, &filter).expect("valid filter");
        // Descending by (timestamp, id): 6, 5, 4, 3, 2, 1; skip 1, take 2.
        assert_eq!(ids(&result), vec![5, 4]);

        let past_end = AuditFilter::new().with_offset(100).with_limit(10);
        let result = filter_entries(&entries, &past_end).expect("valid filter");
        assert!(result.is_empty());
    }

    #[test]
    fn invalid_time_range_is_an_error_not_a_panic() {
        let entries = sample();
        let filter = AuditFilter::new().between_ms(5_000, 1_000);
        assert_eq!(
            filter_entries(&entries, &filter),
            Err(AuditQueryError::InvalidTimeRange {
                from_ms: 5_000,
                to_ms: 1_000,
            })
        );
        // An empty window is valid and matches nothing.
        let empty_window = AuditFilter::new().between_ms(3_000, 3_000);
        let result = filter_entries(&entries, &empty_window).expect("valid filter");
        assert!(result.is_empty());
    }

    #[test]
    fn text_actor_and_symbol_conditions_are_case_insensitive() {
        let entries = sample();
        let filter = AuditFilter::new()
            .with_actor_contains("EXECUTOR")
            .with_symbol("btcusdt");
        let result = filter_entries(&entries, &filter).expect("valid filter");
        assert_eq!(ids(&result), vec![3, 5]);

        let by_text = AuditFilter::new().with_text_contains("Too Large");
        let result = query_entries(&entries, &by_text).expect("valid filter");
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].kind, AuditKind::RiskRejected);
    }

    #[test]
    fn kind_names_round_trip_and_reject_unknown() {
        for kind in AuditKind::all() {
            let parsed: AuditKind = kind.as_str().parse().expect("canonical name parses");
            assert_eq!(parsed, kind);
        }
        let parsed: AuditKind = " Order-Placed ".parse().expect("loose name parses");
        assert_eq!(parsed, AuditKind::OrderPlaced);
        assert!("nonsense".parse::<AuditKind>().is_err());
        assert!(AuditKind::Error.is_attention_worthy());
        assert!(AuditKind::OrderFilled.is_order_event());
        assert!(!AuditKind::SessionStarted.is_order_event());
    }

    #[test]
    fn summaries_counts_and_bounds_handle_empty_input() {
        let entries = sample();
        assert_eq!(time_bounds(&entries), Some((1_000, 5_000)));
        assert_eq!(time_bounds(&[]), None);
        assert_eq!(latest_entry(&entries).map(|entry| entry.id), Some(6));
        assert_eq!(earliest_entry(&entries).map(|entry| entry.id), Some(1));
        assert!(latest_entry(&[]).is_none());

        let counts = count_by_kind(&entries);
        assert_eq!(counts.len(), 6);
        assert!(counts.contains(&(AuditKind::OrderPlaced, 1)));

        let filter = AuditFilter::new().with_symbol("BTCUSDT").with_limit(1);
        // Pagination is ignored by count and summary.
        assert_eq!(count_matching(&entries, &filter), Ok(3));
        let summary = summarize(&entries, &filter).expect("valid filter");
        assert_eq!(summary.total, 6);
        assert_eq!(summary.matched, 3);
        assert_eq!(summary.earliest_matched_ms, Some(2_000));
        assert_eq!(summary.latest_matched_ms, Some(5_000));

        let empty_summary = summarize(&[], &AuditFilter::new()).expect("valid filter");
        assert_eq!(empty_summary.matched, 0);
        assert_eq!(empty_summary.earliest_matched_ms, None);
    }

    #[test]
    fn kind_in_window_helper_and_duplicate_kinds() {
        let entries = sample();
        let result = entries_of_kind_in_window(
            &entries,
            AuditKind::OrderFilled,
            Some(0),
            Some(6_000),
        )
        .expect("valid window");
        assert_eq!(ids(&result), vec![5]);

        let filter = AuditFilter::new()
            .with_kinds([AuditKind::Error, AuditKind::Error])
            .add_kind(AuditKind::Error);
        assert_eq!(filter.kinds, vec![AuditKind::Error]);
    }
}
