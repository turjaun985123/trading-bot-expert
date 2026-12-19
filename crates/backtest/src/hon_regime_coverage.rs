//! Regime coverage summary from monthly returns.
//!
//! A walk-forward result over the recorded 12-month BTCUSDT window
//! (2025-12-01..2026-11-30) is only as broad as the conditions that
//! window contained. Each calendar month is classified from its
//! return as up, down, or range-bound, and the counts are reported
//! before any strategy verdict is read.
//!
//! Classification is crude and descriptive: up above the range
//! threshold, down below its negative, range in between (boundaries
//! inclusive). Monthly closes hide intra-month swings, so this
//! complements, never replaces, EMA-slope/ADX/ATR regime measures.
//! Coverage is not evidence of an edge, and a missing regime means
//! strategies are untested there. No profitability claim is made.

use std::fmt;

/// Default range-band half-width: months within +/-2% are
/// range-bound. The threshold used is stored in every report so
/// counts from different thresholds are never silently compared.
pub const DEFAULT_RANGE_THRESHOLD: f64 = 0.02;

/// Months in a full year; the recorded Step 5 window spans exactly
/// this many months, so coverage below it is a partial window.
pub const FULL_YEAR_MONTHS: usize = 12;

/// Market regime of one calendar month, from its monthly return.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MonthRegime {
    /// Monthly return strictly above the range threshold.
    Up,
    /// Monthly return strictly below the negative range threshold.
    Down,
    /// Monthly return within the inclusive range band.
    Range,
}

impl MonthRegime {
    /// All regimes, in report order (up, down, range).
    pub const ALL: [MonthRegime; 3] = [MonthRegime::Up, MonthRegime::Down, MonthRegime::Range];

    /// Lowercase label: `"up"`, `"down"`, or `"range"`.
    pub const fn as_str(&self) -> &'static str {
        match self {
            MonthRegime::Up => "up",
            MonthRegime::Down => "down",
            MonthRegime::Range => "range",
        }
    }
}

impl fmt::Display for MonthRegime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One calendar month's return, with its label kept attached so
/// regime counts can be traced back to named months.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabeledMonth {
    /// Calendar year, e.g. `2026`.
    pub year: i32,
    /// Calendar month, `1..=12`.
    pub month: u32,
    /// Monthly return fraction (`0.05` = +5% over the month).
    pub return_frac: f64,
}

impl LabeledMonth {
    /// Label in `YYYY-MM` form, e.g. `2026-01`.
    pub fn label(&self) -> String {
        format!("{:04}-{:02}", self.year, self.month)
    }

    /// This month's regime under `threshold`, or `None` when the
    /// return or threshold is invalid (see [`classify_month`]).
    pub fn regime(&self, threshold: f64) -> Option<MonthRegime> {
        classify_month(self.return_frac, threshold)
    }

    fn is_valid(&self) -> bool {
        (1..=9999).contains(&self.year) && (1..=12).contains(&self.month)
    }
}

/// Regime counts and context for a set of monthly returns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegimeCoverage {
    /// Total months classified.
    pub total_months: usize,
    /// Months classified [`MonthRegime::Up`].
    pub up_months: usize,
    /// Months classified [`MonthRegime::Down`].
    pub down_months: usize,
    /// Months classified [`MonthRegime::Range`].
    pub range_months: usize,
    /// Range-band half-width the counts were produced with.
    pub range_threshold: f64,
    /// Largest single monthly return in the window.
    pub best_month_return: f64,
    /// Smallest (most negative) single monthly return.
    pub worst_month_return: f64,
    /// Arithmetic mean monthly return (descriptive only).
    pub mean_monthly_return: f64,
    /// Compounded window return, `prod(1 + r) - 1`.
    pub compounded_return: f64,
}

impl RegimeCoverage {
    /// Count of months in `regime`.
    pub fn count(&self, regime: MonthRegime) -> usize {
        match regime {
            MonthRegime::Up => self.up_months,
            MonthRegime::Down => self.down_months,
            MonthRegime::Range => self.range_months,
        }
    }

    /// Share of months in `regime`, in `[0.0, 1.0]`; `0.0` when
    /// the report holds no months.
    pub fn share(&self, regime: MonthRegime) -> f64 {
        if self.total_months == 0 {
            0.0
        } else {
            self.count(regime) as f64 / self.total_months as f64
        }
    }

    /// Whether at least one month fell in `regime`.
    pub fn has_regime(&self, regime: MonthRegime) -> bool {
        self.count(regime) > 0
    }

    /// Whether all three regimes appear at least once. Necessary
    /// for a broad window, never sufficient for a strategy claim.
    pub fn covers_all_regimes(&self) -> bool {
        MonthRegime::ALL
            .iter()
            .all(|&regime| self.has_regime(regime))
    }

    /// Regimes with zero months, in report order. A strategy result
    /// over this window is untested in each regime listed here.
    pub fn missing_regimes(&self) -> Vec<MonthRegime> {
        MonthRegime::ALL
            .iter()
            .copied()
            .filter(|&regime| !self.has_regime(regime))
            .collect()
    }

    /// Honest caveats for this window: missing regimes, regimes
    /// represented by a single month, and windows shorter than a
    /// full year. Empty only for a full-year-or-longer window with
    /// at least two months in every regime.
    pub fn coverage_notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.total_months < FULL_YEAR_MONTHS {
            notes.push(format!(
                "only {} months: shorter than a full year, regime counts are partial",
                self.total_months,
            ));
        }
        for regime in MonthRegime::ALL {
            match self.count(regime) {
                0 => notes.push(format!(
                    "no {regime} months: strategies are untested in {regime} conditions"
                )),
                1 => notes.push(format!(
                    "only 1 {regime} month: {regime} coverage rests on a single month"
                )),
                _ => {}
            }
        }
        notes
    }

    /// One-line summary, e.g.
    /// `regime coverage: 12 months, 5 up / 4 down / 3 range (band +/-2.00%)`.
    pub fn summary_line(&self) -> String {
        format!(
            "regime coverage: {} months, {} up / {} down / {} range (band +/-{:.2}%)",
            self.total_months,
            self.up_months,
            self.down_months,
            self.range_months,
            self.range_threshold * 100.0,
        )
    }
}

/// Labeled variant: the same counts plus which named months fell in
/// each regime, so a reader can check the classification by eye.
#[derive(Debug, Clone, PartialEq)]
pub struct LabeledRegimeCoverage {
    /// Counts and context, as from [`summarize_regime_coverage`].
    pub coverage: RegimeCoverage,
    /// `YYYY-MM` labels of up months, chronological.
    pub up_labels: Vec<String>,
    /// `YYYY-MM` labels of down months, chronological.
    pub down_labels: Vec<String>,
    /// `YYYY-MM` labels of range months, chronological.
    pub range_labels: Vec<String>,
}

impl LabeledRegimeCoverage {
    /// Labels of the months in `regime`, chronological.
    pub fn labels(&self, regime: MonthRegime) -> &[String] {
        match regime {
            MonthRegime::Up => &self.up_labels,
            MonthRegime::Down => &self.down_labels,
            MonthRegime::Range => &self.range_labels,
        }
    }
}

fn valid_threshold(threshold: f64) -> bool {
    threshold.is_finite() && (0.0..1.0).contains(&threshold)
}

fn valid_return(return_frac: f64) -> bool {
    // A long-only spot month cannot lose more than 100%; below that
    // the input is bad data, not a regime.
    return_frac.is_finite() && return_frac >= -1.0
}

/// Classifies one monthly return under a range-band `threshold`.
///
/// Returns `None` for a non-finite return, a return below `-1.0`,
/// or a threshold outside `[0.0, 1.0)`. A return exactly at
/// `+threshold` or `-threshold` is [`MonthRegime::Range`]: the band
/// is inclusive, so boundary months are not counted as trends.
pub fn classify_month(return_frac: f64, threshold: f64) -> Option<MonthRegime> {
    if !valid_return(return_frac) || !valid_threshold(threshold) {
        return None;
    }
    if return_frac > threshold {
        Some(MonthRegime::Up)
    } else if return_frac < -threshold {
        Some(MonthRegime::Down)
    } else {
        Some(MonthRegime::Range)
    }
}

/// Summarizes regime coverage over monthly return fractions, in
/// chronological order.
///
/// Returns `None` for an empty slice, any invalid return, an
/// invalid threshold, or overflow while compounding.
pub fn summarize_regime_coverage(
    monthly_returns: &[f64],
    threshold: f64,
) -> Option<RegimeCoverage> {
    if monthly_returns.is_empty() || !valid_threshold(threshold) {
        return None;
    }
    let mut coverage = RegimeCoverage {
        total_months: monthly_returns.len(),
        up_months: 0,
        down_months: 0,
        range_months: 0,
        range_threshold: threshold,
        best_month_return: f64::NEG_INFINITY,
        worst_month_return: f64::INFINITY,
        mean_monthly_return: 0.0,
        compounded_return: 0.0,
    };
    let mut sum = 0.0_f64;
    let mut growth = 1.0_f64;
    for &return_frac in monthly_returns {
        let regime = classify_month(return_frac, threshold)?;
        match regime {
            MonthRegime::Up => coverage.up_months += 1,
            MonthRegime::Down => coverage.down_months += 1,
            MonthRegime::Range => coverage.range_months += 1,
        }
        coverage.best_month_return = coverage.best_month_return.max(return_frac);
        coverage.worst_month_return = coverage.worst_month_return.min(return_frac);
        sum += return_frac;
        growth *= 1.0 + return_frac;
        if !sum.is_finite() || !growth.is_finite() {
            return None;
        }
    }
    coverage.mean_monthly_return = sum / monthly_returns.len() as f64;
    coverage.compounded_return = growth - 1.0;
    Some(coverage)
}

/// Labeled variant of [`summarize_regime_coverage`].
///
/// Months must be valid calendar labels in strictly increasing
/// chronological order; duplicates or out-of-order months return
/// `None` rather than being silently re-sorted, since a mislabeled
/// month would corrupt the coverage story.
pub fn summarize_labeled_months(
    months: &[LabeledMonth],
    threshold: f64,
) -> Option<LabeledRegimeCoverage> {
    if months.is_empty() || !valid_threshold(threshold) {
        return None;
    }
    let mut previous: Option<(i32, u32)> = None;
    let mut returns = Vec::with_capacity(months.len());
    let (mut up_labels, mut down_labels, mut range_labels) = (Vec::new(), Vec::new(), Vec::new());
    for month in months {
        if !month.is_valid() {
            return None;
        }
        let key = (month.year, month.month);
        if previous.is_some_and(|prev| key <= prev) {
            return None;
        }
        previous = Some(key);
        match month.regime(threshold)? {
            MonthRegime::Up => up_labels.push(month.label()),
            MonthRegime::Down => down_labels.push(month.label()),
            MonthRegime::Range => range_labels.push(month.label()),
        }
        returns.push(month.return_frac);
    }
    Some(LabeledRegimeCoverage {
        coverage: summarize_regime_coverage(&returns, threshold)?,
        up_labels,
        down_labels,
        range_labels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lm(year: i32, month: u32, return_frac: f64) -> LabeledMonth {
        LabeledMonth {
            year,
            month,
            return_frac,
        }
    }

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn classification_boundaries_are_range() {
        assert_eq!(classify_month(0.021, 0.02), Some(MonthRegime::Up));
        assert_eq!(classify_month(-0.021, 0.02), Some(MonthRegime::Down));
        assert_eq!(classify_month(0.02, 0.02), Some(MonthRegime::Range));
        assert_eq!(classify_month(-0.02, 0.02), Some(MonthRegime::Range));
        assert_eq!(classify_month(0.0, 0.0), Some(MonthRegime::Range));
        assert_eq!(classify_month(0.001, 0.0), Some(MonthRegime::Up));
    }

    #[test]
    fn counts_shares_and_context() {
        // 5 up, 4 down, 3 range under the default 2% band.
        let returns = [
            0.10, 0.05, -0.08, 0.01, -0.04, 0.03, -0.01, 0.06, -0.12, 0.0, 0.04, -0.03,
        ];
        let cov = summarize_regime_coverage(&returns, DEFAULT_RANGE_THRESHOLD).unwrap();
        assert_eq!(cov.total_months, 12);
        assert_eq!(cov.up_months, 5);
        assert_eq!(cov.down_months, 4);
        assert_eq!(cov.range_months, 3);
        approx(cov.share(MonthRegime::Up), 5.0 / 12.0);
        approx(cov.best_month_return, 0.10);
        approx(cov.worst_month_return, -0.12);
        let expected_growth: f64 = returns.iter().map(|r| 1.0 + r).product();
        approx(cov.compounded_return, expected_growth - 1.0);
        assert!(cov.covers_all_regimes());
        assert!(cov.missing_regimes().is_empty());
        assert!(cov.coverage_notes().is_empty());
        assert!(cov.summary_line().contains("5 up / 4 down / 3 range"));
    }

    #[test]
    fn missing_and_thin_regimes_are_flagged() {
        // All-up short window: down and range untested.
        let cov = summarize_regime_coverage(&[0.05, 0.06, 0.04], 0.02).unwrap();
        assert!(!cov.covers_all_regimes());
        assert_eq!(
            cov.missing_regimes(),
            vec![MonthRegime::Down, MonthRegime::Range]
        );
        let notes = cov.coverage_notes();
        assert_eq!(notes.len(), 3);
        assert!(notes.iter().any(|n| n.contains("no down months")));
        assert!(notes.iter().any(|n| n.contains("full year")));

        // One down month in a full year is thin, not missing.
        let mut returns = vec![0.05; 11];
        returns.push(-0.05);
        let cov = summarize_regime_coverage(&returns, 0.02).unwrap();
        assert!(cov
            .coverage_notes()
            .iter()
            .any(|n| n.contains("only 1 down month")));
    }

    #[test]
    fn invalid_inputs_return_none() {
        assert!(summarize_regime_coverage(&[], 0.02).is_none());
        assert!(summarize_regime_coverage(&[f64::NAN], 0.02).is_none());
        assert!(summarize_regime_coverage(&[f64::INFINITY], 0.02).is_none());
        assert!(summarize_regime_coverage(&[-1.5], 0.02).is_none());
        assert!(summarize_regime_coverage(&[0.05], -0.01).is_none());
        assert!(summarize_regime_coverage(&[0.05], 1.0).is_none());
        assert!(classify_month(0.05, f64::NAN).is_none());
        // A total-loss month is valid data, classified down.
        assert_eq!(classify_month(-1.0, 0.02), Some(MonthRegime::Down));
    }

    #[test]
    fn labeled_months_group_and_validate_order() {
        let months = [lm(2025, 12, 0.05), lm(2026, 1, -0.06), lm(2026, 2, 0.01)];
        let labeled = summarize_labeled_months(&months, 0.02).unwrap();
        assert_eq!(labeled.coverage.total_months, 3);
        assert_eq!(labeled.labels(MonthRegime::Up), ["2025-12"]);
        assert_eq!(labeled.labels(MonthRegime::Down), ["2026-01"]);
        assert_eq!(labeled.labels(MonthRegime::Range), ["2026-02"]);
        assert_eq!(months[0].label(), "2025-12");

        let duplicate = [months[0], months[0]];
        assert!(summarize_labeled_months(&duplicate, 0.02).is_none());
        let reversed = [months[1], months[0]];
        assert!(summarize_labeled_months(&reversed, 0.02).is_none());
        let bad_month = [lm(2026, 13, 0.01)];
        assert!(summarize_labeled_months(&bad_month, 0.02).is_none());
    }

    #[test]
    fn wider_band_moves_months_into_range() {
        let returns = [0.03, -0.03, 0.08];
        let narrow = summarize_regime_coverage(&returns, 0.02).unwrap();
        assert_eq!(narrow.range_months, 0);
        let wide = summarize_regime_coverage(&returns, 0.05).unwrap();
        assert_eq!(wide.range_months, 2);
        assert_eq!(wide.up_months, 1);
        approx(wide.range_threshold, 0.05);
    }
}
