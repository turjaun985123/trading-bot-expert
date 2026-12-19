//! In-sample (IS) vs out-of-sample (OOS) return gap per walk-forward fold.
//!
//! In the Step 5 comparison, parameters are selected on each 30-day train
//! window and then applied unchanged to the following 7-day test window.
//! The gap `is_return - oos_return` measures how much of the train-window
//! performance failed to carry into the test window. A persistently large
//! positive gap is a classic overfitting symptom: the grid search found
//! parameters that fit train noise rather than a repeatable effect.
//!
//! Limits, stated plainly:
//!
//! * This is a diagnostic, not evidence of an edge. A small gap with both
//!   sides negative is still a losing strategy, and the pass gate remains
//!   "OOS compounded return positive after costs".
//! * Raw returns are not duration-normalised: 30-day train and 7-day test
//!   returns cover different spans, so some positive raw gap is expected
//!   even without overfitting. [`FoldGap::gap_per_100_bars`] gives the
//!   per-bar-normalised view; read thresholds against the chosen view.
//! * Returns are fractions (`0.01` = 1%), already net of fees and slippage
//!   as computed by the caller; this module applies no costs itself.

/// One fold's train (in-sample) and test (out-of-sample) net returns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldReturns {
    /// Zero-based fold index within the walk-forward schedule.
    pub fold_index: usize,
    /// Net return on the train window the parameters were selected on.
    pub is_return: f64,
    /// Net return on the following test window, parameters unchanged.
    pub oos_return: f64,
    /// Number of bars in the train window (0 if unknown).
    pub is_bars: usize,
    /// Number of bars in the test window (0 if unknown).
    pub oos_bars: usize,
}

impl FoldReturns {
    /// Creates a fold record without bar counts (per-bar gap unavailable).
    pub fn new(fold_index: usize, is_return: f64, oos_return: f64) -> Self {
        Self {
            fold_index,
            is_return,
            oos_return,
            is_bars: 0,
            oos_bars: 0,
        }
    }

    /// Creates a fold record with train/test bar counts for normalisation.
    pub fn with_bars(
        fold_index: usize,
        is_return: f64,
        oos_return: f64,
        is_bars: usize,
        oos_bars: usize,
    ) -> Self {
        Self {
            fold_index,
            is_return,
            oos_return,
            is_bars,
            oos_bars,
        }
    }
}

/// Overfit suspicion level for one fold, or for a whole report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OverfitFlag {
    /// No in-sample edge existed (`is_return <= 0`), so there is nothing
    /// whose decay could indicate overfitting.
    NotApplicable,
    /// Gap below the watch threshold.
    Clean,
    /// Gap at or above the watch threshold.
    Watch,
    /// Gap at or above the suspect threshold, or a positive IS return that
    /// flipped negative OOS with at least a watch-sized gap.
    Suspected,
    /// Gap at or above the severe threshold.
    Severe,
}

impl OverfitFlag {
    /// Short stable label for reports.
    pub fn label(self) -> &'static str {
        match self {
            OverfitFlag::NotApplicable => "n/a",
            OverfitFlag::Clean => "clean",
            OverfitFlag::Watch => "watch",
            OverfitFlag::Suspected => "suspected",
            OverfitFlag::Severe => "severe",
        }
    }
}

/// Gap thresholds (in return-fraction points) for the overfit flags.
///
/// Defaults are deliberately coarse heuristics for 30d/7d folds, not
/// statistical tests: watch at 2 points, suspected at 5, severe at 10.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverfitThresholds {
    /// Gap at or above which a fold is flagged [`OverfitFlag::Watch`].
    pub watch_gap: f64,
    /// Gap at or above which a fold is flagged [`OverfitFlag::Suspected`].
    pub suspect_gap: f64,
    /// Gap at or above which a fold is flagged [`OverfitFlag::Severe`].
    pub severe_gap: f64,
}

impl Default for OverfitThresholds {
    fn default() -> Self {
        Self {
            watch_gap: 0.02,
            suspect_gap: 0.05,
            severe_gap: 0.10,
        }
    }
}

impl OverfitThresholds {
    /// Thresholds are valid when finite, non-negative, and non-decreasing.
    pub fn is_valid(&self) -> bool {
        self.watch_gap.is_finite()
            && self.suspect_gap.is_finite()
            && self.severe_gap.is_finite()
            && self.watch_gap >= 0.0
            && self.watch_gap <= self.suspect_gap
            && self.suspect_gap <= self.severe_gap
    }
}

/// Per-fold gap analysis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldGap {
    /// Zero-based fold index, copied from the input.
    pub fold_index: usize,
    /// Net in-sample return (fraction).
    pub is_return: f64,
    /// Net out-of-sample return (fraction).
    pub oos_return: f64,
    /// `is_return - oos_return`; positive means performance decayed OOS.
    pub gap: f64,
    /// `oos_return / is_return` when `is_return > 0`, else `None`.
    /// 1.0 means full retention, 0.0 means the edge vanished, negative
    /// means it flipped sign.
    pub retention: Option<f64>,
    /// Per-bar-normalised gap scaled to 100 bars:
    /// `(is_return / is_bars - oos_return / oos_bars) * 100`.
    /// `None` when either bar count is zero.
    pub gap_per_100_bars: Option<f64>,
    /// Overfit flag for this fold under the thresholds used.
    pub flag: OverfitFlag,
}

/// Why a gap analysis could not be produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapError {
    /// No folds were supplied.
    Empty,
    /// A fold carried a NaN or infinite return.
    NonFinite {
        /// Index of the offending fold.
        fold_index: usize,
    },
    /// Thresholds were negative, non-finite, or out of order.
    InvalidThresholds,
}

/// Aggregate IS/OOS gap report over all folds of one strategy.
#[derive(Debug, Clone, PartialEq)]
pub struct GapReport {
    /// Per-fold results, in input order.
    pub folds: Vec<FoldGap>,
    /// Mean in-sample return across folds.
    pub mean_is: f64,
    /// Mean out-of-sample return across folds.
    pub mean_oos: f64,
    /// Mean of per-fold gaps; equals `mean_is - mean_oos`.
    pub mean_gap: f64,
    /// Median of per-fold gaps (robust to one extreme fold).
    pub median_gap: f64,
    /// Largest per-fold gap.
    pub max_gap: f64,
    /// Smallest per-fold gap (most negative = OOS beat IS by the most).
    pub min_gap: f64,
    /// Fraction of folds whose OOS return was strictly positive.
    pub oos_positive_fraction: f64,
    /// Fraction of folds flagged `Suspected` or worse.
    pub flagged_fraction: f64,
    /// Overall flag: the worse of (flag of `mean_gap` against the
    /// thresholds, treating a non-positive `mean_is` as not applicable)
    /// and `Suspected` when at least half the folds are flagged.
    pub overall_flag: OverfitFlag,
}

/// Flags a single gap value against the thresholds.
///
/// `is_return <= 0` yields [`OverfitFlag::NotApplicable`]: with no
/// in-sample edge there is no decay to attribute to overfitting.
pub fn flag_gap(is_return: f64, oos_return: f64, thresholds: &OverfitThresholds) -> OverfitFlag {
    if is_return <= 0.0 {
        return OverfitFlag::NotApplicable;
    }
    let gap = is_return - oos_return;
    if gap >= thresholds.severe_gap {
        OverfitFlag::Severe
    } else if gap >= thresholds.suspect_gap {
        OverfitFlag::Suspected
    } else if gap >= thresholds.watch_gap {
        // A sign flip OOS is worse than the raw gap alone suggests.
        if oos_return < 0.0 {
            OverfitFlag::Suspected
        } else {
            OverfitFlag::Watch
        }
    } else {
        OverfitFlag::Clean
    }
}

/// Analyses one fold. Assumes finite returns; see [`analyze`] for checks.
pub fn analyze_fold(fold: &FoldReturns, thresholds: &OverfitThresholds) -> FoldGap {
    let gap = fold.is_return - fold.oos_return;
    let retention = if fold.is_return > 0.0 {
        Some(fold.oos_return / fold.is_return)
    } else {
        None
    };
    let gap_per_100_bars = if fold.is_bars > 0 && fold.oos_bars > 0 {
        let is_per_bar = fold.is_return / fold.is_bars as f64;
        let oos_per_bar = fold.oos_return / fold.oos_bars as f64;
        Some((is_per_bar - oos_per_bar) * 100.0)
    } else {
        None
    };
    FoldGap {
        fold_index: fold.fold_index,
        is_return: fold.is_return,
        oos_return: fold.oos_return,
        gap,
        retention,
        gap_per_100_bars,
        flag: flag_gap(fold.is_return, fold.oos_return, thresholds),
    }
}

/// Builds the aggregate report for one strategy's folds.
///
/// Fails on empty input, non-finite returns, or invalid thresholds rather
/// than silently dropping folds, so a report always covers every fold the
/// walk-forward produced.
pub fn analyze(
    folds: &[FoldReturns],
    thresholds: &OverfitThresholds,
) -> Result<GapReport, GapError> {
    if !thresholds.is_valid() {
        return Err(GapError::InvalidThresholds);
    }
    if folds.is_empty() {
        return Err(GapError::Empty);
    }
    for fold in folds {
        if !fold.is_return.is_finite() || !fold.oos_return.is_finite() {
            return Err(GapError::NonFinite {
                fold_index: fold.fold_index,
            });
        }
    }

    let gaps: Vec<FoldGap> = folds.iter().map(|f| analyze_fold(f, thresholds)).collect();
    let n = gaps.len() as f64;
    let mean_is = gaps.iter().map(|g| g.is_return).sum::<f64>() / n;
    let mean_oos = gaps.iter().map(|g| g.oos_return).sum::<f64>() / n;
    let mean_gap = gaps.iter().map(|g| g.gap).sum::<f64>() / n;

    let mut sorted: Vec<f64> = gaps.iter().map(|g| g.gap).collect();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    let median_gap = if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    } else {
        sorted[mid]
    };
    // Non-empty input was checked above, so first/last exist.
    let min_gap = sorted.first().copied().unwrap_or(0.0);
    let max_gap = sorted.last().copied().unwrap_or(0.0);

    let oos_positive = gaps.iter().filter(|g| g.oos_return > 0.0).count();
    let flagged = gaps
        .iter()
        .filter(|g| g.flag >= OverfitFlag::Suspected)
        .count();
    let flagged_fraction = flagged as f64 / n;

    let mut overall_flag = flag_gap(mean_is, mean_oos, thresholds);
    if flagged_fraction >= 0.5 && overall_flag < OverfitFlag::Suspected {
        overall_flag = OverfitFlag::Suspected;
    }

    Ok(GapReport {
        folds: gaps,
        mean_is,
        mean_oos,
        mean_gap,
        median_gap,
        max_gap,
        min_gap,
        oos_positive_fraction: oos_positive as f64 / n,
        flagged_fraction,
        overall_flag,
    })
}

impl GapReport {
    /// One-line human summary. Diagnostic wording only; it never claims
    /// profitability, which is decided by the OOS pass gate elsewhere.
    pub fn summary_line(&self, strategy: &str) -> String {
        format!(
            "{strategy}: folds={} mean IS {:+.2}% mean OOS {:+.2}% \
             mean gap {:+.2}pp median gap {:+.2}pp OOS+ {:.0}% \
             flagged {:.0}% overfit={}",
            self.folds.len(),
            self.mean_is * 100.0,
            self.mean_oos * 100.0,
            self.mean_gap * 100.0,
            self.median_gap * 100.0,
            self.oos_positive_fraction * 100.0,
            self.flagged_fraction * 100.0,
            self.overall_flag.label(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn gap_and_retention_per_fold() {
        let t = OverfitThresholds::default();
        let g = analyze_fold(&FoldReturns::new(3, 0.08, 0.02), &t);
        assert_eq!(g.fold_index, 3);
        assert!(close(g.gap, 0.06));
        assert!(close(g.retention.expect("positive IS"), 0.25));
        assert_eq!(g.flag, OverfitFlag::Suspected);
        assert!(g.gap_per_100_bars.is_none());
    }

    #[test]
    fn flag_threshold_boundaries() {
        let t = OverfitThresholds::default();
        // Gap exactly at each threshold takes that threshold's flag.
        assert_eq!(flag_gap(0.10, 0.08, &t), OverfitFlag::Watch);
        assert_eq!(flag_gap(0.10, 0.05, &t), OverfitFlag::Suspected);
        assert_eq!(flag_gap(0.10, 0.00, &t), OverfitFlag::Severe);
        assert_eq!(flag_gap(0.10, 0.09, &t), OverfitFlag::Clean);
        // OOS beating IS is a negative gap and never flags.
        assert_eq!(flag_gap(0.01, 0.05, &t), OverfitFlag::Clean);
    }

    #[test]
    fn sign_flip_upgrades_watch_to_suspected() {
        let t = OverfitThresholds::default();
        // Gap 0.03 is watch-sized, but OOS flipped negative.
        assert_eq!(flag_gap(0.01, -0.02, &t), OverfitFlag::Suspected);
        // Same gap staying positive OOS remains Watch.
        assert_eq!(flag_gap(0.04, 0.01, &t), OverfitFlag::Watch);
    }

    #[test]
    fn non_positive_is_is_not_applicable() {
        let t = OverfitThresholds::default();
        assert_eq!(flag_gap(0.0, -0.05, &t), OverfitFlag::NotApplicable);
        assert_eq!(flag_gap(-0.03, -0.09, &t), OverfitFlag::NotApplicable);
        let g = analyze_fold(&FoldReturns::new(0, -0.03, -0.09), &t);
        assert!(g.retention.is_none());
        assert!(close(g.gap, 0.06));
    }

    #[test]
    fn per_bar_gap_normalises_window_length() {
        let t = OverfitThresholds::default();
        // 30d train = 2880 bars at 15m, 7d test = 672 bars. Equal per-bar
        // returns give a zero normalised gap despite a positive raw gap.
        let fold = FoldReturns::with_bars(0, 0.0288, 0.00672, 2880, 672);
        let g = analyze_fold(&fold, &t);
        assert!(g.gap > 0.02);
        assert!(close(g.gap_per_100_bars.expect("bars given"), 0.0));
    }

    #[test]
    fn report_means_median_and_fractions() {
        let t = OverfitThresholds::default();
        let folds = [
            FoldReturns::new(0, 0.10, 0.02),
            FoldReturns::new(1, 0.04, 0.03),
            FoldReturns::new(2, 0.06, -0.01),
            FoldReturns::new(3, -0.02, 0.01),
        ];
        let r = analyze(&folds, &t).expect("valid folds");
        assert!(close(r.mean_is, 0.045));
        assert!(close(r.mean_oos, 0.0125));
        assert!(close(r.mean_gap, r.mean_is - r.mean_oos));
        // Gaps: 0.08, 0.01, 0.07, -0.03 -> median (0.01 + 0.07) / 2.
        assert!(close(r.median_gap, 0.04));
        assert!(close(r.max_gap, 0.08));
        assert!(close(r.min_gap, -0.03));
        assert!(close(r.oos_positive_fraction, 0.75));
        // Folds 0 and 2 are Suspected; fold 3 is NotApplicable.
        assert!(close(r.flagged_fraction, 0.5));
        assert_eq!(r.overall_flag, OverfitFlag::Suspected);
        assert!(r.summary_line("ma").contains("overfit=suspected"));
    }

    #[test]
    fn majority_flagged_forces_suspected_overall() {
        let t = OverfitThresholds::default();
        // Mean gap is small because one fold has a huge negative gap, but
        // two of three folds individually look overfit.
        let folds = [
            FoldReturns::new(0, 0.06, 0.00),
            FoldReturns::new(1, 0.06, 0.00),
            FoldReturns::new(2, 0.01, 0.20),
        ];
        let r = analyze(&folds, &t).expect("valid folds");
        assert!(r.mean_gap < t.watch_gap);
        assert_eq!(r.overall_flag, OverfitFlag::Suspected);
    }

    #[test]
    fn rejects_empty_non_finite_and_bad_thresholds() {
        let t = OverfitThresholds::default();
        assert_eq!(analyze(&[], &t), Err(GapError::Empty));
        let bad = [FoldReturns::new(7, f64::NAN, 0.0)];
        assert_eq!(
            analyze(&bad, &t),
            Err(GapError::NonFinite { fold_index: 7 })
        );
        let inverted = OverfitThresholds {
            watch_gap: 0.10,
            suspect_gap: 0.05,
            severe_gap: 0.02,
        };
        assert!(!inverted.is_valid());
        let folds = [FoldReturns::new(0, 0.01, 0.01)];
        assert_eq!(analyze(&folds, &inverted), Err(GapError::InvalidThresholds));
    }
}
