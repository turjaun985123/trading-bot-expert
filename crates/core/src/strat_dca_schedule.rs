//! Dollar-cost averaging (DCA) buy schedule planner.
//!
//! This module is a pure, market-agnostic planning tool: given a total
//! quote-currency budget, a number of installments, a start time and a
//! cadence, it produces a deterministic schedule of planned buys. It can
//! also simulate what a schedule would have accumulated at a series of
//! prices, and size a single installment up or down when the current
//! price is below or above a reference price.
//!
//! It performs no network access, holds no credentials and places no
//! orders. A plan is only a schedule; executing it (on a testnet or
//! anywhere else) is the caller's responsibility. Nothing here promises
//! any return: DCA spreads entry timing, it does not remove risk.

use std::fmt;

/// Largest number of installments a single plan may contain.
///
/// The cap keeps a typo (for example an extra three zeros) from turning
/// into a huge allocation.
pub const MAX_INSTALLMENTS: usize = 100_000;

/// Seconds in one hour.
pub const SECS_PER_HOUR: u64 = 3_600;
/// Seconds in one day.
pub const SECS_PER_DAY: u64 = 86_400;
/// Seconds in one week.
pub const SECS_PER_WEEK: u64 = 604_800;
/// Seconds in two weeks.
pub const SECS_PER_TWO_WEEKS: u64 = 1_209_600;
/// Seconds in thirty days, used as a fixed "monthly" approximation.
///
/// A fixed interval keeps schedules deterministic and timezone-free;
/// calendar months vary in length and would need a calendar library.
pub const SECS_PER_MONTH_APPROX: u64 = 2_592_000;

/// How often a DCA installment is scheduled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DcaFrequency {
    /// Every hour.
    Hourly,
    /// Every 24 hours.
    Daily,
    /// Every 7 days.
    Weekly,
    /// Every 14 days.
    BiWeekly,
    /// Every 30 days (fixed approximation of monthly).
    MonthlyApprox,
    /// A caller-chosen interval in seconds. Must be greater than zero.
    CustomSecs(u64),
}

impl DcaFrequency {
    /// Interval between consecutive installments, in seconds.
    ///
    /// Returns `None` only for `CustomSecs(0)`, which is not a usable
    /// cadence.
    pub fn interval_secs(&self) -> Option<u64> {
        match *self {
            DcaFrequency::Hourly => Some(SECS_PER_HOUR),
            DcaFrequency::Daily => Some(SECS_PER_DAY),
            DcaFrequency::Weekly => Some(SECS_PER_WEEK),
            DcaFrequency::BiWeekly => Some(SECS_PER_TWO_WEEKS),
            DcaFrequency::MonthlyApprox => Some(SECS_PER_MONTH_APPROX),
            DcaFrequency::CustomSecs(secs) => {
                if secs == 0 {
                    None
                } else {
                    Some(secs)
                }
            }
        }
    }

    /// Short human-readable label, for CLI and GUI display.
    pub fn label(&self) -> &'static str {
        match *self {
            DcaFrequency::Hourly => "hourly",
            DcaFrequency::Daily => "daily",
            DcaFrequency::Weekly => "weekly",
            DcaFrequency::BiWeekly => "bi-weekly",
            DcaFrequency::MonthlyApprox => "monthly (30d)",
            DcaFrequency::CustomSecs(_) => "custom",
        }
    }
}

impl fmt::Display for DcaFrequency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            DcaFrequency::CustomSecs(secs) => write!(f, "every {secs}s"),
            other => f.write_str(other.label()),
        }
    }
}

/// How the total budget is spread across installments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DcaWeighting {
    /// Every installment spends the same quote amount.
    Equal,
    /// Earlier installments spend more, shrinking by `step_ratio`.
    FrontLoaded,
    /// Later installments spend more, growing by `step_ratio`.
    BackLoaded,
}

impl DcaWeighting {
    /// Short human-readable label, for CLI and GUI display.
    pub fn label(&self) -> &'static str {
        match *self {
            DcaWeighting::Equal => "equal",
            DcaWeighting::FrontLoaded => "front-loaded",
            DcaWeighting::BackLoaded => "back-loaded",
        }
    }
}

/// Why a DCA plan or simulation could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DcaError {
    /// Total budget was zero, negative, NaN or infinite.
    InvalidBudget,
    /// Installment count was zero.
    ZeroInstallments,
    /// Installment count exceeded [`MAX_INSTALLMENTS`].
    TooManyInstallments,
    /// Start time was negative.
    InvalidStartTime,
    /// Frequency had a zero interval.
    InvalidFrequency,
    /// Step ratio was not finite and greater than zero.
    InvalidStepRatio,
    /// Quote step was negative, NaN or infinite.
    InvalidQuoteStep,
    /// A scheduled timestamp overflowed `i64` seconds.
    TimestampOverflow,
    /// A simulation price was zero, negative, NaN or infinite.
    /// The payload is the index of the offending price.
    InvalidPrice(usize),
    /// A dip-sizing input was not finite and greater than zero.
    InvalidDipInput,
}

impl fmt::Display for DcaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            DcaError::InvalidBudget => f.write_str("total budget must be finite and > 0"),
            DcaError::ZeroInstallments => f.write_str("installment count must be at least 1"),
            DcaError::TooManyInstallments => {
                write!(f, "installment count exceeds maximum of {MAX_INSTALLMENTS}")
            }
            DcaError::InvalidStartTime => f.write_str("start time must be >= 0"),
            DcaError::InvalidFrequency => f.write_str("frequency interval must be > 0 seconds"),
            DcaError::InvalidStepRatio => f.write_str("step ratio must be finite and > 0"),
            DcaError::InvalidQuoteStep => f.write_str("quote step must be finite and >= 0"),
            DcaError::TimestampOverflow => f.write_str("scheduled timestamp overflowed"),
            DcaError::InvalidPrice(index) => {
                write!(f, "price at index {index} must be finite and > 0")
            }
            DcaError::InvalidDipInput => f.write_str("dip-sizing inputs must be finite and > 0"),
        }
    }
}

impl std::error::Error for DcaError {}

/// Inputs for building a DCA schedule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DcaConfig {
    /// Total quote currency to spend across the whole plan.
    pub total_budget_quote: f64,
    /// Number of installments the budget is split into.
    pub installments: usize,
    /// Unix timestamp (seconds) of the first installment.
    pub start_unix_secs: i64,
    /// Cadence between installments.
    pub frequency: DcaFrequency,
    /// How the budget is spread across installments.
    pub weighting: DcaWeighting,
    /// Geometric ratio between neighbouring installments when the
    /// weighting is not [`DcaWeighting::Equal`]. Ignored for equal
    /// weighting, but still validated. `1.0` means equal amounts.
    pub step_ratio: f64,
    /// Optional rounding step for each installment's quote amount,
    /// for example `0.01` to round down to whole cents. `0.0`
    /// disables rounding. Rounding is always down, so a rounded plan
    /// never spends more than the budget.
    pub quote_step: f64,
}

impl DcaConfig {
    /// Create a config with equal weighting and no quote rounding.
    pub fn new(
        total_budget_quote: f64,
        installments: usize,
        start_unix_secs: i64,
        frequency: DcaFrequency,
    ) -> Self {
        Self {
            total_budget_quote,
            installments,
            start_unix_secs,
            frequency,
            weighting: DcaWeighting::Equal,
            step_ratio: 1.0,
            quote_step: 0.0,
        }
    }

    /// Return a copy using the given weighting and step ratio.
    pub fn with_weighting(mut self, weighting: DcaWeighting, step_ratio: f64) -> Self {
        self.weighting = weighting;
        self.step_ratio = step_ratio;
        self
    }

    /// Return a copy rounding each installment down to `quote_step`.
    pub fn with_quote_step(mut self, quote_step: f64) -> Self {
        self.quote_step = quote_step;
        self
    }

    /// Check every field, returning the first problem found.
    pub fn validate(&self) -> Result<(), DcaError> {
        if !self.total_budget_quote.is_finite() || self.total_budget_quote <= 0.0 {
            return Err(DcaError::InvalidBudget);
        }
        if self.installments == 0 {
            return Err(DcaError::ZeroInstallments);
        }
        if self.installments > MAX_INSTALLMENTS {
            return Err(DcaError::TooManyInstallments);
        }
        if self.start_unix_secs < 0 {
            return Err(DcaError::InvalidStartTime);
        }
        if self.frequency.interval_secs().is_none() {
            return Err(DcaError::InvalidFrequency);
        }
        if !self.step_ratio.is_finite() || self.step_ratio <= 0.0 {
            return Err(DcaError::InvalidStepRatio);
        }
        if !self.quote_step.is_finite() || self.quote_step < 0.0 {
            return Err(DcaError::InvalidQuoteStep);
        }
        Ok(())
    }
}

/// One planned buy in a DCA schedule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DcaInstallment {
    /// Zero-based position in the plan.
    pub index: usize,
    /// Unix timestamp (seconds) at which this buy is scheduled.
    pub scheduled_unix_secs: i64,
    /// Quote currency planned for this buy.
    pub quote_amount: f64,
    /// Share of the total budget, in the range `0.0..=1.0`.
    pub budget_share: f64,
}

/// A complete DCA schedule produced by [`build_plan`].
#[derive(Debug, Clone, PartialEq)]
pub struct DcaPlan {
    /// The config the plan was built from.
    pub config: DcaConfig,
    /// Installments in chronological order.
    pub installments: Vec<DcaInstallment>,
    /// Sum of all installment amounts. Equals the budget unless quote
    /// rounding left a small unspent remainder.
    pub total_quote: f64,
}

impl DcaPlan {
    /// Number of installments in the plan.
    pub fn installment_count(&self) -> usize {
        self.installments.len()
    }

    /// Whether the plan has no installments. Plans from [`build_plan`]
    /// are never empty; this exists for hand-constructed plans.
    pub fn is_empty(&self) -> bool {
        self.installments.is_empty()
    }

    /// Timestamp of the first installment, if any.
    pub fn first_unix_secs(&self) -> Option<i64> {
        self.installments
            .first()
            .map(|item| item.scheduled_unix_secs)
    }

    /// Timestamp of the last installment, if any.
    pub fn last_unix_secs(&self) -> Option<i64> {
        self.installments
            .last()
            .map(|item| item.scheduled_unix_secs)
    }

    /// How many installments are scheduled at or before `now_unix_secs`.
    pub fn due_count(&self, now_unix_secs: i64) -> usize {
        self.installments
            .iter()
            .filter(|item| item.scheduled_unix_secs <= now_unix_secs)
            .count()
    }

    /// The next installment scheduled strictly after `now_unix_secs`.
    pub fn next_after(&self, now_unix_secs: i64) -> Option<DcaInstallment> {
        self.installments
            .iter()
            .find(|item| item.scheduled_unix_secs > now_unix_secs)
            .copied()
    }

    /// Quote amount scheduled at or before `now_unix_secs`, counting
    /// only installments from `completed_count` onwards. This is the
    /// catch-up amount owed if earlier installments were missed.
    pub fn amount_due_by(&self, now_unix_secs: i64, completed_count: usize) -> f64 {
        self.installments
            .iter()
            .skip(completed_count)
            .filter(|item| item.scheduled_unix_secs <= now_unix_secs)
            .map(|item| item.quote_amount)
            .sum()
    }

    /// Quote amount still scheduled after the first `completed_count`
    /// installments, regardless of the current time.
    pub fn remaining_quote(&self, completed_count: usize) -> f64 {
        self.installments
            .iter()
            .skip(completed_count)
            .map(|item| item.quote_amount)
            .sum()
    }

    /// Whether `completed_count` covers every installment.
    pub fn is_complete(&self, completed_count: usize) -> bool {
        completed_count >= self.installments.len()
    }
}

/// Relative weight of installment `index` out of `count`.
fn installment_weight(config: &DcaConfig, index: usize, count: usize) -> f64 {
    match config.weighting {
        DcaWeighting::Equal => 1.0,
        DcaWeighting::BackLoaded => config.step_ratio.powi(index as i32),
        DcaWeighting::FrontLoaded => {
            let exponent = count.saturating_sub(1).saturating_sub(index);
            config.step_ratio.powi(exponent as i32)
        }
    }
}

/// Round `amount` down to a multiple of `step`. A zero step is a no-op.
pub fn round_down_to_step(amount: f64, step: f64) -> f64 {
    if step <= 0.0 || !step.is_finite() || !amount.is_finite() {
        return amount;
    }
    (amount / step).floor() * step
}

/// Split `total` into `count` equal parts that sum back to `total`.
///
/// Every part except the last is `total / count`; the last part takes
/// the remainder so floating-point drift does not lose or invent
/// money. Returns an empty vector for a zero count or a total that is
/// not finite and positive.
pub fn equal_split(total: f64, count: usize) -> Vec<f64> {
    if count == 0 || !total.is_finite() || total <= 0.0 {
        return Vec::new();
    }
    let each = total / count as f64;
    let mut parts = vec![each; count];
    let assigned: f64 = parts.iter().take(count - 1).sum();
    parts[count - 1] = total - assigned;
    parts
}

/// Build a DCA schedule from `config`.
///
/// Installment `i` is scheduled at `start + i * interval` using
/// checked arithmetic. Amounts follow the configured weighting and
/// always sum to the budget, except that quote-step rounding rounds
/// each amount down and may leave a remainder smaller than
/// `installments * quote_step` unspent.
pub fn build_plan(config: &DcaConfig) -> Result<DcaPlan, DcaError> {
    config.validate()?;
    let interval = config
        .frequency
        .interval_secs()
        .ok_or(DcaError::InvalidFrequency)?;
    let count = config.installments;

    let mut weights = Vec::with_capacity(count);
    let mut weight_sum = 0.0_f64;
    for index in 0..count {
        let weight = installment_weight(config, index, count);
        if !weight.is_finite() || weight <= 0.0 {
            return Err(DcaError::InvalidStepRatio);
        }
        weight_sum += weight;
        weights.push(weight);
    }
    if !weight_sum.is_finite() || weight_sum <= 0.0 {
        return Err(DcaError::InvalidStepRatio);
    }

    let mut installments = Vec::with_capacity(count);
    let mut total_quote = 0.0_f64;
    for (index, weight) in weights.iter().enumerate() {
        let offset = interval
            .checked_mul(index as u64)
            .ok_or(DcaError::TimestampOverflow)?;
        let offset_secs = i64::try_from(offset).map_err(|_| DcaError::TimestampOverflow)?;
        let scheduled = config
            .start_unix_secs
            .checked_add(offset_secs)
            .ok_or(DcaError::TimestampOverflow)?;
        let share = weight / weight_sum;
        let raw_amount = config.total_budget_quote * share;
        let quote_amount = round_down_to_step(raw_amount, config.quote_step);
        total_quote += quote_amount;
        installments.push(DcaInstallment {
            index,
            scheduled_unix_secs: scheduled,
            quote_amount,
            budget_share: share,
        });
    }

    Ok(DcaPlan {
        config: *config,
        installments,
        total_quote,
    })
}

/// Size one installment relative to a reference price.
///
/// When `current_price` is below `reference_price` the amount grows
/// (buying more of a dip); when it is above, the amount shrinks. The
/// multiplier is `reference_price / current_price`, clamped to
/// `1.0 / max_multiplier ..= max_multiplier` so a crash or a spike
/// cannot produce an extreme order. With `max_multiplier == 1.0` the
/// base amount is returned unchanged.
pub fn dip_adjusted_amount(
    base_amount: f64,
    current_price: f64,
    reference_price: f64,
    max_multiplier: f64,
) -> Result<f64, DcaError> {
    let inputs = [base_amount, current_price, reference_price, max_multiplier];
    if inputs
        .iter()
        .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return Err(DcaError::InvalidDipInput);
    }
    if max_multiplier < 1.0 {
        return Err(DcaError::InvalidDipInput);
    }
    let multiplier = (reference_price / current_price).clamp(1.0 / max_multiplier, max_multiplier);
    Ok(base_amount * multiplier)
}

/// One simulated fill: an installment executed at a given price.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DcaFill {
    /// Index of the installment that was filled.
    pub index: usize,
    /// Scheduled timestamp of the installment.
    pub scheduled_unix_secs: i64,
    /// Price the installment is simulated at.
    pub price: f64,
    /// Quote currency spent.
    pub quote_spent: f64,
    /// Base asset received (`quote_spent / price`, before any fees).
    pub base_received: f64,
}

/// Result of simulating a plan against a price series.
#[derive(Debug, Clone, PartialEq)]
pub struct DcaSimulation {
    /// Fills in installment order. Shorter than the plan when fewer
    /// prices than installments were supplied.
    pub fills: Vec<DcaFill>,
    /// Total quote currency spent across all fills.
    pub total_spent_quote: f64,
    /// Total base asset accumulated across all fills.
    pub total_base: f64,
    /// Average entry price (`total_spent_quote / total_base`), or
    /// `0.0` when nothing was filled.
    pub average_price: f64,
    /// Lowest fill price, or `0.0` when nothing was filled.
    pub min_price: f64,
    /// Highest fill price, or `0.0` when nothing was filled.
    pub max_price: f64,
    /// Value of the accumulated base at the last fill price.
    pub value_at_last_price_quote: f64,
    /// `value_at_last_price_quote - total_spent_quote`. This is a
    /// simulation figure before fees and slippage, not a forecast.
    pub unrealized_pnl_quote: f64,
    /// Unrealized profit or loss as a percentage of the amount spent,
    /// or `0.0` when nothing was spent.
    pub unrealized_pnl_pct: f64,
    /// Budget not yet spent because the price series ran out or quote
    /// rounding left a remainder.
    pub unspent_quote: f64,
}

/// Simulate `plan` against `prices`, one price per installment.
///
/// Extra prices beyond the installment count are ignored; fewer
/// prices simply fill fewer installments. An empty price slice yields
/// an all-zero simulation with the full budget unspent. Fees and
/// slippage are not modelled.
pub fn simulate_plan(plan: &DcaPlan, prices: &[f64]) -> Result<DcaSimulation, DcaError> {
    let fill_count = plan.installments.len().min(prices.len());
    let mut fills = Vec::with_capacity(fill_count);
    let mut total_spent_quote = 0.0_f64;
    let mut total_base = 0.0_f64;
    let mut min_price = 0.0_f64;
    let mut max_price = 0.0_f64;
    let mut last_price = 0.0_f64;

    for index in 0..fill_count {
        let price = prices[index];
        if !price.is_finite() || price <= 0.0 {
            return Err(DcaError::InvalidPrice(index));
        }
        let installment = plan.installments[index];
        let base_received = installment.quote_amount / price;
        total_spent_quote += installment.quote_amount;
        total_base += base_received;
        if index == 0 || price < min_price {
            min_price = price;
        }
        if index == 0 || price > max_price {
            max_price = price;
        }
        last_price = price;
        fills.push(DcaFill {
            index: installment.index,
            scheduled_unix_secs: installment.scheduled_unix_secs,
            price,
            quote_spent: installment.quote_amount,
            base_received,
        });
    }

    let average_price = if total_base > 0.0 {
        total_spent_quote / total_base
    } else {
        0.0
    };
    let value_at_last_price_quote = total_base * last_price;
    let unrealized_pnl_quote = value_at_last_price_quote - total_spent_quote;
    let unrealized_pnl_pct = if total_spent_quote > 0.0 {
        unrealized_pnl_quote / total_spent_quote * 100.0
    } else {
        0.0
    };

    Ok(DcaSimulation {
        fills,
        total_spent_quote,
        total_base,
        average_price,
        min_price,
        max_price,
        value_at_last_price_quote,
        unrealized_pnl_quote,
        unrealized_pnl_pct,
        unspent_quote: plan.config.total_budget_quote - total_spent_quote,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    #[test]
    fn equal_weekly_plan_splits_budget_and_time() {
        let config = DcaConfig::new(1_200.0, 12, 1_700_000_000, DcaFrequency::Weekly);
        let plan = build_plan(&config).expect("valid config");
        assert_eq!(plan.installment_count(), 12);
        assert!(approx(plan.total_quote, 1_200.0));
        for installment in &plan.installments {
            assert!(approx(installment.quote_amount, 100.0));
            assert!(approx(installment.budget_share, 1.0 / 12.0));
        }
        assert_eq!(plan.first_unix_secs(), Some(1_700_000_000));
        assert_eq!(
            plan.last_unix_secs(),
            Some(1_700_000_000 + 11 * SECS_PER_WEEK as i64)
        );
        assert!(!plan.is_empty());
        assert!(plan.is_complete(12));
        assert!(!plan.is_complete(11));
    }

    #[test]
    fn back_loaded_plan_grows_and_still_sums_to_budget() {
        let config = DcaConfig::new(700.0, 3, 0, DcaFrequency::Daily)
            .with_weighting(DcaWeighting::BackLoaded, 2.0);
        let plan = build_plan(&config).expect("valid config");
        // Weights 1, 2, 4 out of 7 -> 100, 200, 400.
        assert!(approx(plan.installments[0].quote_amount, 100.0));
        assert!(approx(plan.installments[1].quote_amount, 200.0));
        assert!(approx(plan.installments[2].quote_amount, 400.0));
        assert!(approx(plan.total_quote, 700.0));

        let front = DcaConfig::new(700.0, 3, 0, DcaFrequency::Daily)
            .with_weighting(DcaWeighting::FrontLoaded, 2.0);
        let front_plan = build_plan(&front).expect("valid config");
        assert!(approx(front_plan.installments[0].quote_amount, 400.0));
        assert!(approx(front_plan.installments[2].quote_amount, 100.0));
    }

    #[test]
    fn invalid_configs_are_rejected_without_panicking() {
        let cases = [
            DcaConfig::new(0.0, 4, 0, DcaFrequency::Daily),
            DcaConfig::new(f64::NAN, 4, 0, DcaFrequency::Daily),
            DcaConfig::new(100.0, 0, 0, DcaFrequency::Daily),
            DcaConfig::new(100.0, MAX_INSTALLMENTS + 1, 0, DcaFrequency::Daily),
            DcaConfig::new(100.0, 4, -1, DcaFrequency::Daily),
            DcaConfig::new(100.0, 4, 0, DcaFrequency::CustomSecs(0)),
            DcaConfig::new(100.0, 4, 0, DcaFrequency::Daily)
                .with_weighting(DcaWeighting::BackLoaded, 0.0),
            DcaConfig::new(100.0, 4, 0, DcaFrequency::Daily).with_quote_step(-0.01),
        ];
        for config in cases {
            assert!(build_plan(&config).is_err());
        }
        assert_eq!(
            build_plan(&DcaConfig::new(100.0, 0, 0, DcaFrequency::Daily)),
            Err(DcaError::ZeroInstallments)
        );
    }

    #[test]
    fn quote_step_rounding_never_overspends() {
        let config = DcaConfig::new(100.0, 3, 0, DcaFrequency::Daily).with_quote_step(0.01);
        let plan = build_plan(&config).expect("valid config");
        for installment in &plan.installments {
            assert!(approx(installment.quote_amount, 33.33));
        }
        assert!(plan.total_quote <= 100.0);
        assert!(approx(plan.total_quote, 99.99));
        assert!(approx(round_down_to_step(10.999, 0.0), 10.999));
    }

    #[test]
    fn due_and_remaining_amounts_track_progress() {
        let config = DcaConfig::new(400.0, 4, 1_000, DcaFrequency::CustomSecs(100));
        let plan = build_plan(&config).expect("valid config");
        assert_eq!(plan.due_count(999), 0);
        assert_eq!(plan.due_count(1_150), 2);
        assert_eq!(plan.due_count(99_999), 4);
        let next = plan.next_after(1_150).expect("one remains");
        assert_eq!(next.index, 2);
        assert_eq!(next.scheduled_unix_secs, 1_200);
        assert!(plan.next_after(99_999).is_none());
        // Two due, one already completed -> one installment owed.
        assert!(approx(plan.amount_due_by(1_150, 1), 100.0));
        assert!(approx(plan.remaining_quote(1), 300.0));
        assert!(approx(plan.remaining_quote(99), 0.0));
    }

    #[test]
    fn simulation_accumulates_base_and_average_price() {
        let config = DcaConfig::new(300.0, 3, 0, DcaFrequency::Daily);
        let plan = build_plan(&config).expect("valid config");
        let sim = simulate_plan(&plan, &[100.0, 50.0, 100.0]).expect("valid prices");
        assert_eq!(sim.fills.len(), 3);
        assert!(approx(sim.total_spent_quote, 300.0));
        // 100/100 + 100/50 + 100/100 = 1 + 2 + 1 = 4 units.
        assert!(approx(sim.total_base, 4.0));
        assert!(approx(sim.average_price, 75.0));
        assert!(approx(sim.min_price, 50.0));
        assert!(approx(sim.max_price, 100.0));
        assert!(approx(sim.value_at_last_price_quote, 400.0));
        assert!(approx(sim.unrealized_pnl_quote, 100.0));
        assert!(approx(sim.unspent_quote, 0.0));
    }

    #[test]
    fn simulation_handles_short_and_empty_price_series() {
        let config = DcaConfig::new(300.0, 3, 0, DcaFrequency::Daily);
        let plan = build_plan(&config).expect("valid config");

        let empty = simulate_plan(&plan, &[]).expect("empty is allowed");
        assert!(empty.fills.is_empty());
        assert!(approx(empty.total_spent_quote, 0.0));
        assert!(approx(empty.average_price, 0.0));
        assert!(approx(empty.unspent_quote, 300.0));

        let short = simulate_plan(&plan, &[10.0]).expect("short is allowed");
        assert_eq!(short.fills.len(), 1);
        assert!(approx(short.unspent_quote, 200.0));

        assert_eq!(
            simulate_plan(&plan, &[10.0, -1.0]),
            Err(DcaError::InvalidPrice(1))
        );
    }

    #[test]
    fn dip_adjustment_boosts_dips_and_clamps_extremes() {
        // Price halved versus reference -> double the amount.
        let boosted = dip_adjusted_amount(100.0, 50.0, 100.0, 3.0).expect("valid");
        assert!(approx(boosted, 200.0));
        // Price doubled -> half the amount.
        let reduced = dip_adjusted_amount(100.0, 200.0, 100.0, 3.0).expect("valid");
        assert!(approx(reduced, 50.0));
        // A 100x crash is clamped to the 3x cap.
        let clamped = dip_adjusted_amount(100.0, 1.0, 100.0, 3.0).expect("valid");
        assert!(approx(clamped, 300.0));
        assert!(dip_adjusted_amount(100.0, 0.0, 100.0, 3.0).is_err());
        assert!(dip_adjusted_amount(100.0, 50.0, 100.0, 0.5).is_err());
    }

    #[test]
    fn equal_split_and_frequency_helpers() {
        let parts = equal_split(100.0, 3);
        assert_eq!(parts.len(), 3);
        assert!(approx(parts.iter().sum(), 100.0));
        assert!(equal_split(100.0, 0).is_empty());
        assert!(equal_split(-5.0, 3).is_empty());

        assert_eq!(DcaFrequency::Daily.interval_secs(), Some(SECS_PER_DAY));
        assert_eq!(DcaFrequency::CustomSecs(0).interval_secs(), None);
        assert_eq!(DcaFrequency::Weekly.label(), "weekly");
        assert_eq!(DcaWeighting::Equal.label(), "equal");
    }
}
