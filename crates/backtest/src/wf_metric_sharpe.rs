//! Walk-forward Sharpe ratio from per-bar (15-minute) returns.
//!
//! # Annualisation assumption (stated, not hidden)
//!
//! Inputs are per-bar simple returns on 15-minute bars, expressed as
//! fractions (`0.01` = +1% in one bar). Crypto spot trades around the
//! clock, so this module assumes a 365-day year with no weekends or
//! holidays:
//!
//! * bars per day: `24 * 4 = 96`
//! * bars per year: `96 * 365 = 35_040`
//! * annualised Sharpe = per-bar Sharpe * `sqrt(35_040)` (about 187.19)
//!
//! That square-root-of-time scaling assumes per-bar returns are
//! roughly independent and identically distributed. Real 15-minute
//! returns are autocorrelated and fat-tailed, and a long-only
//! strategy that sits in cash for many bars has a large mass of exact
//! zero returns, so the annualised figure is a descriptive summary of
//! the measured out-of-sample series — not a forecast, and not
//! comparable to a daily-bar Sharpe without the caveat above. The
//! per-bar ratio and the raw mean / standard deviation are always
//! reported alongside it so the scaling can be undone.
//!
//! The risk-free rate defaults to zero per bar; a caller may pass an
//! explicit per-bar rate instead. All functions are total: empty,
//! single-bar, constant, or non-finite inputs yield `None` rather
//! than panicking.

/// Minutes per bar for the walk-forward series.
pub const BAR_MINUTES: u32 = 15;

/// Bars per day at 15-minute resolution: `24 * 60 / 15`.
pub const BARS_PER_DAY: u32 = 96;

/// Days per year assumed for annualisation (crypto trades 24/7).
pub const DAYS_PER_YEAR: u32 = 365;

/// Bars per year under the stated assumption: `96 * 365`.
pub const BARS_PER_YEAR: u32 = BARS_PER_DAY * DAYS_PER_YEAR;

/// Square-root-of-time annualisation factor, `sqrt(BARS_PER_YEAR)`.
pub fn annualisation_factor() -> f64 {
    f64::from(BARS_PER_YEAR).sqrt()
}

/// A Sharpe computation over one per-bar return series.
#[derive(Debug, Clone, PartialEq)]
pub struct WfSharpe {
    /// Number of per-bar return observations used.
    pub bars: usize,
    /// Arithmetic mean per-bar return (fraction, before risk-free).
    pub mean_per_bar: f64,
    /// Sample standard deviation per bar (Bessel-corrected).
    pub std_per_bar: f64,
    /// Per-bar Sharpe: `(mean - risk_free_per_bar) / std_per_bar`.
    pub sharpe_per_bar: f64,
    /// Annualised Sharpe: `sharpe_per_bar * sqrt(BARS_PER_YEAR)`.
    pub sharpe_annualised: f64,
    /// Bars-per-year assumption used for the annualised figure.
    pub bars_per_year: u32,
}

/// Per-bar simple returns from an equity curve: `equity[i] /
/// equity[i - 1] - 1` for each consecutive pair.
///
/// Returns an empty vector when fewer than two equity points are
/// given, when any point is non-finite or non-positive (a wiped-out
/// or negative equity makes the ratio meaningless), or when a
/// computed return is non-finite.
pub fn equity_to_per_bar_returns(equity: &[f64]) -> Vec<f64> {
    if equity.len() < 2
        || equity
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return Vec::new();
    }
    let returns: Vec<f64> = equity
        .windows(2)
        .map(|pair| pair[1] / pair[0] - 1.0)
        .collect();
    if returns.iter().all(|value| value.is_finite()) {
        returns
    } else {
        Vec::new()
    }
}

/// Sharpe ratio of per-bar returns with a zero risk-free rate.
///
/// Convenience wrapper around [`wf_sharpe_with_risk_free`]; see the
/// module docs for the annualisation assumption.
pub fn wf_sharpe(per_bar_returns: &[f64]) -> Option<WfSharpe> {
    wf_sharpe_with_risk_free(per_bar_returns, 0.0)
}

/// Sharpe ratio of per-bar returns against a per-bar risk-free rate.
///
/// Returns `None` for fewer than two bars, any non-finite return or
/// risk-free rate, or a zero standard deviation (a constant series,
/// e.g. a strategy that never traded, has no defined Sharpe — it is
/// not infinite and not zero).
pub fn wf_sharpe_with_risk_free(
    per_bar_returns: &[f64],
    risk_free_per_bar: f64,
) -> Option<WfSharpe> {
    if per_bar_returns.len() < 2 || !risk_free_per_bar.is_finite() {
        return None;
    }
    if per_bar_returns.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let bars = per_bar_returns.len();
    let mean = per_bar_returns.iter().sum::<f64>() / bars as f64;
    if !mean.is_finite() {
        return None;
    }
    let squared_sum: f64 = per_bar_returns
        .iter()
        .map(|value| {
            let deviation = value - mean;
            deviation * deviation
        })
        .sum();
    let variance = squared_sum / (bars - 1) as f64;
    if !variance.is_finite() || variance <= 0.0 {
        return None;
    }
    let std_per_bar = variance.sqrt();
    let sharpe_per_bar = (mean - risk_free_per_bar) / std_per_bar;
    let sharpe_annualised = sharpe_per_bar * annualisation_factor();
    if !sharpe_per_bar.is_finite() || !sharpe_annualised.is_finite() {
        return None;
    }
    Some(WfSharpe {
        bars,
        mean_per_bar: mean,
        std_per_bar,
        sharpe_per_bar,
        sharpe_annualised,
        bars_per_year: BARS_PER_YEAR,
    })
}

/// Sharpe ratio of the pooled out-of-sample series across folds.
///
/// The per-bar returns of every fold are concatenated in fold order
/// and the Sharpe is computed once over the pooled series. This is
/// deliberately *not* the average of per-fold Sharpes: averaging
/// ratios would weight a quiet 7-day fold the same as a volatile
/// one and would not correspond to any actual return stream. Empty
/// folds contribute nothing; the result is `None` under the same
/// conditions as [`wf_sharpe`].
pub fn pooled_oos_sharpe(fold_returns: &[&[f64]]) -> Option<WfSharpe> {
    let total: usize = fold_returns.iter().map(|fold| fold.len()).sum();
    let mut pooled = Vec::with_capacity(total);
    for fold in fold_returns {
        pooled.extend_from_slice(fold);
    }
    wf_sharpe(&pooled)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPSILON: f64 = 1e-12;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPSILON,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn annualisation_constants_match_stated_assumption() {
        assert_eq!(BAR_MINUTES, 15);
        assert_eq!(BARS_PER_DAY, 96);
        assert_eq!(DAYS_PER_YEAR, 365);
        assert_eq!(BARS_PER_YEAR, 35_040);
        assert_close(annualisation_factor(), 35_040.0_f64.sqrt());
        // Sanity: sqrt(35040) is about 187.19, not a daily-bar factor.
        assert!(annualisation_factor() > 187.0 && annualisation_factor() < 188.0);
    }

    #[test]
    fn known_series_matches_hand_computed_sharpe() {
        // Mean 0.001; deviations 0.001, -0.001, 0.002, -0.002.
        // Sample variance = (1e-6 + 1e-6 + 4e-6 + 4e-6) / 3 = 1e-5 / 3.
        let returns = [0.002, 0.0, 0.003, -0.001];
        let report = wf_sharpe(&returns).expect("sharpe defined");
        let expected_std = (1e-5_f64 / 3.0).sqrt();
        assert_eq!(report.bars, 4);
        assert_eq!(report.bars_per_year, 35_040);
        assert_close(report.mean_per_bar, 0.001);
        assert_close(report.std_per_bar, expected_std);
        assert_close(report.sharpe_per_bar, 0.001 / expected_std);
        assert_close(
            report.sharpe_annualised,
            report.sharpe_per_bar * annualisation_factor(),
        );
    }

    #[test]
    fn risk_free_rate_shifts_the_ratio() {
        let returns = [0.002, 0.0, 0.003, -0.001];
        // Risk-free equal to the mean zeroes the ratio.
        let zeroed = wf_sharpe_with_risk_free(&returns, 0.001).expect("sharpe defined");
        assert_close(zeroed.sharpe_per_bar, 0.0);
        assert_close(zeroed.sharpe_annualised, 0.0);
        // A higher risk-free rate makes it negative.
        let negative = wf_sharpe_with_risk_free(&returns, 0.002).expect("sharpe defined");
        assert!(negative.sharpe_annualised < 0.0);
        assert!(wf_sharpe_with_risk_free(&returns, f64::NAN).is_none());
    }

    #[test]
    fn losing_series_has_negative_sharpe() {
        let returns = [-0.004, 0.001, -0.003, 0.0, -0.002];
        let report = wf_sharpe(&returns).expect("sharpe defined");
        assert!(report.mean_per_bar < 0.0);
        assert!(report.sharpe_per_bar < 0.0);
        assert!(report.sharpe_annualised < 0.0);
    }

    #[test]
    fn degenerate_series_return_none() {
        assert!(wf_sharpe(&[]).is_none());
        assert!(wf_sharpe(&[0.01]).is_none());
        // Never traded: all-zero returns, zero volatility, undefined.
        assert!(wf_sharpe(&[0.0; 96]).is_none());
        // Constant nonzero returns are likewise undefined, not infinite.
        assert!(wf_sharpe(&[0.001, 0.001, 0.001]).is_none());
    }

    #[test]
    fn non_finite_returns_are_rejected() {
        assert!(wf_sharpe(&[0.001, f64::NAN, -0.001]).is_none());
        assert!(wf_sharpe(&[0.001, f64::INFINITY]).is_none());
        assert!(wf_sharpe(&[0.001, f64::NEG_INFINITY]).is_none());
    }

    #[test]
    fn equity_curve_converts_to_per_bar_returns() {
        let equity = [100.0, 101.0, 100.0, 102.0];
        let returns = equity_to_per_bar_returns(&equity);
        assert_eq!(returns.len(), 3);
        assert_close(returns[0], 0.01);
        assert_close(returns[1], 100.0 / 101.0 - 1.0);
        assert_close(returns[2], 0.02);
        // Flat equity (in cash) gives exact zero returns.
        assert_eq!(equity_to_per_bar_returns(&[50.0, 50.0]), vec![0.0]);
        // Degenerate equity inputs give no returns.
        assert!(equity_to_per_bar_returns(&[]).is_empty());
        assert!(equity_to_per_bar_returns(&[100.0]).is_empty());
        assert!(equity_to_per_bar_returns(&[100.0, 0.0]).is_empty());
        assert!(equity_to_per_bar_returns(&[100.0, -5.0]).is_empty());
        assert!(equity_to_per_bar_returns(&[100.0, f64::NAN]).is_empty());
    }

    #[test]
    fn pooled_oos_concatenates_folds_instead_of_averaging() {
        let fold_a = [0.002, -0.001, 0.001];
        let fold_b: [f64; 0] = [];
        let fold_c = [-0.002, 0.003];
        let pooled = pooled_oos_sharpe(&[&fold_a, &fold_b, &fold_c]).expect("sharpe defined");
        let direct = wf_sharpe(&[0.002, -0.001, 0.001, -0.002, 0.003]).expect("sharpe defined");
        assert_eq!(pooled.bars, 5);
        assert_close(pooled.sharpe_annualised, direct.sharpe_annualised);
        assert!(pooled_oos_sharpe(&[]).is_none());
        assert!(pooled_oos_sharpe(&[&fold_b]).is_none());
    }
}
