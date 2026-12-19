//! MA crossover parameter grid for Step 5 strategy depth.
//!
//! Enumerates every `(fast, slow)` simple-moving-average period pair from
//! `fast in [5, 9, 12, 21]` and `slow in [21, 30, 50, 100]` subject to
//! `fast < slow`. That constraint removes exactly one combination
//! (`21/21`), leaving 15 pairs. The grid is the candidate set the
//! walk-forward harness selects from on training data only; this module
//! only enumerates and labels pairs — it computes no signals, no fills,
//! and no returns, and it makes no claim that any pair is profitable.
//! A pair passes the Step 5 gate only if its out-of-sample compounded
//! return is positive after fees and slippage, which is measured
//! elsewhere; negative results are reported as negative.
//!
//! Ordering is deterministic: fast period ascending, then slow period
//! ascending. Index-based access (`pair_at`, `index_of`) therefore gives
//! stable identifiers for reports across runs.

/// Fast-period candidates, ascending, in bars.
pub const FAST_PERIODS: [usize; 4] = [5, 9, 12, 21];

/// Slow-period candidates, ascending, in bars.
pub const SLOW_PERIODS: [usize; 4] = [21, 30, 50, 100];

/// Number of valid pairs: `4 * 4 - 1` (only `21/21` violates `fast < slow`).
pub const MA_GRID_COUNT: usize = 15;

/// The Step 3 baseline pair (`9/21`), retained in the grid for continuity
/// with the earlier recorded-data backtest.
pub const BASELINE_PAIR: MaPair = MaPair { fast: 9, slow: 21 };

/// One MA crossover parameter pair: a fast and a slow period, in bars.
///
/// A pair is only meaningful when `fast < slow` and both periods are
/// non-zero; [`MaPair::is_valid`] checks that, and [`ma_grid`] only ever
/// yields valid pairs that are also members of the Step 5 grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MaPair {
    /// Fast moving-average period in bars.
    pub fast: usize,
    /// Slow moving-average period in bars.
    pub slow: usize,
}

impl MaPair {
    /// Creates a pair without validating it; use [`MaPair::is_valid`] or
    /// [`validate_pair`] to check it.
    pub const fn new(fast: usize, slow: usize) -> Self {
        Self { fast, slow }
    }

    /// Returns `true` when both periods are non-zero and `fast < slow`.
    ///
    /// This is the structural validity rule only; grid membership is
    /// checked separately by [`contains`].
    pub const fn is_valid(&self) -> bool {
        self.fast > 0 && self.slow > 0 && self.fast < self.slow
    }

    /// Machine-readable label, e.g. `"ma_9_21"`.
    ///
    /// Labels are unique across the grid and stable across runs, so they
    /// are safe as report row keys and file-name fragments.
    pub fn label(&self) -> String {
        format!("ma_{}_{}", self.fast, self.slow)
    }

    /// Human-readable label, e.g. `"MA 9/21"`.
    pub fn display_label(&self) -> String {
        format!("MA {}/{}", self.fast, self.slow)
    }

    /// Bars of history needed before both averages are defined, i.e. the
    /// slow period. A crossover additionally needs one prior bar to
    /// compare against, which callers must account for separately.
    pub const fn warmup_bars(&self) -> usize {
        self.slow
    }

    /// Ratio `slow / fast` as a rough separation measure; larger values
    /// mean the two averages react on more different timescales.
    ///
    /// Returns `0.0` for a degenerate zero fast period instead of
    /// dividing by zero.
    pub fn separation_ratio(&self) -> f64 {
        if self.fast == 0 {
            0.0
        } else {
            self.slow as f64 / self.fast as f64
        }
    }
}

impl std::fmt::Display for MaPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.display_label())
    }
}

/// Why a candidate pair was rejected by [`validate_pair`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaPairError {
    /// A period was zero; moving averages need at least one bar.
    ZeroPeriod,
    /// `fast >= slow`, so no crossover ordering exists.
    FastNotBelowSlow,
    /// Structurally valid, but not one of the 15 Step 5 grid pairs.
    NotInGrid,
}

impl std::fmt::Display for MaPairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            Self::ZeroPeriod => "MA period must be at least 1 bar",
            Self::FastNotBelowSlow => "fast MA period must be below slow MA period",
            Self::NotInGrid => "MA pair is not in the Step 5 grid",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for MaPairError {}

/// Returns the full Step 5 MA grid: all 15 valid pairs, ordered by fast
/// period ascending, then slow period ascending.
///
/// The order is part of the contract: index `i` always denotes the same
/// pair, so walk-forward selection records can store a bare index.
pub fn ma_grid() -> Vec<MaPair> {
    let mut pairs = Vec::with_capacity(MA_GRID_COUNT);
    for &fast in &FAST_PERIODS {
        for &slow in &SLOW_PERIODS {
            let pair = MaPair::new(fast, slow);
            if pair.is_valid() {
                pairs.push(pair);
            }
        }
    }
    pairs
}

/// Returns the labels of all grid pairs, in grid order, e.g.
/// `["ma_5_21", "ma_5_30", ...]`. Useful as report column/row headers.
pub fn grid_labels() -> Vec<String> {
    ma_grid().iter().map(MaPair::label).collect()
}

/// Returns `true` when `pair` is one of the 15 grid pairs.
pub fn contains(pair: MaPair) -> bool {
    FAST_PERIODS.contains(&pair.fast) && SLOW_PERIODS.contains(&pair.slow) && pair.is_valid()
}

/// Validates `pair` against the structural rule and grid membership,
/// returning the pair unchanged on success.
///
/// Checks run cheapest-first: zero period, then ordering, then grid
/// membership, so the error names the most basic problem.
pub fn validate_pair(pair: MaPair) -> Result<MaPair, MaPairError> {
    if pair.fast == 0 || pair.slow == 0 {
        return Err(MaPairError::ZeroPeriod);
    }
    if pair.fast >= pair.slow {
        return Err(MaPairError::FastNotBelowSlow);
    }
    if !contains(pair) {
        return Err(MaPairError::NotInGrid);
    }
    Ok(pair)
}

/// Returns the grid pair at `index` (0-based, grid order), or `None`
/// when `index >= MA_GRID_COUNT`.
pub fn pair_at(index: usize) -> Option<MaPair> {
    ma_grid().get(index).copied()
}

/// Returns the grid index of `pair`, or `None` when it is not in the
/// grid. Inverse of [`pair_at`] for grid members.
pub fn index_of(pair: MaPair) -> Option<usize> {
    ma_grid().iter().position(|&p| p == pair)
}

/// Returns every grid pair with the given fast period, slow ascending.
/// Empty when `fast` is not a grid fast period.
pub fn pairs_for_fast(fast: usize) -> Vec<MaPair> {
    ma_grid().into_iter().filter(|p| p.fast == fast).collect()
}

/// Returns every grid pair with the given slow period, fast ascending.
/// Empty when `slow` is not a grid slow period.
pub fn pairs_for_slow(slow: usize) -> Vec<MaPair> {
    ma_grid().into_iter().filter(|p| p.slow == slow).collect()
}

/// Parses a machine label such as `"ma_9_21"` back into a pair.
///
/// Parsing is syntactic only: `"ma_21_21"` parses successfully even
/// though it is not a valid grid pair — run [`validate_pair`] on the
/// result when grid membership matters. Returns `None` for any label
/// that is not exactly `ma_<fast>_<slow>` with decimal periods.
pub fn parse_label(label: &str) -> Option<MaPair> {
    let rest = label.strip_prefix("ma_")?;
    let (fast, slow) = rest.split_once('_')?;
    if fast.is_empty() || slow.is_empty() || slow.contains('_') {
        return None;
    }
    let fast: usize = fast.parse().ok()?;
    let slow: usize = slow.parse().ok()?;
    Some(MaPair::new(fast, slow))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn grid_has_exactly_fifteen_pairs() {
        assert_eq!(ma_grid().len(), 15);
        assert_eq!(ma_grid().len(), MA_GRID_COUNT);
    }

    #[test]
    fn grid_pairs_are_all_valid_and_in_grid() {
        for pair in ma_grid() {
            assert!(pair.is_valid(), "{pair} must satisfy fast < slow");
            assert!(contains(pair), "{pair} must be a grid member");
            assert_eq!(validate_pair(pair), Ok(pair));
        }
    }

    #[test]
    fn only_equal_pair_is_excluded() {
        // 4 x 4 = 16 raw combinations; exactly 21/21 is dropped.
        let grid = ma_grid();
        assert!(!grid.contains(&MaPair::new(21, 21)));
        for &fast in &FAST_PERIODS {
            for &slow in &SLOW_PERIODS {
                let pair = MaPair::new(fast, slow);
                assert_eq!(grid.contains(&pair), fast < slow, "{pair}");
            }
        }
    }

    #[test]
    fn grid_order_is_fast_then_slow_ascending() {
        let grid = ma_grid();
        let mut sorted = grid.clone();
        sorted.sort();
        assert_eq!(grid, sorted);
        assert_eq!(grid.first(), Some(&MaPair::new(5, 21)));
        assert_eq!(grid.last(), Some(&MaPair::new(21, 100)));
    }

    #[test]
    fn labels_are_unique_and_well_formed() {
        let labels = grid_labels();
        assert_eq!(labels.len(), MA_GRID_COUNT);
        let unique: HashSet<&String> = labels.iter().collect();
        assert_eq!(unique.len(), labels.len());
        assert_eq!(MaPair::new(9, 21).label(), "ma_9_21");
        assert_eq!(MaPair::new(9, 21).display_label(), "MA 9/21");
        assert_eq!(format!("{}", MaPair::new(5, 100)), "MA 5/100");
    }

    #[test]
    fn labels_round_trip_through_parse() {
        for pair in ma_grid() {
            assert_eq!(parse_label(&pair.label()), Some(pair));
        }
        assert_eq!(parse_label("ma_21_21"), Some(MaPair::new(21, 21)));
        assert_eq!(parse_label("MA 9/21"), None);
        assert_eq!(parse_label("ma_9"), None);
        assert_eq!(parse_label("ma_9_21_3"), None);
        assert_eq!(parse_label("ma__21"), None);
        assert_eq!(parse_label("ma_fast_slow"), None);
    }

    #[test]
    fn index_and_pair_at_are_inverses() {
        for (i, pair) in ma_grid().into_iter().enumerate() {
            assert_eq!(pair_at(i), Some(pair));
            assert_eq!(index_of(pair), Some(i));
        }
        assert_eq!(pair_at(MA_GRID_COUNT), None);
        assert_eq!(index_of(MaPair::new(21, 21)), None);
        assert_eq!(index_of(MaPair::new(8, 30)), None);
    }

    #[test]
    fn baseline_pair_is_in_grid() {
        assert_eq!(BASELINE_PAIR, MaPair::new(9, 21));
        assert!(contains(BASELINE_PAIR));
        assert_eq!(BASELINE_PAIR.warmup_bars(), 21);
    }

    #[test]
    fn pairs_for_fast_and_slow_partition_the_grid() {
        // fast=21 loses the 21/21 combination, so it has 3 pairs; the
        // other fast periods pair with all 4 slow periods.
        assert_eq!(pairs_for_fast(5).len(), 4);
        assert_eq!(pairs_for_fast(21).len(), 3);
        assert!(pairs_for_fast(8).is_empty());
        // slow=21 admits fast 5/9/12 only; wider slow periods admit all 4.
        assert_eq!(pairs_for_slow(21).len(), 3);
        assert_eq!(pairs_for_slow(100).len(), 4);
        assert!(pairs_for_slow(42).is_empty());
        let by_fast: usize = FAST_PERIODS.iter().map(|&f| pairs_for_fast(f).len()).sum();
        let by_slow: usize = SLOW_PERIODS.iter().map(|&s| pairs_for_slow(s).len()).sum();
        assert_eq!(by_fast, MA_GRID_COUNT);
        assert_eq!(by_slow, MA_GRID_COUNT);
    }

    #[test]
    fn validate_pair_reports_the_right_error() {
        assert_eq!(
            validate_pair(MaPair::new(0, 21)),
            Err(MaPairError::ZeroPeriod)
        );
        assert_eq!(
            validate_pair(MaPair::new(21, 21)),
            Err(MaPairError::FastNotBelowSlow)
        );
        assert_eq!(
            validate_pair(MaPair::new(50, 21)),
            Err(MaPairError::FastNotBelowSlow)
        );
        assert_eq!(
            validate_pair(MaPair::new(8, 30)),
            Err(MaPairError::NotInGrid)
        );
        assert!(!MaPair::new(0, 0).is_valid());
    }

    #[test]
    fn separation_ratio_and_warmup() {
        let pair = MaPair::new(5, 100);
        assert!((pair.separation_ratio() - 20.0).abs() < 1e-9);
        assert_eq!(pair.warmup_bars(), 100);
        assert!((MaPair::new(0, 21).separation_ratio() - 0.0).abs() < 1e-9);
        // Every grid pair separates by more than 1x by construction.
        for p in ma_grid() {
            assert!(p.separation_ratio() > 1.0, "{p}");
        }
    }
}
