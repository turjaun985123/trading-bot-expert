//! Indicator warmup availability rules per strategy family (Step 5).
//!
//! A signal may only be evaluated once every indicator it reads is defined
//! from closed bars, and — under this project's execution convention — a
//! signal formed at the close of bar `t` fills at the open of bar `t + 1`.
//! This module pins down, for each Step 5 strategy family, the first bar
//! index (0-based) at which a signal can exist and the first bar at which
//! that signal could fill. It computes no indicators and places no orders;
//! it only states availability so backtests cannot silently trade on
//! half-seeded values or compare families over different effective windows.
//!
//! Conventions used throughout:
//!
//! * Bar indices are 0-based within whatever slice the caller feeds the
//!   indicator. Warmup bars taken from *before* a walk-forward test fold
//!   are legitimate seeding history (they are strictly in the past), but
//!   parameters must still be selected on train data only. If a fold is
//!   instead evaluated in isolation, these indices are offsets into the
//!   fold and the early bars simply produce no signals.
//! * A *cross* event (MA crossover, RSI crossing below a threshold) needs
//!   the indicator on two consecutive bars, so it costs one extra bar
//!   beyond the first defined value. A *state* gate (regime filter) needs
//!   only the current value.
//! * Wilder-smoothed indicators (RSI, ADX, ATR) are seeded from a simple
//!   average over their first period, as in Wilder's original definitions.
//!   Seeding an EMA from the first close instead of an SMA seed would make
//!   values *exist* earlier but not be comparable; this module requires
//!   the SMA seed.

/// Regime filters paired with RSI mean-reversion in Step 5 family (c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegimeFilter {
    /// EMA200 slope up: EMA200 at bar `t` above EMA200 at bar `t - 96`.
    Ema200Slope96,
    /// ADX14 below 25 (ranging market).
    Adx14Ranging,
    /// ATR14 divided by close at or below 0.004 (volatility gate).
    Atr14VolGate,
}

/// A Step 5 strategy family, carrying only the parameters that affect
/// warmup length. Thresholds, stops, and hold limits do not change when
/// the first signal can exist, so they are not represented here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrategyFamily {
    /// (a) Moving-average crossover with the given fast/slow periods.
    MaCrossover {
        /// Fast moving-average period in bars.
        fast: usize,
        /// Slow moving-average period in bars.
        slow: usize,
    },
    /// (b) Wilder RSI mean-reversion with the given RSI period.
    Rsi {
        /// RSI period in bars.
        period: usize,
    },
    /// (c) RSI mean-reversion gated by a regime filter.
    RsiRegime {
        /// RSI period in bars.
        period: usize,
        /// Regime filter that must also be defined.
        regime: RegimeFilter,
    },
    /// (d) Buy-and-hold benchmark; no indicator at all.
    BuyAndHold,
}

/// Warmup outcome for one strategy configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WarmupRule {
    /// First 0-based bar index whose close can produce a signal.
    pub first_signal_index: usize,
    /// First 0-based bar index at whose open such a signal can fill.
    /// Always `first_signal_index + 1` under next-open execution.
    pub first_fill_index: usize,
    /// Number of closed bars that must be observed before the first
    /// signal bar closes: `first_signal_index + 1`.
    pub bars_required: usize,
}

impl WarmupRule {
    fn from_first_signal(first_signal_index: usize) -> Self {
        Self {
            first_signal_index,
            first_fill_index: first_signal_index + 1,
            bars_required: first_signal_index + 1,
        }
    }

    /// Whether a signal may be evaluated at the close of `bar_index`.
    pub fn signal_available_at(&self, bar_index: usize) -> bool {
        bar_index >= self.first_signal_index
    }

    /// Number of signal bars in a slice of `total_bars` bars whose
    /// next-open fill also lies inside the slice. A signal on the final
    /// bar has no fill bar, so it is not counted as tradable.
    pub fn tradable_signal_bars(&self, total_bars: usize) -> usize {
        total_bars
            .saturating_sub(1)
            .saturating_sub(self.first_signal_index)
    }
}

/// Warmup for an SMA crossover.
///
/// An SMA of period `p` is first defined at bar `p - 1`. A crossover
/// compares fast-vs-slow on the previous and current bars, so the first
/// possible cross signal is one bar after the slow SMA appears: bar
/// `slow` (the fast SMA, being shorter, is already defined). Returns
/// `None` for a zero period or `fast >= slow`, which is not a crossover
/// configuration in the Step 5 grid.
pub fn ma_crossover_warmup(fast: usize, slow: usize) -> Option<WarmupRule> {
    if fast == 0 || slow == 0 || fast >= slow {
        return None;
    }
    Some(WarmupRule::from_first_signal(slow))
}

/// Warmup for Wilder RSI mean-reversion.
///
/// RSI of period `p` needs `p` close-to-close changes, i.e. `p + 1`
/// closes; the seed average gain/loss covers changes ending at bars
/// `1..=p`, so the first RSI value sits at bar `p`. Entry is a cross
/// *below* a threshold, which also needs the previous bar's RSI, putting
/// the first possible entry signal at bar `p + 1`. Returns `None` for a
/// zero period.
pub fn rsi_warmup(period: usize) -> Option<WarmupRule> {
    if period == 0 {
        return None;
    }
    Some(WarmupRule::from_first_signal(period + 1))
}

/// First bar index at which a regime filter's value is defined.
///
/// * `Ema200Slope96`: EMA200 is SMA-seeded at bar 199; the slope compares
///   against the EMA 96 bars earlier, so both ends must be seeded:
///   `199 + 96 = 295`. This is by far the longest warmup in Step 5 and
///   dominates any RSI period in the grid.
/// * `Adx14Ranging`: Wilder smoothing of true range and directional
///   movement over bars `1..=14` gives the first DX at bar 14; ADX is a
///   Wilder average of DX, seeded over DX values at bars `14..=27`, so
///   the first ADX sits at bar 27 (`2 * 14 - 1`).
/// * `Atr14VolGate`: true range needs a previous close, so TR exists from
///   bar 1; the seed average over bars `1..=14` puts the first ATR14 at
///   bar 14. Dividing by the current close adds no warmup.
pub fn regime_first_index(regime: RegimeFilter) -> usize {
    match regime {
        RegimeFilter::Ema200Slope96 => 199 + 96,
        RegimeFilter::Adx14Ranging => 2 * 14 - 1,
        RegimeFilter::Atr14VolGate => 14,
    }
}

/// Warmup for RSI mean-reversion gated by a regime filter.
///
/// The entry signal needs the RSI cross (see [`rsi_warmup`]) and the
/// regime state on the same bar, so the first signal is the later of the
/// two availabilities. The regime gate is a state, not a cross, so it
/// adds no extra bar beyond its own first defined value. Returns `None`
/// for a zero RSI period.
pub fn rsi_regime_warmup(period: usize, regime: RegimeFilter) -> Option<WarmupRule> {
    let rsi = rsi_warmup(period)?;
    let first = rsi.first_signal_index.max(regime_first_index(regime));
    Some(WarmupRule::from_first_signal(first))
}

/// Warmup for the buy-and-hold benchmark.
///
/// No indicator is read, so under the same closed-bar / next-open
/// convention as every other family the signal can form at bar 0 and fill
/// at the open of bar 1. Callers that instead anchor the benchmark at the
/// very first open must say so explicitly; silently mixing the two
/// anchors would hand the benchmark one extra bar of exposure.
pub fn buy_and_hold_warmup() -> WarmupRule {
    WarmupRule::from_first_signal(0)
}

/// Warmup rule for any Step 5 strategy family, or `None` if the
/// configuration is invalid (zero period, or `fast >= slow`).
pub fn warmup_for(family: StrategyFamily) -> Option<WarmupRule> {
    match family {
        StrategyFamily::MaCrossover { fast, slow } => ma_crossover_warmup(fast, slow),
        StrategyFamily::Rsi { period } => rsi_warmup(period),
        StrategyFamily::RsiRegime { period, regime } => rsi_regime_warmup(period, regime),
        StrategyFamily::BuyAndHold => Some(buy_and_hold_warmup()),
    }
}

/// Fast periods in the Step 5 MA grid.
pub const MA_FAST_GRID: [usize; 4] = [5, 9, 12, 21];
/// Slow periods in the Step 5 MA grid.
pub const MA_SLOW_GRID: [usize; 4] = [21, 30, 50, 100];
/// RSI periods in the Step 5 RSI grids.
pub const RSI_PERIOD_GRID: [usize; 2] = [7, 14];

/// Longest warmup across the Step 5 MA grid (slow = 100): first signal at
/// bar 100, first fill at bar 101. Useful when a comparison wants every
/// MA pair tradable from the same bar.
pub fn ma_grid_max_warmup() -> WarmupRule {
    let slow = MA_SLOW_GRID.iter().copied().max().unwrap_or(0);
    WarmupRule::from_first_signal(slow)
}

/// Longest warmup across the Step 5 RSI grid (period = 14): first signal
/// at bar 15, first fill at bar 16.
pub fn rsi_grid_max_warmup() -> WarmupRule {
    let period = RSI_PERIOD_GRID.iter().copied().max().unwrap_or(0);
    WarmupRule::from_first_signal(period + 1)
}

/// Longest warmup across all Step 5 RSI + regime combinations. The
/// EMA200-slope filter dominates: first signal at bar 295, first fill at
/// bar 296 — roughly 3.1 days of 15m bars. Any fold evaluated without
/// pre-fold seeding history loses at least this many bars before this
/// family can trade, which must be reflected in fold design rather than
/// discovered from a suspiciously empty trade list.
pub fn rsi_regime_grid_max_warmup() -> WarmupRule {
    let rsi = rsi_grid_max_warmup().first_signal_index;
    let regime = [
        RegimeFilter::Ema200Slope96,
        RegimeFilter::Adx14Ranging,
        RegimeFilter::Atr14VolGate,
    ]
    .iter()
    .map(|&r| regime_first_index(r))
    .max()
    .unwrap_or(0);
    WarmupRule::from_first_signal(rsi.max(regime))
}

/// One-line plain-language rationale for a family's warmup, for reports.
/// States availability only; it makes no claim about performance.
pub fn warmup_rationale(family: StrategyFamily) -> &'static str {
    match family {
        StrategyFamily::MaCrossover { .. } => {
            "slow SMA first defined at slow-1; a cross also needs the previous bar"
        }
        StrategyFamily::Rsi { .. } => {
            "Wilder RSI first defined at period; a threshold cross also needs the previous bar"
        }
        StrategyFamily::RsiRegime {
            regime: RegimeFilter::Ema200Slope96,
            ..
        } => "EMA200 SMA-seeded at bar 199 and slope looks back 96 bars, dominating RSI warmup",
        StrategyFamily::RsiRegime {
            regime: RegimeFilter::Adx14Ranging,
            ..
        } => "ADX14 is a Wilder average of DX, first defined at bar 27, dominating RSI warmup",
        StrategyFamily::RsiRegime {
            regime: RegimeFilter::Atr14VolGate,
            ..
        } => "ATR14 first defined at bar 14; RSI cross warmup may dominate for period 14",
        StrategyFamily::BuyAndHold => "no indicator; signal at bar 0, next-open fill at bar 1",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ma_crossover_first_signal_is_slow_period() {
        // Slow SMA(21) appears at bar 20; a cross needs bar 19 vs 20
        // values of both averages, so the earliest cross signal is the
        // close of bar 21 and it fills at the open of bar 22.
        let rule = ma_crossover_warmup(9, 21).expect("valid pair");
        assert_eq!(rule.first_signal_index, 21);
        assert_eq!(rule.first_fill_index, 22);
        assert_eq!(rule.bars_required, 22);
        assert!(!rule.signal_available_at(20));
        assert!(rule.signal_available_at(21));
    }

    #[test]
    fn ma_crossover_rejects_invalid_periods() {
        assert_eq!(ma_crossover_warmup(0, 21), None);
        assert_eq!(ma_crossover_warmup(9, 0), None);
        assert_eq!(ma_crossover_warmup(21, 21), None);
        assert_eq!(ma_crossover_warmup(50, 21), None);
    }

    #[test]
    fn rsi_first_signal_is_period_plus_one() {
        // RSI(14): first value at bar 14, cross-below needs bar 13's
        // value too, so first entry signal at bar 15.
        let rule = rsi_warmup(14).expect("valid period");
        assert_eq!(rule.first_signal_index, 15);
        assert_eq!(rule.first_fill_index, 16);
        assert_eq!(rsi_warmup(7).expect("valid period").first_signal_index, 8);
        assert_eq!(rsi_warmup(0), None);
    }

    #[test]
    fn regime_first_indices_match_wilder_and_ema_seeding() {
        assert_eq!(regime_first_index(RegimeFilter::Ema200Slope96), 295);
        assert_eq!(regime_first_index(RegimeFilter::Adx14Ranging), 27);
        assert_eq!(regime_first_index(RegimeFilter::Atr14VolGate), 14);
    }

    #[test]
    fn rsi_regime_takes_the_later_availability() {
        // EMA200 slope dominates both RSI periods in the grid.
        for period in RSI_PERIOD_GRID {
            let rule = rsi_regime_warmup(period, RegimeFilter::Ema200Slope96)
                .expect("valid period");
            assert_eq!(rule.first_signal_index, 295);
            assert_eq!(rule.first_fill_index, 296);
        }
        // ADX14 (bar 27) dominates RSI(14) cross warmup (bar 15).
        let adx = rsi_regime_warmup(14, RegimeFilter::Adx14Ranging).expect("valid period");
        assert_eq!(adx.first_signal_index, 27);
        // ATR14 (bar 14) vs RSI(14) cross (bar 15): RSI dominates.
        let atr = rsi_regime_warmup(14, RegimeFilter::Atr14VolGate).expect("valid period");
        assert_eq!(atr.first_signal_index, 15);
        // ATR14 (bar 14) vs RSI(7) cross (bar 8): ATR dominates.
        let atr7 = rsi_regime_warmup(7, RegimeFilter::Atr14VolGate).expect("valid period");
        assert_eq!(atr7.first_signal_index, 14);
        assert_eq!(rsi_regime_warmup(0, RegimeFilter::Adx14Ranging), None);
    }

    #[test]
    fn buy_and_hold_has_no_indicator_warmup() {
        let rule = buy_and_hold_warmup();
        assert_eq!(rule.first_signal_index, 0);
        assert_eq!(rule.first_fill_index, 1);
        assert!(rule.signal_available_at(0));
    }

    #[test]
    fn tradable_signal_bars_excludes_warmup_and_final_bar() {
        // 7-day test fold of 15m bars = 672 bars. In isolation, the
        // EMA200-slope family can signal on bars 295..=670 (bar 671 has
        // no next open inside the fold): 376 tradable signal bars.
        let rule = rsi_regime_grid_max_warmup();
        assert_eq!(rule.tradable_signal_bars(672), 376);
        // A slice no longer than the warmup yields nothing tradable.
        assert_eq!(rule.tradable_signal_bars(296), 0);
        assert_eq!(rule.tradable_signal_bars(0), 0);
        // Buy-and-hold in the same fold: bars 0..=670.
        assert_eq!(buy_and_hold_warmup().tradable_signal_bars(672), 671);
    }

    #[test]
    fn grid_maxima_and_dispatch_agree() {
        assert_eq!(ma_grid_max_warmup().first_signal_index, 100);
        assert_eq!(rsi_grid_max_warmup().first_signal_index, 15);
        assert_eq!(rsi_regime_grid_max_warmup().first_signal_index, 295);
        // Every valid grid pair's warmup is bounded by the grid maximum.
        for &fast in &MA_FAST_GRID {
            for &slow in &MA_SLOW_GRID {
                if let Some(rule) = ma_crossover_warmup(fast, slow) {
                    assert!(rule.first_signal_index <= ma_grid_max_warmup().first_signal_index);
                }
            }
        }
        let via_dispatch = warmup_for(StrategyFamily::RsiRegime {
            period: 14,
            regime: RegimeFilter::Adx14Ranging,
        })
        .expect("valid family");
        assert_eq!(via_dispatch.first_signal_index, 27);
        assert_eq!(
            warmup_for(StrategyFamily::MaCrossover { fast: 21, slow: 21 }),
            None
        );
        assert!(!warmup_rationale(StrategyFamily::BuyAndHold).is_empty());
    }
}
