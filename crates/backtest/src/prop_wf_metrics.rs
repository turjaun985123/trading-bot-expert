//! Property-style bounds for walk-forward (WF) summary metrics.
//!
//! Step 4 context: recorded BTCUSDT 15m data, train 30d / test 7d /
//! step 7d folds, parameters selected on train only, OOS metrics after
//! fees/slippage, long-only, no look-ahead. This module does not run a
//! backtest; it provides standalone metric definitions plus property
//! tests asserting bounds any finite input must satisfy, so a fold
//! aggregation bug (win rate 1.4, negative drawdown) is caught early.
//!
//! Conventions:
//! - A trade return is a fraction (`0.02` = +2%), net of costs.
//! - A win is a strictly positive return; zero is neither win nor loss.
//! - Profit factor is gross profit / gross loss. With no losses and at
//!   least one win it is `f64::INFINITY`; with no wins and no losses
//!   (empty or all-zero input) it is `0.0` by definition here.
//! - Max drawdown is a non-negative fraction of the running peak.
//!
//! Nothing here claims profitability or predictive accuracy; bounds
//! hold for losing strategies exactly as for winning ones.

/// Fraction of trades with a strictly positive return, in `[0, 1]`.
///
/// Returns `0.0` for empty input. Non-finite returns are not counted
/// as wins (callers should reject them upstream; here they only ever
/// lower the rate, never push it outside its bounds).
pub fn win_rate(trade_returns: &[f64]) -> f64 {
    if trade_returns.is_empty() {
        return 0.0;
    }
    let wins = trade_returns
        .iter()
        .filter(|r| r.is_finite() && **r > 0.0)
        .count();
    wins as f64 / trade_returns.len() as f64
}

/// Sum of positive trade returns; always `>= 0.0` for finite input.
pub fn gross_profit(trade_returns: &[f64]) -> f64 {
    trade_returns
        .iter()
        .filter(|r| r.is_finite() && **r > 0.0)
        .sum()
}

/// Sum of loss magnitudes (positive number); always `>= 0.0`.
pub fn gross_loss(trade_returns: &[f64]) -> f64 {
    trade_returns
        .iter()
        .filter(|r| r.is_finite() && **r < 0.0)
        .map(|r| -r)
        .sum()
}

/// Gross profit divided by gross loss; always `>= 0.0`.
///
/// `f64::INFINITY` when there are wins but no losses, `0.0` when there
/// are no wins (including empty / all-zero input). For inputs with
/// both wins and losses, profit factor is `> 1` exactly when the net
/// return sum is positive, and `< 1` exactly when it is negative.
pub fn profit_factor(trade_returns: &[f64]) -> f64 {
    let profit = gross_profit(trade_returns);
    let loss = gross_loss(trade_returns);
    if loss <= 0.0 {
        if profit > 0.0 {
            f64::INFINITY
        } else {
            0.0
        }
    } else {
        profit / loss
    }
}

/// Mean trade return (expectancy per trade); `0.0` for empty input.
pub fn expectancy(trade_returns: &[f64]) -> f64 {
    if trade_returns.is_empty() {
        return 0.0;
    }
    let net: f64 = trade_returns.iter().filter(|r| r.is_finite()).sum();
    net / trade_returns.len() as f64
}

/// Largest peak-to-trough decline of an equity curve, as a fraction
/// of the running peak. In `[0, 1]` for non-negative equity, `0.0`
/// for empty, single-point, or monotonically non-decreasing curves.
///
/// Non-finite and non-positive points are skipped for peak purposes;
/// a trough at or below zero against a positive peak yields `1.0`
/// (total loss of peak equity), never more.
pub fn max_drawdown(equity: &[f64]) -> f64 {
    let mut peak = 0.0_f64;
    let mut worst = 0.0_f64;
    for &value in equity {
        if !value.is_finite() {
            continue;
        }
        if value > peak {
            peak = value;
        } else if peak > 0.0 {
            let drawdown = ((peak - value) / peak).clamp(0.0, 1.0);
            if drawdown > worst {
                worst = drawdown;
            }
        }
    }
    worst
}

/// Equity curve obtained by compounding per-period returns from a
/// starting equity of `1.0`. Each return is floored at `-1.0` so a
/// single period can wipe out equity but not make it negative, which
/// keeps the resulting drawdown inside `[0, 1]`.
pub fn equity_from_returns(returns: &[f64]) -> Vec<f64> {
    let mut equity = Vec::with_capacity(returns.len() + 1);
    let mut current = 1.0_f64;
    equity.push(current);
    for &r in returns {
        let step = if r.is_finite() { r.max(-1.0) } else { 0.0 };
        current *= 1.0 + step;
        equity.push(current);
    }
    equity
}

/// Compounded total return of per-period returns; `>= -1.0` whenever
/// every return is `>= -1.0`, and `0.0` for empty input.
pub fn compounded_return(returns: &[f64]) -> f64 {
    let equity = equity_from_returns(returns);
    match equity.last() {
        Some(&last) => last - 1.0,
        None => 0.0,
    }
}

/// Deterministic xorshift64* generator for property tests.
///
/// Fixed seeds make every property run reproducible in CI; this is a
/// test-data generator only, not a source of randomness for trading.
#[derive(Debug, Clone)]
pub struct PropRng {
    /// Current generator state; must be non-zero.
    state: u64,
}

impl PropRng {
    /// Creates a generator from `seed` (zero is remapped to a fixed
    /// non-zero constant, since xorshift is stuck at zero).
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
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Next value uniformly in `[0, 1)`.
    pub fn next_unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// Generates `n` trade returns in `[-0.08, 0.08)`, a plausible
    /// per-trade range for 15m bars after costs, centred near zero
    /// with a slight negative drift so losing folds are exercised.
    pub fn trade_returns(&mut self, n: usize) -> Vec<f64> {
        (0..n).map(|_| self.next_unit() * 0.16 - 0.082).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= EPS,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn win_rate_stays_in_unit_interval_for_many_seeds() {
        for seed in 1..=200_u64 {
            let mut rng = PropRng::new(seed);
            for n in [0_usize, 1, 2, 7, 50, 500] {
                let trades = rng.trade_returns(n);
                let rate = win_rate(&trades);
                assert!((0.0..=1.0).contains(&rate), "seed {seed} n {n}: {rate}");
                if n == 0 {
                    assert_close(rate, 0.0);
                }
            }
        }
        assert_close(win_rate(&[0.01, -0.01, 0.0, 0.02]), 0.5);
        assert_close(win_rate(&[-0.01, -0.02]), 0.0);
        assert_close(win_rate(&[0.01, 0.02]), 1.0);
    }

    #[test]
    fn profit_factor_non_negative_and_sign_matches_net() {
        for seed in 1..=200_u64 {
            let mut rng = PropRng::new(seed.wrapping_mul(31));
            let trades = rng.trade_returns(120);
            let pf = profit_factor(&trades);
            assert!(pf >= 0.0 && !pf.is_nan(), "seed {seed}: pf {pf}");
            let net: f64 = trades.iter().sum();
            if gross_profit(&trades) > 0.0 && gross_loss(&trades) > 0.0 {
                if net > EPS {
                    assert!(pf > 1.0, "seed {seed}: pf {pf} net {net}");
                } else if net < -EPS {
                    assert!(pf < 1.0, "seed {seed}: pf {pf} net {net}");
                }
                // Identity: pf * gross_loss == gross_profit.
                assert_close(pf * gross_loss(&trades), gross_profit(&trades));
            }
            // Expectancy sign must agree with net sign.
            if net.abs() > EPS {
                assert_eq!(expectancy(&trades) > 0.0, net > 0.0, "seed {seed}");
            }
        }
    }

    #[test]
    fn profit_factor_edge_cases_are_defined() {
        assert_close(profit_factor(&[]), 0.0);
        assert_close(profit_factor(&[0.0, 0.0]), 0.0);
        assert_close(profit_factor(&[-0.03, -0.01]), 0.0);
        assert!(profit_factor(&[0.01, 0.02]).is_infinite());
        assert_close(profit_factor(&[0.04, -0.02]), 2.0);
        assert_close(profit_factor(&[0.01, -0.04]), 0.25);
    }

    #[test]
    fn max_drawdown_bounded_and_zero_when_monotonic() {
        for seed in 1..=200_u64 {
            let mut rng = PropRng::new(seed.wrapping_mul(7));
            let returns = rng.trade_returns(300);
            let equity = equity_from_returns(&returns);
            let dd = max_drawdown(&equity);
            assert!((0.0..=1.0).contains(&dd), "seed {seed}: dd {dd}");
            // Compounded return can never go below -100%.
            assert!(compounded_return(&returns) >= -1.0 - EPS, "seed {seed}");
        }
        assert_close(max_drawdown(&[]), 0.0);
        assert_close(max_drawdown(&[1.0]), 0.0);
        assert_close(max_drawdown(&[1.0, 1.1, 1.2, 1.2]), 0.0);
        assert_close(max_drawdown(&[1.0, 1.2, 0.9, 1.1]), 0.25);
        assert_close(max_drawdown(&[1.0, 0.5, 0.0]), 1.0);
        // Extending a curve can only keep or deepen max drawdown.
        let base = [1.0, 1.3, 1.1, 1.2];
        let mut extended = base.to_vec();
        extended.push(0.6);
        assert!(max_drawdown(&extended) >= max_drawdown(&base) - EPS);
    }

    #[test]
    fn win_rate_and_pf_invariant_to_positive_scaling_and_order() {
        for seed in 1..=100_u64 {
            let mut rng = PropRng::new(seed.wrapping_mul(101));
            let trades = rng.trade_returns(80);
            let scaled: Vec<f64> = trades.iter().map(|r| r * 3.5).collect();
            assert_close(win_rate(&scaled), win_rate(&trades));
            let (pf, pf_scaled) = (profit_factor(&trades), profit_factor(&scaled));
            if pf.is_finite() {
                assert!((pf - pf_scaled).abs() <= 1e-6, "seed {seed}");
            } else {
                assert!(pf_scaled.is_infinite(), "seed {seed}");
            }
            let mut reversed = trades.clone();
            reversed.reverse();
            assert_close(win_rate(&reversed), win_rate(&trades));
            if pf.is_finite() {
                assert!((profit_factor(&reversed) - pf).abs() <= 1e-6);
            }
        }
    }

    #[test]
    fn higher_costs_never_improve_metrics() {
        // Subtracting a per-trade cost (fees + slippage) must not raise
        // win rate, profit factor, expectancy, or compounded return:
        // the sensitivity table (0..20 bps/side) relies on this order.
        for seed in 1..=100_u64 {
            let mut rng = PropRng::new(seed.wrapping_mul(13));
            let trades = rng.trade_returns(150);
            let mut previous = (1.0_f64, f64::INFINITY, f64::INFINITY, f64::INFINITY);
            for cost_bps in [0.0_f64, 5.0, 10.0, 15.0, 20.0] {
                let cost = cost_bps / 10_000.0;
                let net: Vec<f64> = trades.iter().map(|r| r - cost).collect();
                let current = (
                    win_rate(&net),
                    profit_factor(&net),
                    expectancy(&net),
                    compounded_return(&net),
                );
                assert!(current.0 <= previous.0 + EPS, "seed {seed} cost {cost_bps}");
                assert!(current.1 <= previous.1 + EPS, "seed {seed} cost {cost_bps}");
                assert!(current.2 <= previous.2 + EPS, "seed {seed} cost {cost_bps}");
                assert!(current.3 <= previous.3 + EPS, "seed {seed} cost {cost_bps}");
                previous = current;
            }
        }
    }

    #[test]
    fn pooled_folds_win_rate_between_fold_extremes() {
        // Aggregating OOS folds: pooled win rate is a weighted average
        // of fold win rates, so it must lie between their min and max.
        // A pooled value outside that range signals double-counting.
        for seed in 1..=100_u64 {
            let mut rng = PropRng::new(seed.wrapping_mul(17));
            let folds: Vec<Vec<f64>> = (0..8).map(|_| rng.trade_returns(40)).collect();
            let pooled: Vec<f64> = folds.iter().flatten().copied().collect();
            let rates: Vec<f64> = folds.iter().map(|f| win_rate(f)).collect();
            let lo = rates.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = rates.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let pooled_rate = win_rate(&pooled);
            assert!(
                pooled_rate >= lo - EPS && pooled_rate <= hi + EPS,
                "seed {seed}: pooled {pooled_rate} not in [{lo}, {hi}]"
            );
            // Pooled gross profit/loss are sums of the fold values.
            let fold_profit: f64 = folds.iter().map(|f| gross_profit(f)).sum();
            assert!((gross_profit(&pooled) - fold_profit).abs() <= 1e-6);
        }
    }

    #[test]
    fn rng_is_deterministic_and_unit_bounded() {
        let mut a = PropRng::new(42);
        let mut b = PropRng::new(42);
        for _ in 0..1_000 {
            let (x, y) = (a.next_unit(), b.next_unit());
            assert_close(x, y);
            assert!((0.0..1.0).contains(&x));
        }
        // Seed zero must not get stuck.
        let mut z = PropRng::new(0);
        assert!(z.next_u64() != z.next_u64());
    }
}
