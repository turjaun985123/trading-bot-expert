//! Sortino ratio and downside deviation for walk-forward OOS returns.
//!
//! Returns are fractions per period (for example, `0.01` is a 1% gain
//! in one period), typically the per-bar or per-fold out-of-sample
//! returns produced by a walk-forward run. The Sortino ratio is the
//! mean excess return over a target (the minimum acceptable return,
//! often zero) divided by the downside deviation: the root mean
//! square of the shortfalls below that target. Unlike the Sharpe
//! ratio's standard deviation, upside variation is not penalised.
//!
//! Two downside-deviation denominators exist in practice, so both are
//! provided and named explicitly:
//!
//! - [`downside_deviation`] divides by **all** observations. This is
//!   the classic Sortino convention and the one [`sortino_ratio`]
//!   uses; it makes the statistic shrink as losing periods get rarer.
//! - [`downside_deviation_downside_only`] divides by the number of
//!   below-target observations only, describing the typical size of a
//!   shortfall when one occurs.
//!
//! This is a descriptive statistic of a historical return series
//! only. A high Sortino ratio on recorded data makes no claim about
//! future performance, and with few downside observations (as in a
//! short walk-forward test window) the estimate is noisy.
//!
//! All functions are total: empty, non-finite, or no-downside inputs
//! yield `None` instead of panicking or returning infinity.

/// Summary of a Sortino computation over a return series.
#[derive(Debug, Clone, PartialEq)]
pub struct SortinoReport {
    /// Number of return observations used.
    pub observations: usize,
    /// Number of observations strictly below the target.
    pub downside_observations: usize,
    /// Target (minimum acceptable) return per period.
    pub target_return: f64,
    /// Arithmetic mean of the periodic returns.
    pub mean_return: f64,
    /// Downside deviation over all observations (classic Sortino
    /// denominator). `None` when there is no downside observation,
    /// because the ratio would be undefined rather than infinite.
    pub downside_deviation: Option<f64>,
    /// Per-period Sortino ratio, `(mean - target) / downside_dev`.
    /// `None` when the downside deviation is unavailable.
    pub sortino: Option<f64>,
    /// Annualized Sortino ratio, `sortino * sqrt(periods_per_year)`.
    /// `None` when the per-period ratio is unavailable or
    /// `periods_per_year` is not positive and finite.
    pub annualized_sortino: Option<f64>,
}

/// Returns `true` when every value in `returns` is finite.
pub fn all_finite(returns: &[f64]) -> bool {
    returns.iter().all(|value| value.is_finite())
}

/// Arithmetic mean of `returns`.
///
/// Returns `None` for an empty slice or when any value is non-finite.
pub fn mean_return(returns: &[f64]) -> Option<f64> {
    if returns.is_empty() || !all_finite(returns) {
        return None;
    }
    let sum: f64 = returns.iter().sum();
    let mean = sum / returns.len() as f64;
    if mean.is_finite() {
        Some(mean)
    } else {
        None
    }
}

/// Count of observations strictly below `target_return`.
///
/// Returns `None` for an empty slice, a non-finite target, or any
/// non-finite return.
pub fn downside_count(returns: &[f64], target_return: f64) -> Option<usize> {
    if returns.is_empty() || !target_return.is_finite() || !all_finite(returns) {
        return None;
    }
    Some(
        returns
            .iter()
            .filter(|value| **value < target_return)
            .count(),
    )
}

/// Sum of squared shortfalls below the target:
/// `sum(min(0, r - target)^2)` over all observations.
///
/// Returns `None` for an empty slice, a non-finite target, or any
/// non-finite return. A series with no downside yields `Some(0.0)`.
pub fn downside_squared_sum(returns: &[f64], target_return: f64) -> Option<f64> {
    if returns.is_empty() || !target_return.is_finite() || !all_finite(returns) {
        return None;
    }
    let sum: f64 = returns
        .iter()
        .map(|value| {
            let shortfall = (value - target_return).min(0.0);
            shortfall * shortfall
        })
        .sum();
    if sum.is_finite() {
        Some(sum)
    } else {
        None
    }
}

/// Downside deviation with the classic Sortino denominator: the
/// squared shortfalls are averaged over **all** observations.
///
/// Returns `None` for empty/non-finite input and when no observation
/// is below the target (deviation would be zero and the Sortino
/// ratio undefined, not infinite).
pub fn downside_deviation(returns: &[f64], target_return: f64) -> Option<f64> {
    let count = downside_count(returns, target_return)?;
    if count == 0 {
        return None;
    }
    let squared_sum = downside_squared_sum(returns, target_return)?;
    let deviation = (squared_sum / returns.len() as f64).sqrt();
    if deviation.is_finite() && deviation > 0.0 {
        Some(deviation)
    } else {
        None
    }
}

/// Downside deviation averaged over below-target observations only.
///
/// This describes the typical shortfall size conditional on a loss
/// period; it is always at least as large as [`downside_deviation`].
/// Returns `None` under the same conditions as [`downside_deviation`].
pub fn downside_deviation_downside_only(returns: &[f64], target_return: f64) -> Option<f64> {
    let count = downside_count(returns, target_return)?;
    if count == 0 {
        return None;
    }
    let squared_sum = downside_squared_sum(returns, target_return)?;
    let deviation = (squared_sum / count as f64).sqrt();
    if deviation.is_finite() && deviation > 0.0 {
        Some(deviation)
    } else {
        None
    }
}

/// Per-period Sortino ratio: `(mean - target) / downside_deviation`,
/// using the classic all-observations denominator.
///
/// Returns `None` for empty/non-finite input or when no observation
/// is below the target.
pub fn sortino_ratio(returns: &[f64], target_return: f64) -> Option<f64> {
    let mean = mean_return(returns)?;
    let deviation = downside_deviation(returns, target_return)?;
    let ratio = (mean - target_return) / deviation;
    if ratio.is_finite() {
        Some(ratio)
    } else {
        None
    }
}

/// Annualized Sortino ratio from per-period returns.
///
/// Scales the per-period ratio by `sqrt(periods_per_year)` (for
/// 15-minute crypto bars, `365.0 * 96.0`; for daily returns,
/// `365.0`). Returns `None` when the per-period ratio is unavailable
/// or `periods_per_year` is not positive and finite.
pub fn annualized_sortino_ratio(
    returns: &[f64],
    target_return: f64,
    periods_per_year: f64,
) -> Option<f64> {
    if !periods_per_year.is_finite() || periods_per_year <= 0.0 {
        return None;
    }
    let ratio = sortino_ratio(returns, target_return)?;
    let annualized = ratio * periods_per_year.sqrt();
    if annualized.is_finite() {
        Some(annualized)
    } else {
        None
    }
}

/// Builds a [`SortinoReport`] for `returns`.
///
/// Returns `None` only when the mean cannot be computed (empty or
/// non-finite input, or a non-finite target). Otherwise the report
/// is returned with ratio fields set to `None` whenever they are not
/// defined, such as for a series with no downside observations.
pub fn sortino_report(
    returns: &[f64],
    target_return: f64,
    periods_per_year: f64,
) -> Option<SortinoReport> {
    if !target_return.is_finite() {
        return None;
    }
    let mean = mean_return(returns)?;
    let downside_observations = downside_count(returns, target_return)?;
    Some(SortinoReport {
        observations: returns.len(),
        downside_observations,
        target_return,
        mean_return: mean,
        downside_deviation: downside_deviation(returns, target_return),
        sortino: sortino_ratio(returns, target_return),
        annualized_sortino: annualized_sortino_ratio(returns, target_return, periods_per_year),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPSILON: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPSILON,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn known_series_matches_hand_computed_values() {
        // Mean = 0.005. Shortfalls below 0: -0.01 and -0.02, squared
        // sum 0.0001 + 0.0004 = 0.0005 over 4 observations.
        let returns = [0.03, -0.01, 0.02, -0.02];
        let expected_deviation = (0.0005_f64 / 4.0).sqrt();
        let deviation = downside_deviation(&returns, 0.0).expect("deviation defined");
        assert_close(deviation, expected_deviation);

        let ratio = sortino_ratio(&returns, 0.0).expect("sortino defined");
        assert_close(ratio, 0.005 / expected_deviation);
        assert_eq!(downside_count(&returns, 0.0), Some(2));
    }

    #[test]
    fn downside_only_denominator_is_larger() {
        let returns = [0.03, -0.01, 0.02, -0.02];
        // Same squared sum 0.0005, averaged over 2 downside periods.
        let conditional =
            downside_deviation_downside_only(&returns, 0.0).expect("deviation defined");
        assert_close(conditional, (0.0005_f64 / 2.0).sqrt());
        let classic = downside_deviation(&returns, 0.0).expect("deviation defined");
        assert!(conditional > classic);
    }

    #[test]
    fn nonzero_target_shifts_shortfalls() {
        // Target 0.01: shortfalls are -0.02 and -0.03, squared sum
        // 0.0004 + 0.0009 = 0.0013; mean excess is 0.005 - 0.01.
        let returns = [0.03, -0.01, 0.02, -0.02];
        let expected_deviation = (0.0013_f64 / 4.0).sqrt();
        let deviation = downside_deviation(&returns, 0.01).expect("deviation defined");
        assert_close(deviation, expected_deviation);
        let ratio = sortino_ratio(&returns, 0.01).expect("sortino defined");
        assert_close(ratio, -0.005 / expected_deviation);
        assert!(ratio < 0.0);
    }

    #[test]
    fn upside_variation_is_not_penalised() {
        // Same downside, wildly different upside: deviation identical.
        let calm = [0.01, -0.02, 0.01, -0.02];
        let wild = [0.50, -0.02, 0.01, -0.02];
        let calm_dev = downside_deviation(&calm, 0.0).expect("deviation defined");
        let wild_dev = downside_deviation(&wild, 0.0).expect("deviation defined");
        assert_close(calm_dev, wild_dev);
        // But the higher mean still lifts the ratio.
        let calm_ratio = sortino_ratio(&calm, 0.0).expect("sortino defined");
        let wild_ratio = sortino_ratio(&wild, 0.0).expect("sortino defined");
        assert!(wild_ratio > calm_ratio);
    }

    #[test]
    fn no_downside_is_undefined_not_infinite() {
        let returns = [0.01, 0.02, 0.0, 0.03];
        assert_eq!(downside_count(&returns, 0.0), Some(0));
        assert!(downside_deviation(&returns, 0.0).is_none());
        assert!(downside_deviation_downside_only(&returns, 0.0).is_none());
        assert!(sortino_ratio(&returns, 0.0).is_none());
        // The squared sum itself is still well defined as zero.
        let sum = downside_squared_sum(&returns, 0.0).expect("sum defined");
        assert_close(sum, 0.0);
    }

    #[test]
    fn annualized_scales_by_sqrt_periods() {
        let returns = [0.03, -0.01, 0.02, -0.02];
        let per_period = sortino_ratio(&returns, 0.0).expect("sortino defined");
        // 15-minute bars: 365 * 96 periods per year.
        let periods = 365.0 * 96.0;
        let annualized =
            annualized_sortino_ratio(&returns, 0.0, periods).expect("annualized defined");
        assert_close(annualized, per_period * periods.sqrt());
        assert!(annualized_sortino_ratio(&returns, 0.0, 0.0).is_none());
        assert!(annualized_sortino_ratio(&returns, 0.0, -96.0).is_none());
    }

    #[test]
    fn degenerate_and_non_finite_inputs_return_none() {
        assert!(sortino_ratio(&[], 0.0).is_none());
        assert!(downside_deviation(&[], 0.0).is_none());
        assert!(downside_count(&[], 0.0).is_none());
        assert!(sortino_ratio(&[0.01, f64::NAN, -0.02], 0.0).is_none());
        assert!(sortino_ratio(&[0.01, f64::INFINITY], 0.0).is_none());
        assert!(sortino_ratio(&[0.01, -0.02], f64::NAN).is_none());
        assert!(mean_return(&[]).is_none());
        // A single losing observation is still defined.
        let single = sortino_ratio(&[-0.02], 0.0).expect("sortino defined");
        assert_close(single, -1.0);
    }

    #[test]
    fn report_fields_are_consistent() {
        let returns = [0.03, -0.01, 0.02, -0.02];
        let report = sortino_report(&returns, 0.0, 365.0).expect("report defined");
        assert_eq!(report.observations, 4);
        assert_eq!(report.downside_observations, 2);
        assert_close(report.target_return, 0.0);
        assert_close(report.mean_return, 0.005);
        assert!(report.downside_deviation.is_some());
        assert!(report.sortino.is_some());
        assert!(report.annualized_sortino.is_some());

        // All-positive series: report exists, ratios undefined.
        let winning = sortino_report(&[0.01, 0.02], 0.0, 365.0).expect("report defined");
        assert_eq!(winning.downside_observations, 0);
        assert!(winning.downside_deviation.is_none());
        assert!(winning.sortino.is_none());
        assert!(winning.annualized_sortino.is_none());

        assert!(sortino_report(&[], 0.0, 365.0).is_none());
        assert!(sortino_report(&returns, f64::NAN, 365.0).is_none());
    }
}
