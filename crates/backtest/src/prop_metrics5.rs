//! Property-style invariant checks for expectancy, profit factor, and
//! maximum drawdown (Step 5 strategy-depth metrics).
//!
//! This module is standalone and std-only. It defines the three metrics
//! from first principles over plain slices — per-trade net returns (or
//! PnL amounts) for expectancy / profit factor, and an equity curve for
//! drawdown — and its tests exercise algebraic invariants that must hold
//! for *any* input, using a small deterministic generator instead of an
//! external property-testing crate (the workspace has zero dependencies).
//!
//! Limits, stated plainly: these invariants say nothing about whether a
//! strategy is profitable. A strategy can satisfy every invariant here
//! and still lose money out of sample after fees and slippage. The pass
//! gate for Step 5 remains a positive out-of-sample compounded return
//! after costs, measured by the coordinator on recorded data; no profit
//! or accuracy claim is made or implied by this module.

/// Arithmetic mean of per-trade net results: the expectancy per trade.
///
/// Returns `None` for an empty slice. The sign of the expectancy always
/// matches the sign of the total net result.
pub fn expectancy(trades: &[f64]) -> Option<f64> {
    if trades.is_empty() {
        return None;
    }
    Some(trades.iter().sum::<f64>() / trades.len() as f64)
}

/// Sum of strictly positive trade results (gross profit, `>= 0.0`).
pub fn gross_profit(trades: &[f64]) -> f64 {
    trades.iter().filter(|t| **t > 0.0).sum()
}

/// Sum of magnitudes of strictly negative trade results (`>= 0.0`).
pub fn gross_loss(trades: &[f64]) -> f64 {
    trades.iter().filter(|t| **t < 0.0).map(|t| -t).sum()
}

/// Profit factor: gross profit divided by gross loss.
///
/// Returns `None` for an empty slice or when there are no wins and no
/// losses (all trades exactly zero). Returns `Some(f64::INFINITY)` when
/// there are wins but no losses, and `Some(0.0)` when there are losses
/// but no wins. When both sides are present, the factor is above 1.0
/// exactly when the net result is positive.
pub fn profit_factor(trades: &[f64]) -> Option<f64> {
    if trades.is_empty() {
        return None;
    }
    let wins = gross_profit(trades);
    let losses = gross_loss(trades);
    if losses <= 0.0 {
        if wins <= 0.0 {
            None
        } else {
            Some(f64::INFINITY)
        }
    } else {
        Some(wins / losses)
    }
}

/// Fraction of trades with a strictly positive result, in `[0.0, 1.0]`.
///
/// Returns `None` for an empty slice.
pub fn win_rate(trades: &[f64]) -> Option<f64> {
    if trades.is_empty() {
        return None;
    }
    let wins = trades.iter().filter(|t| **t > 0.0).count();
    Some(wins as f64 / trades.len() as f64)
}

/// Net result: gross profit minus gross loss, equal to the plain sum.
pub fn net_result(trades: &[f64]) -> f64 {
    trades.iter().sum()
}

/// Maximum peak-to-trough decline of an equity curve, as a fraction of
/// the running peak, in `[0.0, 1.0]` for non-negative equity values.
///
/// Returns 0.0 for an empty or single-point curve and for any
/// monotonically non-decreasing curve. Points at or below a zero peak
/// contribute no fractional decline (the peak must be positive for a
/// fraction to be meaningful); callers feeding equity that can cross
/// zero should use [`max_drawdown_abs`] instead.
pub fn max_drawdown_fraction(equity: &[f64]) -> f64 {
    let mut peak = f64::NEG_INFINITY;
    let mut worst = 0.0_f64;
    for &value in equity {
        if value > peak {
            peak = value;
        }
        if peak > 0.0 {
            let decline = ((peak - value) / peak).clamp(0.0, 1.0);
            if decline > worst {
                worst = decline;
            }
        }
    }
    worst
}

/// Maximum peak-to-trough decline of an equity curve in absolute units.
///
/// Always `>= 0.0`; 0.0 for empty, single-point, or non-decreasing
/// curves. Unlike the fractional form this stays meaningful when equity
/// crosses zero.
pub fn max_drawdown_abs(equity: &[f64]) -> f64 {
    let mut peak = f64::NEG_INFINITY;
    let mut worst = 0.0_f64;
    for &value in equity {
        if value > peak {
            peak = value;
        }
        let decline = peak - value;
        if decline > worst {
            worst = decline;
        }
    }
    worst
}

/// Equity curve obtained by cumulatively adding trade results to a
/// starting equity. The result has `trades.len() + 1` points and starts
/// with `start`.
pub fn equity_from_trades(start: f64, trades: &[f64]) -> Vec<f64> {
    let mut curve = Vec::with_capacity(trades.len() + 1);
    let mut equity = start;
    curve.push(equity);
    for &trade in trades {
        equity += trade;
        curve.push(equity);
    }
    curve
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic 64-bit LCG (Numerical Recipes constants) so the
    /// property tests are reproducible without external crates.
    struct Lcg(u64);

    impl Lcg {
        fn next_u64(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0
        }

        /// Uniform value in `[-1.0, 1.0)`.
        fn next_signed(&mut self) -> f64 {
            let unit = (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64;
            unit * 2.0 - 1.0
        }

        /// A pseudo-random trade list: length in `0..=64`, results in
        /// roughly `[-0.05, 0.05)` (per-trade return scale).
        fn trades(&mut self) -> Vec<f64> {
            let len = (self.next_u64() % 65) as usize;
            (0..len).map(|_| self.next_signed() * 0.05).collect()
        }

        /// A pseudo-random positive equity curve via multiplicative
        /// steps, so the fractional drawdown is well defined.
        fn equity_curve(&mut self) -> Vec<f64> {
            let len = (self.next_u64() % 65) as usize;
            let mut equity = 1.0_f64;
            let mut curve = Vec::with_capacity(len + 1);
            curve.push(equity);
            for _ in 0..len {
                equity *= 1.0 + self.next_signed() * 0.03;
                curve.push(equity);
            }
            curve
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9 * (1.0 + a.abs() + b.abs())
    }

    #[test]
    fn empty_and_degenerate_inputs() {
        assert!(expectancy(&[]).is_none());
        assert!(profit_factor(&[]).is_none());
        assert!(win_rate(&[]).is_none());
        assert!(close(net_result(&[]), 0.0));
        assert!(close(max_drawdown_fraction(&[]), 0.0));
        assert!(close(max_drawdown_abs(&[42.0]), 0.0));
        // All-zero trades: no wins, no losses, factor undefined.
        assert!(profit_factor(&[0.0, 0.0]).is_none());
        assert!(close(expectancy(&[0.0, 0.0]).unwrap(), 0.0));
        // Wins only: infinite factor. Losses only: zero factor.
        assert!(profit_factor(&[0.01, 0.02]).unwrap().is_infinite());
        assert!(close(profit_factor(&[-0.01, -0.02]).unwrap(), 0.0));
    }

    #[test]
    fn expectancy_sign_and_decomposition_invariants() {
        let mut rng = Lcg(0x5eed_0001);
        for _ in 0..500 {
            let trades = rng.trades();
            if trades.is_empty() {
                continue;
            }
            let exp = expectancy(&trades).unwrap();
            let net = net_result(&trades);
            // Expectancy is the mean: exp * n == net, same sign.
            assert!(close(exp * trades.len() as f64, net));
            assert_eq!(exp > 0.0, net > 0.0);
            assert_eq!(exp < 0.0, net < 0.0);
            // Decomposition: exp == win_rate*avg_win - loss_rate*avg_loss
            // (zero trades contribute to neither side).
            let wins: Vec<f64> = trades.iter().copied().filter(|t| *t > 0.0).collect();
            let losses: Vec<f64> = trades.iter().copied().filter(|t| *t < 0.0).collect();
            let avg_win = if wins.is_empty() {
                0.0
            } else {
                gross_profit(&trades) / wins.len() as f64
            };
            let avg_loss = if losses.is_empty() {
                0.0
            } else {
                gross_loss(&trades) / losses.len() as f64
            };
            let n = trades.len() as f64;
            let decomposed =
                (wins.len() as f64 / n) * avg_win - (losses.len() as f64 / n) * avg_loss;
            assert!(close(exp, decomposed));
            // Win rate stays a fraction.
            let rate = win_rate(&trades).unwrap();
            assert!((0.0..=1.0).contains(&rate));
        }
    }

    #[test]
    fn profit_factor_threshold_and_reciprocal_invariants() {
        let mut rng = Lcg(0x5eed_0002);
        for _ in 0..500 {
            let trades = rng.trades();
            let wins = gross_profit(&trades);
            let losses = gross_loss(&trades);
            if wins <= 0.0 || losses <= 0.0 {
                continue;
            }
            let pf = profit_factor(&trades).unwrap();
            assert!(pf > 0.0 && pf.is_finite());
            // pf > 1 iff net positive; pf == 1 iff net zero.
            assert_eq!(pf > 1.0, net_result(&trades) > 0.0);
            assert_eq!(pf < 1.0, net_result(&trades) < 0.0);
            // Negating every trade reciprocates the factor.
            let negated: Vec<f64> = trades.iter().map(|t| -t).collect();
            let pf_neg = profit_factor(&negated).unwrap();
            assert!(close(pf * pf_neg, 1.0));
            // Net identity: net == gross_loss * (pf - 1).
            assert!(close(net_result(&trades), losses * (pf - 1.0)));
        }
    }

    #[test]
    fn scaling_and_permutation_invariants() {
        let mut rng = Lcg(0x5eed_0003);
        for _ in 0..300 {
            let trades = rng.trades();
            if trades.is_empty() {
                continue;
            }
            // Positive scaling: expectancy scales linearly, profit
            // factor and win rate are unchanged.
            let scaled: Vec<f64> = trades.iter().map(|t| t * 7.5).collect();
            assert!(close(
                expectancy(&scaled).unwrap(),
                expectancy(&trades).unwrap() * 7.5
            ));
            assert!(close(
                win_rate(&scaled).unwrap(),
                win_rate(&trades).unwrap()
            ));
            if let (Some(a), Some(b)) = (profit_factor(&trades), profit_factor(&scaled)) {
                assert!(a.is_infinite() == b.is_infinite());
                if a.is_finite() {
                    assert!(close(a, b));
                }
            }
            // Reversal (a permutation): order-free metrics unchanged.
            let reversed: Vec<f64> = trades.iter().rev().copied().collect();
            assert!(close(
                expectancy(&reversed).unwrap(),
                expectancy(&trades).unwrap()
            ));
            assert!(close(net_result(&reversed), net_result(&trades)));
            assert!(close(gross_profit(&reversed), gross_profit(&trades)));
            assert!(close(gross_loss(&reversed), gross_loss(&trades)));
        }
    }

    #[test]
    fn drawdown_bounds_and_monotonic_invariants() {
        let mut rng = Lcg(0x5eed_0004);
        for _ in 0..500 {
            let curve = rng.equity_curve();
            let frac = max_drawdown_fraction(&curve);
            let abs = max_drawdown_abs(&curve);
            // Bounds: fraction in [0, 1], absolute non-negative, and the
            // absolute decline cannot exceed the curve's full range.
            assert!((0.0..=1.0).contains(&frac));
            assert!(abs >= 0.0);
            let hi = curve.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let lo = curve.iter().copied().fold(f64::INFINITY, f64::min);
            assert!(abs <= hi - lo + 1e-12);
            // Scaling equity by a positive constant scales the absolute
            // drawdown and leaves the fraction unchanged.
            let scaled: Vec<f64> = curve.iter().map(|v| v * 1000.0).collect();
            assert!(close(max_drawdown_fraction(&scaled), frac));
            assert!(close(max_drawdown_abs(&scaled), abs * 1000.0));
            // Appending a new all-time high never increases drawdown.
            let mut extended = curve.clone();
            extended.push(hi + 1.0);
            assert!(close(max_drawdown_fraction(&extended), frac));
            assert!(close(max_drawdown_abs(&extended), abs));
        }
        // Monotonically non-decreasing equity has zero drawdown.
        let rising = [1.0, 1.0, 1.2, 1.2, 1.5, 2.0];
        assert!(close(max_drawdown_fraction(&rising), 0.0));
        assert!(close(max_drawdown_abs(&rising), 0.0));
        // A pure decline draws down from first point to last.
        let falling = [2.0, 1.5, 1.0, 0.5];
        assert!(close(max_drawdown_fraction(&falling), 0.75));
        assert!(close(max_drawdown_abs(&falling), 1.5));
    }

    #[test]
    fn drawdown_matches_brute_force_definition() {
        let mut rng = Lcg(0x5eed_0005);
        for _ in 0..300 {
            let curve = rng.equity_curve();
            // Brute force over all peak-before-trough pairs.
            let mut brute_abs = 0.0_f64;
            let mut brute_frac = 0.0_f64;
            for (i, &peak) in curve.iter().enumerate() {
                for &trough in &curve[i + 1..] {
                    if peak - trough > brute_abs {
                        brute_abs = peak - trough;
                    }
                    if peak > 0.0 && (peak - trough) / peak > brute_frac {
                        brute_frac = (peak - trough) / peak;
                    }
                }
            }
            assert!(close(max_drawdown_abs(&curve), brute_abs));
            assert!(close(max_drawdown_fraction(&curve), brute_frac));
        }
    }

    #[test]
    fn equity_from_trades_consistency() {
        let mut rng = Lcg(0x5eed_0006);
        for _ in 0..300 {
            let trades = rng.trades();
            let curve = equity_from_trades(1.0, &trades);
            assert_eq!(curve.len(), trades.len() + 1);
            assert!(close(curve[0], 1.0));
            // Final equity is start plus net result; per-step changes
            // reproduce the trades exactly (up to float rounding).
            assert!(close(*curve.last().unwrap(), 1.0 + net_result(&trades)));
            for (step, &trade) in curve.windows(2).zip(trades.iter()) {
                assert!(close(step[1] - step[0], trade));
            }
            // Drawdown of the derived curve is a valid fraction when
            // equity stays positive; it is never negative regardless.
            assert!(max_drawdown_abs(&curve) >= 0.0);
            let frac = max_drawdown_fraction(&curve);
            assert!((0.0..=1.0).contains(&frac));
        }
    }

    #[test]
    fn known_values() {
        // Hand-computed: wins 0.03+0.01, losses 0.02+0.01.
        let trades = [0.03, -0.02, 0.01, -0.01];
        assert!(close(expectancy(&trades).unwrap(), 0.0025));
        assert!(close(profit_factor(&trades).unwrap(), 0.04 / 0.03));
        assert!(close(win_rate(&trades).unwrap(), 0.5));
        // Peak 1.10 -> trough 0.88 is a 20% drawdown, the worst here.
        let equity = [1.0, 1.10, 0.99, 1.05, 0.88, 1.20];
        assert!(close(max_drawdown_fraction(&equity), 0.20));
        assert!(close(max_drawdown_abs(&equity), 0.22));
    }
}
