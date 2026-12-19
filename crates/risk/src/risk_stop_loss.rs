//! Stop-loss distance validation.
//!
//! A stop-loss that sits too close to the entry price is likely to be hit
//! by ordinary noise; one that sits too far away risks more than the
//! position was sized for. This module checks the distance between an
//! entry price and a stop price against configurable bounds expressed in
//! basis points (bps, where 100 bps = 1%) and, optionally, an absolute
//! price distance and a tick size.
//!
//! The module is market-agnostic: it knows nothing about any exchange,
//! symbol, or account. It only validates prices it is handed, so the same
//! rules can guard paper trading, backtests, and testnet orders alike.
//! Nothing here places orders or makes any claim about profitability.

use std::fmt;

/// Number of basis points in 100%.
pub const BPS_DENOMINATOR: f64 = 10_000.0;

/// Relative tolerance used when checking tick alignment, so that prices
/// such as `0.30000000000000004` still count as aligned to a `0.01` tick.
pub const TICK_ALIGNMENT_EPSILON: f64 = 1e-9;

/// Which side of the market a position is on.
///
/// The side decides where a valid stop must sit: below the entry for a
/// long position, above the entry for a short position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PositionSide {
    /// Bought first, expecting the price to rise; stop sits below entry.
    Long,
    /// Sold first, expecting the price to fall; stop sits above entry.
    Short,
}

impl PositionSide {
    /// Returns the opposite side.
    #[must_use]
    pub fn opposite(self) -> Self {
        match self {
            Self::Long => Self::Short,
            Self::Short => Self::Long,
        }
    }

    /// Returns `1.0` for long and `-1.0` for short, for signed arithmetic.
    #[must_use]
    pub fn sign(self) -> f64 {
        match self {
            Self::Long => 1.0,
            Self::Short => -1.0,
        }
    }
}

impl fmt::Display for PositionSide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Long => write!(f, "long"),
            Self::Short => write!(f, "short"),
        }
    }
}

/// Bounds a stop-loss distance must satisfy.
///
/// Distances are measured relative to the entry price in basis points.
/// `min_distance_abs` adds an absolute floor (in price units) on top of
/// the bps floor, which matters for very cheap instruments where a bps
/// distance can be smaller than one tick. A `tick_size` of `0.0`
/// disables the tick-alignment check.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StopLossConfig {
    /// Smallest allowed distance from entry, in basis points.
    pub min_distance_bps: f64,
    /// Largest allowed distance from entry, in basis points.
    pub max_distance_bps: f64,
    /// Smallest allowed absolute distance from entry, in price units.
    /// `0.0` means no absolute floor beyond the bps floor.
    pub min_distance_abs: f64,
    /// Price increment the stop must align to. `0.0` disables the check.
    pub tick_size: f64,
}

impl Default for StopLossConfig {
    /// Defaults to 10 bps (0.1%) minimum and 1000 bps (10%) maximum.
    ///
    /// These are placeholders for a foundation build, not advice; callers
    /// are expected to configure bounds that fit their own strategy.
    fn default() -> Self {
        Self {
            min_distance_bps: 10.0,
            max_distance_bps: 1_000.0,
            min_distance_abs: 0.0,
            tick_size: 0.0,
        }
    }
}

impl StopLossConfig {
    /// Creates a config from bps bounds, with no absolute floor or tick.
    ///
    /// # Errors
    /// Returns [`StopLossError::InvalidConfig`] if the bounds are not
    /// finite, are negative, or the minimum exceeds the maximum.
    pub fn new(min_distance_bps: f64, max_distance_bps: f64) -> Result<Self, StopLossError> {
        let config = Self {
            min_distance_bps,
            max_distance_bps,
            min_distance_abs: 0.0,
            tick_size: 0.0,
        };
        config.validate()?;
        Ok(config)
    }

    /// Returns a copy with an absolute minimum distance set.
    ///
    /// # Errors
    /// Returns [`StopLossError::InvalidConfig`] if the value is not
    /// finite or is negative.
    pub fn with_min_distance_abs(mut self, min_distance_abs: f64) -> Result<Self, StopLossError> {
        self.min_distance_abs = min_distance_abs;
        self.validate()?;
        Ok(self)
    }

    /// Returns a copy with a tick size set (`0.0` disables alignment).
    ///
    /// # Errors
    /// Returns [`StopLossError::InvalidConfig`] if the value is not
    /// finite or is negative.
    pub fn with_tick_size(mut self, tick_size: f64) -> Result<Self, StopLossError> {
        self.tick_size = tick_size;
        self.validate()?;
        Ok(self)
    }

    /// Checks that every field is finite and internally consistent.
    ///
    /// # Errors
    /// Returns [`StopLossError::InvalidConfig`] describing the first
    /// problem found.
    pub fn validate(&self) -> Result<(), StopLossError> {
        if !self.min_distance_bps.is_finite() || self.min_distance_bps < 0.0 {
            return Err(StopLossError::InvalidConfig(
                "min_distance_bps must be finite and >= 0",
            ));
        }
        if !self.max_distance_bps.is_finite() || self.max_distance_bps < 0.0 {
            return Err(StopLossError::InvalidConfig(
                "max_distance_bps must be finite and >= 0",
            ));
        }
        if self.min_distance_bps > self.max_distance_bps {
            return Err(StopLossError::InvalidConfig(
                "min_distance_bps must not exceed max_distance_bps",
            ));
        }
        if !self.min_distance_abs.is_finite() || self.min_distance_abs < 0.0 {
            return Err(StopLossError::InvalidConfig(
                "min_distance_abs must be finite and >= 0",
            ));
        }
        if !self.tick_size.is_finite() || self.tick_size < 0.0 {
            return Err(StopLossError::InvalidConfig(
                "tick_size must be finite and >= 0",
            ));
        }
        Ok(())
    }

    /// Smallest allowed absolute distance for a given entry price,
    /// combining the bps floor and the absolute floor.
    #[must_use]
    pub fn min_distance_abs_for(&self, entry_price: f64) -> f64 {
        let bps_floor = entry_price * self.min_distance_bps / BPS_DENOMINATOR;
        bps_floor.max(self.min_distance_abs)
    }

    /// Largest allowed absolute distance for a given entry price.
    #[must_use]
    pub fn max_distance_abs_for(&self, entry_price: f64) -> f64 {
        entry_price * self.max_distance_bps / BPS_DENOMINATOR
    }
}

/// A stop-loss that passed validation, with its measured distances.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StopLossAssessment {
    /// The entry price that was validated against.
    pub entry_price: f64,
    /// The stop price that was validated.
    pub stop_price: f64,
    /// The position side the stop protects.
    pub side: PositionSide,
    /// Absolute distance between entry and stop, in price units.
    pub distance_abs: f64,
    /// Distance as a fraction of the entry price (`0.01` means 1%).
    pub distance_fraction: f64,
    /// Distance in basis points (`100.0` means 1%).
    pub distance_bps: f64,
    /// Distance measured in ticks, when a tick size was configured.
    pub distance_ticks: Option<f64>,
}

/// Why a stop-loss was rejected.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StopLossError {
    /// The entry price was not a finite, positive number.
    InvalidEntryPrice(f64),
    /// The stop price was not a finite, positive number.
    InvalidStopPrice(f64),
    /// A target (take-profit) price was not finite and positive.
    InvalidTargetPrice(f64),
    /// The configuration itself is inconsistent.
    InvalidConfig(&'static str),
    /// The stop sits on the wrong side of the entry (or exactly on it),
    /// so it would trigger immediately or never protect the position.
    StopOnWrongSide {
        /// The position side that was being protected.
        side: PositionSide,
        /// The entry price.
        entry_price: f64,
        /// The offending stop price.
        stop_price: f64,
    },
    /// The target sits on the wrong side of the entry for the position.
    TargetOnWrongSide {
        /// The position side.
        side: PositionSide,
        /// The entry price.
        entry_price: f64,
        /// The offending target price.
        target_price: f64,
    },
    /// The stop is closer to the entry than the configured minimum.
    DistanceTooSmall {
        /// Measured distance in basis points.
        actual_bps: f64,
        /// Configured minimum distance in basis points.
        min_bps: f64,
    },
    /// The stop is farther from the entry than the configured maximum.
    DistanceTooLarge {
        /// Measured distance in basis points.
        actual_bps: f64,
        /// Configured maximum distance in basis points.
        max_bps: f64,
    },
    /// The stop is closer than the configured absolute minimum distance.
    DistanceBelowAbsoluteMinimum {
        /// Measured absolute distance in price units.
        actual_abs: f64,
        /// Configured minimum absolute distance in price units.
        min_abs: f64,
    },
    /// The stop price is not a whole multiple of the tick size.
    StopNotTickAligned {
        /// The offending stop price.
        stop_price: f64,
        /// The tick size it should align to.
        tick_size: f64,
    },
    /// No tick-aligned stop exists inside the configured bounds.
    NoTickAlignedStopWithinBounds {
        /// The entry price.
        entry_price: f64,
        /// The tick size that could not be satisfied.
        tick_size: f64,
    },
    /// The requested bps distance would put the stop at or below zero.
    StopPriceNotPositive {
        /// The entry price.
        entry_price: f64,
        /// The requested distance in basis points.
        distance_bps: f64,
    },
    /// The ATR value was not a finite, positive number.
    InvalidAtr(f64),
    /// The stop is closer than the minimum number of ATRs.
    AtrMultipleTooSmall {
        /// Measured distance in ATR units.
        actual_multiple: f64,
        /// Required minimum multiple.
        min_multiple: f64,
    },
    /// The stop is farther than the maximum number of ATRs.
    AtrMultipleTooLarge {
        /// Measured distance in ATR units.
        actual_multiple: f64,
        /// Allowed maximum multiple.
        max_multiple: f64,
    },
    /// The reward-to-risk ratio is below the required minimum.
    RiskRewardTooLow {
        /// Measured reward-to-risk ratio.
        actual_ratio: f64,
        /// Required minimum ratio.
        min_ratio: f64,
    },
    /// A risk budget amount was not a finite, positive number.
    InvalidRiskBudget(f64),
}

impl fmt::Display for StopLossError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEntryPrice(price) => {
                write!(f, "entry price must be finite and positive, got {price}")
            }
            Self::InvalidStopPrice(price) => {
                write!(f, "stop price must be finite and positive, got {price}")
            }
            Self::InvalidTargetPrice(price) => {
                write!(f, "target price must be finite and positive, got {price}")
            }
            Self::InvalidConfig(reason) => write!(f, "invalid stop-loss config: {reason}"),
            Self::StopOnWrongSide {
                side,
                entry_price,
                stop_price,
            } => write!(
                f,
                "stop {stop_price} is on the wrong side of entry {entry_price} ({side})"
            ),
            Self::TargetOnWrongSide {
                side,
                entry_price,
                target_price,
            } => write!(
                f,
                "target {target_price} is on the wrong side of entry {entry_price} ({side})"
            ),
            Self::DistanceTooSmall {
                actual_bps,
                min_bps,
            } => write!(
                f,
                "stop distance {actual_bps:.2} bps is below the minimum {min_bps:.2} bps"
            ),
            Self::DistanceTooLarge {
                actual_bps,
                max_bps,
            } => write!(
                f,
                "stop distance {actual_bps:.2} bps exceeds the maximum {max_bps:.2} bps"
            ),
            Self::DistanceBelowAbsoluteMinimum {
                actual_abs,
                min_abs,
            } => write!(
                f,
                "stop distance {actual_abs} is below the absolute minimum {min_abs}"
            ),
            Self::StopNotTickAligned {
                stop_price,
                tick_size,
            } => {
                write!(
                    f,
                    "stop {stop_price} is not aligned to tick size {tick_size}"
                )
            }
            Self::NoTickAlignedStopWithinBounds {
                entry_price,
                tick_size,
            } => write!(
                f,
                "no stop aligned to tick {tick_size} fits around entry {entry_price}"
            ),
            Self::StopPriceNotPositive {
                entry_price,
                distance_bps,
            } => write!(
                f,
                "a {distance_bps:.2} bps stop from entry {entry_price} is not a positive price"
            ),
            Self::InvalidAtr(atr) => {
                write!(f, "ATR must be finite and positive, got {atr}")
            }
            Self::AtrMultipleTooSmall {
                actual_multiple,
                min_multiple,
            } => write!(
                f,
                "stop {actual_multiple:.3} ATR is below the minimum {min_multiple:.3} ATR"
            ),
            Self::AtrMultipleTooLarge {
                actual_multiple,
                max_multiple,
            } => write!(
                f,
                "stop {actual_multiple:.3} ATR exceeds the maximum {max_multiple:.3} ATR"
            ),
            Self::RiskRewardTooLow {
                actual_ratio,
                min_ratio,
            } => write!(
                f,
                "reward-to-risk {actual_ratio:.3} is below the minimum {min_ratio:.3}"
            ),
            Self::InvalidRiskBudget(amount) => {
                write!(f, "risk budget must be finite and positive, got {amount}")
            }
        }
    }
}

impl std::error::Error for StopLossError {}

/// Returns `true` when `price` is a usable price: finite and positive.
#[must_use]
pub fn is_valid_price(price: f64) -> bool {
    price.is_finite() && price > 0.0
}

/// Returns `true` when the stop sits on the protective side of the entry:
/// strictly below it for a long, strictly above it for a short.
#[must_use]
pub fn stop_is_on_correct_side(entry_price: f64, stop_price: f64, side: PositionSide) -> bool {
    match side {
        PositionSide::Long => stop_price < entry_price,
        PositionSide::Short => stop_price > entry_price,
    }
}

/// Absolute distance between two prices, in price units.
#[must_use]
pub fn distance_abs(entry_price: f64, stop_price: f64) -> f64 {
    (entry_price - stop_price).abs()
}

/// Distance between entry and stop in basis points of the entry price.
///
/// Returns `None` when the entry price is not finite and positive, or the
/// stop price is not finite, instead of producing a meaningless number.
#[must_use]
pub fn distance_bps(entry_price: f64, stop_price: f64) -> Option<f64> {
    if !is_valid_price(entry_price) || !stop_price.is_finite() {
        return None;
    }
    Some(distance_abs(entry_price, stop_price) / entry_price * BPS_DENOMINATOR)
}

/// Returns `true` when `price` is a whole multiple of `tick_size`,
/// allowing a small relative tolerance for floating-point noise.
/// A non-positive or non-finite tick size counts as "no constraint".
#[must_use]
pub fn is_tick_aligned(price: f64, tick_size: f64) -> bool {
    if !price.is_finite() {
        return false;
    }
    if !tick_size.is_finite() || tick_size <= 0.0 {
        return true;
    }
    let ticks = price / tick_size;
    let nearest = ticks.round();
    let tolerance = TICK_ALIGNMENT_EPSILON * ticks.abs().max(1.0);
    (ticks - nearest).abs() <= tolerance
}

/// Validates prices and side, returning the absolute stop distance.
///
/// This is the shared first stage of every check in this module.
///
/// # Errors
/// Returns an error for invalid prices or a stop on the wrong side.
pub fn checked_distance_abs(
    entry_price: f64,
    stop_price: f64,
    side: PositionSide,
) -> Result<f64, StopLossError> {
    if !is_valid_price(entry_price) {
        return Err(StopLossError::InvalidEntryPrice(entry_price));
    }
    if !is_valid_price(stop_price) {
        return Err(StopLossError::InvalidStopPrice(stop_price));
    }
    if !stop_is_on_correct_side(entry_price, stop_price, side) {
        return Err(StopLossError::StopOnWrongSide {
            side,
            entry_price,
            stop_price,
        });
    }
    Ok(distance_abs(entry_price, stop_price))
}

/// Validates a stop-loss distance against `config`.
///
/// On success returns the measured distances so callers can log or size
/// the position without recomputing them.
///
/// # Errors
/// Returns the first problem found, in this order: invalid config,
/// invalid prices, stop on the wrong side, distance below the bps or
/// absolute minimum, distance above the bps maximum, and finally tick
/// misalignment.
pub fn validate_stop_loss(
    entry_price: f64,
    stop_price: f64,
    side: PositionSide,
    config: &StopLossConfig,
) -> Result<StopLossAssessment, StopLossError> {
    config.validate()?;
    let dist_abs = checked_distance_abs(entry_price, stop_price, side)?;
    let dist_fraction = dist_abs / entry_price;
    let dist_bps = dist_fraction * BPS_DENOMINATOR;

    if dist_bps < config.min_distance_bps {
        return Err(StopLossError::DistanceTooSmall {
            actual_bps: dist_bps,
            min_bps: config.min_distance_bps,
        });
    }
    if dist_abs < config.min_distance_abs {
        return Err(StopLossError::DistanceBelowAbsoluteMinimum {
            actual_abs: dist_abs,
            min_abs: config.min_distance_abs,
        });
    }
    if dist_bps > config.max_distance_bps {
        return Err(StopLossError::DistanceTooLarge {
            actual_bps: dist_bps,
            max_bps: config.max_distance_bps,
        });
    }
    let distance_ticks = if config.tick_size > 0.0 {
        if !is_tick_aligned(stop_price, config.tick_size) {
            return Err(StopLossError::StopNotTickAligned {
                stop_price,
                tick_size: config.tick_size,
            });
        }
        Some(dist_abs / config.tick_size)
    } else {
        None
    };

    Ok(StopLossAssessment {
        entry_price,
        stop_price,
        side,
        distance_abs: dist_abs,
        distance_fraction: dist_fraction,
        distance_bps: dist_bps,
        distance_ticks,
    })
}

/// Computes the stop price that sits `distance_bps` from the entry on the
/// protective side for `side`.
///
/// # Errors
/// Returns an error for an invalid entry price, a negative or non-finite
/// distance, or a long stop that would land at or below zero (a distance
/// of 10,000 bps or more).
pub fn stop_price_from_bps(
    entry_price: f64,
    side: PositionSide,
    distance_bps: f64,
) -> Result<f64, StopLossError> {
    if !is_valid_price(entry_price) {
        return Err(StopLossError::InvalidEntryPrice(entry_price));
    }
    if !distance_bps.is_finite() || distance_bps < 0.0 {
        return Err(StopLossError::InvalidConfig(
            "distance_bps must be finite and >= 0",
        ));
    }
    let offset = entry_price * distance_bps / BPS_DENOMINATOR;
    let stop_price = entry_price - side.sign() * offset;
    if !is_valid_price(stop_price) {
        return Err(StopLossError::StopPriceNotPositive {
            entry_price,
            distance_bps,
        });
    }
    Ok(stop_price)
}

/// Moves a proposed stop to the nearest price that satisfies `config`.
///
/// A stop that is too close is pushed out to the minimum distance, one
/// that is too far is pulled in to the maximum, and one on the wrong
/// side is placed at the minimum distance on the protective side. When a
/// tick size is configured the result is rounded onto the tick grid,
/// preferring the tick farther from the entry so the minimum distance
/// still holds.
///
/// # Errors
/// Returns an error for an invalid config or entry price, when the
/// absolute minimum distance exceeds the bps maximum for this entry, or
/// when no tick-aligned stop fits inside the bounds.
pub fn clamp_stop_to_bounds(
    entry_price: f64,
    proposed_stop: f64,
    side: PositionSide,
    config: &StopLossConfig,
) -> Result<f64, StopLossError> {
    config.validate()?;
    if !is_valid_price(entry_price) {
        return Err(StopLossError::InvalidEntryPrice(entry_price));
    }
    if !proposed_stop.is_finite() {
        return Err(StopLossError::InvalidStopPrice(proposed_stop));
    }
    let min_abs = config.min_distance_abs_for(entry_price);
    let max_abs = config.max_distance_abs_for(entry_price);
    if min_abs > max_abs {
        return Err(StopLossError::InvalidConfig(
            "minimum distance exceeds maximum distance for this entry price",
        ));
    }

    let proposed_abs = if stop_is_on_correct_side(entry_price, proposed_stop, side) {
        distance_abs(entry_price, proposed_stop)
    } else {
        min_abs
    };
    let clamped_abs = proposed_abs.clamp(min_abs, max_abs);
    let mut stop_price = entry_price - side.sign() * clamped_abs;

    if config.tick_size > 0.0 {
        stop_price = round_away_from_entry(stop_price, side, config.tick_size);
        let rounded_abs = distance_abs(entry_price, stop_price);
        if rounded_abs > max_abs {
            // One tick back toward the entry may still satisfy the floor.
            stop_price += side.sign() * config.tick_size;
            let stepped_abs = distance_abs(entry_price, stop_price);
            if stepped_abs < min_abs || stepped_abs > max_abs {
                return Err(StopLossError::NoTickAlignedStopWithinBounds {
                    entry_price,
                    tick_size: config.tick_size,
                });
            }
        }
    }

    if !is_valid_price(stop_price) {
        return Err(StopLossError::StopPriceNotPositive {
            entry_price,
            distance_bps: config.max_distance_bps,
        });
    }
    Ok(stop_price)
}

/// Rounds a price onto the tick grid, away from the entry: down for a
/// long stop (below entry), up for a short stop (above entry).
#[must_use]
pub fn round_away_from_entry(price: f64, side: PositionSide, tick_size: f64) -> f64 {
    if !price.is_finite() || !tick_size.is_finite() || tick_size <= 0.0 {
        return price;
    }
    let ticks = price / tick_size;
    let rounded_ticks = match side {
        PositionSide::Long => ticks.floor(),
        PositionSide::Short => ticks.ceil(),
    };
    rounded_ticks * tick_size
}

/// A stop distance measured in ATR (average true range) units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtrStopAssessment {
    /// Absolute distance between entry and stop, in price units.
    pub distance_abs: f64,
    /// The ATR value the distance was measured against.
    pub atr: f64,
    /// Distance divided by ATR (`2.0` means two ATRs from entry).
    pub atr_multiple: f64,
}

/// Validates a stop distance as a multiple of ATR, so the stop adapts to
/// current volatility instead of a fixed percentage.
///
/// # Errors
/// Returns an error for invalid prices, a stop on the wrong side, a
/// non-positive ATR, inconsistent multiples, or a distance outside the
/// `[min_multiple, max_multiple]` ATR band.
pub fn validate_stop_against_atr(
    entry_price: f64,
    stop_price: f64,
    side: PositionSide,
    atr: f64,
    min_multiple: f64,
    max_multiple: f64,
) -> Result<AtrStopAssessment, StopLossError> {
    if !atr.is_finite() || atr <= 0.0 {
        return Err(StopLossError::InvalidAtr(atr));
    }
    if !min_multiple.is_finite() || min_multiple < 0.0 {
        return Err(StopLossError::InvalidConfig(
            "min ATR multiple must be finite and >= 0",
        ));
    }
    if !max_multiple.is_finite() || max_multiple < min_multiple {
        return Err(StopLossError::InvalidConfig(
            "max ATR multiple must be finite and >= min multiple",
        ));
    }
    let dist_abs = checked_distance_abs(entry_price, stop_price, side)?;
    let atr_multiple = dist_abs / atr;
    if atr_multiple < min_multiple {
        return Err(StopLossError::AtrMultipleTooSmall {
            actual_multiple: atr_multiple,
            min_multiple,
        });
    }
    if atr_multiple > max_multiple {
        return Err(StopLossError::AtrMultipleTooLarge {
            actual_multiple: atr_multiple,
            max_multiple,
        });
    }
    Ok(AtrStopAssessment {
        distance_abs: dist_abs,
        atr,
        atr_multiple,
    })
}

/// Reward-to-risk ratio for a trade: target distance divided by stop
/// distance. A ratio of `2.0` means the target is twice as far from the
/// entry as the stop is.
///
/// # Errors
/// Returns an error for invalid prices, a stop on the wrong side, or a
/// target that is not on the profit side of the entry.
pub fn risk_reward_ratio(
    entry_price: f64,
    stop_price: f64,
    target_price: f64,
    side: PositionSide,
) -> Result<f64, StopLossError> {
    let risk_abs = checked_distance_abs(entry_price, stop_price, side)?;
    if !is_valid_price(target_price) {
        return Err(StopLossError::InvalidTargetPrice(target_price));
    }
    if !stop_is_on_correct_side(entry_price, target_price, side.opposite()) {
        return Err(StopLossError::TargetOnWrongSide {
            side,
            entry_price,
            target_price,
        });
    }
    Ok(distance_abs(entry_price, target_price) / risk_abs)
}

/// Checks that the reward-to-risk ratio meets a minimum, returning the
/// measured ratio on success.
///
/// # Errors
/// Returns [`StopLossError::RiskRewardTooLow`] when the ratio is under
/// `min_ratio`, plus every error [`risk_reward_ratio`] can return.
pub fn validate_min_risk_reward(
    entry_price: f64,
    stop_price: f64,
    target_price: f64,
    side: PositionSide,
    min_ratio: f64,
) -> Result<f64, StopLossError> {
    if !min_ratio.is_finite() || min_ratio < 0.0 {
        return Err(StopLossError::InvalidConfig(
            "min reward-to-risk ratio must be finite and >= 0",
        ));
    }
    let ratio = risk_reward_ratio(entry_price, stop_price, target_price, side)?;
    if ratio < min_ratio {
        return Err(StopLossError::RiskRewardTooLow {
            actual_ratio: ratio,
            min_ratio,
        });
    }
    Ok(ratio)
}

/// Largest quantity whose loss at the stop equals `risk_budget`:
/// `risk_budget / stop distance`. This is the sizing half of stop
/// placement — a wider stop must mean a smaller position for the same
/// amount of money at risk. Fees and slippage are not included.
///
/// # Errors
/// Returns an error for invalid prices, a stop on the wrong side, or a
/// non-positive risk budget.
pub fn quantity_for_risk_budget(
    risk_budget: f64,
    entry_price: f64,
    stop_price: f64,
    side: PositionSide,
) -> Result<f64, StopLossError> {
    if !risk_budget.is_finite() || risk_budget <= 0.0 {
        return Err(StopLossError::InvalidRiskBudget(risk_budget));
    }
    let dist_abs = checked_distance_abs(entry_price, stop_price, side)?;
    Ok(risk_budget / dist_abs)
}

/// Validates many candidate stops against the same entry and config,
/// preserving input order. An empty slice yields an empty result.
#[must_use]
pub fn validate_many(
    entry_price: f64,
    stop_prices: &[f64],
    side: PositionSide,
    config: &StopLossConfig,
) -> Vec<Result<StopLossAssessment, StopLossError>> {
    stop_prices
        .iter()
        .map(|&stop_price| validate_stop_loss(entry_price, stop_price, side, config))
        .collect()
}

/// Counts how many candidate stops pass validation. An empty slice
/// counts as zero.
#[must_use]
pub fn count_valid(
    entry_price: f64,
    stop_prices: &[f64],
    side: PositionSide,
    config: &StopLossConfig,
) -> usize {
    validate_many(entry_price, stop_prices, side, config)
        .iter()
        .filter(|result| result.is_ok())
        .count()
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

    fn config() -> StopLossConfig {
        StopLossConfig::new(50.0, 500.0).expect("valid config")
    }

    #[test]
    fn long_stop_within_bounds_is_accepted_with_measurements() {
        let assessment =
            validate_stop_loss(200.0, 196.0, PositionSide::Long, &config()).expect("valid stop");
        approx(assessment.distance_abs, 4.0);
        approx(assessment.distance_fraction, 0.02);
        approx(assessment.distance_bps, 200.0);
        assert!(assessment.distance_ticks.is_none());
        assert_eq!(assessment.side, PositionSide::Long);
    }

    #[test]
    fn short_stop_within_bounds_is_accepted() {
        let assessment =
            validate_stop_loss(200.0, 206.0, PositionSide::Short, &config()).expect("valid stop");
        approx(assessment.distance_abs, 6.0);
        approx(assessment.distance_bps, 300.0);
    }

    #[test]
    fn stop_on_wrong_side_or_at_entry_is_rejected() {
        let cfg = config();
        let long_above = validate_stop_loss(200.0, 201.0, PositionSide::Long, &cfg);
        assert!(matches!(
            long_above,
            Err(StopLossError::StopOnWrongSide { .. })
        ));
        let short_below = validate_stop_loss(200.0, 199.0, PositionSide::Short, &cfg);
        assert!(matches!(
            short_below,
            Err(StopLossError::StopOnWrongSide { .. })
        ));
        let at_entry = validate_stop_loss(200.0, 200.0, PositionSide::Long, &cfg);
        assert!(matches!(
            at_entry,
            Err(StopLossError::StopOnWrongSide { .. })
        ));
    }

    #[test]
    fn stop_too_close_and_too_far_are_rejected() {
        let cfg = config();
        // 0.2 / 200 = 10 bps, below the 50 bps floor.
        let too_close = validate_stop_loss(200.0, 199.8, PositionSide::Long, &cfg);
        assert!(matches!(
            too_close,
            Err(StopLossError::DistanceTooSmall { .. })
        ));
        // 20 / 200 = 1000 bps, above the 500 bps ceiling.
        let too_far = validate_stop_loss(200.0, 180.0, PositionSide::Long, &cfg);
        assert!(matches!(
            too_far,
            Err(StopLossError::DistanceTooLarge { .. })
        ));
        // Exactly on each bound is allowed.
        assert!(validate_stop_loss(200.0, 199.0, PositionSide::Long, &cfg).is_ok());
        assert!(validate_stop_loss(200.0, 190.0, PositionSide::Long, &cfg).is_ok());
    }

    #[test]
    fn absolute_minimum_applies_on_top_of_bps_floor() {
        let cfg = config().with_min_distance_abs(2.0).expect("valid config");
        // 1.0 away is 50 bps (passes bps) but under the 2.0 absolute floor.
        let result = validate_stop_loss(200.0, 199.0, PositionSide::Long, &cfg);
        assert!(matches!(
            result,
            Err(StopLossError::DistanceBelowAbsoluteMinimum { .. })
        ));
        assert!(validate_stop_loss(200.0, 198.0, PositionSide::Long, &cfg).is_ok());
    }

    #[test]
    fn invalid_prices_and_config_are_rejected_without_panicking() {
        let cfg = config();
        assert!(matches!(
            validate_stop_loss(f64::NAN, 190.0, PositionSide::Long, &cfg),
            Err(StopLossError::InvalidEntryPrice(_))
        ));
        assert!(matches!(
            validate_stop_loss(200.0, f64::INFINITY, PositionSide::Long, &cfg),
            Err(StopLossError::InvalidStopPrice(_))
        ));
        assert!(matches!(
            validate_stop_loss(0.0, -1.0, PositionSide::Long, &cfg),
            Err(StopLossError::InvalidEntryPrice(_))
        ));
        assert!(StopLossConfig::new(500.0, 50.0).is_err());
        assert!(StopLossConfig::new(-1.0, 50.0).is_err());
        assert!(StopLossConfig::new(f64::NAN, 50.0).is_err());
        assert!(distance_bps(0.0, 10.0).is_none());
        assert!(distance_bps(200.0, f64::NAN).is_none());
        approx(distance_bps(200.0, 190.0).expect("bps"), 500.0);
    }

    #[test]
    fn stop_price_from_bps_places_stop_on_protective_side() {
        approx(
            stop_price_from_bps(200.0, PositionSide::Long, 250.0).expect("long stop"),
            195.0,
        );
        approx(
            stop_price_from_bps(200.0, PositionSide::Short, 250.0).expect("short stop"),
            205.0,
        );
        // A 100% long stop would land on zero and must be rejected.
        assert!(matches!(
            stop_price_from_bps(200.0, PositionSide::Long, 10_000.0),
            Err(StopLossError::StopPriceNotPositive { .. })
        ));
        // The same distance is fine for a short, where price rises.
        approx(
            stop_price_from_bps(200.0, PositionSide::Short, 10_000.0).expect("short stop"),
            400.0,
        );
    }

    #[test]
    fn clamp_moves_stop_into_bounds() {
        let cfg = config();
        // Too close (10 bps) is pushed out to the 50 bps floor: 199.0.
        approx(
            clamp_stop_to_bounds(200.0, 199.8, PositionSide::Long, &cfg).expect("clamp"),
            199.0,
        );
        // Too far (1000 bps) is pulled in to the 500 bps ceiling: 190.0.
        approx(
            clamp_stop_to_bounds(200.0, 180.0, PositionSide::Long, &cfg).expect("clamp"),
            190.0,
        );
        // Wrong side lands at the minimum distance on the correct side.
        approx(
            clamp_stop_to_bounds(200.0, 210.0, PositionSide::Long, &cfg).expect("clamp"),
            199.0,
        );
        // Already-valid stops are left alone.
        approx(
            clamp_stop_to_bounds(200.0, 196.0, PositionSide::Long, &cfg).expect("clamp"),
            196.0,
        );
        // Every clamped result passes validation.
        for proposed in [150.0, 199.9, 200.0, 205.0, 196.0] {
            let clamped =
                clamp_stop_to_bounds(200.0, proposed, PositionSide::Long, &cfg).expect("clamp");
            assert!(validate_stop_loss(200.0, clamped, PositionSide::Long, &cfg).is_ok());
        }
    }

    #[test]
    fn tick_alignment_is_checked_and_clamp_respects_it() {
        let cfg = config().with_tick_size(0.25).expect("valid config");
        let aligned =
            validate_stop_loss(200.0, 196.25, PositionSide::Long, &cfg).expect("aligned stop");
        approx(aligned.distance_ticks.expect("ticks"), 15.0);
        let misaligned = validate_stop_loss(200.0, 196.10, PositionSide::Long, &cfg);
        assert!(matches!(
            misaligned,
            Err(StopLossError::StopNotTickAligned { .. })
        ));
        assert!(is_tick_aligned(0.30000000000000004, 0.01));
        assert!(!is_tick_aligned(196.10, 0.25));
        // Clamping a misaligned in-bounds stop rounds away from entry.
        let clamped = clamp_stop_to_bounds(200.0, 196.10, PositionSide::Long, &cfg).expect("clamp");
        approx(clamped, 196.0);
        assert!(validate_stop_loss(200.0, clamped, PositionSide::Long, &cfg).is_ok());
    }

    #[test]
    fn atr_band_validation() {
        let ok = validate_stop_against_atr(200.0, 194.0, PositionSide::Long, 3.0, 1.0, 3.0)
            .expect("2 ATR stop");
        approx(ok.atr_multiple, 2.0);
        let too_close = validate_stop_against_atr(200.0, 198.5, PositionSide::Long, 3.0, 1.0, 3.0);
        assert!(matches!(
            too_close,
            Err(StopLossError::AtrMultipleTooSmall { .. })
        ));
        let too_far = validate_stop_against_atr(200.0, 188.0, PositionSide::Long, 3.0, 1.0, 3.0);
        assert!(matches!(
            too_far,
            Err(StopLossError::AtrMultipleTooLarge { .. })
        ));
        assert!(matches!(
            validate_stop_against_atr(200.0, 194.0, PositionSide::Long, 0.0, 1.0, 3.0),
            Err(StopLossError::InvalidAtr(_))
        ));
    }

    #[test]
    fn risk_reward_and_quantity_sizing() {
        // Risk 4 (200 -> 196), reward 8 (200 -> 208): ratio 2.0.
        let ratio = risk_reward_ratio(200.0, 196.0, 208.0, PositionSide::Long).expect("ratio");
        approx(ratio, 2.0);
        assert!(validate_min_risk_reward(200.0, 196.0, 208.0, PositionSide::Long, 1.5).is_ok());
        assert!(matches!(
            validate_min_risk_reward(200.0, 196.0, 208.0, PositionSide::Long, 2.5),
            Err(StopLossError::RiskRewardTooLow { .. })
        ));
        // Target below entry is wrong for a long.
        assert!(matches!(
            risk_reward_ratio(200.0, 196.0, 190.0, PositionSide::Long),
            Err(StopLossError::TargetOnWrongSide { .. })
        ));
        // Risking 100 with a 4-wide stop sizes to 25 units; a stop twice
        // as wide halves the quantity for the same budget.
        approx(
            quantity_for_risk_budget(100.0, 200.0, 196.0, PositionSide::Long).expect("qty"),
            25.0,
        );
        approx(
            quantity_for_risk_budget(100.0, 200.0, 192.0, PositionSide::Long).expect("qty"),
            12.5,
        );
        assert!(matches!(
            quantity_for_risk_budget(0.0, 200.0, 196.0, PositionSide::Long),
            Err(StopLossError::InvalidRiskBudget(_))
        ));
    }

    #[test]
    fn validate_many_handles_empty_and_mixed_inputs() {
        let cfg = config();
        assert!(validate_many(200.0, &[], PositionSide::Long, &cfg).is_empty());
        assert_eq!(count_valid(200.0, &[], PositionSide::Long, &cfg), 0);
        let stops = [196.0, 199.9, 180.0, 205.0, 194.0];
        let results = validate_many(200.0, &stops, PositionSide::Long, &cfg);
        assert_eq!(results.len(), stops.len());
        assert_eq!(count_valid(200.0, &stops, PositionSide::Long, &cfg), 2);
    }

    #[test]
    fn error_messages_are_human_readable() {
        let err =
            validate_stop_loss(200.0, 199.8, PositionSide::Long, &config()).expect_err("too close");
        let message = err.to_string();
        assert!(message.contains("below the minimum"), "got: {message}");
        assert_eq!(PositionSide::Long.opposite(), PositionSide::Short);
        assert_eq!(PositionSide::Short.to_string(), "short");
    }
}
