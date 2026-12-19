//! Exposure fraction: share of bars spent in position, per fold and pooled.
//!
//! Exposure answers "how much of the out-of-sample (OOS) test window was
//! capital actually at risk?" for the long-only walk-forward strategy. A bar
//! counts as exposed when a position is held over that bar; whether a fill
//! bar itself counts is the caller's convention, applied identically to
//! every fold. This module only counts a finished per-bar position series —
//! it does not simulate fills, so the no-look-ahead rule (closed-bar
//! signal, next-open fill) stays with the engine that produced the series.
//!
//! Two aggregations are kept distinct: the **pooled** fraction counts every
//! OOS bar once (longer folds weigh more), while the **mean fold** fraction
//! averages per-fold fractions (each fold weighs equally). With equal 7-day
//! test folds they agree closely; a large gap flags uneven fold lengths.
//! Exposure is context, not performance, and implies nothing about future
//! returns: low exposure means a return was earned while mostly flat, high
//! exposure is closer to buy-and-hold risk.

/// Exposure summary over one series of per-bar position flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExposureSummary {
    /// Total bars in the series.
    pub total_bars: usize,
    /// Bars with a position held.
    pub bars_in_position: usize,
    /// Bars with no position held.
    pub bars_flat: usize,
    /// Contiguous in-position runs, including one starting at bar zero.
    pub runs_in_position: usize,
    /// Contiguous flat runs, including one starting at bar zero.
    pub runs_flat: usize,
    /// Flat-to-in-position transitions inside the series. A series starting
    /// in position has a run but no entry: it entered before the window.
    pub entries: usize,
    /// In-position-to-flat transitions inside the series.
    pub exits: usize,
    /// Longest contiguous in-position run, in bars.
    pub longest_run_in_position: usize,
    /// Longest contiguous flat run, in bars.
    pub longest_run_flat: usize,
    /// Whether the first bar is in position (`false` when empty).
    pub starts_in_position: bool,
    /// Whether the last bar is in position (`false` when empty).
    pub ends_in_position: bool,
}

impl ExposureSummary {
    /// Returns `true` when the series had no bars.
    pub fn is_empty(&self) -> bool {
        self.total_bars == 0
    }

    /// Bars in position over total bars, in `[0.0, 1.0]`; `None` when
    /// empty, rather than a misleading `0.0` ("always flat").
    pub fn exposure_fraction(&self) -> Option<f64> {
        (self.total_bars > 0).then(|| self.bars_in_position as f64 / self.total_bars as f64)
    }

    /// Bars flat over total bars; `None` for an empty series.
    pub fn idle_fraction(&self) -> Option<f64> {
        self.exposure_fraction().map(|fraction| 1.0 - fraction)
    }

    /// Mean in-position run length in bars; `None` if never in position.
    pub fn mean_run_in_position(&self) -> Option<f64> {
        (self.runs_in_position > 0)
            .then(|| self.bars_in_position as f64 / self.runs_in_position as f64)
    }
}

/// Summarizes a per-bar in-position series (`true` = position held).
pub fn summarize(in_position: &[bool]) -> ExposureSummary {
    let mut summary = ExposureSummary {
        total_bars: in_position.len(),
        starts_in_position: in_position.first().copied().unwrap_or(false),
        ends_in_position: in_position.last().copied().unwrap_or(false),
        ..ExposureSummary::default()
    };
    let mut run_len = 0_usize;
    let mut previous: Option<bool> = None;
    for &held in in_position {
        if held {
            summary.bars_in_position += 1;
        } else {
            summary.bars_flat += 1;
        }
        match previous {
            None => {
                run_len = 1;
                if held {
                    summary.runs_in_position += 1;
                } else {
                    summary.runs_flat += 1;
                }
            }
            Some(prev) if prev == held => run_len += 1,
            Some(prev) => {
                record_run(&mut summary, prev, run_len);
                run_len = 1;
                if held {
                    summary.runs_in_position += 1;
                    summary.entries += 1;
                } else {
                    summary.runs_flat += 1;
                    summary.exits += 1;
                }
            }
        }
        previous = Some(held);
    }
    if let Some(prev) = previous {
        record_run(&mut summary, prev, run_len);
    }
    summary
}

/// Updates the longest-run fields for a finished run.
fn record_run(summary: &mut ExposureSummary, held: bool, run_len: usize) {
    if held {
        summary.longest_run_in_position = summary.longest_run_in_position.max(run_len);
    } else {
        summary.longest_run_flat = summary.longest_run_flat.max(run_len);
    }
}

/// Exposure fraction of a series; `None` when the series is empty.
pub fn exposure_fraction(in_position: &[bool]) -> Option<f64> {
    summarize(in_position).exposure_fraction()
}

/// Lengths of contiguous runs matching `held`, in series order.
pub fn run_lengths(in_position: &[bool], held: bool) -> Vec<usize> {
    let mut lengths = Vec::new();
    let mut current = 0_usize;
    for &bar in in_position {
        if bar == held {
            current += 1;
        } else if current > 0 {
            lengths.push(current);
            current = 0;
        }
    }
    if current > 0 {
        lengths.push(current);
    }
    lengths
}

/// Exposure over fractional position weights in `[0.0, 1.0]`. The boolean
/// summary is primary for the fully-invested-or-flat strategy; weights let
/// a future partial-size variant report mean exposure without rounding.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WeightedExposure {
    /// Weights accepted (finite and within `[0.0, 1.0]`).
    pub bars: usize,
    /// Weights skipped: non-finite or outside `[0.0, 1.0]`.
    pub ignored_invalid: usize,
    /// Bars with any exposure (weight above zero).
    pub bars_any_exposure: usize,
    /// Bars fully invested (weight exactly `1.0`).
    pub bars_full_exposure: usize,
    /// Mean accepted weight; `None` when no weight was accepted.
    pub mean_exposure: Option<f64>,
    /// Largest accepted weight; `None` when no weight was accepted.
    pub max_exposure: Option<f64>,
}

/// Summarizes fractional position weights, ignoring invalid values.
pub fn summarize_weights(weights: &[f64]) -> WeightedExposure {
    let mut result = WeightedExposure::default();
    let mut sum = 0.0_f64;
    for &weight in weights {
        if !weight.is_finite() || !(0.0..=1.0).contains(&weight) {
            result.ignored_invalid += 1;
            continue;
        }
        result.bars += 1;
        sum += weight;
        if weight > 0.0 {
            result.bars_any_exposure += 1;
        }
        if weight >= 1.0 {
            result.bars_full_exposure += 1;
        }
        result.max_exposure = Some(result.max_exposure.map_or(weight, |m| m.max(weight)));
    }
    if result.bars > 0 {
        result.mean_exposure = Some(sum / result.bars as f64);
    }
    result
}

/// Exposure aggregated across walk-forward test folds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FoldExposureSummary {
    /// Folds supplied, including empty ones.
    pub folds: usize,
    /// Folds with at least one test bar.
    pub folds_with_bars: usize,
    /// Total OOS test bars across all folds.
    pub total_bars: usize,
    /// Total OOS bars in position across all folds.
    pub bars_in_position: usize,
    /// Pooled fraction: every OOS bar counted once.
    pub pooled_fraction: Option<f64>,
    /// Mean of per-fold fractions: every non-empty fold weighed equally.
    pub mean_fold_fraction: Option<f64>,
    /// Smallest per-fold fraction among non-empty folds.
    pub min_fold_fraction: Option<f64>,
    /// Largest per-fold fraction among non-empty folds.
    pub max_fold_fraction: Option<f64>,
}

/// Aggregates per-fold series into pooled and mean fractions. Empty folds
/// count in `folds` but are excluded from every fraction, so a fold with
/// no test bars cannot drag the mean toward zero.
pub fn summarize_folds(folds: &[&[bool]]) -> FoldExposureSummary {
    let mut result = FoldExposureSummary {
        folds: folds.len(),
        ..FoldExposureSummary::default()
    };
    let mut fraction_sum = 0.0_f64;
    for fold in folds {
        let summary = summarize(fold);
        result.total_bars += summary.total_bars;
        result.bars_in_position += summary.bars_in_position;
        if let Some(fraction) = summary.exposure_fraction() {
            result.folds_with_bars += 1;
            fraction_sum += fraction;
            result.min_fold_fraction = Some(
                result
                    .min_fold_fraction
                    .map_or(fraction, |m| m.min(fraction)),
            );
            result.max_fold_fraction = Some(
                result
                    .max_fold_fraction
                    .map_or(fraction, |m| m.max(fraction)),
            );
        }
    }
    if result.total_bars > 0 {
        result.pooled_fraction = Some(result.bars_in_position as f64 / result.total_bars as f64);
    }
    if result.folds_with_bars > 0 {
        result.mean_fold_fraction = Some(fraction_sum / result.folds_with_bars as f64);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a fraction");
        assert!((value - expected).abs() < 1e-12, "{value} != {expected}");
    }

    #[test]
    fn empty_series_has_no_fraction() {
        let summary = summarize(&[]);
        assert!(summary.is_empty());
        assert_eq!(summary.exposure_fraction(), None);
        assert_eq!(summary.idle_fraction(), None);
        assert_eq!(exposure_fraction(&[]), None);
    }

    #[test]
    fn all_flat_and_all_in_position() {
        let flat = summarize(&[false, false, false]);
        assert_close(flat.exposure_fraction(), 0.0);
        assert_eq!((flat.runs_flat, flat.entries), (1, 0));
        assert_eq!(flat.mean_run_in_position(), None);
        let held = summarize(&[true, true, true, true]);
        assert_close(held.exposure_fraction(), 1.0);
        assert_close(held.idle_fraction(), 0.0);
        assert_eq!(held.longest_run_in_position, 4);
        assert!(held.starts_in_position && held.ends_in_position);
    }

    #[test]
    fn mixed_series_counts_runs_entries_and_exits() {
        // Flat, in x3, flat x2, in x1: 4 of 7 bars exposed.
        let summary = summarize(&[false, true, true, true, false, false, true]);
        assert_eq!((summary.total_bars, summary.bars_in_position), (7, 4));
        assert_eq!(summary.bars_flat, 3);
        assert_close(summary.exposure_fraction(), 4.0 / 7.0);
        assert_eq!((summary.runs_in_position, summary.runs_flat), (2, 2));
        assert_eq!((summary.entries, summary.exits), (2, 1));
        assert_eq!(summary.longest_run_in_position, 3);
        assert_eq!(summary.longest_run_flat, 2);
        assert_close(summary.mean_run_in_position(), 2.0);
        assert!(!summary.starts_in_position && summary.ends_in_position);
    }

    #[test]
    fn starting_in_position_is_a_run_without_an_entry() {
        let summary = summarize(&[true, true, false]);
        assert_eq!((summary.runs_in_position, summary.entries), (1, 0));
        assert_eq!(summary.exits, 1);
    }

    #[test]
    fn run_lengths_split_by_state() {
        let series = [true, true, false, true, false, false, false];
        assert_eq!(run_lengths(&series, true), vec![2, 1]);
        assert_eq!(run_lengths(&series, false), vec![1, 3]);
        assert!(run_lengths(&[], true).is_empty());
    }

    #[test]
    fn weights_ignore_invalid_values() {
        let weighted = summarize_weights(&[0.0, 0.5, 1.0, f64::NAN, 1.5, -0.25]);
        assert_eq!((weighted.bars, weighted.ignored_invalid), (3, 3));
        assert_eq!(weighted.bars_any_exposure, 2);
        assert_eq!(weighted.bars_full_exposure, 1);
        assert_close(weighted.mean_exposure, 0.5);
        assert_close(weighted.max_exposure, 1.0);
        assert_eq!(summarize_weights(&[]).mean_exposure, None);
    }

    #[test]
    fn folds_pool_bars_and_average_folds_separately() {
        // Fold A: 1/2 exposed; fold B: 3/4 exposed; fold C: empty.
        let fold_a = [true, false];
        let fold_b = [true, true, true, false];
        let fold_c: [bool; 0] = [];
        let summary = summarize_folds(&[&fold_a, &fold_b, &fold_c]);
        assert_eq!((summary.folds, summary.folds_with_bars), (3, 2));
        assert_eq!((summary.total_bars, summary.bars_in_position), (6, 4));
        assert_close(summary.pooled_fraction, 4.0 / 6.0);
        assert_close(summary.mean_fold_fraction, (0.5 + 0.75) / 2.0);
        assert_close(summary.min_fold_fraction, 0.5);
        assert_close(summary.max_fold_fraction, 0.75);
    }

    #[test]
    fn equal_length_folds_pool_and_mean_agree() {
        // Two 672-bar (7-day, 15m) folds, half and quarter exposed.
        let fold_a: Vec<bool> = [vec![true; 336], vec![false; 336]].concat();
        let fold_b: Vec<bool> = [vec![true; 168], vec![false; 504]].concat();
        let summary = summarize_folds(&[&fold_a, &fold_b]);
        assert_close(summary.pooled_fraction, 0.375);
        assert_close(summary.mean_fold_fraction, 0.375);
        assert_eq!(summarize_folds(&[]).pooled_fraction, None);
    }
}
