//! Property tests: the Sharpe ratio's sign follows the mean return.
//!
//! Step 4 context: recorded BTCUSDT 15m data, walk-forward folds
//! (train 30d / test 7d / step 7d), parameters selected on train
//! only, OOS metrics after fees/slippage, long-only, no look-ahead.
//! The measured OOS result is negative (about -18% compounded at
//! 15 bps/side versus about -24% buy-and-hold), so a correctly
//! signed Sharpe for that series must be negative too. This module
//! pins that sign relationship down as a property: a sign flip in
//! annualisation, pooling, or cost application would silently turn
//! a losing fold into an apparently good one.
//!
//! Definitions (standalone, matching the crate's Sharpe convention):
//! per-bar simple returns as fractions; Sharpe =
//! `(mean - risk_free_per_bar) / sample_std` (Bessel-corrected).
//! The standard deviation is strictly positive whenever the ratio
//! is defined, so `sign(Sharpe) == sign(mean - risk_free)` exactly,
//! and annualising by a positive factor can never change the sign.
//! Undefined cases yield `None`, never a signed infinity. Nothing
//! here claims profitability; losers obey the property too.

/// Sign of a finite value, with zero as its own case. Deliberately
/// not `f64::signum` (which maps `+0.0`/`-0.0` to `1.0`/`-1.0`): a
/// zero mean excess return must read as a zero Sharpe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    /// Strictly below zero.
    Negative,
    /// Exactly zero (either signed zero).
    Zero,
    /// Strictly above zero.
    Positive,
}

impl Sign {
    /// Classifies `value`; `None` for non-finite input.
    pub fn of(value: f64) -> Option<Self> {
        if !value.is_finite() {
            None
        } else if value > 0.0 {
            Some(Self::Positive)
        } else if value < 0.0 {
            Some(Self::Negative)
        } else {
            Some(Self::Zero)
        }
    }

    /// The opposite sign; zero maps to itself.
    pub fn flipped(self) -> Self {
        match self {
            Self::Negative => Self::Positive,
            Self::Zero => Self::Zero,
            Self::Positive => Self::Negative,
        }
    }
}

/// Arithmetic mean; `None` for empty or non-finite input.
pub fn mean_return(per_bar_returns: &[f64]) -> Option<f64> {
    if per_bar_returns.is_empty() || per_bar_returns.iter().any(|r| !r.is_finite()) {
        return None;
    }
    let mean = per_bar_returns.iter().sum::<f64>() / per_bar_returns.len() as f64;
    if mean.is_finite() {
        Some(mean)
    } else {
        None
    }
}

/// Bessel-corrected sample standard deviation; `None` for fewer
/// than two bars or non-finite input. A constant series yields
/// `Some(0.0)`; only the Sharpe ratio treats that as undefined.
pub fn sample_std(per_bar_returns: &[f64]) -> Option<f64> {
    let mean = mean_return(per_bar_returns)?;
    if per_bar_returns.len() < 2 {
        return None;
    }
    let squared_sum: f64 = per_bar_returns
        .iter()
        .map(|r| {
            let deviation = r - mean;
            deviation * deviation
        })
        .sum();
    let variance = squared_sum / (per_bar_returns.len() - 1) as f64;
    if variance.is_finite() && variance >= 0.0 {
        Some(variance.sqrt())
    } else {
        None
    }
}

/// Per-bar Sharpe ratio against a per-bar risk-free rate. `None`
/// when undefined (fewer than two bars, non-finite input, or zero
/// volatility — a strategy that never traded has no Sharpe, not an
/// infinite or zero one). When `Some`, its sign equals the sign of
/// `mean - risk_free_per_bar`; see [`sign_follows_mean`].
pub fn sharpe(per_bar_returns: &[f64], risk_free_per_bar: f64) -> Option<f64> {
    if !risk_free_per_bar.is_finite() {
        return None;
    }
    let mean = mean_return(per_bar_returns)?;
    let std = sample_std(per_bar_returns)?;
    if std <= 0.0 {
        return None;
    }
    let ratio = (mean - risk_free_per_bar) / std;
    if ratio.is_finite() {
        Some(ratio)
    } else {
        None
    }
}

/// Annualised Sharpe: per-bar Sharpe times `sqrt(bars_per_year)`.
/// The factor is positive, so the sign is inherited unchanged.
/// `None` when the per-bar Sharpe is undefined or bars is zero.
pub fn annualised_sharpe(
    per_bar_returns: &[f64],
    risk_free_per_bar: f64,
    bars_per_year: u32,
) -> Option<f64> {
    if bars_per_year == 0 {
        return None;
    }
    let ratio = sharpe(per_bar_returns, risk_free_per_bar)?;
    let annualised = ratio * f64::from(bars_per_year).sqrt();
    if annualised.is_finite() {
        Some(annualised)
    } else {
        None
    }
}

/// The property under test, as a reusable predicate: `true` when
/// the Sharpe ratio is undefined (nothing to check) or its sign
/// equals the sign of `mean - risk_free_per_bar`. `false` means a
/// sign-flip bug somewhere in the metrics pipeline.
pub fn sign_follows_mean(per_bar_returns: &[f64], risk_free_per_bar: f64) -> bool {
    let (Some(ratio), Some(mean)) = (
        sharpe(per_bar_returns, risk_free_per_bar),
        mean_return(per_bar_returns),
    ) else {
        return true;
    };
    Sign::of(ratio) == Sign::of(mean - risk_free_per_bar)
}

/// Deterministic xorshift64* generator for property tests. Fixed
/// seeds make runs reproducible in CI; test data only.
#[derive(Debug, Clone)]
pub struct PropRng {
    /// Current generator state; must be non-zero.
    state: u64,
}

impl PropRng {
    /// Creates a generator from `seed` (zero remapped; xorshift
    /// is stuck at zero).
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

    /// Generates `n` per-bar returns centred on `drift`, spread
    /// about +/-1% per bar. Drift sign exercises all three signs.
    pub fn returns_with_drift(&mut self, n: usize, drift: f64) -> Vec<f64> {
        (0..n)
            .map(|_| drift + (self.next_unit() * 2.0 - 1.0) * 0.01)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-12;
    /// 15m bars in a 365-day year: 96 * 365 (crypto trades 24/7).
    const BARS_PER_YEAR: u32 = 35_040;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= EPS,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn sign_matches_mean_sign_across_seeds_and_drifts() {
        // Core property over seeds, lengths, drifts either side of 0.
        for seed in 1..=200_u64 {
            let mut rng = PropRng::new(seed.wrapping_mul(31));
            for drift in [-0.002_f64, -0.0002, 0.0, 0.0002, 0.002] {
                for n in [2_usize, 7, 96, 672] {
                    let returns = rng.returns_with_drift(n, drift);
                    assert!(sign_follows_mean(&returns, 0.0), "seed {seed}");
                    let (Some(ratio), Some(mean)) = (sharpe(&returns, 0.0), mean_return(&returns))
                    else {
                        continue;
                    };
                    assert_eq!(
                        Sign::of(ratio),
                        Sign::of(mean),
                        "seed {seed} drift {drift} n {n}"
                    );
                    // Annualisation must preserve the sign exactly.
                    let annualised =
                        annualised_sharpe(&returns, 0.0, BARS_PER_YEAR).expect("defined");
                    assert_eq!(Sign::of(annualised), Sign::of(mean), "seed {seed}");
                }
            }
        }
    }

    #[test]
    fn zero_mean_gives_exactly_zero_sharpe() {
        // Symmetric series: mean exactly zero, so Sharpe is zero.
        let returns = [0.01, -0.01, 0.02, -0.02, 0.005, -0.005];
        assert_close(mean_return(&returns).expect("mean"), 0.0);
        assert_close(sharpe(&returns, 0.0).expect("sharpe"), 0.0);
        assert_eq!(
            Sign::of(sharpe(&returns, 0.0).expect("sharpe")),
            Some(Sign::Zero)
        );
        // Risk-free equal to the mean also zeroes the ratio.
        let shifted = [0.012, -0.008, 0.022, -0.018];
        let mean = mean_return(&shifted).expect("mean");
        assert_close(sharpe(&shifted, mean).expect("sharpe"), 0.0);
        assert!(sign_follows_mean(&shifted, mean));
    }

    #[test]
    fn risk_free_rate_moves_the_sign_crossing() {
        // Sign follows mean minus risk-free, not the raw mean.
        let returns = [0.002, 0.0, 0.003, -0.001];
        let mean = mean_return(&returns).expect("mean");
        assert!(mean > 0.0);
        assert!(sharpe(&returns, 0.0).expect("sharpe") > 0.0);
        assert!(sharpe(&returns, mean + 0.001).expect("sharpe") < 0.0);
        for rf in [-0.005_f64, 0.0, 0.0005, 0.001, 0.002, 0.01] {
            assert!(sign_follows_mean(&returns, rf), "rf {rf}");
            let ratio = sharpe(&returns, rf).expect("sharpe");
            assert_eq!(Sign::of(ratio), Sign::of(mean - rf), "rf {rf}");
        }
    }

    #[test]
    fn negating_returns_flips_the_sign() {
        // A strategy and its mirror cannot both report positive Sharpe.
        for seed in 1..=100_u64 {
            let mut rng = PropRng::new(seed.wrapping_mul(7));
            let returns = rng.returns_with_drift(200, 0.0004);
            let negated: Vec<f64> = returns.iter().map(|r| -r).collect();
            let (Some(a), Some(b)) = (sharpe(&returns, 0.0), sharpe(&negated, 0.0)) else {
                continue;
            };
            assert_close(a + b, 0.0);
            assert_eq!(Sign::of(b), Sign::of(a).map(Sign::flipped), "seed {seed}");
            assert!(sign_follows_mean(&negated, 0.0), "seed {seed}");
        }
    }

    #[test]
    fn positive_scaling_and_reordering_keep_sign_and_value() {
        // Scale-invariant (percent vs fraction) and order-invariant.
        for seed in 1..=100_u64 {
            let mut rng = PropRng::new(seed.wrapping_mul(101));
            let returns = rng.returns_with_drift(150, -0.0003);
            let base = sharpe(&returns, 0.0).expect("sharpe");
            for scale in [0.01_f64, 0.5, 2.0, 100.0] {
                let scaled: Vec<f64> = returns.iter().map(|r| r * scale).collect();
                let ratio = sharpe(&scaled, 0.0).expect("sharpe");
                assert!((ratio - base).abs() <= 1e-9, "seed {seed} scale {scale}");
                assert_eq!(Sign::of(ratio), Sign::of(base), "seed {seed}");
            }
            let mut reversed = returns.clone();
            reversed.reverse();
            let ratio = sharpe(&reversed, 0.0).expect("sharpe");
            assert!((ratio - base).abs() <= 1e-9, "seed {seed}");
        }
    }

    #[test]
    fn subtracting_costs_lowers_sharpe_and_eventually_flips_sign() {
        // Cost sweep: Sharpe falls monotonically; past the mean it
        // must go negative. Costs never turn a loser positive.
        for seed in 1..=100_u64 {
            let mut rng = PropRng::new(seed.wrapping_mul(13));
            let returns = rng.returns_with_drift(672, 0.0002);
            let mut previous = f64::INFINITY;
            for cost_bps in [0.0_f64, 5.0, 10.0, 15.0, 20.0, 50.0] {
                let cost = cost_bps / 10_000.0;
                let net: Vec<f64> = returns.iter().map(|r| r - cost).collect();
                let ratio = sharpe(&net, 0.0).expect("sharpe");
                assert!(ratio < previous, "seed {seed} cost {cost_bps}");
                assert!(sign_follows_mean(&net, 0.0), "seed {seed}");
                previous = ratio;
            }
            // A 50 bps/bar drag dwarfs a 2 bps/bar drift: negative.
            assert!(previous < 0.0, "seed {seed}: {previous}");
        }
    }

    #[test]
    fn losing_oos_like_series_reports_negative_sharpe() {
        // Measured Step 4 shape: negative mean, negative Sharpe.
        let returns = [-0.004, 0.001, -0.003, 0.0, -0.002, 0.0005, -0.0015];
        assert!(mean_return(&returns).expect("mean") < 0.0);
        assert!(sharpe(&returns, 0.0).expect("sharpe") < 0.0);
        assert!(annualised_sharpe(&returns, 0.0, BARS_PER_YEAR).expect("annualised") < 0.0);
        assert!(sign_follows_mean(&returns, 0.0));
    }

    #[test]
    fn undefined_cases_yield_none_not_a_signed_value() {
        assert!(sharpe(&[], 0.0).is_none());
        assert!(sharpe(&[0.01], 0.0).is_none());
        // Never traded: all-zero returns, zero volatility.
        assert!(sharpe(&[0.0; 96], 0.0).is_none());
        // Constant positive returns are undefined, not +infinity.
        assert!(sharpe(&[0.001, 0.001, 0.001], 0.0).is_none());
        assert!(sharpe(&[0.001, f64::NAN, -0.001], 0.0).is_none());
        assert!(sharpe(&[0.001, f64::INFINITY], 0.0).is_none());
        assert!(sharpe(&[0.001, -0.001], f64::NAN).is_none());
        assert!(annualised_sharpe(&[0.001, -0.002], 0.0, 0).is_none());
        // Predicate is vacuously true where Sharpe is undefined.
        assert!(sign_follows_mean(&[], 0.0));
        assert!(sign_follows_mean(&[0.0; 96], 0.0));
        // Sign rejects non-finite; both signed zeros are Zero.
        assert_eq!(Sign::of(f64::NAN), None);
        assert_eq!(Sign::of(0.0), Some(Sign::Zero));
        assert_eq!(Sign::of(-0.0), Some(Sign::Zero));
    }
}
