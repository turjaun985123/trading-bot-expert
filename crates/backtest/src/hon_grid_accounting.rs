//! Honesty accounting for how many parameter combinations were tried.
//!
//! Step 5 compares three selectable strategy families by walk-forward
//! (train 30d / test 7d / step 7d, 47 folds, parameters selected on the
//! train window only):
//!
//! - MA crossover: fast `[5, 9, 12, 21]` x slow `[21, 30, 50, 100]`
//!   with `fast < slow` — 15 pairs.
//! - RSI mean-reversion: period `[7, 14]` x buy-cross-below
//!   `[25, 30, 35]` x exit `[50, 60]` — 12 combinations (stop-loss
//!   300 bps and max-hold 96 bars are fixed rules, not grid axes).
//! - RSI + regime filter: the same 12 x 3 regime filters (EMA200 slope
//!   up over 96 bars, ADX14 < 25 ranging, ATR14/close <= 0.004) —
//!   36 combinations.
//!
//! That is `15 + 12 + 36 = 63` selectable combinations. Buy-and-hold is
//! a benchmark evaluated once per fold; it is never selected, so it is
//! counted separately and never folded into the 63.
//!
//! Why count this at all: every combination tried is a chance to get
//! lucky on the train window. Reporting only the winning parameters
//! without the size of the grid they won against overstates the
//! evidence. This module makes the denominator explicit — total
//! combinations, train evaluations (`combinations x folds`), and
//! selection events (one per family per fold) — so any reader can see
//! how much selection pressure produced the reported out-of-sample
//! numbers. It makes no profitability claim; a strategy still passes
//! only if its out-of-sample compounded return is positive after costs.

/// Number of MA-crossover pairs in the Step 5 grid (fast < slow).
pub const MA_COMBOS: usize = 15;
/// Number of RSI mean-reversion combinations in the Step 5 grid.
pub const RSI_COMBOS: usize = 12;
/// Number of RSI + regime-filter combinations in the Step 5 grid.
pub const RSI_REGIME_COMBOS: usize = 36;
/// Total selectable combinations across all families: 15 + 12 + 36.
pub const TOTAL_COMBOS: usize = MA_COMBOS + RSI_COMBOS + RSI_REGIME_COMBOS;
/// Walk-forward folds in Step 5 (train 30d / test 7d / step 7d).
pub const STEP5_FOLDS: usize = 47;
/// Cost-sensitivity levels reported per selection (0/5/10/15/20 bps).
pub const SENSITIVITY_LEVELS: usize = 5;

/// One selectable strategy family's share of the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FamilyAccounting {
    /// Human-readable family name, e.g. `"ma_crossover"`.
    pub name: &'static str,
    /// Parameter combinations tried in this family.
    pub combos: usize,
}

impl FamilyAccounting {
    /// Creates a family entry. `combos` may be zero only for a family
    /// that was declared but not run; validation rejects it in a grid
    /// that claims to be the Step 5 grid.
    pub fn new(name: &'static str, combos: usize) -> Self {
        Self { name, combos }
    }

    /// Train-window evaluations for this family: every combination is
    /// scored once per fold before one is selected.
    pub fn train_evaluations(&self, folds: usize) -> usize {
        self.combos.saturating_mul(folds)
    }

    /// Fraction of the whole grid this family represents, in `0.0..=1.0`.
    /// Returns `0.0` when `total_combos` is zero instead of dividing by it.
    pub fn grid_share(&self, total_combos: usize) -> f64 {
        if total_combos == 0 {
            return 0.0;
        }
        self.combos as f64 / total_combos as f64
    }
}

/// Why a grid accounting failed validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridAccountingError {
    /// No folds: selection never happened, so counts are meaningless.
    ZeroFolds,
    /// No families were declared.
    NoFamilies,
    /// A declared family tried zero combinations.
    EmptyFamily(&'static str),
    /// Family combination counts do not sum to the claimed total.
    TotalMismatch {
        /// Sum of the family combination counts.
        summed: usize,
        /// Total the caller claimed.
        claimed: usize,
    },
}

impl std::fmt::Display for GridAccountingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ZeroFolds => write!(f, "grid accounting requires at least one fold"),
            Self::NoFamilies => write!(f, "grid accounting requires at least one family"),
            Self::EmptyFamily(name) => write!(f, "family {name} declares zero combinations"),
            Self::TotalMismatch { summed, claimed } => write!(
                f,
                "family combinations sum to {summed}, not the claimed {claimed}"
            ),
        }
    }
}

impl std::error::Error for GridAccountingError {}

/// Full accounting of combinations tried, evaluations run, and
/// selection events performed for one walk-forward comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridAccounting {
    families: Vec<FamilyAccounting>,
    folds: usize,
    sensitivity_levels: usize,
}

impl GridAccounting {
    /// Builds an accounting from explicit families, fold count, and
    /// cost-sensitivity level count. Sensitivity levels re-price a
    /// finished selection; they are not extra selection chances and
    /// are therefore tracked apart from train evaluations.
    pub fn new(
        families: Vec<FamilyAccounting>,
        folds: usize,
        sensitivity_levels: usize,
    ) -> Result<Self, GridAccountingError> {
        if folds == 0 {
            return Err(GridAccountingError::ZeroFolds);
        }
        if families.is_empty() {
            return Err(GridAccountingError::NoFamilies);
        }
        if let Some(empty) = families.iter().find(|family| family.combos == 0) {
            return Err(GridAccountingError::EmptyFamily(empty.name));
        }
        Ok(Self {
            families,
            folds,
            sensitivity_levels,
        })
    }

    /// The Step 5 grid exactly as specified: 15 + 12 + 36 = 63
    /// combinations, 47 folds, 5 cost-sensitivity levels.
    pub fn step5() -> Self {
        Self {
            families: vec![
                FamilyAccounting::new("ma_crossover", MA_COMBOS),
                FamilyAccounting::new("rsi_mean_reversion", RSI_COMBOS),
                FamilyAccounting::new("rsi_regime_filter", RSI_REGIME_COMBOS),
            ],
            folds: STEP5_FOLDS,
            sensitivity_levels: SENSITIVITY_LEVELS,
        }
    }

    /// The declared families, in declaration order.
    pub fn families(&self) -> &[FamilyAccounting] {
        &self.families
    }

    /// Walk-forward folds over which selection was repeated.
    pub fn folds(&self) -> usize {
        self.folds
    }

    /// Total selectable combinations tried across all families.
    pub fn total_combos(&self) -> usize {
        self.families.iter().map(|family| family.combos).sum()
    }

    /// Checks the family counts sum to `claimed_total`. Use this to
    /// pin a report's headline number (63 for Step 5) to the grid
    /// that actually ran, so the two cannot silently drift apart.
    pub fn verify_total(&self, claimed_total: usize) -> Result<(), GridAccountingError> {
        let summed = self.total_combos();
        if summed == claimed_total {
            Ok(())
        } else {
            Err(GridAccountingError::TotalMismatch {
                summed,
                claimed: claimed_total,
            })
        }
    }

    /// Selection events: one winning combination is picked per family
    /// per fold, so Step 5 performs `3 x 47 = 141` selections. Each
    /// event is a fresh chance for train-window luck to be mistaken
    /// for edge, which is why out-of-sample results are the verdict.
    pub fn selection_events(&self) -> usize {
        self.families.len().saturating_mul(self.folds)
    }

    /// Train-window evaluations: every combination scored in every
    /// fold. Step 5: `63 x 47 = 2961` (705 MA + 564 RSI + 1692
    /// RSI+regime). This is the real multiple-testing denominator.
    pub fn train_evaluations(&self) -> usize {
        self.total_combos().saturating_mul(self.folds)
    }

    /// Train evaluations for one named family, or `None` if absent.
    pub fn family_train_evaluations(&self, name: &str) -> Option<usize> {
        self.families
            .iter()
            .find(|family| family.name == name)
            .map(|family| family.train_evaluations(self.folds))
    }

    /// Buy-and-hold benchmark evaluations: once per fold, never
    /// selected, deliberately excluded from [`Self::total_combos`].
    pub fn benchmark_evaluations(&self) -> usize {
        self.folds
    }

    /// Cost-sensitivity re-pricings: each selection re-reported at
    /// every sensitivity level. These add no selection pressure —
    /// the parameters are already frozen — so they are not counted
    /// as combinations tried.
    pub fn sensitivity_evaluations(&self) -> usize {
        self.selection_events()
            .saturating_mul(self.sensitivity_levels)
    }

    /// Combinations competing in an average selection event. For
    /// Step 5 this is `63 / 3 = 21`; the largest family (36) faces
    /// more than twice the selection pressure of the smallest (15),
    /// which readers should keep in mind when comparing families.
    pub fn mean_combos_per_selection(&self) -> f64 {
        if self.families.is_empty() {
            return 0.0;
        }
        self.total_combos() as f64 / self.families.len() as f64
    }

    /// Bonferroni per-comparison significance level for a family-wise
    /// `alpha` across all combinations tried: `alpha / total_combos`.
    /// Illustrative only — walk-forward folds overlap and combinations
    /// are correlated, so this is a conservative honesty yardstick,
    /// not a formal significance test. Returns `0.0` for empty grids.
    pub fn bonferroni_alpha(&self, alpha: f64) -> f64 {
        let total = self.total_combos();
        if total == 0 || !alpha.is_finite() {
            return 0.0;
        }
        (alpha / total as f64).clamp(0.0, 1.0)
    }

    /// Expected number of combinations that would clear a per-test
    /// threshold `alpha` by pure chance under the null:
    /// `total_combos x alpha`. At `alpha = 0.05` Step 5 expects about
    /// 3.15 false positives per fold from luck alone — the reason a
    /// single good train score proves nothing.
    pub fn expected_false_positives(&self, alpha: f64) -> f64 {
        if !alpha.is_finite() {
            return 0.0;
        }
        self.total_combos() as f64 * alpha.clamp(0.0, 1.0)
    }

    /// Plain-text accounting lines for reports. States counts only;
    /// contains no return figures and no profitability claim.
    pub fn report_lines(&self) -> Vec<String> {
        let mut lines = Vec::with_capacity(self.families.len() + 4);
        for family in &self.families {
            lines.push(format!(
                "{}: {} combos ({:.1}% of grid), {} train evaluations",
                family.name,
                family.combos,
                family.grid_share(self.total_combos()) * 100.0,
                family.train_evaluations(self.folds),
            ));
        }
        lines.push(format!(
            "total selectable combos tried: {}",
            self.total_combos()
        ));
        lines.push(format!(
            "selection events: {} ({} families x {} folds)",
            self.selection_events(),
            self.families.len(),
            self.folds,
        ));
        lines.push(format!(
            "train evaluations: {} ({} combos x {} folds)",
            self.train_evaluations(),
            self.total_combos(),
            self.folds,
        ));
        lines.push(format!(
            "buy-and-hold benchmark evaluations (never selected): {}",
            self.benchmark_evaluations()
        ));
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn step5_total_is_sixty_three() {
        let grid = GridAccounting::step5();
        assert_eq!(MA_COMBOS + RSI_COMBOS + RSI_REGIME_COMBOS, 63);
        assert_eq!(TOTAL_COMBOS, 63);
        assert_eq!(grid.total_combos(), 63);
        assert!(grid.verify_total(63).is_ok());
    }

    #[test]
    fn step5_family_counts_match_spec() {
        let grid = GridAccounting::step5();
        let counts: Vec<usize> = grid.families().iter().map(|f| f.combos).collect();
        assert_eq!(counts, vec![15, 12, 36]);
        assert_eq!(grid.folds(), 47);
    }

    #[test]
    fn train_evaluations_multiply_combos_by_folds() {
        let grid = GridAccounting::step5();
        assert_eq!(grid.train_evaluations(), 63 * 47);
        assert_eq!(grid.family_train_evaluations("ma_crossover"), Some(705));
        assert_eq!(
            grid.family_train_evaluations("rsi_mean_reversion"),
            Some(564)
        );
        assert_eq!(
            grid.family_train_evaluations("rsi_regime_filter"),
            Some(1692)
        );
        assert_eq!(705 + 564 + 1692, grid.train_evaluations());
        assert_eq!(grid.family_train_evaluations("unknown"), None);
    }

    #[test]
    fn selection_events_are_one_per_family_per_fold() {
        let grid = GridAccounting::step5();
        assert_eq!(grid.selection_events(), 3 * 47);
        assert_eq!(grid.benchmark_evaluations(), 47);
        // Benchmark is excluded from the selectable total.
        assert_eq!(grid.total_combos(), 63);
        approx(grid.mean_combos_per_selection(), 21.0);
    }

    #[test]
    fn sensitivity_repricings_are_not_selection() {
        let grid = GridAccounting::step5();
        assert_eq!(grid.sensitivity_evaluations(), 141 * 5);
        assert_eq!(grid.train_evaluations(), 2961);
    }

    #[test]
    fn grid_shares_sum_to_one() {
        let grid = GridAccounting::step5();
        let total: f64 = grid
            .families()
            .iter()
            .map(|f| f.grid_share(grid.total_combos()))
            .sum();
        approx(total, 1.0);
        approx(grid.families()[2].grid_share(63), 36.0 / 63.0);
        approx(grid.families()[0].grid_share(0), 0.0);
    }

    #[test]
    fn multiple_testing_yardsticks() {
        let grid = GridAccounting::step5();
        approx(grid.bonferroni_alpha(0.05), 0.05 / 63.0);
        approx(grid.expected_false_positives(0.05), 3.15);
        approx(grid.expected_false_positives(f64::NAN), 0.0);
        approx(grid.bonferroni_alpha(f64::INFINITY), 0.0);
    }

    #[test]
    fn verify_total_rejects_drift() {
        let grid = GridAccounting::step5();
        assert_eq!(
            grid.verify_total(62),
            Err(GridAccountingError::TotalMismatch {
                summed: 63,
                claimed: 62,
            })
        );
    }

    #[test]
    fn invalid_grids_are_rejected() {
        assert_eq!(
            GridAccounting::new(vec![FamilyAccounting::new("a", 1)], 0, 5),
            Err(GridAccountingError::ZeroFolds)
        );
        assert_eq!(
            GridAccounting::new(Vec::new(), 47, 5),
            Err(GridAccountingError::NoFamilies)
        );
        assert_eq!(
            GridAccounting::new(vec![FamilyAccounting::new("a", 0)], 47, 5),
            Err(GridAccountingError::EmptyFamily("a"))
        );
    }

    #[test]
    fn report_lines_state_counts_without_claims() {
        let lines = GridAccounting::step5().report_lines();
        assert_eq!(lines.len(), 7);
        assert!(lines
            .iter()
            .any(|l| l.contains("total selectable combos tried: 63")));
        assert!(lines.iter().any(|l| l.contains("selection events: 141")));
        assert!(lines.iter().any(|l| l.contains("train evaluations: 2961")));
        assert!(lines.iter().all(|l| !l.contains("profit")));
    }
}
