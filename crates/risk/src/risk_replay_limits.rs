//! Replay risk-limits configuration and validation.
//!
//! Pure, standalone logic for validating the risk limits used when
//! replaying a strategy (for example BTCUSDT on a 15m timeframe with a
//! moving-average crossover) over historical or synthetic candles.
//! Nothing here places orders, talks to a network, or reads files; it
//! only checks that a limits configuration is internally consistent
//! and within hard safety ceilings, and answers simple budget
//! questions derived from those limits.
//!
//! Three limit families are covered:
//!
//! * **Position size** — [`ReplayRiskLimits::max_position_pct`], the
//!   largest fraction of equity a single position may occupy.
//! * **Daily loss** — [`ReplayRiskLimits::daily_loss_pct`], the loss
//!   from the day's starting equity at which replay must stop.
//! * **Costs** — caps on assumed trading fees and slippage, in basis
//!   points (1 bp = 0.01%), plus the fee/slippage actually assumed by
//!   the replay. Assumed costs must not exceed their caps, and one
//!   round trip must not by itself consume the whole daily-loss
//!   budget.
//!
//! Percentages are expressed in percent units (`10.0` means 10%),
//! while fees and slippage are expressed in basis points (`10.0`
//! means 0.10%).

use std::fmt;

/// Hard ceiling for `max_position_pct`: a position may never exceed
/// 100% of equity in replay (no implicit leverage).
pub const HARD_MAX_POSITION_PCT: f64 = 100.0;

/// Hard ceiling for `daily_loss_pct`: a daily stop looser than 50%
/// of equity is treated as a configuration error, not a strategy.
pub const HARD_MAX_DAILY_LOSS_PCT: f64 = 50.0;

/// Hard ceiling for the fee cap, in basis points (1000 bp = 10%).
pub const HARD_MAX_FEE_BPS: f64 = 1_000.0;

/// Hard ceiling for the slippage cap, in basis points (1000 bp = 10%).
pub const HARD_MAX_SLIPPAGE_BPS: f64 = 1_000.0;

/// Hard ceiling for round trips allowed in a single replay day.
pub const HARD_MAX_ROUND_TRIPS_PER_DAY: u32 = 10_000;

/// Position percentage above which a warning (not an error) is raised.
pub const WARN_POSITION_PCT: f64 = 50.0;

/// Daily-loss percentage above which a warning (not an error) is raised.
pub const WARN_DAILY_LOSS_PCT: f64 = 5.0;

/// One-way assumed cost (fee + slippage, bp) above which a warning
/// (not an error) is raised.
pub const WARN_ONE_WAY_COST_BPS: f64 = 100.0;

/// Round trips per day above which a warning (not an error) is raised.
pub const WARN_ROUND_TRIPS_PER_DAY: u32 = 100;

/// Small tolerance used when comparing derived amounts with limits,
/// so exact-boundary values are not rejected by rounding noise.
pub const LIMIT_EPSILON: f64 = 1e-9;

/// Risk limits for a strategy replay.
///
/// Construct with [`ReplayRiskLimits::new`], [`ReplayRiskLimits::default`],
/// [`ReplayRiskLimits::conservative`], or struct literal syntax, then
/// call [`ReplayRiskLimits::validate`] before running a replay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReplayRiskLimits {
    /// Maximum position size as a percentage of equity, in `(0, 100]`.
    pub max_position_pct: f64,
    /// Maximum daily loss as a percentage of the day's starting
    /// equity, in `(0, 50]`.
    pub daily_loss_pct: f64,
    /// Cap on the assumed fee, in basis points, in `[0, 1000]`.
    pub max_fee_bps: f64,
    /// Cap on the assumed slippage, in basis points, in `[0, 1000]`.
    pub max_slippage_bps: f64,
    /// Fee assumed by the replay, in basis points; must be
    /// non-negative and no greater than `max_fee_bps`.
    pub assumed_fee_bps: f64,
    /// Slippage assumed by the replay, in basis points; must be
    /// non-negative and no greater than `max_slippage_bps`.
    pub assumed_slippage_bps: f64,
    /// Maximum completed round trips per replay day, in `[1, 10000]`.
    pub max_round_trips_per_day: u32,
}

impl Default for ReplayRiskLimits {
    /// Moderate defaults: 10% position, 2% daily loss, 50 bp fee and
    /// slippage caps, 10 bp fee and 5 bp slippage assumed, at most
    /// 10 round trips per day.
    fn default() -> Self {
        Self {
            max_position_pct: 10.0,
            daily_loss_pct: 2.0,
            max_fee_bps: 50.0,
            max_slippage_bps: 50.0,
            assumed_fee_bps: 10.0,
            assumed_slippage_bps: 5.0,
            max_round_trips_per_day: 10,
        }
    }
}

impl ReplayRiskLimits {
    /// Creates a limits configuration from raw values.
    ///
    /// This does not validate; call [`ReplayRiskLimits::validate`] or
    /// [`ReplayRiskLimits::validate_all`] to check the result.
    pub fn new(
        max_position_pct: f64,
        daily_loss_pct: f64,
        max_fee_bps: f64,
        max_slippage_bps: f64,
        assumed_fee_bps: f64,
        assumed_slippage_bps: f64,
        max_round_trips_per_day: u32,
    ) -> Self {
        Self {
            max_position_pct,
            daily_loss_pct,
            max_fee_bps,
            max_slippage_bps,
            assumed_fee_bps,
            assumed_slippage_bps,
            max_round_trips_per_day,
        }
    }

    /// A conservative preset: 5% position, 1% daily loss, tight cost
    /// caps, at most 4 round trips per day.
    pub fn conservative() -> Self {
        Self::new(5.0, 1.0, 25.0, 25.0, 10.0, 5.0, 4)
    }

    /// An aggressive-but-still-valid preset: 50% position, 5% daily
    /// loss, wider cost caps, at most 20 round trips per day.
    pub fn aggressive() -> Self {
        Self::new(50.0, 5.0, 100.0, 100.0, 10.0, 20.0, 20)
    }

    /// Validates the configuration, returning the first problem found.
    pub fn validate(&self) -> Result<(), ReplayLimitError> {
        match self.validate_all().into_iter().next() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Returns `true` when [`ReplayRiskLimits::validate`] succeeds.
    pub fn is_valid(&self) -> bool {
        self.validate().is_ok()
    }

    /// Validates the configuration, collecting every problem found
    /// in a deterministic field order. An empty vector means valid.
    pub fn validate_all(&self) -> Vec<ReplayLimitError> {
        let mut errors = Vec::new();

        check_pct(
            &mut errors,
            "max_position_pct",
            self.max_position_pct,
            HARD_MAX_POSITION_PCT,
            ReplayLimitError::PositionPctOutOfRange {
                value: self.max_position_pct,
            },
        );
        check_pct(
            &mut errors,
            "daily_loss_pct",
            self.daily_loss_pct,
            HARD_MAX_DAILY_LOSS_PCT,
            ReplayLimitError::DailyLossPctOutOfRange {
                value: self.daily_loss_pct,
            },
        );
        check_cap(
            &mut errors,
            "max_fee_bps",
            self.max_fee_bps,
            HARD_MAX_FEE_BPS,
            ReplayLimitError::FeeCapOutOfRange {
                value: self.max_fee_bps,
            },
        );
        check_cap(
            &mut errors,
            "max_slippage_bps",
            self.max_slippage_bps,
            HARD_MAX_SLIPPAGE_BPS,
            ReplayLimitError::SlippageCapOutOfRange {
                value: self.max_slippage_bps,
            },
        );

        if !self.assumed_fee_bps.is_finite() {
            errors.push(ReplayLimitError::NonFinite {
                field: "assumed_fee_bps",
            });
        } else if self.assumed_fee_bps < 0.0 {
            errors.push(ReplayLimitError::NegativeAssumedFee {
                value: self.assumed_fee_bps,
            });
        } else if self.max_fee_bps.is_finite()
            && self.assumed_fee_bps > self.max_fee_bps + LIMIT_EPSILON
        {
            errors.push(ReplayLimitError::AssumedFeeExceedsCap {
                assumed_bps: self.assumed_fee_bps,
                cap_bps: self.max_fee_bps,
            });
        }

        if !self.assumed_slippage_bps.is_finite() {
            errors.push(ReplayLimitError::NonFinite {
                field: "assumed_slippage_bps",
            });
        } else if self.assumed_slippage_bps < 0.0 {
            errors.push(ReplayLimitError::NegativeAssumedSlippage {
                value: self.assumed_slippage_bps,
            });
        } else if self.max_slippage_bps.is_finite()
            && self.assumed_slippage_bps > self.max_slippage_bps + LIMIT_EPSILON
        {
            errors.push(ReplayLimitError::AssumedSlippageExceedsCap {
                assumed_bps: self.assumed_slippage_bps,
                cap_bps: self.max_slippage_bps,
            });
        }

        if self.max_round_trips_per_day == 0
            || self.max_round_trips_per_day > HARD_MAX_ROUND_TRIPS_PER_DAY
        {
            errors.push(ReplayLimitError::MaxRoundTripsOutOfRange {
                value: self.max_round_trips_per_day,
            });
        }

        // One round trip's costs alone must not consume the entire
        // daily-loss budget; otherwise the first trade guarantees a
        // breach before price movement is even considered. Only
        // checked when the inputs are otherwise meaningful.
        let costs_meaningful = self.assumed_fee_bps.is_finite()
            && self.assumed_slippage_bps.is_finite()
            && self.assumed_fee_bps >= 0.0
            && self.assumed_slippage_bps >= 0.0
            && self.daily_loss_pct.is_finite()
            && self.daily_loss_pct > 0.0;
        if costs_meaningful {
            let cost_pct = self.round_trip_cost_pct();
            if cost_pct >= self.daily_loss_pct - LIMIT_EPSILON {
                errors.push(ReplayLimitError::RoundTripCostExceedsDailyLoss {
                    cost_pct,
                    daily_loss_pct: self.daily_loss_pct,
                });
            }
        }

        errors
    }

    /// Non-fatal concerns about an otherwise usable configuration:
    /// aggressive limits, or zero cost assumptions that would make a
    /// replay unrealistically optimistic. Warnings are only produced
    /// for finite values; invalid values are reported by validation.
    pub fn warnings(&self) -> Vec<ReplayLimitWarning> {
        let mut warnings = Vec::new();
        if self.max_position_pct.is_finite() && self.max_position_pct > WARN_POSITION_PCT {
            warnings.push(ReplayLimitWarning::HighPositionPct {
                value: self.max_position_pct,
            });
        }
        if self.daily_loss_pct.is_finite() && self.daily_loss_pct > WARN_DAILY_LOSS_PCT {
            warnings.push(ReplayLimitWarning::HighDailyLossPct {
                value: self.daily_loss_pct,
            });
        }
        if self.assumed_fee_bps.is_finite()
            && self.assumed_slippage_bps.is_finite()
            && self.one_way_cost_bps() > WARN_ONE_WAY_COST_BPS
        {
            warnings.push(ReplayLimitWarning::HighOneWayCostBps {
                value: self.one_way_cost_bps(),
            });
        }
        if self.assumed_fee_bps.is_finite() && self.assumed_fee_bps == 0.0 {
            warnings.push(ReplayLimitWarning::ZeroFeeAssumption);
        }
        if self.assumed_slippage_bps.is_finite() && self.assumed_slippage_bps == 0.0 {
            warnings.push(ReplayLimitWarning::ZeroSlippageAssumption);
        }
        if self.max_round_trips_per_day > WARN_ROUND_TRIPS_PER_DAY {
            warnings.push(ReplayLimitWarning::ManyRoundTripsPerDay {
                value: self.max_round_trips_per_day,
            });
        }
        warnings
    }

    /// Returns a copy with every field clamped into its hard range.
    /// Non-finite fields fall back to the corresponding default.
    /// The result is not guaranteed valid (for example, assumed
    /// costs are also clamped to their caps, but the round-trip
    /// cost versus daily-loss relationship is left to validation).
    pub fn clamped_to_hard_limits(&self) -> Self {
        let defaults = Self::default();
        let max_fee_bps = clamp_finite(
            self.max_fee_bps,
            0.0,
            HARD_MAX_FEE_BPS,
            defaults.max_fee_bps,
        );
        let max_slippage_bps = clamp_finite(
            self.max_slippage_bps,
            0.0,
            HARD_MAX_SLIPPAGE_BPS,
            defaults.max_slippage_bps,
        );
        Self {
            max_position_pct: clamp_finite(
                self.max_position_pct,
                f64::MIN_POSITIVE,
                HARD_MAX_POSITION_PCT,
                defaults.max_position_pct,
            ),
            daily_loss_pct: clamp_finite(
                self.daily_loss_pct,
                f64::MIN_POSITIVE,
                HARD_MAX_DAILY_LOSS_PCT,
                defaults.daily_loss_pct,
            ),
            max_fee_bps,
            max_slippage_bps,
            assumed_fee_bps: clamp_finite(
                self.assumed_fee_bps,
                0.0,
                max_fee_bps,
                defaults.assumed_fee_bps.min(max_fee_bps),
            ),
            assumed_slippage_bps: clamp_finite(
                self.assumed_slippage_bps,
                0.0,
                max_slippage_bps,
                defaults.assumed_slippage_bps.min(max_slippage_bps),
            ),
            max_round_trips_per_day: self
                .max_round_trips_per_day
                .clamp(1, HARD_MAX_ROUND_TRIPS_PER_DAY),
        }
    }

    /// Assumed one-way cost (entry or exit) in basis points:
    /// fee plus slippage. Non-finite inputs yield `0.0`.
    pub fn one_way_cost_bps(&self) -> f64 {
        sanitized(self.assumed_fee_bps) + sanitized(self.assumed_slippage_bps)
    }

    /// Assumed round-trip cost in basis points (entry plus exit).
    pub fn round_trip_cost_bps(&self) -> f64 {
        2.0 * self.one_way_cost_bps()
    }

    /// Assumed round-trip cost as a percentage of notional
    /// (100 bp = 1%).
    pub fn round_trip_cost_pct(&self) -> f64 {
        self.round_trip_cost_bps() / 100.0
    }

    /// Estimated one-way cost amount for a notional value.
    /// Invalid or negative notionals yield `0.0`.
    pub fn estimated_one_way_cost(&self, notional: f64) -> f64 {
        sanitized(notional) * self.one_way_cost_bps() / 10_000.0
    }

    /// Estimated round-trip cost amount for a notional value.
    /// Invalid or negative notionals yield `0.0`.
    pub fn estimated_round_trip_cost(&self, notional: f64) -> f64 {
        sanitized(notional) * self.round_trip_cost_bps() / 10_000.0
    }

    /// Largest permitted position notional for the given equity.
    /// Invalid or non-positive equity yields `0.0`.
    pub fn max_position_notional(&self, equity: f64) -> f64 {
        sanitized(equity) * sanitized(self.max_position_pct) / 100.0
    }

    /// Daily-loss budget amount for the given starting equity.
    /// Invalid or non-positive equity yields `0.0`.
    pub fn daily_loss_budget(&self, starting_equity: f64) -> f64 {
        sanitized(starting_equity) * sanitized(self.daily_loss_pct) / 100.0
    }

    /// Position size as a percentage of equity, or `None` when the
    /// inputs cannot produce a meaningful percentage.
    pub fn position_utilisation_pct(&self, equity: f64, notional: f64) -> Option<f64> {
        if !equity.is_finite() || equity <= 0.0 || !notional.is_finite() || notional < 0.0 {
            return None;
        }
        Some(notional / equity * 100.0)
    }

    /// Returns `true` when `notional` fits within the position limit
    /// for `equity` (boundary values count as within).
    pub fn is_position_within_limit(&self, equity: f64, notional: f64) -> bool {
        match self.position_utilisation_pct(equity, notional) {
            Some(pct) => {
                self.max_position_pct.is_finite() && pct <= self.max_position_pct + LIMIT_EPSILON
            }
            None => false,
        }
    }

    /// Clamps a requested notional to the position limit for
    /// `equity`. Invalid or negative requests yield `0.0`.
    pub fn clamp_notional(&self, equity: f64, requested_notional: f64) -> f64 {
        sanitized(requested_notional).min(self.max_position_notional(equity))
    }

    /// Loss so far today as a percentage of starting equity.
    /// Gains produce a negative percentage. Returns `None` for
    /// invalid inputs.
    pub fn daily_loss_used_pct(&self, starting_equity: f64, current_equity: f64) -> Option<f64> {
        if !starting_equity.is_finite()
            || starting_equity <= 0.0
            || !current_equity.is_finite()
            || current_equity < 0.0
        {
            return None;
        }
        Some((starting_equity - current_equity) / starting_equity * 100.0)
    }

    /// Returns `true` when the daily-loss limit has been reached or
    /// exceeded. Invalid inputs never count as a breach.
    pub fn is_daily_loss_breached(&self, starting_equity: f64, current_equity: f64) -> bool {
        match self.daily_loss_used_pct(starting_equity, current_equity) {
            Some(used_pct) => {
                self.daily_loss_pct.is_finite() && used_pct >= self.daily_loss_pct - LIMIT_EPSILON
            }
            None => false,
        }
    }

    /// Remaining daily-loss budget amount before the limit is hit.
    /// Never negative; invalid inputs yield `0.0`.
    pub fn daily_loss_remaining(&self, starting_equity: f64, current_equity: f64) -> f64 {
        if !starting_equity.is_finite()
            || starting_equity <= 0.0
            || !current_equity.is_finite()
            || current_equity < 0.0
        {
            return 0.0;
        }
        let budget = self.daily_loss_budget(starting_equity);
        let loss_so_far = (starting_equity - current_equity).max(0.0);
        (budget - loss_so_far).max(0.0)
    }

    /// Returns `true` when a fee (bp) is finite, non-negative, and
    /// within the fee cap.
    pub fn fee_within_cap(&self, fee_bps: f64) -> bool {
        fee_bps.is_finite()
            && fee_bps >= 0.0
            && self.max_fee_bps.is_finite()
            && fee_bps <= self.max_fee_bps + LIMIT_EPSILON
    }

    /// Returns `true` when a slippage value (bp) is finite,
    /// non-negative, and within the slippage cap.
    pub fn slippage_within_cap(&self, slippage_bps: f64) -> bool {
        slippage_bps.is_finite()
            && slippage_bps >= 0.0
            && self.max_slippage_bps.is_finite()
            && slippage_bps <= self.max_slippage_bps + LIMIT_EPSILON
    }

    /// Round trips still allowed today after `used` completed ones.
    pub fn remaining_round_trips(&self, used: u32) -> u32 {
        self.max_round_trips_per_day.saturating_sub(used)
    }

    /// Returns `true` when another round trip may start today.
    pub fn round_trip_allowed(&self, used: u32) -> bool {
        self.remaining_round_trips(used) > 0
    }

    /// One-line human-readable summary of the limits, for logs and
    /// replay reports.
    pub fn summary(&self) -> String {
        format!(
            "position<={:.2}% daily_loss<={:.2}% fee={:.1}bp (cap {:.1}bp) \
             slippage={:.1}bp (cap {:.1}bp) round_trip_cost={:.1}bp \
             max_round_trips/day={}",
            self.max_position_pct,
            self.daily_loss_pct,
            self.assumed_fee_bps,
            self.max_fee_bps,
            self.assumed_slippage_bps,
            self.max_slippage_bps,
            self.round_trip_cost_bps(),
            self.max_round_trips_per_day,
        )
    }
}

/// A single validation problem with a [`ReplayRiskLimits`] value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReplayLimitError {
    /// A field was NaN or infinite.
    NonFinite {
        /// Name of the offending field.
        field: &'static str,
    },
    /// `max_position_pct` was outside `(0, 100]`.
    PositionPctOutOfRange {
        /// The offending value.
        value: f64,
    },
    /// `daily_loss_pct` was outside `(0, 50]`.
    DailyLossPctOutOfRange {
        /// The offending value.
        value: f64,
    },
    /// `max_fee_bps` was outside `[0, 1000]`.
    FeeCapOutOfRange {
        /// The offending value.
        value: f64,
    },
    /// `max_slippage_bps` was outside `[0, 1000]`.
    SlippageCapOutOfRange {
        /// The offending value.
        value: f64,
    },
    /// `assumed_fee_bps` was negative.
    NegativeAssumedFee {
        /// The offending value.
        value: f64,
    },
    /// `assumed_slippage_bps` was negative.
    NegativeAssumedSlippage {
        /// The offending value.
        value: f64,
    },
    /// The assumed fee exceeded the fee cap.
    AssumedFeeExceedsCap {
        /// Assumed fee in basis points.
        assumed_bps: f64,
        /// Fee cap in basis points.
        cap_bps: f64,
    },
    /// The assumed slippage exceeded the slippage cap.
    AssumedSlippageExceedsCap {
        /// Assumed slippage in basis points.
        assumed_bps: f64,
        /// Slippage cap in basis points.
        cap_bps: f64,
    },
    /// One round trip's assumed costs alone meet or exceed the
    /// daily-loss budget.
    RoundTripCostExceedsDailyLoss {
        /// Round-trip cost as a percentage of notional.
        cost_pct: f64,
        /// Configured daily-loss percentage.
        daily_loss_pct: f64,
    },
    /// `max_round_trips_per_day` was outside `[1, 10000]`.
    MaxRoundTripsOutOfRange {
        /// The offending value.
        value: u32,
    },
}

impl fmt::Display for ReplayLimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite { field } => write!(f, "{field} must be a finite number"),
            Self::PositionPctOutOfRange { value } => write!(
                f,
                "max_position_pct {value} is outside (0, {HARD_MAX_POSITION_PCT}]"
            ),
            Self::DailyLossPctOutOfRange { value } => write!(
                f,
                "daily_loss_pct {value} is outside (0, {HARD_MAX_DAILY_LOSS_PCT}]"
            ),
            Self::FeeCapOutOfRange { value } => {
                write!(f, "max_fee_bps {value} is outside [0, {HARD_MAX_FEE_BPS}]")
            }
            Self::SlippageCapOutOfRange { value } => write!(
                f,
                "max_slippage_bps {value} is outside [0, {HARD_MAX_SLIPPAGE_BPS}]"
            ),
            Self::NegativeAssumedFee { value } => {
                write!(f, "assumed_fee_bps {value} must not be negative")
            }
            Self::NegativeAssumedSlippage { value } => {
                write!(f, "assumed_slippage_bps {value} must not be negative")
            }
            Self::AssumedFeeExceedsCap {
                assumed_bps,
                cap_bps,
            } => write!(
                f,
                "assumed_fee_bps {assumed_bps} exceeds fee cap {cap_bps} bp"
            ),
            Self::AssumedSlippageExceedsCap {
                assumed_bps,
                cap_bps,
            } => write!(
                f,
                "assumed_slippage_bps {assumed_bps} exceeds slippage cap {cap_bps} bp"
            ),
            Self::RoundTripCostExceedsDailyLoss {
                cost_pct,
                daily_loss_pct,
            } => write!(
                f,
                "round-trip cost {cost_pct:.4}% meets or exceeds \
                 daily_loss_pct {daily_loss_pct}%"
            ),
            Self::MaxRoundTripsOutOfRange { value } => write!(
                f,
                "max_round_trips_per_day {value} is outside \
                 [1, {HARD_MAX_ROUND_TRIPS_PER_DAY}]"
            ),
        }
    }
}

impl std::error::Error for ReplayLimitError {}

/// A non-fatal concern about a [`ReplayRiskLimits`] configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReplayLimitWarning {
    /// Position limit is above the warning threshold.
    HighPositionPct {
        /// The configured value.
        value: f64,
    },
    /// Daily-loss limit is above the warning threshold.
    HighDailyLossPct {
        /// The configured value.
        value: f64,
    },
    /// Assumed one-way cost is above the warning threshold.
    HighOneWayCostBps {
        /// Assumed fee plus slippage, in basis points.
        value: f64,
    },
    /// Assumed fee is zero, which flatters replay results.
    ZeroFeeAssumption,
    /// Assumed slippage is zero, which flatters replay results.
    ZeroSlippageAssumption,
    /// Round-trip allowance is above the warning threshold.
    ManyRoundTripsPerDay {
        /// The configured value.
        value: u32,
    },
}

impl fmt::Display for ReplayLimitWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HighPositionPct { value } => {
                write!(f, "max_position_pct {value} is above {WARN_POSITION_PCT}%")
            }
            Self::HighDailyLossPct { value } => {
                write!(f, "daily_loss_pct {value} is above {WARN_DAILY_LOSS_PCT}%")
            }
            Self::HighOneWayCostBps { value } => write!(
                f,
                "assumed one-way cost {value} bp is above {WARN_ONE_WAY_COST_BPS} bp"
            ),
            Self::ZeroFeeAssumption => write!(f, "assumed_fee_bps is zero"),
            Self::ZeroSlippageAssumption => write!(f, "assumed_slippage_bps is zero"),
            Self::ManyRoundTripsPerDay { value } => write!(
                f,
                "max_round_trips_per_day {value} is above {WARN_ROUND_TRIPS_PER_DAY}"
            ),
        }
    }
}

/// Pushes a non-finite or out-of-range error for a percentage field
/// that must lie in `(0, hard_max]`.
fn check_pct(
    errors: &mut Vec<ReplayLimitError>,
    field: &'static str,
    value: f64,
    hard_max: f64,
    range_error: ReplayLimitError,
) {
    if !value.is_finite() {
        errors.push(ReplayLimitError::NonFinite { field });
    } else if value <= 0.0 || value > hard_max {
        errors.push(range_error);
    }
}

/// Pushes a non-finite or out-of-range error for a cap field that
/// must lie in `[0, hard_max]`.
fn check_cap(
    errors: &mut Vec<ReplayLimitError>,
    field: &'static str,
    value: f64,
    hard_max: f64,
    range_error: ReplayLimitError,
) {
    if !value.is_finite() {
        errors.push(ReplayLimitError::NonFinite { field });
    } else if value < 0.0 || value > hard_max {
        errors.push(range_error);
    }
}

/// Returns `value` when finite and positive, otherwise `0.0`.
fn sanitized(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Clamps a finite value into `[min, max]`; non-finite values fall
/// back to `fallback` (itself clamped into the range).
fn clamp_finite(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback.clamp(min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    #[test]
    fn presets_and_default_are_valid() {
        assert!(ReplayRiskLimits::default().is_valid());
        assert!(ReplayRiskLimits::conservative().is_valid());
        assert!(ReplayRiskLimits::aggressive().is_valid());
        assert!(ReplayRiskLimits::default().validate_all().is_empty());
        assert!(ReplayRiskLimits::default().warnings().is_empty());
    }

    #[test]
    fn position_and_daily_loss_ranges_are_enforced() {
        let mut limits = ReplayRiskLimits {
            max_position_pct: 0.0,
            ..ReplayRiskLimits::default()
        };
        assert_eq!(
            limits.validate(),
            Err(ReplayLimitError::PositionPctOutOfRange { value: 0.0 })
        );
        limits.max_position_pct = 100.0;
        assert!(limits.is_valid());
        limits.max_position_pct = 100.01;
        assert!(!limits.is_valid());

        let mut limits = ReplayRiskLimits {
            daily_loss_pct: -1.0,
            ..ReplayRiskLimits::default()
        };
        assert_eq!(
            limits.validate(),
            Err(ReplayLimitError::DailyLossPctOutOfRange { value: -1.0 })
        );
        limits.daily_loss_pct = HARD_MAX_DAILY_LOSS_PCT + 0.01;
        assert!(!limits.is_valid());
    }

    #[test]
    fn fee_and_slippage_caps_are_enforced() {
        let limits = ReplayRiskLimits {
            assumed_fee_bps: 60.0,
            ..ReplayRiskLimits::default()
        };
        assert_eq!(
            limits.validate(),
            Err(ReplayLimitError::AssumedFeeExceedsCap {
                assumed_bps: 60.0,
                cap_bps: 50.0,
            })
        );

        let limits = ReplayRiskLimits {
            assumed_slippage_bps: 75.0,
            ..ReplayRiskLimits::default()
        };
        assert_eq!(
            limits.validate(),
            Err(ReplayLimitError::AssumedSlippageExceedsCap {
                assumed_bps: 75.0,
                cap_bps: 50.0,
            })
        );

        let limits = ReplayRiskLimits {
            max_fee_bps: HARD_MAX_FEE_BPS + 1.0,
            assumed_fee_bps: 10.0,
            ..ReplayRiskLimits::default()
        };
        assert!(!limits.is_valid());

        let limits = ReplayRiskLimits::default();
        assert!(limits.fee_within_cap(50.0));
        assert!(!limits.fee_within_cap(50.01));
        assert!(!limits.fee_within_cap(-1.0));
        assert!(!limits.fee_within_cap(f64::NAN));
        assert!(limits.slippage_within_cap(0.0));
        assert!(!limits.slippage_within_cap(f64::INFINITY));
    }

    #[test]
    fn non_finite_and_negative_values_are_rejected_without_panicking() {
        let limits = ReplayRiskLimits::new(f64::NAN, f64::INFINITY, -1.0, 50.0, -5.0, 5.0, 0);
        let errors = limits.validate_all();
        assert!(errors.len() >= 5);
        assert!(errors.contains(&ReplayLimitError::NonFinite {
            field: "max_position_pct",
        }));
        assert!(errors.contains(&ReplayLimitError::NegativeAssumedFee { value: -5.0 }));
        assert!(errors.contains(&ReplayLimitError::MaxRoundTripsOutOfRange { value: 0 }));
        // Derived helpers stay total on garbage input.
        assert!(approx(limits.max_position_notional(f64::NAN), 0.0));
        assert!(approx(limits.daily_loss_budget(-100.0), 0.0));
        assert!(!limits.is_daily_loss_breached(0.0, 0.0));
        assert_eq!(limits.position_utilisation_pct(0.0, 10.0), None);
    }

    #[test]
    fn round_trip_cost_must_not_consume_daily_budget() {
        // 40 + 40 bp one way = 160 bp round trip = 1.6% >= 1% budget.
        let limits = ReplayRiskLimits::new(10.0, 1.0, 100.0, 100.0, 40.0, 40.0, 5);
        assert!(approx(limits.round_trip_cost_bps(), 160.0));
        assert!(approx(limits.round_trip_cost_pct(), 1.6));
        assert_eq!(
            limits.validate(),
            Err(ReplayLimitError::RoundTripCostExceedsDailyLoss {
                cost_pct: 1.6,
                daily_loss_pct: 1.0,
            })
        );
        // Widening the daily budget makes the same costs acceptable.
        let limits = ReplayRiskLimits::new(10.0, 2.0, 100.0, 100.0, 40.0, 40.0, 5);
        assert!(limits.is_valid());
    }

    #[test]
    fn budgets_and_position_checks_are_consistent() {
        let limits = ReplayRiskLimits::default();
        assert!(approx(limits.max_position_notional(10_000.0), 1_000.0));
        assert!(approx(limits.daily_loss_budget(10_000.0), 200.0));
        assert!(approx(limits.estimated_round_trip_cost(1_000.0), 3.0));
        assert!(approx(limits.estimated_one_way_cost(1_000.0), 1.5));
        assert!(limits.is_position_within_limit(10_000.0, 1_000.0));
        assert!(!limits.is_position_within_limit(10_000.0, 1_000.01));
        assert!(approx(limits.clamp_notional(10_000.0, 5_000.0), 1_000.0));
        assert!(approx(limits.clamp_notional(10_000.0, -5.0), 0.0));
        match limits.position_utilisation_pct(10_000.0, 500.0) {
            Some(pct) => assert!(approx(pct, 5.0)),
            None => panic!("expected a utilisation percentage"),
        }
    }

    #[test]
    fn daily_loss_tracking_hits_the_boundary() {
        let limits = ReplayRiskLimits::default();
        assert!(!limits.is_daily_loss_breached(10_000.0, 9_900.0));
        assert!(limits.is_daily_loss_breached(10_000.0, 9_800.0));
        assert!(limits.is_daily_loss_breached(10_000.0, 9_000.0));
        assert!(approx(
            limits.daily_loss_remaining(10_000.0, 9_900.0),
            100.0
        ));
        assert!(approx(limits.daily_loss_remaining(10_000.0, 9_000.0), 0.0));
        assert!(approx(
            limits.daily_loss_remaining(10_000.0, 11_000.0),
            200.0
        ));
        match limits.daily_loss_used_pct(10_000.0, 11_000.0) {
            Some(pct) => assert!(approx(pct, -10.0)),
            None => panic!("expected a daily-loss percentage"),
        }
    }

    #[test]
    fn warnings_and_clamping_behave() {
        let limits = ReplayRiskLimits::new(80.0, 10.0, 200.0, 200.0, 0.0, 0.0, 500);
        let warnings = limits.warnings();
        assert!(warnings.contains(&ReplayLimitWarning::HighPositionPct { value: 80.0 }));
        assert!(warnings.contains(&ReplayLimitWarning::HighDailyLossPct { value: 10.0 }));
        assert!(warnings.contains(&ReplayLimitWarning::ZeroFeeAssumption));
        assert!(warnings.contains(&ReplayLimitWarning::ZeroSlippageAssumption));
        assert!(warnings.contains(&ReplayLimitWarning::ManyRoundTripsPerDay { value: 500 }));

        let wild = ReplayRiskLimits::new(500.0, f64::NAN, 5_000.0, -10.0, 9_000.0, 30.0, 0);
        let clamped = wild.clamped_to_hard_limits();
        assert!(approx(clamped.max_position_pct, HARD_MAX_POSITION_PCT));
        assert!(approx(clamped.daily_loss_pct, 2.0));
        assert!(approx(clamped.max_fee_bps, HARD_MAX_FEE_BPS));
        assert!(approx(clamped.max_slippage_bps, 0.0));
        assert!(approx(clamped.assumed_fee_bps, HARD_MAX_FEE_BPS));
        assert!(approx(clamped.assumed_slippage_bps, 0.0));
        assert_eq!(clamped.max_round_trips_per_day, 1);
    }

    #[test]
    fn round_trip_allowance_and_summary() {
        let limits = ReplayRiskLimits::default();
        assert_eq!(limits.remaining_round_trips(0), 10);
        assert_eq!(limits.remaining_round_trips(10), 0);
        assert_eq!(limits.remaining_round_trips(999), 0);
        assert!(limits.round_trip_allowed(9));
        assert!(!limits.round_trip_allowed(10));
        let summary = limits.summary();
        assert!(summary.contains("position<=10.00%"));
        assert!(summary.contains("round_trip_cost=30.0bp"));
        let message = ReplayLimitError::NonFinite {
            field: "daily_loss_pct",
        }
        .to_string();
        assert!(message.contains("daily_loss_pct"));
    }
}
