//! Chosen-parameter stability across walk-forward folds.
//!
//! In a walk-forward comparison each fold selects its parameters on the
//! training window only, then trades the following test window. The sequence
//! of per-fold selections is itself evidence: if the winning parameter set
//! changes on almost every fold, the "best" parameters are probably fitting
//! noise in the training window rather than capturing a durable effect, and
//! the out-of-sample result should be read with that in mind.
//!
//! This module summarises such a sequence with three headline numbers:
//!
//! * **distinct count** — how many different parameter sets were ever chosen;
//! * **switch count** — how many folds chose something different from the
//!   previous fold;
//! * **modal share** — the fraction of folds that chose the single most
//!   frequent parameter set (the mode).
//!
//! Stability is a diagnostic, not a quality claim: a strategy can stably
//! choose the same parameters on every fold and still lose money out of
//! sample, and an unstable one is not automatically wrong. The numbers here
//! say nothing about profitability.
//!
//! The parameter type is generic. Callers can pass tuples such as
//! `(fast, slow)` for a moving-average crossover, a small struct or enum for
//! RSI / regime combinations, or plain string labels. `Ord` is required only
//! so that ties for the mode break deterministically (smallest wins), making
//! reports reproducible across runs.

/// How often one parameter set was chosen across the folds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamFrequency<P> {
    /// The parameter set.
    pub param: P,
    /// Number of folds that chose it.
    pub count: usize,
    /// `count / folds`, in `0.0..=1.0` (0.0 when there are no folds).
    pub share_bps: u32,
}

/// Stability summary of a per-fold chosen-parameter sequence.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamStability<P> {
    /// Number of folds in the sequence.
    pub folds: usize,
    /// Number of distinct parameter sets ever chosen.
    pub distinct_count: usize,
    /// Number of folds whose choice differed from the previous fold's.
    /// At most `folds - 1`; 0 for sequences of length 0 or 1.
    pub switch_count: usize,
    /// The most frequently chosen parameter set, if any fold exists.
    /// Ties break toward the smallest parameter set (by `Ord`).
    pub modal: Option<P>,
    /// Number of folds that chose [`Self::modal`]; 0 when there are no folds.
    pub modal_count: usize,
    /// `modal_count / folds`, in `0.0..=1.0`; 0.0 when there are no folds.
    pub modal_share: f64,
    /// Longest run of consecutive folds choosing the same parameter set.
    pub longest_run: usize,
    /// Shannon entropy of the choice distribution, in bits. 0.0 when one
    /// parameter set takes every fold; `log2(distinct_count)` when choices
    /// are spread perfectly evenly.
    pub entropy_bits: f64,
}

impl<P> ParamStability<P> {
    /// Switches per fold transition, in `0.0..=1.0`.
    ///
    /// 0.0 means the choice never changed; 1.0 means it changed on every
    /// fold. Defined as 0.0 for sequences shorter than two folds.
    pub fn switch_rate(&self) -> f64 {
        if self.folds < 2 {
            0.0
        } else {
            self.switch_count as f64 / (self.folds - 1) as f64
        }
    }

    /// Whether the modal parameter set took at least `min_share` of folds.
    ///
    /// This is a reporting convenience only; any threshold is the caller's
    /// judgement call, not evidence that the strategy works.
    pub fn modal_share_at_least(&self, min_share: f64) -> bool {
        self.folds > 0 && self.modal_share >= min_share.clamp(0.0, 1.0)
    }
}

/// Count how often each parameter set was chosen.
///
/// The result is sorted by count descending, then by parameter ascending, so
/// the first entry is the mode with deterministic tie-breaking. Shares are
/// reported in basis points (1/100 of a percent) to keep this struct free of
/// float equality concerns; use [`analyze`] for the float modal share.
pub fn frequencies<P: Clone + Ord>(chosen: &[P]) -> Vec<ParamFrequency<P>> {
    let mut sorted: Vec<P> = chosen.to_vec();
    sorted.sort();

    let mut counts: Vec<(P, usize)> = Vec::new();
    for param in sorted {
        match counts.last_mut() {
            Some((last, count)) if *last == param => *count += 1,
            _ => counts.push((param, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let folds = chosen.len();
    counts
        .into_iter()
        .map(|(param, count)| ParamFrequency {
            param,
            count,
            share_bps: if folds == 0 {
                0
            } else {
                (count as u64 * 10_000 / folds as u64) as u32
            },
        })
        .collect()
}

/// Indices of folds whose choice differs from the previous fold's.
///
/// Index `i` is included when `chosen[i] != chosen[i - 1]`, so the result
/// never contains 0 and its length is the switch count.
pub fn switch_indices<P: PartialEq>(chosen: &[P]) -> Vec<usize> {
    chosen
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] != pair[1])
        .map(|(i, _)| i + 1)
        .collect()
}

/// Summarise the stability of a per-fold chosen-parameter sequence.
///
/// `chosen[i]` is the parameter set selected on fold `i`'s training window,
/// in fold order. An empty sequence yields zeroed counts and no mode rather
/// than an error, so callers can report "no folds" uniformly.
pub fn analyze<P: Clone + Ord>(chosen: &[P]) -> ParamStability<P> {
    let folds = chosen.len();
    let freqs = frequencies(chosen);

    let (modal, modal_count) = match freqs.first() {
        Some(top) => (Some(top.param.clone()), top.count),
        None => (None, 0),
    };
    let modal_share = if folds == 0 {
        0.0
    } else {
        modal_count as f64 / folds as f64
    };

    let entropy_bits = if folds == 0 {
        0.0
    } else {
        freqs
            .iter()
            .map(|f| {
                let p = f.count as f64 / folds as f64;
                -p * p.log2()
            })
            .sum()
    };

    ParamStability {
        folds,
        distinct_count: freqs.len(),
        switch_count: switch_indices(chosen).len(),
        modal,
        modal_count,
        modal_share,
        longest_run: longest_run(chosen),
        entropy_bits,
    }
}

/// Length of the longest run of consecutive equal choices (0 when empty).
fn longest_run<P: PartialEq>(chosen: &[P]) -> usize {
    let mut best = 0;
    let mut current = 0;
    for pair in chosen.windows(2) {
        if pair[0] == pair[1] {
            current += 1;
        } else {
            current = 0;
        }
        best = best.max(current);
    }
    if chosen.is_empty() {
        0
    } else {
        best + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    #[test]
    fn empty_sequence_is_zeroed() {
        let s = analyze::<(u32, u32)>(&[]);
        assert_eq!(s.folds, 0);
        assert_eq!(s.distinct_count, 0);
        assert_eq!(s.switch_count, 0);
        assert_eq!(s.modal, None);
        assert_eq!(s.modal_count, 0);
        assert!(close(s.modal_share, 0.0));
        assert_eq!(s.longest_run, 0);
        assert!(close(s.entropy_bits, 0.0));
        assert!(close(s.switch_rate(), 0.0));
        assert!(!s.modal_share_at_least(0.0));
    }

    #[test]
    fn single_fold_is_fully_stable() {
        let s = analyze(&[(9, 21)]);
        assert_eq!(s.folds, 1);
        assert_eq!(s.distinct_count, 1);
        assert_eq!(s.switch_count, 0);
        assert_eq!(s.modal, Some((9, 21)));
        assert!(close(s.modal_share, 1.0));
        assert_eq!(s.longest_run, 1);
        assert!(close(s.switch_rate(), 0.0));
    }

    #[test]
    fn constant_choice_never_switches() {
        let chosen = vec![(9, 21); 47];
        let s = analyze(&chosen);
        assert_eq!(s.distinct_count, 1);
        assert_eq!(s.switch_count, 0);
        assert_eq!(s.modal_count, 47);
        assert!(close(s.modal_share, 1.0));
        assert_eq!(s.longest_run, 47);
        assert!(close(s.entropy_bits, 0.0));
        assert!(switch_indices(&chosen).is_empty());
    }

    #[test]
    fn alternating_choice_switches_every_fold() {
        let chosen = [(5, 21), (9, 30), (5, 21), (9, 30), (5, 21)];
        let s = analyze(&chosen);
        assert_eq!(s.distinct_count, 2);
        assert_eq!(s.switch_count, 4);
        assert!(close(s.switch_rate(), 1.0));
        assert_eq!(s.modal, Some((5, 21)));
        assert_eq!(s.modal_count, 3);
        assert!(close(s.modal_share, 0.6));
        assert_eq!(s.longest_run, 1);
        assert_eq!(switch_indices(&chosen), vec![1, 2, 3, 4]);
    }

    #[test]
    fn modal_tie_breaks_to_smallest_param() {
        // (12, 50) appears first but (9, 21) is smaller; both appear twice.
        let chosen = [(12, 50), (9, 21), (12, 50), (9, 21)];
        let s = analyze(&chosen);
        assert_eq!(s.modal, Some((9, 21)));
        assert_eq!(s.modal_count, 2);
        assert!(close(s.modal_share, 0.5));
        // Even split over two params is exactly one bit of entropy.
        assert!(close(s.entropy_bits, 1.0));
    }

    #[test]
    fn frequencies_sorted_by_count_then_param() {
        let chosen = ["rsi14", "rsi7", "rsi14", "rsi14", "rsi7", "ma"];
        let freqs = frequencies(&chosen);
        assert_eq!(freqs.len(), 3);
        assert_eq!(freqs[0].param, "rsi14");
        assert_eq!(freqs[0].count, 3);
        assert_eq!(freqs[0].share_bps, 5_000);
        assert_eq!(freqs[1].param, "rsi7");
        assert_eq!(freqs[1].count, 2);
        assert_eq!(freqs[1].share_bps, 3_333);
        assert_eq!(freqs[2].param, "ma");
        assert_eq!(freqs[2].share_bps, 1_666);
    }

    #[test]
    fn runs_and_switches_track_blocks() {
        let chosen = [1, 1, 1, 2, 2, 3, 1, 1];
        let s = analyze(&chosen);
        assert_eq!(s.distinct_count, 3);
        assert_eq!(s.switch_count, 3);
        assert_eq!(switch_indices(&chosen), vec![3, 5, 6]);
        assert_eq!(s.longest_run, 3);
        assert_eq!(s.modal, Some(1));
        assert_eq!(s.modal_count, 5);
        assert!(close(s.modal_share, 5.0 / 8.0));
        assert!(close(s.switch_rate(), 3.0 / 7.0));
        assert!(s.modal_share_at_least(0.5));
        assert!(!s.modal_share_at_least(0.75));
    }

    #[test]
    fn every_fold_distinct() {
        let chosen: Vec<u32> = (0..10).collect();
        let s = analyze(&chosen);
        assert_eq!(s.distinct_count, 10);
        assert_eq!(s.switch_count, 9);
        assert_eq!(s.modal_count, 1);
        assert!(close(s.modal_share, 0.1));
        assert!(close(s.entropy_bits, 10f64.log2()));
    }
}
