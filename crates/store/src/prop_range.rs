//! Property-style tests for range queries over timestamped points.
//!
//! This module is fully self-contained (std only, no imports from other
//! project modules) and pure: no network, file, or clock access. It models
//! the store's range-query contract in miniature — a half-open timestamp
//! range `[start_ms, end_ms)` over a slice of points — and provides the
//! invariant checkers plus a deterministic pseudo-random generator used by
//! the property-style tests below.
//!
//! The invariants under test are:
//!
//! * **Subset:** every point returned by a range query occurs in the source
//!   data, with at least the same multiplicity (no invented points, no
//!   duplicated points beyond what the source holds).
//! * **Ordering:** results are sorted ascending by timestamp (ties broken
//!   by value, so the order is total and deterministic).
//! * **Bounds:** every returned point lies inside the queried range.
//! * **Completeness:** no source point inside the range is missing.
//! * **Monotonicity:** widening a range never loses points; the narrower
//!   result is a subset of the wider result.
//!
//! Values are integers (for example scaled prices), so no floating-point
//! comparison is involved anywhere.

/// One timestamped observation, e.g. a candle close stored as an integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Hash)]
pub struct TimedPoint {
    /// Timestamp in milliseconds.
    pub timestamp_ms: i64,
    /// Integer payload (for example a scaled price).
    pub value: i64,
}

impl TimedPoint {
    /// Creates a point at `timestamp_ms` carrying `value`.
    pub fn new(timestamp_ms: i64, value: i64) -> Self {
        Self {
            timestamp_ms,
            value,
        }
    }
}

/// A half-open timestamp range: `start_ms` is included, `end_ms` is not.
///
/// An inverted or zero-width range (`end_ms <= start_ms`) is empty and
/// matches nothing; it is never an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct RangeQuery {
    /// Inclusive lower bound in milliseconds.
    pub start_ms: i64,
    /// Exclusive upper bound in milliseconds.
    pub end_ms: i64,
}

impl RangeQuery {
    /// Creates a half-open range `[start_ms, end_ms)`.
    pub fn new(start_ms: i64, end_ms: i64) -> Self {
        Self { start_ms, end_ms }
    }

    /// Returns `true` when the range matches nothing.
    pub fn is_empty(&self) -> bool {
        self.end_ms <= self.start_ms
    }

    /// Width of the range in milliseconds, saturating at the `i64` limits
    /// and never negative.
    pub fn span_ms(&self) -> i64 {
        self.end_ms.saturating_sub(self.start_ms).max(0)
    }

    /// Returns `true` when `timestamp_ms` lies in `[start_ms, end_ms)`.
    pub fn contains(&self, timestamp_ms: i64) -> bool {
        timestamp_ms >= self.start_ms && timestamp_ms < self.end_ms
    }

    /// Returns `true` when this range fully covers `other`.
    ///
    /// An empty `other` is covered by any range; an empty `self` covers
    /// only an empty `other`.
    pub fn covers(&self, other: RangeQuery) -> bool {
        if other.is_empty() {
            return true;
        }
        if self.is_empty() {
            return false;
        }
        self.start_ms <= other.start_ms && other.end_ms <= self.end_ms
    }

    /// Widens the range by `margin_ms` on both sides, saturating at the
    /// `i64` limits. A negative margin is treated as zero.
    pub fn widened(&self, margin_ms: i64) -> RangeQuery {
        let margin = margin_ms.max(0);
        RangeQuery {
            start_ms: self.start_ms.saturating_sub(margin),
            end_ms: self.end_ms.saturating_add(margin),
        }
    }
}

/// Runs a range query: all points of `points` inside `query`, sorted
/// ascending by `(timestamp_ms, value)`.
///
/// The input slice is not modified and need not be sorted. Empty input and
/// empty/inverted queries simply yield an empty result.
pub fn range_query(points: &[TimedPoint], query: RangeQuery) -> Vec<TimedPoint> {
    let mut result: Vec<TimedPoint> = points
        .iter()
        .copied()
        .filter(|point| query.contains(point.timestamp_ms))
        .collect();
    result.sort_unstable();
    result
}

/// Returns `true` when `points` is sorted ascending by
/// `(timestamp_ms, value)`. Empty and single-point slices are sorted.
pub fn is_sorted_ascending(points: &[TimedPoint]) -> bool {
    points.windows(2).all(|pair| pair[0] <= pair[1])
}

/// Returns `true` when every point of `points` lies inside `query`.
/// Vacuously true for an empty slice.
pub fn all_within_range(points: &[TimedPoint], query: RangeQuery) -> bool {
    points
        .iter()
        .all(|point| query.contains(point.timestamp_ms))
}

/// Counts how many points of `points` lie inside `query`.
pub fn count_in_range(points: &[TimedPoint], query: RangeQuery) -> usize {
    points
        .iter()
        .filter(|point| query.contains(point.timestamp_ms))
        .count()
}

/// Returns `true` when `subset` is a sub-multiset of `superset`: each point
/// in `subset` can be matched to a distinct equal point in `superset`.
///
/// This is the precise "no invented or over-duplicated points" check for
/// range-query results, including when the source contains duplicates.
pub fn is_subset_of(subset: &[TimedPoint], superset: &[TimedPoint]) -> bool {
    if subset.len() > superset.len() {
        return false;
    }
    let mut used = vec![false; superset.len()];
    for needle in subset {
        let mut matched = false;
        for (index, candidate) in superset.iter().enumerate() {
            if !used[index] && candidate == needle {
                used[index] = true;
                matched = true;
                break;
            }
        }
        if !matched {
            return false;
        }
    }
    true
}

/// Outcome of checking every range-query invariant for one query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RangeReport {
    /// Result is a sub-multiset of the source points.
    pub is_subset: bool,
    /// Result is sorted ascending by `(timestamp_ms, value)`.
    pub is_sorted: bool,
    /// Every result point lies inside the queried range.
    pub all_within_bounds: bool,
    /// Result holds every source point inside the range (count matches).
    pub is_complete: bool,
}

impl RangeReport {
    /// Returns `true` when every invariant holds.
    pub fn is_valid(&self) -> bool {
        self.is_subset && self.is_sorted && self.all_within_bounds && self.is_complete
    }
}

/// Checks `result` (allegedly `range_query(source, query)`) against all
/// invariants and reports each one separately.
pub fn check_invariants(
    source: &[TimedPoint],
    query: RangeQuery,
    result: &[TimedPoint],
) -> RangeReport {
    RangeReport {
        is_subset: is_subset_of(result, source),
        is_sorted: is_sorted_ascending(result),
        all_within_bounds: all_within_range(result, query),
        is_complete: result.len() == count_in_range(source, query),
    }
}

/// Deterministic linear congruential generator for property-style tests.
///
/// Fixed seeds make every generated case reproducible without any external
/// crate or entropy source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lcg {
    /// Current generator state.
    pub state: u64,
}

impl Default for Lcg {
    fn default() -> Self {
        Self::new(0x9E37_79B9_7F4A_7C15)
    }
}

impl Lcg {
    /// Creates a generator from `seed`. A zero seed is remapped so the
    /// sequence never degenerates.
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x2545_F491_4F6C_DD1D
            } else {
                seed
            },
        }
    }

    /// Advances the generator and returns the next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // Xorshift the high bits down for better low-bit quality.
        let mut value = self.state;
        value ^= value >> 33;
        value = value.wrapping_mul(0xff51_afd7_ed55_8ccd);
        value ^= value >> 33;
        value
    }

    /// Returns a value in `[0, bound)`, or `0` when `bound` is zero.
    pub fn next_below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        self.next_u64() % bound
    }

    /// Returns a value in `[low, high)`, or `low` when the range is empty
    /// or inverted. Arithmetic saturates instead of overflowing.
    pub fn next_in_range(&mut self, low: i64, high: i64) -> i64 {
        let span = high.saturating_sub(low);
        if span <= 0 {
            return low;
        }
        let offset = i64::try_from(self.next_below(span as u64)).unwrap_or(0);
        low.saturating_add(offset)
    }
}

/// Generates `count` points with timestamps in
/// `[base_ms, base_ms + window_ms)` and small integer values.
///
/// Timestamps are deliberately unordered and may repeat, mirroring raw
/// stored data before a query sorts it. A non-positive `window_ms` yields
/// points all stamped at `base_ms`.
pub fn generate_points(seed: u64, count: usize, base_ms: i64, window_ms: i64) -> Vec<TimedPoint> {
    let mut rng = Lcg::new(seed);
    let end_ms = base_ms.saturating_add(window_ms.max(0));
    (0..count)
        .map(|_| TimedPoint {
            timestamp_ms: rng.next_in_range(base_ms, end_ms),
            value: rng.next_in_range(-1_000, 1_000),
        })
        .collect()
}

/// Generates a query with bounds drawn from `[base_ms, base_ms + window_ms]`.
///
/// Bounds are ordered so the range is usually non-empty, but equal bounds
/// (an empty range) can occur.
pub fn generate_query(seed: u64, base_ms: i64, window_ms: i64) -> RangeQuery {
    let mut rng = Lcg::new(seed);
    let end_ms = base_ms.saturating_add(window_ms.max(0));
    let first = rng.next_in_range(base_ms, end_ms.saturating_add(1));
    let second = rng.next_in_range(base_ms, end_ms.saturating_add(1));
    RangeQuery::new(first.min(second), first.max(second))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE_MS: i64 = 1_700_000_000_000;
    const WINDOW_MS: i64 = 86_400_000; // One day of milliseconds.

    #[test]
    fn boundaries_are_half_open() {
        let points = vec![
            TimedPoint::new(99, 1),
            TimedPoint::new(100, 2),
            TimedPoint::new(150, 3),
            TimedPoint::new(200, 4),
            TimedPoint::new(201, 5),
        ];
        let result = range_query(&points, RangeQuery::new(100, 200));
        assert_eq!(
            result,
            vec![TimedPoint::new(100, 2), TimedPoint::new(150, 3)]
        );
    }

    #[test]
    fn empty_and_inverted_queries_match_nothing() {
        let points = generate_points(7, 64, BASE_MS, WINDOW_MS);
        for query in [
            RangeQuery::new(BASE_MS, BASE_MS),
            RangeQuery::new(BASE_MS + WINDOW_MS, BASE_MS),
            RangeQuery::default(),
        ] {
            assert!(query.is_empty());
            assert!(range_query(&points, query).is_empty());
            assert_eq!(count_in_range(&points, query), 0);
        }
        let full = RangeQuery::new(BASE_MS, BASE_MS + WINDOW_MS);
        assert!(range_query(&[], full).is_empty());
        assert!(check_invariants(&[], full, &[]).is_valid());
    }

    #[test]
    fn property_subset_ordering_bounds_completeness() {
        for seed in 0..200_u64 {
            let points = generate_points(seed, 96, BASE_MS, WINDOW_MS);
            let query = generate_query(seed.wrapping_mul(31).wrapping_add(5), BASE_MS, WINDOW_MS);
            let result = range_query(&points, query);
            let report = check_invariants(&points, query, &result);
            assert!(report.is_subset, "seed {seed}: not a subset");
            assert!(report.is_sorted, "seed {seed}: not sorted");
            assert!(report.all_within_bounds, "seed {seed}: out of bounds");
            assert!(report.is_complete, "seed {seed}: incomplete");
            assert!(report.is_valid(), "seed {seed}: {report:?}");
        }
    }

    #[test]
    fn property_widening_never_loses_points() {
        for seed in 0..200_u64 {
            let points = generate_points(seed.wrapping_add(1_000), 80, BASE_MS, WINDOW_MS);
            let query = generate_query(seed.wrapping_mul(17).wrapping_add(3), BASE_MS, WINDOW_MS);
            let wider = query.widened(WINDOW_MS / 4);
            assert!(wider.covers(query), "seed {seed}: widened must cover");
            let narrow_result = range_query(&points, query);
            let wide_result = range_query(&points, wider);
            assert!(
                is_subset_of(&narrow_result, &wide_result),
                "seed {seed}: widening lost points"
            );
            assert!(wide_result.len() >= narrow_result.len());
            assert!(is_sorted_ascending(&wide_result));
        }
    }

    #[test]
    fn property_adjacent_ranges_partition_the_whole() {
        for seed in 0..100_u64 {
            let points = generate_points(seed.wrapping_add(5_000), 72, BASE_MS, WINDOW_MS);
            let mut rng = Lcg::new(seed.wrapping_add(9));
            let split = rng.next_in_range(BASE_MS, BASE_MS + WINDOW_MS);
            let left = range_query(&points, RangeQuery::new(BASE_MS, split));
            let right = range_query(&points, RangeQuery::new(split, BASE_MS + WINDOW_MS));
            let whole = range_query(&points, RangeQuery::new(BASE_MS, BASE_MS + WINDOW_MS));
            assert_eq!(
                left.len() + right.len(),
                whole.len(),
                "seed {seed}: split at {split} must partition"
            );
            assert!(is_subset_of(&left, &whole));
            assert!(is_subset_of(&right, &whole));
            if let (Some(last_left), Some(first_right)) = (left.last(), right.first()) {
                assert!(last_left.timestamp_ms < split);
                assert!(first_right.timestamp_ms >= split);
            }
        }
    }

    #[test]
    fn duplicates_keep_source_multiplicity() {
        let point = TimedPoint::new(500, 42);
        let points = vec![point, point, TimedPoint::new(600, 1)];
        let result = range_query(&points, RangeQuery::new(0, 1_000));
        assert_eq!(result.len(), 3);
        assert!(is_subset_of(&result, &points));
        // A third copy of the duplicated point would exceed the source.
        let inflated = vec![point, point, point];
        assert!(!is_subset_of(&inflated, &points));
        assert!(!is_subset_of(&points, &result[..2]));
        assert!(is_subset_of(&[], &points));
    }

    #[test]
    fn unsorted_input_yields_sorted_output_without_mutation() {
        let points = vec![
            TimedPoint::new(300, 3),
            TimedPoint::new(100, 9),
            TimedPoint::new(100, 1),
            TimedPoint::new(200, 2),
        ];
        let original = points.clone();
        let result = range_query(&points, RangeQuery::new(0, 1_000));
        assert_eq!(points, original);
        assert_eq!(
            result,
            vec![
                TimedPoint::new(100, 1),
                TimedPoint::new(100, 9),
                TimedPoint::new(200, 2),
                TimedPoint::new(300, 3),
            ]
        );
        assert!(is_sorted_ascending(&result));
        assert!(!is_sorted_ascending(&points));
    }

    #[test]
    fn extreme_bounds_do_not_overflow() {
        let points = vec![
            TimedPoint::new(i64::MIN, 1),
            TimedPoint::new(0, 2),
            TimedPoint::new(i64::MAX, 3),
        ];
        let everything = RangeQuery::new(i64::MIN, i64::MAX);
        assert_eq!(everything.span_ms(), i64::MAX);
        // i64::MAX itself is the exclusive bound, so it is not included.
        assert_eq!(range_query(&points, everything).len(), 2);
        let widened = RangeQuery::new(i64::MIN, i64::MAX).widened(i64::MAX);
        assert_eq!(widened.start_ms, i64::MIN);
        assert_eq!(widened.end_ms, i64::MAX);
        assert_eq!(RangeQuery::new(10, 5).span_ms(), 0);
        assert_eq!(Lcg::new(1).next_in_range(10, 10), 10);
        assert_eq!(Lcg::new(1).next_below(0), 0);
    }

    #[test]
    fn generator_is_deterministic() {
        let first = generate_points(123, 32, BASE_MS, WINDOW_MS);
        let second = generate_points(123, 32, BASE_MS, WINDOW_MS);
        assert_eq!(first, second);
        let other = generate_points(124, 32, BASE_MS, WINDOW_MS);
        assert_ne!(first, other);
        for point in &first {
            assert!(point.timestamp_ms >= BASE_MS);
            assert!(point.timestamp_ms < BASE_MS + WINDOW_MS);
        }
        assert!(generate_points(1, 0, BASE_MS, WINDOW_MS).is_empty());
        assert_eq!(
            generate_query(9, BASE_MS, WINDOW_MS),
            generate_query(9, BASE_MS, WINDOW_MS)
        );
    }
}
