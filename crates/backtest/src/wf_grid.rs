//! Moving-average parameter grid for walk-forward selection.
//!
//! Step 4 evaluates a long-only MA-crossover strategy by walk-forward:
//! on each train window (30 days) every parameter pair in this grid is
//! scored, the best pair *on train only* is selected, and that pair is
//! then measured on the following out-of-sample test window (7 days).
//! This module only enumerates the candidate pairs; it performs no
//! scoring, no selection, and no I/O, and it makes no claim about the
//! profitability or accuracy of any pair. Selection must never look at
//! test data — that discipline lives in the caller, but a fixed,
//! deterministic grid order (below) makes train-only selection
//! reproducible and tie-breaking well defined.
//!
//! The default grid is `fast ∈ {5, 9, 12, 21}` crossed with
//! `slow ∈ {21, 30, 50, 100}`, keeping only pairs with `fast < slow`.
//! That yields 15 pairs: the `fast == slow == 21` combination is
//! excluded because a crossover of an average with itself can never
//! signal. Periods are counts of bars (15-minute candles in Step 4),
//! not durations.

use std::fmt;

/// Fast moving-average periods in the default Step 4 grid, ascending.
pub const FAST_PERIODS: [usize; 4] = [5, 9, 12, 21];

/// Slow moving-average periods in the default Step 4 grid, ascending.
pub const SLOW_PERIODS: [usize; 4] = [21, 30, 50, 100];

/// Number of valid (`fast < slow`) pairs in the default grid.
///
/// `5`, `9`, and `12` each pair with all four slow periods, while `21`
/// pairs only with `30`, `50`, and `100`: `4 + 4 + 4 + 3 = 15`.
pub const DEFAULT_GRID_LEN: usize = 15;

/// One moving-average parameter pair: a fast and a slow period, in bars.
///
/// A valid pair has `0 < fast < slow`. Construct via [`MaParams::new`]
/// to enforce that invariant, or check a literal with
/// [`MaParams::is_valid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MaParams {
    /// Fast moving-average period, in bars.
    pub fast: usize,
    /// Slow moving-average period, in bars.
    pub slow: usize,
}

impl MaParams {
    /// Creates a pair, rejecting zero periods and `fast >= slow`.
    pub fn new(fast: usize, slow: usize) -> Result<Self, GridError> {
        let params = Self { fast, slow };
        if fast == 0 || slow == 0 {
            return Err(GridError::ZeroPeriod { fast, slow });
        }
        if fast >= slow {
            return Err(GridError::FastNotLessThanSlow { fast, slow });
        }
        Ok(params)
    }

    /// Whether this pair satisfies `0 < fast < slow`.
    pub fn is_valid(&self) -> bool {
        self.fast > 0 && self.fast < self.slow
    }

    /// Bars of history needed before both averages are defined.
    ///
    /// The slow average needs `slow` closed bars, so the first bar on
    /// which a crossover signal can be evaluated is index `slow - 1`
    /// (zero-based) and `warmup_bars() == slow`. Callers must not emit
    /// signals before that bar; doing so would be look-ahead.
    pub fn warmup_bars(&self) -> usize {
        self.slow
    }

    /// Ratio of slow to fast period, a rough measure of separation.
    ///
    /// Returns `0.0` for a zero fast period instead of dividing by zero.
    pub fn separation_ratio(&self) -> f64 {
        if self.fast == 0 {
            0.0
        } else {
            self.slow as f64 / self.fast as f64
        }
    }
}

impl fmt::Display for MaParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MA({}/{})", self.fast, self.slow)
    }
}

/// Why a parameter pair or grid axis was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridError {
    /// A period was zero; a moving average needs at least one bar.
    ZeroPeriod {
        /// Fast period that was supplied.
        fast: usize,
        /// Slow period that was supplied.
        slow: usize,
    },
    /// `fast >= slow`, so the pair cannot produce a crossover signal.
    FastNotLessThanSlow {
        /// Fast period that was supplied.
        fast: usize,
        /// Slow period that was supplied.
        slow: usize,
    },
    /// A grid axis was empty, so no pairs could be enumerated.
    EmptyAxis,
}

impl fmt::Display for GridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroPeriod { fast, slow } => {
                write!(
                    f,
                    "MA periods must be non-zero, got fast={fast} slow={slow}"
                )
            }
            Self::FastNotLessThanSlow { fast, slow } => {
                write!(
                    f,
                    "fast period must be < slow period, got fast={fast} slow={slow}"
                )
            }
            Self::EmptyAxis => write!(f, "grid axis must not be empty"),
        }
    }
}

impl std::error::Error for GridError {}

/// Enumerates every valid pair from two period axes, in deterministic
/// order: fast period outer loop, slow period inner loop, each axis in
/// the order supplied. Pairs with a zero period or `fast >= slow` are
/// skipped, and duplicate pairs (from repeated axis values) are emitted
/// only once, at their first occurrence. The result is therefore a
/// stable candidate list a caller can score on a train window and
/// tie-break by position.
pub fn enumerate_grid(fast_periods: &[usize], slow_periods: &[usize]) -> Vec<MaParams> {
    let mut grid = Vec::new();
    for &fast in fast_periods {
        for &slow in slow_periods {
            if let Ok(params) = MaParams::new(fast, slow) {
                if !grid.contains(&params) {
                    grid.push(params);
                }
            }
        }
    }
    grid
}

/// The default Step 4 grid: [`FAST_PERIODS`] × [`SLOW_PERIODS`] with
/// `fast < slow`, 15 pairs in fast-major ascending order.
pub fn default_grid() -> Vec<MaParams> {
    enumerate_grid(&FAST_PERIODS, &SLOW_PERIODS)
}

/// Counts the valid pairs [`enumerate_grid`] would produce for two axes,
/// without allocating. Duplicate axis values are counted once, matching
/// `enumerate_grid` exactly.
pub fn grid_len(fast_periods: &[usize], slow_periods: &[usize]) -> usize {
    enumerate_grid(fast_periods, slow_periods).len()
}

/// Validates that both axes are non-empty and every value is non-zero.
///
/// Unlike [`enumerate_grid`], which silently skips invalid pairs, this
/// is for callers that treat a malformed axis as a configuration error.
/// It does not require any `fast < slow` pair to exist; check
/// [`grid_len`] for that.
pub fn validate_axes(fast_periods: &[usize], slow_periods: &[usize]) -> Result<(), GridError> {
    if fast_periods.is_empty() || slow_periods.is_empty() {
        return Err(GridError::EmptyAxis);
    }
    for &fast in fast_periods {
        if fast == 0 {
            return Err(GridError::ZeroPeriod { fast, slow: 0 });
        }
    }
    for &slow in slow_periods {
        if slow == 0 {
            return Err(GridError::ZeroPeriod { fast: 0, slow });
        }
    }
    Ok(())
}

/// Position of `params` in `grid`, or `None` if it is not a candidate.
///
/// Useful for reporting which grid entry train-only selection picked,
/// independently of how the caller stores scores.
pub fn index_of(grid: &[MaParams], params: MaParams) -> Option<usize> {
    grid.iter().position(|candidate| *candidate == params)
}

/// Whether `params` is one of the candidates in `grid`.
pub fn contains(grid: &[MaParams], params: MaParams) -> bool {
    index_of(grid, params).is_some()
}

/// Largest warm-up (slow period) across `grid`, or `None` if empty.
///
/// A train window shorter than this cannot evaluate every candidate,
/// so walk-forward callers can check feasibility before scoring.
pub fn max_warmup_bars(grid: &[MaParams]) -> Option<usize> {
    grid.iter().map(MaParams::warmup_bars).max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(fast: usize, slow: usize) -> MaParams {
        MaParams::new(fast, slow).expect("test pair should be valid")
    }

    #[test]
    fn default_grid_has_fifteen_valid_pairs() {
        let grid = default_grid();
        assert_eq!(grid.len(), DEFAULT_GRID_LEN);
        assert_eq!(grid.len(), 15);
        assert!(grid.iter().all(MaParams::is_valid));
        assert!(grid.iter().all(|p| p.fast < p.slow));
    }

    #[test]
    fn default_grid_order_is_fast_major_ascending() {
        let grid = default_grid();
        assert_eq!(grid[0], pair(5, 21));
        assert_eq!(grid[3], pair(5, 100));
        assert_eq!(grid[4], pair(9, 21));
        assert_eq!(grid[11], pair(12, 100));
        // fast == 21 skips slow == 21, so its block starts at 30.
        assert_eq!(grid[12], pair(21, 30));
        assert_eq!(grid[14], pair(21, 100));
        // Deterministic: enumerating again yields the identical list.
        assert_eq!(grid, default_grid());
    }

    #[test]
    fn equal_and_inverted_pairs_are_excluded() {
        let grid = default_grid();
        assert!(!contains(&grid, MaParams { fast: 21, slow: 21 }));
        assert!(!contains(&grid, MaParams { fast: 30, slow: 21 }));
        assert_eq!(
            MaParams::new(21, 21),
            Err(GridError::FastNotLessThanSlow { fast: 21, slow: 21 })
        );
        assert_eq!(
            MaParams::new(50, 21),
            Err(GridError::FastNotLessThanSlow { fast: 50, slow: 21 })
        );
    }

    #[test]
    fn zero_periods_are_rejected_and_skipped() {
        assert_eq!(
            MaParams::new(0, 21),
            Err(GridError::ZeroPeriod { fast: 0, slow: 21 })
        );
        assert_eq!(
            MaParams::new(5, 0),
            Err(GridError::ZeroPeriod { fast: 5, slow: 0 })
        );
        assert!(!MaParams { fast: 0, slow: 21 }.is_valid());
        let grid = enumerate_grid(&[0, 5], &[0, 21]);
        assert_eq!(grid, vec![pair(5, 21)]);
    }

    #[test]
    fn custom_grid_deduplicates_and_counts() {
        let grid = enumerate_grid(&[9, 9, 5], &[50, 21, 50]);
        assert_eq!(
            grid,
            vec![pair(9, 50), pair(9, 21), pair(5, 50), pair(5, 21)]
        );
        assert_eq!(grid_len(&[9, 9, 5], &[50, 21, 50]), grid.len());
        assert_eq!(grid_len(&FAST_PERIODS, &SLOW_PERIODS), DEFAULT_GRID_LEN);
        // No fast < slow combination exists here.
        assert_eq!(grid_len(&[50, 100], &[21, 30]), 0);
        assert!(enumerate_grid(&[], &[21]).is_empty());
        assert!(enumerate_grid(&[5], &[]).is_empty());
    }

    #[test]
    fn validate_axes_catches_empty_and_zero() {
        assert_eq!(validate_axes(&FAST_PERIODS, &SLOW_PERIODS), Ok(()));
        assert_eq!(validate_axes(&[], &[21]), Err(GridError::EmptyAxis));
        assert_eq!(validate_axes(&[5], &[]), Err(GridError::EmptyAxis));
        assert!(matches!(
            validate_axes(&[0, 5], &[21]),
            Err(GridError::ZeroPeriod { .. })
        ));
        assert!(matches!(
            validate_axes(&[5], &[21, 0]),
            Err(GridError::ZeroPeriod { .. })
        ));
    }

    #[test]
    fn index_contains_and_warmup_helpers() {
        let grid = default_grid();
        assert_eq!(index_of(&grid, pair(5, 21)), Some(0));
        assert_eq!(index_of(&grid, pair(21, 100)), Some(14));
        assert_eq!(index_of(&grid, pair(5, 30)), Some(1));
        assert_eq!(index_of(&grid, pair(7, 21)), None);
        assert!(contains(&grid, pair(12, 50)));
        assert!(!contains(&grid, pair(12, 60)));
        assert_eq!(max_warmup_bars(&grid), Some(100));
        assert_eq!(max_warmup_bars(&[]), None);
        assert_eq!(pair(9, 50).warmup_bars(), 50);
    }

    #[test]
    fn display_and_separation_ratio() {
        assert_eq!(pair(9, 21).to_string(), "MA(9/21)");
        let ratio = pair(5, 100).separation_ratio();
        assert!((ratio - 20.0).abs() < 1e-9);
        let ratio = pair(21, 30).separation_ratio();
        assert!((ratio - 30.0 / 21.0).abs() < 1e-9);
        assert!((MaParams { fast: 0, slow: 21 }.separation_ratio()).abs() < 1e-9);
    }
}
