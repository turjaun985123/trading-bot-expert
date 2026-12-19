//! RSI mean-reversion strategy parameters and grid enumeration.
//!
//! Step 5 compares, under one walk-forward protocol (train 30 days,
//! test 7 days, step 7 days; parameters selected on train only;
//! long-only; closed-bar signal; next-open fill; fees and slippage
//! per side), an MA-crossover grid, this RSI grid, the same RSI
//! grid behind regime filters, and buy-and-hold. This module
//! defines only the RSI parameter set and its grid: it runs no
//! backtest, scores nothing, and makes no profit or accuracy
//! claim. The strategy passes only if its out-of-sample compounded
//! return is positive after costs.
//!
//! The grid is the full cross product of:
//!
//! - Wilder RSI period in `{7, 14}` bars,
//! - entry threshold: buy when RSI crosses below `{25, 30, 35}`,
//! - exit threshold: sell when RSI reaches `{50, 60}` or above,
//!
//! with two fixed risk exits shared by every combination: a
//! 300 bps (3%) stop-loss from the entry fill price and a maximum
//! hold of 96 bars (24 hours of 15-minute bars). That is
//! `2 * 3 * 2 = 12` combinations. The stop-loss and max-hold are
//! deliberately not grid dimensions in Step 5, so train-window
//! selection cannot tune the risk exits per fold.

use std::collections::BTreeSet;
use std::fmt;

/// Wilder RSI periods in the Step 5 grid, ascending, in bars.
pub const RSI_PERIODS: [usize; 2] = [7, 14];

/// Entry thresholds in the Step 5 grid, ascending, in RSI points.
/// Entry is a downward cross of the threshold on closed bars
/// (see [`RsiParams::is_entry_cross`]).
pub const BUY_THRESHOLDS: [u32; 3] = [25, 30, 35];

/// Exit thresholds in the Step 5 grid, ascending, in RSI points.
/// Exit triggers at or above the threshold on a closed bar
/// (see [`RsiParams::is_exit_level`]).
pub const SELL_THRESHOLDS: [u32; 2] = [50, 60];

/// Fixed stop-loss for every grid combination, in basis points of
/// the entry fill price (300 bps = 3%).
pub const STOP_LOSS_BPS: u32 = 300;

/// Fixed maximum holding period for every grid combination, in bars
/// (96 bars of 15 minutes = 24 hours).
pub const MAX_HOLD_BARS: usize = 96;

/// Number of combinations in the Step 5 grid: `2 * 3 * 2 = 12`.
pub const GRID_LEN: usize = RSI_PERIODS.len() * BUY_THRESHOLDS.len() * SELL_THRESHOLDS.len();

/// One RSI mean-reversion parameter combination.
///
/// Thresholds are whole RSI points, so the struct is `Eq`/`Hash`
/// and grid membership is exact. A combination is valid iff the
/// period and max-hold are non-zero, `0 < buy_below < sell_at_or_above
/// <= 100`, and the stop-loss is in `1..10_000` bps (a stop at or
/// beyond 100% of the entry price can never trigger on a long).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RsiParams {
    /// Wilder RSI period, in bars.
    pub period: usize,
    /// Buy when RSI crosses below this level, in RSI points.
    pub buy_below: u32,
    /// Sell when RSI reaches this level or above, in RSI points.
    pub sell_at_or_above: u32,
    /// Stop-loss distance below the entry fill price, in bps.
    pub stop_loss_bps: u32,
    /// Maximum holding period, in bars, before a forced exit.
    pub max_hold_bars: usize,
}

/// Why an [`RsiParams`] combination is invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsiParamsError {
    /// RSI period was zero; Wilder smoothing needs at least 1 bar.
    ZeroPeriod,
    /// Buy threshold was zero or above 100 RSI points.
    BuyThresholdOutOfRange,
    /// Sell threshold was zero or above 100 RSI points.
    SellThresholdOutOfRange,
    /// Buy threshold was not strictly below the sell threshold, so
    /// a position would exit on the same level it entered.
    BuyNotBelowSell,
    /// Stop-loss was zero or at least 10,000 bps (100%).
    StopLossOutOfRange,
    /// Maximum hold was zero bars; no position could ever be held.
    ZeroMaxHold,
}

impl fmt::Display for RsiParamsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::ZeroPeriod => "RSI period must be at least 1 bar",
            Self::BuyThresholdOutOfRange => "buy threshold must be in 1..=100 RSI points",
            Self::SellThresholdOutOfRange => "sell threshold must be in 1..=100 RSI points",
            Self::BuyNotBelowSell => "buy threshold must be below the sell threshold",
            Self::StopLossOutOfRange => "stop-loss must be in 1..10000 bps",
            Self::ZeroMaxHold => "max hold must be at least 1 bar",
        };
        f.write_str(message)
    }
}

impl std::error::Error for RsiParamsError {}

impl RsiParams {
    /// Builds a parameter combination, rejecting invalid values.
    ///
    /// Checks run in field order, so the returned error names the
    /// first invalid field.
    pub fn new(
        period: usize,
        buy_below: u32,
        sell_at_or_above: u32,
        stop_loss_bps: u32,
        max_hold_bars: usize,
    ) -> Result<Self, RsiParamsError> {
        let params = Self {
            period,
            buy_below,
            sell_at_or_above,
            stop_loss_bps,
            max_hold_bars,
        };
        params.validate()?;
        Ok(params)
    }

    /// Builds a combination with the fixed Step 5 risk exits
    /// ([`STOP_LOSS_BPS`] and [`MAX_HOLD_BARS`]).
    pub fn with_default_exits(
        period: usize,
        buy_below: u32,
        sell_at_or_above: u32,
    ) -> Result<Self, RsiParamsError> {
        Self::new(
            period,
            buy_below,
            sell_at_or_above,
            STOP_LOSS_BPS,
            MAX_HOLD_BARS,
        )
    }

    /// Checks every validity rule, returning the first violation.
    /// Callers building a struct literal directly should run this
    /// before trusting it; [`rsi_grid`] yields only valid values.
    pub fn validate(&self) -> Result<(), RsiParamsError> {
        if self.period == 0 {
            return Err(RsiParamsError::ZeroPeriod);
        }
        if self.buy_below == 0 || self.buy_below > 100 {
            return Err(RsiParamsError::BuyThresholdOutOfRange);
        }
        if self.sell_at_or_above == 0 || self.sell_at_or_above > 100 {
            return Err(RsiParamsError::SellThresholdOutOfRange);
        }
        if self.buy_below >= self.sell_at_or_above {
            return Err(RsiParamsError::BuyNotBelowSell);
        }
        if self.stop_loss_bps == 0 || self.stop_loss_bps >= 10_000 {
            return Err(RsiParamsError::StopLossOutOfRange);
        }
        if self.max_hold_bars == 0 {
            return Err(RsiParamsError::ZeroMaxHold);
        }
        Ok(())
    }

    /// Whether this combination satisfies every validity rule.
    pub fn is_valid(&self) -> bool {
        self.validate().is_ok()
    }

    /// Entry threshold as a float RSI level, for comparison against
    /// a computed RSI series.
    pub fn buy_level(&self) -> f64 {
        f64::from(self.buy_below)
    }

    /// Exit threshold as a float RSI level.
    pub fn sell_level(&self) -> f64 {
        f64::from(self.sell_at_or_above)
    }

    /// Stop-loss distance as a fraction of the entry price
    /// (300 bps = `0.03`).
    pub fn stop_loss_fraction(&self) -> f64 {
        f64::from(self.stop_loss_bps) / 10_000.0
    }

    /// Stop price for a long entered at `entry_price`:
    /// `entry_price * (1 - stop_loss_fraction)`.
    ///
    /// Returns `None` for a non-finite or non-positive entry price,
    /// which cannot come from a real fill.
    pub fn stop_price(&self, entry_price: f64) -> Option<f64> {
        if !entry_price.is_finite() || entry_price <= 0.0 {
            return None;
        }
        Some(entry_price * (1.0 - self.stop_loss_fraction()))
    }

    /// Closed bars that must exist before the first RSI value can
    /// be read: Wilder RSI seeds from `period` changes, which need
    /// `period + 1` closes. Signals before that are warm-up, never
    /// entries.
    pub fn min_bars_before_signal(&self) -> usize {
        self.period + 1
    }

    /// Whether RSI crossing from `previous_rsi` to `current_rsi`
    /// (both from closed bars) is an entry signal: at or above the
    /// buy threshold, then strictly below it.
    ///
    /// A level already below the threshold is not a fresh cross,
    /// so a long stretch of oversold bars signals once, not on
    /// every bar. Non-finite inputs never signal.
    pub fn is_entry_cross(&self, previous_rsi: f64, current_rsi: f64) -> bool {
        previous_rsi.is_finite()
            && current_rsi.is_finite()
            && previous_rsi >= self.buy_level()
            && current_rsi < self.buy_level()
    }

    /// Whether a closed bar's RSI triggers the threshold exit:
    /// at or above the sell threshold. Non-finite input never
    /// triggers; the stop-loss and max-hold exits are separate
    /// rules evaluated by the strategy engine, not here.
    pub fn is_exit_level(&self, current_rsi: f64) -> bool {
        current_rsi.is_finite() && current_rsi >= self.sell_level()
    }

    /// Stable one-line label, e.g.
    /// `rsi(p=14,buy<30,sell>=50,stop=300bps,maxhold=96)`, for
    /// report tables; distinct combinations have distinct labels.
    pub fn label(&self) -> String {
        format!(
            "rsi(p={},buy<{},sell>={},stop={}bps,maxhold={})",
            self.period,
            self.buy_below,
            self.sell_at_or_above,
            self.stop_loss_bps,
            self.max_hold_bars
        )
    }
}

/// Builds a grid from explicit dimension lists, keeping only valid
/// combinations.
///
/// Iteration is period-major, then buy threshold, then sell
/// threshold, preserving the caller's list order within each
/// dimension. Invalid combinations (for example a buy threshold at
/// or above a sell threshold) and duplicates are skipped, so the
/// result is deterministic and always unique. Every combination
/// carries the given `stop_loss_bps` and `max_hold_bars`.
pub fn build_grid(
    periods: &[usize],
    buy_thresholds: &[u32],
    sell_thresholds: &[u32],
    stop_loss_bps: u32,
    max_hold_bars: usize,
) -> Vec<RsiParams> {
    let mut seen: BTreeSet<RsiParams> = BTreeSet::new();
    let mut grid: Vec<RsiParams> = Vec::new();
    for &period in periods {
        for &buy_below in buy_thresholds {
            for &sell_at_or_above in sell_thresholds {
                if let Ok(params) = RsiParams::new(
                    period,
                    buy_below,
                    sell_at_or_above,
                    stop_loss_bps,
                    max_hold_bars,
                ) {
                    if seen.insert(params) {
                        grid.push(params);
                    }
                }
            }
        }
    }
    grid
}

/// The Step 5 RSI grid: all [`GRID_LEN`] (12) combinations in
/// period-major ascending order, from `rsi(p=7,buy<25,sell>=50,...)`
/// to `rsi(p=14,buy<35,sell>=60,...)`, each with the fixed risk
/// exits. Train-window selection must choose from exactly this
/// list; widening it after seeing out-of-sample results would
/// invalidate the comparison.
pub fn rsi_grid() -> Vec<RsiParams> {
    build_grid(
        &RSI_PERIODS,
        &BUY_THRESHOLDS,
        &SELL_THRESHOLDS,
        STOP_LOSS_BPS,
        MAX_HOLD_BARS,
    )
}

/// Position of `params` in `grid`, or `None` if it is not a member.
///
/// Lets a report record a train window's selection as a stable
/// index into [`rsi_grid`] instead of repeating the parameters.
pub fn grid_index(grid: &[RsiParams], params: &RsiParams) -> Option<usize> {
    grid.iter().position(|candidate| candidate == params)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_has_twelve_unique_valid_combinations() {
        let grid = rsi_grid();
        assert_eq!(grid.len(), GRID_LEN);
        assert_eq!(grid.len(), 12);
        let unique: BTreeSet<RsiParams> = grid.iter().copied().collect();
        assert_eq!(unique.len(), grid.len());
        assert!(grid.iter().all(RsiParams::is_valid));
    }

    #[test]
    fn grid_order_is_period_then_buy_then_sell() {
        let grid = rsi_grid();
        assert_eq!(
            grid.first().copied(),
            RsiParams::with_default_exits(7, 25, 50).ok()
        );
        assert_eq!(
            grid.last().copied(),
            RsiParams::with_default_exits(14, 35, 60).ok()
        );
        // Sell threshold varies fastest, then buy, then period.
        assert_eq!(grid[1].sell_at_or_above, 60);
        assert_eq!(grid[2].buy_below, 30);
        assert_eq!(grid[6].period, 14);
    }

    #[test]
    fn every_combination_carries_the_fixed_risk_exits() {
        for params in rsi_grid() {
            assert_eq!(params.stop_loss_bps, 300);
            assert_eq!(params.max_hold_bars, 96);
            assert!(RSI_PERIODS.contains(&params.period));
            assert!(BUY_THRESHOLDS.contains(&params.buy_below));
            assert!(SELL_THRESHOLDS.contains(&params.sell_at_or_above));
        }
    }

    #[test]
    fn validation_rejects_each_invalid_field() {
        assert_eq!(
            RsiParams::new(0, 30, 50, 300, 96),
            Err(RsiParamsError::ZeroPeriod)
        );
        assert_eq!(
            RsiParams::new(14, 0, 50, 300, 96),
            Err(RsiParamsError::BuyThresholdOutOfRange)
        );
        assert_eq!(
            RsiParams::new(14, 30, 101, 300, 96),
            Err(RsiParamsError::SellThresholdOutOfRange)
        );
        assert_eq!(
            RsiParams::new(14, 50, 50, 300, 96),
            Err(RsiParamsError::BuyNotBelowSell)
        );
        assert_eq!(
            RsiParams::new(14, 30, 50, 10_000, 96),
            Err(RsiParamsError::StopLossOutOfRange)
        );
        assert_eq!(
            RsiParams::new(14, 30, 50, 300, 0),
            Err(RsiParamsError::ZeroMaxHold)
        );
    }

    #[test]
    fn build_grid_skips_invalid_and_duplicate_cells() {
        // Buy 60 is never below sell 50; period 14 repeats.
        let grid = build_grid(&[14, 14], &[30, 60], &[50], STOP_LOSS_BPS, MAX_HOLD_BARS);
        assert_eq!(grid.len(), 1);
        assert_eq!(grid[0].buy_below, 30);
        assert!(build_grid(&[], &BUY_THRESHOLDS, &SELL_THRESHOLDS, 300, 96).is_empty());
    }

    #[test]
    fn stop_price_is_three_percent_below_entry() {
        let params = RsiParams::with_default_exits(14, 30, 50).expect("valid params");
        assert!((params.stop_loss_fraction() - 0.03).abs() < 1e-12);
        let stop = params.stop_price(100.0).expect("positive entry");
        assert!((stop - 97.0).abs() < 1e-9);
        assert!(params.stop_price(0.0).is_none());
        assert!(params.stop_price(-5.0).is_none());
        assert!(params.stop_price(f64::NAN).is_none());
        assert!(params.stop_price(f64::INFINITY).is_none());
    }

    #[test]
    fn entry_cross_needs_a_fresh_downward_cross() {
        let params = RsiParams::with_default_exits(7, 30, 50).expect("valid params");
        assert!(params.is_entry_cross(30.0, 29.9));
        assert!(params.is_entry_cross(45.0, 12.0));
        // Already below the threshold: no fresh cross.
        assert!(!params.is_entry_cross(29.9, 20.0));
        // Landing exactly on the threshold is not below it.
        assert!(!params.is_entry_cross(31.0, 30.0));
        assert!(!params.is_entry_cross(f64::NAN, 20.0));
        assert!(!params.is_entry_cross(31.0, f64::NAN));
    }

    #[test]
    fn exit_level_triggers_at_or_above_sell_threshold() {
        let params = RsiParams::with_default_exits(14, 35, 60).expect("valid params");
        assert!(params.is_exit_level(60.0));
        assert!(params.is_exit_level(88.5));
        assert!(!params.is_exit_level(59.9));
        assert!(!params.is_exit_level(f64::NAN));
    }

    #[test]
    fn label_and_index_identify_a_combination() {
        let grid = rsi_grid();
        let params = RsiParams::with_default_exits(14, 30, 50).expect("valid params");
        assert_eq!(
            params.label(),
            "rsi(p=14,buy<30,sell>=50,stop=300bps,maxhold=96)"
        );
        let index = grid_index(&grid, &params).expect("member of grid");
        assert_eq!(grid[index], params);
        let outsider = RsiParams::with_default_exits(21, 30, 50).expect("valid params");
        assert_eq!(grid_index(&grid, &outsider), None);
        let labels: BTreeSet<String> = grid.iter().map(RsiParams::label).collect();
        assert_eq!(labels.len(), grid.len());
    }

    #[test]
    fn warmup_needs_period_plus_one_closes() {
        let fast = RsiParams::with_default_exits(7, 25, 50).expect("valid params");
        let slow = RsiParams::with_default_exits(14, 25, 50).expect("valid params");
        assert_eq!(fast.min_bars_before_signal(), 8);
        assert_eq!(slow.min_bars_before_signal(), 15);
    }
}
