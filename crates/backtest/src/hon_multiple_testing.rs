//! Multiple-testing bias helpers for the Step 5 strategy comparison.
//!
//! Step 5 searches parameter grids: MA crossover (15 pairs), RSI
//! mean-reversion (12 combinations) and RSI plus a regime filter (36),
//! 63 combinations in total, plus a buy-and-hold benchmark that is not
//! selected from a grid. Picking the best of many combinations inflates
//! the winner's apparent performance even when every combination is pure
//! noise: the maximum of many noisy estimates is biased upward.
//!
//! Selecting parameters on the training window only, then scoring once
//! on the following test window (walk-forward), removes the crudest form
//! of this bias inside a fold. It does not remove it entirely: choosing
//! which family, grid or cost assumption to highlight *after* seeing
//! out-of-sample results is itself a selection over many comparisons.
//!
//! This module quantifies that inflation in textbook terms (Bonferroni
//! and Sidak thresholds, false-positive probability, expected maximum
//! of independent standard-normal estimates). These are honesty
//! yardsticks, not proof of an edge: grid neighbours are strongly
//! correlated, so the nominal count overstates the number of independent
//! tests and Bonferroni is conservative. Nothing here claims any
//! strategy is profitable; a strategy still passes only if its
//! out-of-sample compounded return is positive after costs.

/// MA grid: fast `[5, 9, 12, 21]` x slow `[21, 30, 50, 100]`, `fast < slow`.
pub const MA_GRID_SIZE: usize = 15;

/// RSI grid: period `[7, 14]` x buy-below `[25, 30, 35]` x exit `[50, 60]`.
/// The 300 bps stop-loss and 96-bar max-hold exits are fixed, not gridded.
pub const RSI_GRID_SIZE: usize = 12;

/// RSI + regime grid: the 12 RSI combinations x 3 regime filters
/// (EMA200 slope, ADX14 ranging, ATR14 volatility gate).
pub const RSI_REGIME_GRID_SIZE: usize = 36;

/// Total gridded combinations across families. Buy-and-hold is a
/// benchmark, not a grid member, so it is not counted.
pub const TOTAL_GRID_SIZE: usize = MA_GRID_SIZE + RSI_GRID_SIZE + RSI_REGIME_GRID_SIZE;

/// Walk-forward folds (train 30d / test 7d / step 7d). Folds share
/// overlapping training data, so they are not independent repetitions
/// and must not be multiplied into the test count as if they were.
pub const WALK_FORWARD_FOLDS: usize = 47;

/// A strategy family whose parameters are selected from a grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrategyFamily {
    /// MA crossover grid (15 pairs).
    MaCrossover,
    /// RSI mean-reversion grid (12 combinations).
    RsiMeanReversion,
    /// RSI plus regime filter grid (36 combinations).
    RsiRegimeFiltered,
    /// All families (63): the relevant count when the "best family"
    /// itself is chosen after seeing results.
    AllFamilies,
}

impl StrategyFamily {
    /// Number of parameter combinations searched for this family.
    pub fn grid_size(self) -> usize {
        match self {
            StrategyFamily::MaCrossover => MA_GRID_SIZE,
            StrategyFamily::RsiMeanReversion => RSI_GRID_SIZE,
            StrategyFamily::RsiRegimeFiltered => RSI_REGIME_GRID_SIZE,
            StrategyFamily::AllFamilies => TOTAL_GRID_SIZE,
        }
    }

    /// Short human-readable label for reports.
    pub fn label(self) -> &'static str {
        match self {
            StrategyFamily::MaCrossover => "MA crossover",
            StrategyFamily::RsiMeanReversion => "RSI mean-reversion",
            StrategyFamily::RsiRegimeFiltered => "RSI + regime filter",
            StrategyFamily::AllFamilies => "all families",
        }
    }
}

/// Whether `alpha` is a usable probability level in (0, 1).
fn valid_alpha(alpha: f64) -> bool {
    alpha.is_finite() && alpha > 0.0 && alpha < 1.0
}

/// Bonferroni per-test level: `family_alpha / tests`. Testing each of
/// `tests` combinations at this level keeps the probability of at least
/// one false positive at or below `family_alpha` regardless of
/// correlation (conservative when tests are correlated, as grid
/// neighbours are). `None` for invalid alpha or `tests == 0`.
pub fn bonferroni_alpha(family_alpha: f64, tests: usize) -> Option<f64> {
    if !valid_alpha(family_alpha) || tests == 0 {
        return None;
    }
    Some(family_alpha / tests as f64)
}

/// Sidak per-test level: `1 - (1 - family_alpha)^(1 / tests)`. Exact for
/// independent tests, slightly less strict than Bonferroni. Grid
/// neighbours are not independent, so treat this as a lower bound on
/// strictness, not a licence. `None` for invalid alpha or zero tests.
pub fn sidak_alpha(family_alpha: f64, tests: usize) -> Option<f64> {
    if !valid_alpha(family_alpha) || tests == 0 {
        return None;
    }
    Some(1.0 - (1.0 - family_alpha).powf(1.0 / tests as f64))
}

/// Probability of at least one false positive when `tests` independent
/// null combinations are each tested at `per_test_alpha`:
/// `1 - (1 - per_test_alpha)^tests`. At the naive 0.05 level over the
/// full 63-combination grid this is about 0.96: a "significant" winner
/// is almost guaranteed by chance alone. Correlation lowers the true
/// value, but nowhere near back to 0.05. `None` on invalid inputs.
pub fn prob_at_least_one_false_positive(per_test_alpha: f64, tests: usize) -> Option<f64> {
    if !valid_alpha(per_test_alpha) || tests == 0 {
        return None;
    }
    Some(1.0 - (1.0 - per_test_alpha).powi(tests as i32))
}

/// Whether `p_value` clears the Bonferroni threshold for `tests`
/// comparisons at family level `family_alpha`. Invalid inputs (p-value
/// outside `[0, 1]`, bad alpha, zero tests) are never significant.
pub fn is_significant_bonferroni(p_value: f64, family_alpha: f64, tests: usize) -> bool {
    if !p_value.is_finite() || !(0.0..=1.0).contains(&p_value) {
        return false;
    }
    match bonferroni_alpha(family_alpha, tests) {
        Some(threshold) => p_value <= threshold,
        None => false,
    }
}

/// Inverse standard-normal CDF (probit), Acklam's rational approximation.
/// Accurate to roughly 1e-4 over the range used here, plenty for
/// threshold yardsticks. `None` unless `p` is finite and in (0, 1).
pub fn norm_ppf(p: f64) -> Option<f64> {
    if !valid_alpha(p) {
        return None;
    }
    // Acklam coefficients, truncated well inside the accuracy needed here.
    let a = [
        -39.69683029,
        220.94609842,
        -275.92851045,
        138.35775187,
        -30.66479807,
        2.50662828,
    ];
    let b = [
        -54.47609880,
        161.58583686,
        -155.69897960,
        66.80131189,
        -13.28068155,
    ];
    let c = [
        -0.00778489,
        -0.32239646,
        -2.40075828,
        -2.54973254,
        4.37466414,
        2.93816398,
    ];
    let d = [0.00778470, 0.32246713, 2.44513414, 3.75440866];
    let p_low = 0.02425;
    let value = if p < p_low {
        let q = (-2.0 * p.ln()).sqrt();
        (((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5])
            / ((((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1.0)
    } else if p <= 1.0 - p_low {
        let q = p - 0.5;
        let r = q * q;
        (((((a[0] * r + a[1]) * r + a[2]) * r + a[3]) * r + a[4]) * r + a[5]) * q
            / (((((b[0] * r + b[1]) * r + b[2]) * r + b[3]) * r + b[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5])
            / ((((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1.0)
    };
    Some(value)
}

/// Bonferroni-corrected z threshold a single combination must exceed at
/// family level `family_alpha` across `tests` comparisons. For the full
/// 63-combination grid at alpha 0.05, two-sided, about 3.35 instead of
/// the naive 1.96. `None` on invalid inputs.
pub fn bonferroni_z_threshold(family_alpha: f64, tests: usize, two_sided: bool) -> Option<f64> {
    let per_test = bonferroni_alpha(family_alpha, tests)?;
    let tail = if two_sided { per_test / 2.0 } else { per_test };
    norm_ppf(1.0 - tail)
}

/// Expected maximum of `tests` independent standard-normal estimates
/// (Blom approximation `Phi^-1((n - 0.375) / (n + 0.25))`): the
/// selection bias in standard-error units. With no real edge anywhere
/// in the grid, the best of 63 still sits about 2.3 standard errors
/// above zero on average; one test gives 0. Correlated combinations
/// inflate less, so this is an upper-bound yardstick, not exact.
pub fn expected_max_z(tests: usize) -> Option<f64> {
    if tests == 0 {
        return None;
    }
    let n = tests as f64;
    norm_ppf((n - 0.375) / (n + 0.25))
}

/// Expected best-of-grid inflation in the estimate's own units:
/// `std_err * expected_max_z(tests)`. `None` for zero tests or a
/// negative/non-finite `std_err`.
pub fn expected_best_inflation(std_err: f64, tests: usize) -> Option<f64> {
    if !std_err.is_finite() || std_err < 0.0 {
        return None;
    }
    Some(std_err * expected_max_z(tests)?)
}

/// Best-of-grid estimate minus expected selection inflation. A crude
/// haircut for asking "does the winner still look positive after paying
/// for having searched the grid?" Not a substitute for the walk-forward
/// out-of-sample result; a positive value is not evidence of profit.
pub fn haircut_best_estimate(best: f64, std_err: f64, tests: usize) -> Option<f64> {
    if !best.is_finite() {
        return None;
    }
    Some(best - expected_best_inflation(std_err, tests)?)
}

/// Heuristic effective number of independent tests at average pairwise
/// correlation: `1 + (tests - 1) * (1 - correlation)`. Correlation 0
/// gives `tests`, 1 gives 1. An interpolation for sensitivity discussion
/// only, not a theorem: honest reports quote the nominal grid size and
/// note the caveat rather than silently shrinking the count.
pub fn effective_tests(tests: usize, avg_correlation: f64) -> Option<f64> {
    if tests == 0 || !avg_correlation.is_finite() || !(0.0..=1.0).contains(&avg_correlation) {
        return None;
    }
    Some(1.0 + (tests as f64 - 1.0) * (1.0 - avg_correlation))
}

/// Plain-language note on best-of-grid inflation for `tests`
/// combinations, suitable for embedding in a results report.
pub fn inflation_note(tests: usize) -> String {
    match expected_max_z(tests) {
        Some(z) => format!(
            "Best of {tests} combinations: even with no real edge anywhere in \
             the grid, selection alone puts the winner about {z:.2} standard \
             errors above zero on average (independent-tests bound; correlated \
             neighbours inflate less). Parameters are selected on each training \
             window only, but choosing which family or grid to highlight after \
             seeing out-of-sample results reintroduces selection bias. The \
             winner's in-sample rank is not evidence of profitability."
        ),
        None => "No combinations searched; no selection inflation to report.".to_string(),
    }
}

/// A compact multiple-testing summary for one grid search.
#[derive(Debug, Clone, PartialEq)]
pub struct MultipleTestingReport {
    /// Number of combinations searched.
    pub tests: usize,
    /// Family-wise significance level the thresholds protect.
    pub family_alpha: f64,
    /// Bonferroni per-test alpha.
    pub bonferroni_alpha: f64,
    /// Sidak per-test alpha (independent-tests reference).
    pub sidak_alpha: f64,
    /// Two-sided Bonferroni z threshold a winner must exceed.
    pub bonferroni_z: f64,
    /// Expected best-of-grid inflation in standard-error units.
    pub expected_max_z: f64,
    /// False-positive probability if every combination were naively
    /// tested at `family_alpha` with no correction.
    pub naive_false_positive_prob: f64,
}

impl MultipleTestingReport {
    /// One-paragraph honest summary, including the limits.
    pub fn summary(&self) -> String {
        format!(
            "{} combinations searched at family alpha {:.3}: per-test alpha \
             must be <= {:.6} (Bonferroni) rather than {:.3}, i.e. |z| >= {:.2} \
             two-sided; uncorrected testing would produce at least one false \
             positive with probability about {:.3} under independence. \
             Expected best-of-grid inflation is about {:.2} standard errors. \
             Neighbouring combinations are correlated, so these thresholds are \
             conservative bounds, not exact corrections, and clearing them is \
             not by itself evidence of a profitable strategy.",
            self.tests,
            self.family_alpha,
            self.bonferroni_alpha,
            self.family_alpha,
            self.bonferroni_z,
            self.naive_false_positive_prob,
            self.expected_max_z,
        )
    }
}

/// Build a [`MultipleTestingReport`] for `tests` combinations at family
/// level `family_alpha`. `None` on invalid inputs.
pub fn multiple_testing_report(family_alpha: f64, tests: usize) -> Option<MultipleTestingReport> {
    Some(MultipleTestingReport {
        tests,
        family_alpha,
        bonferroni_alpha: bonferroni_alpha(family_alpha, tests)?,
        sidak_alpha: sidak_alpha(family_alpha, tests)?,
        bonferroni_z: bonferroni_z_threshold(family_alpha, tests, true)?,
        expected_max_z: expected_max_z(tests)?,
        naive_false_positive_prob: prob_at_least_one_false_positive(family_alpha, tests)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64, eps: f64) -> bool {
        (actual - expected).abs() < eps
    }

    #[test]
    fn grid_sizes_match_step5_spec() {
        assert_eq!(StrategyFamily::MaCrossover.grid_size(), 15);
        assert_eq!(StrategyFamily::RsiMeanReversion.grid_size(), 12);
        assert_eq!(StrategyFamily::RsiRegimeFiltered.grid_size(), 36);
        assert_eq!(TOTAL_GRID_SIZE, 63);
        assert_eq!(StrategyFamily::AllFamilies.grid_size(), TOTAL_GRID_SIZE);
        assert_eq!(WALK_FORWARD_FOLDS, 47);
        assert_eq!(StrategyFamily::AllFamilies.label(), "all families");
    }

    #[test]
    fn bonferroni_divides_alpha_by_grid_size() {
        let alpha = bonferroni_alpha(0.05, TOTAL_GRID_SIZE).unwrap();
        assert!(close(alpha, 0.05 / 63.0, 1e-12));
        assert!(bonferroni_alpha(0.05, 0).is_none());
        assert!(bonferroni_alpha(0.0, 63).is_none());
        assert!(bonferroni_alpha(1.0, 63).is_none());
        assert!(bonferroni_alpha(f64::NAN, 63).is_none());
    }

    #[test]
    fn naive_testing_over_full_grid_almost_always_false_positives() {
        let prob = prob_at_least_one_false_positive(0.05, TOTAL_GRID_SIZE).unwrap();
        assert!(close(prob, 0.9605, 1e-3));
        let single = prob_at_least_one_false_positive(0.05, 1).unwrap();
        assert!(close(single, 0.05, 1e-12));
        assert!(prob_at_least_one_false_positive(0.05, 0).is_none());
    }

    #[test]
    fn sidak_is_slightly_less_strict_than_bonferroni() {
        let bonf = bonferroni_alpha(0.05, 63).unwrap();
        let sidak = sidak_alpha(0.05, 63).unwrap();
        assert!(sidak > bonf);
        assert!(close(sidak, bonf, 1e-4));
        assert!(sidak_alpha(-0.1, 63).is_none());
    }

    #[test]
    fn norm_ppf_matches_known_quantiles() {
        assert!(close(norm_ppf(0.5).unwrap(), 0.0, 1e-6));
        assert!(close(norm_ppf(0.975).unwrap(), 1.96, 1e-3));
        assert!(close(norm_ppf(0.025).unwrap(), -1.96, 1e-3));
        assert!(close(norm_ppf(0.999).unwrap(), 3.09, 1e-2));
        assert!(norm_ppf(0.0).is_none());
        assert!(norm_ppf(1.0).is_none());
    }

    #[test]
    fn bonferroni_z_threshold_exceeds_naive_threshold() {
        let corrected = bonferroni_z_threshold(0.05, TOTAL_GRID_SIZE, true).unwrap();
        assert!(corrected > 1.96);
        assert!(close(corrected, 3.35, 0.05));
        let one_sided = bonferroni_z_threshold(0.05, TOTAL_GRID_SIZE, false).unwrap();
        assert!(one_sided < corrected);
        let single = bonferroni_z_threshold(0.05, 1, true).unwrap();
        assert!(close(single, 1.96, 1e-3));
    }

    #[test]
    fn expected_max_z_grows_with_grid_size() {
        assert!(close(expected_max_z(1).unwrap(), 0.0, 1e-6));
        let ma = expected_max_z(MA_GRID_SIZE).unwrap();
        let all = expected_max_z(TOTAL_GRID_SIZE).unwrap();
        assert!(ma > 1.5 && ma < all);
        assert!(all > 2.2 && all < 2.45);
        assert!(expected_max_z(0).is_none());
    }

    #[test]
    fn haircut_subtracts_selection_inflation() {
        let inflation = expected_best_inflation(0.01, TOTAL_GRID_SIZE).unwrap();
        assert!(close(inflation, 0.0233, 1e-3));
        let haircut = haircut_best_estimate(0.05, 0.01, TOTAL_GRID_SIZE).unwrap();
        assert!(close(haircut, 0.05 - inflation, 1e-12));
        assert!(close(
            haircut_best_estimate(0.05, 0.0, 63).unwrap(),
            0.05,
            1e-12
        ));
        assert!(close(
            haircut_best_estimate(0.05, 0.01, 1).unwrap(),
            0.05,
            1e-9
        ));
        assert!(expected_best_inflation(-0.01, 63).is_none());
        assert!(haircut_best_estimate(f64::INFINITY, 0.01, 63).is_none());
    }

    #[test]
    fn significance_uses_corrected_threshold() {
        // p = 0.01 looks significant naively but not over 63 combinations.
        assert!(!is_significant_bonferroni(0.01, 0.05, TOTAL_GRID_SIZE));
        assert!(is_significant_bonferroni(0.0005, 0.05, TOTAL_GRID_SIZE));
        assert!(is_significant_bonferroni(0.01, 0.05, 1));
        assert!(!is_significant_bonferroni(-0.1, 0.05, 63));
        assert!(!is_significant_bonferroni(0.001, 0.05, 0));
    }

    #[test]
    fn effective_tests_interpolates_with_correlation() {
        assert!(close(effective_tests(63, 0.0).unwrap(), 63.0, 1e-12));
        assert!(close(effective_tests(63, 1.0).unwrap(), 1.0, 1e-12));
        let half = effective_tests(63, 0.5).unwrap();
        assert!(half > 1.0 && half < 63.0);
        assert!(effective_tests(63, 1.5).is_none());
        assert!(effective_tests(0, 0.5).is_none());
    }

    #[test]
    fn report_and_note_state_limits_plainly() {
        let report = multiple_testing_report(0.05, TOTAL_GRID_SIZE).unwrap();
        assert_eq!(report.tests, 63);
        assert!(report.bonferroni_z > 1.96);
        assert!(report.naive_false_positive_prob > 0.9);
        assert!(report.summary().contains("63 combinations"));
        assert!(report.summary().contains("not by itself evidence"));
        let note = inflation_note(TOTAL_GRID_SIZE);
        assert!(note.contains("63"));
        assert!(note.contains("not evidence of profitability"));
        assert!(multiple_testing_report(0.05, 0).is_none());
    }
}
