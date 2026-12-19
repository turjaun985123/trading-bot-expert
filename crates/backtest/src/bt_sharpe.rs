//! Sharpe ratio calculations from a series of periodic returns.
//!
//! Returns are expressed as fractions per period (for example, `0.01`
//! means a 1% gain in one period). The Sharpe ratio is the mean excess
//! return divided by the sample standard deviation of the returns.
//! It is a descriptive statistic of a historical return series only;
//! it makes no claim about future performance.
//!
//! All functions are total: empty, single-element, constant, or
//! non-finite inputs yield `None` (or a report with `None` ratios)
//! instead of panicking.

/// Summary of a Sharpe-ratio computation over a return series.
#[derive(Debug, Clone, PartialEq)]
pub struct SharpeReport {
    /// Number of return observations used.
    pub observations: usize,
    /// Arithmetic mean of the periodic returns.
    pub mean_return: f64,
    /// Sample standard deviation (Bessel-corrected) of the returns.
    /// `None` when fewer than two observations are available.
    pub std_dev: Option<f64>,
    /// Per-period Sharpe ratio, `(mean - risk_free) / std_dev`.
    /// `None` when the standard deviation is unavailable or zero.
    pub sharpe: Option<f64>,
    /// Annualized Sharpe ratio, `sharpe * sqrt(periods_per_year)`.
    /// `None` when the per-period ratio is unavailable or
    /// `periods_per_year` is not positive and finite.
    pub annualized_sharpe: Option<f64>,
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

/// Sample standard deviation of `returns` (Bessel-corrected, dividing
/// by `n - 1`).
///
/// Returns `None` for fewer than two observations or when any value
/// is non-finite. A constant series yields `Some(0.0)`.
pub fn sample_std_dev(returns: &[f64]) -> Option<f64> {
    if returns.len() < 2 {
        return None;
    }
    let mean = mean_return(returns)?;
    let squared_sum: f64 = returns
        .iter()
        .map(|value| {
            let deviation = value - mean;
            deviation * deviation
        })
        .sum();
    let variance = squared_sum / (returns.len() - 1) as f64;
    if variance.is_finite() && variance >= 0.0 {
        Some(variance.sqrt())
    } else {
        None
    }
}

/// Excess returns: each return minus the per-period risk-free rate.
///
/// Returns an empty vector when `risk_free_per_period` is non-finite
/// or when any input return is non-finite.
pub fn excess_returns(returns: &[f64], risk_free_per_period: f64) -> Vec<f64> {
    if !risk_free_per_period.is_finite() || !all_finite(returns) {
        return Vec::new();
    }
    returns
        .iter()
        .map(|value| value - risk_free_per_period)
        .collect()
}

/// Per-period Sharpe ratio: `(mean(returns) - risk_free) / std_dev`.
///
/// Returns `None` for fewer than two observations, a zero standard
/// deviation (constant series), or non-finite inputs.
pub fn sharpe_ratio(returns: &[f64], risk_free_per_period: f64) -> Option<f64> {
    if !risk_free_per_period.is_finite() {
        return None;
    }
    let mean = mean_return(returns)?;
    let std_dev = sample_std_dev(returns)?;
    if std_dev <= 0.0 {
        return None;
    }
    let ratio = (mean - risk_free_per_period) / std_dev;
    if ratio.is_finite() {
        Some(ratio)
    } else {
        None
    }
}

/// Annualized Sharpe ratio from per-period returns.
///
/// Scales the per-period ratio by `sqrt(periods_per_year)` (for
/// example, `252.0` for daily returns on trading days, or `365.0`
/// for daily crypto returns). Returns `None` when the per-period
/// ratio is unavailable or `periods_per_year` is not positive and
/// finite.
pub fn annualized_sharpe_ratio(
    returns: &[f64],
    risk_free_per_period: f64,
    periods_per_year: f64,
) -> Option<f64> {
    if !periods_per_year.is_finite() || periods_per_year <= 0.0 {
        return None;
    }
    let ratio = sharpe_ratio(returns, risk_free_per_period)?;
    let annualized = ratio * periods_per_year.sqrt();
    if annualized.is_finite() {
        Some(annualized)
    } else {
        None
    }
}

/// Builds a [`SharpeReport`] for `returns`.
///
/// Returns `None` only when the mean cannot be computed (empty or
/// non-finite input, or a non-finite risk-free rate). Otherwise the
/// report is returned with ratio fields set to `None` whenever they
/// are not defined, such as for a constant series.
pub fn sharpe_report(
    returns: &[f64],
    risk_free_per_period: f64,
    periods_per_year: f64,
) -> Option<SharpeReport> {
    if !risk_free_per_period.is_finite() {
        return None;
    }
    let mean = mean_return(returns)?;
    let std_dev = sample_std_dev(returns);
    let sharpe = sharpe_ratio(returns, risk_free_per_period);
    let annualized_sharpe =
        annualized_sharpe_ratio(returns, risk_free_per_period, periods_per_year);
    Some(SharpeReport {
        observations: returns.len(),
        mean_return: mean,
        std_dev,
        sharpe,
        annualized_sharpe,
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
    fn known_series_matches_hand_computed_ratio() {
        // Returns: mean = 0.02, deviations -0.01, 0.01, -0.02, 0.02.
        // Sample variance = (0.0001 + 0.0001 + 0.0004 + 0.0004) / 3.
        let returns = [0.01, 0.03, 0.0, 0.04];
        let expected_std = (0.001_f64 / 3.0).sqrt();
        let std_dev = sample_std_dev(&returns).expect("std dev defined");
        assert_close(std_dev, expected_std);

        let ratio = sharpe_ratio(&returns, 0.0).expect("sharpe defined");
        assert_close(ratio, 0.02 / expected_std);

        // A risk-free rate equal to the mean zeroes the ratio.
        let zeroed = sharpe_ratio(&returns, 0.02).expect("sharpe defined");
        assert_close(zeroed, 0.0);
    }

    #[test]
    fn annualized_scales_by_sqrt_periods() {
        let returns = [0.01, 0.03, 0.0, 0.04];
        let per_period = sharpe_ratio(&returns, 0.0).expect("sharpe defined");
        let annualized =
            annualized_sharpe_ratio(&returns, 0.0, 365.0).expect("annualized defined");
        assert_close(annualized, per_period * 365.0_f64.sqrt());
        assert!(annualized_sharpe_ratio(&returns, 0.0, 0.0).is_none());
        assert!(annualized_sharpe_ratio(&returns, 0.0, -12.0).is_none());
    }

    #[test]
    fn degenerate_inputs_return_none() {
        assert!(sharpe_ratio(&[], 0.0).is_none());
        assert!(sharpe_ratio(&[0.05], 0.0).is_none());
        // Constant series: zero volatility, ratio undefined.
        assert!(sharpe_ratio(&[0.01, 0.01, 0.01], 0.0).is_none());
        assert!(mean_return(&[]).is_none());
        assert!(sample_std_dev(&[0.01]).is_none());
        let constant_std = sample_std_dev(&[0.01, 0.01]).expect("std dev defined");
        assert_close(constant_std, 0.0);
    }

    #[test]
    fn non_finite_inputs_are_rejected() {
        assert!(sharpe_ratio(&[0.01, f64::NAN, 0.02], 0.0).is_none());
        assert!(sharpe_ratio(&[0.01, f64::INFINITY], 0.0).is_none());
        assert!(sharpe_ratio(&[0.01, 0.02], f64::NAN).is_none());
        assert!(excess_returns(&[0.01, f64::NAN], 0.0).is_empty());
    }

    #[test]
    fn report_and_excess_returns_are_consistent() {
        let returns = [0.02, -0.01, 0.03, 0.0];
        let excess = excess_returns(&returns, 0.005);
        assert_eq!(excess.len(), returns.len());
        assert_close(excess[0], 0.015);
        assert_close(excess[1], -0.015);

        let report = sharpe_report(&returns, 0.005, 252.0).expect("report defined");
        assert_eq!(report.observations, 4);
        assert_close(report.mean_return, 0.01);
        assert!(report.std_dev.is_some());
        assert!(report.sharpe.is_some());
        assert!(report.annualized_sharpe.is_some());

        // Negative mean excess return gives a negative ratio.
        let losing = sharpe_ratio(&[-0.02, 0.01, -0.03, 0.0], 0.0).expect("sharpe defined");
        assert!(losing < 0.0);
    }
}
