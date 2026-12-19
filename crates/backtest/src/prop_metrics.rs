//! Property-style invariant checks for backtest metrics.
//!
//! This module is fully standalone (std only) and makes no profit or
//! accuracy claims. It encodes the mathematical bounds that honest
//! metrics must satisfy regardless of strategy or market, for example:
//!
//! * drawdown and win rate always lie in `[0, 1]`;
//! * profit factor is never negative (it may be `+inf` with no losses);
//! * an unleveraged long-only total return is never below `-1.0`;
//! * win and loss counts never exceed the total trade count;
//! * drawdown is invariant under positive scaling of the equity curve.
//!
//! A deterministic linear congruential generator lets tests exercise
//! these invariants over many generated equity curves without any
//! external property-testing crate.

/// Default tolerance for floating-point comparisons in this module.
pub const EPSILON: f64 = 1e-9;

/// Returns `true` when `a` and `b` differ by at most `epsilon`.
///
/// Non-finite values are only approximately equal when both are the
/// same signed infinity; `NaN` is never approximately equal to anything.
pub fn approx_eq(a: f64, b: f64, epsilon: f64) -> bool {
    if a.is_nan() || b.is_nan() {
        return false;
    }
    if a.is_infinite() || b.is_infinite() {
        return a.is_infinite() && b.is_infinite() && a.is_sign_positive() == b.is_sign_positive();
    }
    let tol = if epsilon.is_finite() && epsilon >= 0.0 {
        epsilon
    } else {
        EPSILON
    };
    (a - b).abs() <= tol
}

/// Returns `true` when `value` is a valid drawdown fraction in `[0, 1]`.
pub fn is_valid_drawdown(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

/// Returns `true` when `value` is a valid win rate in `[0, 1]`.
pub fn is_valid_win_rate(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

/// Returns `true` when `value` is a valid exposure fraction in `[0, 1]`.
pub fn is_valid_exposure(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

/// Returns `true` when `value` is a valid profit factor.
///
/// Profit factor is gross profit divided by gross loss, so it is
/// never negative. `+inf` is allowed (profits with zero losses);
/// `NaN` and negative values are not.
pub fn is_valid_profit_factor(value: f64) -> bool {
    (value.is_finite() && value >= 0.0) || (value.is_infinite() && value.is_sign_positive())
}

/// Returns `true` when `value` is a valid unleveraged total return.
///
/// A long-only, unleveraged account cannot lose more than it started
/// with, so the return is finite and at least `-1.0`.
pub fn is_valid_total_return(value: f64) -> bool {
    value.is_finite() && value >= -1.0
}

/// Returns `true` when `value` is a valid Sharpe ratio (finite).
pub fn is_valid_sharpe(value: f64) -> bool {
    value.is_finite()
}

/// Clamps `value` into `[0, 1]`, mapping `NaN` to `0.0`.
///
/// `+inf` maps to `1.0` and `-inf` maps to `0.0`, so the result
/// always satisfies [`is_valid_drawdown`].
pub fn clamp_unit(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else if value.is_infinite() {
        if value.is_sign_positive() {
            1.0
        } else {
            0.0
        }
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// Sanitizes a raw drawdown figure so it always lies in `[0, 1]`.
pub fn sanitize_drawdown(value: f64) -> f64 {
    clamp_unit(value)
}

/// Computes the drawdown at each point of an equity curve.
///
/// Each entry is `(peak - equity) / peak` for the running peak, and
/// therefore lies in `[0, 1]`. Non-finite points are treated as
/// `0.0` equity for that step (drawdown `1.0` once a peak exists),
/// and negative equity is floored at `0.0` so drawdown never
/// exceeds `1.0`. An empty curve yields an empty series.
pub fn drawdown_series(equity: &[f64]) -> Vec<f64> {
    let mut series = Vec::with_capacity(equity.len());
    let mut peak = 0.0_f64;
    for &point in equity {
        let value = if point.is_finite() {
            point.max(0.0)
        } else {
            0.0
        };
        if value > peak {
            peak = value;
        }
        let drawdown = if peak > 0.0 {
            clamp_unit((peak - value) / peak)
        } else {
            0.0
        };
        series.push(drawdown);
    }
    series
}

/// Returns the maximum drawdown of an equity curve, in `[0, 1]`.
///
/// Empty, single-point, flat, and strictly rising curves all have a
/// maximum drawdown of `0.0`. A curve that falls to zero (or below)
/// from any positive peak has a maximum drawdown of `1.0`.
pub fn max_drawdown(equity: &[f64]) -> f64 {
    let mut worst = 0.0_f64;
    for drawdown in drawdown_series(equity) {
        if drawdown > worst {
            worst = drawdown;
        }
    }
    clamp_unit(worst)
}

/// Returns the drawdown at the final point of an equity curve.
pub fn current_drawdown(equity: &[f64]) -> f64 {
    match drawdown_series(equity).last() {
        Some(&value) => clamp_unit(value),
        None => 0.0,
    }
}

/// Returns the total return of an equity curve, if it is defined.
///
/// Defined only when the curve has at least two points and both the
/// first and last points are finite with a positive starting value.
/// The result satisfies [`is_valid_total_return`] whenever the final
/// equity is non-negative; a negative final equity is floored so the
/// return bottoms out at exactly `-1.0`.
pub fn total_return(equity: &[f64]) -> Option<f64> {
    if equity.len() < 2 {
        return None;
    }
    let first = *equity.first()?;
    let last = *equity.last()?;
    if !first.is_finite() || !last.is_finite() || first <= 0.0 {
        return None;
    }
    let result = last.max(0.0) / first - 1.0;
    if result.is_finite() {
        Some(result.max(-1.0))
    } else {
        None
    }
}

/// Returns `wins / total` as a win rate in `[0, 1]`.
///
/// Returns `None` when `total` is zero or `wins` exceeds `total`,
/// since both would violate the win-rate invariant.
pub fn win_rate(wins: u64, total: u64) -> Option<f64> {
    if total == 0 || wins > total {
        return None;
    }
    Some(clamp_unit(wins as f64 / total as f64))
}

/// Returns gross profit divided by gross loss as a profit factor.
///
/// Returns `None` for negative or non-finite inputs. Zero loss with
/// positive profit yields `Some(f64::INFINITY)`; zero profit and zero
/// loss yields `Some(0.0)`. Any returned value satisfies
/// [`is_valid_profit_factor`].
pub fn profit_factor(gross_profit: f64, gross_loss: f64) -> Option<f64> {
    if !gross_profit.is_finite() || !gross_loss.is_finite() {
        return None;
    }
    if gross_profit < 0.0 || gross_loss < 0.0 {
        return None;
    }
    if gross_loss <= EPSILON {
        if gross_profit > EPSILON {
            return Some(f64::INFINITY);
        }
        return Some(0.0);
    }
    let result = gross_profit / gross_loss;
    if is_valid_profit_factor(result) {
        Some(result)
    } else {
        None
    }
}

/// Returns the annualized Sharpe ratio of per-period returns.
///
/// Returns `None` for fewer than two finite returns, a non-positive
/// or non-finite `periods_per_year`, or zero variance. Any returned
/// value satisfies [`is_valid_sharpe`].
pub fn sharpe_ratio(returns: &[f64], periods_per_year: f64) -> Option<f64> {
    if returns.len() < 2 || !periods_per_year.is_finite() || periods_per_year <= 0.0 {
        return None;
    }
    if returns.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let count = returns.len() as f64;
    let mean = returns.iter().sum::<f64>() / count;
    let variance = returns
        .iter()
        .map(|value| {
            let diff = value - mean;
            diff * diff
        })
        .sum::<f64>()
        / count;
    if !variance.is_finite() || variance <= EPSILON {
        return None;
    }
    let result = mean / variance.sqrt() * periods_per_year.sqrt();
    if is_valid_sharpe(result) {
        Some(result)
    } else {
        None
    }
}

/// Returns the longest run of points spent below the running peak.
///
/// This is the maximum "underwater" duration in bars. A curve that
/// never falls below its peak returns `0`.
pub fn max_underwater_bars(equity: &[f64]) -> usize {
    let mut peak = 0.0_f64;
    let mut current = 0_usize;
    let mut worst = 0_usize;
    for &point in equity {
        let value = if point.is_finite() {
            point.max(0.0)
        } else {
            0.0
        };
        if value >= peak {
            peak = value;
            current = 0;
        } else {
            current = current.saturating_add(1);
            if current > worst {
                worst = current;
            }
        }
    }
    worst
}

/// One violated metric invariant found by [`MetricsSnapshot::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Violation {
    /// Max drawdown was outside `[0, 1]` or non-finite.
    DrawdownOutOfRange,
    /// Win rate was outside `[0, 1]` or non-finite.
    WinRateOutOfRange,
    /// Exposure was outside `[0, 1]` or non-finite.
    ExposureOutOfRange,
    /// Profit factor was negative or `NaN`.
    ProfitFactorInvalid,
    /// Total return was below `-1.0` or non-finite.
    TotalReturnInvalid,
    /// Sharpe ratio was non-finite.
    SharpeInvalid,
    /// Win plus loss counts exceeded the total trade count.
    CountsExceedTrades,
    /// Win plus loss counts overflowed `u64`.
    CountOverflow,
}

/// A snapshot of headline backtest metrics to validate as a whole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MetricsSnapshot {
    /// Total return over the backtest, at least `-1.0`.
    pub total_return: f64,
    /// Maximum drawdown fraction in `[0, 1]`.
    pub max_drawdown: f64,
    /// Fraction of trades that won, in `[0, 1]`.
    pub win_rate: f64,
    /// Gross profit divided by gross loss, never negative.
    pub profit_factor: f64,
    /// Annualized Sharpe ratio, finite.
    pub sharpe_ratio: f64,
    /// Fraction of time capital was exposed, in `[0, 1]`.
    pub exposure: f64,
    /// Total number of closed trades.
    pub trade_count: u64,
    /// Number of winning trades.
    pub win_count: u64,
    /// Number of losing trades.
    pub loss_count: u64,
}

impl MetricsSnapshot {
    /// Returns every invariant this snapshot violates (empty if valid).
    pub fn validate(&self) -> Vec<Violation> {
        let mut violations = Vec::new();
        if !is_valid_total_return(self.total_return) {
            violations.push(Violation::TotalReturnInvalid);
        }
        if !is_valid_drawdown(self.max_drawdown) {
            violations.push(Violation::DrawdownOutOfRange);
        }
        if !is_valid_win_rate(self.win_rate) {
            violations.push(Violation::WinRateOutOfRange);
        }
        if !is_valid_profit_factor(self.profit_factor) {
            violations.push(Violation::ProfitFactorInvalid);
        }
        if !is_valid_sharpe(self.sharpe_ratio) {
            violations.push(Violation::SharpeInvalid);
        }
        if !is_valid_exposure(self.exposure) {
            violations.push(Violation::ExposureOutOfRange);
        }
        match self.win_count.checked_add(self.loss_count) {
            Some(decided) => {
                if decided > self.trade_count {
                    violations.push(Violation::CountsExceedTrades);
                }
            }
            None => violations.push(Violation::CountOverflow),
        }
        violations
    }

    /// Returns `true` when the snapshot violates no invariant.
    pub fn is_valid(&self) -> bool {
        self.validate().is_empty()
    }
}

/// Checks the core invariants of a single equity curve.
///
/// Verifies that every drawdown lies in `[0, 1]`, that the maximum
/// drawdown equals the largest series entry, and that the total
/// return (when defined) is at least `-1.0`.
pub fn check_series_invariants(equity: &[f64]) -> bool {
    let series = drawdown_series(equity);
    if series.len() != equity.len() {
        return false;
    }
    if series.iter().any(|value| !is_valid_drawdown(*value)) {
        return false;
    }
    let series_max = series.iter().copied().fold(0.0_f64, f64::max);
    if !approx_eq(max_drawdown(equity), series_max, EPSILON) {
        return false;
    }
    if !is_valid_drawdown(current_drawdown(equity)) {
        return false;
    }
    match total_return(equity) {
        Some(value) => is_valid_total_return(value),
        None => true,
    }
}

/// Checks that drawdown is unchanged by positive equity scaling.
///
/// Drawdown is a ratio, so multiplying every equity point by the
/// same positive factor must leave the maximum drawdown unchanged
/// (within a relative tolerance). Non-positive or non-finite factors
/// are rejected as `false`.
pub fn drawdown_is_scale_invariant(equity: &[f64], factor: f64) -> bool {
    if !factor.is_finite() || factor <= 0.0 {
        return false;
    }
    let scaled: Vec<f64> = equity.iter().map(|value| value * factor).collect();
    if scaled.iter().any(|value| !value.is_finite()) {
        return false;
    }
    approx_eq(max_drawdown(equity), max_drawdown(&scaled), 1e-9)
}

/// A tiny deterministic generator for property-style tests.
///
/// This is a 64-bit linear congruential generator (Knuth constants).
/// It exists only to generate reproducible test inputs; it is not
/// suitable for cryptography or simulation quality work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lcg {
    /// Current generator state.
    pub state: u64,
}

impl Lcg {
    /// Creates a generator from `seed` (zero is remapped to a fixed
    /// non-zero constant so the sequence never sticks at zero).
    pub fn new(seed: u64) -> Self {
        let state = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self { state }
    }

    /// Returns the next pseudo-random `u64`.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state
    }

    /// Returns the next pseudo-random value in `[0, 1)`.
    pub fn next_unit(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        bits as f64 / 9_007_199_254_740_992.0
    }

    /// Returns the next pseudo-random value in `[low, high)`.
    ///
    /// Returns `low` when the range is empty or non-finite.
    pub fn next_range(&mut self, low: f64, high: f64) -> f64 {
        if !low.is_finite() || !high.is_finite() || high <= low {
            return low;
        }
        low + self.next_unit() * (high - low)
    }
}

/// Generates a reproducible positive equity curve of length `len`.
///
/// Each step moves by a pseudo-random fraction in `[-5%, +5%)`.
/// A non-positive or non-finite `start` falls back to `100.0`, and
/// equity is floored at a small positive value so the curve stays
/// strictly positive.
pub fn random_equity_series(seed: u64, len: usize, start: f64) -> Vec<f64> {
    let initial = if start.is_finite() && start > 0.0 {
        start
    } else {
        100.0
    };
    let mut rng = Lcg::new(seed);
    let mut series = Vec::with_capacity(len);
    let mut equity = initial;
    for _ in 0..len {
        series.push(equity);
        let step = rng.next_range(-0.05, 0.05);
        equity = (equity * (1.0 + step)).max(1e-6);
    }
    series
}

/// Checks metric invariants over one generated equity curve.
///
/// Combines [`check_series_invariants`] with scale invariance, so a
/// single call exercises the drawdown bound from two directions.
pub fn check_generated_invariants(seed: u64, len: usize) -> bool {
    let equity = random_equity_series(seed, len, 100.0);
    check_series_invariants(&equity) && drawdown_is_scale_invariant(&equity, 7.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawdown_bounds_hold_for_known_curves() {
        assert!(approx_eq(max_drawdown(&[]), 0.0, EPSILON));
        assert!(approx_eq(max_drawdown(&[100.0]), 0.0, EPSILON));
        assert!(approx_eq(
            max_drawdown(&[100.0, 110.0, 120.0]),
            0.0,
            EPSILON
        ));
        assert!(approx_eq(max_drawdown(&[100.0, 50.0]), 0.5, EPSILON));
        assert!(approx_eq(max_drawdown(&[100.0, 0.0]), 1.0, EPSILON));
        // Negative equity is floored, so drawdown caps at 1.0.
        assert!(approx_eq(max_drawdown(&[100.0, -25.0]), 1.0, EPSILON));
        assert!(is_valid_drawdown(max_drawdown(&[100.0, 80.0, 90.0, 60.0])));
        assert!(approx_eq(
            max_drawdown(&[100.0, 80.0, 90.0, 60.0]),
            0.4,
            EPSILON
        ));
    }

    #[test]
    fn validators_reject_out_of_range_values() {
        assert!(is_valid_drawdown(0.0));
        assert!(is_valid_drawdown(1.0));
        assert!(!is_valid_drawdown(-0.01));
        assert!(!is_valid_drawdown(1.01));
        assert!(!is_valid_drawdown(f64::NAN));
        assert!(!is_valid_win_rate(f64::INFINITY));
        assert!(is_valid_profit_factor(f64::INFINITY));
        assert!(!is_valid_profit_factor(-1.0));
        assert!(!is_valid_profit_factor(f64::NAN));
        assert!(is_valid_total_return(-1.0));
        assert!(!is_valid_total_return(-1.01));
        assert!(approx_eq(clamp_unit(f64::NAN), 0.0, EPSILON));
        assert!(approx_eq(clamp_unit(2.5), 1.0, EPSILON));
        assert!(approx_eq(clamp_unit(-2.5), 0.0, EPSILON));
    }

    #[test]
    fn derived_metrics_respect_invariants() {
        assert_eq!(win_rate(0, 0), None);
        assert_eq!(win_rate(3, 2), None);
        match win_rate(3, 4) {
            Some(rate) => {
                assert!(is_valid_win_rate(rate));
                assert!(approx_eq(rate, 0.75, EPSILON));
            }
            None => panic!("win rate should be defined"),
        }
        match profit_factor(200.0, 100.0) {
            Some(factor) => assert!(approx_eq(factor, 2.0, EPSILON)),
            None => panic!("profit factor should be defined"),
        }
        match profit_factor(50.0, 0.0) {
            Some(factor) => assert!(is_valid_profit_factor(factor)),
            None => panic!("profit factor should be defined"),
        }
        assert_eq!(profit_factor(-1.0, 100.0), None);
        assert_eq!(total_return(&[100.0]), None);
        match total_return(&[100.0, 0.0]) {
            Some(value) => assert!(approx_eq(value, -1.0, EPSILON)),
            None => panic!("total return should be defined"),
        }
        assert_eq!(sharpe_ratio(&[0.01], 252.0), None);
        assert_eq!(sharpe_ratio(&[0.01, 0.01], 252.0), None);
        match sharpe_ratio(&[0.01, -0.005, 0.02, 0.0], 252.0) {
            Some(value) => assert!(is_valid_sharpe(value)),
            None => panic!("sharpe should be defined"),
        }
    }

    #[test]
    fn snapshot_validation_catches_violations() {
        let good = MetricsSnapshot {
            total_return: 0.25,
            max_drawdown: 0.2,
            win_rate: 0.55,
            profit_factor: 1.4,
            sharpe_ratio: 1.1,
            exposure: 0.8,
            trade_count: 100,
            win_count: 55,
            loss_count: 45,
        };
        assert!(good.is_valid());
        assert!(good.validate().is_empty());

        let bad = MetricsSnapshot {
            total_return: -1.5,
            max_drawdown: 1.2,
            win_rate: -0.1,
            profit_factor: -2.0,
            sharpe_ratio: f64::NAN,
            exposure: 2.0,
            trade_count: 10,
            win_count: 8,
            loss_count: 8,
        };
        let violations = bad.validate();
        assert_eq!(violations.len(), 7);
        assert!(violations.contains(&Violation::DrawdownOutOfRange));
        assert!(violations.contains(&Violation::CountsExceedTrades));
        assert!(!bad.is_valid());
    }

    #[test]
    fn generated_curves_satisfy_invariants() {
        for seed in 1_u64..=50 {
            assert!(check_generated_invariants(seed, 200));
            let equity = random_equity_series(seed, 200, 100.0);
            assert_eq!(equity.len(), 200);
            assert!(equity.iter().all(|value| *value > 0.0));
            assert!(is_valid_drawdown(max_drawdown(&equity)));
            assert!(drawdown_is_scale_invariant(&equity, 0.001));
            assert!(drawdown_is_scale_invariant(&equity, 1_000.0));
        }
        assert!(!drawdown_is_scale_invariant(&[100.0, 50.0], 0.0));
        assert!(!drawdown_is_scale_invariant(&[100.0, 50.0], f64::NAN));
        assert!(check_series_invariants(&[]));
        assert!(check_series_invariants(&[f64::NAN, 100.0, f64::INFINITY]));
    }

    #[test]
    fn underwater_and_current_drawdown_agree() {
        let equity = [100.0, 90.0, 95.0, 110.0, 99.0];
        assert_eq!(max_underwater_bars(&equity), 2);
        assert_eq!(max_underwater_bars(&[1.0, 2.0, 3.0]), 0);
        assert_eq!(max_underwater_bars(&[]), 0);
        assert!(approx_eq(current_drawdown(&equity), 0.1, EPSILON));
        assert!(approx_eq(current_drawdown(&[]), 0.0, EPSILON));
        let series = drawdown_series(&equity);
        assert_eq!(series.len(), equity.len());
        assert!(series.iter().all(|value| is_valid_drawdown(*value)));
    }
}
