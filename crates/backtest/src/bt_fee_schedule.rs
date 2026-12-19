//! Fee schedules for backtesting: basis-point fees on trade notional.
//!
//! A basis point (bp) is one hundredth of a percent, so `10.0` bps is a
//! `0.1%` fee and `10_000.0` bps is `100%` of notional. [`FeeSchedule`]
//! carries separate buy and sell rates plus optional minimum and maximum
//! fee clamps. [`FeeLedger`] accumulates fees trade by trade, while
//! [`summarize_fees`] totals a slice of trades in one pass.
//! [`TieredFeeSchedule`] picks buy/sell rates from notional tiers.
//!
//! This module is pure logic: no network, file, or environment access, and
//! no claim about any venue's actual fees. Callers supply the rates that
//! model their assumptions. Invalid inputs (negative, NaN, or infinite
//! notionals and rates) are sanitised to zero rather than panicking, so a
//! malformed candle or order can never crash a backtest run.

/// Number of basis points in a whole (100%).
pub const BPS_PER_WHOLE: f64 = 10_000.0;

/// Sanitise a value that must be finite and non-negative.
///
/// Negative, NaN, and infinite inputs become `0.0`.
pub fn sanitize_non_negative(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Convert basis points to a fractional rate (`10.0` bps -> `0.001`).
pub fn bps_to_rate(bps: f64) -> f64 {
    sanitize_non_negative(bps) / BPS_PER_WHOLE
}

/// Convert a fractional rate to basis points (`0.001` -> `10.0` bps).
pub fn rate_to_bps(rate: f64) -> f64 {
    sanitize_non_negative(rate) * BPS_PER_WHOLE
}

/// Raw fee for a notional at a basis-point rate, without any clamps.
pub fn fee_from_bps(notional: f64, bps: f64) -> f64 {
    let fee = sanitize_non_negative(notional) * bps_to_rate(bps);
    sanitize_non_negative(fee)
}

/// Add two fee amounts, saturating to a finite non-negative result.
pub fn add_fees(left: f64, right: f64) -> f64 {
    let total = sanitize_non_negative(left) + sanitize_non_negative(right);
    if total.is_finite() {
        total
    } else {
        f64::MAX
    }
}

/// Which side of a trade a fee applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeeSide {
    /// A purchase; the fee adds to the cash spent.
    Buy,
    /// A sale; the fee is deducted from the cash received.
    Sell,
}

impl FeeSide {
    /// The opposite side.
    pub fn opposite(self) -> Self {
        match self {
            Self::Buy => Self::Sell,
            Self::Sell => Self::Buy,
        }
    }

    /// Short lowercase label: `"buy"` or `"sell"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        }
    }

    /// Whether this is the buy side.
    pub fn is_buy(self) -> bool {
        matches!(self, Self::Buy)
    }

    /// Whether this is the sell side.
    pub fn is_sell(self) -> bool {
        matches!(self, Self::Sell)
    }
}

/// Buy/sell basis-point rates with optional minimum and maximum fees.
///
/// A zero notional always costs zero, even when `min_fee` is set, so empty
/// or rejected trades never accrue phantom fees. When both clamps apply,
/// the minimum is applied first and the maximum second, so the maximum
/// wins if the two are configured inconsistently.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeeSchedule {
    /// Fee rate for buys, in basis points of notional.
    pub buy_bps: f64,
    /// Fee rate for sells, in basis points of notional.
    pub sell_bps: f64,
    /// Minimum fee per non-zero trade, in quote currency. `0.0` disables it.
    pub min_fee: f64,
    /// Maximum fee per trade, in quote currency. `None` disables it.
    pub max_fee: Option<f64>,
}

impl Default for FeeSchedule {
    fn default() -> Self {
        Self::zero()
    }
}

impl FeeSchedule {
    /// A schedule with explicit buy/sell rates and no clamps.
    pub fn new(buy_bps: f64, sell_bps: f64) -> Self {
        Self {
            buy_bps: sanitize_non_negative(buy_bps),
            sell_bps: sanitize_non_negative(sell_bps),
            min_fee: 0.0,
            max_fee: None,
        }
    }

    /// A schedule charging the same rate on both sides.
    pub fn uniform(bps: f64) -> Self {
        Self::new(bps, bps)
    }

    /// A schedule that charges nothing (useful as a baseline).
    pub fn zero() -> Self {
        Self {
            buy_bps: 0.0,
            sell_bps: 0.0,
            min_fee: 0.0,
            max_fee: None,
        }
    }

    /// A common spot-style assumption: 10 bps (0.1%) on each side.
    ///
    /// This is a modelling default for backtests, not a claim about any
    /// particular venue's current fee table.
    pub fn spot_default() -> Self {
        Self::uniform(10.0)
    }

    /// Return a copy with a minimum per-trade fee.
    pub fn with_min_fee(mut self, min_fee: f64) -> Self {
        self.min_fee = sanitize_non_negative(min_fee);
        self
    }

    /// Return a copy with a maximum per-trade fee.
    pub fn with_max_fee(mut self, max_fee: f64) -> Self {
        self.max_fee = Some(sanitize_non_negative(max_fee));
        self
    }

    /// Basis-point rate charged on the given side.
    pub fn bps_for(&self, side: FeeSide) -> f64 {
        match side {
            FeeSide::Buy => sanitize_non_negative(self.buy_bps),
            FeeSide::Sell => sanitize_non_negative(self.sell_bps),
        }
    }

    /// Fractional rate charged on the given side (`10` bps -> `0.001`).
    pub fn rate_for(&self, side: FeeSide) -> f64 {
        bps_to_rate(self.bps_for(side))
    }

    /// Fee for one trade of the given notional, with clamps applied.
    pub fn fee_for(&self, side: FeeSide, notional: f64) -> f64 {
        let notional = sanitize_non_negative(notional);
        if notional <= 0.0 {
            return 0.0;
        }
        let mut fee = fee_from_bps(notional, self.bps_for(side));
        let min_fee = sanitize_non_negative(self.min_fee);
        if fee > 0.0 && fee < min_fee {
            fee = min_fee;
        }
        if let Some(max_fee) = self.max_fee {
            let max_fee = sanitize_non_negative(max_fee);
            if fee > max_fee {
                fee = max_fee;
            }
        }
        sanitize_non_negative(fee)
    }

    /// Fee for a trade given as quantity and price (`notional = qty * price`).
    pub fn fee_for_trade(&self, side: FeeSide, quantity: f64, price: f64) -> f64 {
        let notional = sanitize_non_negative(quantity) * sanitize_non_negative(price);
        self.fee_for(side, notional)
    }

    /// Full breakdown of the fee for one trade.
    pub fn quote(&self, side: FeeSide, notional: f64) -> TradeFee {
        let notional = sanitize_non_negative(notional);
        let fee = self.fee_for(side, notional);
        let net_amount = match side {
            FeeSide::Buy => add_fees(notional, fee),
            FeeSide::Sell => sanitize_non_negative(notional - fee),
        };
        TradeFee {
            side,
            notional,
            bps: self.bps_for(side),
            fee,
            net_amount,
        }
    }

    /// Cash spent buying `notional` worth, fee included.
    pub fn net_buy_cost(&self, notional: f64) -> f64 {
        self.quote(FeeSide::Buy, notional).net_amount
    }

    /// Cash received selling `notional` worth, fee deducted.
    pub fn net_sell_proceeds(&self, notional: f64) -> f64 {
        self.quote(FeeSide::Sell, notional).net_amount
    }

    /// Combined round-trip fee for buying then selling the same notional.
    pub fn round_trip_fee(&self, notional: f64) -> f64 {
        add_fees(
            self.fee_for(FeeSide::Buy, notional),
            self.fee_for(FeeSide::Sell, notional),
        )
    }

    /// Round-trip cost in basis points of notional (buy bps + sell bps).
    pub fn round_trip_bps(&self) -> f64 {
        add_fees(self.bps_for(FeeSide::Buy), self.bps_for(FeeSide::Sell))
    }

    /// Whether both sides charge nothing.
    pub fn is_zero(&self) -> bool {
        self.bps_for(FeeSide::Buy) <= 0.0 && self.bps_for(FeeSide::Sell) <= 0.0
    }
}

/// The fee charged on a single trade, with its inputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TradeFee {
    /// Side the fee was charged on.
    pub side: FeeSide,
    /// Sanitised notional the fee was computed from.
    pub notional: f64,
    /// Basis-point rate that applied.
    pub bps: f64,
    /// Fee amount in quote currency.
    pub fee: f64,
    /// Cash moved: notional plus fee for buys, minus fee for sells.
    pub net_amount: f64,
}

impl TradeFee {
    /// Effective rate actually paid, in bps (reflects min/max clamps).
    pub fn effective_bps(&self) -> f64 {
        let notional = sanitize_non_negative(self.notional);
        if notional <= 0.0 {
            0.0
        } else {
            rate_to_bps(sanitize_non_negative(self.fee) / notional)
        }
    }
}

/// One trade to be charged: a side and its notional.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeeTradeInput {
    /// Side of the trade.
    pub side: FeeSide,
    /// Trade notional in quote currency.
    pub notional: f64,
}

impl FeeTradeInput {
    /// A buy of the given notional.
    pub fn buy(notional: f64) -> Self {
        Self {
            side: FeeSide::Buy,
            notional: sanitize_non_negative(notional),
        }
    }

    /// A sell of the given notional.
    pub fn sell(notional: f64) -> Self {
        Self {
            side: FeeSide::Sell,
            notional: sanitize_non_negative(notional),
        }
    }

    /// A trade built from quantity and price.
    pub fn from_quantity_price(side: FeeSide, quantity: f64, price: f64) -> Self {
        Self {
            side,
            notional: sanitize_non_negative(quantity) * sanitize_non_negative(price),
        }
    }
}

/// Aggregated fees over a set of trades.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeeSummary {
    /// Total fees across both sides.
    pub total_fees: f64,
    /// Fees paid on buys.
    pub buy_fees: f64,
    /// Fees paid on sells.
    pub sell_fees: f64,
    /// Total buy notional.
    pub buy_notional: f64,
    /// Total sell notional.
    pub sell_notional: f64,
    /// Number of buy trades charged.
    pub buy_count: u64,
    /// Number of sell trades charged.
    pub sell_count: u64,
    /// Largest single fee seen.
    pub largest_fee: f64,
}

impl FeeSummary {
    /// Total notional across both sides.
    pub fn total_notional(&self) -> f64 {
        add_fees(self.buy_notional, self.sell_notional)
    }

    /// Total number of trades charged.
    pub fn trade_count(&self) -> u64 {
        self.buy_count.saturating_add(self.sell_count)
    }

    /// Whether no trades have been recorded.
    pub fn is_empty(&self) -> bool {
        self.trade_count() == 0
    }

    /// Mean fee per trade, or `0.0` when there are no trades.
    pub fn average_fee(&self) -> f64 {
        let count = self.trade_count();
        if count == 0 {
            0.0
        } else {
            sanitize_non_negative(self.total_fees) / count as f64
        }
    }

    /// Blended rate actually paid, in bps of total notional.
    pub fn effective_bps(&self) -> f64 {
        let notional = self.total_notional();
        if notional <= 0.0 {
            0.0
        } else {
            rate_to_bps(sanitize_non_negative(self.total_fees) / notional)
        }
    }

    /// Fraction of total fees that came from buys (`0.0` to `1.0`).
    pub fn buy_fee_share(&self) -> f64 {
        let total = sanitize_non_negative(self.total_fees);
        if total <= 0.0 {
            0.0
        } else {
            (sanitize_non_negative(self.buy_fees) / total).clamp(0.0, 1.0)
        }
    }
}

/// Running accumulator for fees as a backtest executes trades.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeeLedger {
    /// Aggregated totals recorded so far.
    pub summary: FeeSummary,
}

impl FeeLedger {
    /// An empty ledger.
    pub fn new() -> Self {
        Self::default()
    }

    /// Charge one trade under `schedule`, record it, and return its fee.
    pub fn record(&mut self, schedule: &FeeSchedule, side: FeeSide, notional: f64) -> TradeFee {
        let trade_fee = schedule.quote(side, notional);
        self.record_trade_fee(trade_fee);
        trade_fee
    }

    /// Charge one trade given as quantity and price, and record it.
    pub fn record_trade(
        &mut self,
        schedule: &FeeSchedule,
        side: FeeSide,
        quantity: f64,
        price: f64,
    ) -> TradeFee {
        let input = FeeTradeInput::from_quantity_price(side, quantity, price);
        self.record(schedule, input.side, input.notional)
    }

    /// Record an already-computed [`TradeFee`].
    pub fn record_trade_fee(&mut self, trade_fee: TradeFee) {
        let fee = sanitize_non_negative(trade_fee.fee);
        let notional = sanitize_non_negative(trade_fee.notional);
        self.summary.total_fees = add_fees(self.summary.total_fees, fee);
        if fee > self.summary.largest_fee {
            self.summary.largest_fee = fee;
        }
        match trade_fee.side {
            FeeSide::Buy => {
                self.summary.buy_fees = add_fees(self.summary.buy_fees, fee);
                self.summary.buy_notional = add_fees(self.summary.buy_notional, notional);
                self.summary.buy_count = self.summary.buy_count.saturating_add(1);
            }
            FeeSide::Sell => {
                self.summary.sell_fees = add_fees(self.summary.sell_fees, fee);
                self.summary.sell_notional = add_fees(self.summary.sell_notional, notional);
                self.summary.sell_count = self.summary.sell_count.saturating_add(1);
            }
        }
    }

    /// Merge another ledger's totals into this one.
    pub fn merge(&mut self, other: &FeeLedger) {
        let other = other.summary;
        self.summary.total_fees = add_fees(self.summary.total_fees, other.total_fees);
        self.summary.buy_fees = add_fees(self.summary.buy_fees, other.buy_fees);
        self.summary.sell_fees = add_fees(self.summary.sell_fees, other.sell_fees);
        self.summary.buy_notional = add_fees(self.summary.buy_notional, other.buy_notional);
        self.summary.sell_notional = add_fees(self.summary.sell_notional, other.sell_notional);
        self.summary.buy_count = self.summary.buy_count.saturating_add(other.buy_count);
        self.summary.sell_count = self.summary.sell_count.saturating_add(other.sell_count);
        if other.largest_fee > self.summary.largest_fee {
            self.summary.largest_fee = sanitize_non_negative(other.largest_fee);
        }
    }

    /// Total fees recorded so far.
    pub fn total_fees(&self) -> f64 {
        sanitize_non_negative(self.summary.total_fees)
    }

    /// Number of trades recorded.
    pub fn trade_count(&self) -> u64 {
        self.summary.trade_count()
    }

    /// Whether nothing has been recorded yet.
    pub fn is_empty(&self) -> bool {
        self.summary.is_empty()
    }

    /// Clear all recorded totals.
    pub fn reset(&mut self) {
        self.summary = FeeSummary::default();
    }
}

/// Total the fees for a slice of trades under one schedule.
pub fn summarize_fees(schedule: &FeeSchedule, trades: &[FeeTradeInput]) -> FeeSummary {
    let mut ledger = FeeLedger::new();
    for trade in trades {
        ledger.record(schedule, trade.side, trade.notional);
    }
    ledger.summary
}

/// One notional tier of a [`TieredFeeSchedule`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeeTier {
    /// Minimum notional (inclusive) at which this tier applies.
    pub min_notional: f64,
    /// Buy rate in basis points within this tier.
    pub buy_bps: f64,
    /// Sell rate in basis points within this tier.
    pub sell_bps: f64,
}

impl FeeTier {
    /// A tier applying from `min_notional` upward.
    pub fn new(min_notional: f64, buy_bps: f64, sell_bps: f64) -> Self {
        Self {
            min_notional: sanitize_non_negative(min_notional),
            buy_bps: sanitize_non_negative(buy_bps),
            sell_bps: sanitize_non_negative(sell_bps),
        }
    }

    /// The plain schedule this tier represents (no clamps).
    pub fn schedule(&self) -> FeeSchedule {
        FeeSchedule::new(self.buy_bps, self.sell_bps)
    }
}

/// A schedule whose rates depend on trade notional tiers.
///
/// Tiers are sorted by `min_notional` on construction; the applicable tier
/// is the one with the largest threshold not exceeding the notional. If no
/// tier matches (empty list, or notional below every threshold), the lowest
/// tier is used when one exists, otherwise fees are zero.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TieredFeeSchedule {
    /// Tiers sorted ascending by `min_notional`.
    pub tiers: Vec<FeeTier>,
}

impl TieredFeeSchedule {
    /// Build from tiers in any order; they are sorted by threshold.
    pub fn new(tiers: &[FeeTier]) -> Self {
        let mut sorted: Vec<FeeTier> = tiers
            .iter()
            .map(|tier| FeeTier::new(tier.min_notional, tier.buy_bps, tier.sell_bps))
            .collect();
        sorted.sort_by(|left, right| left.min_notional.total_cmp(&right.min_notional));
        Self { tiers: sorted }
    }

    /// Number of tiers.
    pub fn tier_count(&self) -> usize {
        self.tiers.len()
    }

    /// Whether there are no tiers (all fees are then zero).
    pub fn is_empty(&self) -> bool {
        self.tiers.is_empty()
    }

    /// Tier applying to `notional`, if any tier exists.
    pub fn tier_for_notional(&self, notional: f64) -> Option<FeeTier> {
        let notional = sanitize_non_negative(notional);
        let mut chosen: Option<FeeTier> = None;
        for tier in &self.tiers {
            if notional >= tier.min_notional {
                chosen = Some(*tier);
            } else {
                break;
            }
        }
        chosen.or_else(|| self.tiers.first().copied())
    }

    /// Plain schedule applying to `notional` (zero schedule if no tiers).
    pub fn schedule_for_notional(&self, notional: f64) -> FeeSchedule {
        match self.tier_for_notional(notional) {
            Some(tier) => tier.schedule(),
            None => FeeSchedule::zero(),
        }
    }

    /// Fee for one trade, using the tier its notional falls into.
    pub fn fee_for(&self, side: FeeSide, notional: f64) -> f64 {
        self.schedule_for_notional(notional).fee_for(side, notional)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_approx(actual: f64, expected: f64) {
        let tolerance = 1e-9_f64.max(expected.abs() * 1e-9);
        assert!(
            (actual - expected).abs() <= tolerance,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn bps_conversions_round_trip() {
        assert_approx(bps_to_rate(10.0), 0.001);
        assert_approx(rate_to_bps(0.001), 10.0);
        assert_approx(fee_from_bps(10_000.0, 25.0), 25.0);
        assert_approx(bps_to_rate(-5.0), 0.0);
        assert_approx(bps_to_rate(f64::NAN), 0.0);
    }

    #[test]
    fn buy_and_sell_rates_apply_separately() {
        let schedule = FeeSchedule::new(10.0, 20.0);
        assert_approx(schedule.fee_for(FeeSide::Buy, 1_000.0), 1.0);
        assert_approx(schedule.fee_for(FeeSide::Sell, 1_000.0), 2.0);
        assert_approx(schedule.round_trip_fee(1_000.0), 3.0);
        assert_approx(schedule.round_trip_bps(), 30.0);
        assert_approx(schedule.net_buy_cost(1_000.0), 1_001.0);
        assert_approx(schedule.net_sell_proceeds(1_000.0), 998.0);
        assert!(!schedule.is_zero());
        assert!(FeeSchedule::zero().is_zero());
    }

    #[test]
    fn min_and_max_clamps_bound_the_fee() {
        let schedule = FeeSchedule::uniform(10.0)
            .with_min_fee(0.50)
            .with_max_fee(5.0);
        assert_approx(schedule.fee_for(FeeSide::Buy, 100.0), 0.50);
        assert_approx(schedule.fee_for(FeeSide::Buy, 1_000.0), 1.0);
        assert_approx(schedule.fee_for(FeeSide::Buy, 100_000.0), 5.0);
        // Zero notional never pays the minimum fee.
        assert_approx(schedule.fee_for(FeeSide::Buy, 0.0), 0.0);
        let quote = schedule.quote(FeeSide::Buy, 100.0);
        assert_approx(quote.effective_bps(), 50.0);
    }

    #[test]
    fn invalid_inputs_are_sanitised_not_panicking() {
        let schedule = FeeSchedule::new(f64::NAN, -10.0);
        assert_approx(schedule.fee_for(FeeSide::Buy, 1_000.0), 0.0);
        assert_approx(schedule.fee_for(FeeSide::Sell, f64::INFINITY), 0.0);
        assert_approx(schedule.fee_for_trade(FeeSide::Buy, -1.0, 100.0), 0.0);
        assert_approx(
            FeeSchedule::spot_default().fee_for(FeeSide::Buy, -50.0),
            0.0,
        );
        let summary = summarize_fees(&schedule, &[]);
        assert!(summary.is_empty());
        assert_approx(summary.total_fees, 0.0);
        assert_approx(summary.effective_bps(), 0.0);
        assert_approx(summary.average_fee(), 0.0);
    }

    #[test]
    fn ledger_accumulates_totals_by_side() {
        let schedule = FeeSchedule::new(10.0, 10.0);
        let mut ledger = FeeLedger::new();
        assert!(ledger.is_empty());
        let buy = ledger.record(&schedule, FeeSide::Buy, 2_000.0);
        assert_approx(buy.fee, 2.0);
        ledger.record_trade(&schedule, FeeSide::Sell, 0.5, 4_000.0);
        assert_approx(ledger.total_fees(), 4.0);
        assert_eq!(ledger.trade_count(), 2);
        assert_approx(ledger.summary.buy_fees, 2.0);
        assert_approx(ledger.summary.sell_fees, 2.0);
        assert_approx(ledger.summary.largest_fee, 2.0);
        assert_approx(ledger.summary.effective_bps(), 10.0);
        assert_approx(ledger.summary.buy_fee_share(), 0.5);
        ledger.reset();
        assert!(ledger.is_empty());
        assert_approx(ledger.total_fees(), 0.0);
    }

    #[test]
    fn summarize_and_merge_agree() {
        let schedule = FeeSchedule::new(5.0, 15.0);
        let trades = [
            FeeTradeInput::buy(10_000.0),
            FeeTradeInput::sell(10_000.0),
            FeeTradeInput::from_quantity_price(FeeSide::Buy, 2.0, 500.0),
        ];
        let summary = summarize_fees(&schedule, &trades);
        assert_approx(summary.buy_fees, 5.0 + 0.5);
        assert_approx(summary.sell_fees, 15.0);
        assert_approx(summary.total_fees, 20.5);
        assert_eq!(summary.trade_count(), 3);
        assert_approx(summary.average_fee(), 20.5 / 3.0);

        let mut left = FeeLedger::new();
        left.record(&schedule, FeeSide::Buy, 10_000.0);
        let mut right = FeeLedger::new();
        right.record(&schedule, FeeSide::Sell, 10_000.0);
        left.merge(&right);
        assert_approx(left.total_fees(), 20.0);
        assert_eq!(left.trade_count(), 2);
    }

    #[test]
    fn tiered_schedule_picks_rate_by_notional() {
        let tiered = TieredFeeSchedule::new(&[
            FeeTier::new(10_000.0, 5.0, 5.0),
            FeeTier::new(0.0, 10.0, 10.0),
            FeeTier::new(100_000.0, 2.0, 2.0),
        ]);
        assert_eq!(tiered.tier_count(), 3);
        assert!(!tiered.is_empty());
        assert_approx(tiered.fee_for(FeeSide::Buy, 1_000.0), 1.0);
        assert_approx(tiered.fee_for(FeeSide::Sell, 20_000.0), 10.0);
        assert_approx(tiered.fee_for(FeeSide::Buy, 200_000.0), 40.0);
        let empty = TieredFeeSchedule::default();
        assert!(empty.is_empty());
        assert_approx(empty.fee_for(FeeSide::Buy, 1_000.0), 0.0);
        assert!(empty.tier_for_notional(1_000.0).is_none());
    }

    #[test]
    fn side_helpers_are_consistent() {
        assert_eq!(FeeSide::Buy.opposite(), FeeSide::Sell);
        assert_eq!(FeeSide::Sell.opposite(), FeeSide::Buy);
        assert_eq!(FeeSide::Buy.label(), "buy");
        assert!(FeeSide::Buy.is_buy());
        assert!(FeeSide::Sell.is_sell());
    }
}
