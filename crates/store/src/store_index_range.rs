//! Binary-search index over sorted candle `open_time` values.
//!
//! Stored candles are kept in ascending `open_time` order, so every
//! time range corresponds to one contiguous slice of rows. This module
//! finds those slice bounds with binary search instead of scanning:
//! [`lower_bound`] locates the first entry at or after a target,
//! [`upper_bound`] locates the first entry after a target, and the two
//! together delimit inclusive, half-open, and exclusive ranges.
//!
//! [`OpenTimeIndex`] owns a sorted copy of the open times (duplicates
//! are preserved, because each entry corresponds to one stored row and
//! dropping one would shift every later slice). The free functions do
//! the same work over a borrowed `&[i64]` for callers that already hold
//! the times, and [`slice_by_open_time`] applies the bounds to a
//! parallel slice of rows. Everything here is pure logic: no I/O, no
//! clock, and no knowledge of symbols, intervals, or exchanges.
//! Malformed input (empty slices, inverted ranges, mismatched parallel
//! lengths) yields empty results rather than panicking.

use std::fmt;
use std::ops::Range;

/// Half-open index bounds `start..end` into a sorted open-time list.
///
/// Bounds are always normalised so `end >= start`; constructing bounds
/// with `end < start` produces an empty range anchored at `start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct RangeBounds {
    /// First included index.
    pub start: usize,
    /// First excluded index, never below `start`.
    pub end: usize,
}

impl RangeBounds {
    /// Creates bounds, clamping `end` up to `start` when inverted.
    #[must_use]
    pub const fn new(start: usize, end: usize) -> Self {
        if end < start {
            Self { start, end: start }
        } else {
            Self { start, end }
        }
    }

    /// Creates empty bounds anchored at `position`.
    #[must_use]
    pub const fn empty_at(position: usize) -> Self {
        Self {
            start: position,
            end: position,
        }
    }

    /// Creates bounds covering the first `len` entries.
    #[must_use]
    pub const fn full(len: usize) -> Self {
        Self { start: 0, end: len }
    }

    /// Returns how many indices the bounds cover.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Returns `true` when the bounds cover no indices.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    /// Returns `true` when `index` lies inside the bounds.
    #[must_use]
    pub const fn contains_index(&self, index: usize) -> bool {
        index >= self.start && index < self.end
    }

    /// Returns the bounds as a standard half-open range.
    #[must_use]
    pub const fn as_range(&self) -> Range<usize> {
        self.start..self.end
    }

    /// Clamps both ends to at most `len`, for use on shorter slices.
    #[must_use]
    pub const fn clamp_to_len(&self, len: usize) -> Self {
        let start = if self.start > len { len } else { self.start };
        let end = if self.end > len { len } else { self.end };
        Self::new(start, end)
    }

    /// Returns the overlap of two bounds, empty when they are disjoint.
    #[must_use]
    pub const fn intersect(&self, other: Self) -> Self {
        let start = if self.start > other.start {
            self.start
        } else {
            other.start
        };
        let end = if self.end < other.end {
            self.end
        } else {
            other.end
        };
        Self::new(start, end)
    }

    /// Returns the `offset`/`limit` page inside these bounds.
    ///
    /// An offset past the end or a zero limit yields empty bounds
    /// anchored at the end of the page start, never an overflow.
    #[must_use]
    pub const fn page(&self, offset: usize, limit: usize) -> Self {
        let start = self.start.saturating_add(offset);
        let start = if start > self.end { self.end } else { start };
        let end = start.saturating_add(limit);
        let end = if end > self.end { self.end } else { end };
        Self::new(start, end)
    }

    /// Splits the bounds into consecutive chunks of at most
    /// `chunk_size` indices. A zero chunk size yields no chunks.
    #[must_use]
    pub fn chunks(&self, chunk_size: usize) -> Vec<Self> {
        let mut result = Vec::new();
        if chunk_size == 0 {
            return result;
        }
        let mut start = self.start;
        while start < self.end {
            let end = start.saturating_add(chunk_size);
            let end = if end > self.end { self.end } else { end };
            result.push(Self::new(start, end));
            start = end;
        }
        result
    }
}

/// A time range with independently inclusive or exclusive ends.
///
/// Timestamps are opaque signed milliseconds chosen by the caller;
/// negative values are accepted for synthetic or pre-epoch data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeRange {
    /// Start timestamp in milliseconds.
    pub start_ms: i64,
    /// End timestamp in milliseconds.
    pub end_ms: i64,
    /// Whether an entry exactly at `start_ms` is included.
    pub start_inclusive: bool,
    /// Whether an entry exactly at `end_ms` is included.
    pub end_inclusive: bool,
}

impl TimeRange {
    /// Creates a range with explicit end inclusivity.
    #[must_use]
    pub const fn new(
        start_ms: i64,
        end_ms: i64,
        start_inclusive: bool,
        end_inclusive: bool,
    ) -> Self {
        Self {
            start_ms,
            end_ms,
            start_inclusive,
            end_inclusive,
        }
    }

    /// Creates an inclusive range `start_ms..=end_ms`.
    #[must_use]
    pub const fn inclusive(start_ms: i64, end_ms: i64) -> Self {
        Self::new(start_ms, end_ms, true, true)
    }

    /// Creates a half-open range `start_ms..end_ms`, the usual shape
    /// for paging through consecutive windows without double-counting
    /// the boundary candle.
    #[must_use]
    pub const fn half_open(start_ms: i64, end_ms: i64) -> Self {
        Self::new(start_ms, end_ms, true, false)
    }

    /// Creates an exclusive range `(start_ms, end_ms)`.
    #[must_use]
    pub const fn exclusive(start_ms: i64, end_ms: i64) -> Self {
        Self::new(start_ms, end_ms, false, false)
    }

    /// Returns `true` when no timestamp can satisfy the range: either
    /// it is inverted, or both ends meet without both being inclusive.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        if self.start_ms > self.end_ms {
            return true;
        }
        self.start_ms == self.end_ms && !(self.start_inclusive && self.end_inclusive)
    }

    /// Returns `true` when `open_time_ms` lies inside the range.
    #[must_use]
    pub const fn contains(&self, open_time_ms: i64) -> bool {
        let after_start = if self.start_inclusive {
            open_time_ms >= self.start_ms
        } else {
            open_time_ms > self.start_ms
        };
        let before_end = if self.end_inclusive {
            open_time_ms <= self.end_ms
        } else {
            open_time_ms < self.end_ms
        };
        after_start && before_end
    }

    /// Returns `end_ms - start_ms`, or `None` when that subtraction
    /// would overflow near opposite `i64` extremes.
    #[must_use]
    pub const fn span_ms(&self) -> Option<i64> {
        self.end_ms.checked_sub(self.start_ms)
    }
}

/// Why a list of open times was rejected as an index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpenTimeIndexError {
    /// An entry was smaller than its predecessor.
    NotSorted {
        /// Index of the first out-of-order entry.
        index: usize,
        /// The preceding entry.
        previous_ms: i64,
        /// The out-of-order entry at `index`.
        current_ms: i64,
    },
}

impl fmt::Display for OpenTimeIndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSorted {
                index,
                previous_ms,
                current_ms,
            } => write!(
                f,
                "open times not sorted at index {index}: {current_ms} follows {previous_ms}"
            ),
        }
    }
}

impl std::error::Error for OpenTimeIndexError {}

/// Returns the first index whose entry is `>= target_ms`.
///
/// This is the insertion point that keeps the list sorted while
/// placing a new entry before any existing duplicates. The caller is
/// responsible for passing a non-decreasing slice; on unsorted input
/// the result is unspecified but still within `0..=len`.
#[must_use]
pub fn lower_bound(open_times: &[i64], target_ms: i64) -> usize {
    let mut low = 0_usize;
    let mut high = open_times.len();
    while low < high {
        let mid = low.saturating_add(high.saturating_sub(low) / 2);
        let Some(&value) = open_times.get(mid) else {
            break;
        };
        if value < target_ms {
            low = mid.saturating_add(1);
        } else {
            high = mid;
        }
    }
    low
}

/// Returns the first index whose entry is `> target_ms`.
///
/// This is the insertion point that places a new entry after any
/// existing duplicates, and the exclusive end of an inclusive range.
#[must_use]
pub fn upper_bound(open_times: &[i64], target_ms: i64) -> usize {
    let mut low = 0_usize;
    let mut high = open_times.len();
    while low < high {
        let mid = low.saturating_add(high.saturating_sub(low) / 2);
        let Some(&value) = open_times.get(mid) else {
            break;
        };
        if value <= target_ms {
            low = mid.saturating_add(1);
        } else {
            high = mid;
        }
    }
    low
}

/// Returns the bounds of every entry exactly equal to `target_ms`.
///
/// The bounds are empty (anchored at the insertion point) when the
/// target is absent.
#[must_use]
pub fn equal_range(open_times: &[i64], target_ms: i64) -> RangeBounds {
    RangeBounds::new(
        lower_bound(open_times, target_ms),
        upper_bound(open_times, target_ms),
    )
}

/// Returns the bounds of entries inside `range`.
///
/// An empty or inverted range yields empty bounds anchored at the
/// range start's insertion point.
#[must_use]
pub fn bounds_for(open_times: &[i64], range: TimeRange) -> RangeBounds {
    let start = if range.start_inclusive {
        lower_bound(open_times, range.start_ms)
    } else {
        upper_bound(open_times, range.start_ms)
    };
    if range.is_empty() {
        return RangeBounds::empty_at(start.min(open_times.len()));
    }
    let end = if range.end_inclusive {
        upper_bound(open_times, range.end_ms)
    } else {
        lower_bound(open_times, range.end_ms)
    };
    RangeBounds::new(start, end)
}

/// Returns the bounds of entries in the inclusive range
/// `start_ms..=end_ms`.
#[must_use]
pub fn inclusive_bounds(open_times: &[i64], start_ms: i64, end_ms: i64) -> RangeBounds {
    bounds_for(open_times, TimeRange::inclusive(start_ms, end_ms))
}

/// Returns the bounds of entries in the half-open range
/// `start_ms..end_ms`.
#[must_use]
pub fn half_open_bounds(open_times: &[i64], start_ms: i64, end_ms: i64) -> RangeBounds {
    bounds_for(open_times, TimeRange::half_open(start_ms, end_ms))
}

/// Returns how many entries fall inside `range`.
#[must_use]
pub fn count_in_range(open_times: &[i64], range: TimeRange) -> usize {
    bounds_for(open_times, range).len()
}

/// Returns the first index exactly equal to `target_ms`, if present.
#[must_use]
pub fn find_exact(open_times: &[i64], target_ms: i64) -> Option<usize> {
    let index = lower_bound(open_times, target_ms);
    match open_times.get(index) {
        Some(&value) if value == target_ms => Some(index),
        _ => None,
    }
}

/// Returns `true` when `target_ms` is present.
#[must_use]
pub fn contains(open_times: &[i64], target_ms: i64) -> bool {
    find_exact(open_times, target_ms).is_some()
}

/// Returns the last index whose entry is `<= target_ms`, if any.
#[must_use]
pub fn floor_index(open_times: &[i64], target_ms: i64) -> Option<usize> {
    upper_bound(open_times, target_ms).checked_sub(1)
}

/// Returns the first index whose entry is `>= target_ms`, if any.
#[must_use]
pub fn ceil_index(open_times: &[i64], target_ms: i64) -> Option<usize> {
    let index = lower_bound(open_times, target_ms);
    if index < open_times.len() {
        Some(index)
    } else {
        None
    }
}

/// Returns the index of the entry closest in time to `target_ms`.
///
/// Ties resolve to the earlier entry, and among duplicates of the
/// winning time the first index wins. Returns `None` when empty.
#[must_use]
pub fn nearest_index(open_times: &[i64], target_ms: i64) -> Option<usize> {
    let ceil = ceil_index(open_times, target_ms);
    let floor = floor_index(open_times, target_ms)
        .and_then(|index| open_times.get(index).copied())
        .and_then(|value| find_exact(open_times, value));
    match (floor, ceil) {
        (None, candidate) => candidate,
        (candidate, None) => candidate,
        (Some(floor_idx), Some(ceil_idx)) => {
            let floor_value = open_times.get(floor_idx).copied().unwrap_or(target_ms);
            let ceil_value = open_times.get(ceil_idx).copied().unwrap_or(target_ms);
            let target = i128::from(target_ms);
            let floor_distance = (target - i128::from(floor_value)).unsigned_abs();
            let ceil_distance = (i128::from(ceil_value) - target).unsigned_abs();
            if ceil_distance < floor_distance {
                Some(ceil_idx)
            } else {
                Some(floor_idx)
            }
        }
    }
}

/// Returns the index of the first entry smaller than its predecessor.
///
/// Returns `None` when the slice is non-decreasing (including empty
/// and single-entry slices).
#[must_use]
pub fn first_out_of_order_index(open_times: &[i64]) -> Option<usize> {
    open_times
        .windows(2)
        .position(|pair| match (pair.first(), pair.get(1)) {
            (Some(previous), Some(current)) => current < previous,
            _ => false,
        })
        .map(|window_start| window_start.saturating_add(1))
}

/// Returns `true` when the slice is in non-decreasing order.
#[must_use]
pub fn is_sorted(open_times: &[i64]) -> bool {
    first_out_of_order_index(open_times).is_none()
}

/// Checks that `open_times` is non-decreasing.
///
/// # Errors
///
/// Returns [`OpenTimeIndexError::NotSorted`] naming the first
/// out-of-order entry when the slice is not sorted.
pub fn validate_sorted(open_times: &[i64]) -> Result<(), OpenTimeIndexError> {
    match first_out_of_order_index(open_times) {
        None => Ok(()),
        Some(index) => Err(OpenTimeIndexError::NotSorted {
            index,
            previous_ms: index
                .checked_sub(1)
                .and_then(|previous| open_times.get(previous).copied())
                .unwrap_or(i64::MIN),
            current_ms: open_times.get(index).copied().unwrap_or(i64::MIN),
        }),
    }
}

/// Slices the rows parallel to `open_times` down to `range`.
///
/// Only the first `min(open_times.len(), items.len())` rows are
/// considered, so mismatched parallel lengths truncate instead of
/// panicking or reading past the shorter side.
#[must_use]
pub fn slice_by_open_time<'a, T>(open_times: &[i64], items: &'a [T], range: TimeRange) -> &'a [T] {
    let usable = open_times.len().min(items.len());
    let times = open_times.get(..usable).unwrap_or(&[]);
    let bounds = bounds_for(times, range).clamp_to_len(items.len());
    items.get(bounds.as_range()).unwrap_or(&[])
}

/// Owned sorted index of candle open times, duplicates preserved.
///
/// Entries stay in non-decreasing order after every mutation, so all
/// lookups are binary searches and every range is a contiguous slice.
/// Insertion and removal shift the tail, which suits the mostly
/// append-ordered growth of a candle store.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenTimeIndex {
    /// Open times in non-decreasing order, one per stored row.
    pub open_times: Vec<i64>,
}

impl OpenTimeIndex {
    /// Creates an empty index.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            open_times: Vec::new(),
        }
    }

    /// Creates an empty index with room for `capacity` entries.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            open_times: Vec::with_capacity(capacity),
        }
    }

    /// Builds an index from already-sorted open times.
    ///
    /// # Errors
    ///
    /// Returns [`OpenTimeIndexError::NotSorted`] when `open_times` is
    /// not in non-decreasing order; the input is not silently sorted,
    /// because that would break its correspondence with stored rows.
    pub fn from_sorted(open_times: Vec<i64>) -> Result<Self, OpenTimeIndexError> {
        validate_sorted(&open_times)?;
        Ok(Self { open_times })
    }

    /// Builds an index by sorting arbitrary open times.
    ///
    /// Duplicates are kept. Use this only when row correspondence does
    /// not matter, or when the rows are sorted by the same key.
    #[must_use]
    pub fn from_unsorted(mut open_times: Vec<i64>) -> Self {
        open_times.sort_unstable();
        Self { open_times }
    }

    /// Returns the number of indexed entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.open_times.len()
    }

    /// Returns `true` when the index holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.open_times.is_empty()
    }

    /// Removes every entry, keeping allocated capacity.
    pub fn clear(&mut self) {
        self.open_times.clear();
    }

    /// Returns all open times in ascending order.
    #[must_use]
    pub fn open_times(&self) -> &[i64] {
        &self.open_times
    }

    /// Returns the entry at `index`, if it exists.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<i64> {
        self.open_times.get(index).copied()
    }

    /// Returns the earliest open time, if any.
    #[must_use]
    pub fn first(&self) -> Option<i64> {
        self.open_times.first().copied()
    }

    /// Returns the latest open time, if any.
    #[must_use]
    pub fn last(&self) -> Option<i64> {
        self.open_times.last().copied()
    }

    /// Returns `latest - earliest`, or `None` when empty or when the
    /// subtraction would overflow. A single entry spans `Some(0)`.
    #[must_use]
    pub fn span_ms(&self) -> Option<i64> {
        match (self.first(), self.last()) {
            (Some(earliest), Some(latest)) => latest.checked_sub(earliest),
            _ => None,
        }
    }

    /// Appends `open_time_ms` when it does not break the ordering.
    ///
    /// Returns `true` when appended. This is the fast path for live
    /// candle arrival; out-of-order times need [`Self::insert`].
    pub fn append_sorted(&mut self, open_time_ms: i64) -> bool {
        match self.last() {
            Some(latest) if open_time_ms < latest => false,
            _ => {
                self.open_times.push(open_time_ms);
                true
            }
        }
    }

    /// Inserts `open_time_ms` in sorted position, after any existing
    /// duplicates, and returns the index it landed at.
    pub fn insert(&mut self, open_time_ms: i64) -> usize {
        let position = upper_bound(&self.open_times, open_time_ms);
        self.open_times.insert(position, open_time_ms);
        position
    }

    /// Merges another sorted list into this index, preserving
    /// duplicates from both sides.
    ///
    /// # Errors
    ///
    /// Returns [`OpenTimeIndexError::NotSorted`] and leaves the index
    /// unchanged when `other` is not in non-decreasing order.
    pub fn merge_sorted(&mut self, other: &[i64]) -> Result<usize, OpenTimeIndexError> {
        validate_sorted(other)?;
        let added = other.len();
        let mut merged = Vec::with_capacity(self.len().saturating_add(added));
        let mut left_index = 0_usize;
        let mut right_index = 0_usize;
        loop {
            let left_value = self.open_times.get(left_index).copied();
            let right_value = other.get(right_index).copied();
            match (left_value, right_value) {
                (Some(left), Some(right)) => {
                    if left <= right {
                        merged.push(left);
                        left_index = left_index.saturating_add(1);
                    } else {
                        merged.push(right);
                        right_index = right_index.saturating_add(1);
                    }
                }
                (Some(left), None) => {
                    merged.push(left);
                    left_index = left_index.saturating_add(1);
                }
                (None, Some(right)) => {
                    merged.push(right);
                    right_index = right_index.saturating_add(1);
                }
                (None, None) => break,
            }
        }
        self.open_times = merged;
        Ok(added)
    }

    /// Returns the first index whose entry is `>= target_ms`.
    #[must_use]
    pub fn lower_bound(&self, target_ms: i64) -> usize {
        lower_bound(&self.open_times, target_ms)
    }

    /// Returns the first index whose entry is `> target_ms`.
    #[must_use]
    pub fn upper_bound(&self, target_ms: i64) -> usize {
        upper_bound(&self.open_times, target_ms)
    }

    /// Returns the bounds of entries inside `range`.
    #[must_use]
    pub fn bounds_for(&self, range: TimeRange) -> RangeBounds {
        bounds_for(&self.open_times, range)
    }

    /// Returns the open times inside `range` as a contiguous slice.
    #[must_use]
    pub fn times_in_range(&self, range: TimeRange) -> &[i64] {
        let bounds = self.bounds_for(range);
        self.open_times.get(bounds.as_range()).unwrap_or(&[])
    }

    /// Returns how many entries fall inside `range`.
    #[must_use]
    pub fn count_in_range(&self, range: TimeRange) -> usize {
        self.bounds_for(range).len()
    }

    /// Returns the first index exactly equal to `target_ms`, if any.
    #[must_use]
    pub fn find_exact(&self, target_ms: i64) -> Option<usize> {
        find_exact(&self.open_times, target_ms)
    }

    /// Returns `true` when `target_ms` is present.
    #[must_use]
    pub fn contains(&self, target_ms: i64) -> bool {
        contains(&self.open_times, target_ms)
    }

    /// Returns the last index whose entry is `<= target_ms`, if any.
    #[must_use]
    pub fn floor_index(&self, target_ms: i64) -> Option<usize> {
        floor_index(&self.open_times, target_ms)
    }

    /// Returns the first index whose entry is `>= target_ms`, if any.
    #[must_use]
    pub fn ceil_index(&self, target_ms: i64) -> Option<usize> {
        ceil_index(&self.open_times, target_ms)
    }

    /// Returns the index closest in time to `target_ms`, ties to the
    /// earlier entry. Returns `None` when empty.
    #[must_use]
    pub fn nearest_index(&self, target_ms: i64) -> Option<usize> {
        nearest_index(&self.open_times, target_ms)
    }

    /// Removes the first entry equal to `target_ms`.
    ///
    /// Returns `true` when an entry was removed.
    pub fn remove_first(&mut self, target_ms: i64) -> bool {
        match self.find_exact(target_ms) {
            Some(index) => {
                self.open_times.remove(index);
                true
            }
            None => false,
        }
    }

    /// Removes every entry equal to `target_ms`, returning the count.
    pub fn remove_all(&mut self, target_ms: i64) -> usize {
        let bounds = equal_range(&self.open_times, target_ms);
        let removed = bounds.len();
        if removed > 0 {
            self.open_times.drain(bounds.as_range());
        }
        removed
    }

    /// Collapses consecutive duplicates, returning how many entries
    /// were removed. Row correspondence shifts after this call.
    pub fn dedup(&mut self) -> usize {
        let before = self.len();
        self.open_times.dedup();
        before.saturating_sub(self.len())
    }

    /// Removes entries strictly before `cutoff_ms`, returning the
    /// count removed. Entries exactly at the cutoff are kept.
    pub fn prune_before(&mut self, cutoff_ms: i64) -> usize {
        let keep_from = self.lower_bound(cutoff_ms);
        self.open_times.drain(..keep_from);
        keep_from
    }

    /// Removes entries strictly after `cutoff_ms`, returning the
    /// count removed. Entries exactly at the cutoff are kept.
    pub fn prune_after(&mut self, cutoff_ms: i64) -> usize {
        let keep_until = self.upper_bound(cutoff_ms);
        let removed = self.len().saturating_sub(keep_until);
        self.open_times.truncate(keep_until);
        removed
    }

    /// Keeps only entries inside `range`, returning the count removed.
    pub fn retain_in_range(&mut self, range: TimeRange) -> usize {
        let bounds = self.bounds_for(range);
        let before = self.len();
        self.open_times.drain(bounds.end..);
        self.open_times.drain(..bounds.start);
        before.saturating_sub(self.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> OpenTimeIndex {
        OpenTimeIndex::from_sorted(vec![100, 200, 200, 300, 500]).unwrap_or_default()
    }

    #[test]
    fn bounds_bracket_duplicates() {
        let times = [100, 200, 200, 300, 500];
        assert_eq!(lower_bound(&times, 200), 1);
        assert_eq!(upper_bound(&times, 200), 3);
        assert_eq!(lower_bound(&times, 250), 3);
        assert_eq!(upper_bound(&times, 250), 3);
        assert_eq!(lower_bound(&times, 0), 0);
        assert_eq!(upper_bound(&times, 999), 5);
        assert_eq!(equal_range(&times, 200), RangeBounds::new(1, 3));
        assert!(equal_range(&times, 250).is_empty());
        assert_eq!(find_exact(&times, 200), Some(1));
        assert_eq!(find_exact(&times, 250), None);
        assert!(contains(&times, 500));
        assert!(!contains(&times, 501));
        assert_eq!(lower_bound(&[], 100), 0);
        assert_eq!(upper_bound(&[], 100), 0);
    }

    #[test]
    fn range_kinds_select_expected_slices() {
        let index = sample();
        assert_eq!(index.len(), 5);
        assert!(!index.is_empty());
        assert_eq!(
            index.times_in_range(TimeRange::inclusive(200, 300)),
            &[200, 200, 300]
        );
        assert_eq!(
            index.times_in_range(TimeRange::half_open(200, 300)),
            &[200, 200]
        );
        assert_eq!(
            index.times_in_range(TimeRange::exclusive(100, 500)),
            &[200, 200, 300]
        );
        assert_eq!(inclusive_bounds(index.open_times(), 0, 1_000).len(), 5);
        assert_eq!(half_open_bounds(index.open_times(), 500, 500).len(), 0);
        assert_eq!(
            count_in_range(index.open_times(), TimeRange::inclusive(200, 200)),
            2
        );
        assert!(index
            .times_in_range(TimeRange::inclusive(300, 100))
            .is_empty());
        assert!(index
            .times_in_range(TimeRange::half_open(200, 200))
            .is_empty());
        assert_eq!(
            bounds_for(index.open_times(), TimeRange::inclusive(300, 100)),
            RangeBounds::empty_at(3)
        );
    }

    #[test]
    fn time_range_contains_and_span_are_checked() {
        let range = TimeRange::half_open(100, 200);
        assert!(range.contains(100));
        assert!(range.contains(199));
        assert!(!range.contains(200));
        assert!(!range.contains(99));
        assert!(!range.is_empty());
        assert!(TimeRange::exclusive(100, 100).is_empty());
        assert!(!TimeRange::inclusive(100, 100).is_empty());
        assert!(TimeRange::inclusive(200, 100).is_empty());
        assert_eq!(range.span_ms(), Some(100));
        assert_eq!(TimeRange::inclusive(i64::MIN, i64::MAX).span_ms(), None);
        assert_eq!(TimeRange::new(5, 5, true, true).span_ms(), Some(0));
    }

    #[test]
    fn parallel_slice_truncates_mismatched_lengths() {
        let times = [100, 200, 300, 400];
        let rows = ["a", "b", "c"];
        assert_eq!(
            slice_by_open_time(&times, &rows, TimeRange::inclusive(200, 400)),
            &["b", "c"]
        );
        let longer_rows = ["a", "b", "c", "d", "e"];
        assert_eq!(
            slice_by_open_time(&times, &longer_rows, TimeRange::inclusive(0, 999)),
            &["a", "b", "c", "d"]
        );
        let empty: &[&str] = &[];
        assert_eq!(
            slice_by_open_time(&[], &rows, TimeRange::inclusive(0, 999)),
            empty
        );
        assert_eq!(
            slice_by_open_time(&times, &rows, TimeRange::inclusive(999, 0)),
            empty
        );
    }

    #[test]
    fn sorted_validation_reports_first_disorder() {
        assert!(is_sorted(&[]));
        assert!(is_sorted(&[7]));
        assert!(is_sorted(&[100, 200, 200, 300]));
        assert!(!is_sorted(&[100, 300, 200]));
        assert_eq!(validate_sorted(&[100, 200]), Ok(()));
        assert_eq!(
            validate_sorted(&[100, 300, 200, 50]),
            Err(OpenTimeIndexError::NotSorted {
                index: 2,
                previous_ms: 300,
                current_ms: 200,
            })
        );
        assert!(OpenTimeIndex::from_sorted(vec![300, 100]).is_err());
        let sorted = OpenTimeIndex::from_unsorted(vec![300, 100, 200, 200]);
        assert_eq!(sorted.open_times(), &[100, 200, 200, 300]);
        assert_eq!(sorted.first(), Some(100));
        assert_eq!(sorted.last(), Some(300));
        assert_eq!(sorted.get(2), Some(200));
        assert_eq!(sorted.get(9), None);
        assert_eq!(sorted.span_ms(), Some(200));
    }

    #[test]
    fn floor_ceil_and_nearest_resolve_edges() {
        let times = [100, 200, 200, 300];
        assert_eq!(floor_index(&times, 250), Some(2));
        assert_eq!(floor_index(&times, 99), None);
        assert_eq!(ceil_index(&times, 250), Some(3));
        assert_eq!(ceil_index(&times, 301), None);
        assert_eq!(nearest_index(&times, 200), Some(1));
        assert_eq!(nearest_index(&times, 150), Some(0));
        assert_eq!(nearest_index(&times, 151), Some(1));
        assert_eq!(nearest_index(&times, -1_000), Some(0));
        assert_eq!(nearest_index(&times, 1_000), Some(3));
        assert_eq!(nearest_index(&[], 0), None);
        let extremes = [i64::MIN, i64::MAX];
        assert_eq!(nearest_index(&extremes, i64::MAX), Some(1));
        assert_eq!(nearest_index(&extremes, i64::MIN), Some(0));
    }

    #[test]
    fn mutation_keeps_order_and_reports_counts() {
        let mut index = OpenTimeIndex::with_capacity(8);
        assert!(index.is_empty());
        assert!(index.append_sorted(100));
        assert!(index.append_sorted(300));
        assert!(!index.append_sorted(200));
        assert_eq!(index.insert(200), 1);
        assert_eq!(index.insert(200), 2);
        assert_eq!(index.open_times(), &[100, 200, 200, 300]);
        assert_eq!(index.merge_sorted(&[150, 300, 400]), Ok(3));
        assert_eq!(index.open_times(), &[100, 150, 200, 200, 300, 300, 400]);
        assert!(index.merge_sorted(&[500, 450]).is_err());
        assert_eq!(index.len(), 7);
        assert!(index.remove_first(200));
        assert!(!index.remove_first(999));
        assert_eq!(index.remove_all(300), 2);
        assert_eq!(index.dedup(), 0);
        assert_eq!(index.prune_before(200), 2);
        assert_eq!(index.prune_after(200), 1);
        assert_eq!(index.open_times(), &[200]);
        index.clear();
        assert!(index.is_empty());
        assert_eq!(index.span_ms(), None);
    }

    #[test]
    fn retain_and_bounds_helpers_page_and_chunk() {
        let mut index = sample();
        assert_eq!(index.retain_in_range(TimeRange::inclusive(200, 300)), 2);
        assert_eq!(index.open_times(), &[200, 200, 300]);
        let bounds = RangeBounds::new(2, 9);
        assert_eq!(bounds.len(), 7);
        assert!(bounds.contains_index(2));
        assert!(!bounds.contains_index(9));
        assert_eq!(bounds.as_range(), 2..9);
        assert_eq!(bounds.clamp_to_len(5), RangeBounds::new(2, 5));
        assert_eq!(
            bounds.intersect(RangeBounds::new(5, 20)),
            RangeBounds::new(5, 9)
        );
        assert!(bounds.intersect(RangeBounds::new(9, 12)).is_empty());
        assert_eq!(bounds.page(2, 3), RangeBounds::new(4, 7));
        assert_eq!(bounds.page(99, 3), RangeBounds::empty_at(9));
        assert_eq!(bounds.page(0, 0), RangeBounds::empty_at(2));
        assert_eq!(
            bounds.chunks(3),
            vec![
                RangeBounds::new(2, 5),
                RangeBounds::new(5, 8),
                RangeBounds::new(8, 9),
            ]
        );
        assert!(bounds.chunks(0).is_empty());
        assert_eq!(RangeBounds::new(5, 3), RangeBounds::empty_at(5));
        assert_eq!(RangeBounds::full(4), RangeBounds::new(0, 4));
        assert_eq!(RangeBounds::default(), RangeBounds::empty_at(0));
    }

    #[test]
    fn empty_index_answers_without_panicking() {
        let mut index = OpenTimeIndex::new();
        assert_eq!(index.lower_bound(0), 0);
        assert_eq!(index.upper_bound(0), 0);
        assert_eq!(index.find_exact(0), None);
        assert!(!index.contains(0));
        assert_eq!(index.floor_index(0), None);
        assert_eq!(index.ceil_index(0), None);
        assert_eq!(index.nearest_index(0), None);
        assert!(index
            .times_in_range(TimeRange::inclusive(i64::MIN, i64::MAX))
            .is_empty());
        assert_eq!(index.count_in_range(TimeRange::inclusive(0, 10)), 0);
        assert!(!index.remove_first(0));
        assert_eq!(index.remove_all(0), 0);
        assert_eq!(index.prune_before(i64::MAX), 0);
        assert_eq!(index.prune_after(i64::MIN), 0);
        assert_eq!(index.retain_in_range(TimeRange::inclusive(0, 10)), 0);
        assert_eq!(index.first(), None);
        assert_eq!(index.last(), None);
    }
}
