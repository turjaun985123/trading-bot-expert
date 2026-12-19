//! Parameter-grid heatmap cell model for walk-forward results.
//!
//! Pure data model for the MA fast/slow grid evaluated on each training
//! window: fast in `[5, 9, 12, 21]`, slow in `[21, 30, 50, 100]`, with
//! `fast < slow` required; other cells are masked and never selectable.
//! It only shapes already-measured metrics for display, computes no
//! strategy returns, and makes no profit claim. The selected cell is the
//! one chosen on train data only; OOS performance lives elsewhere.

/// Fast MA periods on the heatmap's row axis.
pub const FAST_PERIODS: [u32; 4] = [5, 9, 12, 21];
/// Slow MA periods on the heatmap's column axis.
pub const SLOW_PERIODS: [u32; 4] = [21, 30, 50, 100];

/// Diverging colour bucket for a cell, by sign and relative intensity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeatBucket {
    /// Masked cell (`fast >= slow`); not evaluated.
    Masked,
    /// No metric supplied for an otherwise valid cell.
    Missing,
    /// Negative metric, strongest quarter of the range.
    StrongNegative,
    /// Negative metric, weaker half of the range.
    WeakNegative,
    /// Metric at (or indistinguishably near) zero.
    Neutral,
    /// Positive metric, weaker half of the range.
    WeakPositive,
    /// Positive metric, strongest quarter of the range.
    StrongPositive,
}

/// One heatmap cell: a (fast, slow) pair and its measured train metric.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatCell {
    /// Fast MA period (row).
    pub fast: u32,
    /// Slow MA period (column).
    pub slow: u32,
    /// Measured train-window metric (e.g. net return fraction), if any.
    /// Non-finite values are normalised to `None` at construction.
    pub metric: Option<f64>,
    /// Number of closed trades behind `metric` on the train window.
    pub trades: u32,
    /// Whether this pair was selected on train data for the test fold.
    pub selected: bool,
}

impl HeatCell {
    /// Creates a cell, dropping non-finite metrics and clearing
    /// `selected` on masked (`fast >= slow`) cells.
    pub fn new(fast: u32, slow: u32, metric: Option<f64>, trades: u32, selected: bool) -> Self {
        let metric = metric.filter(|m| m.is_finite());
        Self {
            fast,
            slow,
            metric,
            trades,
            selected: selected && fast < slow && metric.is_some(),
        }
    }

    /// Whether this cell is masked because `fast >= slow`.
    pub fn is_masked(&self) -> bool {
        self.fast >= self.slow
    }
}

/// A full fast-by-slow heatmap grid with normalised cell intensities.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamHeatmap {
    cells: Vec<HeatCell>,
    min_metric: Option<f64>,
    max_metric: Option<f64>,
}

impl ParamHeatmap {
    /// Builds the canonical 4x4 grid, filling cells from `entries`.
    ///
    /// Entries outside the canonical axes are ignored; on duplicates the
    /// last entry wins. Valid cells with no entry render as missing.
    pub fn from_entries(entries: &[HeatCell]) -> Self {
        let mut cells = Vec::with_capacity(FAST_PERIODS.len() * SLOW_PERIODS.len());
        for &fast in &FAST_PERIODS {
            for &slow in &SLOW_PERIODS {
                let found = entries
                    .iter()
                    .rev()
                    .find(|c| c.fast == fast && c.slow == slow);
                let cell = match found {
                    Some(c) => HeatCell::new(fast, slow, c.metric, c.trades, c.selected),
                    None => HeatCell::new(fast, slow, None, 0, false),
                };
                cells.push(cell);
            }
        }
        // At most one selected cell: keep the first, clear the rest.
        let mut seen_selected = false;
        for cell in &mut cells {
            if cell.selected {
                if seen_selected {
                    cell.selected = false;
                }
                seen_selected = true;
            }
        }
        let mut min_metric: Option<f64> = None;
        let mut max_metric: Option<f64> = None;
        for cell in &cells {
            if let Some(m) = cell.metric {
                min_metric = Some(min_metric.map_or(m, |v| v.min(m)));
                max_metric = Some(max_metric.map_or(m, |v| v.max(m)));
            }
        }
        Self {
            cells,
            min_metric,
            max_metric,
        }
    }

    /// All cells in row-major order (fast rows, slow columns).
    pub fn cells(&self) -> &[HeatCell] {
        &self.cells
    }

    /// Looks up a cell by period pair, if it is on the canonical axes.
    pub fn cell(&self, fast: u32, slow: u32) -> Option<&HeatCell> {
        self.cells.iter().find(|c| c.fast == fast && c.slow == slow)
    }

    /// Smallest measured metric among valid cells, if any.
    pub fn min_metric(&self) -> Option<f64> {
        self.min_metric
    }

    /// Largest measured metric among valid cells, if any.
    pub fn max_metric(&self) -> Option<f64> {
        self.max_metric
    }

    /// Normalised intensity in `[0.0, 1.0]` across the measured range.
    ///
    /// Returns `None` for masked/missing cells. A single distinct value
    /// (zero range) maps to `0.5` so the cell still renders visibly.
    pub fn intensity(&self, cell: &HeatCell) -> Option<f64> {
        if cell.is_masked() {
            return None;
        }
        let metric = cell.metric?;
        let (min, max) = (self.min_metric?, self.max_metric?);
        if (max - min).abs() < f64::EPSILON {
            return Some(0.5);
        }
        Some(((metric - min) / (max - min)).clamp(0.0, 1.0))
    }

    /// Colour bucket for a cell, diverging around zero by intensity.
    pub fn bucket(&self, cell: &HeatCell) -> HeatBucket {
        if cell.is_masked() {
            return HeatBucket::Masked;
        }
        let Some(metric) = cell.metric else {
            return HeatBucket::Missing;
        };
        if metric.abs() < 1e-12 {
            return HeatBucket::Neutral;
        }
        let intensity = self.intensity(cell).unwrap_or(0.5);
        if metric > 0.0 {
            if intensity >= 0.75 {
                HeatBucket::StrongPositive
            } else {
                HeatBucket::WeakPositive
            }
        } else if intensity <= 0.25 {
            HeatBucket::StrongNegative
        } else {
            HeatBucket::WeakNegative
        }
    }

    /// The train-selected cell, if one was marked.
    pub fn selected_cell(&self) -> Option<&HeatCell> {
        self.cells.iter().find(|c| c.selected)
    }

    /// The valid cell with the highest measured metric, if any.
    ///
    /// Ties resolve to the first cell in row-major order (smallest fast,
    /// then smallest slow), matching a deterministic train-only pick.
    pub fn best_cell(&self) -> Option<&HeatCell> {
        let mut best: Option<&HeatCell> = None;
        for cell in self.cells.iter().filter(|c| !c.is_masked()) {
            if let Some(metric) = cell.metric {
                let better = best
                    .and_then(|b| b.metric)
                    .is_none_or(|bm| metric.total_cmp(&bm).is_gt());
                if better {
                    best = Some(cell);
                }
            }
        }
        best
    }

    /// Count of valid cells that carry a measured metric.
    pub fn measured_count(&self) -> usize {
        self.cells
            .iter()
            .filter(|c| !c.is_masked() && c.metric.is_some())
            .count()
    }

    /// Short axis/cell label, e.g. `"9/21"`.
    pub fn label(cell: &HeatCell) -> String {
        format!("{}/{}", cell.fast, cell.slow)
    }

    /// Tooltip text describing a cell honestly, including its limits.
    pub fn tooltip(&self, cell: &HeatCell) -> String {
        if cell.is_masked() {
            return format!("{}: not evaluated (fast >= slow)", Self::label(cell));
        }
        match cell.metric {
            None => format!("{}: no train metric recorded", Self::label(cell)),
            Some(m) => {
                let mut text = format!(
                    "{}: train metric {:+.2}%, {} trades",
                    Self::label(cell),
                    m * 100.0,
                    cell.trades
                );
                if cell.selected {
                    text.push_str(" (selected on train only)");
                }
                text
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ParamHeatmap {
        ParamHeatmap::from_entries(&[
            HeatCell::new(5, 21, Some(-0.10), 12, false),
            HeatCell::new(9, 21, Some(0.04), 8, true),
            HeatCell::new(9, 30, Some(0.01), 6, false),
            HeatCell::new(21, 100, Some(-0.02), 3, false),
        ])
    }

    #[test]
    fn grid_is_4x4_with_masked_diagonal_cells() {
        let map = sample();
        assert_eq!(map.cells().len(), 16);
        // fast=21, slow=21 is the only fast >= slow pair on these axes.
        let masked: Vec<_> = map.cells().iter().filter(|c| c.is_masked()).collect();
        assert_eq!(masked.len(), 1);
        assert_eq!((masked[0].fast, masked[0].slow), (21, 21));
        assert_eq!(map.bucket(masked[0]), HeatBucket::Masked);
    }

    #[test]
    fn intensity_normalises_across_measured_range() {
        let map = sample();
        let lo = map.cell(5, 21).expect("cell exists");
        let hi = map.cell(9, 21).expect("cell exists");
        assert!((map.intensity(lo).expect("intensity") - 0.0).abs() < 1e-9);
        assert!((map.intensity(hi).expect("intensity") - 1.0).abs() < 1e-9);
        assert_eq!(map.min_metric(), Some(-0.10));
        assert_eq!(map.max_metric(), Some(0.04));
        assert_eq!(map.measured_count(), 4);
    }

    #[test]
    fn buckets_diverge_by_sign_and_strength() {
        let map = sample();
        assert_eq!(
            map.bucket(map.cell(9, 21).expect("cell")),
            HeatBucket::StrongPositive
        );
        assert_eq!(
            map.bucket(map.cell(5, 21).expect("cell")),
            HeatBucket::StrongNegative
        );
        assert_eq!(
            map.bucket(map.cell(12, 50).expect("cell")),
            HeatBucket::Missing
        );
        let zero = ParamHeatmap::from_entries(&[HeatCell::new(5, 30, Some(0.0), 0, false)]);
        assert_eq!(
            zero.bucket(zero.cell(5, 30).expect("cell")),
            HeatBucket::Neutral
        );
    }

    #[test]
    fn selected_and_best_cells_are_reported() {
        let map = sample();
        let selected = map.selected_cell().expect("selected cell");
        assert_eq!((selected.fast, selected.slow), (9, 21));
        let best = map.best_cell().expect("best cell");
        assert_eq!((best.fast, best.slow), (9, 21));
    }

    #[test]
    fn duplicate_entries_last_wins_and_single_selection_kept() {
        let map = ParamHeatmap::from_entries(&[
            HeatCell::new(5, 21, Some(0.01), 1, true),
            HeatCell::new(5, 21, Some(0.02), 2, false),
            HeatCell::new(9, 21, Some(0.03), 3, true),
            HeatCell::new(12, 30, Some(0.04), 4, true),
        ]);
        let cell = map.cell(5, 21).expect("cell");
        assert!((cell.metric.expect("metric") - 0.02).abs() < 1e-12);
        assert_eq!(map.cells().iter().filter(|c| c.selected).count(), 1);
        let selected = map.selected_cell().expect("selected");
        assert_eq!((selected.fast, selected.slow), (9, 21));
    }

    #[test]
    fn non_finite_and_off_axis_entries_are_dropped() {
        let map = ParamHeatmap::from_entries(&[
            HeatCell::new(5, 21, Some(f64::NAN), 1, true),
            HeatCell::new(7, 21, Some(0.50), 1, true),
            HeatCell::new(21, 21, Some(0.50), 1, true),
        ]);
        assert_eq!(map.measured_count(), 0);
        assert!(map.selected_cell().is_none());
        assert!(map.best_cell().is_none());
        assert!(map.cell(7, 21).is_none());
    }

    #[test]
    fn single_value_range_maps_to_mid_intensity() {
        let map = ParamHeatmap::from_entries(&[HeatCell::new(5, 21, Some(-0.05), 2, false)]);
        let cell = map.cell(5, 21).expect("cell");
        assert!((map.intensity(cell).expect("intensity") - 0.5).abs() < 1e-12);
        assert_eq!(map.bucket(cell), HeatBucket::WeakNegative);
    }

    #[test]
    fn labels_and_tooltips_are_honest_and_specific() {
        let map = sample();
        let selected = map.cell(9, 21).expect("cell");
        assert_eq!(ParamHeatmap::label(selected), "9/21");
        let tip = map.tooltip(selected);
        assert!(tip.contains("+4.00%"), "tooltip was: {tip}");
        assert!(tip.contains("selected on train only"), "tooltip was: {tip}");
        let masked = map.cell(21, 21).expect("cell");
        assert!(map.tooltip(masked).contains("not evaluated"));
        let missing = map.cell(12, 50).expect("cell");
        assert!(map.tooltip(missing).contains("no train metric"));
    }
}
