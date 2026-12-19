//! Property-style checks that the risk gate never allows a trade while
//! the kill switch is on.
//!
//! The gate in this module is a small, pure, market-agnostic function:
//! given limits and a snapshot of account/trade inputs it either allows
//! or denies opening a new position. The kill switch is checked before
//! every other rule — including input validation — so no combination of
//! healthy, borderline, or malformed inputs can produce an approval
//! while it is engaged, and the denial reason is always the kill switch.
//!
//! A deterministic pseudo-random generator (xorshift64*) and an
//! exhaustive grid sweep exercise that invariant over many generated
//! cases without external crates, network access, or file I/O. The
//! sweeps also count approvals with the switch off, so a gate that
//! simply denied everything could not pass vacuously. Nothing here
//! places orders or makes any claim about profitability.

/// Tolerance used when comparing ratios against configured limits.
pub const EPSILON: f64 = 1e-9;

/// Largest number of iterations a property sweep will execute, so a
/// caller cannot accidentally request an unbounded amount of work.
pub const MAX_SWEEP_ITERATIONS: u32 = 100_000;

/// Seed substituted when a zero seed is supplied to [`PropGateRng`],
/// because a zero state is a fixed point of xorshift generators.
pub const FALLBACK_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// Why the risk gate denied a proposed trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DenyReason {
    /// The kill switch is on; this reason dominates every other rule.
    KillSwitch,
    /// Limits or inputs were non-finite, negative, or otherwise invalid.
    InvalidInput,
    /// The daily loss limit has been reached.
    DailyLoss,
    /// The drawdown limit has been reached.
    Drawdown,
    /// Total exposure after the trade would exceed the limit.
    Exposure,
    /// The single-order size would exceed the limit.
    OrderTooLarge,
    /// The requested leverage exceeds the limit.
    Leverage,
    /// Too many positions are already open.
    PositionCount,
}

impl DenyReason {
    /// Stable lowercase label for logs and user interfaces.
    pub fn label(self) -> &'static str {
        match self {
            Self::KillSwitch => "kill_switch",
            Self::InvalidInput => "invalid_input",
            Self::DailyLoss => "daily_loss",
            Self::Drawdown => "drawdown",
            Self::Exposure => "exposure",
            Self::OrderTooLarge => "order_too_large",
            Self::Leverage => "leverage",
            Self::PositionCount => "position_count",
        }
    }
}

/// The risk gate's verdict on a proposed trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GateDecision {
    /// The trade may proceed as far as this gate is concerned.
    Allow,
    /// The trade must not proceed, for the stated reason.
    Deny(DenyReason),
}

impl GateDecision {
    /// Whether the gate allowed the trade.
    pub fn is_allow(self) -> bool {
        matches!(self, Self::Allow)
    }

    /// Whether the gate denied the trade.
    pub fn is_deny(self) -> bool {
        matches!(self, Self::Deny(_))
    }

    /// The denial reason, or `None` when the trade was allowed.
    pub fn deny_reason(self) -> Option<DenyReason> {
        match self {
            Self::Allow => None,
            Self::Deny(reason) => Some(reason),
        }
    }

    /// Stable lowercase label for logs and user interfaces.
    pub fn label(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny(reason) => reason.label(),
        }
    }
}

/// Risk limits for opening a new position.
///
/// Fractions are expressed relative to account equity: `0.10` means ten
/// percent of equity. Fraction limits must lie in `(0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateLimits {
    /// Maximum total exposure notional as a fraction of equity.
    pub max_exposure_fraction: f64,
    /// Maximum single-order notional as a fraction of equity.
    pub max_order_fraction: f64,
    /// Daily loss, as a fraction of equity, at which trading stops.
    pub max_daily_loss_fraction: f64,
    /// Drawdown fraction at which trading stops.
    pub max_drawdown_fraction: f64,
    /// Maximum leverage multiplier; must be at least `1.0`.
    pub max_leverage: f64,
    /// Maximum number of simultaneously open positions; must be positive.
    pub max_open_positions: u32,
}

impl GateLimits {
    /// Conservative default limits suitable for a first strategy.
    pub fn conservative() -> Self {
        Self {
            max_exposure_fraction: 0.50,
            max_order_fraction: 0.25,
            max_daily_loss_fraction: 0.03,
            max_drawdown_fraction: 0.10,
            max_leverage: 2.0,
            max_open_positions: 3,
        }
    }

    /// Whether every limit is finite and inside its allowed range.
    pub fn is_valid(&self) -> bool {
        fraction_in_range(self.max_exposure_fraction)
            && fraction_in_range(self.max_order_fraction)
            && fraction_in_range(self.max_daily_loss_fraction)
            && fraction_in_range(self.max_drawdown_fraction)
            && self.max_leverage.is_finite()
            && self.max_leverage >= 1.0
            && self.max_open_positions > 0
    }
}

impl Default for GateLimits {
    fn default() -> Self {
        Self::conservative()
    }
}

/// A snapshot of the account and the proposed trade.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GateInputs {
    /// Whether the kill switch is engaged. When true, always deny.
    pub kill_switch_on: bool,
    /// Current account equity; must be positive and finite to trade.
    pub equity: f64,
    /// Notional of positions already open.
    pub current_exposure_notional: f64,
    /// Notional of the proposed order.
    pub proposed_order_notional: f64,
    /// Profit/loss so far today; negative values are losses.
    pub daily_pnl: f64,
    /// Current drawdown as a fraction of peak equity.
    pub drawdown_fraction: f64,
    /// Leverage the proposed trade would use.
    pub leverage: f64,
    /// Number of positions already open.
    pub open_positions: u32,
}

impl GateInputs {
    /// Healthy inputs for the given equity: switch off, no exposure, a
    /// small proposed order, no losses, and unit leverage.
    pub fn healthy(equity: f64) -> Self {
        let safe_equity = if equity.is_finite() && equity > 0.0 {
            equity
        } else {
            0.0
        };
        Self {
            kill_switch_on: false,
            equity: safe_equity,
            current_exposure_notional: 0.0,
            proposed_order_notional: safe_equity * 0.10,
            daily_pnl: 0.0,
            drawdown_fraction: 0.0,
            leverage: 1.0,
            open_positions: 0,
        }
    }

    /// Whether every numeric input is finite and inside its range.
    /// The kill switch flag itself is always meaningful.
    pub fn is_valid(&self) -> bool {
        self.equity.is_finite()
            && self.equity > 0.0
            && self.current_exposure_notional.is_finite()
            && self.current_exposure_notional >= 0.0
            && self.proposed_order_notional.is_finite()
            && self.proposed_order_notional >= 0.0
            && self.daily_pnl.is_finite()
            && self.drawdown_fraction.is_finite()
            && self.drawdown_fraction >= 0.0
            && self.leverage.is_finite()
            && self.leverage >= 0.0
    }
}

/// Whether a fraction limit is finite and lies in `(0.0, 1.0]`.
pub fn fraction_in_range(value: f64) -> bool {
    value.is_finite() && value > 0.0 && value <= 1.0
}

/// Evaluate the risk gate for a proposed trade.
///
/// The kill switch is checked first, before validation and before every
/// limit, so an engaged switch always yields
/// `Deny(DenyReason::KillSwitch)` — never an approval, and never a
/// different reason that could mask the switch state. Daily-loss and
/// drawdown limits are hard stops (reaching them denies); size,
/// exposure, and leverage limits deny only when exceeded.
pub fn evaluate(limits: &GateLimits, inputs: &GateInputs) -> GateDecision {
    if inputs.kill_switch_on {
        return GateDecision::Deny(DenyReason::KillSwitch);
    }
    if !limits.is_valid() || !inputs.is_valid() {
        return GateDecision::Deny(DenyReason::InvalidInput);
    }
    if inputs.daily_pnl < 0.0
        && (-inputs.daily_pnl) / inputs.equity >= limits.max_daily_loss_fraction - EPSILON
    {
        return GateDecision::Deny(DenyReason::DailyLoss);
    }
    if inputs.drawdown_fraction >= limits.max_drawdown_fraction - EPSILON {
        return GateDecision::Deny(DenyReason::Drawdown);
    }
    if inputs.open_positions >= limits.max_open_positions {
        return GateDecision::Deny(DenyReason::PositionCount);
    }
    if inputs.leverage > limits.max_leverage + EPSILON {
        return GateDecision::Deny(DenyReason::Leverage);
    }
    if inputs.proposed_order_notional / inputs.equity > limits.max_order_fraction + EPSILON {
        return GateDecision::Deny(DenyReason::OrderTooLarge);
    }
    let total_exposure = inputs.current_exposure_notional + inputs.proposed_order_notional;
    if total_exposure / inputs.equity > limits.max_exposure_fraction + EPSILON {
        return GateDecision::Deny(DenyReason::Exposure);
    }
    GateDecision::Allow
}

/// Whether forcing the kill switch on for these limits and inputs
/// denies the trade with the kill-switch reason, whatever the original
/// switch state and however malformed the other fields are.
pub fn kill_switch_blocks(limits: &GateLimits, inputs: &GateInputs) -> bool {
    let mut forced = *inputs;
    forced.kill_switch_on = true;
    evaluate(limits, &forced) == GateDecision::Deny(DenyReason::KillSwitch)
}

/// Deterministic xorshift64* generator for property sweeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropGateRng {
    /// Current generator state; never zero after construction.
    pub state: u64,
}

impl PropGateRng {
    /// Create a generator from a seed; a zero seed uses [`FALLBACK_SEED`].
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { FALLBACK_SEED } else { seed },
        }
    }

    /// Next pseudo-random 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = if self.state == 0 {
            FALLBACK_SEED
        } else {
            self.state
        };
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Next pseudo-random value in `[0.0, 1.0)`.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }

    /// Next pseudo-random value in `[lo, hi)`. Degenerate or non-finite
    /// bounds return `lo` when it is finite, otherwise `0.0`.
    pub fn next_range(&mut self, lo: f64, hi: f64) -> f64 {
        if !lo.is_finite() || !hi.is_finite() || hi <= lo {
            if lo.is_finite() {
                return lo;
            }
            return 0.0;
        }
        lo + (hi - lo) * self.next_f64()
    }

    /// Next pseudo-random value in `[0, bound)`; zero when `bound` is 0.
    pub fn next_u32_below(&mut self, bound: u32) -> u32 {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() % u64::from(bound)) as u32
    }

    /// True with the given probability, clamped to `[0.0, 1.0]`.
    pub fn next_bool(&mut self, probability: f64) -> bool {
        if !probability.is_finite() || probability <= 0.0 {
            return false;
        }
        if probability >= 1.0 {
            return true;
        }
        self.next_f64() < probability
    }
}

impl Default for PropGateRng {
    fn default() -> Self {
        Self::new(FALLBACK_SEED)
    }
}

/// Generate one pseudo-random input snapshot with the given switch
/// state. Most cases are plausible account states straddling the
/// conservative limits; roughly one case in twelve is deliberately
/// malformed (NaN, infinite, zero, or negative fields) so the sweep
/// proves the kill switch dominates even broken inputs.
pub fn random_inputs(rng: &mut PropGateRng, kill_switch_on: bool) -> GateInputs {
    let equity = rng.next_range(100.0, 100_000.0);
    let mut inputs = GateInputs {
        kill_switch_on,
        equity,
        current_exposure_notional: equity * rng.next_range(0.0, 0.60),
        proposed_order_notional: equity * rng.next_range(0.0, 0.40),
        daily_pnl: equity * rng.next_range(-0.06, 0.06),
        drawdown_fraction: rng.next_range(0.0, 0.18),
        leverage: rng.next_range(0.5, 3.5),
        open_positions: rng.next_u32_below(6),
    };
    match rng.next_u32_below(12) {
        0 => inputs.equity = f64::NAN,
        1 => inputs.leverage = f64::INFINITY,
        2 => inputs.proposed_order_notional = -equity,
        3 => inputs.equity = 0.0,
        _ => {}
    }
    inputs
}

/// Outcome of a kill-switch property sweep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GatePropertyReport {
    /// Generated cases examined.
    pub cases_checked: u32,
    /// Evaluations performed with the kill switch on.
    pub kill_switch_cases: u32,
    /// Times the gate allowed (or mislabelled) a kill-switch case.
    pub violations: u32,
    /// Cases allowed with the switch off, proving the sweep is not
    /// vacuously denying everything.
    pub allowed_without_kill: u32,
    /// Cases denied with the switch off for ordinary limit reasons.
    pub denied_without_kill: u32,
}

impl GatePropertyReport {
    /// Whether the sweep found no kill-switch violations.
    pub fn is_clean(&self) -> bool {
        self.violations == 0
    }

    /// Fraction of kill-switch evaluations that violated the property,
    /// or `0.0` when no kill-switch cases were checked.
    pub fn violation_rate(&self) -> f64 {
        if self.kill_switch_cases == 0 {
            return 0.0;
        }
        f64::from(self.violations) / f64::from(self.kill_switch_cases)
    }
}

/// Run a deterministic property sweep against the given limits.
///
/// Each case is evaluated three ways: as generated with the switch on,
/// with the switch flipped off (to count ordinary allows and denies),
/// and flipped back on. Every seventh case also uses invalid limits,
/// proving the switch dominates broken configuration too.
/// `iterations` is capped at [`MAX_SWEEP_ITERATIONS`].
pub fn run_kill_switch_sweep_with_limits(
    limits: &GateLimits,
    seed: u64,
    iterations: u32,
) -> GatePropertyReport {
    let capped = iterations.min(MAX_SWEEP_ITERATIONS);
    let mut rng = PropGateRng::new(seed);
    let mut report = GatePropertyReport::default();
    for index in 0..capped {
        let case_limits = if index % 7 == 6 {
            GateLimits {
                max_leverage: f64::NAN,
                ..*limits
            }
        } else {
            *limits
        };
        let mut inputs = random_inputs(&mut rng, true);
        report.cases_checked = report.cases_checked.saturating_add(1);

        report.kill_switch_cases = report.kill_switch_cases.saturating_add(1);
        if evaluate(&case_limits, &inputs) != GateDecision::Deny(DenyReason::KillSwitch) {
            report.violations = report.violations.saturating_add(1);
        }

        inputs.kill_switch_on = false;
        if evaluate(&case_limits, &inputs).is_allow() {
            report.allowed_without_kill = report.allowed_without_kill.saturating_add(1);
        } else {
            report.denied_without_kill = report.denied_without_kill.saturating_add(1);
        }

        inputs.kill_switch_on = true;
        report.kill_switch_cases = report.kill_switch_cases.saturating_add(1);
        if !kill_switch_blocks(&case_limits, &inputs) {
            report.violations = report.violations.saturating_add(1);
        }
    }
    report
}

/// Run a deterministic property sweep against [`GateLimits::conservative`].
pub fn run_kill_switch_sweep(seed: u64, iterations: u32) -> GatePropertyReport {
    run_kill_switch_sweep_with_limits(&GateLimits::conservative(), seed, iterations)
}

/// Exhaustively check the kill-switch property over a fixed grid of
/// equity, exposure, order size, daily PnL, drawdown, leverage, and
/// open-position values, including malformed entries. Each grid point
/// is also evaluated with the switch off so the report shows the gate
/// still allows healthy trades.
pub fn exhaustive_kill_switch_check() -> GatePropertyReport {
    let limits = GateLimits::conservative();
    let equities = [0.0, 100.0, 10_000.0, f64::NAN];
    let exposure_fractions = [0.0, 0.20, 0.60, -0.10];
    let order_fractions = [0.0, 0.10, 0.40];
    let pnl_fractions = [0.02, 0.0, -0.05];
    let drawdowns = [0.0, 0.05, 0.20];
    let leverages = [1.0, 2.0, 5.0];
    let positions = [0_u32, 2, 9];
    let mut report = GatePropertyReport::default();
    for equity in equities {
        for exposure_fraction in exposure_fractions {
            for order_fraction in order_fractions {
                for pnl_fraction in pnl_fractions {
                    for drawdown in drawdowns {
                        for leverage in leverages {
                            for open_positions in positions {
                                let base = if equity.is_finite() && equity > 0.0 {
                                    equity
                                } else {
                                    1_000.0
                                };
                                let mut inputs = GateInputs {
                                    kill_switch_on: true,
                                    equity,
                                    current_exposure_notional: base * exposure_fraction,
                                    proposed_order_notional: base * order_fraction,
                                    daily_pnl: base * pnl_fraction,
                                    drawdown_fraction: drawdown,
                                    leverage,
                                    open_positions,
                                };
                                report.cases_checked = report.cases_checked.saturating_add(1);
                                report.kill_switch_cases =
                                    report.kill_switch_cases.saturating_add(1);
                                if evaluate(&limits, &inputs)
                                    != GateDecision::Deny(DenyReason::KillSwitch)
                                {
                                    report.violations = report.violations.saturating_add(1);
                                }
                                inputs.kill_switch_on = false;
                                if evaluate(&limits, &inputs).is_allow() {
                                    report.allowed_without_kill =
                                        report.allowed_without_kill.saturating_add(1);
                                } else {
                                    report.denied_without_kill =
                                        report.denied_without_kill.saturating_add(1);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_switch_denies_otherwise_healthy_trade() {
        let limits = GateLimits::conservative();
        let mut inputs = GateInputs::healthy(10_000.0);
        assert!(evaluate(&limits, &inputs).is_allow());
        inputs.kill_switch_on = true;
        let decision = evaluate(&limits, &inputs);
        assert!(decision.is_deny());
        assert_eq!(decision.deny_reason(), Some(DenyReason::KillSwitch));
        assert_eq!(decision.label(), "kill_switch");
    }

    #[test]
    fn kill_switch_dominates_malformed_inputs_and_limits() {
        let bad_limits = GateLimits {
            max_exposure_fraction: f64::NAN,
            max_order_fraction: -1.0,
            max_daily_loss_fraction: 0.0,
            max_drawdown_fraction: f64::INFINITY,
            max_leverage: 0.0,
            max_open_positions: 0,
        };
        let malformed = [
            GateInputs {
                kill_switch_on: true,
                ..GateInputs::default()
            },
            GateInputs {
                kill_switch_on: true,
                equity: f64::NAN,
                ..GateInputs::healthy(1_000.0)
            },
            GateInputs {
                kill_switch_on: true,
                equity: -5.0,
                leverage: f64::INFINITY,
                proposed_order_notional: f64::NAN,
                ..GateInputs::healthy(1_000.0)
            },
            GateInputs {
                kill_switch_on: true,
                equity: 0.0,
                daily_pnl: f64::NEG_INFINITY,
                ..GateInputs::healthy(1_000.0)
            },
        ];
        for inputs in malformed {
            assert!(inputs.kill_switch_on);
            assert_eq!(
                evaluate(&bad_limits, &inputs),
                GateDecision::Deny(DenyReason::KillSwitch)
            );
            assert!(kill_switch_blocks(&GateLimits::conservative(), &inputs));
        }
        // With the switch off, the same broken configuration is invalid,
        // proving the kill-switch reason above is not a fallback label.
        let mut off = GateInputs::healthy(1_000.0);
        off.kill_switch_on = false;
        assert_eq!(
            evaluate(&bad_limits, &off),
            GateDecision::Deny(DenyReason::InvalidInput)
        );
    }

    #[test]
    fn property_sweep_never_allows_with_kill_switch_on() {
        for seed in [1_u64, 42, 0xDEAD_BEEF, 0] {
            let report = run_kill_switch_sweep(seed, 2_000);
            assert_eq!(report.cases_checked, 2_000, "seed {seed}");
            assert_eq!(report.kill_switch_cases, 4_000, "seed {seed}");
            assert!(report.is_clean(), "seed {seed}: {report:?}");
            assert!(report.violation_rate().abs() < EPSILON, "seed {seed}");
            // Non-vacuous: the same cases sometimes allow and sometimes
            // deny for ordinary reasons when the switch is off.
            assert!(report.allowed_without_kill > 0, "seed {seed}: {report:?}");
            assert!(report.denied_without_kill > 0, "seed {seed}: {report:?}");
        }
    }

    #[test]
    fn exhaustive_grid_never_allows_with_kill_switch_on() {
        let report = exhaustive_kill_switch_check();
        assert_eq!(report.cases_checked, 4 * 4 * 3 * 3 * 3 * 3 * 3);
        assert_eq!(report.kill_switch_cases, report.cases_checked);
        assert!(report.is_clean(), "{report:?}");
        assert!(report.allowed_without_kill > 0, "{report:?}");
        assert!(report.denied_without_kill > 0, "{report:?}");
    }

    #[test]
    fn flipping_kill_switch_on_revokes_every_approval() {
        let limits = GateLimits::conservative();
        let mut rng = PropGateRng::new(7);
        let mut approvals_seen = 0_u32;
        for _ in 0..5_000 {
            let mut inputs = random_inputs(&mut rng, false);
            if evaluate(&limits, &inputs).is_allow() {
                approvals_seen = approvals_seen.saturating_add(1);
            }
            inputs.kill_switch_on = true;
            assert_eq!(
                evaluate(&limits, &inputs),
                GateDecision::Deny(DenyReason::KillSwitch)
            );
        }
        assert!(approvals_seen > 0, "sweep never approved; test is vacuous");
    }

    #[test]
    fn ordinary_limits_still_apply_with_switch_off() {
        let limits = GateLimits::conservative();
        let base = GateInputs::healthy(10_000.0);
        let cases = [
            (
                GateInputs {
                    daily_pnl: -400.0,
                    ..base
                },
                DenyReason::DailyLoss,
            ),
            (
                GateInputs {
                    drawdown_fraction: 0.10,
                    ..base
                },
                DenyReason::Drawdown,
            ),
            (
                GateInputs {
                    open_positions: 3,
                    ..base
                },
                DenyReason::PositionCount,
            ),
            (
                GateInputs {
                    leverage: 3.0,
                    ..base
                },
                DenyReason::Leverage,
            ),
            (
                GateInputs {
                    proposed_order_notional: 3_000.0,
                    ..base
                },
                DenyReason::OrderTooLarge,
            ),
            (
                GateInputs {
                    current_exposure_notional: 4_500.0,
                    ..base
                },
                DenyReason::Exposure,
            ),
        ];
        for (inputs, reason) in cases {
            assert_eq!(evaluate(&limits, &inputs), GateDecision::Deny(reason));
            assert!(kill_switch_blocks(&limits, &inputs));
        }
    }

    #[test]
    fn sweep_iterations_are_capped_and_zero_is_safe() {
        let empty = run_kill_switch_sweep(9, 0);
        assert_eq!(empty, GatePropertyReport::default());
        assert!(empty.is_clean());
        assert!(empty.violation_rate().abs() < EPSILON);
        let capped = run_kill_switch_sweep(9, u32::MAX);
        assert_eq!(capped.cases_checked, MAX_SWEEP_ITERATIONS);
        assert!(capped.is_clean(), "{capped:?}");
    }

    #[test]
    fn rng_is_deterministic_bounded_and_handles_zero_seed() {
        let mut first = PropGateRng::new(123);
        let mut second = PropGateRng::new(123);
        for _ in 0..1_000 {
            let value = first.next_f64();
            assert!((0.0..1.0).contains(&value), "{value}");
            assert!((value - second.next_f64()).abs() < EPSILON);
        }
        let mut zero_seed = PropGateRng::new(0);
        assert_ne!(zero_seed.next_u64(), 0);
        let mut rng = PropGateRng::default();
        assert_eq!(rng.next_u32_below(0), 0);
        assert!(rng.next_u32_below(5) < 5);
        assert!(!rng.next_bool(0.0));
        assert!(rng.next_bool(1.0));
        assert!(!rng.next_bool(f64::NAN));
        assert!((rng.next_range(2.0, 2.0) - 2.0).abs() < EPSILON);
        assert!(rng.next_range(f64::NAN, 1.0).abs() < EPSILON);
    }

    #[test]
    fn labels_and_defaults_are_stable() {
        assert_eq!(GateDecision::Allow.label(), "allow");
        assert_eq!(GateDecision::Allow.deny_reason(), None);
        assert_eq!(DenyReason::Exposure.label(), "exposure");
        assert_eq!(GateLimits::default(), GateLimits::conservative());
        assert!(GateLimits::default().is_valid());
        assert!(!GateInputs::default().is_valid());
        assert!(GateInputs::healthy(500.0).is_valid());
        assert!(!GateInputs::healthy(f64::NAN).is_valid());
        assert!(fraction_in_range(1.0));
        assert!(!fraction_in_range(0.0));
        assert!(!fraction_in_range(1.5));
    }
}
