//! Parameter grid for the RSI mean-reversion strategy with a regime filter.
//!
//! Step 5 compares, by walk-forward validation on recorded BTCUSDT 15m
//! candles, plain RSI mean-reversion against the same strategy gated by one
//! of three market-regime filters. This module defines only the parameter
//! space and its labels: it evaluates no signals, places no orders, and
//! makes no claim that any combination is profitable. Whether a combination
//! passes is decided elsewhere, by out-of-sample compounded return after
//! costs; a negative result is reported as negative.
//!
//! The grid is the Cartesian product of the 12 base RSI combinations
//! (period in {7, 14}, buy threshold in {25, 30, 35}, exit threshold in
//! {50, 60}) with the 3 regime kinds, for 36 combinations in total. Every
//! combination shares the same protective exits: a 300 bps stop-loss and a
//! maximum holding period of 96 bars (24 hours of 15m bars).

use std::fmt;

/// RSI periods in the grid (Wilder smoothing).
pub const RSI_PERIODS: [usize; 2] = [7, 14];

/// RSI levels whose downward cross triggers a long entry.
pub const RSI_BUY_BELOW: [u32; 3] = [25, 30, 35];

/// RSI levels at or above which an open position exits.
pub const RSI_EXIT_AT_OR_ABOVE: [u32; 2] = [50, 60];

/// Stop-loss shared by every combination, in basis points (300 = 3%).
pub const STOP_LOSS_BPS: u32 = 300;

/// Maximum holding period shared by every combination, in bars.
///
/// At 15 minutes per bar, 96 bars is 24 hours.
pub const MAX_HOLD_BARS: usize = 96;

/// Number of base RSI combinations before the regime filter is applied.
pub const RSI_BASE_COUNT: usize =
    RSI_PERIODS.len() * RSI_BUY_BELOW.len() * RSI_EXIT_AT_OR_ABOVE.len();

/// Number of regime kinds each base RSI combination is paired with.
pub const REGIME_KIND_COUNT: usize = RegimeKind::ALL.len();

/// Total number of RSI + regime combinations in the grid (12 x 3 = 36).
pub const GRID_SIZE: usize = RSI_BASE_COUNT * REGIME_KIND_COUNT;

/// EMA period used by the [`RegimeKind::EmaSlope`] filter.
pub const EMA_SLOPE_PERIOD: usize = 200;

/// Lookback, in bars, over which the EMA slope is measured.
pub const EMA_SLOPE_LOOKBACK_BARS: usize = 96;

/// ADX period used by the [`RegimeKind::AdxRange`] filter.
pub const ADX_PERIOD: usize = 14;

/// ADX must be strictly below this value for the market to count as ranging.
pub const ADX_RANGE_MAX: f64 = 25.0;

/// ATR period used by the [`RegimeKind::AtrGate`] filter.
pub const ATR_PERIOD: usize = 14;

/// ATR divided by close must be at most this ratio (0.004 = 0.4%).
pub const ATR_MAX_RATIO: f64 = 0.004;

/// One market-regime filter that can gate RSI mean-reversion entries.
///
/// The filter is a gate on entries only; how the engine applies it to a
/// position that is already open is the engine's decision, not this
/// module's. Each variant carries fixed constants (above) rather than
/// tunable parameters, so the grid stays at exactly 36 combinations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RegimeKind {
    /// EMA200 slope is up over the last 96 bars: trend backdrop is rising,
    /// so an oversold dip is bought with, not against, the larger trend.
    EmaSlope,
    /// ADX14 below 25: the market is ranging rather than trending, the
    /// backdrop mean-reversion entries are designed for.
    AdxRange,
    /// ATR14 / close at most 0.004: realised volatility is contained, so a
    /// 300 bps stop is wide relative to a typical bar's range.
    AtrGate,
}

impl RegimeKind {
    /// All regime kinds, in grid order.
    pub const ALL: [Self; 3] = [Self::EmaSlope, Self::AdxRange, Self::AtrGate];

    /// Short stable label used inside combination labels, e.g. `adx14_lt25`.
    pub fn label(self) -> &'static str {
        match self {
            Self::EmaSlope => "ema200_slope96_up",
            Self::AdxRange => "adx14_lt25",
            Self::AtrGate => "atr14_ratio_le0.004",
        }
    }

    /// Human-readable description of the gate, with its constants spelled out.
    pub fn description(self) -> &'static str {
        match self {
            Self::EmaSlope => "EMA200 slope up over 96 bars",
            Self::AdxRange => "ADX14 below 25 (ranging)",
            Self::AtrGate => "ATR14/close at most 0.004 (volatility gate)",
        }
    }

    /// Minimum closed bars needed before this gate can be evaluated.
    ///
    /// This is a floor for seeding the indicator, not a claim that the
    /// indicator is fully converged at that point: the EMA slope needs a
    /// 200-bar EMA plus a value 96 bars earlier, and ADX needs roughly two
    /// smoothing windows before its first meaningful reading.
    pub fn warmup_bars(self) -> usize {
        match self {
            Self::EmaSlope => EMA_SLOPE_PERIOD + EMA_SLOPE_LOOKBACK_BARS,
            Self::AdxRange => 2 * ADX_PERIOD,
            Self::AtrGate => ATR_PERIOD,
        }
    }
}

impl fmt::Display for RegimeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.description())
    }
}

/// One RSI + regime parameter combination from the grid.
///
/// Thresholds are whole RSI points, matching the grid definition; the
/// engine compares them against the Wilder RSI value on closed bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RsiRegimeParams {
    /// Wilder RSI period (7 or 14 in the grid).
    pub rsi_period: usize,
    /// Enter long when RSI crosses below this level (25, 30, or 35).
    pub buy_below: u32,
    /// Exit when RSI reaches at least this level (50 or 60).
    pub exit_at_or_above: u32,
    /// Stop-loss in basis points; [`STOP_LOSS_BPS`] for grid members.
    pub stop_loss_bps: u32,
    /// Maximum holding period in bars; [`MAX_HOLD_BARS`] for grid members.
    pub max_hold_bars: usize,
    /// Regime filter gating entries.
    pub regime: RegimeKind,
}

impl RsiRegimeParams {
    /// Builds a combination with the shared stop-loss and max-hold values.
    pub fn new(
        rsi_period: usize,
        buy_below: u32,
        exit_at_or_above: u32,
        regime: RegimeKind,
    ) -> Self {
        Self {
            rsi_period,
            buy_below,
            exit_at_or_above,
            stop_loss_bps: STOP_LOSS_BPS,
            max_hold_bars: MAX_HOLD_BARS,
            regime,
        }
    }

    /// Stable label naming every parameter, e.g.
    /// `rsi14_buy30_exit60+adx14_lt25`.
    ///
    /// Labels are unique across the grid and are meant for reports and
    /// logs; they encode parameters only, never performance.
    pub fn label(&self) -> String {
        format!(
            "rsi{}_buy{}_exit{}+{}",
            self.rsi_period,
            self.buy_below,
            self.exit_at_or_above,
            self.regime.label()
        )
    }

    /// Whether the parameters are internally sane, grid member or not.
    ///
    /// Checks that the period is non-zero, both thresholds lie inside the
    /// RSI range with the buy level below the exit level, and the
    /// protective exits are enabled. This says nothing about whether the
    /// combination belongs to the Step 5 grid; use [`grid_contains`].
    pub fn is_valid(&self) -> bool {
        self.rsi_period > 0
            && self.buy_below > 0
            && self.buy_below < self.exit_at_or_above
            && self.exit_at_or_above < 100
            && self.stop_loss_bps > 0
            && self.max_hold_bars > 0
    }

    /// Minimum closed bars before both RSI and the regime gate can speak.
    ///
    /// The RSI needs its period in bars to seed; the regime gate needs
    /// [`RegimeKind::warmup_bars`]. The larger of the two dominates, which
    /// for the EMA-slope gate (296 bars) is far longer than the RSI seed.
    pub fn warmup_bars(&self) -> usize {
        self.rsi_period.max(self.regime.warmup_bars())
    }
}

impl fmt::Display for RsiRegimeParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "RSI{} buy<{} exit>={} stop {}bps max-hold {} bars, regime: {}",
            self.rsi_period,
            self.buy_below,
            self.exit_at_or_above,
            self.stop_loss_bps,
            self.max_hold_bars,
            self.regime
        )
    }
}

/// The full 36-combination RSI + regime grid, in deterministic order.
///
/// Ordering is period, then buy threshold, then exit threshold, then
/// regime kind, so the first entry is `rsi7_buy25_exit50+ema200_slope96_up`
/// and the last is `rsi14_buy35_exit60+atr14_ratio_le0.004`. Walk-forward
/// selection must pick from this list using training data only; the order
/// here carries no preference and no performance information.
pub fn regime_grid() -> Vec<RsiRegimeParams> {
    let mut grid = Vec::with_capacity(GRID_SIZE);
    for &rsi_period in &RSI_PERIODS {
        for &buy_below in &RSI_BUY_BELOW {
            for &exit_at_or_above in &RSI_EXIT_AT_OR_ABOVE {
                for regime in RegimeKind::ALL {
                    grid.push(RsiRegimeParams::new(
                        rsi_period,
                        buy_below,
                        exit_at_or_above,
                        regime,
                    ));
                }
            }
        }
    }
    grid
}

/// Whether `params` is one of the 36 grid combinations, exactly as defined.
pub fn grid_contains(params: &RsiRegimeParams) -> bool {
    regime_grid().contains(params)
}

/// Position of `params` in [`regime_grid`], or `None` if it is not a member.
///
/// Useful for aligning per-combination results across walk-forward folds
/// without relying on label strings.
pub fn grid_index(params: &RsiRegimeParams) -> Option<usize> {
    regime_grid().iter().position(|member| member == params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn grid_has_exactly_36_combinations() {
        assert_eq!(RSI_BASE_COUNT, 12);
        assert_eq!(REGIME_KIND_COUNT, 3);
        assert_eq!(GRID_SIZE, 36);
        assert_eq!(regime_grid().len(), 36);
    }

    #[test]
    fn grid_labels_are_unique() {
        let labels: HashSet<String> = regime_grid().iter().map(|p| p.label()).collect();
        assert_eq!(labels.len(), GRID_SIZE);
    }

    #[test]
    fn each_regime_kind_appears_twelve_times() {
        let grid = regime_grid();
        for regime in RegimeKind::ALL {
            let count = grid.iter().filter(|p| p.regime == regime).count();
            assert_eq!(count, RSI_BASE_COUNT, "regime {}", regime.label());
        }
    }

    #[test]
    fn each_base_rsi_combination_appears_once_per_regime() {
        let grid = regime_grid();
        for &period in &RSI_PERIODS {
            for &buy in &RSI_BUY_BELOW {
                for &exit in &RSI_EXIT_AT_OR_ABOVE {
                    let count = grid
                        .iter()
                        .filter(|p| {
                            p.rsi_period == period
                                && p.buy_below == buy
                                && p.exit_at_or_above == exit
                        })
                        .count();
                    assert_eq!(count, REGIME_KIND_COUNT);
                }
            }
        }
    }

    #[test]
    fn grid_order_and_labels_are_as_documented() {
        let grid = regime_grid();
        assert_eq!(grid[0].label(), "rsi7_buy25_exit50+ema200_slope96_up");
        assert_eq!(grid[1].label(), "rsi7_buy25_exit50+adx14_lt25");
        assert_eq!(grid[2].label(), "rsi7_buy25_exit50+atr14_ratio_le0.004");
        assert_eq!(grid[35].label(), "rsi14_buy35_exit60+atr14_ratio_le0.004");
    }

    #[test]
    fn shared_protective_exits_are_applied_everywhere() {
        for params in regime_grid() {
            assert_eq!(params.stop_loss_bps, 300);
            assert_eq!(params.max_hold_bars, 96);
            assert!(params.is_valid());
        }
    }

    #[test]
    fn regime_constants_match_the_specification() {
        assert_eq!(EMA_SLOPE_PERIOD, 200);
        assert_eq!(EMA_SLOPE_LOOKBACK_BARS, 96);
        assert_eq!(ADX_PERIOD, 14);
        assert!((ADX_RANGE_MAX - 25.0).abs() < 1e-12);
        assert_eq!(ATR_PERIOD, 14);
        assert!((ATR_MAX_RATIO - 0.004).abs() < 1e-12);
    }

    #[test]
    fn warmup_is_dominated_by_the_ema_slope_gate() {
        assert_eq!(RegimeKind::EmaSlope.warmup_bars(), 296);
        assert_eq!(RegimeKind::AdxRange.warmup_bars(), 28);
        assert_eq!(RegimeKind::AtrGate.warmup_bars(), 14);
        let ema = RsiRegimeParams::new(7, 25, 50, RegimeKind::EmaSlope);
        assert_eq!(ema.warmup_bars(), 296);
        let atr = RsiRegimeParams::new(14, 25, 50, RegimeKind::AtrGate);
        assert_eq!(atr.warmup_bars(), 14);
    }

    #[test]
    fn grid_membership_and_index_round_trip() {
        for (index, params) in regime_grid().iter().enumerate() {
            assert!(grid_contains(params));
            assert_eq!(grid_index(params), Some(index));
        }
        let off_grid = RsiRegimeParams::new(21, 30, 50, RegimeKind::AdxRange);
        assert!(off_grid.is_valid());
        assert!(!grid_contains(&off_grid));
        assert_eq!(grid_index(&off_grid), None);
    }

    #[test]
    fn invalid_parameters_are_rejected() {
        let inverted = RsiRegimeParams::new(14, 60, 50, RegimeKind::AtrGate);
        assert!(!inverted.is_valid());
        let zero_period = RsiRegimeParams::new(0, 30, 50, RegimeKind::AtrGate);
        assert!(!zero_period.is_valid());
        let mut no_stop = RsiRegimeParams::new(14, 30, 50, RegimeKind::AtrGate);
        no_stop.stop_loss_bps = 0;
        assert!(!no_stop.is_valid());
    }

    #[test]
    fn display_names_every_parameter() {
        let params = RsiRegimeParams::new(14, 30, 60, RegimeKind::AdxRange);
        let text = params.to_string();
        assert!(text.contains("RSI14"));
        assert!(text.contains("buy<30"));
        assert!(text.contains("exit>=60"));
        assert!(text.contains("ADX14 below 25"));
    }
}
