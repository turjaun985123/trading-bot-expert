//! Property checks for the Step 5 strategy parameter grids.
//!
//! The walk-forward comparison searches three grids, with parameters
//! selected on each training fold only:
//!
//! * MA crossover: fast in `[5, 9, 12, 21]`, slow in `[21, 30, 50, 100]`,
//!   keeping only `fast < slow` — 15 pairs (the `21/21` pair is excluded).
//! * RSI mean-reversion: Wilder RSI period in `[7, 14]`, buy on a cross
//!   below `[25, 30, 35]`, exit at RSI `>= [50, 60]`, with a fixed
//!   300 bps stop-loss and a 96-bar maximum hold — 12 combinations.
//! * RSI plus regime filter: the same 12 RSI combinations crossed with
//!   three regime filters — 36 combinations.
//!
//! This module generates those grids deterministically and checks the
//! properties the comparison relies on: exact sizes (15 / 12 / 36),
//! uniqueness of every combination, and the structural constraints
//! above. It makes no claim about profitability; grid size says nothing
//! about whether any strategy passes the out-of-sample gate.

use std::collections::BTreeSet;

/// Fast moving-average periods in the MA crossover grid.
pub const MA_FAST_PERIODS: [u32; 4] = [5, 9, 12, 21];

/// Slow moving-average periods in the MA crossover grid.
pub const MA_SLOW_PERIODS: [u32; 4] = [21, 30, 50, 100];

/// Wilder RSI periods in the RSI grids.
pub const RSI_PERIODS: [u32; 2] = [7, 14];

/// RSI entry thresholds: buy when RSI crosses below one of these.
pub const RSI_ENTRY_THRESHOLDS: [u32; 3] = [25, 30, 35];

/// RSI exit thresholds: exit when RSI reaches or exceeds one of these.
pub const RSI_EXIT_THRESHOLDS: [u32; 2] = [50, 60];

/// Fixed RSI stop-loss, in basis points, shared by every RSI combination.
pub const RSI_STOP_LOSS_BPS: u32 = 300;

/// Fixed RSI maximum holding period, in bars, shared by every combination.
pub const RSI_MAX_HOLD_BARS: u32 = 96;

/// Expected size of the MA crossover grid.
pub const EXPECTED_MA_GRID_SIZE: usize = 15;

/// Expected size of the RSI mean-reversion grid.
pub const EXPECTED_RSI_GRID_SIZE: usize = 12;

/// Expected size of the RSI-plus-regime grid.
pub const EXPECTED_RSI_REGIME_GRID_SIZE: usize = 36;

/// One MA crossover parameter pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MaPair {
    /// Fast moving-average period, in bars.
    pub fast: u32,
    /// Slow moving-average period, in bars.
    pub slow: u32,
}

impl MaPair {
    /// Returns `true` when the pair satisfies the grid constraint
    /// `fast < slow` with both periods positive.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.fast > 0 && self.fast < self.slow
    }
}

/// One RSI mean-reversion parameter combination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RsiParams {
    /// Wilder RSI period, in bars.
    pub period: u32,
    /// Buy when RSI crosses below this level.
    pub entry_threshold: u32,
    /// Exit when RSI reaches or exceeds this level.
    pub exit_threshold: u32,
    /// Stop-loss distance in basis points.
    pub stop_loss_bps: u32,
    /// Maximum holding period in bars.
    pub max_hold_bars: u32,
}

impl RsiParams {
    /// Returns `true` when the combination is internally consistent:
    /// positive period, entry below exit, both thresholds inside
    /// `0..=100`, and positive stop-loss and maximum hold.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.period > 0
            && self.entry_threshold < self.exit_threshold
            && self.exit_threshold <= 100
            && self.stop_loss_bps > 0
            && self.max_hold_bars > 0
    }
}

/// One regime filter applied on top of an RSI combination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RegimeKind {
    /// EMA200 slope over 96 bars is upward.
    Ema200SlopeUp,
    /// ADX14 below 25, i.e. a ranging market.
    Adx14Ranging,
    /// ATR14 divided by close is at most 0.004, a volatility gate.
    AtrVolatilityGate,
}

impl RegimeKind {
    /// All regime filters, in grid generation order.
    pub const ALL: [Self; 3] = [
        Self::Ema200SlopeUp,
        Self::Adx14Ranging,
        Self::AtrVolatilityGate,
    ];

    /// Short stable label for reports and fold tables.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Ema200SlopeUp => "ema200_slope_up_96",
            Self::Adx14Ranging => "adx14_lt_25",
            Self::AtrVolatilityGate => "atr14_over_close_le_0.004",
        }
    }
}

/// One RSI-plus-regime parameter combination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RsiRegimeParams {
    /// The underlying RSI combination.
    pub rsi: RsiParams,
    /// The regime filter that must also pass for entry.
    pub regime: RegimeKind,
}

/// Generates the MA crossover grid in ascending fast, then slow, order.
///
/// Every `fast < slow` pair from [`MA_FAST_PERIODS`] and
/// [`MA_SLOW_PERIODS`] appears exactly once.
#[must_use]
pub fn ma_grid() -> Vec<MaPair> {
    let mut grid = Vec::with_capacity(EXPECTED_MA_GRID_SIZE);
    for &fast in &MA_FAST_PERIODS {
        for &slow in &MA_SLOW_PERIODS {
            if fast < slow {
                grid.push(MaPair { fast, slow });
            }
        }
    }
    grid
}

/// Generates the RSI mean-reversion grid in ascending period, entry
/// threshold, then exit threshold order.
///
/// The stop-loss and maximum hold are the fixed grid-wide values
/// [`RSI_STOP_LOSS_BPS`] and [`RSI_MAX_HOLD_BARS`].
#[must_use]
pub fn rsi_grid() -> Vec<RsiParams> {
    let mut grid = Vec::with_capacity(EXPECTED_RSI_GRID_SIZE);
    for &period in &RSI_PERIODS {
        for &entry_threshold in &RSI_ENTRY_THRESHOLDS {
            for &exit_threshold in &RSI_EXIT_THRESHOLDS {
                grid.push(RsiParams {
                    period,
                    entry_threshold,
                    exit_threshold,
                    stop_loss_bps: RSI_STOP_LOSS_BPS,
                    max_hold_bars: RSI_MAX_HOLD_BARS,
                });
            }
        }
    }
    grid
}

/// Generates the RSI-plus-regime grid: every RSI combination crossed
/// with every regime filter, RSI-major order.
#[must_use]
pub fn rsi_regime_grid() -> Vec<RsiRegimeParams> {
    let rsi = rsi_grid();
    let mut grid = Vec::with_capacity(EXPECTED_RSI_REGIME_GRID_SIZE);
    for &params in &rsi {
        for &regime in &RegimeKind::ALL {
            grid.push(RsiRegimeParams {
                rsi: params,
                regime,
            });
        }
    }
    grid
}

/// Counts the distinct values in `items`.
#[must_use]
pub fn count_unique<T: Ord>(items: &[T]) -> usize {
    items.iter().collect::<BTreeSet<_>>().len()
}

/// Returns `true` when every value in `items` is distinct.
///
/// An empty slice is trivially unique.
#[must_use]
pub fn all_unique<T: Ord>(items: &[T]) -> bool {
    count_unique(items) == items.len()
}

/// Summary of the grid size and uniqueness properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridCountReport {
    /// Number of MA pairs generated.
    pub ma_count: usize,
    /// Number of distinct MA pairs.
    pub ma_unique: usize,
    /// Number of RSI combinations generated.
    pub rsi_count: usize,
    /// Number of distinct RSI combinations.
    pub rsi_unique: usize,
    /// Number of RSI-plus-regime combinations generated.
    pub rsi_regime_count: usize,
    /// Number of distinct RSI-plus-regime combinations.
    pub rsi_regime_unique: usize,
}

impl GridCountReport {
    /// Returns `true` when the counts are exactly 15 / 12 / 36 and
    /// every generated combination is unique.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.ma_count == EXPECTED_MA_GRID_SIZE
            && self.ma_unique == self.ma_count
            && self.rsi_count == EXPECTED_RSI_GRID_SIZE
            && self.rsi_unique == self.rsi_count
            && self.rsi_regime_count == EXPECTED_RSI_REGIME_GRID_SIZE
            && self.rsi_regime_unique == self.rsi_regime_count
    }
}

/// Generates all three grids and summarises their sizes and uniqueness.
#[must_use]
pub fn grid_count_report() -> GridCountReport {
    let ma = ma_grid();
    let rsi = rsi_grid();
    let rsi_regime = rsi_regime_grid();
    GridCountReport {
        ma_count: ma.len(),
        ma_unique: count_unique(&ma),
        rsi_count: rsi.len(),
        rsi_unique: count_unique(&rsi),
        rsi_regime_count: rsi_regime.len(),
        rsi_regime_unique: count_unique(&rsi_regime),
    }
}

/// Returns `true` when all three grids have their expected sizes,
/// contain no duplicates, and satisfy their structural constraints.
#[must_use]
pub fn grids_are_well_formed() -> bool {
    grid_count_report().is_valid()
        && ma_grid().iter().all(MaPair::is_valid)
        && rsi_grid().iter().all(RsiParams::is_valid)
        && rsi_regime_grid().iter().all(|params| params.rsi.is_valid())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_sizes_are_exactly_15_12_36() {
        assert_eq!(ma_grid().len(), 15);
        assert_eq!(rsi_grid().len(), 12);
        assert_eq!(rsi_regime_grid().len(), 36);
        assert_eq!(EXPECTED_MA_GRID_SIZE, 15);
        assert_eq!(EXPECTED_RSI_GRID_SIZE, 12);
        assert_eq!(EXPECTED_RSI_REGIME_GRID_SIZE, 36);
    }

    #[test]
    fn every_grid_entry_is_unique() {
        assert!(all_unique(&ma_grid()));
        assert!(all_unique(&rsi_grid()));
        assert!(all_unique(&rsi_regime_grid()));
        assert_eq!(count_unique(&ma_grid()), 15);
        assert_eq!(count_unique(&rsi_grid()), 12);
        assert_eq!(count_unique(&rsi_regime_grid()), 36);
    }

    #[test]
    fn ma_grid_keeps_only_fast_below_slow() {
        let grid = ma_grid();
        assert!(grid.iter().all(|pair| pair.fast < pair.slow));
        // The one excluded cartesian pair is 21/21.
        assert!(!grid.contains(&MaPair { fast: 21, slow: 21 }));
        assert!(grid.contains(&MaPair { fast: 21, slow: 30 }));
        assert!(grid.contains(&MaPair { fast: 5, slow: 21 }));
        // 4 fast x 4 slow minus the single fast == slow pair.
        assert_eq!(
            grid.len(),
            MA_FAST_PERIODS.len() * MA_SLOW_PERIODS.len() - 1
        );
    }

    #[test]
    fn ma_grid_covers_each_period_expected_times() {
        let grid = ma_grid();
        for &fast in &MA_FAST_PERIODS {
            let expected = MA_SLOW_PERIODS.iter().filter(|&&slow| fast < slow).count();
            let actual = grid.iter().filter(|pair| pair.fast == fast).count();
            assert_eq!(actual, expected, "fast period {fast}");
        }
        for &slow in &MA_SLOW_PERIODS {
            let expected = MA_FAST_PERIODS.iter().filter(|&&fast| fast < slow).count();
            let actual = grid.iter().filter(|pair| pair.slow == slow).count();
            assert_eq!(actual, expected, "slow period {slow}");
        }
    }

    #[test]
    fn rsi_grid_is_full_cartesian_product_with_fixed_exits() {
        let grid = rsi_grid();
        assert_eq!(
            grid.len(),
            RSI_PERIODS.len() * RSI_ENTRY_THRESHOLDS.len() * RSI_EXIT_THRESHOLDS.len()
        );
        for &period in &RSI_PERIODS {
            for &entry in &RSI_ENTRY_THRESHOLDS {
                for &exit in &RSI_EXIT_THRESHOLDS {
                    let expected = RsiParams {
                        period,
                        entry_threshold: entry,
                        exit_threshold: exit,
                        stop_loss_bps: 300,
                        max_hold_bars: 96,
                    };
                    assert!(grid.contains(&expected), "missing {expected:?}");
                }
            }
        }
        assert!(grid.iter().all(RsiParams::is_valid));
        assert!(grid
            .iter()
            .all(|params| params.entry_threshold < params.exit_threshold));
    }

    #[test]
    fn regime_grid_triples_rsi_grid_exactly() {
        let rsi = rsi_grid();
        let combined = rsi_regime_grid();
        assert_eq!(combined.len(), rsi.len() * RegimeKind::ALL.len());
        for &params in &rsi {
            let matches: Vec<_> = combined
                .iter()
                .filter(|entry| entry.rsi == params)
                .collect();
            assert_eq!(matches.len(), 3, "RSI combo {params:?}");
            let regimes: Vec<_> = matches.iter().map(|entry| entry.regime).collect();
            assert!(all_unique(&regimes));
            for &regime in &RegimeKind::ALL {
                assert!(regimes.contains(&regime));
            }
        }
        for &regime in &RegimeKind::ALL {
            let count = combined
                .iter()
                .filter(|entry| entry.regime == regime)
                .count();
            assert_eq!(count, rsi.len(), "regime {}", regime.label());
        }
    }

    #[test]
    fn grids_are_deterministic_and_sorted() {
        assert_eq!(ma_grid(), ma_grid());
        assert_eq!(rsi_grid(), rsi_grid());
        assert_eq!(rsi_regime_grid(), rsi_regime_grid());

        let mut sorted_ma = ma_grid();
        sorted_ma.sort();
        assert_eq!(ma_grid(), sorted_ma);

        let mut sorted_rsi = rsi_grid();
        sorted_rsi.sort();
        assert_eq!(rsi_grid(), sorted_rsi);

        let mut sorted_combined = rsi_regime_grid();
        sorted_combined.sort();
        assert_eq!(rsi_regime_grid(), sorted_combined);
    }

    #[test]
    fn uniqueness_helpers_detect_duplicates() {
        assert!(all_unique::<u32>(&[]));
        assert!(all_unique(&[1, 2, 3]));
        assert!(!all_unique(&[1, 2, 2]));
        assert_eq!(count_unique(&[7, 7, 7]), 1);
        assert_eq!(count_unique(&[3, 1, 3, 1, 2]), 3);

        let mut with_duplicate = ma_grid();
        with_duplicate.push(with_duplicate[0]);
        assert!(!all_unique(&with_duplicate));
        assert_eq!(count_unique(&with_duplicate), 15);
    }

    #[test]
    fn report_and_well_formed_check_agree() {
        let report = grid_count_report();
        assert_eq!(report.ma_count, 15);
        assert_eq!(report.rsi_count, 12);
        assert_eq!(report.rsi_regime_count, 36);
        assert!(report.is_valid());
        assert!(grids_are_well_formed());

        let tampered = GridCountReport {
            ma_unique: 14,
            ..report
        };
        assert!(!tampered.is_valid());
    }

    #[test]
    fn regime_labels_are_distinct_and_non_empty() {
        let labels: Vec<_> = RegimeKind::ALL.iter().map(RegimeKind::label).collect();
        assert_eq!(labels.len(), 3);
        assert!(all_unique(&labels));
        assert!(labels.iter().all(|label| !label.is_empty()));
    }
}
