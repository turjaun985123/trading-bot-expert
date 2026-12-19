//! Risk:reward ratio checks for planned trades.
//!
//! This module is market-agnostic and standalone. Given an entry price, a
//! stop-loss price, and a take-profit price, it computes how much is risked
//! per unit versus how much stands to be gained per unit, and checks that
//! ratio against a configurable minimum.
//!
//! A ratio of `2.0` means the planned reward is twice the planned risk
//! (commonly written as 1:2 risk:reward). The ratio alone says nothing
//! about whether a trade will win; [`RiskReward::breakeven_win_rate`] and
//! [`RiskReward::expectancy_r`] relate it to a win probability without
//! making any claim about what that probability actually is.

use std::error::Error;
use std::fmt;

/// Default minimum acceptable reward-to-risk ratio.
pub const DEFAULT_MIN_RATIO: f64 = 1.5;

/// Direction of a planned trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Profit when price rises: stop below entry, target above entry.
    Long,
    /// Profit when price falls: stop above entry, target below entry.
    Short,
}

/// Errors returned by risk:reward computations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RiskRewardError {
    /// A price or parameter was NaN or infinite.
    NonFinite {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A price was zero or negative.
    NonPositivePrice {
        /// Name of the offending field.
        field: &'static str,
    },
    /// The stop-loss is on the wrong side of (or equal to) the entry.
    StopOnWrongSide,
    /// The take-profit is on the wrong side of (or equal to) the entry.
    TargetOnWrongSide,
    /// Risk per unit was zero or negative where a positive value is needed.
    NonPositiveRisk,
    /// Reward per unit was negative.
    NegativeReward,
    /// The minimum ratio was not a finite, non-negative number.
    InvalidMinRatio,
    /// A win probability was outside the inclusive range `0.0..=1.0`.
    InvalidWinProbability,
}

impl fmt::Display for RiskRewardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite { field } => write!(f, "{field} must be finite"),
            Self::NonPositivePrice { field } => write!(f, "{field} must be greater than zero"),
            Self::StopOnWrongSide => write!(f, "stop-loss must be on the loss side of the entry"),
            Self::TargetOnWrongSide => {
                write!(f, "take-profit must be on the profit side of the entry")
            }
            Self::NonPositiveRisk => write!(f, "risk per unit must be greater than zero"),
            Self::NegativeReward => write!(f, "reward per unit must not be negative"),
            Self::InvalidMinRatio => write!(f, "minimum ratio must be finite and non-negative"),
            Self::InvalidWinProbability => {
                write!(f, "win probability must be between 0.0 and 1.0 inclusive")
            }
        }
    }
}

impl Error for RiskRewardError {}

/// Entry, stop-loss, and take-profit prices for a planned trade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TradeLevels {
    /// Trade direction.
    pub direction: Direction,
    /// Planned entry price.
    pub entry_price: f64,
    /// Planned stop-loss price.
    pub stop_loss_price: f64,
    /// Planned take-profit price.
    pub take_profit_price: f64,
}

impl TradeLevels {
    /// Creates trade levels without validating them.
    ///
    /// Call [`TradeLevels::validate`] or [`RiskReward::compute`] to check
    /// that the prices are finite, positive, and on the correct sides.
    pub fn new(
        direction: Direction,
        entry_price: f64,
        stop_loss_price: f64,
        take_profit_price: f64,
    ) -> Self {
        Self {
            direction,
            entry_price,
            stop_loss_price,
            take_profit_price,
        }
    }

    /// Creates trade levels and validates them.
    pub fn try_new(
        direction: Direction,
        entry_price: f64,
        stop_loss_price: f64,
        take_profit_price: f64,
    ) -> Result<Self, RiskRewardError> {
        let levels = Self::new(direction, entry_price, stop_loss_price, take_profit_price);
        levels.validate()?;
        Ok(levels)
    }

    /// Checks that all prices are finite, positive, and correctly placed.
    pub fn validate(&self) -> Result<(), RiskRewardError> {
        check_price("entry_price", self.entry_price)?;
        check_price("stop_loss_price", self.stop_loss_price)?;
        check_price("take_profit_price", self.take_profit_price)?;
        match self.direction {
            Direction::Long => {
                if self.stop_loss_price >= self.entry_price {
                    return Err(RiskRewardError::StopOnWrongSide);
                }
                if self.take_profit_price <= self.entry_price {
                    return Err(RiskRewardError::TargetOnWrongSide);
                }
            }
            Direction::Short => {
                if self.stop_loss_price <= self.entry_price {
                    return Err(RiskRewardError::StopOnWrongSide);
                }
                if self.take_profit_price >= self.entry_price {
                    return Err(RiskRewardError::TargetOnWrongSide);
                }
            }
        }
        Ok(())
    }

    /// Distance from entry to stop-loss, per unit. Always non-negative.
    pub fn risk_per_unit(&self) -> f64 {
        (self.entry_price - self.stop_loss_price).abs()
    }

    /// Distance from entry to take-profit, per unit. Always non-negative.
    pub fn reward_per_unit(&self) -> f64 {
        (self.take_profit_price - self.entry_price).abs()
    }
}

/// A computed risk:reward profile for a planned trade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskReward {
    /// Reward divided by risk. `2.0` means reward is twice the risk.
    pub ratio: f64,
    /// Amount lost per unit if the stop-loss is hit.
    pub risk_per_unit: f64,
    /// Amount gained per unit if the take-profit is hit.
    pub reward_per_unit: f64,
    /// Win rate at which expectancy is zero: `1 / (1 + ratio)`.
    pub breakeven_win_rate: f64,
}

impl RiskReward {
    /// Computes the risk:reward profile from validated trade levels.
    pub fn compute(levels: &TradeLevels) -> Result<Self, RiskRewardError> {
        levels.validate()?;
        Self::from_risk_and_reward(levels.risk_per_unit(), levels.reward_per_unit())
    }

    /// Computes the profile directly from risk and reward amounts.
    ///
    /// `risk_per_unit` must be finite and positive; `reward_per_unit` must
    /// be finite and non-negative.
    pub fn from_risk_and_reward(
        risk_per_unit: f64,
        reward_per_unit: f64,
    ) -> Result<Self, RiskRewardError> {
        if !risk_per_unit.is_finite() {
            return Err(RiskRewardError::NonFinite {
                field: "risk_per_unit",
            });
        }
        if !reward_per_unit.is_finite() {
            return Err(RiskRewardError::NonFinite {
                field: "reward_per_unit",
            });
        }
        if risk_per_unit <= 0.0 {
            return Err(RiskRewardError::NonPositiveRisk);
        }
        if reward_per_unit < 0.0 {
            return Err(RiskRewardError::NegativeReward);
        }
        let ratio = reward_per_unit / risk_per_unit;
        if !ratio.is_finite() {
            return Err(RiskRewardError::NonFinite { field: "ratio" });
        }
        Ok(Self {
            ratio,
            risk_per_unit,
            reward_per_unit,
            breakeven_win_rate: breakeven_win_rate(ratio),
        })
    }

    /// Returns `true` when the ratio is at least `min_ratio`.
    ///
    /// A non-finite or negative `min_ratio` never passes.
    pub fn meets_minimum(&self, min_ratio: f64) -> bool {
        min_ratio.is_finite() && min_ratio >= 0.0 && self.ratio >= min_ratio
    }

    /// How far the ratio falls below `min_ratio`, or `0.0` if it passes.
    pub fn shortfall(&self, min_ratio: f64) -> f64 {
        if self.meets_minimum(min_ratio) {
            0.0
        } else if min_ratio.is_finite() {
            (min_ratio - self.ratio).max(0.0)
        } else {
            f64::INFINITY
        }
    }

    /// Expected outcome per trade in units of risk (R multiples).
    ///
    /// Computes `p * ratio - (1 - p)` for a caller-supplied win
    /// probability `p`. This is arithmetic on an assumption, not a
    /// prediction that any strategy achieves that win rate.
    pub fn expectancy_r(&self, win_probability: f64) -> Result<f64, RiskRewardError> {
        check_win_probability(win_probability)?;
        Ok(win_probability * self.ratio - (1.0 - win_probability))
    }

    /// Expected outcome per unit traded, in price terms.
    pub fn expected_value_per_unit(&self, win_probability: f64) -> Result<f64, RiskRewardError> {
        check_win_probability(win_probability)?;
        Ok(win_probability * self.reward_per_unit - (1.0 - win_probability) * self.risk_per_unit)
    }
}

/// Verdict of a minimum-ratio check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RiskRewardVerdict {
    /// The ratio meets or exceeds the configured minimum.
    Pass,
    /// The ratio is below the configured minimum.
    Fail,
}

/// Result of checking a trade against a minimum ratio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskRewardAssessment {
    /// The computed risk:reward profile.
    pub risk_reward: RiskReward,
    /// The minimum ratio the trade was checked against.
    pub min_ratio: f64,
    /// Whether the ratio meets the minimum.
    pub passes: bool,
    /// Amount by which the ratio misses the minimum (`0.0` when passing).
    pub shortfall: f64,
}

impl RiskRewardAssessment {
    /// Returns the pass/fail verdict for this assessment.
    pub fn verdict(&self) -> RiskRewardVerdict {
        if self.passes {
            RiskRewardVerdict::Pass
        } else {
            RiskRewardVerdict::Fail
        }
    }
}

/// Configuration for minimum risk:reward checks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskRewardConfig {
    /// Minimum acceptable reward-to-risk ratio.
    pub min_ratio: f64,
}

impl Default for RiskRewardConfig {
    fn default() -> Self {
        Self {
            min_ratio: DEFAULT_MIN_RATIO,
        }
    }
}

impl RiskRewardConfig {
    /// Creates a config with the given minimum ratio, validating it.
    pub fn new(min_ratio: f64) -> Result<Self, RiskRewardError> {
        let config = Self { min_ratio };
        config.validate()?;
        Ok(config)
    }

    /// Checks that the minimum ratio is finite and non-negative.
    pub fn validate(&self) -> Result<(), RiskRewardError> {
        if self.min_ratio.is_finite() && self.min_ratio >= 0.0 {
            Ok(())
        } else {
            Err(RiskRewardError::InvalidMinRatio)
        }
    }

    /// Assesses planned trade levels against the configured minimum.
    pub fn assess(&self, levels: &TradeLevels) -> Result<RiskRewardAssessment, RiskRewardError> {
        self.validate()?;
        let risk_reward = RiskReward::compute(levels)?;
        Ok(RiskRewardAssessment {
            risk_reward,
            min_ratio: self.min_ratio,
            passes: risk_reward.meets_minimum(self.min_ratio),
            shortfall: risk_reward.shortfall(self.min_ratio),
        })
    }
}

/// Computes the reward-to-risk ratio for the given prices and direction.
pub fn risk_reward_ratio(
    direction: Direction,
    entry_price: f64,
    stop_loss_price: f64,
    take_profit_price: f64,
) -> Result<f64, RiskRewardError> {
    let levels = TradeLevels::new(direction, entry_price, stop_loss_price, take_profit_price);
    Ok(RiskReward::compute(&levels)?.ratio)
}

/// Returns `true` when the planned trade meets `min_ratio`.
///
/// Invalid levels or an invalid minimum return an error rather than a
/// silent pass or fail.
pub fn check_minimum_ratio(levels: &TradeLevels, min_ratio: f64) -> Result<bool, RiskRewardError> {
    Ok(RiskRewardConfig::new(min_ratio)?.assess(levels)?.passes)
}

/// Win rate at which a given ratio breaks even: `1 / (1 + ratio)`.
///
/// Returns `f64::NAN` for a negative or non-finite ratio.
pub fn breakeven_win_rate(ratio: f64) -> f64 {
    if ratio.is_finite() && ratio >= 0.0 {
        1.0 / (1.0 + ratio)
    } else {
        f64::NAN
    }
}

/// Returns indices of trades whose ratio meets `min_ratio`.
///
/// Trades with invalid levels are skipped. An empty input yields an empty
/// result; an invalid `min_ratio` also yields an empty result.
pub fn passing_indices(levels: &[TradeLevels], min_ratio: f64) -> Vec<usize> {
    let Ok(config) = RiskRewardConfig::new(min_ratio) else {
        return Vec::new();
    };
    let mut indices = Vec::new();
    for (index, trade) in levels.iter().enumerate() {
        if let Ok(assessment) = config.assess(trade) {
            if assessment.passes {
                indices.push(index);
            }
        }
    }
    indices
}

/// Counts trades whose ratio meets `min_ratio`, skipping invalid trades.
pub fn count_passing(levels: &[TradeLevels], min_ratio: f64) -> usize {
    passing_indices(levels, min_ratio).len()
}

fn check_price(field: &'static str, price: f64) -> Result<(), RiskRewardError> {
    if !price.is_finite() {
        Err(RiskRewardError::NonFinite { field })
    } else if price <= 0.0 {
        Err(RiskRewardError::NonPositivePrice { field })
    } else {
        Ok(())
    }
}

fn check_win_probability(win_probability: f64) -> Result<(), RiskRewardError> {
    if win_probability.is_finite() && (0.0..=1.0).contains(&win_probability) {
        Ok(())
    } else {
        Err(RiskRewardError::InvalidWinProbability)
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
    fn long_trade_ratio_is_reward_over_risk() {
        let levels =
            TradeLevels::try_new(Direction::Long, 100.0, 95.0, 110.0).expect("valid long levels");
        let profile = RiskReward::compute(&levels).expect("computable profile");
        approx(profile.risk_per_unit, 5.0);
        approx(profile.reward_per_unit, 10.0);
        approx(profile.ratio, 2.0);
        approx(profile.breakeven_win_rate, 1.0 / 3.0);
        assert!(profile.meets_minimum(1.5));
        assert!(profile.meets_minimum(2.0));
        assert!(!profile.meets_minimum(2.5));
        approx(profile.shortfall(2.5), 0.5);
        approx(profile.shortfall(1.5), 0.0);
    }

    #[test]
    fn short_trade_ratio_and_assessment() {
        let levels = TradeLevels::new(Direction::Short, 100.0, 104.0, 92.0);
        let config = RiskRewardConfig::new(2.0).expect("valid config");
        let assessment = config.assess(&levels).expect("assessable trade");
        approx(assessment.risk_reward.ratio, 2.0);
        assert!(assessment.passes);
        assert_eq!(assessment.verdict(), RiskRewardVerdict::Pass);

        let strict = RiskRewardConfig::new(3.0).expect("valid config");
        let failed = strict.assess(&levels).expect("assessable trade");
        assert!(!failed.passes);
        assert_eq!(failed.verdict(), RiskRewardVerdict::Fail);
        approx(failed.shortfall, 1.0);
    }

    #[test]
    fn wrong_side_levels_are_rejected() {
        let bad_stop = TradeLevels::new(Direction::Long, 100.0, 105.0, 110.0);
        assert_eq!(
            RiskReward::compute(&bad_stop),
            Err(RiskRewardError::StopOnWrongSide)
        );
        let bad_target = TradeLevels::new(Direction::Short, 100.0, 105.0, 110.0);
        assert_eq!(
            RiskReward::compute(&bad_target),
            Err(RiskRewardError::TargetOnWrongSide)
        );
        let flat_stop = TradeLevels::new(Direction::Long, 100.0, 100.0, 110.0);
        assert_eq!(
            RiskReward::compute(&flat_stop),
            Err(RiskRewardError::StopOnWrongSide)
        );
    }

    #[test]
    fn invalid_inputs_are_rejected_without_panicking() {
        assert!(matches!(
            risk_reward_ratio(Direction::Long, f64::NAN, 95.0, 110.0),
            Err(RiskRewardError::NonFinite {
                field: "entry_price"
            })
        ));
        assert!(matches!(
            risk_reward_ratio(Direction::Long, 100.0, -1.0, 110.0),
            Err(RiskRewardError::NonPositivePrice {
                field: "stop_loss_price"
            })
        ));
        assert_eq!(
            RiskReward::from_risk_and_reward(0.0, 10.0),
            Err(RiskRewardError::NonPositiveRisk)
        );
        assert_eq!(
            RiskRewardConfig::new(-1.0),
            Err(RiskRewardError::InvalidMinRatio)
        );
        assert!(breakeven_win_rate(-1.0).is_nan());
    }

    #[test]
    fn expectancy_uses_supplied_win_probability() {
        let profile = RiskReward::from_risk_and_reward(5.0, 10.0).expect("valid risk and reward");
        // At the breakeven win rate, expectancy is zero.
        let breakeven = profile
            .expectancy_r(profile.breakeven_win_rate)
            .expect("valid probability");
        approx(breakeven, 0.0);
        approx(profile.expectancy_r(0.5).expect("valid probability"), 0.5);
        approx(
            profile
                .expected_value_per_unit(0.5)
                .expect("valid probability"),
            2.5,
        );
        assert_eq!(
            profile.expectancy_r(1.5),
            Err(RiskRewardError::InvalidWinProbability)
        );
    }

    #[test]
    fn batch_helpers_skip_invalid_and_handle_empty() {
        let trades = [
            TradeLevels::new(Direction::Long, 100.0, 95.0, 110.0),
            TradeLevels::new(Direction::Long, 100.0, 99.0, 101.0),
            TradeLevels::new(Direction::Long, 100.0, 105.0, 110.0),
        ];
        assert_eq!(passing_indices(&trades, 1.5), vec![0]);
        assert_eq!(count_passing(&trades, 1.5), 1);
        assert!(passing_indices(&[], 1.5).is_empty());
        assert_eq!(count_passing(&trades, f64::NAN), 0);
        assert!(check_minimum_ratio(&trades[0], DEFAULT_MIN_RATIO).expect("valid check"));
    }

    #[test]
    fn default_config_uses_default_minimum() {
        let config = RiskRewardConfig::default();
        approx(config.min_ratio, DEFAULT_MIN_RATIO);
        assert!(config.validate().is_ok());
    }
}
