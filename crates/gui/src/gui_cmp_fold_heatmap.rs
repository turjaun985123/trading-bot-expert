//! Fold-by-strategy return heatmap cell model for strategy comparison.
//!
//! Rows are walk-forward folds (train 30d / test 7d / step 7d, recorded
//! BTCUSDT 15m); columns are MA crossover, RSI mean-reversion, RSI with
//! a regime filter, and buy-and-hold. Each cell holds the measured
//! out-of-sample net return fraction after costs, plus its trade count.
//! Display shaping only: no signals, no orders, no profit claim. A green
//! column records one window, not a forecast; missing folds stay
//! missing, and compounding requires every fold present.

/// Strategies compared as heatmap columns, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StrategyColumn {
    MaCrossover,
    RsiMeanReversion,
    RsiRegime,
    BuyAndHold,
}

impl StrategyColumn {
    pub const ALL: [StrategyColumn; 4] = [
        StrategyColumn::MaCrossover,
        StrategyColumn::RsiMeanReversion,
        StrategyColumn::RsiRegime,
        StrategyColumn::BuyAndHold,
    ];

    pub fn header(self) -> &'static str {
        match self {
            StrategyColumn::MaCrossover => "MA xover",
            StrategyColumn::RsiMeanReversion => "RSI",
            StrategyColumn::RsiRegime => "RSI+regime",
            StrategyColumn::BuyAndHold => "Buy & hold",
        }
    }

    /// Whether this is a strategy, not the ungated benchmark.
    pub fn is_strategy(self) -> bool {
        !matches!(self, StrategyColumn::BuyAndHold)
    }
}

/// Sign class of a cell, for its diverging colour. Classes come from
/// fixed thresholds ([`SignThresholds`]), not the observed range, so
/// the same return always renders the same class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignClass {
    Missing,
    StrongNegative,
    Negative,
    Flat,
    Positive,
    StrongPositive,
}

impl SignClass {
    /// Whether the class is a strictly positive return.
    pub fn is_positive(self) -> bool {
        matches!(self, SignClass::Positive | SignClass::StrongPositive)
    }

    /// Whether the class is a strictly negative return.
    pub fn is_negative(self) -> bool {
        matches!(self, SignClass::Negative | SignClass::StrongNegative)
    }

    pub fn label(self) -> &'static str {
        match self {
            SignClass::Missing => "no data",
            SignClass::StrongNegative => "strong loss",
            SignClass::Negative => "loss",
            SignClass::Flat => "flat",
            SignClass::Positive => "gain",
            SignClass::StrongPositive => "strong gain",
        }
    }
}

/// Return thresholds separating the [`SignClass`] bands. Defaults: a
/// flat band of +/-5 bps (0.0005), so cost-scale noise renders neither
/// as win nor loss, and a strong band from +/-2% per 7-day test fold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignThresholds {
    pub flat_eps: f64,
    pub strong_abs: f64,
}

impl Default for SignThresholds {
    fn default() -> Self {
        Self {
            flat_eps: 0.0005,
            strong_abs: 0.02,
        }
    }
}

impl SignThresholds {
    /// Creates thresholds, sanitising non-finite or misordered inputs so
    /// classification is always total.
    pub fn new(flat_eps: f64, strong_abs: f64) -> Self {
        let defaults = Self::default();
        let flat_eps = if flat_eps.is_finite() && flat_eps >= 0.0 {
            flat_eps
        } else {
            defaults.flat_eps
        };
        let strong_abs = if strong_abs.is_finite() && strong_abs > flat_eps {
            strong_abs
        } else {
            defaults.strong_abs.max(flat_eps + f64::EPSILON)
        };
        Self {
            flat_eps,
            strong_abs,
        }
    }

    /// Classifies one measured return fraction.
    pub fn classify(&self, return_frac: f64) -> SignClass {
        if !return_frac.is_finite() {
            SignClass::Missing
        } else if return_frac >= self.strong_abs {
            SignClass::StrongPositive
        } else if return_frac > self.flat_eps {
            SignClass::Positive
        } else if return_frac <= -self.strong_abs {
            SignClass::StrongNegative
        } else if return_frac < -self.flat_eps {
            SignClass::Negative
        } else {
            SignClass::Flat
        }
    }
}

/// One heatmap cell: a fold, a strategy, and its measured OOS result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldCell {
    pub fold_index: u32,
    pub strategy: StrategyColumn,
    /// Measured OOS net return fraction after costs. Non-finite values
    /// normalise to `None` so they render missing, never as zero.
    pub return_frac: Option<f64>,
    pub trades: u32,
}

impl FoldCell {
    /// Creates a cell, dropping a non-finite return to `None`.
    pub fn new(
        fold_index: u32,
        strategy: StrategyColumn,
        return_frac: Option<f64>,
        trades: u32,
    ) -> Self {
        Self {
            fold_index,
            strategy,
            return_frac: return_frac.filter(|r| r.is_finite()),
            trades,
        }
    }
}

/// Per-column tallies over all folds, for the heatmap footer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColumnSummary {
    pub positive_folds: usize,
    pub negative_folds: usize,
    pub flat_folds: usize,
    pub missing_folds: usize,
    pub mean_return: Option<f64>,
    pub compounded_return: Option<f64>,
}

/// A full fold-by-strategy heatmap with sign classes and intensities.
#[derive(Debug, Clone, PartialEq)]
pub struct FoldHeatmap {
    cells: Vec<FoldCell>,
    fold_count: usize,
    thresholds: SignThresholds,
    max_abs_return: Option<f64>,
}

impl FoldHeatmap {
    /// Builds a `fold_count` by 4 grid from `entries` (default
    /// thresholds). Entries beyond `fold_count` are ignored, duplicates
    /// resolve last-wins, and unfilled cells render as missing.
    pub fn from_entries(fold_count: usize, entries: &[FoldCell]) -> Self {
        Self::with_thresholds(fold_count, entries, SignThresholds::default())
    }

    /// Like [`FoldHeatmap::from_entries`], with custom sign thresholds.
    pub fn with_thresholds(
        fold_count: usize,
        entries: &[FoldCell],
        thresholds: SignThresholds,
    ) -> Self {
        let mut cells = Vec::with_capacity(fold_count * StrategyColumn::ALL.len());
        for fold in 0..fold_count {
            for strategy in StrategyColumn::ALL {
                let found = entries
                    .iter()
                    .rev()
                    .find(|c| c.fold_index as usize == fold && c.strategy == strategy);
                let cell = match found {
                    Some(c) => FoldCell::new(fold as u32, strategy, c.return_frac, c.trades),
                    None => FoldCell::new(fold as u32, strategy, None, 0),
                };
                cells.push(cell);
            }
        }
        let max_abs_return = cells
            .iter()
            .filter_map(|c| c.return_frac)
            .map(f64::abs)
            .reduce(f64::max);
        Self {
            cells,
            fold_count,
            thresholds,
            max_abs_return,
        }
    }

    /// All cells in row-major order (fold rows, strategy columns).
    pub fn cells(&self) -> &[FoldCell] {
        &self.cells
    }

    /// Looks up a cell by fold and strategy, if the fold is in range.
    pub fn cell(&self, fold_index: u32, strategy: StrategyColumn) -> Option<&FoldCell> {
        self.cells
            .iter()
            .find(|c| c.fold_index == fold_index && c.strategy == strategy)
    }

    /// Sign class of a cell; missing is [`SignClass::Missing`], not flat.
    pub fn sign_class(&self, cell: &FoldCell) -> SignClass {
        match cell.return_frac {
            Some(r) => self.thresholds.classify(r),
            None => SignClass::Missing,
        }
    }

    /// Colour intensity in `[0.0, 1.0]`: magnitude relative to the
    /// largest in the grid (shared scale). `None` if missing.
    pub fn intensity(&self, cell: &FoldCell) -> Option<f64> {
        let value = cell.return_frac?;
        let max_abs = self.max_abs_return?;
        if max_abs < f64::EPSILON {
            return Some(0.0);
        }
        Some((value.abs() / max_abs).clamp(0.0, 1.0))
    }

    /// Tallies and aggregates for one strategy column.
    pub fn column_summary(&self, strategy: StrategyColumn) -> ColumnSummary {
        let mut summary = ColumnSummary {
            positive_folds: 0,
            negative_folds: 0,
            flat_folds: 0,
            missing_folds: 0,
            mean_return: None,
            compounded_return: None,
        };
        let (mut sum, mut measured, mut growth) = (0.0, 0usize, 1.0);
        for cell in self.cells.iter().filter(|c| c.strategy == strategy) {
            match self.sign_class(cell) {
                SignClass::Missing => summary.missing_folds += 1,
                SignClass::Flat => summary.flat_folds += 1,
                class if class.is_positive() => summary.positive_folds += 1,
                _ => summary.negative_folds += 1,
            }
            if let Some(r) = cell.return_frac {
                sum += r;
                measured += 1;
                // Long-only returns cannot fall below -100%; clamp the
                // growth factor at zero rather than flipping its sign.
                growth *= (1.0 + r).max(0.0);
            }
        }
        if measured > 0 {
            summary.mean_return = Some(sum / measured as f64);
        }
        if self.fold_count > 0 && measured == self.fold_count {
            summary.compounded_return = Some(growth - 1.0);
        }
        summary
    }

    /// Pass gate: `Some(true)` only if compounded OOS return over every
    /// fold is positive after costs; `None` if folds are missing or for
    /// the ungated benchmark. A negative verdict stays negative.
    pub fn passes_gate(&self, strategy: StrategyColumn) -> Option<bool> {
        if !strategy.is_strategy() {
            return None;
        }
        self.column_summary(strategy)
            .compounded_return
            .map(|r| r > 0.0)
    }

    /// Tooltip text stating the measured value and its limits plainly.
    pub fn tooltip(&self, cell: &FoldCell) -> String {
        let head = format!("fold {} / {}", cell.fold_index + 1, cell.strategy.header());
        match cell.return_frac {
            None => format!("{head}: no OOS result recorded"),
            Some(r) => format!(
                "{head}: {:+.2}% net OOS ({}), {} trades; \
                 one recorded test window, not a forecast",
                r * 100.0,
                self.sign_class(cell).label(),
                cell.trades
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> FoldHeatmap {
        use StrategyColumn::{BuyAndHold, MaCrossover, RsiMeanReversion};
        FoldHeatmap::from_entries(
            3,
            &[
                FoldCell::new(0, MaCrossover, Some(0.03), 4),
                FoldCell::new(0, RsiMeanReversion, Some(-0.01), 2),
                FoldCell::new(0, BuyAndHold, Some(0.02), 0),
                FoldCell::new(1, MaCrossover, Some(-0.025), 5),
                FoldCell::new(1, RsiMeanReversion, Some(0.0002), 1),
                FoldCell::new(1, BuyAndHold, Some(-0.04), 0),
                FoldCell::new(2, MaCrossover, Some(0.005), 3),
                FoldCell::new(2, RsiMeanReversion, Some(0.01), 2),
                FoldCell::new(2, BuyAndHold, Some(0.01), 0),
            ],
        )
    }

    #[test]
    fn grid_is_fold_by_strategy_row_major() {
        let map = sample();
        assert_eq!(map.cells().len(), 12);
        assert_eq!(map.cells()[0].strategy, StrategyColumn::MaCrossover);
        // RSI+regime was never supplied: every such cell is missing.
        assert_eq!(
            map.cells()
                .iter()
                .filter(|c| c.return_frac.is_some())
                .count(),
            9
        );
        let missing = map.cell(0, StrategyColumn::RsiRegime).expect("cell");
        assert_eq!(map.sign_class(missing), SignClass::Missing);
        assert!(map.intensity(missing).is_none());
        assert!(map.cell(3, StrategyColumn::MaCrossover).is_none());
    }

    #[test]
    fn sign_classes_follow_fixed_thresholds() {
        let t = SignThresholds::default();
        assert_eq!(t.classify(0.02), SignClass::StrongPositive);
        assert_eq!(t.classify(0.019), SignClass::Positive);
        assert_eq!(t.classify(0.0005), SignClass::Flat);
        assert_eq!(t.classify(0.0), SignClass::Flat);
        assert_eq!(t.classify(-0.0005), SignClass::Flat);
        assert_eq!(t.classify(-0.001), SignClass::Negative);
        assert_eq!(t.classify(-0.02), SignClass::StrongNegative);
        assert_eq!(t.classify(f64::NAN), SignClass::Missing);
        assert!(!SignClass::Flat.is_positive());
        assert!(!SignClass::Missing.is_negative());
        // Bad threshold inputs are sanitised, classification stays total.
        let t = SignThresholds::new(f64::NAN, -1.0);
        assert!((t.flat_eps - 0.0005).abs() < 1e-12);
        assert!((t.strong_abs - 0.02).abs() < 1e-12);
        let wide = SignThresholds::new(0.05, 0.01);
        assert!(wide.strong_abs > wide.flat_eps);
        assert_eq!(wide.classify(0.03), SignClass::Flat);
    }

    #[test]
    fn intensity_is_shared_across_columns() {
        let map = sample();
        // Largest magnitude anywhere is buy-and-hold's -4% in fold 1.
        let strongest = map.cell(1, StrategyColumn::BuyAndHold).expect("cell");
        assert!((map.intensity(strongest).expect("intensity") - 1.0).abs() < 1e-12);
        let half = map.cell(0, StrategyColumn::BuyAndHold).expect("cell");
        assert!((map.intensity(half).expect("intensity") - 0.5).abs() < 1e-12);
        let zeros = FoldHeatmap::from_entries(
            1,
            &[FoldCell::new(0, StrategyColumn::MaCrossover, Some(0.0), 0)],
        );
        let cell = zeros.cell(0, StrategyColumn::MaCrossover).expect("cell");
        assert!((zeros.intensity(cell).expect("intensity") - 0.0).abs() < 1e-12);
    }

    #[test]
    fn column_summary_tallies_and_compounds() {
        let map = sample();
        let ma = map.column_summary(StrategyColumn::MaCrossover);
        assert_eq!((ma.positive_folds, ma.negative_folds), (2, 1));
        assert_eq!((ma.flat_folds, ma.missing_folds), (0, 0));
        let expected = 1.03 * 0.975 * 1.005 - 1.0;
        let compounded = ma.compounded_return.expect("complete column");
        assert!((compounded - expected).abs() < 1e-12);
        let mean = ma.mean_return.expect("measured column");
        assert!((mean - (0.03 - 0.025 + 0.005) / 3.0).abs() < 1e-12);
        let rsi = map.column_summary(StrategyColumn::RsiMeanReversion);
        assert_eq!(
            (rsi.positive_folds, rsi.flat_folds, rsi.negative_folds),
            (1, 1, 1)
        );
    }

    #[test]
    fn missing_folds_block_compound_and_gate() {
        let map = sample();
        let regime = map.column_summary(StrategyColumn::RsiRegime);
        assert_eq!(regime.missing_folds, 3);
        assert!(regime.mean_return.is_none());
        assert!(regime.compounded_return.is_none());
        assert_eq!(map.passes_gate(StrategyColumn::RsiRegime), None);
        // The benchmark is never gated, even with complete data.
        assert_eq!(map.passes_gate(StrategyColumn::BuyAndHold), None);
        assert!(!StrategyColumn::BuyAndHold.is_strategy());
        // Gate: MA compounds to about +0.93%; RSI to about -0.01%.
        assert_eq!(map.passes_gate(StrategyColumn::MaCrossover), Some(true));
        assert_eq!(
            map.passes_gate(StrategyColumn::RsiMeanReversion),
            Some(false)
        );
        let empty = FoldHeatmap::from_entries(0, &[]);
        assert_eq!(empty.passes_gate(StrategyColumn::MaCrossover), None);
        assert_eq!(empty.cells().len(), 0);
    }

    #[test]
    fn duplicates_last_wins_and_out_of_range_ignored() {
        let map = FoldHeatmap::from_entries(
            1,
            &[
                FoldCell::new(0, StrategyColumn::MaCrossover, Some(0.01), 1),
                FoldCell::new(0, StrategyColumn::MaCrossover, Some(-0.03), 2),
                FoldCell::new(9, StrategyColumn::MaCrossover, Some(0.50), 9),
                FoldCell::new(0, StrategyColumn::RsiRegime, Some(f64::INFINITY), 1),
            ],
        );
        let cell = map.cell(0, StrategyColumn::MaCrossover).expect("cell");
        assert!((cell.return_frac.expect("return") + 0.03).abs() < 1e-12);
        assert_eq!(cell.trades, 2);
        let regime = map.cell(0, StrategyColumn::RsiRegime).expect("cell");
        assert_eq!(map.sign_class(regime), SignClass::Missing);
    }

    #[test]
    fn tooltips_are_honest() {
        let map = sample();
        let best = map.cell(0, StrategyColumn::MaCrossover).expect("cell");
        let tip = map.tooltip(best);
        assert!(tip.contains("fold 1 / MA xover"), "tooltip was: {tip}");
        assert!(tip.contains("+3.00%"), "tooltip was: {tip}");
        assert!(tip.contains("not a forecast"), "tooltip was: {tip}");
        let missing = map.cell(2, StrategyColumn::RsiRegime).expect("cell");
        assert!(map.tooltip(missing).contains("no OOS result"));
        assert_eq!(SignClass::StrongNegative.label(), "strong loss");
    }
}
