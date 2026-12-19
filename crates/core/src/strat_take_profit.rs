//! Take-profit / stop-loss level calculator.
//!
//! Market-agnostic arithmetic for deriving exit levels from an entry price.
//! Levels can be built from percentages, absolute distances, ATR multiples,
//! or a target risk/reward ratio, then rounded conservatively to a tick size,
//! split into a partial take-profit ladder, or moved as a trailing stop.
//!
//! This module only computes prices. It places no orders, holds no
//! credentials, and makes no claim that any level is profitable; callers
//! (paper trading / testnet adapters) decide what to do with the result.
//! All inputs are validated: non-finite or non-positive prices, percentages
//! that would push a level to zero or below, and inconsistent level
//! orderings are rejected with [`TpSlError`] instead of panicking.

use std::fmt;

/// Direction of an open position, from the holder's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PositionSide {
    /// Bought first; profit when price rises.
    Long,
    /// Sold first; profit when price falls.
    Short,
}

impl PositionSide {
    /// `+1.0` for long, `-1.0` for short, so `entry + sign * distance`
    /// moves in the profitable direction.
    pub fn sign(self) -> f64 {
        match self {
            PositionSide::Long => 1.0,
            PositionSide::Short => -1.0,
        }
    }

    /// True for a long position.
    pub fn is_long(self) -> bool {
        matches!(self, PositionSide::Long)
    }

    /// The opposite side.
    pub fn opposite(self) -> PositionSide {
        match self {
            PositionSide::Long => PositionSide::Short,
            PositionSide::Short => PositionSide::Long,
        }
    }
}

/// Why a level calculation was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TpSlError {
    /// A value was NaN or infinite; payload names the offending input.
    NonFinite(&'static str),
    /// A value that must be strictly positive was zero or negative.
    NonPositive(&'static str),
    /// A percentage would move a level to zero or below, or was negative.
    PercentOutOfRange,
    /// Levels are on the wrong side of the entry for the position side.
    InvalidLevels,
    /// A ladder was requested with zero steps or empty weights.
    EmptyLadder,
    /// Ladder weights were non-positive or did not sum to a positive total.
    InvalidWeights,
}

impl fmt::Display for TpSlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TpSlError::NonFinite(name) => write!(f, "{name} must be finite"),
            TpSlError::NonPositive(name) => write!(f, "{name} must be positive"),
            TpSlError::PercentOutOfRange => write!(f, "percentage moves a level to zero or below"),
            TpSlError::InvalidLevels => write!(f, "take-profit/stop-loss on wrong side of entry"),
            TpSlError::EmptyLadder => write!(f, "ladder needs at least one step"),
            TpSlError::InvalidWeights => write!(f, "ladder weights must all be positive"),
        }
    }
}

impl std::error::Error for TpSlError {}

/// Result alias for this module.
pub type TpSlResult<T> = Result<T, TpSlError>;

/// A complete set of exit levels for one position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExitLevels {
    /// Position direction the levels were built for.
    pub side: PositionSide,
    /// Entry (fill) price.
    pub entry: f64,
    /// Price at which the position is closed for a profit.
    pub take_profit: f64,
    /// Price at which the position is closed for a loss.
    pub stop_loss: f64,
}

/// What a price (or candle) implies for an open position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExitOutcome {
    /// Neither level was reached.
    Open,
    /// The take-profit level was reached.
    TakeProfit,
    /// The stop-loss level was reached.
    StopLoss,
}

/// Outcome of checking a whole candle against the levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CandleExit {
    /// The outcome, assuming the stop is hit first when both are touched.
    pub outcome: ExitOutcome,
    /// True when the candle range touched both levels, so the true order
    /// of events inside the candle is unknowable from OHLC alone.
    pub ambiguous: bool,
}

/// One rung of a partial take-profit ladder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartialTakeProfit {
    /// Price at which this portion is closed.
    pub price: f64,
    /// Fraction of the position closed here, in `(0, 1]`.
    pub fraction: f64,
}

fn require_finite(value: f64, name: &'static str) -> TpSlResult<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(TpSlError::NonFinite(name))
    }
}

fn require_positive(value: f64, name: &'static str) -> TpSlResult<f64> {
    let value = require_finite(value, name)?;
    if value > 0.0 {
        Ok(value)
    } else {
        Err(TpSlError::NonPositive(name))
    }
}

fn require_non_negative(value: f64, name: &'static str) -> TpSlResult<f64> {
    let value = require_finite(value, name)?;
    if value >= 0.0 {
        Ok(value)
    } else {
        Err(TpSlError::NonPositive(name))
    }
}

impl ExitLevels {
    /// Build levels directly, validating ordering for the side.
    ///
    /// For a long, `stop_loss < entry < take_profit` must hold; for a
    /// short the reverse. Equality with the entry is rejected: a level
    /// at the entry price is a breakeven stop, not a TP/SL pair, and
    /// accepting it here would make risk/reward undefined.
    pub fn new(
        side: PositionSide,
        entry: f64,
        take_profit: f64,
        stop_loss: f64,
    ) -> TpSlResult<ExitLevels> {
        let levels = ExitLevels {
            side,
            entry: require_positive(entry, "entry")?,
            take_profit: require_positive(take_profit, "take_profit")?,
            stop_loss: require_positive(stop_loss, "stop_loss")?,
        };
        levels.validate()?;
        Ok(levels)
    }

    /// Check that the levels sit on the correct sides of the entry.
    pub fn validate(&self) -> TpSlResult<()> {
        require_positive(self.entry, "entry")?;
        require_positive(self.take_profit, "take_profit")?;
        require_positive(self.stop_loss, "stop_loss")?;
        let ordered = match self.side {
            PositionSide::Long => self.stop_loss < self.entry && self.entry < self.take_profit,
            PositionSide::Short => self.take_profit < self.entry && self.entry < self.stop_loss,
        };
        if ordered {
            Ok(())
        } else {
            Err(TpSlError::InvalidLevels)
        }
    }

    /// Absolute distance from entry to take-profit (always positive).
    pub fn reward_distance(&self) -> f64 {
        (self.take_profit - self.entry).abs()
    }

    /// Absolute distance from entry to stop-loss (always positive).
    pub fn risk_distance(&self) -> f64 {
        (self.entry - self.stop_loss).abs()
    }

    /// Reward distance as a percentage of the entry price.
    pub fn reward_percent(&self) -> f64 {
        self.reward_distance() / self.entry * 100.0
    }

    /// Risk distance as a percentage of the entry price.
    pub fn risk_percent(&self) -> f64 {
        self.risk_distance() / self.entry * 100.0
    }

    /// Reward divided by risk, e.g. `2.0` means risking 1 to make 2.
    /// `None` only if the risk distance is zero (invalid levels).
    pub fn risk_reward_ratio(&self) -> Option<f64> {
        let risk = self.risk_distance();
        if risk > 0.0 {
            Some(self.reward_distance() / risk)
        } else {
            None
        }
    }

    /// Outcome if the position were marked at `price` right now.
    /// Non-finite prices report [`ExitOutcome::Open`] rather than
    /// fabricating an exit.
    pub fn outcome_at(&self, price: f64) -> ExitOutcome {
        if !price.is_finite() {
            return ExitOutcome::Open;
        }
        match self.side {
            PositionSide::Long => {
                if price >= self.take_profit {
                    ExitOutcome::TakeProfit
                } else if price <= self.stop_loss {
                    ExitOutcome::StopLoss
                } else {
                    ExitOutcome::Open
                }
            }
            PositionSide::Short => {
                if price <= self.take_profit {
                    ExitOutcome::TakeProfit
                } else if price >= self.stop_loss {
                    ExitOutcome::StopLoss
                } else {
                    ExitOutcome::Open
                }
            }
        }
    }

    /// Outcome for a candle spanning `low..=high`.
    ///
    /// When the range touches both levels the result is reported as a
    /// stop-loss with `ambiguous: true` — the conservative assumption
    /// for backtests, since OHLC cannot reveal which came first.
    /// A malformed range (`low > high`, non-finite) is treated as open.
    pub fn outcome_for_candle(&self, high: f64, low: f64) -> CandleExit {
        if !high.is_finite() || !low.is_finite() || low > high {
            return CandleExit {
                outcome: ExitOutcome::Open,
                ambiguous: false,
            };
        }
        let (hit_tp, hit_sl) = match self.side {
            PositionSide::Long => (high >= self.take_profit, low <= self.stop_loss),
            PositionSide::Short => (low <= self.take_profit, high >= self.stop_loss),
        };
        let outcome = if hit_sl {
            ExitOutcome::StopLoss
        } else if hit_tp {
            ExitOutcome::TakeProfit
        } else {
            ExitOutcome::Open
        };
        CandleExit {
            outcome,
            ambiguous: hit_tp && hit_sl,
        }
    }

    /// Profit/loss at `price` expressed in units of initial risk ("R").
    /// `+2.0` means the gain equals twice the stop distance; `-1.0` is
    /// exactly the stop. `None` for non-finite prices or zero risk.
    pub fn r_multiple(&self, price: f64) -> Option<f64> {
        let risk = self.risk_distance();
        if !price.is_finite() || risk <= 0.0 {
            return None;
        }
        Some(self.side.sign() * (price - self.entry) / risk)
    }

    /// Signed percentage move still needed from `price` to reach the
    /// take-profit (positive while the target is unreached, for both
    /// sides). `None` for non-finite or non-positive prices.
    pub fn percent_to_take_profit(&self, price: f64) -> Option<f64> {
        if !price.is_finite() || price <= 0.0 {
            return None;
        }
        Some(self.side.sign() * (self.take_profit - price) / price * 100.0)
    }

    /// Signed percentage move from `price` down/up to the stop-loss
    /// (positive while the stop is unreached, for both sides).
    pub fn percent_to_stop_loss(&self, price: f64) -> Option<f64> {
        if !price.is_finite() || price <= 0.0 {
            return None;
        }
        Some(self.side.sign() * (price - self.stop_loss) / price * 100.0)
    }

    /// Round both levels to a venue tick size, toward the entry price.
    ///
    /// Rounding toward entry is the conservative direction: the
    /// take-profit becomes slightly easier to reach and the stop
    /// slightly tighter, so the rounded levels never promise more
    /// reward or less risk than the unrounded plan. The entry itself
    /// is left untouched. Fails if rounding collapses a level onto
    /// or past the entry (tick too coarse for the distances).
    pub fn rounded_to_tick(&self, tick_size: f64) -> TpSlResult<ExitLevels> {
        let tick = require_positive(tick_size, "tick_size")?;
        let toward_entry = |level: f64| -> f64 {
            let units = level / tick;
            let rounded = if level > self.entry {
                units.floor()
            } else {
                units.ceil()
            };
            rounded * tick
        };
        ExitLevels::new(
            self.side,
            self.entry,
            toward_entry(self.take_profit),
            toward_entry(self.stop_loss),
        )
    }
}

/// Levels from percentage distances, e.g. `tp_percent = 3.0` puts the
/// take-profit 3% in the profitable direction from entry.
///
/// Both percentages must be positive, and the one moving against the
/// position toward zero (stop for long, target for short) must be
/// under 100 so the level stays a positive price.
pub fn from_percents(
    side: PositionSide,
    entry: f64,
    tp_percent: f64,
    sl_percent: f64,
) -> TpSlResult<ExitLevels> {
    let entry = require_positive(entry, "entry")?;
    let tp_percent = require_positive(tp_percent, "tp_percent")?;
    let sl_percent = require_positive(sl_percent, "sl_percent")?;
    let sign = side.sign();
    let take_profit = entry * (1.0 + sign * tp_percent / 100.0);
    let stop_loss = entry * (1.0 - sign * sl_percent / 100.0);
    if take_profit <= 0.0 || stop_loss <= 0.0 {
        return Err(TpSlError::PercentOutOfRange);
    }
    ExitLevels::new(side, entry, take_profit, stop_loss)
}

/// Levels from absolute price distances from the entry.
pub fn from_distances(
    side: PositionSide,
    entry: f64,
    tp_distance: f64,
    sl_distance: f64,
) -> TpSlResult<ExitLevels> {
    let entry = require_positive(entry, "entry")?;
    let tp_distance = require_positive(tp_distance, "tp_distance")?;
    let sl_distance = require_positive(sl_distance, "sl_distance")?;
    let sign = side.sign();
    let take_profit = entry + sign * tp_distance;
    let stop_loss = entry - sign * sl_distance;
    if take_profit <= 0.0 || stop_loss <= 0.0 {
        return Err(TpSlError::PercentOutOfRange);
    }
    ExitLevels::new(side, entry, take_profit, stop_loss)
}

/// Levels from ATR (average true range) multiples, e.g. a stop at
/// `1.5 * atr` and a target at `3.0 * atr`. The ATR value itself is
/// computed by the caller's indicator code; this only scales it.
pub fn from_atr(
    side: PositionSide,
    entry: f64,
    atr: f64,
    tp_multiple: f64,
    sl_multiple: f64,
) -> TpSlResult<ExitLevels> {
    let atr = require_positive(atr, "atr")?;
    let tp_multiple = require_positive(tp_multiple, "tp_multiple")?;
    let sl_multiple = require_positive(sl_multiple, "sl_multiple")?;
    from_distances(side, entry, atr * tp_multiple, atr * sl_multiple)
}

/// Derive the take-profit from a chosen stop-loss and a target
/// risk/reward ratio (`2.0` = target twice as far as the stop).
pub fn take_profit_from_stop(
    side: PositionSide,
    entry: f64,
    stop_loss: f64,
    risk_reward: f64,
) -> TpSlResult<ExitLevels> {
    let entry = require_positive(entry, "entry")?;
    let stop_loss = require_positive(stop_loss, "stop_loss")?;
    let risk_reward = require_positive(risk_reward, "risk_reward")?;
    let risk = match side {
        PositionSide::Long => entry - stop_loss,
        PositionSide::Short => stop_loss - entry,
    };
    if risk <= 0.0 {
        return Err(TpSlError::InvalidLevels);
    }
    let take_profit = entry + side.sign() * risk * risk_reward;
    if take_profit <= 0.0 {
        return Err(TpSlError::PercentOutOfRange);
    }
    ExitLevels::new(side, entry, take_profit, stop_loss)
}

/// Derive the stop-loss from a chosen take-profit and a target
/// risk/reward ratio. Inverse of [`take_profit_from_stop`].
pub fn stop_from_take_profit(
    side: PositionSide,
    entry: f64,
    take_profit: f64,
    risk_reward: f64,
) -> TpSlResult<ExitLevels> {
    let entry = require_positive(entry, "entry")?;
    let take_profit = require_positive(take_profit, "take_profit")?;
    let risk_reward = require_positive(risk_reward, "risk_reward")?;
    let reward = match side {
        PositionSide::Long => take_profit - entry,
        PositionSide::Short => entry - take_profit,
    };
    if reward <= 0.0 {
        return Err(TpSlError::InvalidLevels);
    }
    let stop_loss = entry - side.sign() * reward / risk_reward;
    if stop_loss <= 0.0 {
        return Err(TpSlError::PercentOutOfRange);
    }
    ExitLevels::new(side, entry, take_profit, stop_loss)
}

/// Price at which closing exactly covers round-trip percentage fees.
///
/// `fee_percent` is charged on each side (entry and exit) as a
/// percentage of traded value. For a long the exit must satisfy
/// `exit * (1 - fee) = entry * (1 + fee)`; the short mirrors it.
/// With zero fees this is the entry price itself.
pub fn breakeven_price(side: PositionSide, entry: f64, fee_percent: f64) -> TpSlResult<f64> {
    let entry = require_positive(entry, "entry")?;
    let fee_percent = require_non_negative(fee_percent, "fee_percent")?;
    if fee_percent >= 100.0 {
        return Err(TpSlError::PercentOutOfRange);
    }
    let fee = fee_percent / 100.0;
    let price = match side {
        PositionSide::Long => entry * (1.0 + fee) / (1.0 - fee),
        PositionSide::Short => entry * (1.0 - fee) / (1.0 + fee),
    };
    require_positive(price, "breakeven")
}

/// A trailing stop `trail_distance` behind the best price seen so far
/// (`extreme` is the highest price for a long, lowest for a short).
pub fn trailing_stop(side: PositionSide, extreme: f64, trail_distance: f64) -> TpSlResult<f64> {
    let extreme = require_positive(extreme, "extreme")?;
    let trail_distance = require_positive(trail_distance, "trail_distance")?;
    let stop = extreme - side.sign() * trail_distance;
    if stop <= 0.0 {
        return Err(TpSlError::PercentOutOfRange);
    }
    Ok(stop)
}

/// Percentage variant of [`trailing_stop`]: the stop trails
/// `trail_percent` behind the extreme price.
pub fn trailing_stop_percent(
    side: PositionSide,
    extreme: f64,
    trail_percent: f64,
) -> TpSlResult<f64> {
    let extreme = require_positive(extreme, "extreme")?;
    let trail_percent = require_positive(trail_percent, "trail_percent")?;
    trailing_stop(side, extreme, extreme * trail_percent / 100.0)
}

/// Move a trailing stop only in the favourable direction.
///
/// Returns whichever of the current stop and the freshly computed
/// trailing stop is tighter (higher for long, lower for short), so a
/// retracement never loosens the stop. A non-finite `current_stop`
/// is treated as "no stop yet" and replaced by the fresh value.
pub fn update_trailing_stop(
    side: PositionSide,
    current_stop: f64,
    extreme: f64,
    trail_distance: f64,
) -> TpSlResult<f64> {
    let fresh = trailing_stop(side, extreme, trail_distance)?;
    if !current_stop.is_finite() || current_stop <= 0.0 {
        return Ok(fresh);
    }
    Ok(match side {
        PositionSide::Long => current_stop.max(fresh),
        PositionSide::Short => current_stop.min(fresh),
    })
}

/// Split a take-profit into `steps` evenly spaced partial exits.
///
/// Prices run from `final_tp_percent / steps` up to the full
/// `final_tp_percent`, each closing an equal fraction of the position;
/// fractions sum to exactly 1.0 (the last rung absorbs rounding).
pub fn partial_ladder(
    side: PositionSide,
    entry: f64,
    final_tp_percent: f64,
    steps: usize,
) -> TpSlResult<Vec<PartialTakeProfit>> {
    let entry = require_positive(entry, "entry")?;
    let final_tp_percent = require_positive(final_tp_percent, "final_tp_percent")?;
    if steps == 0 {
        return Err(TpSlError::EmptyLadder);
    }
    let sign = side.sign();
    let final_price = entry * (1.0 + sign * final_tp_percent / 100.0);
    if final_price <= 0.0 {
        return Err(TpSlError::PercentOutOfRange);
    }
    let count = steps as f64;
    let mut ladder = Vec::with_capacity(steps);
    let mut allocated = 0.0;
    for index in 0..steps {
        let step = (index + 1) as f64;
        let price = entry * (1.0 + sign * final_tp_percent * step / count / 100.0);
        let fraction = if index + 1 == steps {
            1.0 - allocated
        } else {
            1.0 / count
        };
        allocated += fraction;
        ladder.push(PartialTakeProfit { price, fraction });
    }
    Ok(ladder)
}

/// Normalise arbitrary positive weights into ladder fractions summing
/// to 1.0, paired with caller-supplied target prices in order.
///
/// `prices` and `weights` must have the same non-zero length; prices
/// are validated as positive but their ordering versus the entry is
/// the caller's responsibility (they may encode any exit plan).
pub fn weighted_ladder(prices: &[f64], weights: &[f64]) -> TpSlResult<Vec<PartialTakeProfit>> {
    if prices.is_empty() || prices.len() != weights.len() {
        return Err(TpSlError::EmptyLadder);
    }
    for price in prices {
        require_positive(*price, "price")?;
    }
    let mut total = 0.0;
    for weight in weights {
        let weight = require_finite(*weight, "weight")?;
        if weight <= 0.0 {
            return Err(TpSlError::InvalidWeights);
        }
        total += weight;
    }
    if !total.is_finite() || total <= 0.0 {
        return Err(TpSlError::InvalidWeights);
    }
    let mut ladder = Vec::with_capacity(prices.len());
    let mut allocated = 0.0;
    for (index, (price, weight)) in prices.iter().zip(weights).enumerate() {
        let fraction = if index + 1 == prices.len() {
            1.0 - allocated
        } else {
            weight / total
        };
        allocated += fraction;
        ladder.push(PartialTakeProfit {
            price: *price,
            fraction,
        });
    }
    Ok(ladder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn long_from_percents() {
        let levels = from_percents(PositionSide::Long, 100.0, 6.0, 2.0).unwrap();
        close(levels.take_profit, 106.0);
        close(levels.stop_loss, 98.0);
        close(levels.reward_percent(), 6.0);
        close(levels.risk_percent(), 2.0);
        close(levels.risk_reward_ratio().unwrap(), 3.0);
    }

    #[test]
    fn short_from_percents_mirrors_long() {
        let levels = from_percents(PositionSide::Short, 100.0, 6.0, 2.0).unwrap();
        close(levels.take_profit, 94.0);
        close(levels.stop_loss, 102.0);
        close(levels.risk_reward_ratio().unwrap(), 3.0);
        assert_eq!(levels.outcome_at(93.0), ExitOutcome::TakeProfit);
        assert_eq!(levels.outcome_at(103.0), ExitOutcome::StopLoss);
        assert_eq!(levels.outcome_at(100.0), ExitOutcome::Open);
    }

    #[test]
    fn atr_and_distance_constructors_agree() {
        let by_atr = from_atr(PositionSide::Long, 50.0, 2.0, 3.0, 1.5).unwrap();
        let by_dist = from_distances(PositionSide::Long, 50.0, 6.0, 3.0).unwrap();
        close(by_atr.take_profit, by_dist.take_profit);
        close(by_atr.stop_loss, by_dist.stop_loss);
    }

    #[test]
    fn risk_reward_derivations_are_inverse() {
        let levels = take_profit_from_stop(PositionSide::Long, 100.0, 95.0, 2.0).unwrap();
        close(levels.take_profit, 110.0);
        let back =
            stop_from_take_profit(PositionSide::Long, 100.0, levels.take_profit, 2.0).unwrap();
        close(back.stop_loss, 95.0);

        let short = take_profit_from_stop(PositionSide::Short, 100.0, 104.0, 1.5).unwrap();
        close(short.take_profit, 94.0);
    }

    #[test]
    fn invalid_inputs_are_rejected_not_panicking() {
        assert!(from_percents(PositionSide::Long, 0.0, 5.0, 2.0).is_err());
        assert!(from_percents(PositionSide::Long, f64::NAN, 5.0, 2.0).is_err());
        // A 100%+ stop on a long would price the stop at or below zero.
        assert_eq!(
            from_percents(PositionSide::Long, 100.0, 5.0, 100.0),
            Err(TpSlError::PercentOutOfRange)
        );
        assert!(from_percents(PositionSide::Short, 100.0, 150.0, 2.0).is_err());
        assert!(from_atr(PositionSide::Long, 100.0, 0.0, 2.0, 1.0).is_err());
        // Stop on the profitable side is not a stop.
        assert_eq!(
            take_profit_from_stop(PositionSide::Long, 100.0, 105.0, 2.0),
            Err(TpSlError::InvalidLevels)
        );
        assert!(ExitLevels::new(PositionSide::Long, 100.0, 90.0, 110.0).is_err());
    }

    #[test]
    fn candle_touching_both_levels_is_ambiguous_stop() {
        let levels = from_percents(PositionSide::Long, 100.0, 5.0, 5.0).unwrap();
        let both = levels.outcome_for_candle(106.0, 94.0);
        assert_eq!(both.outcome, ExitOutcome::StopLoss);
        assert!(both.ambiguous);
        let clean = levels.outcome_for_candle(106.0, 99.0);
        assert_eq!(clean.outcome, ExitOutcome::TakeProfit);
        assert!(!clean.ambiguous);
        let malformed = levels.outcome_for_candle(90.0, 110.0);
        assert_eq!(malformed.outcome, ExitOutcome::Open);
    }

    #[test]
    fn r_multiple_and_remaining_percents() {
        let levels = from_percents(PositionSide::Long, 100.0, 10.0, 5.0).unwrap();
        close(levels.r_multiple(110.0).unwrap(), 2.0);
        close(levels.r_multiple(95.0).unwrap(), -1.0);
        close(levels.r_multiple(100.0).unwrap(), 0.0);
        assert!(levels.r_multiple(f64::INFINITY).is_none());
        close(levels.percent_to_take_profit(100.0).unwrap(), 10.0);
        close(levels.percent_to_stop_loss(100.0).unwrap(), 5.0);
    }

    #[test]
    fn tick_rounding_moves_toward_entry() {
        let levels = ExitLevels::new(PositionSide::Long, 100.0, 106.37, 97.63).unwrap();
        let rounded = levels.rounded_to_tick(0.25).unwrap();
        close(rounded.take_profit, 106.25);
        close(rounded.stop_loss, 97.75);
        // A tick coarser than the distances collapses the levels.
        assert!(levels.rounded_to_tick(50.0).is_err());
        assert!(levels.rounded_to_tick(0.0).is_err());
    }

    #[test]
    fn trailing_stop_never_loosens() {
        let stop = trailing_stop(PositionSide::Long, 120.0, 5.0).unwrap();
        close(stop, 115.0);
        // Price retraced: extreme lower, stop must stay at 115.
        let kept = update_trailing_stop(PositionSide::Long, stop, 118.0, 5.0).unwrap();
        close(kept, 115.0);
        let raised = update_trailing_stop(PositionSide::Long, stop, 130.0, 5.0).unwrap();
        close(raised, 125.0);
        let short = trailing_stop_percent(PositionSide::Short, 80.0, 5.0).unwrap();
        close(short, 84.0);
    }

    #[test]
    fn breakeven_covers_round_trip_fees() {
        close(
            breakeven_price(PositionSide::Long, 100.0, 0.0).unwrap(),
            100.0,
        );
        let long = breakeven_price(PositionSide::Long, 100.0, 0.1).unwrap();
        assert!(long > 100.0);
        // Selling at breakeven after 0.1% exit fee repays entry plus fee.
        close(long * 0.999, 100.1);
        let short = breakeven_price(PositionSide::Short, 100.0, 0.1).unwrap();
        assert!(short < 100.0);
        assert!(breakeven_price(PositionSide::Long, 100.0, 100.0).is_err());
    }

    #[test]
    fn ladders_sum_to_full_position() {
        let ladder = partial_ladder(PositionSide::Long, 100.0, 9.0, 3).unwrap();
        assert_eq!(ladder.len(), 3);
        close(ladder[0].price, 103.0);
        close(ladder[1].price, 106.0);
        close(ladder[2].price, 109.0);
        let total: f64 = ladder.iter().map(|rung| rung.fraction).sum();
        close(total, 1.0);
        assert!(partial_ladder(PositionSide::Long, 100.0, 9.0, 0).is_err());

        let weighted = weighted_ladder(&[105.0, 110.0], &[3.0, 1.0]).unwrap();
        close(weighted[0].fraction, 0.75);
        close(weighted[1].fraction, 0.25);
        assert!(weighted_ladder(&[105.0], &[1.0, 2.0]).is_err());
        assert!(weighted_ladder(&[105.0], &[0.0]).is_err());
        assert!(weighted_ladder(&[], &[]).is_err());
    }
}
