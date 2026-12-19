//! In-sample vs out-of-sample (OOS) gap analysis for walk-forward folds.
//!
//! Each fold selects parameters on train only, then is measured on the
//! following test window. A large positive gap (in-sample minus OOS)
//! means train-chosen parameters did not carry over to unseen data.
//! This module only measures/flags that gap; it makes no profit or
//! accuracy claim. Returns are fractions (`0.05` = +5%), net of fees
//! and slippage already applied (default 10 + 5 bps per side).

/// Warning level for one fold's in-sample vs OOS gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapWarning {
    /// Gap below the warning threshold.
    None,
    /// Gap at or above the warning threshold.
    Warning,
    /// Gap at or above the severe threshold, or a sign flip from a
    /// positive in-sample return to a negative OOS return.
    Severe,
}

/// Gap warning thresholds in fraction points (defaults 0.10 / 0.25).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GapThresholds {
    pub warn_gap: f64,
    pub severe_gap: f64,
}

impl Default for GapThresholds {
    fn default() -> Self {
        Self {
            warn_gap: 0.10,
            severe_gap: 0.25,
        }
    }
}

/// One fold's net train/test returns for the selected parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldReturns {
    pub fold_index: usize,
    pub in_sample_return: f64,
    pub oos_return: f64,
}

/// Single-fold gap: `gap = in_sample - oos`; `retention = oos / in_sample` (only when in-sample > 0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldGap {
    pub fold_index: usize,
    pub in_sample_return: f64,
    pub oos_return: f64,
    pub gap: f64,
    pub retention: Option<f64>,
    pub sign_flip: bool,
    pub warning: GapWarning,
}

/// Aggregate across folds: means, median/max gap, compounded returns (`prod(1+r)-1`), warning counts, overall level.
#[derive(Debug, Clone, PartialEq)]
pub struct GapAggregate {
    pub folds: Vec<FoldGap>,
    pub mean_in_sample: f64,
    pub mean_oos: f64,
    pub mean_gap: f64,
    pub median_gap: f64,
    pub max_gap: f64,
    pub compounded_in_sample: f64,
    pub compounded_oos: f64,
    pub compounded_gap: f64,
    pub warning_folds: usize,
    pub severe_folds: usize,
    pub sign_flip_folds: usize,
    pub overall: GapWarning,
}

/// Errors from gap assessment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapError {
    /// No folds were supplied.
    Empty,
    /// A return was NaN or infinite.
    NonFiniteReturn,
    /// A return was below -100%, impossible for a long-only account
    /// without leverage.
    ReturnBelowMinusOne,
    /// Thresholds were non-finite, negative, or out of order.
    InvalidThresholds,
}

fn validate_thresholds(thresholds: GapThresholds) -> Result<(), GapError> {
    let ok = thresholds.warn_gap.is_finite()
        && thresholds.severe_gap.is_finite()
        && thresholds.warn_gap >= 0.0
        && thresholds.severe_gap >= thresholds.warn_gap;
    if ok {
        Ok(())
    } else {
        Err(GapError::InvalidThresholds)
    }
}

fn validate_return(value: f64) -> Result<(), GapError> {
    if !value.is_finite() {
        Err(GapError::NonFiniteReturn)
    } else if value < -1.0 {
        Err(GapError::ReturnBelowMinusOne)
    } else {
        Ok(())
    }
}

/// Assess one fold's gap against `thresholds`.
///
/// A sign flip (positive in-sample, negative OOS) is always severe,
/// even if the numeric gap is small, because the selected parameters
/// changed direction on unseen data.
pub fn assess_fold(
    fold: FoldReturns,
    thresholds: GapThresholds,
) -> Result<FoldGap, GapError> {
    validate_thresholds(thresholds)?;
    validate_return(fold.in_sample_return)?;
    validate_return(fold.oos_return)?;
    let gap = fold.in_sample_return - fold.oos_return;
    let sign_flip = fold.in_sample_return > 0.0 && fold.oos_return < 0.0;
    let warning = if sign_flip || gap >= thresholds.severe_gap {
        GapWarning::Severe
    } else if gap >= thresholds.warn_gap {
        GapWarning::Warning
    } else {
        GapWarning::None
    };
    let retention = if fold.in_sample_return > 0.0 {
        Some(fold.oos_return / fold.in_sample_return)
    } else {
        None
    };
    Ok(FoldGap {
        fold_index: fold.fold_index,
        in_sample_return: fold.in_sample_return,
        oos_return: fold.oos_return,
        gap,
        retention,
        sign_flip,
        warning,
    })
}

/// Assess all folds and aggregate. Input order is preserved in
/// `GapAggregate::folds`; folds are expected in chronological order but
/// this function does not require it.
pub fn assess_all(
    folds: &[FoldReturns],
    thresholds: GapThresholds,
) -> Result<GapAggregate, GapError> {
    validate_thresholds(thresholds)?;
    if folds.is_empty() {
        return Err(GapError::Empty);
    }
    let mut assessed = Vec::with_capacity(folds.len());
    for fold in folds {
        assessed.push(assess_fold(*fold, thresholds)?);
    }
    let n = assessed.len() as f64;
    let mean_in_sample = assessed.iter().map(|f| f.in_sample_return).sum::<f64>() / n;
    let mean_oos = assessed.iter().map(|f| f.oos_return).sum::<f64>() / n;
    let mean_gap = mean_in_sample - mean_oos;

    let mut gaps: Vec<f64> = assessed.iter().map(|f| f.gap).collect();
    gaps.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = gaps.len() / 2;
    let median_gap = if gaps.len() % 2 == 1 {
        gaps[mid]
    } else {
        (gaps[mid - 1] + gaps[mid]) / 2.0
    };
    let max_gap = gaps[gaps.len() - 1];

    let compounded_in_sample =
        assessed.iter().map(|f| 1.0 + f.in_sample_return).product::<f64>() - 1.0;
    let compounded_oos =
        assessed.iter().map(|f| 1.0 + f.oos_return).product::<f64>() - 1.0;

    let warning_folds = assessed
        .iter()
        .filter(|f| f.warning == GapWarning::Warning)
        .count();
    let severe_folds = assessed
        .iter()
        .filter(|f| f.warning == GapWarning::Severe)
        .count();
    let sign_flip_folds = assessed.iter().filter(|f| f.sign_flip).count();

    let overall = if severe_folds > 0 || mean_gap >= thresholds.severe_gap {
        GapWarning::Severe
    } else if warning_folds > 0 || mean_gap >= thresholds.warn_gap {
        GapWarning::Warning
    } else {
        GapWarning::None
    };

    Ok(GapAggregate {
        folds: assessed,
        mean_in_sample,
        mean_oos,
        mean_gap,
        median_gap,
        max_gap,
        compounded_in_sample,
        compounded_oos,
        compounded_gap: compounded_in_sample - compounded_oos,
        warning_folds,
        severe_folds,
        sign_flip_folds,
        overall,
    })
}

/// One-line human summary, measured values only. Percentages are shown
/// to two decimals; the wording never claims profitability.
pub fn summary_line(aggregate: &GapAggregate) -> String {
    format!(
        "folds={} mean_in_sample={:.2}% mean_oos={:.2}% mean_gap={:.2}pp \
         median_gap={:.2}pp max_gap={:.2}pp compounded_oos={:.2}% \
         warning_folds={} severe_folds={} sign_flips={} overall={:?}",
        aggregate.folds.len(),
        aggregate.mean_in_sample * 100.0,
        aggregate.mean_oos * 100.0,
        aggregate.mean_gap * 100.0,
        aggregate.median_gap * 100.0,
        aggregate.max_gap * 100.0,
        aggregate.compounded_oos * 100.0,
        aggregate.warning_folds,
        aggregate.severe_folds,
        aggregate.sign_flip_folds,
        aggregate.overall,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(index: usize, in_sample: f64, oos: f64) -> FoldReturns {
        FoldReturns {
            fold_index: index,
            in_sample_return: in_sample,
            oos_return: oos,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn small_gap_is_no_warning() {
        let gap = assess_fold(fold(0, 0.04, 0.03), GapThresholds::default())
            .expect("valid fold");
        assert!(close(gap.gap, 0.01));
        assert_eq!(gap.warning, GapWarning::None);
        assert!(!gap.sign_flip);
        assert!(close(gap.retention.expect("positive in-sample"), 0.75));
    }

    #[test]
    fn moderate_gap_warns_and_large_gap_is_severe() {
        let warn = assess_fold(fold(0, 0.20, 0.05), GapThresholds::default())
            .expect("valid fold");
        assert_eq!(warn.warning, GapWarning::Warning);
        let severe = assess_fold(fold(1, 0.40, 0.05), GapThresholds::default())
            .expect("valid fold");
        assert_eq!(severe.warning, GapWarning::Severe);
    }

    #[test]
    fn sign_flip_is_severe_even_with_small_gap() {
        let gap = assess_fold(fold(0, 0.01, -0.01), GapThresholds::default())
            .expect("valid fold");
        assert!(gap.sign_flip);
        assert_eq!(gap.warning, GapWarning::Severe);
    }

    #[test]
    fn negative_in_sample_has_no_retention() {
        let gap = assess_fold(fold(0, -0.05, -0.02), GapThresholds::default())
            .expect("valid fold");
        assert_eq!(gap.retention, None);
        assert!(close(gap.gap, -0.03));
        assert_eq!(gap.warning, GapWarning::None);
    }

    #[test]
    fn aggregate_means_median_and_counts() {
        let folds = [fold(0, 0.10, 0.02), fold(1, 0.20, -0.05), fold(2, 0.0, 0.0)];
        let agg = assess_all(&folds, GapThresholds::default()).expect("valid folds");
        assert!(close(agg.mean_in_sample, 0.10));
        assert!(close(agg.mean_oos, -0.01));
        assert!(close(agg.mean_gap, 0.11));
        assert!(close(agg.median_gap, 0.08));
        assert!(close(agg.max_gap, 0.25));
        assert_eq!(agg.warning_folds, 0);
        assert_eq!(agg.severe_folds, 1);
        assert_eq!(agg.sign_flip_folds, 1);
        assert_eq!(agg.overall, GapWarning::Severe);
    }

    #[test]
    fn aggregate_compounding_matches_product() {
        let folds = [fold(0, 0.10, -0.10), fold(1, 0.10, -0.10)];
        let agg = assess_all(&folds, GapThresholds::default()).expect("valid folds");
        assert!(close(agg.compounded_in_sample, 0.21));
        assert!(close(agg.compounded_oos, -0.19));
        assert!(close(agg.compounded_gap, 0.40));
        // Even fold count: median is the mean of the two middle gaps.
        assert!(close(agg.median_gap, 0.20));
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        assert_eq!(
            assess_all(&[], GapThresholds::default()),
            Err(GapError::Empty)
        );
        assert_eq!(
            assess_fold(fold(0, f64::NAN, 0.0), GapThresholds::default()),
            Err(GapError::NonFiniteReturn)
        );
        assert_eq!(
            assess_fold(fold(0, 0.0, -1.5), GapThresholds::default()),
            Err(GapError::ReturnBelowMinusOne)
        );
        let bad = GapThresholds {
            warn_gap: 0.30,
            severe_gap: 0.10,
        };
        assert_eq!(assess_fold(fold(0, 0.0, 0.0), bad), Err(GapError::InvalidThresholds));
    }

    #[test]
    fn summary_line_reports_measured_values() {
        let folds = [fold(0, 0.10, 0.02)];
        let agg = assess_all(&folds, GapThresholds::default()).expect("valid folds");
        let line = summary_line(&agg);
        assert!(line.contains("folds=1"));
        assert!(line.contains("mean_gap=8.00pp"));
        assert!(line.contains("overall=None"));
    }
}
