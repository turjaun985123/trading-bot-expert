//! Property checks for the walk-forward moving-average grid.
//!
//! Step 4 selects MA parameters on each 30-day train window only, from
//! `fast in {5, 9, 12, 21}` crossed with `slow in {21, 30, 50, 100}`,
//! keeping only `fast < slow`, then measures the chosen pair on the
//! following 7-day out-of-sample window. This module is a standalone,
//! std-only re-derivation of that grid plus the invariants every grid
//! must satisfy, so property-style tests can sweep many generated
//! period sets without external crates. It performs no scoring, no
//! selection, and no I/O, and makes no profit or accuracy claim: a
//! well-formed grid says nothing about out-of-sample performance.

use std::collections::BTreeSet;

/// Fast periods in the default Step 4 grid, ascending, in bars.
pub const FAST_PERIODS: [usize; 4] = [5, 9, 12, 21];

/// Slow periods in the default Step 4 grid, ascending, in bars.
pub const SLOW_PERIODS: [usize; 4] = [21, 30, 50, 100];

/// Valid pairs in the default grid: `4 + 4 + 4 + 3 = 15`.
///
/// Only `fast == slow == 21` is dropped from the 16-cell cross product.
pub const DEFAULT_GRID_LEN: usize = 15;

/// One moving-average parameter pair, in bars. Valid iff `0 < fast < slow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GridPair {
    /// Fast moving-average period, in bars.
    pub fast: usize,
    /// Slow moving-average period, in bars.
    pub slow: usize,
}

impl GridPair {
    /// Whether this pair satisfies `0 < fast < slow`.
    pub fn is_valid(&self) -> bool {
        self.fast > 0 && self.fast < self.slow
    }
}

/// Builds a grid from period lists, keeping only valid pairs.
///
/// Zero periods and `fast >= slow` cells are skipped. Duplicate input
/// periods and duplicate pairs are removed, preserving first-seen
/// order (fast-major, then slow), so the result is deterministic for
/// a given input order and always unique.
pub fn build_grid(fast_periods: &[usize], slow_periods: &[usize]) -> Vec<GridPair> {
    let mut seen: BTreeSet<GridPair> = BTreeSet::new();
    let mut grid: Vec<GridPair> = Vec::new();
    for &fast in fast_periods {
        for &slow in slow_periods {
            let pair = GridPair { fast, slow };
            if pair.is_valid() && seen.insert(pair) {
                grid.push(pair);
            }
        }
    }
    grid
}

/// The default Step 4 grid: 15 pairs, fast-major ascending order.
pub fn default_grid() -> Vec<GridPair> {
    build_grid(&FAST_PERIODS, &SLOW_PERIODS)
}

/// Whether every pair in `grid` satisfies `0 < fast < slow`.
///
/// Vacuously true for an empty grid; callers that require candidates
/// must also check non-emptiness (see [`check_grid`]).
pub fn all_fast_lt_slow(grid: &[GridPair]) -> bool {
    grid.iter().all(GridPair::is_valid)
}

/// Whether no pair occurs more than once in `grid`.
pub fn all_unique(grid: &[GridPair]) -> bool {
    let mut seen: BTreeSet<GridPair> = BTreeSet::new();
    grid.iter().all(|pair| seen.insert(*pair))
}

/// Brute-force count of distinct valid pairs in the cross product.
///
/// This is the independent oracle the property tests compare
/// [`build_grid`] against; it shares no code path with it beyond the
/// validity predicate.
pub fn expected_count(fast_periods: &[usize], slow_periods: &[usize]) -> usize {
    let distinct: BTreeSet<GridPair> = fast_periods
        .iter()
        .flat_map(|&fast| {
            slow_periods
                .iter()
                .map(move |&slow| GridPair { fast, slow })
        })
        .filter(GridPair::is_valid)
        .collect();
    distinct.len()
}

/// Outcome of checking every grid invariant at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridReport {
    /// Number of pairs checked.
    pub len: usize,
    /// Every pair satisfies `0 < fast < slow`.
    pub all_fast_lt_slow: bool,
    /// No pair is repeated.
    pub all_unique: bool,
    /// At least one candidate pair exists.
    pub non_empty: bool,
}

impl GridReport {
    /// Whether all invariants hold, including non-emptiness.
    pub fn is_ok(&self) -> bool {
        self.all_fast_lt_slow && self.all_unique && self.non_empty
    }
}

/// Checks all grid invariants and reports them individually.
pub fn check_grid(grid: &[GridPair]) -> GridReport {
    GridReport {
        len: grid.len(),
        all_fast_lt_slow: all_fast_lt_slow(grid),
        all_unique: all_unique(grid),
        non_empty: !grid.is_empty(),
    }
}

/// Deterministic xorshift64 generator for property sweeps in tests.
///
/// Not cryptographic and not for market simulation; it only produces
/// reproducible pseudo-random period sets without external crates.
/// A zero seed is remapped, since xorshift is stuck at zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XorShift64 {
    state: u64,
}

impl XorShift64 {
    /// Creates a generator from `seed` (zero is remapped to a fixed value).
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    /// Next pseudo-random `u64`.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    /// Next value in `0..bound`, or `0` when `bound` is zero.
    pub fn next_below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() % bound as u64) as usize
    }

    /// A period list of length `0..=max_len`, values in `0..=max_period`.
    ///
    /// Zeroes and duplicates are deliberately possible: the grid
    /// builder must filter and deduplicate them.
    pub fn period_list(&mut self, max_len: usize, max_period: usize) -> Vec<usize> {
        let len = self.next_below(max_len.saturating_add(1));
        (0..len)
            .map(|_| self.next_below(max_period.saturating_add(1)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_grid_has_15_valid_unique_pairs() {
        let grid = default_grid();
        assert_eq!(grid.len(), DEFAULT_GRID_LEN);
        assert!(check_grid(&grid).is_ok());
        assert_eq!(grid.len(), expected_count(&FAST_PERIODS, &SLOW_PERIODS));
    }

    #[test]
    fn default_grid_excludes_equal_and_inverted_pairs() {
        let grid = default_grid();
        assert!(!grid.contains(&GridPair { fast: 21, slow: 21 }));
        for pair in &grid {
            assert!(pair.fast < pair.slow, "invalid pair {pair:?}");
            assert!(FAST_PERIODS.contains(&pair.fast));
            assert!(SLOW_PERIODS.contains(&pair.slow));
        }
        // Boundary pairs that must be present.
        assert!(grid.contains(&GridPair { fast: 5, slow: 21 }));
        assert!(grid.contains(&GridPair {
            fast: 21,
            slow: 100
        }));
    }

    #[test]
    fn default_grid_order_is_deterministic_fast_major() {
        let grid = default_grid();
        assert_eq!(grid, default_grid());
        let mut sorted = grid.clone();
        sorted.sort_unstable();
        assert_eq!(grid, sorted, "ascending inputs give sorted output");
    }

    #[test]
    fn duplicates_and_zeroes_are_removed() {
        let grid = build_grid(&[9, 9, 0, 5, 9], &[30, 30, 0, 21]);
        assert_eq!(
            grid,
            vec![
                GridPair { fast: 9, slow: 30 },
                GridPair { fast: 9, slow: 21 },
                GridPair { fast: 5, slow: 30 },
                GridPair { fast: 5, slow: 21 },
            ]
        );
        assert!(all_unique(&grid));
    }

    #[test]
    fn empty_or_all_invalid_inputs_yield_empty_grid() {
        assert!(build_grid(&[], &SLOW_PERIODS).is_empty());
        assert!(build_grid(&FAST_PERIODS, &[]).is_empty());
        assert!(build_grid(&[50, 100], &[5, 9]).is_empty());
        assert!(build_grid(&[0], &[0]).is_empty());
        // Empty is vacuously valid/unique but not usable for selection.
        let report = check_grid(&[]);
        assert!(report.all_fast_lt_slow && report.all_unique);
        assert!(!report.is_ok());
    }

    #[test]
    fn checkers_reject_hand_built_bad_grids() {
        let inverted = [GridPair { fast: 30, slow: 9 }];
        assert!(!all_fast_lt_slow(&inverted));
        let equal = [GridPair { fast: 21, slow: 21 }];
        assert!(!all_fast_lt_slow(&equal));
        let dup = [
            GridPair { fast: 9, slow: 30 },
            GridPair { fast: 9, slow: 30 },
        ];
        assert!(all_fast_lt_slow(&dup));
        assert!(!all_unique(&dup));
        assert!(!check_grid(&dup).is_ok());
    }

    #[test]
    fn property_generated_grids_are_valid_unique_and_complete() {
        let mut rng = XorShift64::new(0x5EED_2026);
        for case in 0..2_000 {
            let fast = rng.period_list(8, 120);
            let slow = rng.period_list(8, 120);
            let grid = build_grid(&fast, &slow);
            assert!(all_fast_lt_slow(&grid), "case {case}: {grid:?}");
            assert!(all_unique(&grid), "case {case}: {grid:?}");
            assert_eq!(
                grid.len(),
                expected_count(&fast, &slow),
                "case {case}: fast={fast:?} slow={slow:?}"
            );
            for pair in &grid {
                assert!(fast.contains(&pair.fast) && slow.contains(&pair.slow));
            }
        }
    }

    #[test]
    fn property_input_permutation_preserves_pair_set() {
        let mut rng = XorShift64::new(42);
        for _ in 0..500 {
            let mut fast = rng.period_list(6, 100);
            let mut slow = rng.period_list(6, 100);
            let before: BTreeSet<GridPair> = build_grid(&fast, &slow).into_iter().collect();
            fast.reverse();
            slow.reverse();
            let after: BTreeSet<GridPair> = build_grid(&fast, &slow).into_iter().collect();
            assert_eq!(before, after);
            // Rebuilding from a grid's own periods is idempotent as a set.
            let rebuilt_fast: Vec<usize> = before.iter().map(|p| p.fast).collect();
            let rebuilt_slow: Vec<usize> = before.iter().map(|p| p.slow).collect();
            let rebuilt: BTreeSet<GridPair> = build_grid(&rebuilt_fast, &rebuilt_slow)
                .into_iter()
                .collect();
            assert!(before.is_subset(&rebuilt));
        }
    }

    #[test]
    fn property_adding_periods_never_shrinks_grid() {
        let mut rng = XorShift64::new(7);
        for _ in 0..500 {
            let fast = rng.period_list(6, 100);
            let slow = rng.period_list(6, 100);
            let base: BTreeSet<GridPair> = build_grid(&fast, &slow).into_iter().collect();
            let mut fast_more = fast.clone();
            fast_more.push(rng.next_below(121));
            let mut slow_more = slow.clone();
            slow_more.push(rng.next_below(121));
            let grown: BTreeSet<GridPair> =
                build_grid(&fast_more, &slow_more).into_iter().collect();
            assert!(base.is_subset(&grown));
            assert!(all_unique(&build_grid(&fast_more, &slow_more)));
        }
    }
}
