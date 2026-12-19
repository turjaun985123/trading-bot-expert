//! Best-parameter stability across walk-forward folds.
//!
//! Each fold selects its MA `(fast, slow)` pair on train data only; this
//! module summarises how often that choice repeats out of sample: the modal
//! (most frequent) pair, how often the selection switches between adjacent
//! folds, and the longest run of identical selections.
//!
//! Stability is descriptive only. A stable selection is not evidence of
//! profitability, and an unstable one is not proof a strategy is useless;
//! both must be read alongside the measured out-of-sample metrics and costs.

/// One MA parameter pair, with `fast < slow` when built via [`ParamPair::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParamPair {
    /// Fast moving-average period, in bars.
    pub fast: usize,
    /// Slow moving-average period, in bars.
    pub slow: usize,
}

impl ParamPair {
    /// Creates a pair, returning `None` unless `0 < fast < slow`.
    pub fn new(fast: usize, slow: usize) -> Option<Self> {
        if fast == 0 || fast >= slow {
            None
        } else {
            Some(Self { fast, slow })
        }
    }
}

/// The parameter pair selected on one fold's train window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldSelection {
    /// Zero-based fold index, in chronological order.
    pub fold_index: usize,
    /// Pair chosen on that fold's train data only.
    pub params: ParamPair,
}

impl FoldSelection {
    /// Creates a selection, returning `None` for an invalid pair.
    pub fn new(fold_index: usize, fast: usize, slow: usize) -> Option<Self> {
        ParamPair::new(fast, slow).map(|params| Self { fold_index, params })
    }
}

/// Frequency of one pair across folds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamFrequency {
    /// The parameter pair.
    pub params: ParamPair,
    /// Number of folds that selected it.
    pub count: usize,
    /// Position (not fold index) of its first occurrence in the input.
    pub first_position: usize,
}

/// A maximal run of consecutive folds selecting the same pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionRun {
    /// Pair selected throughout the run.
    pub params: ParamPair,
    /// Position of the first fold of the run in the input.
    pub start_position: usize,
    /// Number of consecutive folds in the run.
    pub length: usize,
}

/// Summary of parameter stability across all folds.
#[derive(Debug, Clone, PartialEq)]
pub struct StabilityReport {
    /// Number of folds considered.
    pub folds: usize,
    /// Number of distinct pairs selected.
    pub distinct_params: usize,
    /// Most frequent pair (ties broken by earliest first occurrence).
    pub modal: ParamPair,
    /// Folds that selected the modal pair.
    pub modal_count: usize,
    /// `modal_count / folds`, in `[0, 1]`.
    pub modal_share: f64,
    /// Adjacent fold pairs whose selection differs.
    pub switch_count: usize,
    /// `switch_count / (folds - 1)`, or `0.0` for fewer than two folds.
    pub switch_rate: f64,
    /// Longest run of identical consecutive selections.
    pub longest_run: SelectionRun,
    /// Number of runs; equals `switch_count + 1` for non-empty input.
    pub run_count: usize,
    /// Shannon entropy of the selection distribution, in bits.
    pub entropy_bits: f64,
    /// Descriptive score `modal_share * (1 - switch_rate)`, in `[0, 1]`.
    /// Higher means more repeatable selection; it predicts nothing.
    pub stability_score: f64,
}

/// Frequencies of each distinct pair, sorted by count descending, then by
/// earliest first occurrence, so ties resolve deterministically.
pub fn param_frequencies(selections: &[FoldSelection]) -> Vec<ParamFrequency> {
    let mut freqs: Vec<ParamFrequency> = Vec::new();
    for (position, selection) in selections.iter().enumerate() {
        match freqs.iter_mut().find(|f| f.params == selection.params) {
            Some(entry) => entry.count += 1,
            None => freqs.push(ParamFrequency {
                params: selection.params,
                count: 1,
                first_position: position,
            }),
        }
    }
    freqs.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.first_position.cmp(&b.first_position))
    });
    freqs
}

/// The modal pair and its count, or `None` for empty input. Ties go to the
/// pair that appeared first.
pub fn modal_params(selections: &[FoldSelection]) -> Option<(ParamPair, usize)> {
    param_frequencies(selections)
        .first()
        .map(|f| (f.params, f.count))
}

/// Number of adjacent folds whose selected pair differs from the previous.
pub fn switch_count(selections: &[FoldSelection]) -> usize {
    selections
        .windows(2)
        .filter(|pair| pair[0].params != pair[1].params)
        .count()
}

/// Fraction of adjacent fold pairs that switch, in `[0, 1]`; `0.0` when
/// there are fewer than two folds.
pub fn switch_rate(selections: &[FoldSelection]) -> f64 {
    if selections.len() < 2 {
        0.0
    } else {
        switch_count(selections) as f64 / (selections.len() - 1) as f64
    }
}

/// Maximal runs of identical consecutive selections, in input order.
/// Input is assumed chronological; this module does not reorder folds.
pub fn selection_runs(selections: &[FoldSelection]) -> Vec<SelectionRun> {
    let mut runs: Vec<SelectionRun> = Vec::new();
    for (position, selection) in selections.iter().enumerate() {
        match runs.last_mut() {
            Some(run) if run.params == selection.params => run.length += 1,
            _ => runs.push(SelectionRun {
                params: selection.params,
                start_position: position,
                length: 1,
            }),
        }
    }
    runs
}

/// Longest run of identical consecutive selections (earliest on ties), or
/// `None` for empty input.
pub fn longest_run(selections: &[FoldSelection]) -> Option<SelectionRun> {
    selection_runs(selections)
        .into_iter()
        .reduce(|best, run| if run.length > best.length { run } else { best })
}

/// Shannon entropy, in bits, of the pair-selection distribution: `0.0` when
/// every fold agrees, higher as selections spread over more pairs.
pub fn selection_entropy_bits(selections: &[FoldSelection]) -> f64 {
    if selections.is_empty() {
        return 0.0;
    }
    let total = selections.len() as f64;
    param_frequencies(selections)
        .iter()
        .map(|f| {
            let p = f.count as f64 / total;
            -p * p.log2()
        })
        .sum()
}

/// Full stability summary, or `None` for empty input.
pub fn stability_report(selections: &[FoldSelection]) -> Option<StabilityReport> {
    let (modal, modal_count) = modal_params(selections)?;
    let folds = selections.len();
    let modal_share = modal_count as f64 / folds as f64;
    let switches = switch_count(selections);
    let rate = switch_rate(selections);
    let runs = selection_runs(selections);
    Some(StabilityReport {
        folds,
        distinct_params: param_frequencies(selections).len(),
        modal,
        modal_count,
        modal_share,
        switch_count: switches,
        switch_rate: rate,
        longest_run: longest_run(selections)?,
        run_count: runs.len(),
        entropy_bits: selection_entropy_bits(selections),
        stability_score: modal_share * (1.0 - rate),
    })
}

/// Whether a report meets caller-chosen thresholds: modal share at least
/// `min_modal_share` and switch rate at most `max_switch_rate`. Thresholds
/// outside `[0, 1]` (or NaN) never pass.
pub fn is_stable(report: &StabilityReport, min_modal_share: f64, max_switch_rate: f64) -> bool {
    (0.0..=1.0).contains(&min_modal_share)
        && (0.0..=1.0).contains(&max_switch_rate)
        && report.modal_share >= min_modal_share
        && report.switch_rate <= max_switch_rate
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(pairs: &[(usize, usize)]) -> Vec<FoldSelection> {
        pairs
            .iter()
            .enumerate()
            .map(|(i, &(fast, slow))| FoldSelection::new(i, fast, slow).expect("valid pair"))
            .collect()
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-12, "{actual} != {expected}");
    }

    #[test]
    fn invalid_pairs_are_rejected() {
        assert!(ParamPair::new(0, 21).is_none());
        assert!(ParamPair::new(21, 21).is_none());
        assert!(ParamPair::new(50, 21).is_none());
        assert!(FoldSelection::new(0, 9, 9).is_none());
        assert!(ParamPair::new(9, 21).is_some());
    }

    #[test]
    fn modal_pair_and_share() {
        // 8 folds, modal (9, 21) chosen 5 times.
        let s = sel(&[
            (9, 21),
            (9, 21),
            (5, 30),
            (9, 21),
            (12, 50),
            (9, 21),
            (9, 21),
            (5, 30),
        ]);
        let (modal, count) = modal_params(&s).expect("non-empty");
        assert_eq!(modal, ParamPair::new(9, 21).expect("valid"));
        assert_eq!(count, 5);
        let report = stability_report(&s).expect("non-empty");
        assert_eq!(report.folds, 8);
        assert_eq!(report.distinct_params, 3);
        close(report.modal_share, 5.0 / 8.0);
    }

    #[test]
    fn modal_tie_goes_to_earliest_first_occurrence() {
        let s = sel(&[(12, 50), (9, 21), (9, 21), (12, 50)]);
        let (modal, count) = modal_params(&s).expect("non-empty");
        assert_eq!(modal.fast, 12);
        assert_eq!(count, 2);
        let freqs = param_frequencies(&s);
        assert_eq!(freqs[0].first_position, 0);
        assert_eq!(freqs[1].first_position, 1);
    }

    #[test]
    fn switches_and_rate() {
        let s = sel(&[(9, 21), (9, 21), (5, 30), (5, 30), (9, 21)]);
        assert_eq!(switch_count(&s), 2);
        close(switch_rate(&s), 0.5);
        assert_eq!(switch_count(&sel(&[(9, 21)])), 0);
        close(switch_rate(&sel(&[(9, 21)])), 0.0);
        close(switch_rate(&[]), 0.0);
    }

    #[test]
    fn runs_and_longest_run() {
        let s = sel(&[(9, 21), (9, 21), (9, 21), (5, 30), (12, 50), (12, 50)]);
        let runs = selection_runs(&s);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].length, 3);
        assert_eq!(runs[2].start_position, 4);
        let longest = longest_run(&s).expect("non-empty");
        assert_eq!(longest.length, 3);
        assert_eq!(longest.start_position, 0);
        assert!(longest_run(&[]).is_none());
    }

    #[test]
    fn perfectly_stable_selection() {
        let s = sel(&[(9, 21); 8]);
        let report = stability_report(&s).expect("non-empty");
        close(report.modal_share, 1.0);
        close(report.switch_rate, 0.0);
        close(report.entropy_bits, 0.0);
        close(report.stability_score, 1.0);
        assert_eq!(report.run_count, 1);
        assert!(is_stable(&report, 0.5, 0.5));
    }

    #[test]
    fn maximally_unstable_selection() {
        let s = sel(&[(5, 21), (9, 30), (12, 50), (21, 100)]);
        let report = stability_report(&s).expect("non-empty");
        assert_eq!(report.distinct_params, 4);
        assert_eq!(report.switch_count, 3);
        close(report.switch_rate, 1.0);
        close(report.entropy_bits, 2.0); // uniform over 4 pairs
        close(report.stability_score, 0.0);
        assert!(!is_stable(&report, 0.5, 0.5));
    }

    #[test]
    fn empty_input_and_bad_thresholds() {
        assert!(modal_params(&[]).is_none());
        assert!(stability_report(&[]).is_none());
        assert!(param_frequencies(&[]).is_empty());
        close(selection_entropy_bits(&[]), 0.0);
        let report = stability_report(&sel(&[(9, 21), (9, 21)])).expect("non-empty");
        assert!(!is_stable(&report, f64::NAN, 0.5));
        assert!(!is_stable(&report, 0.5, 1.5));
        assert!(is_stable(&report, 1.0, 0.0));
    }
}
