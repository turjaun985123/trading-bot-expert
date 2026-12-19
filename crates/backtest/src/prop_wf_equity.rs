//! Property checks for compounding walk-forward fold returns into equity.
//!
//! Central property, purely arithmetic: when every out-of-sample fold return
//! is positive, compounded equity must strictly increase at every step.
//! Non-negative folds give a non-decreasing curve; a zero fold is flat. This
//! says nothing about whether real folds will be positive — it guards against
//! compounding bugs (sign flips, additive aggregation, dropped folds), and is
//! not evidence that any strategy makes money.

use std::fmt;

/// Why an equity compounding request was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquityError {
    /// Starting equity was not finite and strictly positive.
    InvalidStart,
    /// A fold return was not finite, or below `-1.0` (worse than a total
    /// loss, impossible for long-only, unlevered folds).
    InvalidReturn {
        /// Index of the offending fold return.
        index: usize,
    },
    /// Compounding overflowed to a non-finite equity value.
    NonFiniteEquity {
        /// Index of the fold whose compounding overflowed.
        index: usize,
    },
}

impl fmt::Display for EquityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidStart => write!(f, "starting equity must be finite and positive"),
            Self::InvalidReturn { index } => {
                write!(f, "fold return at index {index} must be finite and >= -1")
            }
            Self::NonFiniteEquity { index } => write!(f, "equity overflowed at fold {index}"),
        }
    }
}

impl std::error::Error for EquityError {}

/// Validates one fold return: finite and no worse than a total loss.
fn validate_return(index: usize, fold_return: f64) -> Result<(), EquityError> {
    if fold_return.is_finite() && fold_return >= -1.0 {
        Ok(())
    } else {
        Err(EquityError::InvalidReturn { index })
    }
}

/// Compounds per-fold fractional returns into an equity curve starting with
/// `start_equity`, then one value per fold (length `fold_returns.len() + 1`).
/// Each step multiplies by `1.0 + fold_return`; returns are never added. A
/// return of exactly `-1.0` is ruin: equity becomes `0.0` and stays there.
///
/// # Errors
///
/// [`EquityError::InvalidStart`] for a non-finite/non-positive start,
/// [`EquityError::InvalidReturn`] for a non-finite return or one below
/// `-1.0`, and [`EquityError::NonFiniteEquity`] on overflow.
pub fn compound_equity(start_equity: f64, fold_returns: &[f64]) -> Result<Vec<f64>, EquityError> {
    if !start_equity.is_finite() || start_equity <= 0.0 {
        return Err(EquityError::InvalidStart);
    }
    let mut curve = Vec::with_capacity(fold_returns.len() + 1);
    curve.push(start_equity);
    let mut equity = start_equity;
    for (index, &fold_return) in fold_returns.iter().enumerate() {
        validate_return(index, fold_return)?;
        equity *= 1.0 + fold_return;
        if !equity.is_finite() {
            return Err(EquityError::NonFiniteEquity { index });
        }
        curve.push(equity);
    }
    Ok(curve)
}

/// Returns the final equity after compounding every fold return: the last
/// element of [`compound_equity`], with the same errors.
pub fn final_equity(start_equity: f64, fold_returns: &[f64]) -> Result<f64, EquityError> {
    let curve = compound_equity(start_equity, fold_returns)?;
    // The curve always holds at least the starting equity.
    Ok(*curve.last().expect("curve holds the starting equity"))
}

/// Returns the compounded total fractional return over all folds:
/// `product(1.0 + r) - 1.0`, not the sum. Empty folds give `0.0`. Errors
/// match [`compound_equity`] with a unit start.
pub fn total_return(fold_returns: &[f64]) -> Result<f64, EquityError> {
    Ok(final_equity(1.0, fold_returns)? - 1.0)
}

/// Returns `true` when every step of `curve` strictly increases. Fewer than
/// two points is vacuously `true`; any non-finite value gives `false`.
#[must_use]
pub fn is_strictly_increasing(curve: &[f64]) -> bool {
    curve
        .windows(2)
        .all(|pair| pair[0].is_finite() && pair[1].is_finite() && pair[1] > pair[0])
}

/// Returns `true` when no step of `curve` decreases. Fewer than two points
/// is vacuously `true`; any non-finite value gives `false`.
#[must_use]
pub fn is_non_decreasing(curve: &[f64]) -> bool {
    curve
        .windows(2)
        .all(|pair| pair[0].is_finite() && pair[1].is_finite() && pair[1] >= pair[0])
}

/// Returns `true` when every fold return is finite and strictly positive,
/// which is exactly the precondition for a strictly increasing curve.
#[must_use]
pub fn all_folds_positive(fold_returns: &[f64]) -> bool {
    fold_returns.iter().all(|&r| r.is_finite() && r > 0.0)
}

#[cfg(test)]
mod tests {
    use super::{
        all_folds_positive, compound_equity, final_equity, is_non_decreasing,
        is_strictly_increasing, total_return, EquityError,
    };

    const EPS: f64 = 1e-9;

    /// Deterministic generator so property runs are reproducible in CI.
    struct Lcg(u64);

    impl Lcg {
        fn next_unit(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            // Top 32 bits, scaled into [0, 1).
            f64::from((self.0 >> 32) as u32) / 4_294_967_296.0
        }

        fn positive_returns(&mut self, folds: usize) -> Vec<f64> {
            // Each return in (0, 0.25]: strictly positive, bounded.
            (0..folds)
                .map(|_| 0.000_1 + 0.249_9 * self.next_unit())
                .collect()
        }
    }

    fn assert_close(actual: f64, expected: f64) {
        let scale = expected.abs().max(1.0);
        assert!(
            (actual - expected).abs() <= EPS * scale,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn positive_folds_compound_strictly_increasing() {
        let mut rng = Lcg(0x5eed_0001);
        for folds in [1_usize, 2, 8, 37, 128] {
            for _ in 0..200 {
                let returns = rng.positive_returns(folds);
                assert!(all_folds_positive(&returns));
                let start = 0.5 + 10_000.0 * rng.next_unit();
                let curve = compound_equity(start, &returns).expect("valid inputs");
                assert_eq!(curve.len(), folds + 1);
                assert_close(curve[0], start);
                assert!(is_strictly_increasing(&curve), "must increase: {curve:?}");
                assert!(is_non_decreasing(&curve));
            }
        }
    }

    #[test]
    fn nonnegative_folds_are_non_decreasing_and_zero_is_flat() {
        let returns = [0.10, 0.0, 0.05, 0.0, 0.0, 0.20];
        let curve = compound_equity(1_000.0, &returns).expect("valid inputs");
        assert!(is_non_decreasing(&curve));
        assert!(!is_strictly_increasing(&curve));
        // Zero folds leave equity untouched.
        assert_close(curve[2], curve[1]);
        assert_close(curve[4], curve[3]);
        assert_close(curve[5], curve[4]);
        assert_close(curve[6], 1_000.0 * 1.10 * 1.05 * 1.20);
    }

    #[test]
    fn each_step_multiplies_by_one_plus_return() {
        let mut rng = Lcg(0x5eed_0002);
        let returns = rng.positive_returns(64);
        let curve = compound_equity(250.0, &returns).expect("valid inputs");
        for (pair, &fold_return) in curve.windows(2).zip(returns.iter()) {
            assert_close(pair[1], pair[0] * (1.0 + fold_return));
            assert_close(pair[1] / pair[0] - 1.0, fold_return);
        }
    }

    #[test]
    fn final_equity_matches_independent_product() {
        let mut rng = Lcg(0x5eed_0003);
        for _ in 0..200 {
            let returns = rng.positive_returns(24);
            // Independent check: multiply in reverse order.
            let product: f64 = returns.iter().rev().map(|&r| 1.0 + r).product();
            assert_close(
                final_equity(777.0, &returns).expect("valid"),
                777.0 * product,
            );
            assert_close(total_return(&returns).expect("valid inputs"), product - 1.0);
            // Compounding beats the naive sum when every fold gains.
            let summed: f64 = returns.iter().sum();
            assert!(total_return(&returns).expect("valid inputs") > summed);
        }
    }

    #[test]
    fn bumping_any_fold_up_raises_equity_from_there_on() {
        let mut rng = Lcg(0x5eed_0004);
        let returns = rng.positive_returns(12);
        let base = compound_equity(100.0, &returns).expect("valid inputs");
        for bump_at in 0..returns.len() {
            let mut bumped = returns.clone();
            bumped[bump_at] += 0.01;
            let curve = compound_equity(100.0, &bumped).expect("valid inputs");
            for (step, (&before, &after)) in base.iter().zip(curve.iter()).enumerate() {
                if step <= bump_at {
                    assert_close(after, before);
                } else {
                    assert!(after > before, "step {step} should rise after bump");
                }
            }
            assert!(is_strictly_increasing(&curve));
        }
    }

    #[test]
    fn appending_a_positive_fold_raises_final_equity() {
        let mut rng = Lcg(0x5eed_0005);
        let mut returns = Vec::new();
        let mut previous_final = final_equity(100.0, &returns).expect("empty is valid");
        assert_close(previous_final, 100.0);
        for _ in 0..50 {
            returns.extend(rng.positive_returns(1));
            let current = final_equity(100.0, &returns).expect("valid inputs");
            assert!(current > previous_final);
            previous_final = current;
        }
        // Appending a zero fold changes nothing.
        returns.push(0.0);
        assert_close(
            final_equity(100.0, &returns).expect("valid"),
            previous_final,
        );
    }

    #[test]
    fn scaling_start_scales_curve_and_preserves_monotonicity() {
        let mut rng = Lcg(0x5eed_0006);
        let returns = rng.positive_returns(16);
        let unit = compound_equity(1.0, &returns).expect("valid inputs");
        let scaled = compound_equity(42_000.0, &returns).expect("valid inputs");
        assert!(is_strictly_increasing(&unit));
        assert!(is_strictly_increasing(&scaled));
        for (&small, &large) in unit.iter().zip(scaled.iter()) {
            assert_close(large, small * 42_000.0);
        }
        // Total return is independent of the starting equity.
        assert_close(
            total_return(&returns).expect("valid inputs"),
            scaled.last().expect("non-empty") / 42_000.0 - 1.0,
        );
    }

    #[test]
    fn negative_folds_decrease_and_mixed_folds_can_dip() {
        let mut rng = Lcg(0x5eed_0007);
        let losses: Vec<f64> = (0..20)
            .map(|_| -(0.000_1 + 0.499_9 * rng.next_unit()))
            .collect();
        let curve = compound_equity(100.0, &losses).expect("valid inputs");
        assert!(!is_non_decreasing(&curve));
        assert!(curve.windows(2).all(|pair| pair[1] < pair[0]));
        assert!(total_return(&losses).expect("valid inputs") < 0.0);

        // One losing fold breaks strict increase even among gains.
        let mixed = [0.10, 0.10, -0.05, 0.10];
        let curve = compound_equity(100.0, &mixed).expect("valid inputs");
        assert!(!is_strictly_increasing(&curve));
        assert_close(curve[3], 100.0 * 1.10 * 1.10 * 0.95);
    }

    #[test]
    fn ruin_is_absorbing() {
        let returns = [0.50, -1.0, 0.50, 1.0];
        let curve = compound_equity(100.0, &returns).expect("valid inputs");
        assert_close(curve[1], 150.0);
        assert_close(curve[2], 0.0);
        assert_close(curve[3], 0.0);
        assert_close(curve[4], 0.0);
        assert_close(total_return(&returns).expect("valid inputs"), -1.0);
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        for start in [0.0, -100.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                compound_equity(start, &[0.1]),
                Err(EquityError::InvalidStart)
            );
        }
        assert_eq!(
            compound_equity(100.0, &[0.1, -1.01]),
            Err(EquityError::InvalidReturn { index: 1 })
        );
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                compound_equity(100.0, &[bad]),
                Err(EquityError::InvalidReturn { index: 0 })
            );
        }
        assert!(!all_folds_positive(&[0.1, 0.0]));
        assert!(!all_folds_positive(&[0.1, f64::NAN]));
        assert!(!is_strictly_increasing(&[1.0, f64::NAN]));
        assert!(!is_non_decreasing(&[1.0, f64::INFINITY]));
    }

    #[test]
    fn empty_fold_list_is_identity() {
        let curve = compound_equity(123.0, &[]).expect("empty is valid");
        assert_eq!(curve.len(), 1);
        assert_close(curve[0], 123.0);
        assert_close(final_equity(123.0, &[]).expect("empty is valid"), 123.0);
        assert_close(total_return(&[]).expect("empty is valid"), 0.0);
        assert!(is_strictly_increasing(&curve));
        assert!(all_folds_positive(&[]));
    }
}
