//! Walk-forward fold selector state for the GUI model.
//!
//! Tracks which out-of-sample fold is currently shown (for example
//! one of the 8 folds from a 30-day train / 7-day test walk-forward)
//! and moves between folds with next/previous navigation that
//! *clamps* at both ends: pressing "next" on the last fold or
//! "previous" on the first fold stays put instead of wrapping
//! around. Pure state only — no I/O, no orders, and no claim about
//! the results of any fold; it only selects which measured fold the
//! panels display.

/// Outcome of a navigation attempt, so the GUI can decide whether a
/// repaint is needed and can hint when an end has been reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WfFoldNav {
    /// Selection moved from one fold index to another.
    Moved {
        /// Index selected before the move.
        from: usize,
        /// Index selected after the move.
        to: usize,
    },
    /// Already at the first or last fold; selection is unchanged
    /// because navigation clamps instead of wrapping.
    Clamped {
        /// Index that remains selected.
        at: usize,
    },
    /// There are no folds to select.
    NoFolds,
}

impl WfFoldNav {
    /// Whether the selected fold actually changed.
    pub fn changed(self) -> bool {
        matches!(self, WfFoldNav::Moved { .. })
    }
}

/// Selection state over `total` walk-forward folds.
///
/// Invariant: `selected` is `Some(index)` with `index < total`
/// whenever `total > 0`, and `None` when `total == 0`. Every
/// mutator preserves this invariant, including shrinking the fold
/// count below the current selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct WfFoldSelector {
    total: usize,
    selected: Option<usize>,
}

impl WfFoldSelector {
    /// Creates a selector over `total` folds, selecting the first
    /// fold when at least one exists.
    pub fn new(total: usize) -> Self {
        Self {
            total,
            selected: (total > 0).then_some(0),
        }
    }

    /// Creates a selector over `total` folds with `selected`
    /// clamped into range (`0` when there are no folds to clamp to
    /// is represented as no selection).
    pub fn with_selected(total: usize, selected: usize) -> Self {
        Self {
            total,
            selected: (total > 0).then(|| selected.min(total - 1)),
        }
    }

    /// Number of folds available to select.
    pub fn total(&self) -> usize {
        self.total
    }

    /// Zero-based index of the selected fold, if any.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// One-based number of the selected fold, for display labels.
    pub fn selected_number(&self) -> Option<usize> {
        self.selected.map(|index| index + 1)
    }

    /// Whether there is at least one fold to show.
    pub fn has_folds(&self) -> bool {
        self.total > 0
    }

    /// Whether "previous" can move (a fold exists before this one).
    pub fn can_prev(&self) -> bool {
        matches!(self.selected, Some(index) if index > 0)
    }

    /// Whether "next" can move (a fold exists after this one).
    pub fn can_next(&self) -> bool {
        matches!(self.selected, Some(index) if index + 1 < self.total)
    }

    /// Whether the first fold is selected.
    pub fn is_first(&self) -> bool {
        self.selected == Some(0)
    }

    /// Whether the last fold is selected.
    pub fn is_last(&self) -> bool {
        matches!(self.selected, Some(index) if index + 1 == self.total)
    }

    /// Moves to the next fold, clamping at the last fold.
    pub fn next_fold(&mut self) -> WfFoldNav {
        self.step_by(1)
    }

    /// Moves to the previous fold, clamping at the first fold.
    pub fn prev_fold(&mut self) -> WfFoldNav {
        self.step_by(-1)
    }

    /// Moves by `delta` folds (negative moves backwards), clamping
    /// the result into the valid range instead of wrapping.
    pub fn step_by(&mut self, delta: isize) -> WfFoldNav {
        let Some(from) = self.selected else {
            return WfFoldNav::NoFolds;
        };
        let last = (self.total - 1) as isize;
        let to = (from as isize).saturating_add(delta).clamp(0, last) as usize;
        self.selected = Some(to);
        if to == from {
            WfFoldNav::Clamped { at: from }
        } else {
            WfFoldNav::Moved { from, to }
        }
    }

    /// Selects `index`, clamped into range; returns the outcome.
    pub fn select(&mut self, index: usize) -> WfFoldNav {
        let Some(from) = self.selected else {
            return WfFoldNav::NoFolds;
        };
        let to = index.min(self.total - 1);
        self.selected = Some(to);
        if to == from {
            WfFoldNav::Clamped { at: from }
        } else {
            WfFoldNav::Moved { from, to }
        }
    }

    /// Jumps to the first fold.
    pub fn first(&mut self) -> WfFoldNav {
        self.select(0)
    }

    /// Jumps to the last fold.
    pub fn last(&mut self) -> WfFoldNav {
        self.select(usize::MAX)
    }

    /// Updates the fold count, e.g. after a re-run produces a
    /// different number of folds. The selection is kept when still
    /// valid, clamped to the new last fold when the count shrinks
    /// below it, cleared when the count becomes zero, and set to
    /// the first fold when folds appear after being empty.
    pub fn set_total(&mut self, total: usize) {
        self.total = total;
        self.selected = match (total, self.selected) {
            (0, _) => None,
            (_, None) => Some(0),
            (_, Some(index)) => Some(index.min(total - 1)),
        };
    }

    /// Position through the folds as a fraction in `0.0..=1.0`
    /// (first fold `0.0`, last fold `1.0`), for a progress
    /// indicator. `None` when there are no folds; a single fold is
    /// both first and last and reports `1.0`.
    pub fn progress(&self) -> Option<f64> {
        let index = self.selected?;
        if self.total <= 1 {
            return Some(1.0);
        }
        Some(index as f64 / (self.total - 1) as f64)
    }

    /// Display label such as `Fold 3 of 8`, or `No folds` when the
    /// walk-forward produced none.
    pub fn label(&self) -> String {
        match self.selected_number() {
            Some(number) => format!("Fold {number} of {}", self.total),
            None => "No folds".to_string(),
        }
    }

    /// Display-ready view of the selector for rendering prev/next
    /// buttons and the fold label.
    pub fn view(&self) -> WfFoldSelectorView {
        WfFoldSelectorView {
            label: self.label(),
            prev_enabled: self.can_prev(),
            next_enabled: self.can_next(),
            progress: self.progress(),
        }
    }
}

/// Render-ready snapshot of a [`WfFoldSelector`].
#[derive(Debug, Clone, PartialEq)]
pub struct WfFoldSelectorView {
    /// Label such as `Fold 3 of 8` or `No folds`.
    pub label: String,
    /// Whether the previous-fold button should be enabled.
    pub prev_enabled: bool,
    /// Whether the next-fold button should be enabled.
    pub next_enabled: bool,
    /// Progress fraction in `0.0..=1.0`, if any fold is selected.
    pub progress: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_selector_starts_on_first_fold() {
        let selector = WfFoldSelector::new(8);
        assert_eq!(selector.total(), 8);
        assert_eq!(selector.selected(), Some(0));
        assert_eq!(selector.selected_number(), Some(1));
        assert!(selector.has_folds());
        assert!(selector.is_first());
        assert!(!selector.is_last());
        assert!(!selector.can_prev());
        assert!(selector.can_next());
        assert_eq!(selector.label(), "Fold 1 of 8");
    }

    #[test]
    fn next_and_prev_move_one_fold_at_a_time() {
        let mut selector = WfFoldSelector::new(8);
        assert_eq!(selector.next_fold(), WfFoldNav::Moved { from: 0, to: 1 });
        assert_eq!(selector.next_fold(), WfFoldNav::Moved { from: 1, to: 2 });
        assert_eq!(selector.selected(), Some(2));
        assert!(selector.can_prev());
        assert_eq!(selector.prev_fold(), WfFoldNav::Moved { from: 2, to: 1 });
        assert_eq!(selector.label(), "Fold 2 of 8");
    }

    #[test]
    fn prev_clamps_at_first_fold_without_wrapping() {
        let mut selector = WfFoldSelector::new(8);
        let nav = selector.prev_fold();
        assert_eq!(nav, WfFoldNav::Clamped { at: 0 });
        assert!(!nav.changed());
        assert_eq!(selector.selected(), Some(0));
    }

    #[test]
    fn next_clamps_at_last_fold_without_wrapping() {
        let mut selector = WfFoldSelector::with_selected(8, 7);
        assert!(selector.is_last());
        assert!(!selector.can_next());
        let nav = selector.next_fold();
        assert_eq!(nav, WfFoldNav::Clamped { at: 7 });
        assert!(!nav.changed());
        assert_eq!(selector.selected(), Some(7));
        assert_eq!(selector.label(), "Fold 8 of 8");
    }

    #[test]
    fn empty_selector_has_no_selection() {
        let mut selector = WfFoldSelector::new(0);
        assert_eq!(selector.selected(), None);
        assert_eq!(selector.selected_number(), None);
        assert!(!selector.has_folds());
        assert!(!selector.can_prev());
        assert!(!selector.can_next());
        assert_eq!(selector.next_fold(), WfFoldNav::NoFolds);
        assert_eq!(selector.prev_fold(), WfFoldNav::NoFolds);
        assert_eq!(selector.select(3), WfFoldNav::NoFolds);
        assert_eq!(selector.progress(), None);
        assert_eq!(selector.label(), "No folds");
        assert_eq!(WfFoldSelector::default(), selector);
    }

    #[test]
    fn single_fold_clamps_in_both_directions() {
        let mut selector = WfFoldSelector::new(1);
        assert!(selector.is_first());
        assert!(selector.is_last());
        assert_eq!(selector.next_fold(), WfFoldNav::Clamped { at: 0 });
        assert_eq!(selector.prev_fold(), WfFoldNav::Clamped { at: 0 });
        let progress = selector.progress().unwrap_or(-1.0);
        assert!((progress - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn select_and_step_by_clamp_into_range() {
        let mut selector = WfFoldSelector::new(8);
        assert_eq!(selector.select(100), WfFoldNav::Moved { from: 0, to: 7 });
        assert_eq!(selector.step_by(-100), WfFoldNav::Moved { from: 7, to: 0 });
        assert_eq!(selector.step_by(3), WfFoldNav::Moved { from: 0, to: 3 });
        assert_eq!(selector.step_by(0), WfFoldNav::Clamped { at: 3 });
        assert_eq!(WfFoldSelector::with_selected(8, 99).selected(), Some(7));
    }

    #[test]
    fn first_and_last_jump_to_ends() {
        let mut selector = WfFoldSelector::with_selected(8, 4);
        assert_eq!(selector.last(), WfFoldNav::Moved { from: 4, to: 7 });
        assert_eq!(selector.first(), WfFoldNav::Moved { from: 7, to: 0 });
        assert_eq!(selector.first(), WfFoldNav::Clamped { at: 0 });
    }

    #[test]
    fn set_total_keeps_clamps_clears_and_restores_selection() {
        let mut selector = WfFoldSelector::with_selected(8, 6);
        selector.set_total(10);
        assert_eq!(selector.selected(), Some(6));
        selector.set_total(4);
        assert_eq!(selector.selected(), Some(3));
        assert!(selector.is_last());
        selector.set_total(0);
        assert_eq!(selector.selected(), None);
        selector.set_total(8);
        assert_eq!(selector.selected(), Some(0));
    }

    #[test]
    fn progress_and_view_reflect_position() {
        let selector = WfFoldSelector::with_selected(8, 7);
        let progress = selector.progress().unwrap_or(-1.0);
        assert!((progress - 1.0).abs() < f64::EPSILON);
        let middle = WfFoldSelector::with_selected(5, 2);
        let middle_progress = middle.progress().unwrap_or(-1.0);
        assert!((middle_progress - 0.5).abs() < f64::EPSILON);
        let view = middle.view();
        assert_eq!(view.label, "Fold 3 of 5");
        assert!(view.prev_enabled);
        assert!(view.next_enabled);
        let empty_view = WfFoldSelector::new(0).view();
        assert!(!empty_view.prev_enabled);
        assert!(!empty_view.next_enabled);
        assert_eq!(empty_view.progress, None);
    }
}
