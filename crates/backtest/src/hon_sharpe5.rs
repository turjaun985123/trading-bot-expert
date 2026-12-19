//! Annualised Sharpe ratio from per-bar returns (Step 5 honesty module).
//!
//! # Stated assumptions
//!
//! - Bars are 15-minute bars: [`BARS_PER_DAY`] = 96 bars per day.
//! - A year is [`DAYS_PER_YEAR`] = 365 days (crypto trades every day;
//!   no 252-trading-day convention is used here).
//! - Therefore [`BARS_PER_YEAR`] = 96 * 365 = 35,040 bars per year,
//!   which is also the length of the 12-month recorded dataset.
//! - The risk-free rate is [`RISK_FREE_PER_BAR`] = 0. No cash yield is
//!   subtracted. This is an assumption, not a measurement, and it is
//!   named in every report this module produces.
//! - Returns are simple per-bar fractions (`0.01` = +1% in one bar),
//!   already net of whatever fees and slippage the caller applied.
//!   This module cannot tell whether costs were included; the caller
//!   must supply net returns or the ratio overstates performance.
//! - Annualisation multiplies the per-bar ratio by
//!   `sqrt(BARS_PER_YEAR)`. That scaling assumes per-bar returns are
//!   independent and identically distributed. Autocorrelated or
//!   volatility-clustered returns violate that assumption, so the
//!   annualised figure is a rescaled descriptive statistic, not a
//!   forecast and not evidence of profitability.
//!
//! # Honesty limits
//!
//! - Every bar supplied is counted, including flat (zero-return) bars
//!   while out of the market. Callers must supply all out-of-sample
//!   bars, not only bars with an open position; dropping flat bars
//!   changes the result and must never be done silently.
//! - A Sharpe ratio says nothing about drawdown, tail loss, or
//!   whether the Step 5 pass gate (positive compounded out-of-sample
//!   return after costs) was met. A positive Sharpe can accompany a
//!   losing compounded return and vice versa.
//! - Short samples give noisy ratios; [`AnnualisedSharpeReport`]
//!   therefore also carries an approximate standard error.
//! - Empty, single-bar, constant, or non-finite inputs yield `None`
//!   fields instead of panicking or inventing a number.

/// Bars per day for 15-minute bars: 24 * 4 = 96.
pub const BARS_PER_DAY: usize = 96;

/// Days per year assumed for annualisation (crypto, calendar days).
pub const DAYS_PER_YEAR: usize = 365;

/// Bars per year assumed for annualisation: 96 * 365 = 35,040.
pub const BARS_PER_YEAR: usize = BARS_PER_DAY * DAYS_PER_YEAR;

/// Assumed risk-free return per bar: exactly zero, by assumption.
pub const RISK_FREE_PER_BAR: f64 = 0.0;

/// Human-readable statement of the annualisation assumptions.
///
/// Intended to be printed next to any annualised Sharpe figure so the
/// 96 bars/day, 365 days/year, and risk-free-rate-zero assumptions
/// are never separated from the number they produced.
pub fn assumption_statement() -> &'static str {
    "annualised Sharpe: per-bar (15m) returns, 96 bars/day, 365 days/year \
     (35040 bars/year), risk-free rate = 0, scaled by sqrt(35040); \
     assumes iid per-bar returns; descriptive only, not a profit claim"
}

/// Annualisation factor `sqrt(BARS_PER_YEAR)` = `sqrt(35040)`.
pub fn annualisation_factor() -> f64 {
    (BARS_PER_YEAR as f64).sqrt()
}

/// Simple per-bar returns from an equity curve: `eq[i] / eq[i-1] - 1`.
///
/// Returns `None` when fewer than two equity points are supplied, any
/// point is non-finite or non-positive, or any computed return is
/// non-finite. Equity must be in a single currency unit throughout.
pub fn returns_from_equity(equity: &[f64]) -> Option<Vec<f64>> {
    if equity.len() < 2 {
        return None;
    }
    if equity
        .iter()
        .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return None;
    }
    let mut returns = Vec::with_capacity(equity.len() - 1);
    for pair in equity.windows(2) {
        let step = pair[1] / pair[0] - 1.0;
        if !step.is_finite() {
            return None;
        }
        returns.push(step);
    }
    Some(returns)
}

/// Arithmetic mean per-bar return, or `None` for empty/non-finite input.
pub fn mean_per_bar(returns: &[f64]) -> Option<f64> {
    if returns.is_empty() || returns.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let mean = returns.iter().sum::<f64>() / returns.len() as f64;
    if mean.is_finite() {
        Some(mean)
    } else {
        None
    }
}

/// Sample standard deviation per bar (Bessel-corrected, `n - 1`).
///
/// `None` for fewer than two bars or non-finite input. A constant
/// series (for example, entirely flat) yields `Some(0.0)`.
pub fn std_dev_per_bar(returns: &[f64]) -> Option<f64> {
    if returns.len() < 2 {
        return None;
    }
    let mean = mean_per_bar(returns)?;
    let squared: f64 = returns
        .iter()
        .map(|value| {
            let deviation = value - mean;
            deviation * deviation
        })
        .sum();
    let variance = squared / (returns.len() - 1) as f64;
    if variance.is_finite() && variance >= 0.0 {
        Some(variance.sqrt())
    } else {
        None
    }
}

/// Per-bar Sharpe ratio with risk-free rate zero: `mean / std_dev`.
///
/// `None` for fewer than two bars, zero volatility (constant series,
/// including all-flat), or non-finite input. Zero volatility is
/// reported as undefined, never as an infinite or perfect ratio.
pub fn sharpe_per_bar(returns: &[f64]) -> Option<f64> {
    let mean = mean_per_bar(returns)?;
    let std_dev = std_dev_per_bar(returns)?;
    if std_dev <= 0.0 {
        return None;
    }
    let ratio = (mean - RISK_FREE_PER_BAR) / std_dev;
    if ratio.is_finite() {
        Some(ratio)
    } else {
        None
    }
}

/// Annualised Sharpe ratio: per-bar ratio times `sqrt(35040)`.
///
/// Uses the stated assumptions (96 bars/day, 365 days/year,
/// risk-free rate zero). `None` exactly when [`sharpe_per_bar`] is.
pub fn annualised_sharpe(returns: &[f64]) -> Option<f64> {
    let ratio = sharpe_per_bar(returns)? * annualisation_factor();
    if ratio.is_finite() {
        Some(ratio)
    } else {
        None
    }
}

/// Approximate standard error of the annualised Sharpe estimate.
///
/// Uses the iid-normal approximation `Var(per-bar SR) ~=
/// (1 + 0.5 * SR^2) / n`, scaled by `BARS_PER_YEAR` for the
/// annualised ratio. It is a rough noise gauge only: autocorrelation,
/// fat tails, and parameter selection across walk-forward folds all
/// make the true uncertainty larger than this figure.
pub fn annualised_sharpe_std_error(returns: &[f64]) -> Option<f64> {
    let per_bar = sharpe_per_bar(returns)?;
    let variance = BARS_PER_YEAR as f64 * (1.0 + 0.5 * per_bar * per_bar) / returns.len() as f64;
    if variance.is_finite() && variance >= 0.0 {
        Some(variance.sqrt())
    } else {
        None
    }
}

/// Full annualised-Sharpe report with its assumptions attached.
#[derive(Debug, Clone, PartialEq)]
pub struct AnnualisedSharpeReport {
    /// Number of per-bar returns supplied, flat bars included.
    pub bars: usize,
    /// Calendar days covered: `bars / 96`.
    pub days_covered: f64,
    /// Years covered: `bars / 35040`.
    pub years_covered: f64,
    /// Mean per-bar return (`None` for empty/non-finite input).
    pub mean_per_bar: Option<f64>,
    /// Sample standard deviation per bar (`None` if undefined).
    pub std_dev_per_bar: Option<f64>,
    /// Per-bar Sharpe ratio at risk-free rate zero.
    pub sharpe_per_bar: Option<f64>,
    /// Annualised Sharpe ratio, `sharpe_per_bar * sqrt(35040)`.
    pub annualised_sharpe: Option<f64>,
    /// Approximate standard error of `annualised_sharpe`.
    pub annualised_std_error: Option<f64>,
    /// Bars-per-day assumption used (always 96 in this module).
    pub bars_per_day: usize,
    /// Days-per-year assumption used (always 365 in this module).
    pub days_per_year: usize,
    /// Risk-free-per-bar assumption used (always 0.0 here).
    pub risk_free_per_bar: f64,
}

/// Builds an [`AnnualisedSharpeReport`] for net per-bar `returns`.
///
/// Never panics and never fabricates a ratio: undefined quantities
/// are `None`, while the assumption fields are always populated so a
/// reader can see exactly how any present figure was annualised.
pub fn annualised_sharpe_report(returns: &[f64]) -> AnnualisedSharpeReport {
    AnnualisedSharpeReport {
        bars: returns.len(),
        days_covered: returns.len() as f64 / BARS_PER_DAY as f64,
        years_covered: returns.len() as f64 / BARS_PER_YEAR as f64,
        mean_per_bar: mean_per_bar(returns),
        std_dev_per_bar: std_dev_per_bar(returns),
        sharpe_per_bar: sharpe_per_bar(returns),
        annualised_sharpe: annualised_sharpe(returns),
        annualised_std_error: annualised_sharpe_std_error(returns),
        bars_per_day: BARS_PER_DAY,
        days_per_year: DAYS_PER_YEAR,
        risk_free_per_bar: RISK_FREE_PER_BAR,
    }
}

/// One-line rendering of a report, assumptions included.
///
/// Undefined ratios render as `n/a` rather than `0`, so a missing
/// ratio can never be misread as a measured zero.
pub fn render_report(report: &AnnualisedSharpeReport) -> String {
    let annualised = match report.annualised_sharpe {
        Some(value) => format!("{value:.4}"),
        None => "n/a".to_string(),
    };
    let std_error = match report.annualised_std_error {
        Some(value) => format!("{value:.4}"),
        None => "n/a".to_string(),
    };
    format!(
        "annualised Sharpe {annualised} (+/- {std_error} approx SE) over {} bars \
         ({:.2} days); {}",
        report.bars,
        report.days_covered,
        assumption_statement()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn assumptions_are_the_stated_step5_values() {
        assert_eq!(BARS_PER_DAY, 96);
        assert_eq!(DAYS_PER_YEAR, 365);
        assert_eq!(BARS_PER_YEAR, 35_040);
        assert_close(RISK_FREE_PER_BAR, 0.0);
        assert_close(annualisation_factor(), 35_040.0_f64.sqrt());
        assert!((annualisation_factor() - 187.190).abs() < 0.001);
        let statement = assumption_statement();
        assert!(statement.contains("96 bars/day"));
        assert!(statement.contains("365 days/year"));
        assert!(statement.contains("risk-free rate = 0"));
    }

    #[test]
    fn known_series_matches_hand_computation() {
        // Mean 0.01; deviations +-0.01; sample variance 0.0004 / 3.
        let returns = [0.02, 0.0, 0.02, 0.0];
        let expected_std = (0.0004_f64 / 3.0).sqrt();
        assert_close(mean_per_bar(&returns).expect("mean"), 0.01);
        assert_close(std_dev_per_bar(&returns).expect("std"), expected_std);
        let per_bar = sharpe_per_bar(&returns).expect("per-bar sharpe");
        assert_close(per_bar, 0.01 / expected_std);
        assert_close(per_bar, 0.866_025_403_784_438_7);
        let annualised = annualised_sharpe(&returns).expect("annualised");
        assert_close(annualised, per_bar * 35_040.0_f64.sqrt());
    }

    #[test]
    fn zero_mean_and_negative_mean_keep_their_sign() {
        let flat_mean = [0.01, -0.01, 0.01, -0.01];
        assert_close(sharpe_per_bar(&flat_mean).expect("sharpe"), 0.0);
        assert_close(annualised_sharpe(&flat_mean).expect("annualised"), 0.0);
        let losing = [-0.02, 0.0, -0.02, 0.0];
        assert!(annualised_sharpe(&losing).expect("annualised") < 0.0);
    }

    #[test]
    fn degenerate_inputs_are_undefined_not_zero_or_infinite() {
        assert!(annualised_sharpe(&[]).is_none());
        assert!(annualised_sharpe(&[0.01]).is_none());
        // All-flat and constant-gain series have zero volatility.
        assert!(annualised_sharpe(&[0.0, 0.0, 0.0]).is_none());
        assert!(annualised_sharpe(&[0.01, 0.01, 0.01]).is_none());
        assert!(annualised_sharpe(&[0.01, f64::NAN, 0.02]).is_none());
        assert!(annualised_sharpe(&[0.01, f64::INFINITY]).is_none());
        assert_close(std_dev_per_bar(&[0.0, 0.0]).expect("std"), 0.0);
    }

    #[test]
    fn returns_from_equity_round_trips_simple_steps() {
        let returns = returns_from_equity(&[100.0, 110.0, 99.0]).expect("returns");
        assert_eq!(returns.len(), 2);
        assert_close(returns[0], 0.1);
        assert_close(returns[1], -0.1);
        assert!(returns_from_equity(&[100.0]).is_none());
        assert!(returns_from_equity(&[100.0, 0.0]).is_none());
        assert!(returns_from_equity(&[100.0, -5.0]).is_none());
        assert!(returns_from_equity(&[100.0, f64::NAN]).is_none());
    }

    #[test]
    fn report_carries_coverage_and_assumptions() {
        // One full year of alternating bars: 35,040 observations.
        let mut returns = Vec::with_capacity(BARS_PER_YEAR);
        for index in 0..BARS_PER_YEAR {
            returns.push(if index % 2 == 0 { 0.002 } else { -0.001 });
        }
        let report = annualised_sharpe_report(&returns);
        assert_eq!(report.bars, 35_040);
        assert_close(report.days_covered, 365.0);
        assert_close(report.years_covered, 1.0);
        assert_eq!(report.bars_per_day, 96);
        assert_eq!(report.days_per_year, 365);
        assert_close(report.risk_free_per_bar, 0.0);
        assert!(report.annualised_sharpe.expect("annualised") > 0.0);
        assert!(report.annualised_std_error.expect("std error") > 0.0);
        let line = render_report(&report);
        assert!(line.contains("35040 bars"));
        assert!(line.contains("risk-free rate = 0"));
    }

    #[test]
    fn std_error_shrinks_with_more_bars_and_undefined_renders_na() {
        let short = [0.02, 0.0, 0.02, 0.0];
        let mut long = Vec::new();
        for _ in 0..250 {
            long.extend_from_slice(&short);
        }
        let short_se = annualised_sharpe_std_error(&short).expect("short se");
        let long_se = annualised_sharpe_std_error(&long).expect("long se");
        assert!(long_se < short_se);
        // Same repeating pattern: annualised ratio itself is stable
        // up to the Bessel correction, which vanishes as n grows.
        let short_sr = annualised_sharpe(&short).expect("short sr");
        let long_sr = annualised_sharpe(&long).expect("long sr");
        assert!((long_sr - short_sr).abs() / short_sr < 0.2);

        let empty = annualised_sharpe_report(&[]);
        assert_eq!(empty.bars, 0);
        assert!(empty.annualised_sharpe.is_none());
        assert!(render_report(&empty).contains("n/a"));
    }

    #[test]
    fn flat_bars_are_counted_not_dropped() {
        let with_flat = [0.02, 0.0, 0.0, 0.0, -0.01, 0.0];
        let report = annualised_sharpe_report(&with_flat);
        assert_eq!(report.bars, 6);
        assert_close(report.mean_per_bar.expect("mean"), 0.01 / 6.0);
        // Dropping the flat bars would give a different mean; the
        // module never does that silently.
        let trade_only_mean = mean_per_bar(&[0.02, -0.01]).expect("mean");
        assert!((trade_only_mean - report.mean_per_bar.expect("mean")).abs() > EPS);
    }
}
