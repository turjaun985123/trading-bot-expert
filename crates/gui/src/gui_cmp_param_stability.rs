//! Parameter stability panel model for walk-forward strategy comparison.
//!
//! Pure display model: how often did train-only selection pick the same
//! parameters across folds? Works for every family in the comparison
//! (MA pairs, RSI combos, RSI + regime) because each fold's choice is an
//! opaque label such as `"MA 9/21"`. Frequent switching weakens any
//! reading of the OOS result. Stability describes the selection process
//! only: a stable choice is not a profitable one, and no profit or
//! accuracy claim is made. Per-fold OOS figures are averaged for
//! display only when supplied; no returns are computed here.

/// Minimum folds before a stability verdict is offered at all.
pub const MIN_FOLDS_FOR_VERDICT: usize = 3;
/// Modal share at or above which selection counts as stable.
pub const STABLE_MODAL_SHARE: f64 = 0.60;
/// Modal share at or above which selection counts as moderate.
pub const MODERATE_MODAL_SHARE: f64 = 0.35;
/// Label substituted for empty or whitespace-only parameter labels.
pub const UNNAMED_LABEL: &str = "(unnamed)";

/// One fold's train-selected parameters and its measured OOS outcome.
#[derive(Debug, Clone, PartialEq)]
pub struct FoldSelection {
    /// Zero-based walk-forward fold index.
    pub fold_index: usize,
    /// Opaque parameter label chosen on the train window only.
    pub param_label: String,
    /// Train metric behind the choice; non-finite becomes `None`.
    pub train_metric: Option<f64>,
    /// OOS net return fraction; non-finite becomes `None`.
    pub oos_return: Option<f64>,
}

impl FoldSelection {
    /// Creates a selection, trimming the label and dropping non-finite
    /// metrics.
    pub fn new(
        fold_index: usize,
        param_label: impl Into<String>,
        train_metric: Option<f64>,
        oos_return: Option<f64>,
    ) -> Self {
        let label = param_label.into();
        let label = label.trim();
        Self {
            fold_index,
            param_label: if label.is_empty() {
                UNNAMED_LABEL.to_string()
            } else {
                label.to_string()
            },
            train_metric: train_metric.filter(|m| m.is_finite()),
            oos_return: oos_return.filter(|r| r.is_finite()),
        }
    }
}

/// Aggregated row for one distinct parameter label.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamFrequency {
    pub label: String,
    /// Number of folds that selected this label.
    pub folds_selected: usize,
    /// `folds_selected / total folds`, in `[0, 1]`.
    pub share: f64,
    /// First fold index that selected this label.
    pub first_fold: usize,
    /// Last fold index that selected this label.
    pub last_fold: usize,
    /// Mean supplied OOS return for this label; descriptive only.
    pub mean_oos_return: Option<f64>,
    /// Folds selecting this label whose supplied OOS return was > 0.
    pub positive_oos_folds: usize,
    /// Folds selecting this label that supplied an OOS return at all.
    pub oos_folds: usize,
}

impl ParamFrequency {
    /// Share formatted as a one-decimal percentage, e.g. `"42.6%"`.
    pub fn share_percent(&self) -> String {
        format!("{:.1}%", self.share * 100.0)
    }
}

/// A maximal run of consecutive folds (in fold order) sharing a label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionRun {
    /// Label held throughout the run.
    pub label: String,
    /// Fold index where the run starts.
    pub start_fold: usize,
    /// Fold index where the run ends (inclusive).
    pub end_fold: usize,
    /// Number of selections in the run.
    pub length: usize,
}

/// Stability verdict from modal share; thresholds are display
/// heuristics, not statistical tests, and imply no profitability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StabilityVerdict {
    /// Fewer than [`MIN_FOLDS_FOR_VERDICT`] folds supplied.
    InsufficientData,
    /// Modal share at or above [`STABLE_MODAL_SHARE`].
    Stable,
    /// Modal share at or above [`MODERATE_MODAL_SHARE`].
    Moderate,
    /// Modal share below [`MODERATE_MODAL_SHARE`]: selection churns.
    Unstable,
}

impl StabilityVerdict {
    /// Short label for the panel header.
    pub fn label(&self) -> &'static str {
        match self {
            Self::InsufficientData => "insufficient folds",
            Self::Stable => "stable selection",
            Self::Moderate => "moderate stability",
            Self::Unstable => "unstable selection",
        }
    }
}

/// The full parameter stability panel for one strategy family.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamStabilityPanel {
    pub strategy_name: String,
    selections: Vec<FoldSelection>,
    frequencies: Vec<ParamFrequency>,
    runs: Vec<SelectionRun>,
    switches: usize,
}

impl ParamStabilityPanel {
    /// Builds the panel from selections in any order: sorted by fold
    /// index, repeated fold indices keep the last occurrence, and an
    /// empty strategy name becomes [`UNNAMED_LABEL`].
    pub fn new(strategy_name: impl Into<String>, mut selections: Vec<FoldSelection>) -> Self {
        let name = strategy_name.into();
        let name = name.trim();
        let strategy_name = if name.is_empty() {
            UNNAMED_LABEL.to_string()
        } else {
            name.to_string()
        };

        selections.sort_by_key(|s| s.fold_index);
        let mut deduped: Vec<FoldSelection> = Vec::with_capacity(selections.len());
        for selection in selections {
            match deduped.last_mut() {
                Some(last) if last.fold_index == selection.fold_index => *last = selection,
                _ => deduped.push(selection),
            }
        }
        let selections = deduped;

        let frequencies = build_frequencies(&selections);
        let (runs, switches) = build_runs(&selections);
        Self {
            strategy_name,
            selections,
            frequencies,
            runs,
            switches,
        }
    }

    /// Number of folds in the panel.
    pub fn fold_count(&self) -> usize {
        self.selections.len()
    }

    /// Whether no folds were supplied.
    pub fn is_empty(&self) -> bool {
        self.selections.is_empty()
    }

    /// Selections in fold order.
    pub fn selections(&self) -> &[FoldSelection] {
        &self.selections
    }

    /// Per-label rows, most-selected first, ties broken by label.
    pub fn frequencies(&self) -> &[ParamFrequency] {
        &self.frequencies
    }

    /// Consecutive same-label runs in fold order, for a timeline strip.
    pub fn runs(&self) -> &[SelectionRun] {
        &self.runs
    }

    /// Number of distinct parameter labels ever selected.
    pub fn distinct_params(&self) -> usize {
        self.frequencies.len()
    }

    /// Adjacent fold pairs (in fold order) whose label changed.
    pub fn switches(&self) -> usize {
        self.switches
    }

    /// Switches per adjacent pair, in `[0, 1]`; `0.0` under two folds.
    pub fn switch_rate(&self) -> f64 {
        if self.selections.len() < 2 {
            return 0.0;
        }
        self.switches as f64 / (self.selections.len() - 1) as f64
    }

    /// Longest run of one label, in folds; `0` when empty.
    pub fn longest_run(&self) -> usize {
        self.runs.iter().map(|r| r.length).max().unwrap_or(0)
    }

    /// The most-selected label's row, if any fold was supplied.
    pub fn modal(&self) -> Option<&ParamFrequency> {
        self.frequencies.first()
    }

    /// Modal share in `[0, 1]`; `0.0` when empty. Headline score.
    pub fn stability_score(&self) -> f64 {
        self.modal().map_or(0.0, |m| m.share)
    }

    /// Descriptive verdict; see [`StabilityVerdict`] thresholds.
    pub fn verdict(&self) -> StabilityVerdict {
        if self.fold_count() < MIN_FOLDS_FOR_VERDICT {
            return StabilityVerdict::InsufficientData;
        }
        let score = self.stability_score();
        if score >= STABLE_MODAL_SHARE {
            StabilityVerdict::Stable
        } else if score >= MODERATE_MODAL_SHARE {
            StabilityVerdict::Moderate
        } else {
            StabilityVerdict::Unstable
        }
    }

    /// One-line summary of selection facts; no profitability claim.
    pub fn summary_line(&self) -> String {
        match self.modal() {
            None => format!("{}: no folds supplied", self.strategy_name),
            Some(modal) => format!(
                "{}: {} in {}/{} folds ({}), {} distinct, {} switches, {}",
                self.strategy_name,
                modal.label,
                modal.folds_selected,
                self.fold_count(),
                modal.share_percent(),
                self.distinct_params(),
                self.switches,
                self.verdict().label(),
            ),
        }
    }
}

/// Aggregates selections into per-label rows, most-selected first.
fn build_frequencies(selections: &[FoldSelection]) -> Vec<ParamFrequency> {
    let total = selections.len();
    let mut rows: Vec<ParamFrequency> = Vec::new();
    let mut oos_sums: Vec<f64> = Vec::new();
    for selection in selections {
        let pos = rows.iter().position(|r| r.label == selection.param_label);
        let idx = match pos {
            Some(idx) => idx,
            None => {
                rows.push(ParamFrequency {
                    label: selection.param_label.clone(),
                    folds_selected: 0,
                    share: 0.0,
                    first_fold: selection.fold_index,
                    last_fold: selection.fold_index,
                    mean_oos_return: None,
                    positive_oos_folds: 0,
                    oos_folds: 0,
                });
                oos_sums.push(0.0);
                rows.len() - 1
            }
        };
        let row = &mut rows[idx];
        row.folds_selected += 1;
        row.first_fold = row.first_fold.min(selection.fold_index);
        row.last_fold = row.last_fold.max(selection.fold_index);
        if let Some(oos) = selection.oos_return {
            oos_sums[idx] += oos;
            row.oos_folds += 1;
            if oos > 0.0 {
                row.positive_oos_folds += 1;
            }
        }
    }
    for (row, sum) in rows.iter_mut().zip(oos_sums.iter()) {
        row.share = if total == 0 {
            0.0
        } else {
            row.folds_selected as f64 / total as f64
        };
        row.mean_oos_return = if row.oos_folds == 0 {
            None
        } else {
            Some(sum / row.oos_folds as f64)
        };
    }
    rows.sort_by(|a, b| {
        b.folds_selected
            .cmp(&a.folds_selected)
            .then_with(|| a.label.cmp(&b.label))
    });
    rows
}

/// Builds consecutive same-label runs and counts label switches.
fn build_runs(selections: &[FoldSelection]) -> (Vec<SelectionRun>, usize) {
    let mut runs: Vec<SelectionRun> = Vec::new();
    let mut switches = 0usize;
    for selection in selections {
        match runs.last_mut() {
            Some(run) if run.label == selection.param_label => {
                run.end_fold = selection.fold_index;
                run.length += 1;
            }
            _ => {
                if !runs.is_empty() {
                    switches += 1;
                }
                runs.push(SelectionRun {
                    label: selection.param_label.clone(),
                    start_fold: selection.fold_index,
                    end_fold: selection.fold_index,
                    length: 1,
                });
            }
        }
    }
    (runs, switches)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(fold: usize, label: &str, oos: Option<f64>) -> FoldSelection {
        FoldSelection::new(fold, label, None, oos)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    fn panel_of(labels: &[&str]) -> ParamStabilityPanel {
        let selections = labels
            .iter()
            .enumerate()
            .map(|(i, l)| sel(i, *l, None))
            .collect();
        ParamStabilityPanel::new("MA crossover", selections)
    }

    #[test]
    fn empty_panel_is_insufficient_and_safe() {
        let panel = ParamStabilityPanel::new("MA crossover", Vec::new());
        assert!(panel.is_empty());
        assert_eq!(panel.fold_count(), 0);
        assert!(panel.modal().is_none());
        assert!(close(panel.stability_score(), 0.0));
        assert!(close(panel.switch_rate(), 0.0));
        assert_eq!(panel.longest_run(), 0);
        assert_eq!(panel.verdict(), StabilityVerdict::InsufficientData);
        assert!(panel.summary_line().contains("no folds supplied"));
    }

    #[test]
    fn modal_share_and_frequencies_are_counted() {
        let rows = [("MA 9/21", Some(0.01)), ("MA 9/21", Some(-0.02))];
        let mut sels: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| sel(i, r.0, r.1))
            .collect();
        sels.push(sel(2, "MA 5/30", Some(0.03)));
        sels.push(sel(3, "MA 9/21", None));
        let panel = ParamStabilityPanel::new("MA crossover", selections);
        assert_eq!(panel.distinct_params(), 2);
        let modal = panel.modal().expect("modal row");
        assert_eq!(modal.label, "MA 9/21");
        assert_eq!(modal.folds_selected, 3);
        assert!(close(modal.share, 0.75));
        assert_eq!(modal.share_percent(), "75.0%");
        assert_eq!(modal.first_fold, 0);
        assert_eq!(modal.last_fold, 3);
        assert_eq!(panel.verdict(), StabilityVerdict::Stable);
    }

    #[test]
    fn oos_aggregates_use_supplied_values_only() {
        let oos = [Some(0.02), Some(-0.01), None];
        let sels = oos
            .iter()
            .enumerate()
            .map(|(i, o)| sel(i, "RSI14 <30 -> 60", *o))
            .collect();
        let panel = ParamStabilityPanel::new("RSI", sels);
        let row = &panel.frequencies()[0];
        assert_eq!(row.oos_folds, 2);
        assert_eq!(row.positive_oos_folds, 1);
        assert!(close(row.mean_oos_return.expect("mean"), 0.005));
    }

    #[test]
    fn switches_runs_and_churn_are_measured() {
        let panel = panel_of(&["A", "A", "B", "C", "B"]);
        assert_eq!(panel.switches(), 3);
        assert!(close(panel.switch_rate(), 0.75));
        assert_eq!(panel.runs().len(), 4);
        assert_eq!(panel.longest_run(), 2);
        assert_eq!(panel.runs()[0].end_fold, 1);
        // Modal share 2/5 = 0.4: moderate, not stable.
        assert_eq!(panel.verdict(), StabilityVerdict::Moderate);
    }

    #[test]
    fn every_fold_different_is_unstable() {
        let selections: Vec<FoldSelection> =
            (0..10).map(|i| sel(i, &format!("P{i}"), None)).collect();
        let panel = ParamStabilityPanel::new("MA crossover", selections);
        assert_eq!(panel.distinct_params(), 10);
        assert!(close(panel.stability_score(), 0.1));
        assert_eq!(panel.verdict(), StabilityVerdict::Unstable);
        assert_eq!(panel.switches(), 9);
    }

    #[test]
    fn input_is_sorted_and_duplicate_folds_keep_last() {
        let selections = vec![sel(2, "B", None), sel(0, "A", None), sel(2, "C", None)];
        let panel = ParamStabilityPanel::new("  RSI  ", selections);
        assert_eq!(panel.strategy_name, "RSI");
        assert_eq!(panel.fold_count(), 2);
        assert_eq!(panel.selections()[0].param_label, "A");
        assert_eq!(panel.selections()[1].param_label, "C");
        assert_eq!(panel.verdict(), StabilityVerdict::InsufficientData);
    }

    #[test]
    fn labels_and_non_finite_metrics_are_normalised() {
        let selection = FoldSelection::new(0, "   ", Some(f64::NAN), Some(f64::INFINITY));
        assert_eq!(selection.param_label, UNNAMED_LABEL);
        assert!(selection.train_metric.is_none());
        assert!(selection.oos_return.is_none());
        let panel = ParamStabilityPanel::new("", vec![selection]);
        assert_eq!(panel.strategy_name, UNNAMED_LABEL);
        assert!(panel.frequencies()[0].mean_oos_return.is_none());
    }

    #[test]
    fn frequency_ties_break_by_label_for_determinism() {
        let panel = panel_of(&["MA 21/50", "MA 5/21"]);
        assert_eq!(panel.frequencies()[0].label, "MA 21/50");
        assert_eq!(panel.frequencies()[1].label, "MA 5/21");
        let line = panel.summary_line();
        assert!(line.contains("MA crossover") && line.contains("2 distinct"));
        assert!(line.contains("1 switches"));
    }
}
