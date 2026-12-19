//! Fee modelling for backtests: maker/taker schedules and fee accounting.
//!
//! Fees are modelled in the quote currency as a percentage of trade
//! notional, expressed in basis points (bps), where 1 bp is 0.01% and
//! 10,000 bps is 100%. A *maker* fill adds liquidity to the book (for
//! example a resting limit order) and usually pays a lower rate than a
//! *taker* fill, which removes liquidity (for example a market order).
//!
//! The module provides:
//!
//! * [`FeeSchedule`] — maker/taker rates with optional minimum and
//!   maximum fee bounds, round-trip cost and break-even calculations.
//! * [`Fill`] — a single executed trade that can price its own fee and
//!   net cash flow under a schedule.
//! * [`FeeLedger`] — running totals of fees paid, split by liquidity.
//! * [`TieredFeeSchedule`] — volume tiers that select a schedule based
//!   on traded volume over some look-back window.
//!
//! Everything is pure arithmetic over `f64` values supplied by the
//! caller: no network access, no credentials, and no assumptions about
//! any particular venue's current rates. Invalid inputs (negative,
//! NaN, or infinite values) are reported as [`FeeError`] rather than
//! panicking, and zero-size trades cost zero.

use std::fmt;

/// Denominator that converts basis points to a fraction: 10,000 bps = 100%.
pub const BPS_DENOMINATOR: f64 = 10_000.0;

/// Largest fee rate accepted, in basis points (100% of notional).
pub const MAX_FEE_BPS: f64 = 10_000.0;

/// Side of a trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Buying the base asset, spending quote currency.
    Buy,
    /// Selling the base asset, receiving quote currency.
    Sell,
}

/// Whether a fill added liquidity (maker) or removed it (taker).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Liquidity {
    /// Resting order that added liquidity to the book.
    Maker,
    /// Aggressive order that removed liquidity from the book.
    Taker,
}

/// Errors returned by fee calculations on invalid input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeeError {
    /// A fee rate was negative, non-finite, or above [`MAX_FEE_BPS`].
    InvalidRate,
    /// A notional amount was negative or non-finite.
    InvalidNotional,
    /// A price was negative or non-finite.
    InvalidPrice,
    /// A quantity was negative or non-finite.
    InvalidQuantity,
    /// Minimum/maximum fee bounds were inconsistent or non-finite.
    InvalidFeeBounds,
    /// A discount fraction was outside `0.0..=1.0` or non-finite.
    InvalidDiscount,
    /// A traded volume or tier threshold was negative or non-finite.
    InvalidVolume,
    /// A tiered schedule contained no tiers.
    EmptyTiers,
    /// Two volume tiers shared the same threshold.
    DuplicateTier,
    /// A counter overflowed or a result exceeded the finite `f64` range.
    Overflow,
}

impl fmt::Display for FeeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            FeeError::InvalidRate => "fee rate must be finite and within 0..=10000 bps",
            FeeError::InvalidNotional => "notional must be finite and non-negative",
            FeeError::InvalidPrice => "price must be finite and non-negative",
            FeeError::InvalidQuantity => "quantity must be finite and non-negative",
            FeeError::InvalidFeeBounds => "fee bounds must be finite with min <= max",
            FeeError::InvalidDiscount => "discount must be finite and within 0.0..=1.0",
            FeeError::InvalidVolume => "volume must be finite and non-negative",
            FeeError::EmptyTiers => "tiered schedule must contain at least one tier",
            FeeError::DuplicateTier => "volume tiers must have distinct thresholds",
            FeeError::Overflow => "fee calculation overflowed",
        };
        f.write_str(message)
    }
}

impl std::error::Error for FeeError {}

/// Converts basis points to a fraction (for example 25 bps -> 0.0025).
pub fn bps_to_fraction(bps: f64) -> Result<f64, FeeError> {
    validate_rate_bps(bps)?;
    Ok(bps / BPS_DENOMINATOR)
}

/// Converts a fraction to basis points (for example 0.0025 -> 25 bps).
pub fn fraction_to_bps(fraction: f64) -> Result<f64, FeeError> {
    if !fraction.is_finite() || fraction < 0.0 {
        return Err(FeeError::InvalidRate);
    }
    let bps = fraction * BPS_DENOMINATOR;
    if bps.is_finite() {
        Ok(bps)
    } else {
        Err(FeeError::Overflow)
    }
}

/// Computes the fee on `notional` at `bps` basis points, with no bounds.
pub fn fee_from_bps(notional: f64, bps: f64) -> Result<f64, FeeError> {
    validate_amount(notional, FeeError::InvalidNotional)?;
    let fraction = bps_to_fraction(bps)?;
    let fee = notional * fraction;
    if fee.is_finite() {
        Ok(fee)
    } else {
        Err(FeeError::Overflow)
    }
}

/// Validates that a fee rate in basis points is usable.
pub fn validate_rate_bps(bps: f64) -> Result<(), FeeError> {
    if bps.is_finite() && (0.0..=MAX_FEE_BPS).contains(&bps) {
        Ok(())
    } else {
        Err(FeeError::InvalidRate)
    }
}

/// Validates that an amount is finite and non-negative.
pub fn validate_amount(amount: f64, error: FeeError) -> Result<(), FeeError> {
    if amount.is_finite() && amount >= 0.0 {
        Ok(())
    } else {
        Err(error)
    }
}

/// A maker/taker fee schedule with optional per-trade fee bounds.
///
/// Rates are in basis points of notional. `min_fee` and `max_fee` are
/// in quote currency and clamp the computed fee for non-zero trades;
/// a zero-notional trade always costs zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeeSchedule {
    /// Fee rate for maker fills, in basis points.
    pub maker_bps: f64,
    /// Fee rate for taker fills, in basis points.
    pub taker_bps: f64,
    /// Minimum fee per non-zero trade, in quote currency.
    pub min_fee: f64,
    /// Maximum fee per trade, in quote currency, if capped.
    pub max_fee: Option<f64>,
}

impl FeeSchedule {
    /// A schedule that charges nothing.
    pub const ZERO: FeeSchedule = FeeSchedule {
        maker_bps: 0.0,
        taker_bps: 0.0,
        min_fee: 0.0,
        max_fee: None,
    };

    /// Creates a schedule from maker and taker rates in basis points,
    /// with no minimum fee and no maximum fee cap.
    pub fn new(maker_bps: f64, taker_bps: f64) -> Result<Self, FeeError> {
        let schedule = FeeSchedule {
            maker_bps,
            taker_bps,
            min_fee: 0.0,
            max_fee: None,
        };
        schedule.validate()?;
        Ok(schedule)
    }

    /// Returns a copy of this schedule with per-trade fee bounds applied.
    pub fn with_bounds(mut self, min_fee: f64, max_fee: Option<f64>) -> Result<Self, FeeError> {
        self.min_fee = min_fee;
        self.max_fee = max_fee;
        self.validate()?;
        Ok(self)
    }

    /// Checks that every field of this schedule is usable.
    ///
    /// Fields are public for convenience, so calculation methods call
    /// this first to stay safe even for directly-constructed schedules.
    pub fn validate(&self) -> Result<(), FeeError> {
        validate_rate_bps(self.maker_bps)?;
        validate_rate_bps(self.taker_bps)?;
        validate_amount(self.min_fee, FeeError::InvalidFeeBounds)?;
        if let Some(max_fee) = self.max_fee {
            validate_amount(max_fee, FeeError::InvalidFeeBounds)?;
            if max_fee < self.min_fee {
                return Err(FeeError::InvalidFeeBounds);
            }
        }
        Ok(())
    }

    /// Fee rate in basis points for the given liquidity type.
    pub fn rate_bps(&self, liquidity: Liquidity) -> f64 {
        match liquidity {
            Liquidity::Maker => self.maker_bps,
            Liquidity::Taker => self.taker_bps,
        }
    }

    /// Fee rate as a fraction of notional for the given liquidity type.
    pub fn rate_fraction(&self, liquidity: Liquidity) -> Result<f64, FeeError> {
        bps_to_fraction(self.rate_bps(liquidity))
    }

    /// Fee charged on a trade with the given notional value.
    ///
    /// The raw percentage fee is raised to `min_fee` and lowered to
    /// `max_fee` when those bounds are set. A zero notional costs zero
    /// even when a minimum fee is configured.
    pub fn fee_for(&self, notional: f64, liquidity: Liquidity) -> Result<f64, FeeError> {
        self.validate()?;
        validate_amount(notional, FeeError::InvalidNotional)?;
        if notional <= 0.0 {
            return Ok(0.0);
        }
        let raw = fee_from_bps(notional, self.rate_bps(liquidity))?;
        let mut fee = raw.max(self.min_fee);
        if let Some(max_fee) = self.max_fee {
            fee = fee.min(max_fee);
        }
        if fee.is_finite() {
            Ok(fee)
        } else {
            Err(FeeError::Overflow)
        }
    }

    /// Fee charged on a trade of `quantity` units at `price`.
    pub fn fee_for_trade(
        &self,
        price: f64,
        quantity: f64,
        liquidity: Liquidity,
    ) -> Result<f64, FeeError> {
        let notional = trade_notional(price, quantity)?;
        self.fee_for(notional, liquidity)
    }

    /// Signed net cash flow in quote currency for a trade.
    ///
    /// Buys are negative (notional plus fee leaves the account) and
    /// sells are positive (notional minus fee arrives).
    pub fn net_cash_flow(
        &self,
        side: Side,
        price: f64,
        quantity: f64,
        liquidity: Liquidity,
    ) -> Result<f64, FeeError> {
        let notional = trade_notional(price, quantity)?;
        let fee = self.fee_for(notional, liquidity)?;
        let flow = match side {
            Side::Buy => -(notional + fee),
            Side::Sell => notional - fee,
        };
        if flow.is_finite() {
            Ok(flow)
        } else {
            Err(FeeError::Overflow)
        }
    }

    /// Per-unit price effectively paid (buy) or received (sell) once
    /// the fee for this exact quantity is spread over the units.
    ///
    /// Unlike a rate-only adjustment, this accounts for the minimum
    /// and maximum fee bounds. A zero quantity returns `price`.
    pub fn effective_price(
        &self,
        side: Side,
        price: f64,
        quantity: f64,
        liquidity: Liquidity,
    ) -> Result<f64, FeeError> {
        validate_amount(price, FeeError::InvalidPrice)?;
        validate_amount(quantity, FeeError::InvalidQuantity)?;
        if quantity <= 0.0 {
            return Ok(price);
        }
        let fee_per_unit = self.fee_for_trade(price, quantity, liquidity)? / quantity;
        let effective = match side {
            Side::Buy => price + fee_per_unit,
            Side::Sell => price - fee_per_unit,
        };
        if effective.is_finite() {
            Ok(effective)
        } else {
            Err(FeeError::Overflow)
        }
    }

    /// Approximate round-trip fee cost in basis points of notional,
    /// assuming entry and exit notionals are similar.
    pub fn round_trip_cost_bps(&self, entry: Liquidity, exit: Liquidity) -> Result<f64, FeeError> {
        self.validate()?;
        Ok(self.rate_bps(entry) + self.rate_bps(exit))
    }

    /// Fractional price rise needed for a long round trip to break
    /// even after entry and exit fees, ignoring fee bounds.
    ///
    /// Buying at price `P` costs `P * (1 + entry_rate)` per unit;
    /// selling at `Q` yields `Q * (1 - exit_rate)`. Break-even needs
    /// `Q / P = (1 + entry_rate) / (1 - exit_rate)`.
    pub fn breakeven_fraction(&self, entry: Liquidity, exit: Liquidity) -> Result<f64, FeeError> {
        self.validate()?;
        let entry_rate = self.rate_fraction(entry)?;
        let exit_rate = self.rate_fraction(exit)?;
        if exit_rate >= 1.0 {
            return Err(FeeError::InvalidRate);
        }
        let fraction = (1.0 + entry_rate) / (1.0 - exit_rate) - 1.0;
        if fraction.is_finite() {
            Ok(fraction)
        } else {
            Err(FeeError::Overflow)
        }
    }

    /// Break-even price rise in basis points; see
    /// [`FeeSchedule::breakeven_fraction`].
    pub fn breakeven_bps(&self, entry: Liquidity, exit: Liquidity) -> Result<f64, FeeError> {
        fraction_to_bps(self.breakeven_fraction(entry, exit)?)
    }

    /// Exit price at which a long trade entered at `entry_price`
    /// breaks even after entry and exit fees, ignoring fee bounds.
    pub fn required_exit_price(
        &self,
        entry_price: f64,
        entry: Liquidity,
        exit: Liquidity,
    ) -> Result<f64, FeeError> {
        validate_amount(entry_price, FeeError::InvalidPrice)?;
        let fraction = self.breakeven_fraction(entry, exit)?;
        let price = entry_price * (1.0 + fraction);
        if price.is_finite() {
            Ok(price)
        } else {
            Err(FeeError::Overflow)
        }
    }

    /// Returns a copy with both rates reduced by `discount_fraction`
    /// (for example `0.25` for a 25% discount). Fee bounds are kept.
    pub fn discounted(&self, discount_fraction: f64) -> Result<Self, FeeError> {
        self.validate()?;
        if !discount_fraction.is_finite() || !(0.0..=1.0).contains(&discount_fraction) {
            return Err(FeeError::InvalidDiscount);
        }
        let keep = 1.0 - discount_fraction;
        let schedule = FeeSchedule {
            maker_bps: self.maker_bps * keep,
            taker_bps: self.taker_bps * keep,
            min_fee: self.min_fee,
            max_fee: self.max_fee,
        };
        schedule.validate()?;
        Ok(schedule)
    }

    /// How much cheaper (in bps) a maker fill is than a taker fill.
    /// Negative if this schedule unusually charges makers more.
    pub fn maker_saving_bps(&self) -> Result<f64, FeeError> {
        self.validate()?;
        Ok(self.taker_bps - self.maker_bps)
    }
}

impl Default for FeeSchedule {
    /// A flat 10 bps (0.10%) maker and taker schedule, as a neutral
    /// starting point for backtests. Callers should set real rates.
    fn default() -> Self {
        FeeSchedule {
            maker_bps: 10.0,
            taker_bps: 10.0,
            min_fee: 0.0,
            max_fee: None,
        }
    }
}

/// Notional value of a trade: `price * quantity`, with validation.
pub fn trade_notional(price: f64, quantity: f64) -> Result<f64, FeeError> {
    validate_amount(price, FeeError::InvalidPrice)?;
    validate_amount(quantity, FeeError::InvalidQuantity)?;
    let notional = price * quantity;
    if notional.is_finite() {
        Ok(notional)
    } else {
        Err(FeeError::Overflow)
    }
}

/// A single executed trade, priced under a [`FeeSchedule`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    /// Whether this fill bought or sold.
    pub side: Side,
    /// Whether this fill was a maker or taker fill.
    pub liquidity: Liquidity,
    /// Execution price per unit, in quote currency.
    pub price: f64,
    /// Executed quantity, in base units.
    pub quantity: f64,
}

impl Fill {
    /// Creates a fill, validating price and quantity.
    pub fn new(
        side: Side,
        liquidity: Liquidity,
        price: f64,
        quantity: f64,
    ) -> Result<Self, FeeError> {
        validate_amount(price, FeeError::InvalidPrice)?;
        validate_amount(quantity, FeeError::InvalidQuantity)?;
        Ok(Fill {
            side,
            liquidity,
            price,
            quantity,
        })
    }

    /// Notional value of this fill in quote currency.
    pub fn notional(&self) -> Result<f64, FeeError> {
        trade_notional(self.price, self.quantity)
    }

    /// Fee charged for this fill under `schedule`.
    pub fn fee(&self, schedule: &FeeSchedule) -> Result<f64, FeeError> {
        schedule.fee_for_trade(self.price, self.quantity, self.liquidity)
    }

    /// Signed net cash flow of this fill under `schedule`.
    pub fn net_cash_flow(&self, schedule: &FeeSchedule) -> Result<f64, FeeError> {
        schedule.net_cash_flow(self.side, self.price, self.quantity, self.liquidity)
    }

    /// Effective per-unit price of this fill after fees.
    pub fn effective_price(&self, schedule: &FeeSchedule) -> Result<f64, FeeError> {
        schedule.effective_price(self.side, self.price, self.quantity, self.liquidity)
    }
}

/// Running totals of fees paid across many fills, split by liquidity.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FeeLedger {
    /// Total fees paid, in quote currency.
    pub total_fees: f64,
    /// Fees paid on maker fills.
    pub maker_fees: f64,
    /// Fees paid on taker fills.
    pub taker_fees: f64,
    /// Total notional traded, in quote currency.
    pub total_notional: f64,
    /// Number of fills recorded.
    pub trade_count: u64,
    /// Number of maker fills recorded.
    pub maker_count: u64,
    /// Number of taker fills recorded.
    pub taker_count: u64,
}

impl FeeLedger {
    /// Creates an empty ledger.
    pub fn new() -> Self {
        FeeLedger::default()
    }

    /// Records a fill under `schedule` and returns the fee charged.
    ///
    /// The ledger is left unchanged if the fill or schedule is invalid
    /// or a counter would overflow.
    pub fn record(&mut self, fill: &Fill, schedule: &FeeSchedule) -> Result<f64, FeeError> {
        let notional = fill.notional()?;
        let fee = fill.fee(schedule)?;
        let trade_count = self.trade_count.checked_add(1).ok_or(FeeError::Overflow)?;
        let (maker_count, taker_count) = match fill.liquidity {
            Liquidity::Maker => (
                self.maker_count.checked_add(1).ok_or(FeeError::Overflow)?,
                self.taker_count,
            ),
            Liquidity::Taker => (
                self.maker_count,
                self.taker_count.checked_add(1).ok_or(FeeError::Overflow)?,
            ),
        };
        let total_fees = self.total_fees + fee;
        let total_notional = self.total_notional + notional;
        let maker_fees = match fill.liquidity {
            Liquidity::Maker => self.maker_fees + fee,
            Liquidity::Taker => self.maker_fees,
        };
        let taker_fees = match fill.liquidity {
            Liquidity::Maker => self.taker_fees,
            Liquidity::Taker => self.taker_fees + fee,
        };
        if !total_fees.is_finite()
            || !total_notional.is_finite()
            || !maker_fees.is_finite()
            || !taker_fees.is_finite()
        {
            return Err(FeeError::Overflow);
        }
        self.total_fees = total_fees;
        self.total_notional = total_notional;
        self.maker_fees = maker_fees;
        self.taker_fees = taker_fees;
        self.trade_count = trade_count;
        self.maker_count = maker_count;
        self.taker_count = taker_count;
        Ok(fee)
    }

    /// Average fee actually paid, in basis points of notional traded.
    /// Returns zero when nothing has been traded yet.
    pub fn average_fee_bps(&self) -> f64 {
        if self.total_notional <= 0.0 || !self.total_notional.is_finite() {
            return 0.0;
        }
        self.total_fees / self.total_notional * BPS_DENOMINATOR
    }

    /// Share of total fees that came from maker fills, in `0.0..=1.0`.
    pub fn maker_fee_share(&self) -> f64 {
        if self.total_fees <= 0.0 || !self.total_fees.is_finite() {
            return 0.0;
        }
        self.maker_fees / self.total_fees
    }

    /// Share of recorded fills that were maker fills, in `0.0..=1.0`.
    pub fn maker_trade_share(&self) -> f64 {
        if self.trade_count == 0 {
            return 0.0;
        }
        self.maker_count as f64 / self.trade_count as f64
    }

    /// Fee drag relative to a starting equity: total fees as a
    /// fraction of `starting_equity`. Returns zero for a
    /// non-positive or non-finite equity.
    pub fn fee_drag_fraction(&self, starting_equity: f64) -> f64 {
        if starting_equity <= 0.0 || !starting_equity.is_finite() {
            return 0.0;
        }
        self.total_fees / starting_equity
    }

    /// Resets every total back to zero.
    pub fn reset(&mut self) {
        *self = FeeLedger::default();
    }
}

/// One volume tier: rates that apply once traded volume reaches
/// `min_volume` (in quote currency, over the caller's window).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeeTier {
    /// Minimum traded volume needed to qualify for this tier.
    pub min_volume: f64,
    /// Maker rate at this tier, in basis points.
    pub maker_bps: f64,
    /// Taker rate at this tier, in basis points.
    pub taker_bps: f64,
}

impl FeeTier {
    /// Creates a tier, validating the threshold and both rates.
    pub fn new(min_volume: f64, maker_bps: f64, taker_bps: f64) -> Result<Self, FeeError> {
        let tier = FeeTier {
            min_volume,
            maker_bps,
            taker_bps,
        };
        tier.validate()?;
        Ok(tier)
    }

    /// Checks that this tier's threshold and rates are usable.
    pub fn validate(&self) -> Result<(), FeeError> {
        validate_amount(self.min_volume, FeeError::InvalidVolume)?;
        validate_rate_bps(self.maker_bps)?;
        validate_rate_bps(self.taker_bps)
    }

    /// The fee schedule granted by this tier.
    pub fn schedule(&self) -> Result<FeeSchedule, FeeError> {
        self.validate()?;
        FeeSchedule::new(self.maker_bps, self.taker_bps)
    }
}

/// A set of volume tiers; higher volume usually unlocks lower rates.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TieredFeeSchedule {
    /// Tiers in any order; selection scans all of them.
    pub tiers: Vec<FeeTier>,
}

impl TieredFeeSchedule {
    /// Creates a tiered schedule from tiers in any order.
    ///
    /// Fails on an empty list, an invalid tier, or two tiers sharing
    /// the same volume threshold.
    pub fn new(tiers: Vec<FeeTier>) -> Result<Self, FeeError> {
        let schedule = TieredFeeSchedule { tiers };
        schedule.validate()?;
        Ok(schedule)
    }

    /// Checks that there is at least one tier, every tier is valid,
    /// and no two tiers share a threshold.
    pub fn validate(&self) -> Result<(), FeeError> {
        if self.tiers.is_empty() {
            return Err(FeeError::EmptyTiers);
        }
        for tier in &self.tiers {
            tier.validate()?;
        }
        for (index, tier) in self.tiers.iter().enumerate() {
            for other in &self.tiers[index + 1..] {
                if (tier.min_volume - other.min_volume).abs() <= f64::EPSILON {
                    return Err(FeeError::DuplicateTier);
                }
            }
        }
        Ok(())
    }

    /// Number of tiers in this schedule.
    pub fn tier_count(&self) -> usize {
        self.tiers.len()
    }

    /// Schedule for a trader who has traded `volume` in the window.
    ///
    /// Picks the tier with the highest threshold that `volume` meets;
    /// volume below every threshold falls back to the lowest tier.
    pub fn schedule_for_volume(&self, volume: f64) -> Result<FeeSchedule, FeeError> {
        self.validate()?;
        validate_amount(volume, FeeError::InvalidVolume)?;
        let mut best: Option<&FeeTier> = None;
        let mut lowest: Option<&FeeTier> = None;
        for tier in &self.tiers {
            let is_lowest = match lowest {
                None => true,
                Some(current) => tier.min_volume < current.min_volume,
            };
            if is_lowest {
                lowest = Some(tier);
            }
            let is_best = match best {
                None => true,
                Some(current) => tier.min_volume > current.min_volume,
            };
            if tier.min_volume <= volume && is_best {
                best = Some(tier);
            }
        }
        match best.or(lowest) {
            Some(tier) => tier.schedule(),
            None => Err(FeeError::EmptyTiers),
        }
    }

    /// Fee for one trade given the trader's volume in the window.
    pub fn fee_for(
        &self,
        volume: f64,
        notional: f64,
        liquidity: Liquidity,
    ) -> Result<f64, FeeError> {
        self.schedule_for_volume(volume)?
            .fee_for(notional, liquidity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maker_fill_is_cheaper_than_taker_fill() {
        let schedule = FeeSchedule::new(2.0, 10.0).expect("valid schedule");
        let maker = schedule
            .fee_for(10_000.0, Liquidity::Maker)
            .expect("maker fee");
        let taker = schedule
            .fee_for(10_000.0, Liquidity::Taker)
            .expect("taker fee");
        assert!((maker - 2.0).abs() < 1e-9);
        assert!((taker - 10.0).abs() < 1e-9);
        let saving = schedule.maker_saving_bps().expect("saving");
        assert!((saving - 8.0).abs() < 1e-9);
    }

    #[test]
    fn fee_bounds_clamp_small_and_large_trades() {
        let schedule = FeeSchedule::new(10.0, 10.0)
            .expect("valid schedule")
            .with_bounds(0.50, Some(5.0))
            .expect("valid bounds");
        // Raw fee 0.01 is raised to the 0.50 minimum.
        let small = schedule.fee_for(10.0, Liquidity::Taker).expect("small fee");
        assert!((small - 0.50).abs() < 1e-9);
        // Raw fee 100.0 is lowered to the 5.0 maximum.
        let large = schedule
            .fee_for(100_000.0, Liquidity::Taker)
            .expect("large fee");
        assert!((large - 5.0).abs() < 1e-9);
        // Zero-size trades stay free despite the minimum.
        let zero = schedule.fee_for(0.0, Liquidity::Taker).expect("zero fee");
        assert!(zero.abs() < 1e-9);
    }

    #[test]
    fn breakeven_covers_round_trip_fees() {
        let schedule = FeeSchedule::new(10.0, 10.0).expect("valid schedule");
        let exit_price = schedule
            .required_exit_price(100.0, Liquidity::Taker, Liquidity::Taker)
            .expect("exit price");
        // Buy 1 unit at 100, sell at the break-even price: net ~0.
        let buy = schedule
            .net_cash_flow(Side::Buy, 100.0, 1.0, Liquidity::Taker)
            .expect("buy flow");
        let sell = schedule
            .net_cash_flow(Side::Sell, exit_price, 1.0, Liquidity::Taker)
            .expect("sell flow");
        assert!((buy + sell).abs() < 1e-9);
        let bps = schedule
            .breakeven_bps(Liquidity::Taker, Liquidity::Taker)
            .expect("breakeven bps");
        assert!(bps > 20.0);
        assert!(bps < 20.1);
        let round_trip = schedule
            .round_trip_cost_bps(Liquidity::Maker, Liquidity::Taker)
            .expect("round trip");
        assert!((round_trip - 20.0).abs() < 1e-9);
    }

    #[test]
    fn ledger_aggregates_fees_by_liquidity() {
        let schedule = FeeSchedule::new(5.0, 10.0).expect("valid schedule");
        let mut ledger = FeeLedger::new();
        let maker_fill = Fill::new(Side::Buy, Liquidity::Maker, 100.0, 10.0).expect("maker fill");
        let taker_fill = Fill::new(Side::Sell, Liquidity::Taker, 100.0, 10.0).expect("taker fill");
        let maker_fee = ledger.record(&maker_fill, &schedule).expect("record maker");
        let taker_fee = ledger.record(&taker_fill, &schedule).expect("record taker");
        assert!((maker_fee - 0.5).abs() < 1e-9);
        assert!((taker_fee - 1.0).abs() < 1e-9);
        assert_eq!(ledger.trade_count, 2);
        assert!((ledger.total_fees - 1.5).abs() < 1e-9);
        assert!((ledger.average_fee_bps() - 7.5).abs() < 1e-9);
        assert!((ledger.maker_trade_share() - 0.5).abs() < 1e-9);
        assert!((ledger.fee_drag_fraction(150.0) - 0.01).abs() < 1e-9);
        ledger.reset();
        assert_eq!(ledger.trade_count, 0);
        assert!(ledger.average_fee_bps().abs() < 1e-9);
    }

    #[test]
    fn volume_tiers_select_lower_rates() {
        let tiered = TieredFeeSchedule::new(vec![
            FeeTier::new(1_000_000.0, 0.0, 5.0).expect("top tier"),
            FeeTier::new(0.0, 10.0, 10.0).expect("base tier"),
            FeeTier::new(100_000.0, 5.0, 8.0).expect("mid tier"),
        ])
        .expect("tiered schedule");
        assert_eq!(tiered.tier_count(), 3);
        let base = tiered.schedule_for_volume(500.0).expect("base schedule");
        assert!((base.taker_bps - 10.0).abs() < 1e-9);
        let mid = tiered.schedule_for_volume(250_000.0).expect("mid schedule");
        assert!((mid.maker_bps - 5.0).abs() < 1e-9);
        let top_fee = tiered
            .fee_for(2_000_000.0, 10_000.0, Liquidity::Maker)
            .expect("top fee");
        assert!(top_fee.abs() < 1e-9);
    }

    #[test]
    fn discount_and_effective_price() {
        let schedule = FeeSchedule::new(10.0, 20.0)
            .expect("valid schedule")
            .discounted(0.25)
            .expect("discounted schedule");
        assert!((schedule.maker_bps - 7.5).abs() < 1e-9);
        assert!((schedule.taker_bps - 15.0).abs() < 1e-9);
        let fill = Fill::new(Side::Buy, Liquidity::Taker, 200.0, 2.0).expect("fill");
        let effective = fill.effective_price(&schedule).expect("effective price");
        // Fee is 400 * 0.0015 = 0.60, spread over 2 units.
        assert!((effective - 200.30).abs() < 1e-9);
    }

    #[test]
    fn invalid_inputs_are_errors_not_panics() {
        assert_eq!(FeeSchedule::new(-1.0, 10.0), Err(FeeError::InvalidRate));
        assert_eq!(FeeSchedule::new(f64::NAN, 10.0), Err(FeeError::InvalidRate));
        let schedule = FeeSchedule::default();
        assert_eq!(
            schedule.fee_for(-100.0, Liquidity::Maker),
            Err(FeeError::InvalidNotional)
        );
        assert_eq!(
            Fill::new(Side::Buy, Liquidity::Maker, 100.0, -1.0),
            Err(FeeError::InvalidQuantity)
        );
        assert_eq!(
            TieredFeeSchedule::new(Vec::new()),
            Err(FeeError::EmptyTiers)
        );
        assert_eq!(schedule.discounted(1.5), Err(FeeError::InvalidDiscount));
        assert_eq!(
            schedule.with_bounds(10.0, Some(1.0)),
            Err(FeeError::InvalidFeeBounds)
        );
    }
}
