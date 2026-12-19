//! Risk limit invariants and deterministic property checks.
//!
//! This module defines a small, market-agnostic set of risk limits, a pure
//! function that evaluates a proposed trade against those limits, and a
//! collection of invariant (property) checks over that evaluation:
//!
//! * tightening limits never allows a trade that was previously rejected;
//! * scaling equity and notionals by the same positive factor preserves
//!   the decision (away from exact limit boundaries);
//! * increasing position size or leverage never turns a rejection into
//!   an approval;
//! * worsening the daily profit/loss never turns a rejection into an
//!   approval;
//! * an allowed trade never exceeds any configured limit.
//!
//! A deterministic pseudo-random generator (xorshift64*) drives a property
//! sweep so the invariants can be exercised over many generated cases
//! without any external crates, network access, or non-determinism.
//! Nothing here places orders, talks to an exchange, or makes any claim
//! about profitability; it only checks that risk limits behave sanely.

/// Tolerance used when comparing ratios against limits in invariant checks.
pub const EPSILON: f64 = 1e-9;

/// Largest number of iterations [`run_property_sweep`] will execute, so a
/// caller cannot accidentally request an unbounded amount of work.
pub const MAX_SWEEP_ITERATIONS: u32 = 100_000;

/// Seed substituted when a zero seed is supplied to [`PropRng`], because a
/// zero state is a fixed point of xorshift generators.
pub const FALLBACK_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// A set of risk limits for opening a new position.
///
/// Fractions are expressed relative to account equity: `0.10` means ten
/// percent of equity. All fraction limits must lie in `(0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskLimits {
    /// Maximum total position notional as a fraction of equity.
    pub max_position_fraction: f64,
    /// Maximum tolerated daily loss as a fraction of equity. Once the
    /// daily loss reaches this magnitude, no new positions may open.
    pub max_daily_loss_fraction: f64,
    /// Maximum tolerated drawdown as a fraction of peak equity.
    pub max_drawdown_fraction: f64,
    /// Maximum leverage multiplier; must be at least `1.0`.
    pub max_leverage: f64,
    /// Maximum number of simultaneously open positions; must be positive.
    pub max_open_positions: u32,
    /// Maximum single-order notional as a fraction of equity.
    pub max_order_fraction: f64,
    /// Minimum acceptable reward-to-risk ratio for a new trade.
    pub min_risk_reward: f64,
}

impl Default for RiskLimits {
    fn default() -> Self {
        Self::conservative()
    }
}

impl RiskLimits {
    /// Conservative default limits suitable as a safe starting point.
    #[must_use]
    pub fn conservative() -> Self {
        Self {
            max_position_fraction: 0.25,
            max_daily_loss_fraction: 0.02,
            max_drawdown_fraction: 0.10,
            max_leverage: 2.0,
            max_open_positions: 5,
            max_order_fraction: 0.10,
            min_risk_reward: 1.5,
        }
    }

    /// Checks every field for finiteness and range sanity.
    ///
    /// # Errors
    ///
    /// Returns the first [`RiskInvariantError`] describing the offending
    /// field when any limit is non-finite or out of range.
    pub fn validate(&self) -> Result<(), RiskInvariantError> {
        validate_fraction("max_position_fraction", self.max_position_fraction)?;
        validate_fraction("max_daily_loss_fraction", self.max_daily_loss_fraction)?;
        validate_fraction("max_drawdown_fraction", self.max_drawdown_fraction)?;
        validate_fraction("max_order_fraction", self.max_order_fraction)?;
        if !self.max_leverage.is_finite() {
            return Err(RiskInvariantError::NonFinite {
                field: "max_leverage",
            });
        }
        if self.max_leverage < 1.0 {
            return Err(RiskInvariantError::LeverageTooLow {
                value: self.max_leverage,
            });
        }
        if self.max_open_positions == 0 {
            return Err(RiskInvariantError::NoOpenPositionsAllowed);
        }
        if !self.min_risk_reward.is_finite() {
            return Err(RiskInvariantError::NonFinite {
                field: "min_risk_reward",
            });
        }
        if self.min_risk_reward <= 0.0 {
            return Err(RiskInvariantError::RiskRewardTooLow {
                value: self.min_risk_reward,
            });
        }
        Ok(())
    }

    /// Returns `true` when [`RiskLimits::validate`] succeeds.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.validate().is_ok()
    }

    /// Returns a copy with every field clamped or replaced so the result
    /// always passes [`RiskLimits::validate`]. Non-finite fields fall back
    /// to the conservative defaults; finite fields are clamped into range.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let fallback = Self::conservative();
        Self {
            max_position_fraction: sanitize_fraction(
                self.max_position_fraction,
                fallback.max_position_fraction,
            ),
            max_daily_loss_fraction: sanitize_fraction(
                self.max_daily_loss_fraction,
                fallback.max_daily_loss_fraction,
            ),
            max_drawdown_fraction: sanitize_fraction(
                self.max_drawdown_fraction,
                fallback.max_drawdown_fraction,
            ),
            max_leverage: if self.max_leverage.is_finite() {
                self.max_leverage.max(1.0)
            } else {
                fallback.max_leverage
            },
            max_open_positions: self.max_open_positions.max(1),
            max_order_fraction: sanitize_fraction(
                self.max_order_fraction,
                fallback.max_order_fraction,
            ),
            min_risk_reward: if self.min_risk_reward.is_finite()
                && self.min_risk_reward > 0.0
            {
                self.min_risk_reward
            } else {
                fallback.min_risk_reward
            },
        }
    }

    /// Returns limits tightened by `factor`, clamped into `(0.0, 1.0]`.
    ///
    /// Fraction limits and the open-position cap shrink, the leverage cap
    /// moves toward `1.0`, and the minimum reward-to-risk ratio grows.
    /// A non-finite or non-positive factor yields the most restrictive
    /// representable limits rather than panicking.
    #[must_use]
    pub fn tightened_by(&self, factor: f64) -> Self {
        let factor = if factor.is_finite() {
            factor.clamp(f64::MIN_POSITIVE, 1.0)
        } else {
            f64::MIN_POSITIVE
        };
        let scaled_positions = f64::from(self.max_open_positions) * factor;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let max_open_positions = scaled_positions.floor() as u32;
        Self {
            max_position_fraction: self.max_position_fraction * factor,
            max_daily_loss_fraction: self.max_daily_loss_fraction * factor,
            max_drawdown_fraction: self.max_drawdown_fraction * factor,
            max_leverage: 1.0 + (self.max_leverage - 1.0).max(0.0) * factor,
            max_open_positions,
            max_order_fraction: self.max_order_fraction * factor,
            min_risk_reward: self.min_risk_reward / factor,
        }
    }
}

/// Why a [`RiskLimits`] value is not usable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RiskInvariantError {
    /// A field was NaN or infinite.
    NonFinite {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A fraction field fell outside `(0.0, 1.0]`.
    FractionOutOfRange {
        /// Name of the offending field.
        field: &'static str,
        /// The offending value.
        value: f64,
    },
    /// The leverage cap was below `1.0`.
    LeverageTooLow {
        /// The offending value.
        value: f64,
    },
    /// The open-position cap was zero, which forbids all trading.
    NoOpenPositionsAllowed,
    /// The minimum reward-to-risk ratio was not positive.
    RiskRewardTooLow {
        /// The offending value.
        value: f64,
    },
}

/// Validates that `value` is a finite fraction in `(0.0, 1.0]`.
///
/// # Errors
///
/// Returns [`RiskInvariantError::NonFinite`] or
/// [`RiskInvariantError::FractionOutOfRange`] naming `field`.
pub fn validate_fraction(field: &'static str, value: f64) -> Result<(), RiskInvariantError> {
    if !value.is_finite() {
        return Err(RiskInvariantError::NonFinite { field });
    }
    if value <= 0.0 || value > 1.0 {
        return Err(RiskInvariantError::FractionOutOfRange { field, value });
    }
    Ok(())
}

/// Clamps a fraction into `(0.0, 1.0]`, substituting `fallback` when the
/// value is non-finite. The fallback itself is clamped the same way, with
/// `1.0` used if it too is non-finite.
#[must_use]
pub fn sanitize_fraction(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(f64::MIN_POSITIVE, 1.0)
    } else if fallback.is_finite() {
        fallback.clamp(f64::MIN_POSITIVE, 1.0)
    } else {
        1.0
    }
}

/// A proposed new trade plus the account state it would be opened into.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TradeProposal {
    /// Current account equity in quote currency; must be positive.
    pub equity: f64,
    /// Total position notional after opening, in quote currency.
    pub position_notional: f64,
    /// Notional of the single order being placed, in quote currency.
    pub order_notional: f64,
    /// Leverage the position would use; must be at least `1.0` in
    /// practice, though only the cap is enforced here.
    pub leverage: f64,
    /// Number of positions already open before this trade.
    pub open_positions: u32,
    /// Today's profit/loss as a fraction of equity (negative for a loss).
    pub daily_pnl_fraction: f64,
    /// Current drawdown as a fraction of peak equity (non-negative).
    pub drawdown_fraction: f64,
    /// Reward-to-risk ratio of the proposed trade.
    pub risk_reward: f64,
}

impl TradeProposal {
    /// A modest, valid proposal against [`RiskLimits::conservative`],
    /// useful as a baseline for tests and examples.
    #[must_use]
    pub fn baseline() -> Self {
        Self {
            equity: 10_000.0,
            position_notional: 1_000.0,
            order_notional: 500.0,
            leverage: 1.5,
            open_positions: 1,
            daily_pnl_fraction: 0.0,
            drawdown_fraction: 0.01,
            risk_reward: 2.0,
        }
    }

    /// Returns `true` when every numeric field is finite and in a range
    /// that makes evaluation meaningful (positive equity, non-negative
    /// notionals and drawdown, positive leverage and reward-to-risk).
    #[must_use]
    pub fn is_well_formed(&self) -> bool {
        self.equity.is_finite()
            && self.equity > 0.0
            && self.position_notional.is_finite()
            && self.position_notional >= 0.0
            && self.order_notional.is_finite()
            && self.order_notional >= 0.0
            && self.leverage.is_finite()
            && self.leverage > 0.0
            && self.daily_pnl_fraction.is_finite()
            && self.drawdown_fraction.is_finite()
            && self.drawdown_fraction >= 0.0
            && self.risk_reward.is_finite()
            && self.risk_reward > 0.0
    }

    /// Position notional as a fraction of equity, or `None` when the
    /// proposal is not well-formed.
    #[must_use]
    pub fn position_fraction(&self) -> Option<f64> {
        if self.is_well_formed() {
            Some(self.position_notional / self.equity)
        } else {
            None
        }
    }

    /// Order notional as a fraction of equity, or `None` when the
    /// proposal is not well-formed.
    #[must_use]
    pub fn order_fraction(&self) -> Option<f64> {
        if self.is_well_formed() {
            Some(self.order_notional / self.equity)
        } else {
            None
        }
    }
}

/// A single reason a proposal was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RiskViolation {
    /// The limits themselves failed validation.
    InvalidLimits,
    /// The proposal contained non-finite or out-of-range values.
    InvalidProposal,
    /// Position notional exceeded the position fraction limit.
    PositionTooLarge,
    /// Order notional exceeded the order fraction limit.
    OrderTooLarge,
    /// Leverage exceeded the leverage cap.
    LeverageTooHigh,
    /// Opening would exceed the open-position cap.
    TooManyOpenPositions,
    /// The daily loss limit has already been reached.
    DailyLossExceeded,
    /// The drawdown limit has already been reached.
    DrawdownExceeded,
    /// Reward-to-risk was below the required minimum.
    RiskRewardTooLow,
}

/// Outcome of evaluating a proposal against a set of limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskDecision {
    /// `true` only when `violations` is empty.
    pub allowed: bool,
    /// Every violation found; evaluation does not stop at the first one
    /// (except for invalid limits/proposals, where ratios are meaningless).
    pub violations: Vec<RiskViolation>,
}

impl RiskDecision {
    /// Builds a decision from a violation list, deriving `allowed`.
    #[must_use]
    pub fn from_violations(violations: Vec<RiskViolation>) -> Self {
        Self {
            allowed: violations.is_empty(),
            violations,
        }
    }

    /// Returns `true` when the trade may open.
    #[must_use]
    pub fn is_allowed(&self) -> bool {
        self.allowed
    }

    /// Number of violations found.
    #[must_use]
    pub fn violation_count(&self) -> usize {
        self.violations.len()
    }

    /// Returns `true` when the given violation is present.
    #[must_use]
    pub fn contains(&self, violation: RiskViolation) -> bool {
        self.violations.contains(&violation)
    }
}

/// Evaluates `proposal` against `limits`, collecting every violation.
///
/// Invalid limits or a malformed proposal short-circuit to a single
/// violation, because ratio comparisons would be meaningless. Boundary
/// values are treated as follows: position, order, and leverage may equal
/// their caps; the daily-loss and drawdown limits block trading once
/// reached; reward-to-risk may equal the minimum.
#[must_use]
pub fn evaluate(limits: &RiskLimits, proposal: &TradeProposal) -> RiskDecision {
    if !limits.is_valid() {
        return RiskDecision::from_violations(vec![RiskViolation::InvalidLimits]);
    }
    if !proposal.is_well_formed() {
        return RiskDecision::from_violations(vec![RiskViolation::InvalidProposal]);
    }
    let mut violations = Vec::new();
    if proposal.position_notional / proposal.equity > limits.max_position_fraction {
        violations.push(RiskViolation::PositionTooLarge);
    }
    if proposal.order_notional / proposal.equity > limits.max_order_fraction {
        violations.push(RiskViolation::OrderTooLarge);
    }
    if proposal.leverage > limits.max_leverage {
        violations.push(RiskViolation::LeverageTooHigh);
    }
    if proposal.open_positions >= limits.max_open_positions {
        violations.push(RiskViolation::TooManyOpenPositions);
    }
    if proposal.daily_pnl_fraction <= -limits.max_daily_loss_fraction {
        violations.push(RiskViolation::DailyLossExceeded);
    }
    if proposal.drawdown_fraction >= limits.max_drawdown_fraction {
        violations.push(RiskViolation::DrawdownExceeded);
    }
    if proposal.risk_reward < limits.min_risk_reward {
        violations.push(RiskViolation::RiskRewardTooLow);
    }
    RiskDecision::from_violations(violations)
}

/// Invariant: an allowed trade exceeds no limit (within [`EPSILON`]).
/// Rejected trades trivially satisfy this implication.
#[must_use]
pub fn allowed_never_exceeds_limits(limits: &RiskLimits, proposal: &TradeProposal) -> bool {
    if !evaluate(limits, proposal).allowed {
        return true;
    }
    proposal.position_notional / proposal.equity <= limits.max_position_fraction + EPSILON
        && proposal.order_notional / proposal.equity <= limits.max_order_fraction + EPSILON
        && proposal.leverage <= limits.max_leverage + EPSILON
        && proposal.open_positions < limits.max_open_positions
        && proposal.daily_pnl_fraction > -limits.max_daily_loss_fraction - EPSILON
        && proposal.drawdown_fraction < limits.max_drawdown_fraction + EPSILON
        && proposal.risk_reward >= limits.min_risk_reward - EPSILON
}

/// Invariant: tightening limits by `factor` (in `(0.0, 1.0]`) never
/// allows a trade that the original limits rejected. Equivalently, if
/// the tightened limits allow the trade, the original limits allow it.
#[must_use]
pub fn tightening_never_allows_more(
    limits: &RiskLimits,
    proposal: &TradeProposal,
    factor: f64,
) -> bool {
    let tightened = limits.tightened_by(factor);
    !evaluate(&tightened, proposal).allowed || evaluate(limits, proposal).allowed
}

/// Invariant: scaling equity and both notionals by the same positive
/// finite `scale` preserves the decision. Cases sitting within [`EPSILON`]
/// of a ratio boundary are treated as inconclusive and pass, because
/// floating-point rounding may legitimately flip them.
#[must_use]
pub fn scaling_equity_preserves_decision(
    limits: &RiskLimits,
    proposal: &TradeProposal,
    scale: f64,
) -> bool {
    if !scale.is_finite() || scale <= 0.0 || !proposal.is_well_formed() {
        return true;
    }
    let position_ratio = proposal.position_notional / proposal.equity;
    let order_ratio = proposal.order_notional / proposal.equity;
    if (position_ratio - limits.max_position_fraction).abs() <= EPSILON
        || (order_ratio - limits.max_order_fraction).abs() <= EPSILON
    {
        return true;
    }
    let scaled = TradeProposal {
        equity: proposal.equity * scale,
        position_notional: proposal.position_notional * scale,
        order_notional: proposal.order_notional * scale,
        ..*proposal
    };
    if !scaled.is_well_formed() {
        return true;
    }
    evaluate(limits, proposal).violations == evaluate(limits, &scaled).violations
}

/// Invariant: increasing the position notional by a non-negative `delta`
/// never turns a rejection into an approval.
#[must_use]
pub fn larger_position_never_helps(
    limits: &RiskLimits,
    proposal: &TradeProposal,
    delta: f64,
) -> bool {
    if !delta.is_finite() || delta < 0.0 {
        return true;
    }
    let bigger = TradeProposal {
        position_notional: proposal.position_notional + delta,
        ..*proposal
    };
    !evaluate(limits, &bigger).allowed || evaluate(limits, proposal).allowed
}

/// Invariant: increasing leverage by a non-negative `delta` never turns
/// a rejection into an approval.
#[must_use]
pub fn higher_leverage_never_helps(
    limits: &RiskLimits,
    proposal: &TradeProposal,
    delta: f64,
) -> bool {
    if !delta.is_finite() || delta < 0.0 {
        return true;
    }
    let higher = TradeProposal {
        leverage: proposal.leverage + delta,
        ..*proposal
    };
    !evaluate(limits, &higher).allowed || evaluate(limits, proposal).allowed
}

/// Invariant: worsening the daily profit/loss by a non-negative `delta`
/// never turns a rejection into an approval.
#[must_use]
pub fn worse_daily_pnl_never_helps(
    limits: &RiskLimits,
    proposal: &TradeProposal,
    delta: f64,
) -> bool {
    if !delta.is_finite() || delta < 0.0 {
        return true;
    }
    let worse = TradeProposal {
        daily_pnl_fraction: proposal.daily_pnl_fraction - delta,
        ..*proposal
    };
    !evaluate(limits, &worse).allowed || evaluate(limits, proposal).allowed
}

/// Result of running a batch of invariant checks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvariantReport {
    /// Total number of individual checks executed.
    pub checks_run: u32,
    /// Names of the checks that failed, in execution order.
    pub failures: Vec<&'static str>,
}

impl InvariantReport {
    /// An empty report with no checks run.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Records one check outcome under `name`.
    pub fn record(&mut self, name: &'static str, passed: bool) {
        self.checks_run = self.checks_run.saturating_add(1);
        if !passed {
            self.failures.push(name);
        }
    }

    /// Merges another report into this one.
    pub fn merge(&mut self, other: InvariantReport) {
        self.checks_run = self.checks_run.saturating_add(other.checks_run);
        self.failures.extend(other.failures);
    }

    /// Returns `true` when no recorded check failed.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.failures.is_empty()
    }

    /// Number of failed checks.
    #[must_use]
    pub fn failure_count(&self) -> usize {
        self.failures.len()
    }
}

/// Runs every invariant in this module against one limits/proposal pair,
/// across several tightening factors, equity scales, and deltas.
#[must_use]
pub fn check_all_invariants(limits: &RiskLimits, proposal: &TradeProposal) -> InvariantReport {
    let mut report = InvariantReport::empty();
    report.record(
        "allowed_never_exceeds_limits",
        allowed_never_exceeds_limits(limits, proposal),
    );
    for factor in [0.25, 0.5, 0.9, 1.0] {
        report.record(
            "tightening_never_allows_more",
            tightening_never_allows_more(limits, proposal, factor),
        );
    }
    for scale in [0.01, 0.5, 2.0, 100.0] {
        report.record(
            "scaling_equity_preserves_decision",
            scaling_equity_preserves_decision(limits, proposal, scale),
        );
    }
    let equity = if proposal.equity.is_finite() && proposal.equity > 0.0 {
        proposal.equity
    } else {
        1.0
    };
    for delta in [0.0, equity * 0.01, equity * 0.5] {
        report.record(
            "larger_position_never_helps",
            larger_position_never_helps(limits, proposal, delta),
        );
    }
    for delta in [0.0, 0.5, 3.0] {
        report.record(
            "higher_leverage_never_helps",
            higher_leverage_never_helps(limits, proposal, delta),
        );
    }
    for delta in [0.0, 0.01, 0.1] {
        report.record(
            "worse_daily_pnl_never_helps",
            worse_daily_pnl_never_helps(limits, proposal, delta),
        );
    }
    report
}

/// Deterministic xorshift64* pseudo-random generator for property sweeps.
/// The same seed always produces the same sequence on every platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropRng {
    /// Current generator state; never zero after construction.
    pub state: u64,
}

impl Default for PropRng {
    fn default() -> Self {
        Self::new(FALLBACK_SEED)
    }
}

impl PropRng {
    /// Creates a generator from `seed`; a zero seed is replaced with
    /// [`FALLBACK_SEED`] because zero is a fixed point of xorshift.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { FALLBACK_SEED } else { seed },
        }
    }

    /// Advances the state and returns the next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Returns the next value uniformly distributed in `[0.0, 1.0)`.
    pub fn next_unit(&mut self) -> f64 {
        // Keep the top 53 bits so the result is exactly representable.
        #[allow(clippy::cast_precision_loss)]
        let bits = (self.next_u64() >> 11) as f64;
        bits / 9_007_199_254_740_992.0
    }

    /// Returns the next value in `[low, high)`. A non-finite or inverted
    /// range yields `low` (or `0.0` when `low` is non-finite).
    pub fn range_f64(&mut self, low: f64, high: f64) -> f64 {
        if !low.is_finite() {
            return 0.0;
        }
        if !high.is_finite() || high <= low {
            return low;
        }
        low + self.next_unit() * (high - low)
    }

    /// Returns the next value in `[low, high]` (inclusive). An inverted
    /// range yields `low`.
    pub fn range_u32(&mut self, low: u32, high: u32) -> u32 {
        if high <= low {
            return low;
        }
        let span = u64::from(high - low) + 1;
        #[allow(clippy::cast_possible_truncation)]
        let offset = (self.next_u64() % span) as u32;
        low + offset
    }
}

/// Generates a random but always valid set of risk limits.
#[must_use]
pub fn random_limits(rng: &mut PropRng) -> RiskLimits {
    RiskLimits {
        max_position_fraction: rng.range_f64(0.01, 1.0),
        max_daily_loss_fraction: rng.range_f64(0.001, 0.5),
        max_drawdown_fraction: rng.range_f64(0.01, 0.9),
        max_leverage: rng.range_f64(1.0, 10.0),
        max_open_positions: rng.range_u32(1, 20),
        max_order_fraction: rng.range_f64(0.01, 1.0),
        min_risk_reward: rng.range_f64(0.5, 4.0),
    }
}

/// Generates a random, well-formed trade proposal spanning both sides of
/// typical limits, so sweeps exercise approvals and rejections alike.
#[must_use]
pub fn random_proposal(rng: &mut PropRng) -> TradeProposal {
    let equity = rng.range_f64(100.0, 1_000_000.0);
    TradeProposal {
        equity,
        position_notional: equity * rng.range_f64(0.0, 1.5),
        order_notional: equity * rng.range_f64(0.0, 1.5),
        leverage: rng.range_f64(0.5, 12.0),
        open_positions: rng.range_u32(0, 25),
        daily_pnl_fraction: rng.range_f64(-0.6, 0.2),
        drawdown_fraction: rng.range_f64(0.0, 0.95),
        risk_reward: rng.range_f64(0.1, 5.0),
    }
}

/// Runs [`check_all_invariants`] over `iterations` generated cases from
/// `seed`, capped at [`MAX_SWEEP_ITERATIONS`]. Fully deterministic: the
/// same seed and iteration count always produce the same report.
#[must_use]
pub fn run_property_sweep(seed: u64, iterations: u32) -> InvariantReport {
    let iterations = iterations.min(MAX_SWEEP_ITERATIONS);
    let mut rng = PropRng::new(seed);
    let mut report = InvariantReport::empty();
    for _ in 0..iterations {
        let limits = random_limits(&mut rng);
        let proposal = random_proposal(&mut rng);
        report.merge(check_all_invariants(&limits, &proposal));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(left: f64, right: f64) -> bool {
        (left - right).abs() <= EPSILON
    }

    #[test]
    fn conservative_limits_are_valid_and_allow_baseline() {
        let limits = RiskLimits::conservative();
        assert!(limits.is_valid());
        assert_eq!(RiskLimits::default(), limits);
        let decision = evaluate(&limits, &TradeProposal::baseline());
        assert!(decision.is_allowed());
        assert_eq!(decision.violation_count(), 0);
    }

    #[test]
    fn invalid_limits_and_proposals_are_rejected_without_panicking() {
        let mut limits = RiskLimits::conservative();
        limits.max_position_fraction = 1.5;
        assert!(matches!(
            limits.validate(),
            Err(RiskInvariantError::FractionOutOfRange {
                field: "max_position_fraction",
                ..
            })
        ));
        let decision = evaluate(&limits, &TradeProposal::baseline());
        assert!(decision.contains(RiskViolation::InvalidLimits));

        limits.max_position_fraction = f64::NAN;
        assert!(matches!(
            limits.validate(),
            Err(RiskInvariantError::NonFinite { .. })
        ));

        let mut proposal = TradeProposal::baseline();
        proposal.equity = 0.0;
        let decision = evaluate(&RiskLimits::conservative(), &proposal);
        assert!(decision.contains(RiskViolation::InvalidProposal));
        assert!(proposal.position_fraction().is_none());

        proposal.equity = f64::INFINITY;
        assert!(!proposal.is_well_formed());
    }

    #[test]
    fn sanitized_limits_always_validate() {
        let broken = RiskLimits {
            max_position_fraction: f64::NAN,
            max_daily_loss_fraction: -1.0,
            max_drawdown_fraction: 42.0,
            max_leverage: 0.5,
            max_open_positions: 0,
            max_order_fraction: f64::INFINITY,
            min_risk_reward: 0.0,
        };
        let fixed = broken.sanitized();
        assert!(fixed.is_valid());
        assert!(approx_eq(fixed.max_drawdown_fraction, 1.0));
        assert!(approx_eq(fixed.max_leverage, 1.0));
        assert_eq!(fixed.max_open_positions, 1);
    }

    #[test]
    fn each_limit_produces_its_own_violation() {
        let limits = RiskLimits::conservative();
        let base = TradeProposal::baseline();

        let mut proposal = base;
        proposal.position_notional = base.equity;
        assert!(evaluate(&limits, &proposal).contains(RiskViolation::PositionTooLarge));

        proposal = base;
        proposal.order_notional = base.equity;
        assert!(evaluate(&limits, &proposal).contains(RiskViolation::OrderTooLarge));

        proposal = base;
        proposal.leverage = limits.max_leverage + 1.0;
        assert!(evaluate(&limits, &proposal).contains(RiskViolation::LeverageTooHigh));

        proposal = base;
        proposal.open_positions = limits.max_open_positions;
        assert!(evaluate(&limits, &proposal).contains(RiskViolation::TooManyOpenPositions));

        proposal = base;
        proposal.daily_pnl_fraction = -limits.max_daily_loss_fraction;
        assert!(evaluate(&limits, &proposal).contains(RiskViolation::DailyLossExceeded));

        proposal = base;
        proposal.drawdown_fraction = limits.max_drawdown_fraction;
        assert!(evaluate(&limits, &proposal).contains(RiskViolation::DrawdownExceeded));

        proposal = base;
        proposal.risk_reward = limits.min_risk_reward - 0.1;
        assert!(evaluate(&limits, &proposal).contains(RiskViolation::RiskRewardTooLow));
    }

    #[test]
    fn boundary_values_follow_documented_rules() {
        let limits = RiskLimits::conservative();
        let mut proposal = TradeProposal::baseline();
        proposal.position_notional = proposal.equity * limits.max_position_fraction;
        proposal.order_notional = proposal.equity * limits.max_order_fraction;
        proposal.leverage = limits.max_leverage;
        proposal.risk_reward = limits.min_risk_reward;
        assert!(evaluate(&limits, &proposal).is_allowed());
    }

    #[test]
    fn tightening_shrinks_every_limit() {
        let limits = RiskLimits::conservative();
        let tightened = limits.tightened_by(0.5);
        assert!(tightened.max_position_fraction < limits.max_position_fraction);
        assert!(tightened.max_leverage < limits.max_leverage);
        assert!(tightened.max_leverage >= 1.0);
        assert!(tightened.max_open_positions < limits.max_open_positions);
        assert!(tightened.min_risk_reward > limits.min_risk_reward);
        // Degenerate factors must not panic or produce NaN fractions.
        for factor in [0.0, -1.0, f64::NAN, f64::INFINITY, 2.0] {
            let result = limits.tightened_by(factor);
            assert!(result.max_position_fraction.is_finite());
            assert!(result.max_leverage.is_finite());
        }
    }

    #[test]
    fn invariants_hold_for_baseline_and_rejected_trades() {
        let limits = RiskLimits::conservative();
        let report = check_all_invariants(&limits, &TradeProposal::baseline());
        assert!(report.passed(), "failures: {:?}", report.failures);
        assert!(report.checks_run > 0);

        let mut rejected = TradeProposal::baseline();
        rejected.position_notional = rejected.equity * 2.0;
        rejected.leverage = 50.0;
        let report = check_all_invariants(&limits, &rejected);
        assert!(report.passed(), "failures: {:?}", report.failures);
        assert_eq!(report.failure_count(), 0);
    }

    #[test]
    fn rng_is_deterministic_and_bounded() {
        let mut first = PropRng::new(42);
        let mut second = PropRng::new(42);
        for _ in 0..100 {
            assert_eq!(first.next_u64(), second.next_u64());
        }
        let mut rng = PropRng::new(0);
        assert_ne!(rng.state, 0);
        for _ in 0..100 {
            let unit = rng.next_unit();
            assert!((0.0..1.0).contains(&unit));
            let value = rng.range_f64(2.0, 3.0);
            assert!((2.0..3.0).contains(&value));
            let count = rng.range_u32(1, 6);
            assert!((1..=6).contains(&count));
        }
        assert!(approx_eq(rng.range_f64(5.0, 5.0), 5.0));
        assert_eq!(rng.range_u32(7, 3), 7);
    }

    #[test]
    fn property_sweep_passes_and_is_deterministic() {
        let report = run_property_sweep(0xDEAD_BEEF, 500);
        assert!(report.passed(), "failures: {:?}", report.failures);
        assert!(report.checks_run >= 500);
        let again = run_property_sweep(0xDEAD_BEEF, 500);
        assert_eq!(report, again);
        let empty = run_property_sweep(1, 0);
        assert_eq!(empty.checks_run, 0);
        assert!(empty.passed());
    }

    #[test]
    fn generated_cases_cover_approvals_and_rejections() {
        let mut rng = PropRng::new(7);
        let mut allowed = 0_u32;
        let mut rejected = 0_u32;
        for _ in 0..1_000 {
            let limits = random_limits(&mut rng);
            assert!(limits.is_valid());
            let proposal = random_proposal(&mut rng);
            assert!(proposal.is_well_formed());
            if evaluate(&limits, &proposal).allowed {
                allowed = allowed.saturating_add(1);
            } else {
                rejected = rejected.saturating_add(1);
            }
        }
        assert!(allowed > 0, "sweep never approved a trade");
        assert!(rejected > 0, "sweep never rejected a trade");
    }

    #[test]
    fn extreme_values_do_not_panic() {
        let limits = RiskLimits::conservative();
        let mut proposal = TradeProposal::baseline();
        proposal.equity = f64::MAX;
        proposal.position_notional = f64::MAX;
        proposal.order_notional = f64::MAX;
        let report = check_all_invariants(&limits, &proposal);
        assert!(report.passed(), "failures: {:?}", report.failures);

        proposal.equity = f64::MIN_POSITIVE;
        proposal.position_notional = 0.0;
        proposal.order_notional = 0.0;
        assert!(evaluate(&limits, &proposal).is_allowed());
    }
}
