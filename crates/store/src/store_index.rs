//! In-memory time index for stored records.
//!
//! [`TimeIndex`] maps record identifiers to millisecond timestamps and
//! keeps entries sorted by `(timestamp_ms, record_id)`. It supports
//! point lookup, inclusive range queries, nearest-neighbour lookup, and
//! pruning of old entries without any I/O, allocation beyond its own
//! vector, or knowledge of markets, exchanges, or record payloads.
//!
//! Timestamps are opaque signed milliseconds (for example Unix epoch
//! milliseconds). Negative values are accepted so callers can index
//! synthetic or pre-epoch data. Duplicate `(timestamp_ms, record_id)`
//! pairs are stored only once; the same record id may appear at several
//! distinct timestamps, and several ids may share one timestamp.

/// One indexed record: a timestamp paired with a record identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IndexEntry {
    /// Timestamp in milliseconds. The epoch is chosen by the caller.
    pub timestamp_ms: i64,
    /// Caller-assigned record identifier.
    pub record_id: u64,
}

impl IndexEntry {
    /// Creates an entry from a timestamp and a record identifier.
    #[must_use]
    pub const fn new(timestamp_ms: i64, record_id: u64) -> Self {
        Self {
            timestamp_ms,
            record_id,
        }
    }
}

/// Sorted in-memory index from timestamps to record identifiers.
///
/// Entries are always kept in ascending `(timestamp_ms, record_id)`
/// order, so range queries are contiguous slices and lookups use binary
/// search. Insertion and removal are linear in the number of entries
/// shifted, which suits the modest, mostly append-ordered workloads of
/// a local record store.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TimeIndex {
    /// Entries sorted by `(timestamp_ms, record_id)`, without duplicates.
    pub entries: Vec<IndexEntry>,
}

impl TimeIndex {
    /// Creates an empty index.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Creates an empty index with room for `capacity` entries.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
        }
    }

    /// Builds an index from arbitrary entries, sorting and de-duplicating.
    #[must_use]
    pub fn from_entries(mut entries: Vec<IndexEntry>) -> Self {
        entries.sort_unstable();
        entries.dedup();
        Self { entries }
    }

    /// Returns the number of indexed entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the index holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Removes every entry, keeping allocated capacity.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Returns all entries in ascending timestamp order.
    #[must_use]
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    /// Inserts `record_id` at `timestamp_ms`.
    ///
    /// Returns `true` if the pair was newly inserted and `false` if it
    /// was already present.
    pub fn insert(&mut self, timestamp_ms: i64, record_id: u64) -> bool {
        let entry = IndexEntry::new(timestamp_ms, record_id);
        match self.entries.binary_search(&entry) {
            Ok(_) => false,
            Err(position) => {
                self.entries.insert(position, entry);
                true
            }
        }
    }

    /// Inserts every entry from `other`, returning how many were new.
    pub fn merge(&mut self, other: &Self) -> usize {
        let mut inserted = 0_usize;
        for entry in &other.entries {
            if self.insert(entry.timestamp_ms, entry.record_id) {
                inserted = inserted.saturating_add(1);
            }
        }
        inserted
    }

    /// Returns `true` if the exact pair is present.
    #[must_use]
    pub fn contains(&self, timestamp_ms: i64, record_id: u64) -> bool {
        let entry = IndexEntry::new(timestamp_ms, record_id);
        self.entries.binary_search(&entry).is_ok()
    }

    /// Returns `true` if `record_id` appears at any timestamp.
    #[must_use]
    pub fn contains_id(&self, record_id: u64) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.record_id == record_id)
    }

    /// Removes the exact pair, returning `true` if it was present.
    pub fn remove(&mut self, timestamp_ms: i64, record_id: u64) -> bool {
        let entry = IndexEntry::new(timestamp_ms, record_id);
        match self.entries.binary_search(&entry) {
            Ok(position) => {
                self.entries.remove(position);
                true
            }
            Err(_) => false,
        }
    }

    /// Removes every entry for `record_id`, returning how many were removed.
    pub fn remove_id(&mut self, record_id: u64) -> usize {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.record_id != record_id);
        before.saturating_sub(self.entries.len())
    }

    /// Returns the earliest entry, if any.
    #[must_use]
    pub fn first(&self) -> Option<IndexEntry> {
        self.entries.first().copied()
    }

    /// Returns the latest entry, if any.
    #[must_use]
    pub fn last(&self) -> Option<IndexEntry> {
        self.entries.last().copied()
    }

    /// Returns the earliest timestamp, if any.
    #[must_use]
    pub fn earliest_ms(&self) -> Option<i64> {
        self.first().map(|entry| entry.timestamp_ms)
    }

    /// Returns the latest timestamp, if any.
    #[must_use]
    pub fn latest_ms(&self) -> Option<i64> {
        self.last().map(|entry| entry.timestamp_ms)
    }

    /// Returns `latest - earliest` in milliseconds.
    ///
    /// Returns `None` for an empty index or when the subtraction would
    /// overflow (timestamps near opposite `i64` extremes). A single
    /// entry has a span of `Some(0)`.
    #[must_use]
    pub fn span_ms(&self) -> Option<i64> {
        match (self.earliest_ms(), self.latest_ms()) {
            (Some(earliest), Some(latest)) => latest.checked_sub(earliest),
            _ => None,
        }
    }

    /// Returns the slice of entries with timestamps in the inclusive
    /// range `start_ms..=end_ms`.
    ///
    /// An inverted range (`start_ms > end_ms`) yields an empty slice
    /// rather than panicking.
    #[must_use]
    pub fn range(&self, start_ms: i64, end_ms: i64) -> &[IndexEntry] {
        if start_ms > end_ms {
            return &[];
        }
        let start = self
            .entries
            .partition_point(|entry| entry.timestamp_ms < start_ms);
        let end = self
            .entries
            .partition_point(|entry| entry.timestamp_ms <= end_ms);
        self.entries.get(start..end).unwrap_or(&[])
    }

    /// Returns record ids in the inclusive range, in timestamp order.
    #[must_use]
    pub fn ids_in_range(&self, start_ms: i64, end_ms: i64) -> Vec<u64> {
        self.range(start_ms, end_ms)
            .iter()
            .map(|entry| entry.record_id)
            .collect()
    }

    /// Returns how many entries fall in the inclusive range.
    #[must_use]
    pub fn count_in_range(&self, start_ms: i64, end_ms: i64) -> usize {
        self.range(start_ms, end_ms).len()
    }

    /// Returns entries strictly before `timestamp_ms`.
    #[must_use]
    pub fn before(&self, timestamp_ms: i64) -> &[IndexEntry] {
        let end = self
            .entries
            .partition_point(|entry| entry.timestamp_ms < timestamp_ms);
        self.entries.get(..end).unwrap_or(&[])
    }

    /// Returns entries strictly after `timestamp_ms`.
    #[must_use]
    pub fn after(&self, timestamp_ms: i64) -> &[IndexEntry] {
        let start = self
            .entries
            .partition_point(|entry| entry.timestamp_ms <= timestamp_ms);
        self.entries.get(start..).unwrap_or(&[])
    }

    /// Returns entries exactly at `timestamp_ms`.
    #[must_use]
    pub fn at(&self, timestamp_ms: i64) -> &[IndexEntry] {
        self.range(timestamp_ms, timestamp_ms)
    }

    /// Returns the entry closest in time to `timestamp_ms`.
    ///
    /// Ties resolve to the earlier entry; among entries sharing the
    /// winning timestamp the smallest record id wins, because entries
    /// are sorted by `(timestamp_ms, record_id)`. Returns `None` when
    /// the index is empty.
    #[must_use]
    pub fn nearest(&self, timestamp_ms: i64) -> Option<IndexEntry> {
        if self.entries.is_empty() {
            return None;
        }
        let position = self
            .entries
            .partition_point(|entry| entry.timestamp_ms < timestamp_ms);
        let next = self.entries.get(position).copied();
        let raw_previous = position
            .checked_sub(1)
            .and_then(|i| self.entries.get(i).copied());
        let previous = raw_previous.and_then(|prev| self.at(prev.timestamp_ms).first().copied());
        match (previous, next) {
            (None, candidate) => candidate,
            (candidate, None) => candidate,
            (Some(prev), Some(following)) => {
                let target = i128::from(timestamp_ms);
                let prev_distance = (target - i128::from(prev.timestamp_ms)).unsigned_abs();
                let next_distance = (i128::from(following.timestamp_ms) - target).unsigned_abs();
                if next_distance < prev_distance {
                    Some(following)
                } else {
                    Some(prev)
                }
            }
        }
    }

    /// Removes entries with timestamps strictly before `cutoff_ms`.
    ///
    /// Returns how many entries were removed. Entries exactly at the
    /// cutoff are kept.
    pub fn prune_before(&mut self, cutoff_ms: i64) -> usize {
        let keep_from = self
            .entries
            .partition_point(|entry| entry.timestamp_ms < cutoff_ms);
        self.entries.drain(..keep_from);
        keep_from
    }

    /// Removes entries with timestamps strictly after `cutoff_ms`.
    ///
    /// Returns how many entries were removed. Entries exactly at the
    /// cutoff are kept.
    pub fn prune_after(&mut self, cutoff_ms: i64) -> usize {
        let keep_until = self
            .entries
            .partition_point(|entry| entry.timestamp_ms <= cutoff_ms);
        let removed = self.entries.len().saturating_sub(keep_until);
        self.entries.truncate(keep_until);
        removed
    }

    /// Keeps only the newest `max_entries` entries.
    ///
    /// Returns how many entries were removed. A `max_entries` of zero
    /// empties the index.
    pub fn retain_newest(&mut self, max_entries: usize) -> usize {
        let excess = self.entries.len().saturating_sub(max_entries);
        if excess > 0 {
            self.entries.drain(..excess);
        }
        excess
    }

    /// Returns timestamps of every entry for `record_id`, ascending.
    #[must_use]
    pub fn timestamps_for(&self, record_id: u64) -> Vec<i64> {
        self.entries
            .iter()
            .filter(|entry| entry.record_id == record_id)
            .map(|entry| entry.timestamp_ms)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{IndexEntry, TimeIndex};

    fn sample() -> TimeIndex {
        let mut index = TimeIndex::new();
        assert!(index.insert(300, 3));
        assert!(index.insert(100, 1));
        assert!(index.insert(200, 2));
        assert!(index.insert(200, 4));
        index
    }

    #[test]
    fn insert_sorts_deduplicates_and_looks_up() {
        let mut index = sample();
        assert_eq!(index.len(), 4);
        assert!(!index.is_empty());
        assert!(!index.insert(200, 2));
        assert_eq!(index.len(), 4);
        assert!(index.contains(200, 4));
        assert!(!index.contains(200, 9));
        assert!(index.contains_id(3));
        assert!(!index.contains_id(9));
        assert_eq!(index.first(), Some(IndexEntry::new(100, 1)));
        assert_eq!(index.last(), Some(IndexEntry::new(300, 3)));
        assert_eq!(index.earliest_ms(), Some(100));
        assert_eq!(index.latest_ms(), Some(300));
        assert_eq!(index.span_ms(), Some(200));
        let timestamps: Vec<i64> = index
            .entries()
            .iter()
            .map(|entry| entry.timestamp_ms)
            .collect();
        assert_eq!(timestamps, vec![100, 200, 200, 300]);
    }

    #[test]
    fn range_queries_handle_bounds_and_inversion() {
        let index = sample();
        assert_eq!(index.ids_in_range(200, 300), vec![2, 4, 3]);
        assert_eq!(index.count_in_range(100, 200), 3);
        assert_eq!(index.count_in_range(400, 500), 0);
        assert!(index.range(300, 100).is_empty());
        assert_eq!(index.at(200).len(), 2);
        assert_eq!(index.before(200).len(), 1);
        assert_eq!(index.after(200).len(), 1);
        assert!(index.before(i64::MIN).is_empty());
        assert!(index.after(i64::MAX).is_empty());
    }

    #[test]
    fn nearest_resolves_ties_to_earlier_entry() {
        let index = sample();
        assert_eq!(index.nearest(100), Some(IndexEntry::new(100, 1)));
        assert_eq!(index.nearest(149), Some(IndexEntry::new(100, 1)));
        assert_eq!(index.nearest(150), Some(IndexEntry::new(100, 1)));
        assert_eq!(index.nearest(151), Some(IndexEntry::new(200, 2)));
        assert_eq!(index.nearest(210), Some(IndexEntry::new(200, 2)));
        assert_eq!(index.nearest(-1_000), Some(IndexEntry::new(100, 1)));
        assert_eq!(index.nearest(1_000), Some(IndexEntry::new(300, 3)));
        assert_eq!(TimeIndex::new().nearest(0), None);
    }

    #[test]
    fn removal_and_pruning_report_counts() {
        let mut index = sample();
        assert!(index.insert(400, 2));
        assert_eq!(index.timestamps_for(2), vec![200, 400]);
        assert!(index.remove(100, 1));
        assert!(!index.remove(100, 1));
        assert_eq!(index.remove_id(2), 2);
        assert_eq!(index.len(), 2);
        assert_eq!(index.prune_before(200), 0);
        assert_eq!(index.prune_before(201), 1);
        assert_eq!(index.prune_after(300), 0);
        assert_eq!(index.retain_newest(0), 1);
        assert!(index.is_empty());
        assert_eq!(index.span_ms(), None);
        index.clear();
        assert!(index.is_empty());
    }

    #[test]
    fn from_entries_and_merge_normalise_input() {
        let mut index = TimeIndex::from_entries(vec![
            IndexEntry::new(50, 5),
            IndexEntry::new(10, 1),
            IndexEntry::new(50, 5),
        ]);
        assert_eq!(index.len(), 2);
        let other = TimeIndex::from_entries(vec![IndexEntry::new(50, 5), IndexEntry::new(60, 6)]);
        assert_eq!(index.merge(&other), 1);
        assert_eq!(index.ids_in_range(i64::MIN, i64::MAX), vec![1, 5, 6]);
        let capped = TimeIndex::with_capacity(8);
        assert!(capped.is_empty());
        assert_eq!(capped.first(), None);
        assert_eq!(capped.last(), None);
    }

    #[test]
    fn span_uses_checked_arithmetic() {
        let mut index = TimeIndex::new();
        assert!(index.insert(i64::MIN, 1));
        assert_eq!(index.span_ms(), Some(0));
        assert!(index.insert(i64::MAX, 2));
        assert_eq!(index.span_ms(), None);
        assert_eq!(index.nearest(i64::MAX), Some(IndexEntry::new(i64::MAX, 2)));
    }
}
