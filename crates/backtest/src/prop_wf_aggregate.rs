//! Property checks for walk-forward fold aggregation.
//!
//! Step 4 runs eight 7-day out-of-sample (OOS) folds (train 30 days,
//! step 7 days) and summarises their net-of-cost returns. Whatever the
//! measured folds are, the aggregate statistics must obey basic order
//! invariants: the median and the mean lie between the worst (minimum)
//! and best (maximum) fold, and the minimum never exceeds the maximum.
//! A median outside `[min, max]` would prove a sorting or indexing bug
//! and would invalidate every downstream summary built on it.
//!
//! Standalone, std-only re-derivation plus deterministic property
//! sweeps; no trading, selection, or I/O, and no profit or accuracy
//! claim. The measured Step 4 OOS result was negative (about -18%
//! compounded at 15 bps/side vs about -24% buy-and-hold); these
//! checks only guard the arithmetic used to report it honestly.

/// Smallest accepted return: long-only folds cannot lose over 100%.
pub const MIN_RETURN: f64 = -1.0;

/// Whether a return fraction is usable: finite and at least `-1.0`.
pub fn is_valid_return(return_fraction: f64) -> bool {
    return_fraction.is_finite() && return_fraction >= MIN_RETURN
}

/// Aggregate statistics over a set of OOS fold returns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AggregateStats {
    /// Number of folds aggregated.
    pub folds: usize,
    /// Worst (smallest) fold return.
    pub min_return: f64,
    /// Best (largest) fold return.
    pub max_return: f64,
    /// Median fold return; mean of the two middle values for even counts.
    pub median_return: f64,
    /// Arithmetic mean fold return.
    pub mean_return: f64,
}

impl AggregateStats {
    /// Whether `min <= median <= max` holds for this aggregate.
    pub fn median_within_min_max(&self) -> bool {
        self.min_return <= self.median_return && self.median_return <= self.max_return
    }

    /// Whether `min <= mean <= max` holds (small float tolerance).
    pub fn mean_within_min_max(&self) -> bool {
        let eps = 1e-12 * (1.0 + self.max_return.abs() + self.min_return.abs());
        self.mean_return >= self.min_return - eps && self.mean_return <= self.max_return + eps
    }

    /// Whether every order invariant holds for this aggregate.
    pub fn is_consistent(&self) -> bool {
        self.folds > 0
            && self.min_return <= self.max_return
            && self.median_within_min_max()
            && self.mean_within_min_max()
    }
}

/// Validates every return, returning `None` on empty input or any
/// invalid (non-finite or below `-1.0`) value.
fn validated(returns: &[f64]) -> Option<&[f64]> {
    if returns.is_empty() || !returns.iter().all(|&r| is_valid_return(r)) {
        None
    } else {
        Some(returns)
    }
}

/// Worst (smallest) fold return, or `None` for empty/invalid input.
pub fn min_return(returns: &[f64]) -> Option<f64> {
    validated(returns)?
        .iter()
        .copied()
        .reduce(|acc, r| if r < acc { r } else { acc })
}

/// Best (largest) fold return, or `None` for empty/invalid input.
pub fn max_return(returns: &[f64]) -> Option<f64> {
    validated(returns)?
        .iter()
        .copied()
        .reduce(|acc, r| if r > acc { r } else { acc })
}

/// Median fold return, or `None` for empty/invalid input.
///
/// Sorting happens on a copy, preserving chronological order. Even
/// counts average the middle pair as `a / 2 + b / 2` (no overflow).
pub fn median_return(returns: &[f64]) -> Option<f64> {
    let rs = validated(returns)?;
    let mut sorted: Vec<f64> = rs.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        Some(sorted[mid])
    } else {
        Some(sorted[mid - 1] / 2.0 + sorted[mid] / 2.0)
    }
}

/// Arithmetic mean fold return, or `None` for empty/invalid input.
pub fn mean_return(returns: &[f64]) -> Option<f64> {
    validated(returns).map(|rs| rs.iter().sum::<f64>() / rs.len() as f64)
}

/// Full aggregate over fold returns, or `None` for empty/invalid input.
pub fn aggregate(returns: &[f64]) -> Option<AggregateStats> {
    let rs = validated(returns)?;
    Some(AggregateStats {
        folds: rs.len(),
        min_return: min_return(rs)?,
        max_return: max_return(rs)?,
        median_return: median_return(rs)?,
        mean_return: mean_return(rs)?,
    })
}

/// Whether the median of `returns` lies within `[min, max]`.
///
/// Returns `false` for empty or invalid input, where no median exists;
/// callers must not read that as a violated invariant.
pub fn median_within_min_max(returns: &[f64]) -> bool {
    aggregate(returns).is_some_and(|stats| stats.median_within_min_max())
}

/// Deterministic xorshift64 generator for property sweeps in tests.
/// Not cryptographic; a zero seed is remapped (xorshift sticks at 0).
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

    /// A fold return in `[low, high]`, quantised to whole basis points
    /// so ties and exact boundary values occur regularly in sweeps.
    pub fn return_bps(&mut self, low_bps: i64, high_bps: i64) -> f64 {
        if high_bps <= low_bps {
            return low_bps as f64 / 10_000.0;
        }
        let span = (high_bps - low_bps + 1) as usize;
        (low_bps + self.next_below(span) as i64) as f64 / 10_000.0
    }

    /// A set of `1..=max_folds` fold returns within the bps bounds.
    pub fn fold_returns(&mut self, max_folds: usize, low_bps: i64, high_bps: i64) -> Vec<f64> {
        let folds = 1 + self.next_below(max_folds.max(1));
        (0..folds)
            .map(|_| self.return_bps(low_bps, high_bps))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-12, "{actual} != {expected}");
    }

    #[test]
    fn median_of_known_fold_sets() {
        // Odd count: the middle value itself.
        close(median_return(&[0.03, -0.01, 0.02]).expect("valid"), 0.02);
        // Even count: mean of the two middle values.
        close(
            median_return(&[0.10, -0.20, 0.05, 0.15]).expect("valid"),
            0.075,
        );
        // Eight folds, as in Step 4: sorted middle pair is -0.02, -0.01.
        let folds = [-0.04, 0.02, -0.06, -0.01, 0.03, -0.05, -0.02, -0.06];
        let stats = aggregate(&folds).expect("valid");
        close(stats.median_return, -0.015);
        close(stats.min_return, -0.06);
        close(stats.max_return, 0.03);
        assert!(stats.is_consistent());
        assert!(median_within_min_max(&folds));
    }

    #[test]
    fn single_and_constant_folds_collapse_to_one_value() {
        let single = aggregate(&[-0.25]).expect("valid");
        close(single.min_return, -0.25);
        close(single.median_return, -0.25);
        close(single.max_return, -0.25);
        assert!(single.is_consistent());
        let flat = aggregate(&[0.0, 0.0, 0.0, 0.0]).expect("valid");
        close(flat.median_return, 0.0);
        close(flat.mean_return, 0.0);
        assert!(flat.is_consistent());
        // Total-loss boundary is valid and is its own min/median/max.
        let wiped = aggregate(&[-1.0, -1.0]).expect("valid");
        close(wiped.median_return, -1.0);
        assert!(wiped.is_consistent());
    }

    #[test]
    fn empty_and_invalid_inputs_have_no_aggregate() {
        assert!(aggregate(&[]).is_none());
        assert!(median_return(&[]).is_none());
        assert!(min_return(&[0.1, f64::NAN]).is_none());
        assert!(max_return(&[f64::INFINITY]).is_none());
        assert!(mean_return(&[-1.01]).is_none());
        assert!(!median_within_min_max(&[]));
        assert!(!median_within_min_max(&[f64::NAN]));
    }

    #[test]
    fn inconsistent_hand_built_stats_are_detected() {
        let bad_median = AggregateStats {
            folds: 3,
            min_return: -0.05,
            max_return: 0.05,
            median_return: 0.20,
            mean_return: 0.0,
        };
        assert!(!bad_median.median_within_min_max());
        assert!(!bad_median.is_consistent());
        let inverted = AggregateStats {
            folds: 2,
            min_return: 0.10,
            max_return: -0.10,
            median_return: 0.0,
            mean_return: 0.0,
        };
        assert!(!inverted.is_consistent());
    }

    #[test]
    fn property_median_and_mean_within_min_max() {
        let mut rng = XorShift64::new(0x5EED_2026);
        for case in 0..5_000 {
            // -50%..+50% per fold, 1..=16 folds (Step 4 uses 8).
            let folds = rng.fold_returns(16, -5_000, 5_000);
            let stats = aggregate(&folds).expect("generated folds are valid");
            assert_eq!(stats.folds, folds.len(), "case {case}");
            assert!(
                stats.min_return <= stats.median_return && stats.median_return <= stats.max_return,
                "case {case}: {folds:?} -> {stats:?}"
            );
            assert!(stats.is_consistent(), "case {case}: {stats:?}");
            // Min and max are attained by actual folds, not invented.
            assert!(folds.iter().any(|&r| (r - stats.min_return).abs() < 1e-12));
            assert!(folds.iter().any(|&r| (r - stats.max_return).abs() < 1e-12));
        }
    }

    #[test]
    fn property_median_within_min_max_at_extremes() {
        let mut rng = XorShift64::new(42);
        for case in 0..2_000 {
            // Full long-only range: -100%..+200% per fold.
            let folds = rng.fold_returns(12, -10_000, 20_000);
            let stats = aggregate(&folds).expect("generated folds are valid");
            assert!(stats.median_within_min_max(), "case {case}: {stats:?}");
            assert!(stats.mean_within_min_max(), "case {case}: {stats:?}");
            assert!(stats.min_return >= MIN_RETURN, "case {case}: {stats:?}");
        }
        // All-negative folds (the measured Step 4 shape): median stays
        // negative and inside the range; no sign flip from aggregation.
        for case in 0..1_000 {
            let folds = rng.fold_returns(8, -3_000, -1);
            let stats = aggregate(&folds).expect("generated folds are valid");
            assert!(stats.max_return < 0.0, "case {case}: {stats:?}");
            assert!(stats.median_return < 0.0, "case {case}: {stats:?}");
            assert!(stats.is_consistent(), "case {case}: {stats:?}");
        }
    }

    #[test]
    fn property_median_is_order_independent_and_input_untouched() {
        let mut rng = XorShift64::new(7);
        for _ in 0..1_000 {
            let folds = rng.fold_returns(16, -5_000, 5_000);
            let original = folds.clone();
            let stats = aggregate(&folds).expect("valid");
            assert_eq!(folds, original, "aggregation must not reorder input");
            let mut reversed = folds.clone();
            reversed.reverse();
            let rev = aggregate(&reversed).expect("valid");
            close(rev.median_return, stats.median_return);
            close(rev.min_return, stats.min_return);
            close(rev.max_return, stats.max_return);
            assert!(rev.is_consistent());
        }
    }

    #[test]
    fn property_odd_median_is_an_actual_fold() {
        let mut rng = XorShift64::new(99);
        for _ in 0..1_000 {
            // Force odd counts: 1, 3, ..., 15 folds.
            let folds = rng.fold_returns(8, -5_000, 5_000);
            let mut odd = folds.clone();
            odd.extend_from_slice(&folds);
            odd.push(rng.return_bps(-5_000, 5_000));
            assert_eq!(odd.len() % 2, 1);
            let median = median_return(&odd).expect("valid");
            assert!(
                odd.iter().any(|&r| (r - median).abs() < 1e-12),
                "odd median {median} not in {odd:?}"
            );
            assert!(median_within_min_max(&odd));
        }
    }

    #[test]
    fn property_shifting_all_folds_shifts_median_equally() {
        let mut rng = XorShift64::new(1234);
        for _ in 0..1_000 {
            let folds = rng.fold_returns(16, -5_000, 5_000);
            let shift = rng.return_bps(-1_000, 1_000);
            let shifted: Vec<f64> = folds.iter().map(|r| r + shift).collect();
            let base = aggregate(&folds).expect("valid");
            let moved = aggregate(&shifted).expect("shifted folds stay valid");
            assert!((moved.median_return - (base.median_return + shift)).abs() < 1e-9);
            assert!((moved.min_return - (base.min_return + shift)).abs() < 1e-9);
            assert!((moved.max_return - (base.max_return + shift)).abs() < 1e-9);
            assert!(moved.is_consistent());
        }
    }
}
